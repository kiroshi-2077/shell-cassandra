//! JSON schema v1. Borrow text from the merged report. All fields of the
//! selected variant are present, including null options and empty arrays.

#![expect(
    dead_code,
    reason = "DPSK will construct these types in report::convert"
)]

use serde::Serialize;

/// Protocol version, independent of the Cargo package version.
pub(crate) const SCHEMA_VERSION: u32 = 1;

/// One successful analysis. No additional copy of the command.
#[derive(Serialize)]
pub(crate) struct Report<'a> {
    /// Always `SCHEMA_VERSION`.
    pub schema_version: u32,
    /// Overall static coverage.
    pub coverage: Coverage,
    /// Engine ops in their original order.
    pub operations: Vec<Operation<'a>>,
    /// Final merged unit table, indexed from zero.
    pub units: Vec<Unit<'a>>,
    /// Gaps in enumeration, referencing the same table.
    pub unknown_units: Vec<UnknownUnit<'a>>,
    /// Number of skipped non-file targets.
    pub non_file_ops: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Coverage {
    Complete,
    Partial,
    Opaque,
}

#[derive(Serialize)]
pub(crate) struct Operation<'a> {
    /// Execution location, also recorded for redirects.
    pub executor: Executor<'a>,
    /// Filesystem effect.
    pub op: OpKind,
    /// Target in the executor's namespace.
    pub target: TargetPath<'a>,
    /// Confidence in the effect, independent of target resolution.
    pub certainty: Certainty,
    /// Index into units, null for shell redirects.
    pub source_unit: Option<usize>,
    /// Original operand or the unbounded reason. May contain secrets.
    pub raw_arg: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OpKind {
    Read,
    ListOrStat,
    Write,
    CreateDir,
    Delete,
    MoveSource,
    LinkTarget,
    ChmodOrChown,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Certainty {
    Possible,
    Exact,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum TargetPath<'a> {
    Exact {
        /// Concrete path with the engine's spelling, including any "..".
        path: &'a str,
    },
    Glob {
        /// Fixed parent.
        base: &'a str,
        /// Pattern relative to base.
        pattern: &'a str,
        /// Whether the match descends recursively.
        recursive: bool,
    },
    Tree {
        /// Traversal or mutation root.
        root: &'a str,
        /// Whether links below the root are followed.
        follows_links: bool,
    },
    Dynamic {
        /// Unresolved expression, possibly including a relative directory.
        raw: &'a str,
        /// Known working directory, null when unresolved.
        cwd: Option<&'a str>,
    },
    Unbounded {
        /// Why no bounded target can be given.
        reason: &'a str,
    },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Executor<'a> {
    Local,
    Ssh {
        /// Reported host, alias or address.
        host: &'a str,
        /// Explicit login, null if absent.
        user: Option<&'a str>,
        /// Explicit port, null if absent.
        port: Option<u16>,
    },
    Unknown,
}

#[derive(Serialize)]
pub(crate) struct Unit<'a> {
    /// Where this program runs.
    pub executor: Executor<'a>,
    /// This element's zero-based position in units.
    pub unit_index: usize,
    /// Grammar that parsed this unit.
    pub shell: Dialect,
    /// Program word after unwrapping.
    pub program: &'a str,
    /// Normalized name when known.
    pub key: Option<&'a str>,
    /// Arguments after wrapper options, in order.
    pub args: Vec<ArgView<'a>>,
    /// Directory after a change, null for the executor's starting directory.
    pub dir: Option<ArgView<'a>>,
    /// Alternative directories, with the same null convention as dir.
    pub other_dirs: Vec<Option<ArgView<'a>>>,
    /// Stripped wrappers in engine order.
    pub wrappers: &'a [String],
    /// Pipeline position, null outside a pipeline.
    pub stage: Option<PipelineStage>,
    /// Whether built-in rules recognized the file semantics.
    pub handled_by_builtin: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Dialect {
    Posix,
    #[serde(rename = "powershell")]
    PowerShell,
    Cmd,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum ArgView<'a> {
    /// Static value.
    Known { text: &'a str },
    /// Runtime-dependent value as reported.
    Unknown { text: &'a str },
    /// Mixed source text, preserving quotes.
    Template { text: &'a str },
    /// Value from an earlier pipeline stage.
    Input,
    /// PowerShell $null, distinct from JSON null.
    Null,
}

#[derive(Serialize)]
pub(crate) struct PipelineStage {
    /// One-based pipeline number.
    pub pipeline: usize,
    /// Zero-based stage within this pipeline.
    pub index: usize,
}

#[derive(Serialize)]
pub(crate) struct UnknownUnit<'a> {
    /// Index into units, which also identifies the executor.
    pub unit_index: usize,
    /// Reported program word.
    pub program: &'a str,
    /// Normalized name when known.
    pub key: Option<&'a str>,
    /// Why enumeration was incomplete.
    pub reason: &'a str,
}
