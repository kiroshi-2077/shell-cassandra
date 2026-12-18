// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Devices and shares: path component splitting, UNC share checks, and device spellings.

use super::windows::{prefix, verbatim, windows_root};
use super::{Flavour, Loc, Root};
use crate::spelling::glob;
use crate::Place;

/// Devices that discard or echo, by their POSIX spelling.
const NULL_DEVICES: [&str; 7] = [
    "/dev/null",
    "/dev/stdout",
    "/dev/stderr",
    "/dev/tty",
    "/dev/zero",
    "/dev/random",
    "/dev/urandom",
];

/// Disk devices under `/dev`, by the start of their names.
const DISK_DEVICES: [&str; 11] = [
    "sd", "hd", "vd", "xvd", "nvme", "mmcblk", "disk", "rdisk", "md", "dm-", "mapper/",
];

/// The parts of a relative path, with `.` and `..` applied (`a/./b/../c` -> `["a", "c"]`).
#[must_use]
pub fn parts(path: &str, flavour: Flavour) -> Vec<String> {
    Loc::at(Root::Unix).walk(path, flavour).parts
}

/// Whether `text` names a Windows network share (`\\server\share`, `//server/share`,
/// `\\?\UNC\server\share`). Always `false` on `Flavour::Posix`.
#[must_use]
pub fn network(text: &str, flavour: Flavour) -> bool {
    if flavour == Flavour::Posix {
        return false;
    }
    let separators = flavour.separators();
    let mut chars = text.chars();
    if !(chars.next().is_some_and(|c| separators.contains(&c))
        && chars.next().is_some_and(|c| separators.contains(&c)))
    {
        return false;
    }
    let mut raw = text[2..].split(separators);
    let first = raw.next().unwrap_or_default();
    let rest: Vec<&str> = raw
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if first == ".." || rest.contains(&"..") {
        return true;
    }
    match first {
        "?" | "." => rest.first().is_some_and(|kind| {
            kind.eq_ignore_ascii_case("unc") || kind.eq_ignore_ascii_case("globalroot")
        }),
        _ => true,
    }
}

/// Identify a null/console or disk device by its spelling (`/dev/null`, `/dev/fd/3`,
/// `/dev/sda`, `NUL`, `CON`, `\\.\PhysicalDrive0`).
#[must_use]
pub fn device(text: &str, flavour: Flavour) -> Option<Place> {
    if flavour == Flavour::Windows && prefix(text, '.').is_some_and(reserved_device) {
        return Some(Place::Null);
    }
    if flavour == Flavour::Windows
        && (prefix(text, '.').is_some()
            || (verbatim(text).is_some() && windows_root(text).is_none()))
    {
        return Some(Place::Disk);
    }
    if text.contains('{') {
        return None;
    }
    if flavour == Flavour::Windows && reserved_device(text) {
        return Some(Place::Null);
    }
    let lower = text.to_ascii_lowercase();
    let rest = lower.strip_prefix('/')?;
    let name: Vec<String> = if flavour == Flavour::Windows {
        let plain: Vec<&str> = rest.split('/').collect();
        if plain.iter().any(|part| matches!(*part, "" | "." | "..")) {
            return None;
        }
        plain.into_iter().map(str::to_string).collect()
    } else {
        if lower.ends_with('/') || lower.ends_with("/.") || lower.ends_with("/..") {
            return None;
        }
        if through_fd(&lower) {
            return None;
        }
        let raw: Vec<&str> = lower
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        if raw
            .split_last()
            .is_some_and(|(_, init)| init.iter().any(|part| glob::has_wildcard(part)))
        {
            return None;
        }
        if let Some(at) = raw
            .iter()
            .position(|part| matches!(*part, "stdin" | "stdout" | "stderr"))
        {
            if at + 1 < raw.len() {
                return None;
            }
        }
        parts(&lower, flavour)
    };
    let [dev, name @ ..] = name.as_slice() else {
        return None;
    };
    if dev != "dev" {
        return None;
    }
    if let [fd, number] = name {
        if fd == "fd" && is_digits(number) {
            return Some(Place::Null);
        }
    }
    let name = name.join("/");
    if NULL_DEVICES.contains(&format!("/dev/{name}").as_str()) {
        return Some(Place::Null);
    }
    if DISK_DEVICES.iter().any(|disk| name.starts_with(disk)) {
        return Some(Place::Disk);
    }
    None
}

fn through_fd(text: &str) -> bool {
    if !text.starts_with('/') {
        return false;
    }
    let raw: Vec<&str> = text
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let mut at: Vec<&str> = Vec::new();
    for (index, part) in raw.iter().enumerate() {
        if at.len() == 2 && at[0].eq_ignore_ascii_case("dev") && at[1].eq_ignore_ascii_case("fd") {
            let rest = &raw[index..];
            return !matches!(rest, [number] if is_digits(number));
        }
        if *part == ".." {
            at.pop();
        } else {
            at.push(part);
        }
    }
    false
}

fn reserved_device(text: &str) -> bool {
    let name = text.strip_suffix(':').unwrap_or(text).to_ascii_lowercase();
    if matches!(name.as_str(), "nul" | "con" | "aux" | "prn") {
        return true;
    }
    let Some(number) = name
        .strip_prefix("com")
        .or_else(|| name.strip_prefix("lpt"))
    else {
        return false;
    };
    matches!(
        number,
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"
    )
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}
