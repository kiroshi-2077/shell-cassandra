// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Reading the options of a wrapper: where its arguments start, what an option
//! is, and the values of the options a program reads as `getopt` does.

use super::Launch;
pub(crate) use crate::unit::after_options;
use crate::unit::{after_getopt, Arg, OptionArgs, OptionSpec, Unit};
use crate::Shell;

/// The multi-call firewall programs, which run the program they name.
pub(super) const MULTI_CALL: [&str; 3] =
    ["xtables-nft-multi", "xtables-legacy-multi", "xtables-multi"];

/// The program a multi-call firewall program runs: it also takes its own
/// short names, `main4` for `iptables`, `main6` for `ip6tables` and
/// `restore4`, `restore6`, `save4` and `save6` for their `-restore` and
/// `-save`.
pub(super) fn applet(unit: &mut Unit) {
    let program = match unit.key().as_deref() {
        Some("main4") => "iptables",
        Some("main6") => "ip6tables",
        Some("restore4") => "iptables-restore",
        Some("restore6") => "ip6tables-restore",
        Some("save4") => "iptables-save",
        Some("save6") => "ip6tables-save",
        _ => return,
    };
    unit.program = Arg::Known(program.to_string());
}

pub(crate) fn runs(args: &[Arg], start: Option<usize>) -> Launch {
    start
        .filter(|start| *start < args.len())
        .map_or(Launch::Itself, Launch::Runs)
}

/// The index of the first argument at or after `start` that is not a
/// `NAME=value` word: sudo sets those in the environment of the program
/// after them (`sudo TF_CLI_ARGS=-destroy terraform apply`).
pub(super) fn after_assignments(args: &[Arg], start: usize) -> usize {
    let mut at = start;
    while args.get(at).is_some_and(|arg| {
        arg.text()
            .trim_start_matches(['"', '\''])
            .split_once('=')
            .is_some_and(|(name, _)| {
                name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
    }) {
        at += 1;
    }
    at
}

/// What a word that starts with a dash is, among a wrapper's options.
pub(crate) enum Word {
    /// An option that takes nothing more.
    Flag,
    /// An option that takes the next argument as its value.
    Value,
    /// Not an option at all: the wrapper reads it as the program (or an
    /// operand), whatever it looks like.
    Operand,
}

/// [`after_options`] for a wrapper that reads its options by a rule of its
/// own: `read` is given each word that starts with a dash and the word after
/// it.
pub(crate) fn after_options_by(
    args: &[Arg],
    read: impl Fn(&str, Option<&Arg>) -> Word,
) -> Option<usize> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => return (at + 1 < args.len()).then_some(at + 1),
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                at += match read(text, args.get(at + 1)) {
                    Word::Flag => 1,
                    Word::Value => 2,
                    Word::Operand => return Some(at),
                };
            }
            _ => return Some(at),
        }
    }
    None
}

/// What the option `text` is among options read as [`after_getopt`] reads
/// them.
pub(crate) fn getopt_word(text: &str, short: &str, long: &[&str]) -> Word {
    if let Some(name) = text.strip_prefix("--") {
        return if long.contains(&name) {
            Word::Value
        } else {
            Word::Flag
        };
    }
    let bundle = text.strip_prefix('-').unwrap_or(text);
    for (at, letter) in bundle.char_indices() {
        if short.contains(letter) {
            return if at + letter.len_utf8() == bundle.len() {
                Word::Value
            } else {
                Word::Flag
            };
        }
    }
    Word::Flag
}

/// The commands a program that reads its options as `getopt` does runs
/// through a shell: the value of every option `letter` (also in a bundle,
/// `-qc CMD`, or attached, `-cCMD`) or `--name` (also `--name=value`)
/// before a `--`, each one read, so that neither the first nor the last can
/// hide another. `short` and `long` are the other options that take a
/// value, whose values are skipped. `None` when no such option is given.
pub(crate) fn getopt_script(
    args: &[Arg],
    letter: Option<char>,
    name: &str,
    short: &str,
    long: &[&str],
    shell: Shell,
) -> Option<Launch> {
    let mut shorts = short.to_string();
    shorts.extend(letter);
    let longs = [long, &[name]].concat();
    let spec = OptionSpec::new().shorts(&shorts).longs(&longs);
    let letter = letter.map(String::from).unwrap_or_default();
    let values = OptionArgs::read(args, spec).values(&letter, &[name]);
    each_script(shell, values)
}

/// The shell scripts `values` are, each one read: `None` when there is none.
pub(crate) fn each_script(shell: Shell, values: Vec<Arg>) -> Option<Launch> {
    values
        .into_iter()
        .map(|script| Launch::Script(shell, script))
        .reduce(|first, second| Launch::Either(Box::new(first), Box::new(second)))
}

/// The index after the subcommand `word`, when it is the first word after the
/// options of the program (read as [`after_getopt`] reads them): `None` when
/// that word is another one, or there is none. See [`listed_subcommand`] for a
/// subcommand among several, with the options a table lists.
pub(crate) fn getopt_subcommand(
    args: &[Arg],
    word: &str,
    short: &str,
    long: &[&str],
) -> Option<usize> {
    let at = after_getopt(args, short, long)?;
    (args.get(at)?.known()? == word).then_some(at + 1)
}

/// `text` as one word of a POSIX shell line: as it is when the shell would
/// read it so, in single quotes otherwise. A quoted `~` names the home
/// directory to the guard as much as a bare one, as every other path it
/// reads, so quoting never hides one.
pub(crate) fn shell_word(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./~:=@%+,-".contains(c));
    if plain {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// Arguments made into a POSIX shell line that runs them as they are, each
/// one word ([`shell_word`]). Unknown when any of them is.
pub(crate) fn shell_words(args: &[Arg]) -> Arg {
    let line = args
        .iter()
        .map(|arg| {
            arg.known()
                .map_or_else(|| arg.text().to_string(), shell_word)
        })
        .collect::<Vec<_>>()
        .join(" ");
    if args.iter().all(|arg| arg.known().is_some()) {
        Arg::Known(line)
    } else {
        Arg::Unknown(line)
    }
}

/// Arguments joined back into a line, as `eval`, `cmd /c` and
/// `powershell -Command` join them: with spaces, then read again. Unknown
/// when any part is.
pub(crate) fn join(args: &[Arg]) -> Arg {
    let line = args.iter().map(Arg::text).collect::<Vec<_>>().join(" ");
    if args.iter().all(|arg| arg.known().is_some()) {
        Arg::Known(line)
    } else {
        Arg::Unknown(line)
    }
}

/// Whether `key` runs its command through the user's own shell, which may be
/// fish whatever shell's code names it (`bash -c 'script -c "set -U x 1"'`):
/// `su -c`, `script -c` and GNU `parallel`.
pub(super) fn runs_users_shell(key: &str) -> bool {
    matches!(key, "su" | "script" | "parallel")
}
