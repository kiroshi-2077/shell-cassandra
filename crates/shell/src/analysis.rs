//! Assemble a report from the parsed line, built-in operations and optional extension.
//! Only this layer decides how parser notices and unmatched units affect coverage.

use std::collections::HashMap;

use crate::detect::{self, ExtractFlags};
use crate::path::ShellResolver;
use crate::targets::{arg_to_view, ResolverNormalizer};
use crate::unit::Split;
use crate::{
    CommandRuleExt, Coverage, Executor, ExtOutcome, FileOp, OpKind, OpsReport, PathNormalizer,
    Paths, PipelineStage, Problem, RuleMode, Shell, TargetPath, UnitView, UnknownUnit,
};

/// Mutable state merged across built-in passes and optional extension rules.
struct MergeState {
    units: Vec<UnitView>,
    handled: Vec<bool>,
    ops: Vec<FileOp>,
    unknown_units: Vec<UnknownUnit>,
}

/// Analyze `command` and extract its static file operations using built-in rules and
/// an optional external [`CommandRuleExt`].
pub(crate) fn analyze(
    command: &str,
    shell: Shell,
    paths: &Paths,
    ext: Option<&dyn CommandRuleExt>,
) -> OpsReport {
    let split = crate::unit::split_on(
        command,
        shell,
        (
            crate::path::directory_drive(&paths.cwd.to_string_lossy()),
            crate::path::directory_drive(&paths.home.to_string_lossy()),
            crate::path::mounts_windows(paths),
        ),
    );
    analyze_scope(&split, ShellResolver::new(paths), &Executor::Local, ext)
}

/// Each scope has independent parser state, paths, rule matching and deduplication.
fn analyze_scope(
    split: &Split,
    mut resolver: ShellResolver,
    executor: &Executor,
    ext: Option<&dyn CommandRuleExt>,
) -> OpsReport {
    resolver.made(&split.powershell.drives);

    let (snapshot, flags) = detect::extract(split, &resolver);
    let mut flags = include_parse_notices(split, flags);
    let mut handled = snapshot.handled_units;
    let mut remote = Vec::new();
    if *executor == Executor::Local {
        // Bound the combined text after variable expansion across sibling calls.
        let mut remaining = crate::unit::MAX_LEN;
        for (unit, claimed) in split.output.units.iter().zip(&mut handled) {
            if unit.key().as_deref() != Some("ssh") {
                continue;
            }
            match crate::launch::ssh_invocation(unit, remaining) {
                crate::launch::SshInvocation::Ready(target, command) => {
                    remaining -= command.len();
                    *claimed = true;
                    remote.push((target, command));
                }
                crate::launch::SshInvocation::OverBudget => {
                    flags.opaque = true;
                }
                crate::launch::SshInvocation::Unavailable => {}
            }
        }
    }
    let units = build_unit_views(split, &handled, executor);
    let mut state = MergeState {
        units,
        handled,
        ops: snapshot.ops,
        unknown_units: Vec::new(),
    };

    if let Some(ext) = ext {
        let normalizer = ResolverNormalizer::new(&resolver);
        apply_extension(ext, &normalizer, &mut state);
    }

    collect_remaining_unknowns(split, flags, &mut state);
    for op in &mut state.ops {
        op.executor = executor.clone();
    }
    dedup_ops(&mut state.ops);

    let coverage = compute_coverage(flags, &state);

    let mut report = OpsReport {
        ops: state.ops,
        non_file_ops: snapshot.non_file_ops,
        units: state.units,
        unknown_units: state.unknown_units,
        coverage,
    };

    let mut pipeline = last_pipeline(&report);
    for (target, command) in remote {
        let child = crate::unit::split_on(&command, Shell::Posix, (None, None, false));
        let child = analyze_scope(&child, ShellResolver::remote(), &target, ext);
        append_remote(&mut report, child, &mut pipeline);
    }
    report
}

fn last_pipeline(report: &OpsReport) -> usize {
    report
        .units
        .iter()
        .filter_map(|unit| unit.stage.map(|stage| stage.pipeline))
        .max()
        .unwrap_or(0)
}

/// Rebase all references into the flat report. Keep redirects from separate
/// invocations distinct even if both write the same path on the same host.
fn append_remote(report: &mut OpsReport, mut child: OpsReport, pipeline: &mut usize) {
    let offset = report.units.len();
    let count = last_pipeline(&child);
    for unit in &mut child.units {
        unit.unit_index += offset;
        if let Some(stage) = &mut unit.stage {
            stage.pipeline += *pipeline;
        }
    }
    *pipeline += count;
    for op in &mut child.ops {
        op.source_unit = op.source_unit.and_then(|index| index.checked_add(offset));
    }
    for unknown in &mut child.unknown_units {
        unknown.unit_index += offset;
    }
    report.units.extend(child.units);
    report.ops.extend(child.ops);
    report.unknown_units.extend(child.unknown_units);
    report.non_file_ops += child.non_file_ops;
    report.coverage = match (report.coverage, child.coverage) {
        (Coverage::Opaque, _) | (_, Coverage::Opaque) => Coverage::Opaque,
        (Coverage::Partial, _) | (_, Coverage::Partial) => Coverage::Partial,
        _ => Coverage::Complete,
    };
}

/// Keep parser notice categories out of the individual command handlers.
fn include_parse_notices(split: &Split, mut flags: ExtractFlags) -> ExtractFlags {
    flags.opaque |= split.output.opaque;
    flags.unknown |= split.output.unread;
    for &problem in &split.output.problems {
        match problem {
            Problem::Opaque => flags.opaque = true,
            Problem::Unknown => flags.unknown = true,
        }
    }
    // A shell can read a startup file the line sets (`BASH_ENV`, `ENV`)
    // before running its command. Its place is collected on the split so a
    // later shell can use it; the report does not read those files yet, so
    // do not call a line that sets one complete.
    if !split.program_env.startup.is_empty()
        || split
            .output
            .units
            .iter()
            .any(|unit| !unit.startup.is_empty())
    {
        flags.unknown = true;
    }
    flags
}

/// Build public [`UnitView`] descriptors for all split units.
fn build_unit_views(split: &Split, handled: &[bool], executor: &Executor) -> Vec<UnitView> {
    split
        .output
        .units
        .iter()
        .enumerate()
        .map(|(unit_index, unit)| UnitView {
            executor: executor.clone(),
            unit_index,
            shell: unit.shell,
            program: unit.program.text().to_string(),
            key: unit.key(),
            args: unit.args.iter().map(arg_to_view).collect(),
            dir: unit.dir.as_deref().map(arg_to_view),
            other_dirs: unit
                .others()
                .into_iter()
                .map(|dir| dir.as_deref().map(arg_to_view))
                .collect(),
            wrappers: unit.wrappers.clone(),
            stage: unit.stage.map(|stage| PipelineStage {
                pipeline: stage.pipeline,
                index: stage.index,
            }),
            handled_by_builtin: handled.get(unit_index).copied().unwrap_or(false),
        })
        .collect()
}

/// Invoke `ext` on each unit and merge its [`ExtOutcome`] into `state`.
fn apply_extension(
    ext: &dyn CommandRuleExt,
    normalizer: &dyn PathNormalizer,
    state: &mut MergeState,
) {
    for unit in &state.units {
        let idx = unit.unit_index;
        match ext.extract_unit(unit, normalizer) {
            ExtOutcome::Unmatched => {}
            ExtOutcome::Opaque { reason } => {
                if let Some(slot) = state.handled.get_mut(idx) {
                    *slot = true;
                }
                state.unknown_units.push(UnknownUnit {
                    unit_index: idx,
                    program: unit.program.clone(),
                    key: unit.key.clone(),
                    reason,
                });
            }
            ExtOutcome::Matched { mode, ops: ext_ops } => {
                match mode {
                    RuleMode::Fallback if unit.handled_by_builtin => continue,
                    RuleMode::Fallback | RuleMode::Append => {
                        state.ops.extend(ext_ops);
                    }
                    RuleMode::Override => {
                        state
                            .ops
                            .retain(|existing| existing.source_unit != Some(idx));
                        state.ops.extend(ext_ops);
                    }
                }
                if let Some(slot) = state.handled.get_mut(idx) {
                    // Rules may describe the client but cannot recover a missing
                    // remote command or bypass the single-hop limit.
                    *slot = unit.key.as_deref() != Some("ssh") || unit.handled_by_builtin;
                }
            }
        }
    }
}

/// Record any unit still unhandled by both built-in rules and extensions.
fn collect_remaining_unknowns(split: &Split, flags: ExtractFlags, state: &mut MergeState) {
    for unit in &state.units {
        if state.handled.get(unit.unit_index).copied().unwrap_or(false) {
            continue;
        }
        let raw_unit = split.output.units.get(unit.unit_index);
        let inline_language = unit.shell == Shell::Posix
            && unit
                .key
                .as_deref()
                .is_some_and(|key| crate::inline::language(key).is_some());
        // Only an interpreter whose own options were read as carrying code is
        // exempt: a script file, a `-m` module, or a script's own argument
        // that happens to spell `-c`/`-e`/`-E` is code the guard did not read.
        // A `-c`/`-e`/`-E` after the script, or recorded as an argument of
        // `-m`, is therefore no exemption. `inline::code` is the same reader
        // the launch used, so attached and bundled options (`-cCODE`, `-Sc`),
        // `--eval`/`--print`, `-p` and `deno eval` are still recognised.
        let inline_code = inline_language
            && unit
                .key
                .as_deref()
                .zip(raw_unit)
                .is_some_and(|(key, raw)| crate::inline::code(key, &raw.args).is_some());
        // Code read from a here-document or here-string is not read whole
        // (`apply_input` marks it unread), but its report still says it was
        // inline code the guard tried to read rather than an unknown program.
        let reads_inline_input = inline_language
            && raw_unit.is_some_and(|raw| {
                raw.stdin
                    .as_ref()
                    .is_some_and(|stdin| stdin.known().is_some())
            });
        let is_inline_interpreter = inline_code || reads_inline_input;

        if inline_code && !flags.unknown {
            // Every act inside the inline script was statically extracted into child units/writes.
            continue;
        }

        let reason = if unit.key.as_deref() == Some("ssh") {
            if unit.executor == Executor::Local {
                "SSH destination or command unavailable, unsupported or over budget".to_string()
            } else {
                "nested SSH command exceeds the one-hop limit".to_string()
            }
        } else if unit.key.is_none() {
            "program name is only known at run time".to_string()
        } else if is_inline_interpreter {
            "inline interpreter script contains statements whose file effects cannot be statically enumerated"
                .to_string()
        } else {
            "program is not covered by built-in or extension file-op rules".to_string()
        };
        state.unknown_units.push(UnknownUnit {
            unit_index: unit.unit_index,
            program: unit.program.clone(),
            key: unit.key.clone(),
            reason,
        });
    }
}

/// Deduplicate operations by `(op, target, source_unit)`, keeping the strongest
/// [`Certainty`] (`Exact > Possible`) and preserving deterministic first-seen order.
fn dedup_ops(ops: &mut Vec<FileOp>) {
    let mut index: HashMap<(OpKind, TargetPath, Option<usize>), usize> = HashMap::new();
    let mut out: Vec<FileOp> = Vec::with_capacity(ops.len());
    for op in ops.drain(..) {
        let key = (op.op, op.target.clone(), op.source_unit);
        if let Some(existing) = index.get(&key).and_then(|&pos| out.get_mut(pos)) {
            if op.certainty > existing.certainty {
                existing.certainty = op.certainty;
            }
        } else {
            index.insert(key, out.len());
            out.push(op);
        }
    }
    *ops = out;
}

/// Determine overall [`Coverage`] from syntax/unreadable flags, unbounded targets,
/// and unknown units.
fn compute_coverage(flags: ExtractFlags, state: &MergeState) -> Coverage {
    let has_unbounded = state
        .ops
        .iter()
        .any(|op| matches!(op.target, TargetPath::Unbounded { .. }));
    let has_dynamic_program = state.units.iter().any(|u| u.key.is_none());

    if flags.opaque || has_unbounded || has_dynamic_program {
        Coverage::Opaque
    } else if !state.unknown_units.is_empty() || flags.unknown {
        Coverage::Partial
    } else {
        Coverage::Complete
    }
}
