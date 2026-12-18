// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Static filesystem-operation analyzer for POSIX (`sh`, `bash`, `zsh`),
//! PowerShell (`powershell`, `pwsh`), and Windows `cmd.exe` command lines.
//!
//! [`analyze_ops`] and [`analyze_ops_with`] parse a shell command with its real
//! tree-sitter grammar, unwrap wrappers (`sudo`, `env`, `xargs`, `find -exec`),
//! follow nested shells (`bash -c`, `eval`, `cmd /c`, `powershell -Command`),
//! track working-directory changes (`cd`), and optionally decode inline scripts
//! (`python3 -c`, `node -e`, `ruby -e`, `perl -e` via `shell-cassandra-code`).
//!
//! Everything runs purely statically with zero filesystem or environment I/O:
//! paths are resolved purely by spelling against the caller-supplied [`Paths`].
//! External rule engines (such as a declarative YAML registry) plug in via
//! [`CommandRuleExt`].

mod analysis;
mod brace;
mod classes;
mod cmd;
mod detect;
mod dotglob;
mod effect;
mod extended;
mod fish;
mod gitbash;
mod inline;
mod launch;
mod longs;
mod ops;
mod path;
mod posix;
mod powershell;
mod program;
mod sed;
mod source_text;
mod startup;
mod tangled;
mod targets;
mod trimmed;
mod unit;
mod values;
mod zipopt;

pub use ops::{
    ArgView, Certainty, CommandRuleExt, Coverage, Executor, ExtOutcome, FileOp, OpKind, OpsReport,
    PathNormalizer, PipelineStage, RuleMode, TargetPath, UnitView, UnknownUnit,
};
pub use shell_cassandra_core::{Link, Links, Paths};

/// The shell that runs the line, whose grammar splits it.
///
/// `#[non_exhaustive]`: a shell with a grammar of its own may be added, so a
/// caller's `match` needs a fallback arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Shell {
    /// `sh`, `bash`, `zsh` and the shells that share their syntax.
    Posix,
    /// Windows PowerShell and PowerShell 7 (`pwsh`).
    PowerShell,
    /// The Windows command prompt (`cmd.exe`).
    Cmd,
}

impl Shell {
    /// The shell a program runs lines in, by its name or path (`$SHELL`,
    /// `/bin/zsh`, `pwsh.exe`): the POSIX shells, PowerShell and cmd.
    #[must_use]
    pub fn for_program(program: &str) -> Option<Self> {
        let name = program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program)
            .to_ascii_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        match name {
            "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash" | "yash" => Some(Self::Posix),
            "powershell" | "pwsh" => Some(Self::PowerShell),
            "cmd" => Some(Self::Cmd),
            _ => None,
        }
    }
}

/// Coverage impact of a parser or inline-reader notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Problem {
    /// Extraction limit exceeded or unanalyzable execution (e.g. downloaded script).
    Opaque,
    /// Unmodeled syntax, dynamic target, or partial inline analysis.
    Unknown,
}

/// Statically extract the filesystem operations (`Read`, `ListOrStat`, `Write`,
/// `CreateDir`, `Delete`, `MoveSource`, `LinkTarget`, `ChmodOrChown`) that
/// `command` performs when run by `shell` under `paths`.
/// Static SSH commands are analyzed one hop deep as POSIX shell text.
/// Check [`FileOp::executor`] before interpreting a path on the local machine.
#[must_use = "the ops report holds the extracted file operations and coverage"]
pub fn analyze_ops(command: &str, shell: Shell, paths: &Paths) -> OpsReport {
    analysis::analyze(command, shell, paths, None)
}

/// As [`analyze_ops`], additionally invoking an external [`CommandRuleExt`]
/// (such as a declarative YAML rule engine) for parsed command units.
#[must_use = "the ops report holds the extracted file operations and coverage"]
pub fn analyze_ops_with(
    command: &str,
    shell: Shell,
    paths: &Paths,
    ext: &dyn CommandRuleExt,
) -> OpsReport {
    analysis::analyze(command, shell, paths, Some(ext))
}
