//! The only source of analysis context is the caller's arguments.

use std::io::Read;

use shellscope_shell::{Paths, Shell};

use crate::args::{AnalyzeArgs, Input};
use crate::error::CliError;

#[expect(dead_code, reason = "DPSK will use this bound for both input sources")]
pub(crate) const MAX_COMMAND_BYTES: usize = 64 * 1024;

/// Read one complete command, limiting the read before UTF-8 decoding.
pub(crate) fn read_command(_input: &Input, _stdin: impl Read) -> Result<String, CliError> {
    // TODO(DPSK): bound stdin, preserve newlines and validate both input sources.
    Err(CliError::Pending("command input"))
}

/// Prepare the engine's dialect and lexical path context without host lookups.
pub(crate) fn context(_args: &AnalyzeArgs) -> Result<(Shell, Paths), CliError> {
    // TODO(DPSK): map the dialect, validate directories and default the root list.
    Err(CliError::Pending("analysis context"))
}
