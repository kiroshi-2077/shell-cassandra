// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The aliases a line defines, and the uses of them it has after.

use super::{add_launched, fish_aliases, ShellFamily, MAX_FORKS};
use crate::fish::Spelling;
use crate::unit::{Arg, Split, Unit};
use crate::{fish, unit, Problem, Shell};

/// Read each `NAME=VALUE` of the `alias` at `shell_at` as a body of its
/// own. A use of the name runs the value in this shell, where the line is
/// then, as a call runs a function's body: it is read as one (see
/// [`Split::end_body`]), and its `cd` moves the line. A function of its own,
/// so that what it holds is not on the stack of [`add_launched`] in the
/// deepest walk of a nested line.
#[inline(never)]
pub(super) fn define_aliases(split: &mut Split, shell_at: usize, shell: Shell, depth: usize) {
    let fish = split.reading_shell.family == Some(ShellFamily::Fish);
    let definitions: Vec<(String, String)> = split
        .output
        .units
        .get(shell_at)
        .map(|alias| {
            if fish {
                fish_aliases(&alias.args)
            } else {
                aliases(&alias.args)
            }
            .into_iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
        })
        .unwrap_or_default();
    for (name, value) in definitions {
        // What fish's alias holds is fish code, spelled as the grammar reads
        // it; what cannot be is read as written, and the line is unknown.
        let value = match fish.then(|| fish::to_posix(&value)) {
            Some(Spelling::Other(spelled)) => spelled,
            _ => value,
        };
        // One the line surely runs, in this shell, takes the place of those
        // before it.
        let replaces =
            split.depth.branches == 0 && split.depth.repeats == 0 && split.depth.subshell == 0;
        let first = split.output.units.len();
        split.depth.branches += 1;
        split.depth.bodies += 1;
        split.depth.repeats += 1;
        split.begin_body();
        split.definitions.last_read = 0..0;
        unit::script_in(split, &value, shell, depth + 1, true);
        let command = std::mem::take(&mut split.definitions.last_read);
        split.alias_command(&name, command, replaces);
        split.end_body(Some(&name));
        split.depth.repeats -= 1;
        split.depth.bodies -= 1;
        split.depth.branches -= 1;
        split.alias_body(&name, first..split.output.units.len());
    }
}

/// The words in front of a command after which zsh and bash still expand
/// an alias in its place: `time` (and `!`, which is no wrapper), and zsh's
/// `nocorrect`. Behind any other (`sudo x`, `env x`, `command x`,
/// `builtin x`, `noglob x`) the name is a program's.
pub(super) fn expands_alias(wrappers: &[String]) -> bool {
    wrappers
        .iter()
        .all(|wrapper| matches!(wrapper.as_str(), "time" | "nocorrect"))
}

/// The most commands one use of an alias is read as, through the aliases
/// its value's last command names in turn.
pub(super) const MAX_ALIAS_READINGS: usize = 16;

/// What a use of an alias the line defines runs when it has words of its
/// own, as the shell expands it: the last command of the alias's value with
/// the use's words after its own (`alias x='rm -rf'; x /etc` runs `rm -rf
/// /etc`, `alias x='env '; x rm -rf /etc` runs `env rm -rf /etc`), one for
/// each value the alias may have. When that command names an alias in turn
/// it is expanded too, but never an alias the expansion has already gone
/// through (`alias rm='rm -i'; rm -rf build` runs `rm -i -rf build`).
/// `None` when `unit` is no such use. A use without words runs the value as
/// it is, which is read where the alias is defined, and placed from where
/// the use is made (see [`Split::alias_body`]).
#[inline(never)]
pub(super) fn alias_readings(split: &mut Split, unit: &Unit) -> Option<Vec<Unit>> {
    if unit.shell != Shell::Posix || unit.args.is_empty() || !expands_alias(&unit.wrappers) {
        return None;
    }
    split.alias_commands(unit.program.known()?)?;
    let mut readings = Vec::new();
    let mut todo = vec![(unit.clone(), Vec::<String>::new())];
    while let Some((mut current, mut seen)) = todo.pop() {
        let name = current
            .program
            .known()
            .filter(|name| {
                expands_alias(&current.wrappers) && !seen.iter().any(|seen| seen == name)
            })
            .map(str::to_string);
        let commands = name
            .as_deref()
            .and_then(|name| split.alias_commands(name))
            .map(|commands| match commands {
                unit::AliasCommands::Known(known) => Some(known.to_vec()),
                unit::AliasCommands::Unread => None,
            });
        let (Some(name), Some(commands)) = (name, commands) else {
            current.read_as.aliased = true;
            readings.push(current);
            continue;
        };
        let Some(commands) = commands else {
            split.problem(Problem::Unknown);
            current.read_as.aliased = true;
            readings.push(current);
            continue;
        };
        if commands.is_empty() {
            current.read_as.aliased = true;
            readings.push(current);
            continue;
        }
        seen.push(name);
        for at in commands {
            let Some(last) = split.output.units.get(at) else {
                continue;
            };
            split.definitions.alias_words += last.args.len();
            if split.definitions.alias_words > unit::MAX_ALIAS_WORDS
                || readings.len() + todo.len() >= MAX_ALIAS_READINGS
            {
                split.problem(Problem::Opaque);
                current.read_as.aliased = true;
                readings.push(current);
                return Some(readings);
            }
            todo.push((joined(&current, last), seen.clone()));
        }
    }
    Some(readings)
}

/// `last`, the last command of an alias's value, with the words of `used`, a
/// use of the alias, after its own, run where the use is.
#[inline(never)]
pub(super) fn joined(used: &Unit, last: &Unit) -> Unit {
    let mut unit = used.clone();
    unit.program = last.program.clone();
    unit.form.plain_time = last.form.plain_time;
    unit.args = last.args.iter().chain(&used.args).cloned().collect();
    // Which words only read as assignments, when both units know theirs.
    unit.lookalikes =
        if last.lookalikes.len() == last.args.len() && used.lookalikes.len() == used.args.len() {
            last.lookalikes
                .iter()
                .chain(&used.lookalikes)
                .copied()
                .collect()
        } else {
            Vec::new()
        };
    unit.wrappers.extend(last.wrappers.iter().cloned());
    unit
}

/// When `unit` is a use of an alias with words of its own, add it and the
/// readings of what it runs (see [`alias_readings`]): the use itself, by its
/// name, is a call of the alias's value, placed where it is made; each
/// reading is judged as a command written there, with at most `wrappers`
/// more to come off. One reading takes the place of `unit`, which
/// [`add_launched`] goes on with (`false`); each of two or more may be the
/// one that runs, so each is read as a branch, and all are added (`true`).
/// A function of its own, so that what it holds is not on the stack of
/// [`add_launched`] in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn add_aliased(
    split: &mut Split,
    unit: &mut Unit,
    depth: usize,
    wrappers: usize,
) -> bool {
    let Some(mut readings) = alias_readings(split, unit) else {
        return false;
    };
    split.push(unit.clone());
    if readings.len() < 2 {
        if let Some(only) = readings.pop() {
            *unit = only;
        }
        return false;
    }
    split.depth.branches += 1;
    for (index, reading) in readings.into_iter().enumerate() {
        if index > 0 && !split.fork(MAX_FORKS) {
            split.problem(Problem::Opaque);
            break;
        }
        add_launched(split, reading, depth, wrappers, None);
    }
    split.depth.branches -= 1;
    true
}

/// The name and value of each alias `alias NAME=VALUE…` defines: every word
/// that holds one, after a `--` that ends the options.
pub(super) fn aliases(args: &[Arg]) -> Vec<(&str, &str)> {
    let words = match args.split_first() {
        Some((first, rest)) if first.known() == Some("--") => rest,
        _ => args,
    };
    words
        .iter()
        .filter_map(Arg::known)
        .filter_map(|word| word.split_once('='))
        .filter(|(name, value)| !name.is_empty() && !name.starts_with('-') && !value.is_empty())
        .collect()
}

/// The first word of an `alias` only known when it runs, after a `--` that
/// ends the options: its name or its value may be anything, so what a call
/// of the alias runs is not read.
pub(super) fn unread_alias(args: &[Arg]) -> Option<&Arg> {
    let words = match args.split_first() {
        Some((first, rest)) if first.known() == Some("--") => rest,
        _ => args,
    };
    words.iter().find(|word| word.known().is_none())
}
