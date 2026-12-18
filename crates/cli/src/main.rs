//! Shellscope CLI process boundary. See docs/cli.md for the wire contract.

mod args;
mod error;
mod input;
mod report;
mod v1;

use std::io::{self, Read, Write};
use std::process::ExitCode;

use clap::{error::ErrorKind, Parser};

use args::{Action, Cli};
use error::CliError;

#[allow(
    clippy::disallowed_methods,
    reason = "only the CLI entry point owns the standard streams"
)]
fn main() -> ExitCode {
    match run(Cli::try_parse(), io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "shellscope: {error}");
            error.exit_code()
        }
    }
}

fn run(
    cli: Result<Cli, clap::Error>,
    stdin: impl Read,
    mut stdout: impl Write,
) -> Result<(), CliError> {
    let bytes = match cli {
        Ok(Cli {
            action: Action::Analyze(args),
        }) => {
            let (shell, paths) = input::context(&args)?;
            let command = input::read_command(&args.input, stdin)?;
            let report = report::analyze(&command, shell, &paths)?;
            let dto = report::convert(&report)?;
            report::encode(&dto, args.pretty)?
        }
        Err(info)
            if matches!(
                info.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) =>
        {
            info.to_string().into_bytes()
        }
        // Parser errors may include arbitrary argv values, even command text.
        Err(_) => {
            return Err(CliError::Usage(
                "invalid arguments, see shellscope analyze --help",
            ))
        }
    };
    stdout
        .write_all(&bytes)
        .and_then(|()| stdout.flush())
        .map_err(|_| CliError::Output)
}
