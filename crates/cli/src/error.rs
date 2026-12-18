//! Only static, input-independent diagnostics may cross the process boundary.

use std::{fmt, process::ExitCode};

#[derive(Debug)]
pub(crate) enum CliError {
    Usage(&'static str),
    Runtime(&'static str),
    Output,
}

impl CliError {
    pub(crate) fn exit_code(&self) -> ExitCode {
        match self {
            Self::Usage(_) => ExitCode::from(2),
            Self::Runtime(_) | Self::Output => ExitCode::FAILURE,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) | Self::Runtime(message) => f.write_str(message),
            Self::Output => f.write_str("could not write stdout"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_follow_the_process_contract() {
        assert_eq!(CliError::Usage("usage").exit_code(), ExitCode::from(2));
        assert_eq!(CliError::Runtime("runtime").exit_code(), ExitCode::FAILURE);
        assert_eq!(CliError::Output.exit_code(), ExitCode::FAILURE);
    }

    #[test]
    fn diagnostics_are_fixed_text() {
        assert_eq!(CliError::Usage("bad input").to_string(), "bad input");
        assert_eq!(CliError::Runtime("read failed").to_string(), "read failed");
        assert_eq!(CliError::Output.to_string(), "could not write stdout");
    }
}
