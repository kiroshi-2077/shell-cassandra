//! Only static, input-independent diagnostics may cross the process boundary.

use std::{fmt, process::ExitCode};

#[derive(Debug)]
pub(crate) enum CliError {
    Usage(&'static str),
    #[expect(
        dead_code,
        reason = "DPSK will wire input, conversion and encoding failures"
    )]
    Runtime(&'static str),
    Output,
    Pending(&'static str),
}

impl CliError {
    pub(crate) fn exit_code(&self) -> ExitCode {
        match self {
            Self::Usage(_) => ExitCode::from(2),
            Self::Runtime(_) | Self::Output | Self::Pending(_) => ExitCode::FAILURE,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) | Self::Runtime(message) => f.write_str(message),
            Self::Output => f.write_str("could not write stdout"),
            Self::Pending(step) => write!(f, "analyze is not implemented yet ({step})"),
        }
    }
}
