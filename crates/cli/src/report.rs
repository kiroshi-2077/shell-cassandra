//! Adapter boundary between the engine, the v1 data model and UTF-8 output.

use shellscope_shell::{OpsReport, Paths, Shell};

use crate::error::CliError;
use crate::v1::Report;

/// The only engine entry point for this command.
pub(crate) fn analyze(
    _command: &str,
    _shell: Shell,
    _paths: &Paths,
) -> Result<OpsReport, CliError> {
    // TODO(DPSK): delegate once to shellscope_shell::analyze_ops.
    Err(CliError::Pending("static analysis"))
}

/// Convert the final merged report without reordering or reinterpreting it.
pub(crate) fn convert(_report: &OpsReport) -> Result<Report<'_>, CliError> {
    // TODO(DPSK): explicitly map every field and reject unsupported variants.
    Err(CliError::Pending("schema v1 conversion"))
}

/// Buffer one JSON object and its terminating LF before touching stdout.
pub(crate) fn encode(_report: &Report<'_>, _pretty: bool) -> Result<Vec<u8>, CliError> {
    // TODO(DPSK): select compact or pretty serde_json encoding.
    Err(CliError::Pending("JSON encoding"))
}
