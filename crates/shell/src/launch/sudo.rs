//! `sudo` and the programs read as it: `doas`, `gsudo`, `pkexec` and `run0`.

use super::{
    after_assignments, after_options_by, getopt, git_long, in_folder, runs, Getopt, Launch, Word,
};
use crate::unit::Arg;

/// `sudo`: its options, read as `getopt_long` reads them (`-nD DIR`,
/// `--chd DIR`), then the command, which `-D DIR` (`--chdir`) starts in
/// `DIR`.
pub(super) fn sudo(args: &[Arg]) -> Launch {
    // `sudo -e FILE…` (`--edit`) edits its operands as `sudoedit` does: it
    // runs no command of them.
    if sudo_edits(args).is_some() {
        return Launch::Itself;
    }
    let Some(start) = after_options_by(args, |text, next| getopt(text, next, &SUDO_OPTIONS).0)
        .filter(|start| *start < args.len())
    else {
        return Launch::Itself;
    };
    let own = &args[..start];
    let mut folder = None;
    let mut at = 0;
    while let Some(arg) = own.get(at) {
        at += match arg.known() {
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                let (word, option) = getopt(text, own.get(at + 1), &SUDO_OPTIONS);
                if let Some(("chdir", value)) = option {
                    folder = value;
                }
                if matches!(word, Word::Value) {
                    2
                } else {
                    1
                }
            }
            _ => 1,
        };
    }
    // The `NAME=value` words after its options set the program's
    // environment.
    in_folder(folder, runs(args, Some(after_assignments(args, start))))
}

/// The files `sudo -e` (`--edit`, a bundle holding `e` too) edits, as
/// `sudoedit` edits its operands: every word after its options. `None` when
/// it is not told to edit. Its options are read as `getopt_long` reads them,
/// up to the first operand.
pub(crate) fn sudo_edits(args: &[Arg]) -> Option<&[Arg]> {
    let start = after_options_by(args, |text, next| getopt(text, next, &SUDO_OPTIONS).0)
        .unwrap_or(args.len());
    let own = &args[..start];
    let mut edits = false;
    let mut at = 0;
    while let Some(arg) = own.get(at) {
        at += match arg.known() {
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                let (word, _) = getopt(text, own.get(at + 1), &SUDO_OPTIONS);
                edits |= git_long(text, "edit")
                    || text.strip_prefix('-').is_some_and(|bundle| {
                        !bundle.starts_with('-')
                            && bundle
                                .chars()
                                .take_while(|letter| {
                                    !SUDO_OPTIONS.short.iter().any(|(s, _)| s == letter)
                                })
                                .any(|letter| letter == 'e')
                    });
                if matches!(word, Word::Value) {
                    2
                } else {
                    1
                }
            }
            _ => 1,
        };
    }
    edits.then(|| &args[start..])
}

/// `sudo`'s options (sudo.ws, `sudo --help`).
pub(super) const SUDO_OPTIONS: Getopt = Getopt {
    short: &[
        ('C', "close-from"),
        ('D', "chdir"),
        ('g', "group"),
        ('h', "host"),
        ('p', "prompt"),
        ('R', "chroot"),
        ('r', "role"),
        ('T', "command-timeout"),
        ('t', "type"),
        ('U', "other-user"),
        ('u', "user"),
    ],
    long: &[
        ("askpass", false),
        ("background", false),
        ("bell", false),
        ("chdir", true),
        ("chroot", true),
        ("close-from", true),
        ("command-timeout", true),
        ("edit", false),
        ("group", true),
        ("help", false),
        ("host", true),
        ("list", false),
        ("login", false),
        ("non-interactive", false),
        ("other-user", true),
        ("preserve-env", false),
        ("preserve-groups", false),
        ("prompt", true),
        ("remove-timestamp", false),
        ("reset-timestamp", false),
        ("role", true),
        ("set-home", false),
        ("shell", false),
        ("stdin", false),
        ("type", true),
        ("user", true),
        ("validate", false),
        ("version", false),
    ],
};

/// The options of `doas`, `gsudo` and `pkexec` (read as `sudo`'s) that take
/// the next argument.
pub(super) const SUDO_VALUES: &[&str] = &[
    "-u",
    "-g",
    "-h",
    "-p",
    "-C",
    "-D",
    "-r",
    "-t",
    "-U",
    "-T",
    "-R",
    "--user",
    "--group",
    "--host",
    "--prompt",
    "--chdir",
    "--role",
    "--type",
    "--other-user",
    "--close-from",
    "--command-timeout",
];

/// The options of `run0`, systemd's own `sudo`, that take the next argument.
pub(super) const RUN0_VALUES: &[&str] = &[
    "-u",
    "-g",
    "-D",
    "--user",
    "--group",
    "--chdir",
    "--setenv",
    "--property",
    "--description",
    "--slice",
    "--unit",
    "--nice",
    "--machine",
];
