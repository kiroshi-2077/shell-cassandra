//! Compiled YAML rules, predicate matching, and [`FileOp`] generation.

use globset::{Glob, GlobSet, GlobSetBuilder};
use shell_cassandra_shell::{
    ArgView, Certainty, FileOp, OpKind, PathNormalizer, RuleMode, UnitView,
};

use crate::extractor::{extract_kv_prefixes, ParsedArgs};
use crate::schema::{
    ExtractSpec, LoadError, OpRule, OptionsSpec, RecursiveSpec, RuleDef, ShellSpec,
};

/// Result of matching a [`CompiledRule`] against a parsed command unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MatchOutcome {
    /// Predicates did not match.
    NoMatch,
    /// Predicates matched statically with certainty.
    Exact,
    /// Predicates matched only because an unknown/runtime flag or subcommand could satisfy them.
    Possible,
}

/// Precompiled representation of one [`RuleDef`].
#[derive(Debug)]
pub(crate) struct CompiledRule {
    pub(crate) mode: RuleMode,
    pub(crate) commands: Vec<String>,
    pub(crate) shells: Vec<ShellSpec>,
    pub(crate) subcommands: Vec<String>,
    pub(crate) any_flag: Vec<String>,
    pub(crate) all_flags: Vec<String>,
    pub(crate) none_flag: Vec<String>,
    pub(crate) options: OptionsSpec,
    pub(crate) ops: Vec<CompiledOp>,
}

/// Precompiled operation specification.
#[derive(Debug)]
pub(crate) enum CompiledOp {
    /// Concrete file operation with precompiled extractor.
    File {
        kind: OpKind,
        extract: CompiledExtract,
        recursive: RecursiveSpec,
        certainty: Certainty,
    },
    /// Explicit opaque black-box declaration.
    Opaque { reason: String },
}

/// Precompiled path extractor (with precompiled [`GlobSet`] when `filter_glob` is used).
#[derive(Debug)]
pub(crate) enum CompiledExtract {
    Positional {
        skip: usize,
        take: Option<usize>,
        filter: Option<GlobSet>,
    },
    LastPositional {
        skip: usize,
    },
    AllButLastPositional {
        skip: usize,
    },
    FlagValue {
        short: Vec<char>,
        long: Vec<String>,
        kv_prefix: Vec<String>,
    },
    Cwd,
    Fixed {
        paths: Vec<String>,
    },
}

/// Validate and compile a deserialized [`RuleDef`] into a [`CompiledRule`].
pub(crate) fn compile_rule(def: RuleDef, allow_override: bool) -> Result<CompiledRule, LoadError> {
    if def.id.trim().is_empty() {
        return Err(LoadError::InvalidRule {
            rule_id: "<empty>".to_string(),
            message: "rule `id` must not be empty".to_string(),
        });
    }
    let mode: RuleMode = def.mode.into();
    if mode == RuleMode::Override && !allow_override {
        return Err(LoadError::InvalidRule {
            rule_id: def.id,
            message:
                "`mode: override` is disabled by RegistryConfig (cannot weaken built-in rules)"
                    .to_string(),
        });
    }
    if def.matcher.commands.is_empty()
        || def.matcher.commands.iter().any(|cmd| cmd.trim().is_empty())
    {
        return Err(LoadError::InvalidRule {
            rule_id: def.id,
            message: "`match.commands` requires one or more nonblank names".to_string(),
        });
    }
    if def.ops.is_empty() {
        return Err(LoadError::InvalidRule {
            rule_id: def.id,
            message: "`ops` must contain at least one operation entry".to_string(),
        });
    }
    validate_flag_conflicts(&def)?;

    let mut ops = Vec::with_capacity(def.ops.len());
    let mut options = def.options;
    for op in def.ops {
        if let Some(ExtractSpec::FlagValue { short, long, .. }) = &op.extract {
            include_value_flags(&mut options, short, long);
        }
        ops.push(compile_op(&def.id, op)?);
    }

    let commands = def
        .matcher
        .commands
        .into_iter()
        .map(|cmd| cmd.to_ascii_lowercase())
        .collect();
    let subcommands = def
        .matcher
        .subcommands
        .into_iter()
        .map(|sub| sub.to_ascii_lowercase())
        .collect();

    Ok(CompiledRule {
        mode,
        commands,
        shells: def.matcher.shells,
        subcommands,
        any_flag: def.matcher.any_flag,
        all_flags: def.matcher.all_flags,
        none_flag: def.matcher.none_flag,
        options,
        ops,
    })
}

/// A flag whose value is extracted must consume its operand during argument parsing.
fn include_value_flags(options: &mut OptionsSpec, short: &[char], long: &[String]) {
    for &letter in short {
        if !options.valued_short.contains(letter) {
            options.valued_short.push(letter);
        }
    }
    for name in long {
        if !options.valued_long.contains(name) {
            options.valued_long.push(name.clone());
        }
    }
}

/// Reject rules whose `none_flag` overlaps `any_flag` or `all_flags`.
fn validate_flag_conflicts(def: &RuleDef) -> Result<(), LoadError> {
    for forbidden in &def.matcher.none_flag {
        if def.matcher.all_flags.contains(forbidden) || def.matcher.any_flag.contains(forbidden) {
            return Err(LoadError::InvalidRule {
                rule_id: def.id.clone(),
                message: format!(
                    "flag `{forbidden}` appears in both `none_flag` and `any_flag`/`all_flags`"
                ),
            });
        }
    }
    Ok(())
}

/// Compile one [`OpRule`].
fn compile_op(rule_id: &str, op: OpRule) -> Result<CompiledOp, LoadError> {
    let Some(kind) = op.kind.into_op_kind() else {
        if op.extract.is_some() {
            return Err(LoadError::InvalidRule {
                rule_id: rule_id.to_string(),
                message: "`kind: opaque` must not specify `extract`".to_string(),
            });
        }
        return Ok(CompiledOp::Opaque {
            reason: op
                .reason
                .unwrap_or_else(|| format!("marked opaque by rule `{rule_id}`")),
        });
    };
    let Some(extract_spec) = op.extract else {
        return Err(LoadError::InvalidRule {
            rule_id: rule_id.to_string(),
            message: "non-opaque operation must specify `extract`".to_string(),
        });
    };
    let extract = compile_extract(rule_id, extract_spec)?;
    Ok(CompiledOp::File {
        kind,
        extract,
        recursive: op.recursive,
        certainty: op.certainty.into(),
    })
}

/// Compile one [`ExtractSpec`], precompiling `filter_glob` patterns.
fn compile_extract(rule_id: &str, spec: ExtractSpec) -> Result<CompiledExtract, LoadError> {
    match spec {
        ExtractSpec::Positional {
            skip,
            take,
            filter_glob,
        } => {
            let filter = if filter_glob.is_empty() {
                None
            } else {
                let mut builder = GlobSetBuilder::new();
                for pattern in filter_glob {
                    let glob = Glob::new(&pattern).map_err(|source| LoadError::Glob {
                        rule_id: rule_id.to_string(),
                        pattern,
                        source,
                    })?;
                    builder.add(glob);
                }
                let set = builder.build().map_err(|source| LoadError::Glob {
                    rule_id: rule_id.to_string(),
                    pattern: "<globset>".to_string(),
                    source,
                })?;
                Some(set)
            };
            Ok(CompiledExtract::Positional { skip, take, filter })
        }
        ExtractSpec::LastPositional { skip } => Ok(CompiledExtract::LastPositional { skip }),
        ExtractSpec::AllButLastPositional { skip } => {
            Ok(CompiledExtract::AllButLastPositional { skip })
        }
        ExtractSpec::FlagValue {
            short,
            long,
            kv_prefix,
        } => {
            if short.is_empty() && long.is_empty() && kv_prefix.is_empty() {
                return Err(LoadError::InvalidRule {
                    rule_id: rule_id.to_string(),
                    message:
                        "`flag_value` extractor must name at least one short, long, or kv_prefix"
                            .to_string(),
                });
            }
            Ok(CompiledExtract::FlagValue {
                short,
                long,
                kv_prefix,
            })
        }
        ExtractSpec::Cwd => Ok(CompiledExtract::Cwd),
        ExtractSpec::Fixed { paths } => {
            if paths.is_empty() {
                return Err(LoadError::InvalidRule {
                    rule_id: rule_id.to_string(),
                    message: "`fixed` extractor must list at least one path".to_string(),
                });
            }
            Ok(CompiledExtract::Fixed { paths })
        }
    }
}

/// Evaluate whether `rule` matches `unit` given `parsed` arguments.
pub(crate) fn match_rule(
    rule: &CompiledRule,
    unit: &UnitView,
    parsed: &ParsedArgs,
) -> MatchOutcome {
    if !rule.shells.is_empty() && !rule.shells.iter().any(|s| s.matches(unit.shell)) {
        return MatchOutcome::NoMatch;
    }

    let mut possible = false;

    if !rule.subcommands.is_empty() {
        match parsed.positionals.first() {
            Some(ArgView::Known(word)) => {
                let lower = word.to_ascii_lowercase();
                if !rule.subcommands.iter().any(|sub| sub == &lower) {
                    return MatchOutcome::NoMatch;
                }
            }
            Some(ArgView::Unknown(_) | ArgView::Template(_)) => possible = true,
            _ => return MatchOutcome::NoMatch,
        }
    }

    if !rule.none_flag.is_empty() {
        if rule
            .none_flag
            .iter()
            .any(|flag| parsed.flags.contains(flag))
        {
            return MatchOutcome::NoMatch;
        }
        if parsed.has_unknown_flag {
            possible = true;
        }
    }

    let present = |flag: &String| parsed.flags.contains(flag);
    let all_satisfied = rule.all_flags.iter().all(present);
    let any_satisfied = rule.any_flag.is_empty() || rule.any_flag.iter().any(present);
    if !all_satisfied || !any_satisfied {
        if !parsed.has_unknown_flag {
            return MatchOutcome::NoMatch;
        }
        possible = true;
    }

    if possible {
        MatchOutcome::Possible
    } else {
        MatchOutcome::Exact
    }
}

/// Emit all [`FileOp`]s or an opaque reason for a matched rule.
pub(crate) fn run_rule_ops(
    rule: &CompiledRule,
    unit: &UnitView,
    parsed: &ParsedArgs,
    outcome: MatchOutcome,
    normalizer: &dyn PathNormalizer,
) -> Result<Vec<FileOp>, String> {
    let mut ops = Vec::new();
    let match_certainty = match outcome {
        MatchOutcome::Exact => Certainty::Exact,
        MatchOutcome::Possible | MatchOutcome::NoMatch => Certainty::Possible,
    };

    for op_rule in &rule.ops {
        match op_rule {
            CompiledOp::Opaque { reason } => return Err(reason.clone()),
            CompiledOp::File {
                kind,
                extract,
                recursive,
                certainty,
            } => {
                let is_rec = eval_recursive(recursive, parsed);
                let base_certainty = (*certainty).min(match_certainty);
                let extracted = extract_args(extract, unit, parsed);
                for (arg, extra_certainty) in extracted {
                    // The shell reports alternate directories for failed cd
                    // and repeated loop bodies. Resolve each from its own base.
                    let primary = (unit.dir.as_ref(), base_certainty.min(extra_certainty));
                    let alternatives = unit
                        .other_dirs
                        .iter()
                        .map(|dir| (dir.as_ref(), Certainty::Possible));
                    for (dir, certainty) in std::iter::once(primary).chain(alternatives) {
                        let Some(target) = normalizer.resolve(dir, &arg, unit.shell, is_rec) else {
                            continue;
                        };
                        ops.push(FileOp::new(
                            *kind,
                            target,
                            certainty,
                            Some(unit.unit_index),
                            arg.text(),
                        ));
                    }
                }
            }
        }
    }

    Ok(ops)
}

/// Evaluate a [`RecursiveSpec`] against parsed flags.
fn eval_recursive(spec: &RecursiveSpec, parsed: &ParsedArgs) -> bool {
    match spec {
        RecursiveSpec::Always(on) => *on,
        RecursiveSpec::IfAnyFlag { if_any_flag } => {
            if_any_flag.iter().any(|flag| parsed.flags.contains(flag)) || parsed.has_unknown_flag
        }
    }
}

/// Extract raw `(ArgView, Certainty)` pairs according to `extract`.
fn extract_args(
    extract: &CompiledExtract,
    unit: &UnitView,
    parsed: &ParsedArgs,
) -> Vec<(ArgView, Certainty)> {
    match extract {
        CompiledExtract::Positional { skip, take, filter } => {
            let slice = parsed.positionals.get(*skip..).unwrap_or_default();
            let iter = slice.iter().take(take.unwrap_or(usize::MAX));
            iter.filter_map(|arg| filter_positional(arg, filter.as_ref()))
                .collect()
        }
        CompiledExtract::LastPositional { skip } => parsed
            .positionals
            .get(*skip..)
            .and_then(<[ArgView]>::last)
            .map_or_else(Vec::new, |arg| vec![(arg.clone(), Certainty::Exact)]),
        CompiledExtract::AllButLastPositional { skip } => parsed
            .positionals
            .get(*skip..)
            .and_then(<[ArgView]>::split_last)
            .map_or_else(Vec::new, |(_, init)| {
                init.iter()
                    .map(|arg| (arg.clone(), Certainty::Exact))
                    .collect()
            }),
        CompiledExtract::FlagValue {
            short,
            long,
            kv_prefix,
        } => {
            let mut out = Vec::new();
            for letter in short {
                let key = format!("-{letter}");
                if let Some(vals) = parsed.flag_values.get(&key) {
                    out.extend(vals.iter().cloned().map(|v| (v, Certainty::Exact)));
                }
            }
            for name in long {
                if let Some(vals) = parsed.flag_values.get(name) {
                    out.extend(vals.iter().cloned().map(|v| (v, Certainty::Exact)));
                }
            }
            for val in extract_kv_prefixes(&unit.args, kv_prefix) {
                out.push((val, Certainty::Exact));
            }
            out
        }
        CompiledExtract::Cwd => vec![(ArgView::Known(".".to_string()), Certainty::Exact)],
        CompiledExtract::Fixed { paths } => paths
            .iter()
            .map(|p| (ArgView::Known(p.clone()), Certainty::Exact))
            .collect(),
    }
}

/// Apply an optional [`GlobSet`] filter to one positional argument.
fn filter_positional(arg: &ArgView, filter: Option<&GlobSet>) -> Option<(ArgView, Certainty)> {
    let Some(filter) = filter else {
        return Some((arg.clone(), Certainty::Exact));
    };
    match arg {
        ArgView::Known(text) => {
            let base = text.rsplit(['/', '\\']).next().unwrap_or(text);
            (filter.is_match(text) || filter.is_match(base))
                .then(|| (arg.clone(), Certainty::Exact))
        }
        ArgView::Unknown(_) | ArgView::Template(_) | ArgView::Input => {
            Some((arg.clone(), Certainty::Possible))
        }
        _ => None,
    }
}
