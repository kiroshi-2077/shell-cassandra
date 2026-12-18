// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Listing and brace-expansion spelling helpers for file operands.

use std::borrow::Cow;

use crate::brace::braces;
use crate::detect::listed;
use crate::effect::operands as table;
use crate::powershell::Params;
use crate::unit::{Arg, Split, Unit};
use crate::Shell;

/// What a listing hands on, as places: `ls`, `find`, `fd`, `Get-ChildItem`, `echo`, `printf`.
pub(crate) fn lister(unit: &Unit) -> Option<Vec<Arg>> {
    if let Some(found) = listed(unit) {
        return Some(found);
    }
    let key = unit.key()?;
    let places = match key.as_str() {
        "echo" if unit.shell == Shell::Posix => {
            let words = unit.args.iter().skip_while(|arg| {
                arg.known().is_some_and(|text| {
                    text.len() > 1
                        && text.starts_with('-')
                        && text[1..].chars().all(|c| matches!(c, 'n' | 'e' | 'E'))
                })
            });
            return Some(words.cloned().collect());
        }
        "printf" if unit.shell == Shell::Posix => {
            return Some(unit.args.iter().skip(1).cloned().collect());
        }
        "write-output" | "echo" if unit.shell == Shell::PowerShell => {
            let params = Params::read(&unit.args);
            return Some(params.positional.into_iter().cloned().collect());
        }
        "fd" if unit.shell == Shell::Posix => table::path_places(unit, "fd"),
        _ => return None,
    };
    let mut found: Vec<Arg> = places.into_iter().map(Cow::into_owned).collect();
    if found.is_empty() {
        found.push(Arg::Known(".".to_string()));
    }
    Some(found)
}

/// Expand POSIX brace lists in an argument whose written source is still
/// known (a word only known when it runs, or with an expansion in it).
///
/// A known argument is not expanded here: the walk has already added the
/// words a brace list makes as a separate reading of the command (a shell
/// that does not expand braces runs it as written), and the text of a known
/// value no longer says whether its braces were quoted or escaped. Expanding
/// it here would turn `grep -E 'a{1,2}' f` or `cp 'a{1,2}' b` into words the
/// shell never makes.
pub(crate) fn spelled_args(unit: &Unit, split: &Split, _literal: bool) -> Option<Vec<Arg>> {
    let braced = |arg: &Arg| matches!(arg, Arg::Unknown(source) if source.contains(['{', '\'']));
    if unit.shell != Shell::Posix || !unit.args.iter().any(braced) {
        return None;
    }
    let mut changed = false;
    let mut args = Vec::with_capacity(unit.args.len());
    for arg in &unit.args {
        let list = match arg {
            Arg::Unknown(source) => braces(source, split),
            Arg::Known(_) | Arg::Template { .. } | Arg::Input | Arg::Null => None,
        };
        match list.filter(|list| !list.is_empty()) {
            Some(list) => {
                changed = true;
                args.extend(list);
            }
            None => args.push(arg.clone()),
        }
    }
    changed.then_some(args)
}
