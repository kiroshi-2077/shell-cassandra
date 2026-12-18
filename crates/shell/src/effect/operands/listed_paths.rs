// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The paths a program's arguments open, by what the program and its
//! options take as a file.

use std::borrow::Cow;

use super::{
    none, paths_of, takes_no_paths, DF, DIFF, DU, FD, FILE, GREP, HEAD, LESS, LS, REALPATH, RG,
    SORT, STAT, TAIL, WC,
};
use crate::powershell::Params;
use crate::unit::{Arg, Unit};
use crate::Shell;

/// The arguments of `unit` that are places its program opens, and the places
/// that switches name (`findstr /F:file`), which are not whole arguments.
pub(crate) fn path_places<'a>(unit: &'a Unit, key: &str) -> Vec<Cow<'a, Arg>> {
    let args = unit.args.as_slice();
    if takes_no_paths(unit.shell, key) {
        return Vec::new();
    }
    match (unit.shell, key) {
        (Shell::Posix, "ls") => paths_of(args, &LS),
        (Shell::Posix, "cat") => paths_of(args, &none()),
        (Shell::Posix, "wc") => paths_of(args, &WC),
        (Shell::Posix, "head") => paths_of(args, &HEAD),
        (Shell::Posix, "tail") => paths_of(args, &TAIL),
        (Shell::Posix, "stat") => paths_of(args, &STAT),
        (Shell::Posix, "du") => paths_of(args, &DU),
        (Shell::Posix, "df") => paths_of(args, &DF),
        (Shell::Posix, "realpath") => paths_of(args, &REALPATH),
        (Shell::Posix, "diff") => paths_of(args, &DIFF),
        (Shell::Posix, "sort") => paths_of(args, &SORT),
        (Shell::Posix, "file") => paths_of(args, &FILE),
        (Shell::Posix, "less") => paths_of(args, &LESS),
        (Shell::Posix, "grep" | "egrep" | "fgrep") => paths_of(args, &GREP),
        (Shell::Posix, "rg") => paths_of(args, &RG),
        (Shell::Posix, "fd") => paths_of(args, &FD),
        (Shell::Posix, "find") => borrowed(find_starts(args)),
        (Shell::PowerShell, _) => borrowed(powershell_paths(key, args)),
        (Shell::Cmd, _) => cmd_paths(key, args),
        // A reader this table has no entry for: every argument.
        _ => borrowed(args.iter().collect()),
    }
}

fn borrowed(args: Vec<&Arg>) -> Vec<Cow<'_, Arg>> {
    args.into_iter().map(Cow::Borrowed).collect()
}

/// The places a cmd program names. `findstr` takes switches with `/` or `-`
/// and runs letters together after one prefix, the one with a value last
/// (`/smf:file`, `-if:file`); `/s/b` is two runs. Three of its switches name
/// files: `/F:file` is a list of files to open, which the guard never sees, so
/// it is `Unknown` whatever it names; `/G:file` holds the search strings and
/// `/D:dir;dir` the folders to search, and their values are places. `/C:string`
/// and `/A:attr` are data. With `/G:` or `/C:` every operand is a file;
/// without either, the first operand is what to search for. A run with a letter
/// `findstr` does not know, or a value switch that is not last, is `Unknown`.
/// `dir` has `/`-switches that are all data (`/A:`, `/O:`, `/T:`) and `type`
/// has none. A value known only when it runs, or an operand that is, is an
/// operand, and so a place.
pub(super) fn cmd_paths<'a>(key: &str, args: &'a [Arg]) -> Vec<Cow<'a, Arg>> {
    let mut paths = Vec::new();
    let mut operands: Vec<&Arg> = Vec::new();
    let findstr = key == "findstr";
    let mut given = false;
    let unknown = || Cow::Owned(Arg::Unknown("a switch the guard does not read".to_string()));
    for arg in args {
        let text = arg.known();
        if findstr {
            match text.map(findstr_switch) {
                Some(Switch::Run { value, text }) => {
                    given |= matches!(value, Some('c' | 'g'));
                    match (value, text) {
                        (Some('g'), Some(text)) => {
                            paths.push(Cow::Owned(Arg::Known(text.to_string())));
                        }
                        (Some('d'), Some(text)) => paths.extend(
                            text.split(';')
                                .map(|folder| Cow::Owned(Arg::Known(folder.to_string()))),
                        ),
                        (Some('f'), _) => paths.push(unknown()),
                        _ => {}
                    }
                    continue;
                }
                Some(Switch::Unread) => {
                    paths.push(unknown());
                    continue;
                }
                Some(Switch::Operand) | None => {}
            }
        } else if text.is_some_and(crate::unit::is_switch) {
            continue;
        }
        operands.push(arg);
    }
    // The first operand is what to search for, when it is known: one known
    // only when it runs could be a switch.
    if findstr
        && !given
        && operands
            .first()
            .is_some_and(|first| first.known().is_some())
    {
        operands.remove(0);
    }
    paths.extend(operands.into_iter().map(Cow::Borrowed));
    paths
}

/// What an argument of `findstr` is.
pub(super) enum Switch<'a> {
    /// Not a switch: `//server/share`, a lone `-`, a name.
    Operand,
    /// A switch run the guard does not read.
    Unread,
    /// A switch run read, and the switch in it that takes a value (`a`, `c`,
    /// `d`, `f`, `g`), with the value.
    Run {
        value: Option<char>,
        text: Option<&'a str>,
    },
}

/// A `findstr` argument read as the switches it is: `/` or `-`, then letters
/// of `findstr`'s switches (`B E L R S I X V N M O P`, `OFF`, `OFFLINE`, and
/// `A C D F G`, which take `:value`, the last letter only); `/` also
/// separates runs (`/s/b`).
pub(super) fn findstr_switch(text: &str) -> Switch<'_> {
    let slash = text.starts_with('/');
    let Some(body) = text
        .strip_prefix('/')
        .or_else(|| text.strip_prefix('-'))
        .filter(|body| !body.is_empty())
    else {
        return Switch::Operand;
    };
    let (names, text) = match body.split_once(':') {
        Some((names, value)) => (names, Some(value)),
        None => (body, None),
    };
    let runs: Vec<&str> = if slash {
        names.split('/').collect()
    } else {
        vec![names]
    };
    if runs.iter().any(|run| run.is_empty()) {
        return Switch::Operand;
    }
    let mut value = None;
    for (at, run) in runs.iter().enumerate() {
        let lower = run.to_ascii_lowercase();
        if matches!(lower.as_str(), "off" | "offline") {
            continue;
        }
        for (place, letter) in lower.char_indices() {
            let last = at + 1 == runs.len() && place + letter.len_utf8() == lower.len();
            match letter {
                'b' | 'e' | 'l' | 'r' | 's' | 'i' | 'x' | 'v' | 'n' | 'm' | 'o' | 'p' => {}
                'a' | 'c' | 'd' | 'f' | 'g' if last => value = Some(letter),
                _ => return Switch::Unread,
            }
        }
    }
    // A value given to a run that ends in a switch that takes none, or a
    // switch that takes one given none.
    if text.is_some() != value.is_some() {
        return Switch::Unread;
    }
    Switch::Run { value, text }
}

/// The places a `find` searches: its arguments before the first test or
/// action, after its own options.
pub(super) fn find_starts(args: &[Arg]) -> Vec<&Arg> {
    let mut at = 0;
    while let Some(text) = args.get(at).and_then(Arg::known) {
        match text {
            "-H" | "-L" | "-P" => at += 1,
            "-D" | "-O" => at += 2,
            text if text.starts_with("-O") && text.len() > 2 => at += 1,
            _ => break,
        }
    }
    args.get(at..)
        .unwrap_or_default()
        .iter()
        .take_while(|arg| {
            !arg.known()
                .is_some_and(|text| text.starts_with('-') || text == "(" || text == "!")
        })
        .collect()
}

/// The places a PowerShell cmdlet names: `-Path` and `-LiteralPath` (of
/// `Get-ChildItem`, `Get-Item`, `Get-Content`, `Select-String`, `Test-Path`
/// and `Resolve-Path`), `Resolve-Path -RelativeBasePath`, and the positional
/// arguments (the first, for `Select-String`, is the pattern). The other
/// parameters of these name no place: `-Filter`, `-Include`, `-Exclude`,
/// `-Stream` (a stream's name), `-Encoding`, `-Delimiter`, `-Tail`,
/// `-TotalCount`, `-Pattern`, `-PathType`, `-OlderThan`. None writes.
pub(super) fn powershell_paths<'a>(key: &str, args: &'a [Arg]) -> Vec<&'a Arg> {
    let params = Params::read(args);
    let mut paths = params.values(&["path", "literalpath", "relativebasepath"]);
    let searching = matches!(key, "select-string" | "sls");
    let pattern = params.values(&["pattern"]);
    let skip = usize::from(searching && pattern.is_empty());
    // `Get-ChildItem` takes `-Depth` and `-Attributes` with a value, which is
    // no place. The shared parameter table does not know them (a name there
    // would swallow the target of a `Remove-Item -Depth ~`), so a value that
    // follows one, and is a number or an attribute's name, is left out here.
    let swallowed: Vec<&Arg> = if key == "get-childitem" {
        args.windows(2)
            .filter(|pair| listing_parameter(&pair[0]) && listing_value(&pair[1]))
            .map(|pair| &pair[1])
            .collect()
    } else {
        Vec::new()
    };
    paths.extend(
        params
            .positional
            .iter()
            .skip(skip)
            .copied()
            .filter(|arg| !swallowed.iter().any(|value| std::ptr::eq(*value, *arg))),
    );
    paths
}

/// Whether `arg` is `-Depth` or `-Attributes`, or an abbreviation of either
/// that no other parameter of `Get-ChildItem` shares (two letters at least).
pub(super) fn listing_parameter(arg: &Arg) -> bool {
    let Some(name) = arg.known().and_then(|text| text.strip_prefix('-')) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    name.len() >= 2
        && !name.contains(':')
        && ("depth".starts_with(&name) || "attributes".starts_with(&name))
}

/// Whether `arg` can be the value of `-Depth` or `-Attributes` and nothing
/// else: a number, or attribute names (`Hidden`, `!System`, `Hidden+System`)
/// with no separator, drive or dot in them.
pub(super) fn listing_value(arg: &Arg) -> bool {
    arg.known().is_some_and(|text| {
        !text.is_empty()
            && (text.chars().all(|c| c.is_ascii_digit())
                || text
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() || matches!(c, '!' | '+' | ',')))
    })
}

/// One argument read for its flag: what is known of it up to the first
/// expansion, and whether anything after that is unknown.
pub(crate) fn shape(arg: &Arg) -> Option<(&str, bool)> {
    match arg {
        Arg::Known(text) => Some((text, false)),
        Arg::Template { text, .. } => {
            let at = text.find(crate::posix::OPAQUE).unwrap_or(text.len());
            Some((&text[..at], true))
        }
        Arg::Unknown(_) | Arg::Input | Arg::Null => None,
    }
}
