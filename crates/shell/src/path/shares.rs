// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Drives, device prefixes and network shares in a Windows path.

use std::path::Path;

use shell_cassandra_core::Paths;

/// The drive letter a path starts with (`C` for `C:\Users\me`).
pub(crate) fn drive_of(dir: &str) -> Option<char> {
    let mut chars = dir.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':')).then(|| letter.to_ascii_uppercase())
}

/// Whether the caller names links, and how: only then may a path be lost
/// on its way, and only with a wildcard or a brace in a link's name is a
/// word that spells one also read as that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Linked {
    None,
    Named,
    Wild,
}

/// Whether `text` starts with a drive and a separator (`C:/x`, `C:\x`), or
/// with one behind the prefix of a device or long path (`//./C:/x`,
/// `//?/C:/x`), which Windows opens as the drive's own.
pub(super) fn starts_with_drive(text: &str) -> bool {
    let plain = |text: &str| drive_of(text).is_some() && text[2..].starts_with(['/', '\\']);
    let rest = ["//./", "//?/", "\\\\.\\", "\\\\?\\"]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix));
    plain(text) || rest.is_some_and(plain)
}

/// Whether `text` starts with the prefix of the device namespace or of a long
/// path (`//./`, `//?/`, `\\.\`, `\\?\`, either kind of separator): a disk
/// (`//./PhysicalDrive0`), a volume, a drive (`//./C:`) or a share, which
/// Windows opens as it is.
pub(super) fn starts_with_device_prefix(text: &str) -> bool {
    let mut chars = text.chars();
    let separator = |c: Option<char>| matches!(c, Some('/' | '\\'));
    separator(chars.next())
        && separator(chars.next())
        && matches!(chars.next(), Some('.' | '?'))
        && separator(chars.next())
}

/// The parts of a path spelled from a share of a server.
pub(super) struct ShareParts<'a> {
    pub(super) host: &'a str,
    pub(super) share: &'a str,
}

/// The server and share of `text`, spelled from a share of a server
/// (`//host/C$/x`, `\\host\ADMIN$\x`), as a Windows program is handed it.
pub(super) fn share_parts(text: &str) -> Option<ShareParts<'_>> {
    let rest = text
        .strip_prefix("//")
        .or_else(|| text.strip_prefix("\\\\"))?;
    let rest = ["?/", "./", "?\\", ".\\"]
        .iter()
        .find_map(|prefix| rest.strip_prefix(prefix))
        .and_then(|rest| {
            rest.get(..4)
                .filter(|unc| unc.eq_ignore_ascii_case("unc/") || unc.eq_ignore_ascii_case("unc\\"))
                .map(|_| &rest[4..])
        })
        .unwrap_or(rest);
    let (host, rest) = rest.split_once(['/', '\\'])?;
    let (share, _) = rest.split_once(['/', '\\']).unwrap_or((rest, ""));
    Some(ShareParts { host, share })
}

/// Whether `share` is an administrative one (`C$`, `ADMIN$`), in any case.
pub(super) fn admin_share(share: &str) -> bool {
    if share.eq_ignore_ascii_case("admin$") {
        return true;
    }
    let mut chars = share.chars();
    chars
        .next()
        .is_some_and(|letter| letter.is_ascii_alphabetic())
        && chars.next() == Some('$')
        && chars.next().is_none()
}

/// Whether `text` is spelled from an administrative share of a server (`C$`,
/// `ADMIN$`: `//host/C$/x`, `\\host\ADMIN$\x`), which a Windows program is
/// handed as it is and opens as the share, so it is read as cmd reads it.
pub(super) fn starts_with_admin_share(text: &str) -> bool {
    share_parts(text).is_some_and(|parts| !parts.host.is_empty() && admin_share(parts.share))
}

/// The drive letter one of the caller's directories is on, read through a
/// long path's prefix as core reads it (`C` for `\\?\C:\Users\me` and
/// `//?/C:/Users/me`).
pub(crate) fn directory_drive(dir: &str) -> Option<char> {
    drive_of(shell_cassandra_core::spelling::verbatim(dir).unwrap_or(dir))
}

/// Whether the caller names the root of Git Bash or MSYS2 (`/`) or Cygwin's
/// `/cygdrive` as a mount of the drives: such a root only exists on Windows.
/// A mount is the folder core reads it as
/// ([`Paths::drive_mount_folders`]: `/./` and `//` are `/`, `//cygdrive`
/// and `/cygdrive/.` are `/cygdrive`).
pub(crate) fn mounts_windows(paths: &Paths) -> bool {
    paths
        .drive_mount_folders()
        .any(|folder| folder == Path::new("/") || folder == Path::new("/cygdrive"))
}
