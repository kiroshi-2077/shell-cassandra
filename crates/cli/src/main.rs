//! Shell Cassandra CLI process boundary. See docs/cli.md for the wire contract.

mod args;
mod compact;
mod error;
mod human;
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
            let _ = writeln!(io::stderr().lock(), "shell-cassandra: {error}");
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
            let report = report::analyze(&command, shell, &paths);
            let dto = report::convert(&report)?;
            if args.verbose {
                report::encode(&dto, args.pretty)?
            } else {
                let summary = compact::summarize(&dto);
                if args.human {
                    human::render(&summary)
                } else {
                    report::encode(&summary, args.pretty)?
                }
            }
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
                "invalid arguments, see shell-cassandra analyze --help",
            ))
        }
    };
    stdout
        .write_all(&bytes)
        .and_then(|()| stdout.flush())
        .map_err(|_| CliError::Output)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::{self, Read, Write};
    use std::rc::Rc;

    use clap::Parser;

    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(args)
    }

    fn counting_reader(consumed: &Rc<Cell<usize>>, bytes: usize) -> CountingReader {
        CountingReader {
            remaining: bytes,
            consumed: Rc::clone(consumed),
        }
    }

    #[test]
    #[allow(
        clippy::disallowed_macros,
        reason = "asserts the version that clap reports for this package"
    )]
    fn help_and_version_are_text_on_stdout_without_reading_stdin() {
        let invocations: &[&[&str]] = &[
            &["shell-cassandra", "--help"],
            &["shell-cassandra", "--version"],
            &["shell-cassandra", "analyze", "--help"],
            &["shell-cassandra", "analyze", "--version"],
        ];
        for argv in invocations {
            let consumed = Rc::new(Cell::new(0));
            let mut stdout = Vec::new();
            let result = run(parse(argv), counting_reader(&consumed, 8), &mut stdout);
            assert!(result.is_ok(), "{argv:?} failed: {result:?}");
            assert!(!stdout.is_empty(), "{argv:?} printed nothing");
            assert_eq!(consumed.get(), 0, "{argv:?} read stdin");
            let text = String::from_utf8(stdout).unwrap();
            assert!(
                text.ends_with('\n'),
                "{argv:?} output is not newline-terminated"
            );
            if argv.contains(&"--help") {
                assert!(text.contains("Usage: shell-cassandra"), "{argv:?}: {text}");
            } else {
                assert!(text.contains(env!("CARGO_PKG_VERSION")), "{argv:?}: {text}");
                assert!(text.starts_with("shell-cassandra"), "{argv:?}: {text}");
            }
        }
    }

    #[test]
    fn a_command_analysis_never_reads_stdin() {
        let consumed = Rc::new(Cell::new(0));
        let mut stdout = Vec::new();
        let cli = parse(&["shell-cassandra", "analyze", "--command", "cat a"]);
        run(cli, counting_reader(&consumed, 8), &mut stdout).unwrap();
        assert_eq!(consumed.get(), 0);
        let value: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
        assert_eq!(value["schema_version"], 2);
        assert_eq!(value["coverage"], "complete");
    }

    #[test]
    fn malformed_arguments_become_a_fixed_usage_diagnostic() {
        let mut stdout = Vec::new();
        let error = run(
            parse(&[
                "shell-cassandra",
                "analyze",
                "--unknown",
                "synthetic-secret",
            ]),
            io::empty(),
            &mut stdout,
        )
        .unwrap_err();
        assert!(matches!(error, CliError::Usage(_)));
        assert_eq!(
            error.to_string(),
            "invalid arguments, see shell-cassandra analyze --help"
        );
        assert!(!error.to_string().contains("synthetic-secret"));
        assert!(stdout.is_empty());
    }

    #[test]
    fn a_read_failure_is_a_runtime_error_with_no_json() {
        let mut stdout = Vec::new();
        let cli = parse(&["shell-cassandra", "analyze", "--stdin"]);
        let error = run(cli, FailingReader, &mut stdout).unwrap_err();
        assert!(matches!(error, CliError::Runtime(_)));
        assert!(stdout.is_empty());
    }

    #[test]
    fn a_write_failure_is_an_output_error() {
        let cli = parse(&["shell-cassandra", "analyze", "--command", "cat a"]);
        let error = run(cli, io::empty(), FailingWriter).unwrap_err();
        assert!(matches!(error, CliError::Output));
    }

    #[test]
    fn a_flush_failure_is_an_output_error() {
        let cli = parse(&["shell-cassandra", "analyze", "--command", "cat a"]);
        let mut writer = FlushFails { bytes: Vec::new() };
        let error = run(cli, io::empty(), &mut writer).unwrap_err();
        assert!(matches!(error, CliError::Output));
        assert!(!writer.bytes.is_empty());
    }

    struct CountingReader {
        remaining: usize,
        consumed: Rc<Cell<usize>>,
    }

    impl Read for CountingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let count = buf.len().min(self.remaining);
            if count == 0 {
                return Ok(0);
            }
            buf[..count].fill(b'x');
            self.remaining -= count;
            self.consumed.set(self.consumed.get() + count);
            Ok(count)
        }
    }

    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("injected read failure"))
        }
    }

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("injected write failure"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct FlushFails {
        bytes: Vec<u8>,
    }

    impl Write for FlushFails {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("injected flush failure"))
        }
    }
}
