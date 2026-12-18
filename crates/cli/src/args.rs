//! Process syntax only. No shell expansion or host-derived defaults.

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Statically analyze shell text without executing it.
#[derive(Parser)]
#[command(
    name = "shell-cassandra",
    version,
    propagate_version = true,
    disable_help_subcommand = true
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub action: Action,
}

#[derive(Subcommand)]
pub(crate) enum Action {
    /// Predict filesystem operations for one command (JSON schema v1).
    Analyze(AnalyzeArgs),
}

#[derive(Args)]
pub(crate) struct AnalyzeArgs {
    /// Grammar for the input command.
    #[arg(long, value_enum, default_value = "posix")]
    pub shell: Dialect,

    /// Starting working directory.
    #[arg(long, value_name = "DIR", default_value = "/work")]
    pub cwd: String,

    /// Home directory for expansion.
    #[arg(long, value_name = "DIR", default_value = "/home/local")]
    pub home: String,

    /// Workspace root. Repeat for additional roots. Defaults to the effective cwd.
    #[arg(long = "workspace", value_name = "DIR")]
    pub workspaces: Vec<String>,

    #[command(flatten)]
    pub input: Input,

    /// Indent the JSON report.
    #[arg(long)]
    pub pretty: bool,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
pub(crate) struct Input {
    /// One UTF-8 command, up to 65536 bytes. Use --command=-... for a leading dash.
    #[arg(long, value_name = "TEXT")]
    pub command: Option<String>,

    /// Read one UTF-8 command through EOF, up to 65536 bytes, preserving newlines.
    #[arg(long)]
    pub stdin: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Dialect {
    Posix,
    #[value(name = "powershell")]
    PowerShell,
    Cmd,
}
