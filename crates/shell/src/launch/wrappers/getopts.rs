//! Options read as `getopt` reads them, and the folder an option of a wrapper
//! starts the program in.

use super::{Launch, Word};
use crate::unit::Arg;

/// How a program that reads its options as GNU `getopt_long` does reads
/// them: the short options that take a value, each with the name of the
/// long one it stands for, and the long options, each with whether it
/// takes a value.
pub(crate) struct Getopt {
    pub(in crate::launch) short: &'static [(char, &'static str)],
    pub(in crate::launch) long: &'static [(&'static str, bool)],
}

/// `env`'s options (GNU coreutils, and BSD's `-C` and `-S`). BSD's `-P
/// altpath` and FreeBSD's `-L` and `-U user[/class]` also take a value; they
/// have no long form, so they stand under names no long option has.
pub(super) const ENV_OPTIONS: Getopt = Getopt {
    short: &[
        ('a', "argv0"),
        ('C', "chdir"),
        ('L', "bsd-login-class"),
        ('P', "bsd-altpath"),
        ('S', "split-string"),
        ('U', "bsd-user-class"),
        ('u', "unset"),
    ],
    long: &[
        ("argv0", true),
        ("block-signal", false),
        ("chdir", true),
        ("debug", false),
        ("default-signal", false),
        ("help", false),
        ("ignore-environment", false),
        ("ignore-signal", false),
        ("list-signal-handling", false),
        ("null", false),
        ("split-string", true),
        ("unset", true),
        ("version", false),
    ],
};

/// How the program `spec` describes reads the word `text`, which starts
/// with a dash, given the word `next` after it: whether it takes `next`,
/// and the option that takes a value in it, by its long name, with that
/// value. A bundle of short options ends at the first that takes a value,
/// the rest of the word being the value (`-iCDIR`) or, when there is none,
/// the next word. A long option is named by any prefix of it that no other
/// starts with, and given its value after `=` or in the next word.
pub(crate) fn getopt(
    text: &str,
    next: Option<&Arg>,
    spec: &Getopt,
) -> (Word, Option<(&'static str, Option<Arg>)>) {
    if let Some(long) = text.strip_prefix("--") {
        let (name, joined) = match long.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (long, None),
        };
        let mut prefixed = spec.long.iter().filter(|(full, _)| full.starts_with(name));
        let found = spec
            .long
            .iter()
            .find(|(full, _)| *full == name)
            .or_else(|| prefixed.next().filter(|_| prefixed.next().is_none()));
        return match (found, joined) {
            (Some(&(full, true)), Some(value)) if !name.is_empty() => (
                Word::Flag,
                Some((full, Some(Arg::Known(value.to_string())))),
            ),
            (Some(&(full, true)), None) if !name.is_empty() => {
                (Word::Value, Some((full, next.cloned())))
            }
            _ => (Word::Flag, None),
        };
    }
    let bundle = text.strip_prefix('-').unwrap_or(text);
    for (at, c) in bundle.char_indices() {
        if let Some(&(_, name)) = spec.short.iter().find(|(short, _)| *short == c) {
            let rest = &bundle[at + c.len_utf8()..];
            return if rest.is_empty() {
                (Word::Value, Some((name, next.cloned())))
            } else {
                (Word::Flag, Some((name, Some(Arg::Known(rest.to_string())))))
            };
        }
    }
    (Word::Flag, None)
}

/// `launch`, started in `folder` when there is one (see [`Launch::In`]).
pub(crate) fn in_folder(folder: Option<Arg>, launch: Launch) -> Launch {
    match folder {
        Some(folder) => Launch::In(folder, None, Box::new(launch)),
        None => launch,
    }
}

/// The folder the last of the options `names` gives among `args`, a
/// wrapper's own options before what it runs, each other option read as
/// `read` says (see [`Word`]): `--dir DIR` and `--dir=DIR` for a long name,
/// `-C DIR` for a short one, and also `-CDIR` when `joined`. The words that
/// do not start with a dash (a subcommand, `exec`) are passed over.
pub(crate) fn folder_option(
    args: &[Arg],
    names: &[&str],
    joined: bool,
    read: impl Fn(&str, Option<&Arg>) -> Word,
) -> Option<Arg> {
    let mut folder = None;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            at += 1;
            continue;
        };
        if text == "--" {
            break;
        }
        if names.contains(&text) {
            folder = args.get(at + 1).cloned();
            at += 2;
            continue;
        }
        let attached = names.iter().find_map(|name| {
            if name.starts_with("--") {
                text.strip_prefix(name)?.strip_prefix('=')
            } else if joined && name.len() == 2 {
                text.strip_prefix(name).filter(|rest| !rest.is_empty())
            } else {
                None
            }
        });
        if let Some(value) = attached {
            folder = Some(Arg::Known(value.to_string()));
            at += 1;
            continue;
        }
        at += if text.len() > 1 && text.starts_with('-') {
            match read(text, args.get(at + 1)) {
                Word::Flag | Word::Operand => 1,
                Word::Value => 2,
            }
        } else {
            1
        };
    }
    folder
}
