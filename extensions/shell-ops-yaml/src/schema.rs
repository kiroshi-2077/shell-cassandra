//! Declarative YAML schema and validation errors for `shell-cassandra-ops-yaml`.

use std::fmt;

use serde::Deserialize;
use shell_cassandra_shell::{Certainty, OpKind, RuleMode, Shell};

/// Supported schema version.
pub const SCHEMA_VERSION: u32 = 1;

/// Error returned while loading or validating YAML rule files.
#[derive(Debug)]
pub enum LoadError {
    /// Underlying filesystem error (from `from_file` / `from_dir`).
    Io(std::io::Error),
    /// YAML syntax or deserialization error.
    Yaml(serde_yaml::Error),
    /// Invalid glob pattern inside `filter_glob`.
    Glob {
        /// Rule identifier containing the bad glob.
        rule_id: String,
        /// Pattern text that failed to compile.
        pattern: String,
        /// Underlying `globset` error.
        source: globset::Error,
    },
    /// Semantic schema validation error (duplicate id, unsupported version, conflicting flags).
    InvalidRule {
        /// Rule identifier (or `"<file>"` for file-level errors).
        rule_id: String,
        /// Human-readable validation message.
        message: String,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error loading YAML rules: {err}"),
            Self::Yaml(err) => write!(f, "YAML parse error: {err}"),
            Self::Glob {
                rule_id,
                pattern,
                source,
            } => write!(f, "rule `{rule_id}` has invalid glob `{pattern}`: {source}"),
            Self::InvalidRule { rule_id, message } => {
                write!(f, "invalid rule `{rule_id}`: {message}")
            }
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Yaml(err) => Some(err),
            Self::Glob { source, .. } => Some(source),
            Self::InvalidRule { .. } => None,
        }
    }
}

impl From<std::io::Error> for LoadError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_yaml::Error> for LoadError {
    fn from(err: serde_yaml::Error) -> Self {
        Self::Yaml(err)
    }
}

/// Top-level YAML rule document.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleFile {
    /// Schema version (must be `1`).
    #[serde(default = "default_version")]
    pub version: u32,
    /// Ordered rule definitions.
    #[serde(default)]
    pub rules: Vec<RuleDef>,
}

const fn default_version() -> u32 {
    SCHEMA_VERSION
}

/// One declarative command rule.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDef {
    /// Globally unique rule identifier (e.g. `"js.prettier.write"`).
    pub id: String,
    /// How this rule merges with `shell-cassandra-shell` built-in operations.
    #[serde(default)]
    pub mode: RuleModeSpec,
    /// Conditions determining whether this rule matches a [`shell_cassandra_shell::UnitView`].
    #[serde(rename = "match")]
    pub matcher: MatchSpec,
    /// Shared option definitions so valued flags are not mistaken for positional file paths.
    #[serde(default)]
    pub options: OptionsSpec,
    /// Operations produced when this rule matches.
    pub ops: Vec<OpRule>,
}

/// Merge mode specifier in YAML.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleModeSpec {
    /// Apply only if built-in rules did not claim the unit.
    #[default]
    Fallback,
    /// Append alongside built-in operations.
    Append,
    /// Replace built-in operations for this unit (requires `RegistryConfig::allow_override`).
    Override,
}

impl From<RuleModeSpec> for RuleMode {
    fn from(spec: RuleModeSpec) -> Self {
        match spec {
            RuleModeSpec::Fallback => Self::Fallback,
            RuleModeSpec::Append => Self::Append,
            RuleModeSpec::Override => Self::Override,
        }
    }
}

/// Shell dialect filter in YAML.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShellSpec {
    /// POSIX shells (`sh`, `bash`, `zsh`).
    Posix,
    /// PowerShell (`powershell`, `pwsh`).
    Powershell,
    /// Windows `cmd.exe`.
    Cmd,
}

impl ShellSpec {
    /// Whether this filter matches `shell`.
    #[must_use]
    pub fn matches(self, shell: Shell) -> bool {
        matches!(
            (self, shell),
            (Self::Posix, Shell::Posix)
                | (Self::Powershell, Shell::PowerShell)
                | (Self::Cmd, Shell::Cmd)
        )
    }
}

/// Matching predicates for a rule.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchSpec {
    /// Normalized command names (`unit.key`) this rule applies to (case-insensitive).
    pub commands: Vec<String>,
    /// Optional shell restriction (empty / omitted means all shells).
    #[serde(default)]
    pub shells: Vec<ShellSpec>,
    /// Optional subcommand names matched against the first positional argument.
    #[serde(default)]
    pub subcommands: Vec<String>,
    /// Match when ANY of these flags is present (`-w`, `--write`).
    #[serde(default)]
    pub any_flag: Vec<String>,
    /// Match only when ALL of these flags are present.
    #[serde(default)]
    pub all_flags: Vec<String>,
    /// Match only when NONE of these flags is present.
    #[serde(default)]
    pub none_flag: Vec<String>,
}

/// Command-level option definitions shared across all extractors in a rule.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionsSpec {
    /// Short option characters that consume a value (e.g. `"oIL"`).
    #[serde(default)]
    pub valued_short: String,
    /// Long or multi-char options that consume the next argument (e.g. `["--config", "-MF"]`).
    #[serde(default)]
    pub valued_long: Vec<String>,
}

/// Operation category in YAML.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpKindSpec {
    /// Content read.
    Read,
    /// Directory listing or metadata stat.
    ListOrStat,
    /// File write / edit / truncate / append.
    Write,
    /// Directory creation.
    CreateDir,
    /// File or directory deletion.
    Delete,
    /// Move / rename source removal.
    MoveSource,
    /// Link target reference.
    LinkTarget,
    /// Permission / ownership / ACL change.
    ChmodOrChown,
    /// Marks the entire unit as an opaque black-box command.
    Opaque,
}

impl OpKindSpec {
    /// Convert to [`OpKind`], returning `None` for [`Self::Opaque`].
    #[must_use]
    pub const fn into_op_kind(self) -> Option<OpKind> {
        match self {
            Self::Read => Some(OpKind::Read),
            Self::ListOrStat => Some(OpKind::ListOrStat),
            Self::Write => Some(OpKind::Write),
            Self::CreateDir => Some(OpKind::CreateDir),
            Self::Delete => Some(OpKind::Delete),
            Self::MoveSource => Some(OpKind::MoveSource),
            Self::LinkTarget => Some(OpKind::LinkTarget),
            Self::ChmodOrChown => Some(OpKind::ChmodOrChown),
            Self::Opaque => None,
        }
    }
}

/// Certainty specifier in YAML.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CertaintySpec {
    /// Operation definitely runs when matched.
    #[default]
    Exact,
    /// Operation may run depending on runtime inputs or flags.
    Possible,
}

impl From<CertaintySpec> for Certainty {
    fn from(spec: CertaintySpec) -> Self {
        match spec {
            CertaintySpec::Exact => Self::Exact,
            CertaintySpec::Possible => Self::Possible,
        }
    }
}

/// Recursive behavior specifier: constant boolean or conditional on flags.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum RecursiveSpec {
    /// Always recursive or never recursive.
    Always(bool),
    /// Recursive when any of the named flags is present.
    IfAnyFlag {
        /// Flags enabling recursive traversal (`["-r", "-R", "--recursive"]`).
        if_any_flag: Vec<String>,
    },
}

impl Default for RecursiveSpec {
    fn default() -> Self {
        Self::Always(false)
    }
}

/// One operation emitted when a rule matches.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpRule {
    /// Kind of operation (or `opaque`).
    pub kind: OpKindSpec,
    /// Path extractor (required for non-`opaque` kinds, omitted for `opaque`).
    #[serde(default)]
    pub extract: Option<ExtractSpec>,
    /// Reason string when `kind: opaque`.
    #[serde(default)]
    pub reason: Option<String>,
    /// Whether extracted directory targets are treated as recursive trees.
    #[serde(default)]
    pub recursive: RecursiveSpec,
    /// Baseline certainty for operations produced by this rule.
    #[serde(default)]
    pub certainty: CertaintySpec,
}

/// Strategy for extracting path arguments from a parsed unit.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExtractSpec {
    /// Positional arguments after option parsing.
    Positional {
        /// Number of leading positionals to skip (e.g. `1` to skip a subcommand).
        #[serde(default)]
        skip: usize,
        /// Optional maximum number of positionals to take after `skip`.
        #[serde(default)]
        take: Option<usize>,
        /// Optional glob filters applied to known positional names (e.g. `["*.c", "*.cpp"]`).
        #[serde(default)]
        filter_glob: Vec<String>,
    },
    /// Only the final positional argument (`ffmpeg ... out.mp4`).
    LastPositional {
        /// Leading positionals to skip before selecting the last one.
        #[serde(default)]
        skip: usize,
    },
    /// Every positional argument except the last (`src1 src2 dst` -> `src1`, `src2`).
    AllButLastPositional {
        /// Leading positionals to skip.
        #[serde(default)]
        skip: usize,
    },
    /// Values attached to specific short flags, long flags, or `key=` prefixes.
    /// Short and long flags automatically consume values, even if omitted from `options`.
    FlagValue {
        /// Single-letter short flags (e.g. `["o"]`).
        #[serde(default)]
        short: Vec<char>,
        /// Long or multi-char flags (e.g. `["--output", "-MF"]`).
        #[serde(default)]
        long: Vec<String>,
        /// `key=` prefixes (e.g. `["of="]`).
        #[serde(default)]
        kv_prefix: Vec<String>,
    },
    /// Implicit current working directory (`.`).
    Cwd,
    /// Fixed convention paths relative to the command's working directory.
    Fixed {
        /// Literal path list (e.g. `["package.json", "node_modules"]`).
        paths: Vec<String>,
    },
}
