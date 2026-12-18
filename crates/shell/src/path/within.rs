// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Where a path lands against a folder: below it, above it, on its drive or
//! elsewhere.

use shell_cassandra_core::spelling::glob;

use super::{drive_of, found_below, found_in, is_letter, qualifier, start, whole_of, Start};
use crate::unit::Arg;
use crate::Shell;

/// `path` as seen from `dir`, where an earlier `cd` moved: a relative path
/// is joined to it, and is unknown when where it moved is.
pub(crate) fn within(dir: Option<&Arg>, path: &Arg, shell: Shell) -> Arg {
    let (Some(dir), Arg::Known(text)) = (dir, path) else {
        return path.clone();
    };
    // In PowerShell a rooted path with no drive (`\x`, `/x`) is the root of
    // the drive or share the folder before it is on, which after a `cd` to
    // another provider is that provider's, not the file system's.
    if shell == Shell::PowerShell && rooted(text) {
        return match root_of(dir) {
            Root::Plain => path.clone(),
            Root::Drive(drive) | Root::Share(drive) => Arg::Known(format!("{drive}{text}")),
            Root::Unknown => Arg::Unknown(text.clone()),
        };
    }
    // A relative path the file system provider names (`FileSystem::x`,
    // `Microsoft.PowerShell.Core\FileSystem::x`) is from the folder the line
    // is in, as a plain one is; after a `cd` to another provider, or to a
    // place only known when it runs, where it lands is only known then.
    if shell == Shell::PowerShell {
        if let Some((qualifier, rest)) = text.split_once("::") {
            let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
            if provider.eq_ignore_ascii_case("filesystem") && !rest.is_empty() {
                let inner = Arg::Known(rest.to_string());
                let joined = within(Some(dir), &inner, shell);
                return if joined == inner {
                    path.clone()
                } else if file_system_folder(dir) {
                    joined
                } else {
                    Arg::Unknown(text.clone())
                };
            }
        }
    }
    // `~` is the home of the provider the folder is in, and only the file
    // system has one: elsewhere the `cd ~` fails and stays where it was, so
    // the place is only known when it runs.
    if shell == Shell::PowerShell && home(text) && !file_system_folder(dir) {
        return Arg::Unknown(text.clone());
    }
    let drive =
        text.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && text[1..].starts_with(':');
    let absolute = text.starts_with(['/', '~'])
        || (shell != Shell::Posix && text.starts_with('\\'))
        || (shell != Shell::Posix && drive)
        || (shell == Shell::PowerShell
            && (text.contains("::") || qualifier(text, shell).is_some()));
    if absolute {
        // A path on a drive's own working directory (`C:x`) is not where a
        // `cd` on another drive, or this one, left it.
        if matches!(start(text, shell), Start::DriveRelative(..)) {
            return Arg::Unknown(text.clone());
        }
        return path.clone();
    }
    match dir {
        // After `cd C:` a path is on the drive's working directory (`C:x`),
        // not at the drive's root (`C:/x`).
        Arg::Known(dir) if shell != Shell::Posix && drive_of(dir).is_some() && dir.len() == 2 => {
            Arg::Known(format!("{dir}{text}"))
        }
        Arg::Known(dir) => Arg::Known(format!("{dir}/{text}")),
        _ => Arg::Unknown(text.clone()),
    }
}

/// Whether `text` is `~` or a path below it (`~\x`, `~/x`).
pub(super) fn home(text: &str) -> bool {
    text.strip_prefix('~')
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
}

/// Whether the PowerShell folder `dir` is on the file system: a disk, or no
/// drive at all. A provider drive, a provider path, and a place only known
/// when it runs are not.
pub(super) fn file_system_folder(dir: &Arg) -> bool {
    match root_of(dir) {
        Root::Plain | Root::Share(_) => true,
        Root::Drive(drive) => {
            let name = drive.trim_end_matches(':');
            is_letter(name) || name.eq_ignore_ascii_case("temp")
        }
        Root::Unknown => false,
    }
}

/// Whether `text` is a path rooted at the current drive, with no drive of its
/// own: `\x` or `/x`, but not a UNC path (`\\server\share`).
pub(super) fn rooted(text: &str) -> bool {
    text.starts_with(['\\', '/']) && !text[1..].starts_with(['\\', '/'])
}

/// The drive a PowerShell folder is on, as its root is read.
pub(super) enum Root {
    /// The file system's current drive: no earlier folder, or one that names
    /// no drive.
    Plain,
    /// A drive of its own: `HKCU:`, `Function:`, `C:`.
    Drive(String),
    /// A share of the file system, as its folder spells it:
    /// `\\server\share`, `\\?\UNC\server\share`.
    Share(String),
    /// Only known when it runs, or a provider path with no drive.
    Unknown,
}

/// The drive the folder `dir` is on.
pub(super) fn root_of(dir: &Arg) -> Root {
    match dir {
        Arg::Known(dir) => root_of_text(dir),
        _ => Root::Unknown,
    }
}

pub(super) fn root_of_text(dir: &str) -> Root {
    // `FileSystem::C:\x` is the file system's own path, and any other
    // provider's `Provider::path` has no drive to take the root of.
    if let Some((qualifier, rest)) = dir.split_once("::") {
        let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
        return if provider.eq_ignore_ascii_case("filesystem") {
            root_of_text(rest)
        } else {
            Root::Unknown
        };
    }
    if let Some(root) = share_root(dir) {
        return root;
    }
    match qualifier(dir, Shell::PowerShell) {
        Some((name, _)) => Root::Drive(format!("{name}:")),
        None => Root::Plain,
    }
}

/// The root of a folder spelled from two separators: a share
/// (`\\server\share\x`, `\\?\UNC\server\share\x`) is its own root, a long
/// path to a drive (`\\?\C:\x`) that drive's, and anything else (a device,
/// a share with no name) has no root the guard can read. `None` for a folder
/// that does not start so.
pub(super) fn share_root(dir: &str) -> Option<Root> {
    let separator = |c: char| matches!(c, '\\' | '/');
    let mut chars = dir.chars();
    if !(chars.next().is_some_and(separator) && chars.next().is_some_and(separator)) {
        return None;
    }
    let names: Vec<&str> = chars.as_str().split(separator).collect();
    // The first `count` names, each a plain name, as one root.
    let root = |count: usize| {
        let first = names.get(..count)?;
        first
            .iter()
            .all(|name| !matches!(*name, "" | "." | ".."))
            .then(|| format!("\\\\{}", first.join("\\")))
    };
    let share = match names.first().copied() {
        Some("?") => {
            let rest = shell_cassandra_core::spelling::verbatim(dir).unwrap_or_default();
            if let Some((letter, tail)) = rest.split_once(':') {
                if is_letter(letter) && (tail.is_empty() || tail.starts_with(separator)) {
                    return Some(Root::Drive(format!("{letter}:")));
                }
            }
            names
                .get(1)
                .filter(|kind| kind.eq_ignore_ascii_case("unc"))
                .and_then(|_| root(4))
        }
        Some(".") => None,
        _ => root(2),
    };
    Some(share.map_or(Root::Unknown, Root::Share))
}

/// How a listing hands on what it finds, as [`listed`] reads it.
#[derive(Clone, Copy)]
pub(crate) struct Found {
    /// The listing is narrowed to files inside its folders (a filter or
    /// `-Exclude`).
    pub(crate) filtered: bool,
    /// The listing goes through every folder below the ones it is given.
    pub(crate) recurses: bool,
    /// The listing hands on everything in a folder, the folder itself too:
    /// not `Get-Item`, which hands on the item as itself.
    pub(crate) whole: bool,
}

/// What a listing of `text` hands on, as paths the resolver reads: a
/// pattern is handed on as written, so the resolver judges it as it would
/// judge a delete of it (`..` applied, then what it can match), and with
/// `recurses` also as what it finds at any depth below the folder it starts
/// in, since its last part then matches in every folder below
/// (`Get-ChildItem *.yaml -Recurse`); a filtered listing hands files inside
/// its folder; a folder listed whole (`.`, `~`) hands everything in it,
/// which is the folder itself and what it holds (see [`WHOLE`]), unless it
/// is an item handed on as itself (`Get-Item`, not `whole`).
pub(crate) fn listed(text: &str, found: Found) -> Vec<String> {
    let Found {
        filtered,
        recurses,
        whole,
    } = found;
    match (glob::has_wildcard(text), filtered) {
        (true, _) if recurses => vec![text.to_string(), found_below(text)],
        (false, true) => vec![found_in(text)],
        (false, false) if whole => vec![whole_of(text)],
        _ => vec![text.to_string()],
    }
}
