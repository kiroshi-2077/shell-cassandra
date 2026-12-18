// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Interpreter arguments specific to the Windows Python launcher.

use crate::program::is_py_launcher;
use crate::unit::Arg;

/// The arguments the interpreter `key` reads as its own options: all of
/// them, but for the Python launcher `py`, whose first word may pick the
/// Python it starts (`-3`, `-3.12`, `-3.12-64`, `-V:3.12`), which reads the
/// rest. PowerShell reads `-3` as a number, a word it computes: as written,
/// it is the same word.
pub(crate) fn own_args<'a>(key: &str, args: &'a [Arg]) -> &'a [Arg] {
    match args.split_first() {
        Some((first, rest)) if is_py_launcher(key) && picks_python(first.text()) => rest,
        _ => args,
    }
}

/// Whether `text`, the first word of `py`, picks the Python it runs.
pub(super) fn picks_python(text: &str) -> bool {
    if text.starts_with("-V:") || text.starts_with("--version:") {
        return true;
    }
    text.strip_prefix('-').is_some_and(|version| {
        version.starts_with(|c: char| c.is_ascii_digit())
            && version
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
    })
}

/// The Python `py` starts is Python 3 when its first word says so (`-3`,
/// `-3.12`, `-V:3.12`); otherwise it is the default its own settings name.
pub(crate) fn py_picks_three(args: &[Arg]) -> bool {
    args.first()
        .map(Arg::text)
        .filter(|text| picks_python(text))
        .is_some_and(|text| {
            text.trim_start_matches('-')
                .trim_start_matches("V:")
                .trim_start_matches("version:")
                .starts_with('3')
        })
}

/// Whether `py` is only asked to list the Pythons it knows (`-0`, `-0p`,
/// `--list`, `--list-paths`), which runs none.
pub(super) fn py_lists(args: &[Arg]) -> bool {
    matches!(
        args.first().and_then(Arg::known),
        Some("-0" | "-0p" | "--list" | "--list-paths")
    )
}
