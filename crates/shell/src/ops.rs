//! Public file-operation model and extension contracts.

use std::path::PathBuf;
use std::sync::Arc;

use crate::Shell;

/// Where a command or redirect runs, as requested by the command line.
/// No host configuration or login is consulted.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Executor {
    /// The shell supplied by the caller.
    Local,
    /// A command sent to a single SSH destination.
    Ssh {
        /// Host name, alias or address supplied to SSH.
        host: Arc<str>,
        /// Explicit login name, if present.
        user: Option<Arc<str>>,
        /// Explicit destination port, if present.
        port: Option<u16>,
    },
    /// Reserved for operations whose execution location cannot be determined.
    Unknown,
}

/// Where a unit sits in a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct PipelineStage {
    /// The pipeline's number in the line, from 1.
    pub pipeline: usize,
    /// The stage in it, from 0.
    pub index: usize,
}

/// Kind of filesystem operation performed by a command unit or redirect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum OpKind {
    /// Reads file contents (`cat`, `grep`, `<`, copy/archive sources).
    Read,
    /// Lists a directory, checks metadata, or changes working directory (`ls`, `stat`, `find`, `cd`).
    ListOrStat,
    /// Writes, appends, truncates, edits, or unpacks into a file or folder.
    Write,
    /// Creates a directory (`mkdir`, `md`, `New-Item -ItemType Directory`).
    CreateDir,
    /// Deletes files or directories (`rm`, `unlink`, `find -delete`, `Remove-Item`).
    Delete,
    /// Removes a source path by moving or renaming it (`mv`, `rename`).
    MoveSource,
    /// Points a newly created link at a target path (`ln`, `mklink`).
    LinkTarget,
    /// Modifies permissions, ownership, or ACLs (`chmod`, `chown`, `icacls`, `Set-Acl`).
    ChmodOrChown,
}

/// Confidence level of a statically extracted [`FileOp`].
///
/// Ordered so `Possible < Exact`, allowing deduplication to keep the strongest
/// certainty and scope guards to clamp certainty down to `Possible`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Certainty {
    /// Operation may occur only under an unread flag, fallback `cd`, or ambiguous copy target.
    Possible,
    /// Operation is definitely attempted under the parsed command semantics.
    Exact,
}

/// Normalized target affected by a [`FileOp`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TargetPath {
    /// One concrete absolute path (preserving `..` components, as the OS opens it).
    Exact(PathBuf),
    /// Shell or utility wildcard pattern rooted at `base`.
    Glob {
        /// Fixed parent directory where expansion begins.
        base: PathBuf,
        /// Wildcard pattern relative to `base`.
        pattern: String,
        /// Whether matching descends recursively into subdirectories (`del /s`, `Remove-Item -Recurse`).
        recursive: bool,
    },
    /// Recursive directory tree rooted at `root`.
    Tree {
        /// Root directory of the traversal or mutation.
        root: PathBuf,
        /// Whether the operation follows symbolic links below `root`.
        follows_links: bool,
    },
    /// Path that cannot be statically resolved (`$VAR`, `$(...)`, `%X%`, `~otheruser`).
    Dynamic {
        /// Unresolved expression, including a known relative directory over SSH.
        /// [`FileOp::raw_arg`] preserves the operand without the directory.
        raw: String,
        /// Resolved working directory where the dynamic expression runs, when known.
        cwd: Option<PathBuf>,
    },
    /// Unbounded operation that can affect arbitrary paths on disk (`tar -xP`, `cpio -i`).
    Unbounded {
        /// Explanation of why the target is unbounded.
        reason: String,
    },
}

/// One extracted filesystem operation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FileOp {
    /// Execution environment, including for redirects without a source unit.
    pub executor: Executor,
    /// Operation category.
    pub op: OpKind,
    /// Target path, pattern, tree, or dynamic expression.
    pub target: TargetPath,
    /// Whether the operation is definite or conditional/possible.
    pub certainty: Certainty,
    /// Zero-based index into [`OpsReport::units`], or `None` for a shell redirect.
    pub source_unit: Option<usize>,
    /// The argument text this operation came from; for an `Unbounded` target
    /// this is its reason.
    pub raw_arg: String,
}

impl FileOp {
    /// Construct a local operation. Extensions inherit the matching unit's
    /// execution environment when their results are merged.
    #[must_use]
    pub fn new(
        op: OpKind,
        target: TargetPath,
        certainty: Certainty,
        source_unit: Option<usize>,
        raw_arg: impl Into<String>,
    ) -> Self {
        Self {
            executor: Executor::Local,
            op,
            target,
            certainty,
            source_unit,
            raw_arg: raw_arg.into(),
        }
    }
}

/// Public read-only view of one command argument in a [`UnitView`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ArgView {
    /// Literal value known statically.
    Known(String),
    /// Value only known at run time (`$VAR`, `$(...)`, `%X%`).
    Unknown(String),
    /// Argument as written, with literal text and runtime expansions
    /// (quotes included).
    Template(String),
    /// Input handed from an earlier pipeline stage (`xargs`, `$_`).
    Input,
    /// PowerShell `$null`.
    Null,
}

impl ArgView {
    /// Returns the static string if this argument is [`ArgView::Known`].
    #[must_use]
    pub fn known(&self) -> Option<&str> {
        match self {
            Self::Known(text) => Some(text),
            Self::Unknown(_) | Self::Template(_) | Self::Input | Self::Null => None,
        }
    }

    /// Returns the argument text or raw source representation.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Known(text) | Self::Unknown(text) | Self::Template(text) => text,
            Self::Input => "<input>",
            Self::Null => "$null",
        }
    }
}

/// Public read-only view of one parsed command unit, passed to [`CommandRuleExt`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnitView {
    /// Environment executing this program. The SSH client itself remains local.
    pub executor: Executor,
    /// Zero-based index in [`OpsReport::units`]. During an extension callback
    /// indices are relative to the current invocation until reports are merged.
    pub unit_index: usize,
    /// Shell grammar that parsed this unit.
    pub shell: Shell,
    /// Program word as written after wrappers were removed.
    pub program: String,
    /// Normalized program name when statically known (e.g. `"rm"` for `"/bin/RM"`).
    pub key: Option<String>,
    /// Arguments after wrapper options.
    pub args: Vec<ArgView>,
    /// Working directory established by an earlier `cd`; `None` is the
    /// starting directory of this executor (unknown over SSH). A directory
    /// only known when it runs is an
    /// [`ArgView::Unknown`] or [`ArgView::Template`], not a path.
    pub dir: Option<ArgView>,
    /// The other folders the unit may run in besides [`Self::dir`]
    /// (`cd` may have failed, a loop may run it again), each a possible
    /// location.
    pub other_dirs: Vec<Option<ArgView>>,
    /// Wrappers stripped from the front of this unit (`sudo`, `env`, `xargs`, `find`).
    pub wrappers: Vec<String>,
    /// Position in a pipeline, when part of one.
    pub stage: Option<PipelineStage>,
    /// Whether built-in rules recognized this unit's file semantics before
    /// the extension ran.
    pub handled_by_builtin: bool,
}

/// A command unit whose file effects could not be statically enumerated.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct UnknownUnit {
    /// Zero-based index into [`OpsReport::units`].
    pub unit_index: usize,
    /// Program word as written.
    pub program: String,
    /// Normalized program name when known.
    pub key: Option<String>,
    /// Reason static enumeration was incomplete or impossible.
    pub reason: String,
}

/// Overall static coverage quality of an [`OpsReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Coverage {
    /// Every parsed unit and redirect was understood by built-in or extension rules.
    Complete,
    /// Some units had unknown or opaque file effects; [`OpsReport::ops`] is a lower bound.
    Partial,
    /// The command line had unreadable syntax, dynamic programs, or unbounded file effects.
    Opaque,
}

/// Complete static file-operation analysis returned by [`crate::analyze_ops`] and
/// [`crate::analyze_ops_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OpsReport {
    /// Extracted and deduplicated file operations.
    pub ops: Vec<FileOp>,
    /// Count of non-file operations skipped from `ops` (`/dev/null`, `NUL`, `$null`, `Env:`).
    pub non_file_ops: usize,
    /// Local units in walk order followed by each SSH command's units in order.
    pub units: Vec<UnitView>,
    /// Units whose file impact could not be statically determined.
    pub unknown_units: Vec<UnknownUnit>,
    /// Overall static coverage quality.
    pub coverage: Coverage,
}

/// Resolves raw arguments from an extension rule into normalized [`TargetPath`]s.
pub trait PathNormalizer {
    /// Resolve `arg` written from `dir` under `shell`.
    ///
    /// `dir` is `Some` for the unit's working directory ([`UnitView::dir`]),
    /// including a directory known only when it runs; `None` is the caller's
    /// working directory locally or an unknown starting directory over SSH.
    /// An unknown directory gives a dynamic target for relative paths.
    ///
    /// Returns `None` for non-file targets (`/dev/null`, `NUL`, `$null`, PowerShell session drives).
    fn resolve(
        &self,
        dir: Option<&ArgView>,
        arg: &ArgView,
        shell: Shell,
        recursive: bool,
    ) -> Option<TargetPath>;
}

/// How operations returned by an extension rule merge with built-in results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleMode {
    /// Apply only when built-in rules did not claim the unit.
    Fallback,
    /// Append extension operations alongside built-in operations.
    Append,
    /// Replace built-in operations emitted for this unit.
    Override,
}

/// Result produced by [`CommandRuleExt::extract_unit`] for one [`UnitView`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExtOutcome {
    /// No extension rule matched this unit.
    Unmatched,
    /// One or more extension rules matched and produced file operations.
    Matched {
        /// Merge strategy against built-in operations for this unit.
        mode: RuleMode,
        /// Extracted file operations.
        ops: Vec<FileOp>,
    },
    /// Extension explicitly classified this unit as an opaque black-box command.
    Opaque {
        /// Human-readable reason why file impact is opaque.
        reason: String,
    },
}

/// Extension trait for plugging an external rule engine (e.g., YAML rules) into
/// [`crate::analyze_ops_with`].
pub trait CommandRuleExt {
    /// Inspect one parsed unit and optionally extract additional file operations.
    fn extract_unit(&self, unit: &UnitView, normalizer: &dyn PathNormalizer) -> ExtOutcome;
}
