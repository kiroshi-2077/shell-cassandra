//! The only source of analysis context is the caller's arguments.

use std::io::Read;

use shell_cassandra_shell::{Paths, Shell};

use crate::args::{AnalyzeArgs, Dialect, Input};
use crate::error::CliError;

/// Top-level command budget of the analyzer, in UTF-8 bytes.
pub(crate) const MAX_COMMAND_BYTES: usize = 64 * 1024;

/// Read one complete command, limiting the read before UTF-8 decoding.
pub(crate) fn read_command(input: &Input, mut stdin: impl Read) -> Result<String, CliError> {
    let bytes = match input {
        Input {
            command: Some(command),
            stdin: false,
        } => command.as_bytes().to_vec(),
        Input {
            command: None,
            stdin: true,
        } => {
            let mut bytes = Vec::with_capacity(MAX_COMMAND_BYTES + 1);
            let mut limited = stdin.by_ref().take(MAX_COMMAND_BYTES as u64 + 1);
            limited
                .read_to_end(&mut bytes)
                .map_err(|_| CliError::Runtime("could not read command from stdin"))?;
            bytes
        }
        // clap's input group rejects these before analysis; direct callers of
        // this function still get a clean usage error.
        _ => return Err(CliError::Usage("exactly one input source is required")),
    };
    if bytes.len() > MAX_COMMAND_BYTES {
        return Err(CliError::Usage("command input exceeds 65536 bytes"));
    }
    let command = String::from_utf8(bytes)
        .map_err(|_| CliError::Usage("command input is not valid UTF-8"))?;
    if command.contains('\0') {
        return Err(CliError::Usage("command input contains a NUL byte"));
    }
    if command.trim().is_empty() {
        return Err(CliError::Usage("command input is empty or blank"));
    }
    Ok(command)
}

/// Prepare the engine's dialect and lexical path context without host lookups.
pub(crate) fn context(args: &AnalyzeArgs) -> Result<(Shell, Paths), CliError> {
    let shell = match args.shell {
        Dialect::Posix => Shell::Posix,
        Dialect::PowerShell => Shell::PowerShell,
        Dialect::Cmd => Shell::Cmd,
    };
    if args.cwd.trim().is_empty() {
        return Err(CliError::Usage("--cwd must not be blank"));
    }
    if args.home.trim().is_empty() {
        return Err(CliError::Usage("--home must not be blank"));
    }
    let workspaces = if args.workspaces.is_empty() {
        vec![args.cwd.clone()]
    } else {
        for workspace in &args.workspaces {
            if workspace.trim().is_empty() {
                return Err(CliError::Usage("--workspace must not be blank"));
            }
        }
        args.workspaces.clone()
    };
    let paths = Paths::new(args.cwd.clone(), args.home.clone(), workspaces);
    Ok((shell, paths))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ffi::OsStr;
    use std::io::{self, Read};
    use std::path::Path;
    use std::rc::Rc;

    use super::*;

    fn argv(text: &str) -> Input {
        Input {
            command: Some(text.to_owned()),
            stdin: false,
        }
    }

    fn piped() -> Input {
        Input {
            command: None,
            stdin: true,
        }
    }

    fn usage_message(result: Result<String, CliError>) -> &'static str {
        match result {
            Err(CliError::Usage(message)) => message,
            other => panic!("expected usage error, got {other:?}"),
        }
    }

    fn args(shell: Dialect, cwd: &str, home: &str, workspaces: &[&str]) -> AnalyzeArgs {
        AnalyzeArgs {
            shell,
            cwd: cwd.to_owned(),
            home: home.to_owned(),
            workspaces: workspaces.iter().map(|root| (*root).to_owned()).collect(),
            input: argv("true"),
            pretty: false,
            verbose: false,
            human: false,
        }
    }

    /// Assert that a path kept the caller's exact spelling, not a normalized form.
    fn assert_spelling(path: &Path, expected: &str) {
        assert_eq!(path.as_os_str(), OsStr::new(expected));
    }

    /// The workspace roots exactly as spelled, for comparison with raw inputs.
    fn workspace_spellings(paths: &Paths) -> Vec<&OsStr> {
        paths
            .workspaces
            .iter()
            .map(|workspace| workspace.as_os_str())
            .collect()
    }

    fn assert_workspace_spellings(paths: &Paths, expected: &[&str]) {
        assert_eq!(
            workspace_spellings(paths),
            expected.iter().copied().map(OsStr::new).collect::<Vec<_>>()
        );
    }

    #[test]
    fn argv_accepts_the_full_budget() {
        for length in [1, MAX_COMMAND_BYTES - 1, MAX_COMMAND_BYTES] {
            let text = "a".repeat(length);
            assert_eq!(read_command(&argv(&text), io::empty()).unwrap(), text);
        }
    }

    #[test]
    fn stdin_accepts_the_full_budget() {
        for length in [1, MAX_COMMAND_BYTES - 1, MAX_COMMAND_BYTES] {
            let text = "a".repeat(length);
            let read = read_command(&piped(), text.as_bytes()).unwrap();
            assert_eq!(read.len(), length);
            assert_eq!(read, text);
        }
    }

    #[test]
    fn argv_rejects_the_first_byte_over_budget() {
        let text = "a".repeat(MAX_COMMAND_BYTES + 1);
        assert_eq!(
            usage_message(read_command(&argv(&text), io::empty())),
            "command input exceeds 65536 bytes"
        );
    }

    #[test]
    fn stdin_rejects_the_first_byte_over_budget() {
        let text = "a".repeat(MAX_COMMAND_BYTES + 1);
        assert_eq!(
            usage_message(read_command(&piped(), text.as_bytes())),
            "command input exceeds 65536 bytes"
        );
    }

    #[test]
    fn multibyte_boundaries_count_bytes_for_both_sources() {
        // 2-byte, 3-byte and 4-byte scalar values at their byte limits.
        let cases = [
            ("é".repeat(MAX_COMMAND_BYTES / 2), 2),
            ("日".repeat(MAX_COMMAND_BYTES / 3), 3),
            ("😀".repeat(MAX_COMMAND_BYTES / 4), 4),
        ];
        for (text, width) in cases {
            assert_eq!(text.len(), MAX_COMMAND_BYTES - MAX_COMMAND_BYTES % width);
            assert!(read_command(&argv(&text), io::empty()).is_ok());
            assert!(read_command(&piped(), text.as_bytes()).is_ok());
            let padded = format!("{text}{}", "x".repeat(MAX_COMMAND_BYTES - text.len()));
            assert_eq!(padded.len(), MAX_COMMAND_BYTES);
            assert!(read_command(&argv(&padded), io::empty()).is_ok());
            assert!(read_command(&piped(), padded.as_bytes()).is_ok());
            let over = format!("{padded}x");
            assert_eq!(
                usage_message(read_command(&argv(&over), io::empty())),
                "command input exceeds 65536 bytes"
            );
            assert_eq!(
                usage_message(read_command(&piped(), over.as_bytes())),
                "command input exceeds 65536 bytes"
            );
        }
    }

    #[test]
    fn multiline_text_is_preserved() {
        let text = "  cat a\r\ncat b\n\t";
        assert_eq!(read_command(&argv(text), io::empty()).unwrap(), text);
        assert_eq!(read_command(&piped(), text.as_bytes()).unwrap(), text);
    }

    #[test]
    fn nul_is_rejected_for_both_sources() {
        let text = "cat a\0b";
        assert_eq!(
            usage_message(read_command(&argv(text), io::empty())),
            "command input contains a NUL byte"
        );
        assert_eq!(
            usage_message(read_command(&piped(), text.as_bytes())),
            "command input contains a NUL byte"
        );
    }

    #[test]
    fn empty_and_whitespace_only_are_rejected_for_both_sources() {
        for text in ["", " ", "\t\r\n", "\u{00a0}", "\u{3000}\n"] {
            let expected = "command input is empty or blank";
            assert_eq!(
                usage_message(read_command(&argv(text), io::empty())),
                expected
            );
            assert_eq!(
                usage_message(read_command(&piped(), text.as_bytes())),
                expected
            );
        }
    }

    #[test]
    fn a_bom_is_not_stripped() {
        let text = "\u{feff}cat a";
        assert_eq!(read_command(&argv(text), io::empty()).unwrap(), text);
        assert_eq!(read_command(&piped(), text.as_bytes()).unwrap(), text);
    }

    #[test]
    fn a_truncated_multibyte_character_at_the_budget_is_invalid_utf8() {
        let mut bytes = vec![b'a'; MAX_COMMAND_BYTES - 1];
        bytes.push(0xc3);
        assert_eq!(
            usage_message(read_command(&piped(), bytes.as_slice())),
            "command input is not valid UTF-8"
        );
        bytes.pop();
        assert_eq!(
            read_command(&piped(), bytes.as_slice()).unwrap().len(),
            MAX_COMMAND_BYTES - 1
        );
    }

    #[test]
    fn stdin_rejects_invalid_utf8() {
        assert_eq!(
            usage_message(read_command(&piped(), b"cat \xff".as_slice())),
            "command input is not valid UTF-8"
        );
    }

    #[test]
    fn byte_length_is_checked_before_utf8_decoding() {
        let mut bytes = vec![0xff; MAX_COMMAND_BYTES + 1];
        assert_eq!(
            usage_message(read_command(&piped(), bytes.as_slice())),
            "command input exceeds 65536 bytes"
        );
        bytes.truncate(MAX_COMMAND_BYTES);
        assert_eq!(
            usage_message(read_command(&piped(), bytes.as_slice())),
            "command input is not valid UTF-8"
        );
    }

    #[test]
    fn stdin_reads_are_bounded_before_eof() {
        let consumed = Rc::new(Cell::new(0));
        let reader = CountingReader {
            remaining: MAX_COMMAND_BYTES * 2,
            consumed: Rc::clone(&consumed),
        };
        assert_eq!(
            usage_message(read_command(&piped(), reader)),
            "command input exceeds 65536 bytes"
        );
        assert_eq!(consumed.get(), MAX_COMMAND_BYTES + 1);
    }

    #[test]
    fn argv_never_reads_stdin() {
        let consumed = Rc::new(Cell::new(0));
        let reader = CountingReader {
            remaining: 16,
            consumed: Rc::clone(&consumed),
        };
        assert_eq!(read_command(&argv("cat a"), reader).unwrap(), "cat a");
        assert_eq!(consumed.get(), 0);
    }

    #[test]
    fn stdin_reads_to_eof() {
        let consumed = Rc::new(Cell::new(0));
        let reader = CountingReader {
            remaining: 11,
            consumed: Rc::clone(&consumed),
        };
        let text = read_command(&piped(), reader).unwrap();
        assert_eq!(text, "xxxxxxxxxxx");
        assert_eq!(consumed.get(), 11);
    }

    #[test]
    fn stdin_read_errors_are_runtime_errors() {
        let error = read_command(&piped(), FailingReader).unwrap_err();
        assert!(matches!(
            error,
            CliError::Runtime("could not read command from stdin")
        ));
    }

    #[test]
    fn direct_call_with_both_or_no_source_is_a_usage_error() {
        let both = Input {
            command: Some("cat a".to_owned()),
            stdin: true,
        };
        let neither = Input {
            command: None,
            stdin: false,
        };
        for input in [both, neither] {
            assert_eq!(
                usage_message(read_command(&input, io::empty())),
                "exactly one input source is required"
            );
        }
    }

    #[test]
    fn context_maps_each_dialect_explicitly() {
        assert_eq!(
            context(&args(Dialect::Posix, "/work", "/home/local", &[]))
                .unwrap()
                .0,
            Shell::Posix
        );
        assert_eq!(
            context(&args(Dialect::PowerShell, "C:\\work", "C:\\home", &[]))
                .unwrap()
                .0,
            Shell::PowerShell
        );
        assert_eq!(
            context(&args(Dialect::Cmd, "C:\\work", "C:\\home", &[]))
                .unwrap()
                .0,
            Shell::Cmd
        );
    }

    #[test]
    fn context_keeps_the_spelling_of_all_directories() {
        // Each spelling would change under normalization or trimming.
        let cwd = " /work//./sub/../work/ ";
        let home = "/home/./local//";
        let roots = ["/first//", "/second/../second/.", " /third/ "];
        let args = args(Dialect::Posix, cwd, home, &roots);
        let (_, paths) = context(&args).unwrap();
        assert_spelling(&paths.cwd, cwd);
        assert_spelling(&paths.home, home);
        assert_workspace_spellings(&paths, &roots);
    }

    #[test]
    fn context_defaults_workspaces_to_the_effective_cwd() {
        // Deliberately not the `/work` CLI default: a hardcoded fallback must fail.
        let cwd = "/custom/project";
        let (_, paths) = context(&args(Dialect::Posix, cwd, "/home/local", &[])).unwrap();
        assert_eq!(workspace_spellings(&paths), [OsStr::new(cwd)]);
        assert_spelling(&paths.cwd, cwd);
    }

    #[test]
    fn context_keeps_explicit_workspace_order_and_duplicates() {
        let cwd = "/custom/project";
        let roots = ["/b//", " /a/./ ", "/b//", "/a/./"];
        let args = args(Dialect::Posix, cwd, "/home/local", &roots);
        let (_, paths) = context(&args).unwrap();
        assert_spelling(&paths.cwd, cwd);
        assert_workspace_spellings(&paths, &roots);
        // Explicit roots replace the default root; the effective cwd is not added.
        assert!(
            !workspace_spellings(&paths).contains(&OsStr::new(cwd)),
            "explicit workspaces must replace the default cwd"
        );
    }

    #[test]
    fn context_rejects_blank_directories() {
        for blank in ["", " ", "\t\n", "\u{3000}"] {
            assert_eq!(
                context(&args(Dialect::Posix, blank, "/home", &[]))
                    .unwrap_err()
                    .to_string(),
                "--cwd must not be blank"
            );
            assert_eq!(
                context(&args(Dialect::Posix, "/work", blank, &[]))
                    .unwrap_err()
                    .to_string(),
                "--home must not be blank"
            );
            assert_eq!(
                context(&args(Dialect::Posix, "/work", "/home", &[blank]))
                    .unwrap_err()
                    .to_string(),
                "--workspace must not be blank"
            );
            assert_eq!(
                context(&args(Dialect::Posix, "/work", "/home", &["/ok", blank]))
                    .unwrap_err()
                    .to_string(),
                "--workspace must not be blank"
            );
        }
    }

    #[test]
    fn context_accepts_padded_directories_verbatim() {
        let cwd = " \t/work ";
        let home = " /home\n";
        let roots = [" /root ", "\t/other\n"];
        let (_, paths) = context(&args(Dialect::Posix, cwd, home, &roots)).unwrap();
        assert_spelling(&paths.cwd, cwd);
        assert_spelling(&paths.home, home);
        assert_workspace_spellings(&paths, &roots);
    }

    struct CountingReader {
        remaining: usize,
        consumed: Rc<Cell<usize>>,
    }

    impl Read for CountingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let count = buf.len().min(self.remaining).min(4096);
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
}
