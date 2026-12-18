// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! How far down a place a read reaches: a program that goes through every folder below the ones it
//! is given.

use crate::powershell::Params;
use crate::unit::{has_flag, Arg, Unit};
use crate::Shell;

/// Whether the program reads every folder below the ones it is given:
/// `grep -r`, `rg`, `cp -r`, `rsync -a`, `tar`, `zip -r`, `diff -r`; in cmd
/// `findstr /s`, `xcopy /s`, `robocopy /s`; in PowerShell `Copy-Item
/// -Recurse`.
pub(crate) fn recursive(unit: &Unit, key: &str) -> bool {
    let args = unit.args.as_slice();
    match (unit.shell, key) {
        (Shell::Posix, "rg" | "tar") => true,
        (Shell::Posix, "grep" | "egrep" | "fgrep") => {
            has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, None, Some("dereference-recursive"))
        }
        (Shell::Posix, "cp" | "rsync") => {
            has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, Some('a'), Some("archive"))
        }
        (Shell::Posix, "diff" | "zip") => has_flag(args, Some('r'), Some("recursive")),
        (Shell::PowerShell, "copy-item") => Params::read(args)
            .named
            .iter()
            .any(|(name, _)| "recurse".starts_with(name.as_str())),
        (Shell::PowerShell | Shell::Cmd, "tar") => true,
        // `findstr` takes `-` for `/`, and runs its switches together.
        (Shell::PowerShell | Shell::Cmd, "findstr") => findstr_recursive(args),
        (Shell::PowerShell | Shell::Cmd, "xcopy" | "robocopy") => ["s", "e", "mir"]
            .iter()
            .any(|switch| crate::unit::has_switch(args, switch)),
        _ => false,
    }
}

/// Whether a `findstr` argument is the switch `s`, which searches every
/// folder below, alone or run on to others (`/sI`, `-s`, `/s/b`), with `/` or
/// `-`.
fn findstr_recursive(args: &[Arg]) -> bool {
    args.iter().filter_map(Arg::known).any(|text| {
        text.strip_prefix(['/', '-']).is_some_and(|body| {
            body.split(':')
                .next()
                .is_some_and(|names| names.to_ascii_lowercase().contains('s'))
        })
    })
}

/// Whether a listing goes through every folder below the places it is given:
/// `Some(true)` when what it hands on is entries of those folders, as `find`
/// does (the folder it started from is the place's parent), `Some(false)`
/// when it hands on the folders themselves; `None` when it lists one level.
pub(crate) fn lists_down(unit: &Unit) -> Option<bool> {
    let args = unit.args.as_slice();
    let down = match (unit.shell, unit.key().as_deref()) {
        (Shell::Posix, Some("find")) => return Some(true),
        (Shell::Posix, Some("fd")) => true,
        (Shell::Posix, Some("ls")) => has_flag(args, Some('R'), Some("recursive")),
        (Shell::PowerShell, Some("get-childitem")) => Params::read(args)
            .named
            .iter()
            .any(|(name, _)| "recurse".starts_with(name.as_str())),
        (Shell::Cmd, Some("dir")) => crate::unit::has_switch(args, "s"),
        _ => false,
    };
    down.then_some(false)
}
