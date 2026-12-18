//! External `serde_yaml` declarative extension rule engine for [`shell_cassandra_shell`].
//!
//! Keeps `shell-cassandra-shell` itself zero-I/O and free of YAML dependencies while
//! allowing callers to extend static file-operation extraction with custom CLI
//! rules loaded from YAML strings, files, or `rules.d/` directories.
//!
//! # Example
//! Load the bundled rules once and reuse the registry with
//! [`shell_cassandra_shell::analyze_ops_with`] for each command.
//!
//! ```
//! # fn main() -> Result<(), shell_cassandra_ops_yaml::schema::LoadError> {
//! use shell_cassandra_shell::{analyze_ops_with, OpKind, Paths, Shell};
//! use shell_cassandra_ops_yaml::{RegistryConfig, YamlRuleRegistry};
//!
//! let registry = YamlRuleRegistry::default_builtin(RegistryConfig::default())?;
//! let paths = Paths::new("/work/app", "/home/me", ["/work/app"]);
//! let report = analyze_ops_with("clang -o build/app src/main.c", Shell::Posix, &paths, &registry);
//! assert!(report.ops.iter().any(|op| op.op == OpKind::Write && op.raw_arg == "build/app"));
//! # Ok(())
//! # }
//! ```

mod extractor;
mod matcher;
pub mod schema;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use shell_cassandra_shell::{
    CommandRuleExt, ExtOutcome, FileOp, PathNormalizer, RuleMode, UnitView,
};

use crate::extractor::parse_args;
use crate::matcher::{compile_rule, match_rule, run_rule_ops, CompiledRule, MatchOutcome};
use crate::schema::{LoadError, RuleFile, SCHEMA_VERSION};

/// Default bundled YAML rules covering common formatters, compilers, media tools,
/// package managers, and opaque build tools.
pub const DEFAULT_RULES_YAML: &str = include_str!("../rules/default.yaml");

/// Governance configuration for [`YamlRuleRegistry`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegistryConfig {
    /// Whether YAML rules may declare `mode: override` to replace `shell-cassandra-shell`
    /// built-in operations for a command. Defaults to `false` so untrusted rule
    /// overlays cannot weaken built-in coverage.
    pub allow_override: bool,
}

/// Compiled registry of declarative YAML rules implementing [`CommandRuleExt`].
#[derive(Debug)]
pub struct YamlRuleRegistry {
    config: RegistryConfig,
    rules: Vec<CompiledRule>,
    seen_ids: HashSet<String>,
    by_command: HashMap<String, Vec<usize>>,
}

impl YamlRuleRegistry {
    /// Create an empty registry with `config`.
    #[must_use]
    pub fn empty(config: RegistryConfig) -> Self {
        Self {
            config,
            rules: Vec::new(),
            seen_ids: HashSet::new(),
            by_command: HashMap::new(),
        }
    }

    /// Build a registry preloaded with [`DEFAULT_RULES_YAML`].
    pub fn default_builtin(config: RegistryConfig) -> Result<Self, LoadError> {
        Self::from_yaml_str(DEFAULT_RULES_YAML, config)
    }

    /// Parse and validate rules from a YAML string.
    pub fn from_yaml_str(yaml: &str, config: RegistryConfig) -> Result<Self, LoadError> {
        let mut registry = Self::empty(config);
        registry.extend_from_yaml_str(yaml)?;
        Ok(registry)
    }

    /// Parse and validate rules from a YAML file on disk.
    pub fn from_file(path: impl AsRef<Path>, config: RegistryConfig) -> Result<Self, LoadError> {
        let mut registry = Self::empty(config);
        registry.extend_from_file(path)?;
        Ok(registry)
    }

    /// Load all `*.yaml` and `*.yml` files from `dir` in deterministic lexical order.
    pub fn from_dir(dir: impl AsRef<Path>, config: RegistryConfig) -> Result<Self, LoadError> {
        let mut registry = Self::empty(config);
        registry.extend_from_dir(dir)?;
        Ok(registry)
    }

    /// Append all rules from a YAML string, leaving the registry unchanged on error.
    pub fn extend_from_yaml_str(&mut self, yaml: &str) -> Result<(), LoadError> {
        self.extend_documents([parse_document(yaml)])
    }

    /// Append a single YAML file, leaving the registry unchanged on error.
    pub fn extend_from_file(&mut self, path: impl AsRef<Path>) -> Result<(), LoadError> {
        let content = fs::read_to_string(path)?;
        self.extend_from_yaml_str(&content)
    }

    /// Append all `*.yaml` / `*.yml` files in filename order as one atomic batch.
    pub fn extend_from_dir(&mut self, dir: impl AsRef<Path>) -> Result<(), LoadError> {
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if is_yaml_file(&path) && fs::metadata(&path)?.is_file() {
                files.push(path);
            }
        }
        files.sort();
        self.extend_documents(
            files
                .iter()
                .map(|path| parse_document(&fs::read_to_string(path)?)),
        )
    }

    fn extend_documents(
        &mut self,
        documents: impl IntoIterator<Item = Result<RuleFile, LoadError>>,
    ) -> Result<(), LoadError> {
        let mut ids = HashSet::new();
        let mut pending = Vec::new();
        for document in documents {
            for def in document?.rules {
                if self.seen_ids.contains(&def.id) || !ids.insert(def.id.clone()) {
                    return Err(LoadError::InvalidRule {
                        rule_id: def.id,
                        message: "duplicate rule id".to_string(),
                    });
                }
                pending.push(compile_rule(def, self.config.allow_override)?);
            }
        }

        // All fallible work is complete. Keep document order in each command index.
        self.seen_ids.extend(ids);
        for rule in pending {
            let idx = self.rules.len();
            for cmd in &rule.commands {
                self.by_command.entry(cmd.clone()).or_default().push(idx);
            }
            self.rules.push(rule);
        }
        Ok(())
    }

    /// Number of compiled rules currently loaded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Whether no rules are loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

fn parse_document(yaml: &str) -> Result<RuleFile, LoadError> {
    let file: RuleFile = serde_yaml::from_str(yaml)?;
    if file.version != SCHEMA_VERSION {
        return Err(LoadError::InvalidRule {
            rule_id: "<file>".to_string(),
            message: format!(
                "unsupported schema version {}, expected {SCHEMA_VERSION}",
                file.version
            ),
        });
    }
    Ok(file)
}

/// Whether `path` ends with `.yaml` or `.yml` (case-insensitive).
fn is_yaml_file(path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
}

impl CommandRuleExt for YamlRuleRegistry {
    fn extract_unit(&self, unit: &UnitView, normalizer: &dyn PathNormalizer) -> ExtOutcome {
        let Some(key) = unit.key.as_deref() else {
            return ExtOutcome::Unmatched;
        };
        let lookup = key.to_ascii_lowercase();
        let Some(indices) = self.by_command.get(&lookup) else {
            return ExtOutcome::Unmatched;
        };

        let mut merged_mode: Option<RuleMode> = None;
        let mut collected_ops: Vec<FileOp> = Vec::new();
        let mut opaque_reason: Option<String> = None;

        for &idx in indices {
            let Some(rule) = self.rules.get(idx) else {
                continue;
            };
            if rule.mode == RuleMode::Fallback && unit.handled_by_builtin {
                continue;
            }
            let parsed = parse_args(&unit.args, &rule.options, unit.shell);
            let outcome = match_rule(rule, unit, &parsed);
            if outcome == MatchOutcome::NoMatch {
                continue;
            }

            match run_rule_ops(rule, unit, &parsed, outcome, normalizer) {
                Ok(ops) => {
                    merged_mode = Some(stronger_mode(merged_mode, rule.mode));
                    collected_ops.extend(ops);
                }
                Err(reason) => {
                    opaque_reason.get_or_insert(reason);
                }
            }
        }

        if let Some(reason) = opaque_reason {
            // A matched rule never makes another matching rule's opaque
            // outcome readable.
            ExtOutcome::Opaque { reason }
        } else if let Some(mode) = merged_mode {
            ExtOutcome::Matched {
                mode,
                ops: collected_ops,
            }
        } else {
            ExtOutcome::Unmatched
        }
    }
}

/// Combine two [`RuleMode`]s, preferring `Override > Append > Fallback`.
fn stronger_mode(current: Option<RuleMode>, next: RuleMode) -> RuleMode {
    match (current, next) {
        (Some(RuleMode::Override), _) | (_, RuleMode::Override) => RuleMode::Override,
        (Some(RuleMode::Append), _) | (_, RuleMode::Append) => RuleMode::Append,
        _ => RuleMode::Fallback,
    }
}
