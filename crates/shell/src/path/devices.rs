// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The devices a path may name, and the brace lists it may spell.

use shell_cassandra_core::Place;

use super::{flavour, start, Start};
use crate::unit::Arg;
use crate::Shell;

/// Whether a device spelling written from `dir` is a device wherever `dir`
/// is: in cmd and POSIX a `cd` is always to the file system. In PowerShell a bare
/// after a `cd` to the file system; after a `cd` to the registry, `Env:`,
/// or a place only known when it runs, it is an item's name, so it joins to
/// where the `cd` went. PowerShell's `$null` is not a spelling at all (see
/// [`Arg::Null`]).
pub(super) fn device_in_any_folder(dir: Option<&Arg>, shell: Shell) -> bool {
    if shell != Shell::PowerShell {
        return true;
    }
    match dir {
        None => true,
        Some(Arg::Known(dir)) => on_file_system(dir),
        Some(_) => false,
    }
}

/// Whether a PowerShell location is on the file system: a path with no
/// provider, or one the file system provider names.
pub(super) fn on_file_system(dir: &str) -> bool {
    if let Some((qualifier, _)) = dir.split_once("::") {
        let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
        return provider.eq_ignore_ascii_case("filesystem");
    }
    !matches!(
        start(dir, Shell::PowerShell),
        Start::Provider(_) | Start::Unknown
    )
}

/// Whether `text` names a device that holds nothing to read: the null
/// device, or in Windows the console (`NUL`, `/dev/null`, `CON`).
pub(crate) fn null_device(text: &str, shell: Shell) -> bool {
    device(text, shell) == Some(Place::Null)
}

/// A device a path names, by its spelling: the core's.
pub(super) fn device(text: &str, shell: Shell) -> Option<Place> {
    shell_cassandra_core::spelling::device(text, flavour(shell))
}

/// Whether `text` holds a brace list: a `{` with a `,` before a later `}`.
pub(crate) fn brace_list(text: &str) -> bool {
    match (text.find('{'), text.rfind('}')) {
        (Some(open), Some(close)) if open < close => text[open..close].contains(','),
        _ => false,
    }
}

/// Whether `text` holds a brace expansion bash and zsh spell out into words:
/// a brace list, or a sequence expression (`{1..3}`, `{a..c}`, `{1..9..2}`).
pub(crate) fn brace_expansion(text: &str) -> bool {
    // From each `{`, only to the next brace: the text between is the one a
    // sequence would be, and each is read once.
    brace_list(text)
        || text.match_indices('{').any(|(open, _)| {
            let after = text.get(open + 1..).unwrap_or_default();
            after.find(['{', '}']).is_some_and(|end| {
                after.as_bytes().get(end) == Some(&b'}') && sequence(&after[..end])
            })
        })
}

/// Whether `inner`, the text between a `{` and its `}`, is a sequence
/// expression: two integers or two single characters, and an integer step.
pub(crate) fn sequence(inner: &str) -> bool {
    let number = |part: &str| {
        let digits = part.strip_prefix(['-', '+']).unwrap_or(part);
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    };
    let single = |part: &str| part.chars().count() == 1;
    let parts: Vec<&str> = inner.split("..").collect();
    let (from, to, step) = match parts.as_slice() {
        [from, to] => (*from, *to, None),
        [from, to, step] => (*from, *to, Some(*step)),
        _ => return false,
    };
    step.is_none_or(number) && ((number(from) && number(to)) || (single(from) && single(to)))
}
