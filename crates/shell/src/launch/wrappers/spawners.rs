// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! `xargs` and `tmux`: programs that start commands from their arguments or
//! their input.

use super::Launch;
use crate::unit::Arg;
use crate::{unit, Shell};

/// The long options of `xargs`, by whether each takes a value: `Some(true)`
/// as the next word or after `=`, `Some(false)` only after `=` (`--eof`,
/// `--max-lines` and `--replace`, whose value is optional), `None` none.
pub(super) const XARGS_LONG: &[(&str, Option<bool>)] = &[
    ("arg-file", Some(true)),
    ("delimiter", Some(true)),
    ("eof", Some(false)),
    ("exit", None),
    ("help", None),
    ("interactive", None),
    ("max-args", Some(true)),
    ("max-chars", Some(true)),
    ("max-lines", Some(false)),
    ("max-procs", Some(true)),
    ("no-run-if-empty", None),
    ("null", None),
    ("open-tty", None),
    ("process-slot-var", Some(true)),
    ("replace", Some(false)),
    ("show-limits", None),
    ("verbose", None),
    ("version", None),
];

/// What the options of an `xargs` line say: where its own options end, the
/// string `-I`, `-i` and `--replace` give to put each word in place of, and the
/// file `-a` (`--arg-file`) gives the words from.
pub(super) struct XargsOptions {
    at: usize,
    replace: Option<String>,
    arg_file: Option<Arg>,
}

/// The options of `xargs` as it reads them: a long one by its whole name or
/// by any start of it that no other long option starts with, as `getopt_long`
/// reads it; one that takes a value only after `=` (`--replace`, `--eof`,
/// `--max-lines`) takes no word of its own.
pub(super) fn xargs_options(args: &[Arg]) -> XargsOptions {
    let names: Vec<&str> = XARGS_LONG.iter().map(|(name, _)| *name).collect();
    let mut found = XargsOptions {
        at: 0,
        replace: None,
        arg_file: None,
    };
    while let Some(arg) = args.get(found.at) {
        let Some(text) = arg.known() else {
            // An option whose value is only known when it runs, attached to
            // it (`--max-args="$N"`, `-n$N`), is one word of xargs's own; one
            // whose value says what xargs puts the words in place of, or
            // where it reads them from, is not read.
            if xargs_valued(arg, &names) {
                found.at += 1;
                continue;
            }
            break;
        };
        found.at += match text {
            "-I" | "-J" => {
                found.replace = args
                    .get(found.at + 1)
                    .and_then(Arg::known)
                    .map(str::to_string);
                2
            }
            "-a" => {
                found.arg_file = args.get(found.at + 1).cloned();
                2
            }
            "-n" | "-P" | "-L" | "-s" | "-d" | "-E" | "-R" | "-S" => 2,
            text if text.starts_with("--") && text.len() > 2 => {
                found.long_option(&text[2..], args, &names)
            }
            text if text.starts_with("-I") => {
                found.replace = Some(text[2..].to_string());
                1
            }
            text if text.starts_with("-i") => {
                found.replace = Some(if text.len() > 2 {
                    text[2..].to_string()
                } else {
                    "{}".to_string()
                });
                1
            }
            text if text.starts_with('-') && text.len() > 1 => found.bundle(&text[1..], args),
            _ => break,
        };
    }
    found
}

impl XargsOptions {
    /// Read the long option `long`, the word without its `--`: how many words
    /// it takes.
    fn long_option(&mut self, long: &str, args: &[Arg], names: &[&str]) -> usize {
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        let found = unit::long_named(name, names)
            .and_then(|full| XARGS_LONG.iter().find(|(known, _)| *known == full));
        match found {
            Some(("replace", _)) => {
                self.replace = Some(value.unwrap_or("{}").to_string());
                1
            }
            Some(("arg-file", _)) => {
                self.arg_file = match value {
                    Some(value) => Some(Arg::Known(value.to_string())),
                    None => args.get(self.at + 1).cloned(),
                };
                if value.is_some() {
                    1
                } else {
                    2
                }
            }
            Some((_, Some(true))) if value.is_none() => 2,
            _ => 1,
        }
    }

    /// Read a cluster of flags, the word without its `-`: how many words it
    /// takes. One that ends in a flag that takes a value (`-0a FILE`, `-tn 1`)
    /// takes the next word as that value, and one with it attached
    /// (`-0aFILE`) takes none. `-e`, `-i` and `-l` take only the rest of their
    /// word, so the cluster ends at the first of them.
    fn bundle(&mut self, bundle: &str, args: &[Arg]) -> usize {
        let valued = bundle
            .char_indices()
            .find(|(_, letter)| "adEILnPsRSJeil".contains(*letter));
        match valued {
            Some((place, letter @ ('I' | 'J'))) => {
                // The string `-I` and `-J` put each word in place of: the
                // rest of the word, or the next one.
                let rest = &bundle[place + letter.len_utf8()..];
                if rest.is_empty() {
                    self.replace = args
                        .get(self.at + 1)
                        .and_then(Arg::known)
                        .map(str::to_string);
                    2
                } else {
                    self.replace = Some(rest.to_string());
                    1
                }
            }
            // `-i` takes only the rest of its word as its string, and `{}`
            // without one.
            Some((place, 'i')) => {
                let rest = &bundle[place + 1..];
                self.replace = Some(if rest.is_empty() {
                    "{}".to_string()
                } else {
                    rest.to_string()
                });
                1
            }
            Some((place, 'a')) => {
                let rest = &bundle[place + 1..];
                if rest.is_empty() {
                    self.arg_file = args.get(self.at + 1).cloned();
                    2
                } else {
                    self.arg_file = Some(Arg::Known(rest.to_string()));
                    1
                }
            }
            Some((place, letter))
                if place + letter.len_utf8() == bundle.len()
                    && !matches!(letter, 'e' | 'i' | 'l') =>
            {
                2
            }
            _ => 1,
        }
    }
}

/// Whether `arg`, a word only partly known when it runs, is an option of
/// `xargs` with a value attached that only counts or splits what it hands on
/// (`--max-args=$N`, `--max-a=$N`, `-n$N`, `-0d$D`): its name, and every
/// letter of a cluster, written out before the value.
pub(super) fn xargs_valued(arg: &Arg, names: &[&str]) -> bool {
    let Arg::Template { text, .. } = arg else {
        return false;
    };
    let opaque = crate::posix::OPAQUE;
    if let Some(long) = text.strip_prefix("--") {
        let Some((name, _)) = long.split_once('=') else {
            return false;
        };
        return !name.contains(opaque)
            && unit::long_named(name, names)
                .and_then(|full| XARGS_LONG.iter().find(|(known, _)| *known == full))
                .is_some_and(|(full, value)| {
                    value.is_some() && !matches!(*full, "replace" | "arg-file")
                });
    }
    let Some(bundle) = text.strip_prefix('-') else {
        return false;
    };
    let Some(letters) = bundle.find(opaque).map(|at| &bundle[..at]) else {
        return false;
    };
    let Some(last) = letters.chars().last() else {
        return false;
    };
    "nPLsdEReSl".contains(last)
        && letters[..letters.len() - last.len_utf8()]
            .chars()
            .all(|letter| "0rtxp".contains(letter))
}

/// `xargs`: its options, then the program its input is handed to.
pub(crate) fn xargs(args: &[Arg]) -> Launch {
    let XargsOptions { at, replace, .. } = xargs_options(args);
    if at < args.len() {
        Launch::Input { start: at, replace }
    } else {
        Launch::Itself
    }
}

/// The file `xargs -a FILE` (`--arg-file`) reads the arguments from,
/// instead of its input: the last one given, among its own options.
pub(crate) fn arg_file(args: &[Arg]) -> Option<Arg> {
    xargs_options(args).arg_file
}

/// `tmux` runs a command through the user's shell in its sessions and
/// windows: the last operand of such a subcommand is that command.
pub(crate) fn tmux(args: &[Arg]) -> Launch {
    let runs = args.iter().filter_map(Arg::known).any(|text| {
        matches!(
            text,
            "new"
                | "new-session"
                | "neww"
                | "new-window"
                | "splitw"
                | "split-window"
                | "respawnp"
                | "respawn-pane"
                | "respawnw"
                | "respawn-window"
                | "send-keys"
                | "send"
        )
    });
    match args
        .iter()
        .rev()
        .find(|arg| arg.known().is_some_and(|text| !text.starts_with('-')))
    {
        Some(command) if runs => Launch::Script(Shell::Posix, command.clone()),
        _ => Launch::Itself,
    }
}
