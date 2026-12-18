// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The last name, the extension and the found marks of a path.

use super::flavour;
use crate::Shell;

/// The name an entry stands as that a search or a filtered listing finds
/// inside a folder (`find . -name '*.yaml'`, `Get-ChildItem -Filter`): which
/// one, the line does not show, so it may be any entry at any depth below
/// the folder. A name that is not a wildcard, a device or anything else a
/// path is read as, so the entry is judged as a plain file in the folder,
/// and then as what the folder holds. A path a line spells with it is read
/// the same way (`rm ./…`), which costs only a finding where the folder
/// holds a protected path.
pub(crate) const FOUND: &str = "\u{2026}";

/// The name that stands for a folder a search or a listing hands on whole
/// (`find . -type f`, `ls`, `Get-ChildItem -Recurse`): the folder itself,
/// judged as it is (a delete of it says so), and every entry below it,
/// which may be a protected path the folder holds. Read as [`FOUND`] is.
pub(crate) const WHOLE: &str = "\u{22ef}";

/// What a pattern whose last part matches in every folder below the one it
/// starts in finds (`Get-ChildItem *.yaml -Recurse`, `del /s *.yaml`): an
/// entry at any depth below that folder (see [`FOUND`]).
pub(crate) fn found_below(pattern: &str) -> String {
    let mut folder = pattern_folder(pattern);
    // A drive's root is its folder with the separator (`C:\*`).
    if folder.ends_with(':') {
        folder.push('\\');
    }
    found_in(&folder)
}

/// An entry a search finds inside `folder` (see [`FOUND`]).
pub(crate) fn found_in(folder: &str) -> String {
    format!("{folder}/{FOUND}")
}

/// `folder` handed on whole (see [`WHOLE`]).
pub(crate) fn whole_of(folder: &str) -> String {
    format!("{folder}/{WHOLE}")
}

/// The folder `text` stands for when it is exactly a folder handed on whole
/// (see [`WHOLE`]), not a path made from one: what a delete of it deletes.
pub(crate) fn whole_folder(text: &str) -> Option<&str> {
    let folder = text.strip_suffix(WHOLE)?.strip_suffix(['/', '\\'])?;
    Some(if folder.is_empty() { "/" } else { folder })
}

/// The folder a search or a listing found the entry `text` in, when `text`
/// is one, marked with `marker`, or is made from one (`-exec cp {} {}.bak`):
/// what comes before the first `marker` part.
pub(crate) fn marked_folder<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let at = text.find(marker)?;
    let folder = text[..at].strip_suffix(['/', '\\'])?;
    Some(if folder.is_empty() { "/" } else { folder })
}

/// The last name of `text`, a path as `shell`'s system spells it: after the
/// last `/` (on Windows also `\`, and the drive of `C:name`), trailing
/// separators left off; `None` for a path that ends in `..` or names no
/// file (`/`, `C:`). The guard's own reading, the same on every host, where
/// `std::path` reads a path by the rules of the host it runs on.
pub(crate) fn last_name(text: &str, shell: Shell) -> Option<&str> {
    let separators = flavour(shell).separators();
    let mut text = text.trim_end_matches(separators);
    if shell != Shell::Posix {
        if let [letter, b':', ..] = text.as_bytes() {
            if letter.is_ascii_alphabetic() {
                text = &text[2..];
            }
        }
    }
    let name = text.rsplit(separators).next().unwrap_or(text);
    (!name.is_empty() && name != "..").then_some(name)
}

/// The extension of the last name of `text` (see [`last_name`]), as
/// `std::path::Path::extension` reads one: what follows its last dot, unless
/// that dot is its first character (`.bashrc` has none) or the name is `.`.
/// The same on every host for the shell given: `C:.py` is the name `.py` on
/// Windows, with no extension, and the name `C:.py` in a POSIX shell, whose
/// extension is `py`.
pub(crate) fn extension(text: &str, shell: Shell) -> Option<&str> {
    let name = last_name(text, shell)?;
    match name.rsplit_once('.') {
        Some(("", _)) | None => None,
        Some((_, extension)) => Some(extension),
    }
}

/// The folder a pattern starts in: what comes before its first wildcard,
/// up to the last separator before it (`.` when nothing does), or the text
/// itself when it holds none.
pub(crate) fn pattern_folder(text: &str) -> String {
    let Some(wild) = text.find(['*', '?', '[']) else {
        return text.to_string();
    };
    match text[..wild].rfind(['/', '\\']) {
        Some(0) => text[..1].to_string(),
        Some(at) => text[..at].to_string(),
        None => ".".to_string(),
    }
}
