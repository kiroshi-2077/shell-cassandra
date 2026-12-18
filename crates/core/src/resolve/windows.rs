// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Windows path syntax: drive letters, UNC roots, verbatim (`\\?\`) prefixes,
//! and trailing dot/space normalization.

use super::Root;

/// Normalize one component of a Windows path (dropping trailing dots/spaces).
pub(crate) fn windows_name(part: &str, last: bool) -> &str {
    if matches!(part, "" | "." | "..") {
        part
    } else if last {
        part.trim_end_matches(['.', ' '])
    } else if part.bytes().all(|b| b == b'.') {
        part
    } else {
        part.strip_suffix('.').unwrap_or(part)
    }
}

/// `C:` and what follows it, for a path starting with a drive letter.
pub(super) fn drive(text: &str) -> Option<(char, &str)> {
    let mut chars = text.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':')).then(|| (letter.to_ascii_uppercase(), &text[2..]))
}

/// `\\server\share` (lower case) and what follows it.
pub(super) fn unc(text: &str) -> Option<(String, &str)> {
    let rest = text
        .strip_prefix("\\\\")
        .or_else(|| text.strip_prefix("//"))?;
    unc_parts(rest)
}

/// Extract a Windows root (`C:`, `\\server\share`, `\\?\C:\`, `\\?\UNC\server\share`).
pub(super) fn windows_root(text: &str) -> Option<(Root, &str)> {
    if let Some(rest) = verbatim(text) {
        if let Some((letter, tail)) = drive(rest) {
            let whole = tail.is_empty() || tail.starts_with(['/', '\\']);
            return whole.then_some((Root::Drive(letter), tail));
        }
        let (kind, tail) = rest.split_once(['/', '\\']).unwrap_or((rest, ""));
        if kind.eq_ignore_ascii_case("unc") {
            let (share, tail) = unc_parts(tail)?;
            return Some((Root::Unc(share), tail));
        }
        return None;
    }
    if let Some((share, rest)) = unc(text) {
        return Some((Root::Unc(share), rest));
    }
    drive(text).map(|(letter, rest)| (Root::Drive(letter), rest))
}

/// Root for a share not belonging to the caller (maps administrative `C$` shares to `Drive('C')`).
pub(super) fn share_root(share: String) -> Root {
    match share_drive(&share) {
        Some(letter) => Root::Drive(letter),
        None => Root::Unc(share),
    }
}

fn share_drive(share: &str) -> Option<char> {
    let (_, share) = share.split_once('/')?;
    let mut chars = share.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some('$') && chars.next().is_none()).then(|| letter.to_ascii_uppercase())
}

/// Strip a Windows verbatim long-path prefix (`\\?\`, `//?/`).
#[must_use]
pub fn verbatim(text: &str) -> Option<&str> {
    prefix(text, '?')
}

/// Strip a two-separator device/verbatim prefix (`\\?\`, `\\.\`, `//./`).
pub(super) fn prefix(text: &str, mark: char) -> Option<&str> {
    let mut chars = text.chars();
    let sep = |c: Option<char>| c.is_some_and(|c| matches!(c, '/' | '\\'));
    (sep(chars.next()) && sep(chars.next()) && chars.next() == Some(mark) && sep(chars.next()))
        .then_some(chars.as_str())
}

fn unc_parts(rest: &str) -> Option<(String, &str)> {
    let mut parts = rest.splitn(3, ['/', '\\']);
    let server = parts.next().filter(|server| !server.is_empty())?;
    let share = parts.next().unwrap_or_default();
    let tail = parts.next().unwrap_or_default();
    Some((format!("{server}/{share}").to_lowercase(), tail))
}
