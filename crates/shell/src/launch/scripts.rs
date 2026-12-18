// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The programs that run a script: how fish reads what it is given, and how a
//! script handed to a `sh` is read as bash and as dash.

use super::{
    add_launched, aliases, command_after, define_aliases, fed, interpreters, is_shell, is_stdin,
    runs_users_shell, trap_inherited, unread_alias, unread_script, Launch, Operands, ShellFamily,
};
use crate::fish::Spelling;
use crate::unit::{Arg, ReadingShell, Reads, Split, Unit};
use crate::{dotglob, extended, fish, unit, Problem, Shell};
/// What the commands fish is given make of `key`, which `launch` read as
/// POSIX does: `source` and `.` given no file (or `-`, after `--` or not)
/// read their input, and one given a file after `--` runs it; `begin`, `and`,
/// `or` and `not` run the command after the `NAME=value` words they are
/// given; and `eval`, a `trap`'s action and an `alias`'s body are fish code,
/// so they are spelled as the grammar reads them, or the line is unknown.
pub(super) fn fish_launch(key: &str, unit: &Unit, launched: Launch) -> Launch {
    let args = &unit.args;
    match key {
        "source" | "." => {
            let rest = match args.first() {
                Some(Arg::Known(option)) if option == "--" => args.get(1..).unwrap_or_default(),
                _ => args,
            };
            match rest.first() {
                None => Launch::Reads(Reads::Shell),
                Some(Arg::Known(file)) if is_stdin(file) => Launch::Reads(Reads::Shell),
                Some(script) if rest.len() < args.len() && script.known().is_none() => {
                    Launch::Script(Shell::Posix, script.clone())
                }
                Some(_) => launched,
            }
        }
        // fish takes `NAME=value` words before the command after each of
        // them, as bash does after `time`.
        "begin" | "and" | "or" | "not" if !args.is_empty() => {
            command_after(Operands::of(unit, true), 0, false)
        }
        "eval" | "trap" => match launched {
            Launch::Script(Shell::Posix, Arg::Known(text)) => match fish::to_posix(&text) {
                Spelling::Same => Launch::Script(Shell::Posix, Arg::Known(text)),
                Spelling::Other(spelled) => Launch::Script(Shell::Posix, Arg::Known(spelled)),
                Spelling::Unsure => Launch::Unsure(
                    interpreters::UNREAD_FISH,
                    Box::new(Launch::Script(Shell::Posix, Arg::Known(text))),
                ),
            },
            other => other,
        },
        "alias" => fish_alias(args, launched),
        _ => launched,
    }
}

/// What fish's `alias` defines: `alias NAME=BODY` and `alias NAME BODY`,
/// after the options `-s` and `--save` and the `--` that ends them. A first
/// word with an `=`, or any number of words but two, is read as the POSIX
/// `alias` reads it, which is more than fish does.
pub(super) fn fish_aliases(args: &[Arg]) -> Vec<(&str, &str)> {
    let mut words = args;
    while let Some((first, rest)) = words.split_first() {
        match first.known() {
            Some("-s" | "--save") => words = rest,
            Some("--") => {
                words = rest;
                break;
            }
            _ => break,
        }
    }
    if let [name, body] = words {
        if let (Some(name), Some(body)) = (name.known(), body.known()) {
            if !name.contains('=') {
                return if name.is_empty() || name.starts_with('-') {
                    Vec::new()
                } else {
                    vec![(name, body)]
                };
            }
        }
    }
    aliases(words)
}

/// What fish's `alias` is read as: each body it defines is fish code, read
/// where the alias is defined (see [`define_aliases`]), the first here to
/// start the read; one that cannot be spelled as the grammar reads it makes
/// the line unknown.
pub(super) fn fish_alias(args: &[Arg], launched: Launch) -> Launch {
    let definitions = fish_aliases(args);
    let Some((_, first)) = definitions.first() else {
        return launched;
    };
    let unsure = definitions
        .iter()
        .any(|(_, body)| fish::to_posix(body) == Spelling::Unsure);
    let known = Launch::Script(Shell::Posix, Arg::Known((*first).to_string()));
    let launch = match unread_alias(args) {
        Some(word) => Launch::Either(Box::new(known), Box::new(Launch::Unread(word.clone()))),
        None => known,
    };
    if unsure {
        Launch::Unsure(interpreters::UNREAD_FISH, Box::new(launch))
    } else {
        launch
    }
}

/// The shell `key` is, when it is csh, tcsh or fish: the shells whose
/// commands the guard reads with the POSIX grammar though they are not POSIX
/// ones.
pub(super) fn foreign_dialect(key: &str) -> Option<ShellFamily> {
    ShellFamily::of(key).filter(|family| {
        matches!(
            family,
            ShellFamily::Csh | ShellFamily::Tcsh | ShellFamily::Fish
        )
    })
}

/// Whether `key` hands the script it is given to `/bin/sh`: `sh` and `posh`
/// themselves, `watch`, and the programs that run a line through `sh -c`
/// (`git submodule foreach`, `git rebase -x`, `npx -c`, `npm exec -c`, a
/// package runner's shell mode, `mise exec -c`). That `sh` is dash on Debian
/// and Ubuntu, which has no `time` word, and bash on macOS, Fedora, Arch and
/// openSUSE, which keeps it in POSIX mode.
pub(super) fn runs_sh(key: &str) -> bool {
    key.starts_with("posh")
        || ShellFamily::of(key) == Some(ShellFamily::Sh)
        || matches!(
            key,
            "watch" | "git" | "npx" | "npm" | "pnpm" | "pnpx" | "pnx" | "yarn" | "bunx" | "mise"
        )
}

/// `launched`, what the program `key` does, read both ways when it hands a
/// script that names `time` to a `sh` (see [`runs_sh`]): as bash reads it,
/// and as dash does, where `time` is the program. A line takes the findings
/// of both. A script that does not name `time` reads the same either way.
pub(super) fn both_readings(key: &str, launched: Launch) -> Launch {
    fn names_time(launch: &Launch) -> bool {
        match launch {
            Launch::Script(_, script) | Launch::Elsewhere(_, script) => {
                script.text().contains("time")
            }
            Launch::Commands { commands, .. } => commands
                .iter()
                .any(|command| command.text().contains("time")),
            // Both read the same script, each from where it starts.
            Launch::Either(first, _) => names_time(first),
            Launch::In(_, _, inner) | Launch::Unsure(_, inner) => names_time(inner),
            _ => false,
        }
    }
    /// `launch` with each script it runs marked as the second reading.
    fn plain(launch: Launch) -> Launch {
        match launch {
            script @ (Launch::Script(..) | Launch::Elsewhere(..) | Launch::Commands { .. }) => {
                Launch::Plain(Box::new(script))
            }
            Launch::Either(first, second) => {
                Launch::Either(Box::new(plain(*first)), Box::new(plain(*second)))
            }
            Launch::In(folder, shell, inner) => Launch::In(folder, shell, Box::new(plain(*inner))),
            Launch::Unsure(reason, inner) => Launch::Unsure(reason, Box::new(plain(*inner))),
            other => other,
        }
    }
    if runs_sh(key) && names_time(&launched) {
        Launch::Either(Box::new(launched.clone()), Box::new(plain(launched)))
    } else {
        launched
    }
}

/// Add `unit`, read as `script` says it runs (a script a `sh` is given) with
/// its `time` the program, as the second reading of [`both_readings`]. It
/// leaves the wrappers the walk has not used (`wrappers` of them, `used`
/// already off), as each launch that reads `unit` again does.
pub(super) fn add_plain(
    split: &mut Split,
    unit: Unit,
    depth: usize,
    (wrappers, used): (usize, usize),
    script: Launch,
) {
    split.reading_shell.plain_reading = true;
    add_launched(split, unit, depth, wrappers - used, Some(script));
}

/// Which reading of a script a `sh` is given is made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    /// The first, as bash or any other shell reads it.
    First,
    /// The second, as dash reads it (see [`both_readings`]).
    Second,
}

/// Whether `time` in the script the program `key` runs is the program, not
/// the shell's word: in dash and ash, which have none, and in the second
/// reading (`second`) of what a `sh` is given (see [`both_readings`]). Any
/// other shell has the word, and what is not a shell (`eval`, `trap`) runs
/// its script where it stands (`outer`).
pub(super) fn time_is_program(key: &str, outer: bool, reading: Reading) -> bool {
    let second = reading == Reading::Second;
    match ShellFamily::of(key) {
        Some(ShellFamily::Dash) if !key.starts_with("posh") => true,
        Some(ShellFamily::Ash) => true,
        Some(_) => second,
        None if runs_sh(key) => second,
        None => outer,
    }
}

/// Start reading the commands the program `key` runs, and give back what the
/// shell read before was, to put back once they are read. What csh, tcsh and
/// fish are given is read with the POSIX grammar, and is theirs: `setenv` and
/// `set -x` export.
pub(super) fn enter_shell(reading: &mut ReadingShell, key: &str) -> ReadingShell {
    let plain = std::mem::take(&mut reading.plain_reading);
    let outer = *reading;
    if is_shell(key) {
        reading.family = foreign_dialect(key);
        reading.other = reading.family != Some(ShellFamily::Fish);
    } else if runs_users_shell(key) {
        // The user's own shell, which may be fish, whatever shell's code
        // the program is named in.
        reading.family = None;
        reading.other = false;
    }
    reading.plain = time_is_program(
        key,
        outer.plain,
        if plain {
            Reading::Second
        } else {
            Reading::First
        },
    );
    outer
}

/// The script `script` the program `key` runs, as it is read, and the text it
/// was written as when that is not what is read.
///
/// A `trap` action in double quotes is expanded when the trap is set and its
/// result read as code when it runs, as `eval "…"` does: whatever an
/// expansion holds becomes code. The text around the expansions is still
/// read. A script written as an ANSI-C word (`bash -c $'…'`) is the text it
/// decodes to, where the line is read in a shell that has them (`posix`).
fn script_to_read(
    split: &mut Split,
    key: &str,
    script: Arg,
    posix: bool,
) -> (Arg, Option<Box<str>>) {
    match script {
        Arg::Template {
            text,
            source: written,
            ..
        } if key == "trap" => {
            split.problem(Problem::Unknown);
            (Arg::Known(text), Some(written))
        }
        other => match crate::brace::ansi_word(&other) {
            Some(text) if posix && split.ansi_c_words() => (Arg::Known(text), None),
            _ => (other, None),
        },
    }
}

/// What launches a script: the program, the shell it runs the script in, whether
/// it runs it in a folder the line does not name, and how deep the line is.
#[derive(Clone, Copy)]
pub(super) struct Launching<'a> {
    pub(super) key: &'a str,
    pub(super) shell: Shell,
    pub(super) elsewhere: bool,
    pub(super) depth: usize,
}

/// Add `unit`, a program that runs `script` in `shell` (`bash -c '…'`,
/// `eval '…'`, `trap '…' EXIT`, `alias x='…'`), and what the script runs.
/// `elsewhere` says it runs it in a folder the line does not name (`git
/// submodule foreach`). A function of its own, so that what it holds is not
/// on the stack of [`add_launched`] in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn add_script(split: &mut Split, unit: Unit, launching: Launching<'_>, script: Arg) {
    let Launching {
        key,
        shell,
        elsewhere,
        depth,
    } = launching;
    // A shell started with the option on (`bash -O dotglob -c`,
    // `zsh -o globdots -c`) runs its script with it on.
    let is_posix_shell = is_shell(key) && shell == Shell::Posix;
    let starts_hidden = is_posix_shell && dotglob::starts_with(&unit.args);
    // And `zsh -o extendedglob -c` with zsh's extended patterns.
    let starts_extended =
        is_posix_shell && extended::starts_with(extended::EXTENDED_GLOB, &unit.args);
    // And `zsh -o autocd -c` with a command of one word run as a
    // `cd` to it.
    let starts_autocd = is_posix_shell && extended::starts_with(extended::AUTO_CD, &unit.args);
    let stage = unit.stage;
    // A shell handed a file or a pipe on its input hands it on
    // to what its script runs (`cmd /c python < x.py`).
    let hands_input = key != "trap" && fed(&unit);
    let inherited = key == "trap" && trap_inherited(&unit.args);
    // A script `xargs` or `parallel` hands to a shell runs once
    // for each item it reads, as a loop body runs: its `$1` and
    // `$@` are a different value each time, only known when it
    // runs.
    let per_item = key == "parallel"
        || unit
            .wrappers
            .iter()
            .any(|wrapper| matches!(wrapper.as_str(), "xargs" | "parallel"));
    let posix = unit.shell == Shell::Posix;
    let shell_at = split.output.units.len();
    split.push(unit);
    let (script, source) = script_to_read(split, key, script, posix);
    match script {
        Arg::Known(text) => {
            // A script in a process of its own sets its options
            // for itself; `eval` and `trap` run in this shell,
            // or in a subshell when they are a stage of a
            // pipeline, which can turn the option on but not
            // off. A `GLOBIGNORE` in front of any is in its
            // environment.
            let outer = split.hidden_snapshot();
            if starts_hidden || split.scoped_hidden() {
                split.hide_for_script();
            }
            if starts_extended {
                split.extend_glob();
            }
            // `autocd` too, which an `eval`, a `trap` or an
            // alias turns on for the line, as each runs in
            // this shell.
            let outer_autocd = split.options.autocd.on;
            if starts_autocd {
                split.turn_autocd_on();
            }
            // A `trap`'s script runs later: when the line ends,
            // or between its commands. It is a body, judged with
            // the option on if the line ever turns it on, and
            // nothing in it is certain to run before the line's
            // next unit.
            let later = (key == "trap").then(|| {
                split.depth.branches += 1;
                split.depth.bodies += 1;
                split.begin_later()
            });
            // `eval` runs in this shell: a `cd` in it moves the rest
            // of the line. In a pipeline only zsh's last stage
            // does, but as for a `cd` the guard counts any stage.
            // PowerShell's `Invoke-Expression` runs its string in
            // the session, which has one location.
            let here = key == "eval" || key == "invoke-expression";
            split.depth.inherits_input += usize::from(hands_input);
            split.depth.repeats += usize::from(per_item);
            // `git submodule foreach` runs its command in a folder
            // the line does not name; the rest of the line is
            // where it was.
            let outer_dir = elsewhere.then(|| split.dir_snapshot());
            if elsewhere {
                split.move_unknown("the folder it runs in");
            }
            let outer_shell = enter_shell(&mut split.reading_shell, key);
            let mark = here.then(|| split.variables_mark());
            if key == "alias" {
                define_aliases(split, shell_at, shell, depth);
            } else {
                unit::script_in(split, &text, shell, depth + 1, here);
            }
            // What it set of the variables programs read stays set.
            if let Some(mark) = mark {
                split.carry_since(&mark);
            }
            split.reading_shell.restore(outer_shell);
            if let Some(place) = outer_dir {
                split.restore_dir(place);
            }
            split.depth.repeats -= usize::from(per_item);
            split.depth.inherits_input -= usize::from(hands_input);
            if let Some(began) = later {
                split.depth.branches -= 1;
                split.depth.bodies -= 1;
                if let Some(source) = &source {
                    split.show_source(began, source);
                }
                split.end_later(began, inherited);
            }
            if !matches!(key, "eval" | "trap" | "alias") {
                split.options.autocd.on = outer_autocd;
            }
            if !matches!(key, "eval" | "trap") {
                split.restore_hidden(outer);
            } else if stage.is_some() {
                split.restore_hidden(outer.or(split.hidden_snapshot()));
            }
        }
        other => unread_script(split, &other),
    }
}
