// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The tools that run their arguments as a command: tracers and runners
//! (`strace`, `ltrace`, `script`, `ssh-agent`, `chronic`), `launchctl
//! asuser`, `bsexec` and `submit`, `wsl`, `lima` and `limactl shell`,
//! `nsenter`, and the runners that load secrets into the command's
//! environment first (`aws-vault exec`, `doppler run`, `op run`, `infisical
//! run`, `direnv exec`, `dotenv`). And the files the tracers, `script` and
//! `time` write their own output to.

use super::wrappers::{folder_option, getopt, running, Getopt};
use super::{
    after_assignments, after_getopt, after_options, after_options_by, getopt_script,
    getopt_subcommand, getopt_word, join, runs, shell_word, shell_words, Launch, Word,
};
use crate::unit::{Arg, Unit};
use crate::Shell;

mod guests;
mod script;
mod secrets;
mod trace;

pub(super) use guests::{lima, limactl, wsl};
pub(super) use script::{outputs, script, Output};
pub(super) use secrets::{aws_vault, direnv, dotenv, secrets_run};
pub(super) use trace::{ltrace, nsenter, strace};
use trace::{LTRACE_OPTIONS, STRACE_LONG, STRACE_SHORT};

/// The options of util-linux's `flock`, as `getopt_long` reads them: it
/// stops at the lock file, so a word after it is the command's own.
const FLOCK_OPTIONS: Getopt = Getopt {
    short: &[
        ('c', "command"),
        ('w', "timeout"),
        ('E', "conflict-exit-code"),
    ],
    long: &[
        ("shared", false),
        ("exclusive", false),
        ("unlock", false),
        ("nb", false),
        ("nonblock", false),
        ("timeout", true),
        ("wait", true),
        ("conflict-exit-code", true),
        ("no-fork", false),
        ("close", false),
        ("command", true),
        ("verbose", false),
        ("help", false),
        ("version", false),
    ],
};

/// How many words only known when it runs flock's options are read as
/// possibly being, before the line is `unknown`: each is another reading.
const FLOCK_UNKNOWNS: usize = 2;

/// `flock [OPTIONS] FILE COMMAND…` runs the command after the lock file with
/// its own words, and `flock [OPTIONS] FILE -c LINE` (or `-c LINE` among the
/// options) hands a line to a shell. A `-c` is flock's only among its own
/// options and straight after the file: in the command's words it is the
/// command's (`flock f python3 -c …`, `flock f git -c a=b push`).
///
/// A word only known when it runs, where the lock file would stand
/// (`flock $OPTS f -c …`), may be the lock file, or any options (a flag, an
/// option and its value) or none: each reading is judged.
pub(super) fn flock(args: &[Arg]) -> Launch {
    let mut readings = Vec::new();
    flock_from(args, 0, 0, &mut readings);
    readings
        .into_iter()
        .reduce(|first, second| Launch::Either(Box::new(first), Box::new(second)))
        .unwrap_or(Launch::Itself)
}

/// The readings of `args` from `from`, as options and then the lock file.
fn flock_from(args: &[Arg], from: usize, unknowns: usize, readings: &mut Vec<Launch>) {
    let rest = args.get(from..).unwrap_or_default();
    let file = after_options_by(rest, |text, next| getopt(text, next, &FLOCK_OPTIONS).0)
        .map(|at| at + from);
    let reading = file.map_or(Launch::Itself, |file| flock_reading(args, from, file));
    if !readings.contains(&reading) {
        readings.push(reading);
    }
    let Some(file) = file else { return };
    // The word where the lock file stands is only known when it runs: it may
    // be options (and a value), so the file is after it.
    if args[file].known().is_none() && file + 1 < args.len() {
        if unknowns >= FLOCK_UNKNOWNS {
            readings.push(Launch::Unread(args[file].clone()));
            return;
        }
        flock_from(args, file + 1, unknowns + 1, readings);
        if file + 2 < args.len() {
            flock_from(args, file + 2, unknowns + 1, readings);
        }
    }
}

/// What `args` run when their options start at `from` and the lock file is
/// the word at `file`.
fn flock_reading(args: &[Arg], from: usize, file: usize) -> Launch {
    let mut at = from;
    while let Some(text) = args.get(at).and_then(Arg::known).filter(|_| at < file) {
        if text == "--" || !text.starts_with('-') {
            at += 1;
            continue;
        }
        let (word, found) = getopt(text, args.get(at + 1), &FLOCK_OPTIONS);
        if let Some(("command", line)) = found {
            return line.map_or(Launch::Itself, |line| Launch::Script(Shell::Posix, line));
        }
        at += if matches!(word, Word::Value) { 2 } else { 1 };
    }
    if matches!(
        args.get(file + 1).and_then(Arg::known),
        Some("-c" | "--command")
    ) {
        return args.get(file + 2).map_or(Launch::Itself, |line| {
            Launch::Script(Shell::Posix, line.clone())
        });
    }
    runs(args, Some(file + 1))
}

/// `cargo`'s own options that take a value, before its command.
const CARGO_VALUES: [&str; 5] = ["-C", "--color", "--config", "-Z", "--explain"];

/// `cargo COMMAND`: the command is the first word past an optional
/// `+toolchain` and cargo's own options. One only known when it runs is
/// any of cargo's, or a program it finds by that name.
pub(super) fn cargo(args: &[Arg]) -> Launch {
    let skip = usize::from(
        args.first()
            .and_then(Arg::known)
            .is_some_and(|word| word.starts_with('+')),
    );
    let rest = args.get(skip..).unwrap_or_default();
    match after_options(rest, &CARGO_VALUES).and_then(|at| rest.get(at)) {
        Some(word) if word.known().is_none() => Launch::Unread(word.clone()),
        _ => Launch::Itself,
    }
}

/// The options of GNU `time` (`-a`, `-p`, `-q` and `-v` take none), which
/// also names a long one by a shorter start of it; the BSDs' and macOS's
/// `-o` is the same.
pub(super) const TIME_OPTIONS: Getopt = Getopt {
    short: &[('f', "format"), ('o', "output")],
    long: &[
        ("append", false),
        ("format", true),
        ("help", false),
        ("output", true),
        ("portability", false),
        ("quiet", false),
        ("verbose", false),
        ("version", false),
    ],
};

/// `ssh-agent` runs the program after its options with the agent's socket in
/// its environment.
pub(super) fn ssh_agent(args: &[Arg]) -> Launch {
    runs(args, after_getopt(args, "aEOPt", &[]))
}

/// `chronic` (moreutils) runs the program after its flags, and shows its
/// output only when it fails.
pub(super) fn chronic(args: &[Arg]) -> Launch {
    runs(args, after_options(args, &[]))
}

/// `launchctl asuser UID cmd…` and `launchctl bsexec PID cmd…` run a program;
/// `launchctl submit … -- cmd…` starts one as a job, `-p` naming the program
/// whose arguments (its own name first) follow the `--`.
pub(super) fn launchctl(unit: &Unit) -> Launch {
    let args = &unit.args;
    match args.first().and_then(Arg::known) {
        Some("asuser" | "bsexec") => runs(args, Some(2)),
        Some("submit") => {
            let Some(dash) = args.iter().position(|arg| arg.known() == Some("--")) else {
                return Launch::Itself;
            };
            let own = &args[1..dash];
            let program = own
                .iter()
                .position(|arg| arg.known() == Some("-p"))
                .and_then(|at| own.get(at + 1));
            match program {
                Some(program) if dash + 1 < args.len() => {
                    let mut run = running(unit, "launchctl", dash + 1);
                    run.program = program.clone();
                    Launch::Replace(Box::new(run))
                }
                _ => runs(args, Some(dash + 1)),
            }
        }
        _ => Launch::Itself,
    }
}

/// Why a wrapper's command is not read when the wrapper is given an option
/// the guard does not know: the option may take the word after it, so where
/// the command starts, or what it is, is not known.
pub(super) const UNKNOWN_OPTION: &str = "runs a command after an option that cannot be read";

/// The index of the first word of `args`, from `at`, that is not one of a
/// wrapper's options, `read` giving how many words each option takes, itself
/// among them; a `--` ends the options. `Err` with the index of an option
/// `read` does not know (`None`).
pub(super) fn after_known(
    args: &[Arg],
    mut at: usize,
    read: impl Fn(&str) -> Option<usize>,
) -> Result<usize, usize> {
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => return Ok(at + 1),
            Some(text) if text.len() > 1 && text.starts_with('-') => match read(text) {
                Some(taken) => at += taken,
                None => return Err(at),
            },
            _ => return Ok(at),
        }
    }
    Ok(at)
}

/// Why a wrapper's command is not read when a word only known when it runs
/// stands where its options or its subcommand do: the word may be the
/// option, or the subcommand, that runs a command.
pub(super) const UNKNOWN_WORD: &str = "runs a command after a word only known when it runs";

/// Whether one of `words` is among `args` from `at`.
pub(super) fn follows(args: &[Arg], at: usize, words: &[&str]) -> bool {
    args.get(at..)
        .unwrap_or_default()
        .iter()
        .any(|arg| arg.known().is_some_and(|text| words.contains(&text)))
}

/// What a program does when it is given an option the guard does not know
/// before its subcommand, which the option may take as its value: when one
/// of the `subcommands` that run a command follows, from `at`, that command
/// is not read; otherwise the program is judged itself.
pub(super) fn unknown_before(args: &[Arg], at: usize, subcommands: &[&str]) -> Launch {
    if follows(args, at, subcommands) {
        Launch::Opaque(UNKNOWN_OPTION)
    } else {
        Launch::Itself
    }
}

/// What a program does when a word only known when it runs stands where its
/// subcommand does: when one of `words`, which follow the subcommand that
/// runs a command, follows from `at`, the word may be that subcommand, and
/// the command is not read; otherwise the program is judged itself.
pub(super) fn unknown_subcommand(args: &[Arg], at: usize, words: &[&str]) -> Launch {
    if follows(args, at, words) {
        Launch::Opaque(UNKNOWN_WORD)
    } else {
        Launch::Itself
    }
}

/// How many words the option `text` takes, itself among them, as a Go
/// program built on cobra reads it: `--name=value` and `-xVALUE` one, a
/// long option of `long_values` or a short one of `short_values` two at the
/// end of its word, one of `long_flags` or `short_flags` one (short flags in
/// a bundle). `None` for one the guard does not know.
pub(super) fn cobra_option(
    text: &str,
    short_values: &str,
    short_flags: &str,
    long_values: &[&str],
    long_flags: &[&str],
) -> Option<usize> {
    if let Some(long) = text.strip_prefix("--") {
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        let valued = long_values.contains(&name);
        return if !valued && !long_flags.contains(&name) {
            None
        } else if valued && value.is_none() {
            Some(2)
        } else {
            Some(1)
        };
    }
    let bundle = text.strip_prefix('-')?;
    for (at, letter) in bundle.char_indices() {
        if short_values.contains(letter) {
            return Some(if at + letter.len_utf8() == bundle.len() {
                2
            } else {
                1
            });
        }
        if !short_flags.contains(letter) {
            return None;
        }
    }
    Some(1)
}
