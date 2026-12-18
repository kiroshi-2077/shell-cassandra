// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! cmd's built-in commands and the Windows tools that delete or copy, by the switches each
//! takes.

use crate::unit::{switch_names, switch_value, Arg, Unit};
use std::borrow::Cow;

/// Whether the program is written with its `.exe` (`sort.exe`,
/// `C:\Windows\System32\SORT.EXE`): the program itself, where the bare name
/// may be a PowerShell alias.
pub(super) fn names_exe(unit: &Unit) -> bool {
    unit.program.known().is_some_and(|program| {
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
        name.trim_end_matches(['.', ' '])
            .to_ascii_lowercase()
            .ends_with(".exe")
    })
}

/// What `sdelete` is given: its operands, and whether `-z` or `-c` makes
/// them drives whose free space it overwrites, not files it deletes. Its
/// options start with `-` or `/` (`-s`, `/q`, `-p 3`); `-p` takes the number
/// of passes.
pub(super) fn sdelete(args: &[Arg]) -> (Vec<&Arg>, bool) {
    let mut operands = Vec::new();
    let mut free = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let option = arg
            .known()
            .and_then(|text| text.strip_prefix(['-', '/']))
            .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()));
        match option.map(str::to_ascii_lowercase).as_deref() {
            Some("z" | "c") => free = true,
            Some("p") => {
                iter.next();
            }
            Some(_) => {}
            None => operands.push(arg),
        }
    }
    (operands, free)
}

/// The switches of `robocopy` that name a log file it writes: `/LOG+:` and
/// `/UNILOG+:` add to it, the others replace it.
pub(super) const ROBOCOPY_LOGS: [&str; 4] = ["log", "log+", "unilog", "unilog+"];

/// Whether `arg` is a `/NAME:value` switch with one of `names`, its value
/// known or only known when it runs (`/LOG:%X%`).
pub(super) fn valued(arg: &Arg, names: &[&str]) -> bool {
    written(arg).is_some_and(|text| switch_value(&text, names).is_some())
}

/// The text of `arg` as the program reads a switch: its value, or, for one
/// known only when it runs, its text with each expansion as written and
/// without the quotes a program never sees (`/LOG:%X%`, `"/LOG:%X%"`).
/// `None` for the input of a pipeline and `$null`.
pub(super) fn written(arg: &Arg) -> Option<Cow<'_, str>> {
    match arg {
        Arg::Known(text) => Some(Cow::Borrowed(text)),
        Arg::Unknown(text) | Arg::Template { text, .. } => Some(Cow::Owned(text.replace('"', ""))),
        Arg::Input | Arg::Null => None,
    }
}

/// Whether `text` is a switch `program`, one of cmd's built-in commands or
/// `xcopy`, takes: a switch by its shape (see [`crate::unit::is_switch`]) whose every name
/// is one of the program's. cmd's built-ins never read a quoted word as a
/// switch, and the quotes are gone by here, so `rd /s /q "/Users"` names the
/// folder `\Users`: a name the program does not take is a path, judged
/// where it lands (`del /Users` is no switch either, only an error).
pub(super) fn takes(program: &str, text: &str) -> bool {
    let names: &[&str] = match program {
        "del" | "erase" => &["p", "f", "s", "q"],
        "rd" | "rmdir" => &["s", "q"],
        "copy" => &["a", "b", "d", "v", "n", "y", "-y", "z", "l"],
        "move" => &["y", "-y"],
        "mklink" => &["d", "h", "j"],
        "xcopy" => &[
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q",
            "r", "s", "t", "u", "v", "w", "x", "y", "-y", "z", "exclude", "compress",
        ],
        _ => &[],
    };
    switch_names(text).is_some_and(|run| {
        run.iter().all(|name| {
            let name = name.to_ascii_lowercase();
            names.contains(&name.as_str())
                // `del /a`, `/ah`, `/a-h`: the attributes of the files to
                // delete.
                || (matches!(program, "del" | "erase")
                    && name
                        .strip_prefix('a')
                        .is_some_and(|rest| rest.chars().all(|c| "rhsailo-".contains(c))))
        })
    })
}

/// The arguments of `program` that are not switches it takes (see
/// [`takes`]).
pub(super) fn taken<'a>(program: &str, args: &'a [Arg]) -> Vec<&'a Arg> {
    args.iter()
        .filter(|arg| !arg.known().is_some_and(|text| takes(program, text)))
        .collect()
}

/// The operands of cmd's built-in commands (`del`, `rd`, `copy`, `move`),
/// which also end an argument at `,`, `;` and `=`: `rd /s /q x,C:\Users\me`
/// is two folders. Each part is a switch `program` takes (see [`takes`]) or
/// an operand of its own, so `/q;//evil/s` is the switch `/q` and a share.
pub(super) fn builtin<'a>(
    program: &str,
    args: impl IntoIterator<Item = &'a Arg>,
) -> Vec<Cow<'a, Arg>> {
    args.into_iter()
        .flat_map(|arg| match arg {
            // A word cmd does not split is the argument itself.
            Arg::Known(text) if !text.is_empty() && !text.contains([',', ';', '=']) => {
                vec![Cow::Borrowed(arg)]
            }
            Arg::Known(text) => text
                .split([',', ';', '='])
                .filter(|part| !part.is_empty())
                .map(|part| Cow::Owned(Arg::Known(part.to_string())))
                .collect::<Vec<_>>(),
            other => vec![Cow::Borrowed(other)],
        })
        .filter(|arg| !arg.known().is_some_and(|text| takes(program, text)))
        .collect()
}
