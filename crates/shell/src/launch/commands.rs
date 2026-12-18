// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The words that start a command of their own (`coproc`, `time`, `!`, `{`,
//! `repeat`), and the assignments that stand before a command.

use super::{runs, Launch, ShellFamily};
use crate::unit::{Arg, Split, Unit};
use std::borrow::Cow;

/// Whether another program's output is piped into the unit.
pub(super) fn piped(unit: &Unit) -> bool {
    unit.stage.is_some_and(|stage| stage.index > 0)
}

/// Whether the unit is handed an input of its own: another program's output
/// piped into it, or a file, a here-document or a here-string redirected
/// onto it (`python < x.py`).
pub(super) fn fed(unit: &Unit) -> bool {
    piped(unit) || unit.stdin.is_some()
}

/// What `coproc` runs: the first word past an optional name, the `{` words
/// that open a group (`coproc NAME { { cmd; }; }`), and what stands before a
/// command (`NAME=value` words, `!`). A loop, a conditional or a function
/// after it (`coproc while …; do …; done`, also inside a group) is cut into
/// pieces by the grammar, its body behind the program `do`, so it is not
/// read.
pub(crate) fn coproc(words: Operands<'_>) -> Launch {
    command_after(words, coproc_name(words.args), false)
}

/// How many words name a `coproc` (`coproc NAME { … }`): one or none. A
/// name stands before a group or a compound command; before a simple
/// command the first word is the program.
pub(crate) fn coproc_name(args: &[Arg]) -> usize {
    let word = |at: usize| args.get(at).and_then(Arg::known);
    let opens = |at: usize| word(at).is_some_and(opens_group);
    let compound = |at: usize| word(at).is_some_and(|text| COMPOUND.contains(&text));
    let stuck = |at: usize| word(at).is_some_and(stuck_group);
    usize::from(!opens(0) && !stuck(0) && (opens(1) || stuck(1) || compound(1)))
}

/// How many groups a `coproc` opens when its words past the name are only
/// `{` words, the group's commands on the lines after it (`coproc NAME {`,
/// a newline, `ls`): `None` when it has other words, or none.
pub(super) fn coproc_opens_only(args: &[Arg]) -> Option<usize> {
    let rest = args.get(coproc_name(args)..).unwrap_or_default();
    (!rest.is_empty() && rest.iter().all(|arg| arg.known().is_some_and(opens_group)))
        .then(|| coproc_groups(rest))
}

/// The groups `args`, a zsh `repeat`'s, open, and whether they open a list
/// after `do`, when nothing comes after them: `repeat 3 {` and `repeat 3
/// do` with the body on the lines after them.
pub(super) fn repeat_opens_only(args: &[Arg]) -> Option<(usize, bool)> {
    let rest = args.get(1..).unwrap_or_default();
    let mut opens_do = false;
    for arg in rest {
        match arg.known() {
            Some("do") => opens_do = true,
            Some(text) if opens_group(text) => {}
            _ => return None,
        }
    }
    (!rest.is_empty()).then(|| (coproc_groups(rest), opens_do))
}

/// What runs after a word that starts a command of its own (`coproc`,
/// `time`, `!`, `{`, zsh's `repeat`), from the word at `at`: the first word
/// past the `{` words that open a group, `!` and `NAME=value` words, and,
/// after `repeat`, the `do` that opens its list. A loop, a conditional or a
/// function there (`time for …; do …; done`, also inside a group) is cut
/// into pieces by the grammar, its body behind the program `do`, so it is
/// not read; nor is a group whose `{` is stuck to a word (`{rm`), a group
/// zsh runs that the grammar reads as a program.
pub(super) fn command_after(words: Operands<'_>, mut at: usize, repeat: bool) -> Launch {
    let args = words.args;
    let word = |at: usize| args.get(at).and_then(Arg::known);
    // An assignment is stepped over whatever its value: one only known when
    // it runs (`X=$(f)`, `X="$y"`) is the command's own too. A word that
    // only reads as one, by its value (`'X'=v`), is the program, and so is
    // a word given to the program a wrapper runs: `command time X=v cmd`
    // runs a program named `X=v`.
    while words.steps_over(at)
        || word(at).is_some_and(|text| opens_group(text) || text == "!" || (repeat && text == "do"))
    {
        at += 1;
    }
    if word(at).is_some_and(|text| COMPOUND.contains(&text)) {
        Launch::Opaque("starts a compound command that cannot be read")
    } else if word(at).is_some_and(stuck_group) {
        Launch::Opaque("starts a group whose commands cannot be read")
    } else if word(at).is_some_and(|text| is_assignment(text) && !text.contains('/')) {
        // A word that reads as an assignment and was not stepped over is a
        // program of that name, which no one writes on purpose (`time
        // 'X'=1 cmd`, `command time X=1 cmd`); the guard does not say
        // the line is safe. A path (`X=/../bin/rm`) is judged where it lands.
        Launch::Unsure(LOOKS_LIKE_ASSIGNMENT, Box::new(runs(args, Some(at))))
    } else {
        runs(args, Some(at))
    }
}

/// Why the line is unknown when the program is a word that reads as an
/// assignment.
pub(super) const LOOKS_LIKE_ASSIGNMENT: &str = "runs a program named like a variable assignment";

/// Note the command after the assignments a word that starts a command steps
/// over (`time -p PATH=/tmp/e f`): it is a command with an assignment in front
/// of it.
pub(super) fn note_stepped_assignments(split: &mut Split, unit: &Unit) {
    let fish = split.reading_shell.family == Some(ShellFamily::Fish);
    let Some(first) = (0..unit.args.len().min(8)).find(|&at| assignment_at(unit, at, fish)) else {
        return;
    };
    let words: Vec<&str> = unit
        .args
        .iter()
        .enumerate()
        .skip(first)
        .skip_while(|(at, _)| assignment_at(unit, *at, fish))
        .filter_map(|(_, word)| word.known())
        .collect();
    split.note_prefixed(&words);
}

/// How many groups the words before what a `coproc` (or `time`, `!`,
/// `repeat`) runs open: each `{` of the words [`command_after`] steps over
/// (`{ {` is one word, two groups).
pub(super) fn coproc_groups(own: &[Arg]) -> usize {
    own.iter()
        .filter_map(Arg::known)
        .filter(|text| opens_group(text))
        .map(|text| text.matches('{').count())
        .sum()
}

/// Whether `key` is a word that starts a command of its own, which the
/// grammar reads as a program: bash's and zsh's `time`, `!`, the `{` of a
/// group, zsh's `repeat`.
///
/// fish's `begin`, `and`, `or` and `not` start one too: each runs the
/// command after the `NAME=value` words it is given, as `time` does.
pub(super) fn starts_command(key: &str, dialect: Option<ShellFamily>) -> bool {
    matches!(key, "time" | "!" | "repeat" | "nocorrect")
        || opens_group(key)
        || (dialect == Some(ShellFamily::Fish) && matches!(key, "begin" | "and" | "or" | "not"))
}

/// Whether `text` is a `{` stuck to a word (`{rm`), which zsh runs as a
/// group and the grammar reads as one word.
pub(super) fn stuck_group(text: &str) -> bool {
    text.starts_with('{') && !opens_group(text)
}

/// The words that open a compound command with a body of its own.
pub(super) const COMPOUND: [&str; 7] =
    ["while", "until", "if", "for", "select", "case", "function"];

/// The words that open the body of a loop or a branch of a conditional.
pub(super) const BODY: [&str; 4] = ["do", "then", "elif", "else"];

/// Whether `text` is the `{` of a group, or several of them in one word: the
/// grammar reads `{ {` as one.
pub(crate) fn opens_group(text: &str) -> bool {
    text.starts_with('{') && text.chars().all(|c| c == '{' || c.is_whitespace())
}

/// Whether `text` is a `NAME=value` assignment, which the shell takes off
/// before the command (`NAME+=value` and `NAME[i]=value` too).
pub(crate) fn is_assignment(text: &str) -> bool {
    let Some((name, _)) = text.split_once('=') else {
        return false;
    };
    let name = name.strip_suffix('+').unwrap_or(name);
    let name = name.split_once('[').map_or(name, |(name, _)| name);
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `text` is a `NAME=value` assignment to fish: a name of letters,
/// digits and `_` directly followed by `=`. fish has no `NAME+=value` and no
/// `NAME[i]=value` before a command; the word is the program.
pub(super) fn is_fish_assignment(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Whether `arg` is a `NAME=value` assignment as it is written: a name that
/// is not quoted, an optional `+`, an `=`, at the start of the word, and
/// whatever value, one only known when it runs (`X=$(f)`, `X="$y"`, `X=$y`)
/// included.
pub(crate) fn is_assignment_word(arg: &Arg) -> bool {
    match arg {
        Arg::Known(text) => is_assignment(text),
        Arg::Unknown(text) => is_assignment(text),
        Arg::Template { source, .. } => is_assignment(source),
        Arg::Input | Arg::Null => false,
    }
}

/// Whether the argument at `at` of `unit` is a `NAME=value` assignment as
/// it is written: not one that only reads as one by its value (`'X'=v`,
/// `X\=v`, which the shell takes for the program). fish (`fish`) takes only
/// a plain name before the `=`, which `+=` and `[i]=` are not.
pub(super) fn assignment_at(unit: &Unit, at: usize, fish: bool) -> bool {
    unit.args.get(at).is_some_and(|arg| {
        let word = if fish {
            match arg {
                Arg::Known(text) | Arg::Unknown(text) => is_fish_assignment(text),
                Arg::Template { source, .. } => is_fish_assignment(source),
                Arg::Input | Arg::Null => false,
            }
        } else {
            is_assignment_word(arg)
        };
        word && !unit.lookalike(at)
    })
}

/// Whether `wrapper`, a word taken off in front of a program, is a word of
/// the shell itself, which runs the command after it and steps over its
/// `NAME=value` words: `time`, `!`, a `{` that opens a group, `coproc`, zsh's
/// `repeat` and its `do`, fish's `begin`, `and`, `or` and `not`. Any other
/// wrapper (`command`, `env`, `sudo`, `timeout`, `xargs`, `find -exec`, ...)
/// runs a program, and `time`, `!` or `not` after one is a program of that
/// name, which takes no assignments: its first word is the program. fish's
/// `command` and `builtin` are among those, and so is whatever the guard does
/// not know.
pub(super) fn is_shell_word(wrapper: &str) -> bool {
    matches!(
        wrapper,
        "time" | "!" | "coproc" | "repeat" | "do" | "begin" | "and" | "or" | "not" | "nocorrect"
    ) || opens_group(wrapper)
}

/// The arguments of a word that starts a command of its own (`time`, `!`,
/// `{`, `coproc`, fish's `not`), with what it needs to step over the words
/// before the program: which of them are assignments as they are written
/// (`fish`: as fish takes them), and whether the word is a program a wrapper
/// runs, one that steps over nothing.
#[derive(Clone, Copy)]
pub(crate) struct Operands<'a> {
    args: &'a [Arg],
    unit: Option<&'a Unit>,
    fish: bool,
}

/// The files `source` and `.` run, from their `args`: the first operand after
/// a `--`, and with `-p PATH` (bash 5.3), the file of that name in each folder
/// of the list `PATH` names, or the word that is only known when it runs.
pub(crate) fn sourced(args: &[Arg]) -> Vec<Cow<'_, Arg>> {
    fn skip(args: &[Arg]) -> &[Arg] {
        match args.first().and_then(Arg::known) {
            Some("--") => args.get(1..).unwrap_or_default(),
            _ => args,
        }
    }
    let args = skip(args);
    if args.first().and_then(Arg::known) != Some("-p") {
        return args.first().map(Cow::Borrowed).into_iter().collect();
    }
    let Some((dirs, rest)) = args.get(1..).and_then(<[Arg]>::split_first) else {
        return Vec::new();
    };
    let Some(file) = skip(rest).first() else {
        return vec![Cow::Borrowed(dirs)];
    };
    match (dirs.known(), file.known()) {
        (Some(dirs), Some(name)) if !name.contains('/') => dirs
            .split(':')
            .map(|dir| match dir {
                "" => Arg::Known(name.to_string()),
                dir => Arg::Known(format!("{}/{name}", dir.trim_end_matches('/'))),
            })
            .map(Cow::Owned)
            .collect(),
        (None, Some(name)) if !name.contains('/') => vec![Cow::Borrowed(dirs)],
        _ => vec![Cow::Borrowed(file)],
    }
}

/// A script path that is the program's own input: what is piped into it.
pub(crate) fn is_stdin(path: &str) -> bool {
    matches!(path, "-" | "/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
}

impl<'a> Operands<'a> {
    /// The arguments of `unit`, read as fish's when `fish`.
    pub(crate) fn of(unit: &'a Unit, fish: bool) -> Self {
        Self {
            args: &unit.args,
            unit: Some(unit),
            fish,
        }
    }

    /// `args`, of which nothing is known but their values.
    pub(crate) fn of_values(args: &'a [Arg]) -> Self {
        Self {
            args,
            unit: None,
            fish: false,
        }
    }

    /// Whether the word at `at` is one the word steps over: an assignment
    /// as it is written, when the word is the shell's and every wrapper in
    /// front of it is a word of the shell too, never a program's.
    fn steps_over(&self, at: usize) -> bool {
        match self.unit {
            Some(unit) => {
                assignment_at(unit, at, self.fish)
                    && !unit.form.plain_time
                    && unit.wrappers.iter().all(|wrapper| is_shell_word(wrapper))
            }
            None => self.args.get(at).is_some_and(is_assignment_word),
        }
    }
}
