// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Git's own options, the commands its options run, and the command
//! `git submodule foreach` runs in each submodule.

use super::named::{read_value, values_of};
use super::{Launch, Word};
use crate::program::variables::Value;
use crate::unit::{self, Arg};
use crate::Shell;

/// The long options of git that are the whole name of one and also the start
/// of the name of another the guard reads: `send-email`'s `--to` and `--cc`
/// (not `--to-cmd` and `--cc-cmd`).
const WHOLE: [&str; 2] = ["to", "cc"];

/// Whether a git long option `--name` or `--name=value`, as written, is
/// `long`: git takes any prefix of a long option that names only one, and
/// refuses a prefix that names several, so a prefix of `long` is `long`
/// whenever the line runs at all. The whole name of another option is not a
/// start of `long` (`--to` is `--to`, not `--to-cmd`).
pub(crate) fn is_long(text: &str, long: &str) -> bool {
    text.strip_prefix("--")
        .map(|name| name.split_once('=').map_or(name, |(name, _)| name))
        .is_some_and(|name| {
            !name.is_empty() && long.starts_with(name) && (name == long || !WHOLE.contains(&name))
        })
}

/// Whether a git subcommand is `submodule`, or `submodule--helper`, the
/// helper it calls, which runs the same commands (`foreach`, `update`,
/// `deinit`) when called directly.
pub(crate) fn is_submodule(sub: &str) -> bool {
    matches!(sub, "submodule" | "submodule--helper")
}

/// `git submodule foreach`: git runs its command in each submodule, with a
/// shell. One argument is a shell line (`git submodule foreach 'rm -rf ~'`);
/// with several, the first is put in a shell line as written and the others
/// are handed to it as words (`sh -c 'FIRST "$@"' FIRST REST…`), so the
/// line read is the first as it is and each other quoted. Its options
/// (`--recursive`, `--quiet`) come before the command; any other word that
/// starts with a dash is taken as one too, so what follows is still read.
pub(super) fn launch(args: &[Arg], shell: Shell) -> Launch {
    let global = crate::effect::git::parse_globals(args, None, shell);
    if !args
        .get(global.at)
        .and_then(Arg::known)
        .is_some_and(is_submodule)
    {
        return Launch::Itself;
    }
    let rest = args.get(global.at + 1..).unwrap_or_default();
    // `git submodule --quiet foreach`: the options of `submodule` itself.
    let Some(foreach) = rest
        .iter()
        .position(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
    else {
        return Launch::Itself;
    };
    if rest.get(foreach).and_then(Arg::known) != Some("foreach") {
        return Launch::Itself;
    }
    let after = rest.get(foreach + 1..).unwrap_or_default();
    let Some(start) = super::after_options_by(after, |_, _| Word::Flag) else {
        return Launch::Itself;
    };
    let command = after.get(start..).unwrap_or_default();
    match command {
        [] => Launch::Itself,
        [line] => Launch::Elsewhere(Shell::Posix, line.clone()),
        [first, words @ ..] => {
            let mut line = first.text().to_string();
            for word in words {
                line.push(' ');
                match word {
                    Arg::Known(text) => line.push_str(&quoted(text)),
                    other => line.push_str(other.text()),
                }
            }
            let line = if first.known().is_some() {
                Arg::Known(line)
            } else {
                Arg::Unknown(line)
            };
            Launch::Elsewhere(Shell::Posix, line)
        }
    }
}

/// `text` in single quotes, as one word of a POSIX shell line.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The commands git's own subcommands are told to run by their options:
/// `rebase -x CMD` (`--exec`), `bisect run CMD ARGS…`, `grep
/// -O[CMD]` (`--open-files-in-pager`), `difftool -x CMD` (`--extcmd`),
/// `clone -u CMD`, `fetch`, `pull`, `ls-remote` and `archive`'s
/// `--upload-pack` (also `--exec`), `push`'s and `send-pack`'s
/// `--receive-pack` (also `--exec`), and `send-email`'s `--sendmail-cmd`
/// `--to-cmd`, `--cc-cmd` and `--header-cmd`, and a `--smtp-server` that is
/// a program's path. git runs each through a
/// shell; a long option may be any prefix of its name.
pub(super) fn git_options(args: &[Arg], shell: Shell) -> Vec<Arg> {
    let global = crate::effect::git::parse_globals(args, None, shell);
    let Some(sub) = args.get(global.at).and_then(Arg::known) else {
        return Vec::new();
    };
    let rest = args.get(global.at + 1..).unwrap_or_default();
    let long = |names: &'static [&'static str]| {
        move |text: &str| names.iter().any(|name| is_long(text, name))
    };
    match sub {
        "rebase" => values_of(
            rest,
            Some('x'),
            long(&["exec"]),
            "sX",
            &["onto", "strategy", "strategy-option"],
        ),
        "difftool" => values_of(
            rest,
            Some('x'),
            long(&["extcmd"]),
            "t",
            &["tool", "rotate-to", "skip-to"],
        ),
        "grep" => git_grep_pager(rest),
        "clone" => values_of(
            rest,
            Some('u'),
            long(&["upload-pack"]),
            "obcj",
            &["origin", "branch", "config", "jobs", "reference", "depth"],
        ),
        "fetch" | "pull" | "ls-remote" | "archive" => values_of(
            rest,
            None,
            long(&["upload-pack", "exec"]),
            "j",
            &["jobs", "depth", "remote", "format", "prefix", "output"],
        ),
        "push" | "send-pack" => {
            values_of(rest, None, long(&["receive-pack", "exec"]), "o", &["repo"])
        }
        "send-email" => {
            let mut commands = values_of(
                rest,
                None,
                long(&["sendmail-cmd", "to-cmd", "cc-cmd", "header-cmd"]),
                "",
                &[],
            );
            commands.extend(
                values_of(rest, None, long(&["smtp-server"]), "", &[])
                    .into_iter()
                    .filter(|server| server.known().is_none_or(|text| text.starts_with('/')))
                    .map(|server| read_value(&server, Value::Program)),
            );
            commands
        }
        "bisect" => bisect_run(rest).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The short options of `git grep` that take a value (`-e PATTERN`, `-f FILE`,
/// the lines of context and `-m`, the most matches a file gives).
const GREP_VALUED: &str = "ABCefm";

/// The long options of `git grep` that take their value as the next word.
const GREP_LONG_VALUED: [&str; 7] = [
    "after-context",
    "before-context",
    "context",
    "max-depth",
    "max-count",
    "threads",
    "parent-basename",
];

/// The commands `git grep -O` and `--open-files-in-pager` give: they take
/// their command only joined to them, alone they run the pager. git reads
/// options up to the first word that is not one, and skips the value of one
/// that takes the next word (`-e -Oless` searches for `-Oless`). `(` and `)`
/// are options of it, written with no dash.
fn git_grep_pager(rest: &[Arg]) -> Vec<Arg> {
    let mut commands = Vec::new();
    // Whether the word is the value of the option before it.
    let mut value = false;
    for arg in rest {
        if value {
            value = false;
            continue;
        }
        let Some(text) = arg.known() else {
            commands.extend(unit::unknown_joined(arg, |name| {
                is_long(name, "open-files-in-pager")
            }));
            commands.extend(unit::unknown_attached(arg, |c| c == 'O', GREP_VALUED));
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            match long.split_once('=') {
                Some((name, command)) if is_long(&format!("--{name}"), "open-files-in-pager") => {
                    commands.push(Arg::Known(command.to_string()));
                }
                Some(_) => {}
                None => value = GREP_LONG_VALUED.iter().any(|name| is_long(text, name)),
            }
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            for (index, letter) in bundle.char_indices() {
                let attached = &bundle[index + letter.len_utf8()..];
                if letter == 'O' {
                    if !attached.is_empty() {
                        commands.push(Arg::Known(attached.to_string()));
                    }
                    break;
                }
                if GREP_VALUED.contains(letter) {
                    value = attached.is_empty();
                    break;
                }
            }
        } else if !matches!(text, "(" | ")") {
            break;
        }
    }
    commands
}

/// The command `git bisect run CMD ARGS…` runs at each step: the first word
/// as written, a shell line, and the others handed to it as words, as git
/// runs it (`sh -c 'CMD "$@"' CMD ARGS…`), so each is read quoted.
fn bisect_run(rest: &[Arg]) -> Option<Arg> {
    let (first, words) = match rest {
        [run, first, words @ ..] if run.known() == Some("run") => (first, words),
        _ => return None,
    };
    let mut line = first.text().to_string();
    for word in words {
        line.push(' ');
        match word.known() {
            Some(text) => line.push_str(&quoted(text)),
            None => line.push_str(word.text()),
        }
    }
    Some(
        if first.known().is_some() && words.iter().all(|word| word.known().is_some()) {
            Arg::Known(line)
        } else {
            Arg::Unknown(line)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_of_a_long_option_is_that_option() {
        assert!(is_long("--f", "force"));
        assert!(is_long("--force", "force"));
        assert!(is_long("--pr=now", "prune"));
        assert!(!is_long("--", "force"));
        assert!(!is_long("--=x", "force"));
        assert!(!is_long("--forced", "force"));
        assert!(!is_long("-f", "force"));
        assert!(!is_long("--no-force", "force"));
    }

    #[test]
    fn the_submodule_helper_is_a_submodule() {
        assert!(is_submodule("submodule"));
        assert!(is_submodule("submodule--helper"));
        assert!(!is_submodule("submodules"));
    }

    #[test]
    fn a_word_is_quoted_whatever_it_holds() {
        assert_eq!(quoted("a b"), "'a b'");
        assert_eq!(quoted("it's"), r"'it'\''s'");
    }
}
