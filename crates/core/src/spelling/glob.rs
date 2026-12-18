// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Wildcard patterns in a path: which entries of a folder one can match.
//!
//! A part of a path holding `*`, `?` or `[` stands for the entries that
//! match it. The resolver judges a pattern by the folder before its first
//! wildcard; [`shape`] says how much of that folder the pattern takes, and
//! [`matches()`] tells whether one pattern part can match one name.

use crate::Flavour;

/// Whether a wildcard can match a name's leading dot: `dotglob` in bash,
/// and always so in PowerShell and cmd.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dotglob {
    /// A wildcard matches a leading dot.
    On,
    /// Only a literal `.` at the start of the pattern matches a leading dot.
    Off,
}

impl From<bool> for Dotglob {
    fn from(hidden: bool) -> Self {
        if hidden {
            Self::On
        } else {
            Self::Off
        }
    }
}

impl Dotglob {
    /// Whether a wildcard can match a leading dot.
    pub(crate) fn is_on(self) -> bool {
        self == Self::On
    }
}

/// Whether names compare with their case or without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Case {
    /// `a` and `A` are different names.
    Sensitive,
    /// `a` and `A` are the same name.
    Folded,
}

impl From<bool> for Case {
    fn from(fold: bool) -> Self {
        if fold {
            Self::Folded
        } else {
            Self::Sensitive
        }
    }
}

impl Case {
    /// This case rule, or the folded one on Windows, where names always
    /// compare without case.
    pub(crate) fn on(self, flavour: Flavour) -> Self {
        if flavour == Flavour::Windows {
            Self::Folded
        } else {
            self
        }
    }

    /// Whether names compare without case.
    pub(crate) fn is_folded(self) -> bool {
        self == Self::Folded
    }
}

/// The characters that make a path part a pattern.
pub(crate) const WILDCARDS: [char; 3] = ['*', '?', '['];

/// Whether `text` holds a wildcard.
#[must_use]
pub fn has_wildcard(text: &str) -> bool {
    text.contains(WILDCARDS)
}

mod git;
mod matching;
mod reach;
mod tokens;

pub use git::{
    can_match_git_entry, can_match_git_entry_ignoring_case, can_match_git_entry_powershell,
    can_match_git_folder, can_match_git_short_name,
};
pub use matching::{matches, matches_ignoring_case, matches_in_any_case};
pub use reach::{path_can_reach_git_entry, path_reach_work, reaches_git};

/// What a wildcard pattern matches inside the folder before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Shape {
    /// A part starting with `.` (`.g*`, `*/.git`): hidden entries, `.git`
    /// among them.
    Hidden,
    /// Its last part is a catch-all (`*`, `*/*`, `?*`): every entry.
    All,
    /// Its last part picks some names (`*.log`, `*/*.o`).
    Entries,
}

/// The shape of `text`, read from its first wildcard part to its end.
#[must_use]
pub fn shape(text: &str, flavour: Flavour) -> Shape {
    let parts: Vec<&str> = text
        .split(flavour.separators())
        .skip_while(|part| !has_wildcard(part))
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts
        .iter()
        .any(|part| part.starts_with('.') && *part != "..")
    {
        Shape::Hidden
    } else if parts.last().is_some_and(|last| catch_all(last, flavour)) {
        Shape::All
    } else {
        Shape::Entries
    }
}

/// Whether a wildcard pattern matches every entry of its folder (`*`, `**`,
/// `?*`, `[!.]*`): once its wildcards and classes are removed, nothing is
/// left to match against. On Windows `*.*` is one too: it means every entry,
/// with or without an extension.
fn catch_all(part: &str, flavour: Flavour) -> bool {
    if flavour == Flavour::Windows && part == "*.*" {
        return true;
    }
    if !part.contains('*') {
        return false;
    }
    let mut literal = String::new();
    let mut rest = part;
    while let Some(open) = rest.find('[') {
        literal.push_str(&rest[..open]);
        let Some(close) = rest[open..].find(']') else {
            rest = "";
            break;
        };
        rest = &rest[open + close + 1..];
    }
    literal.push_str(rest);
    literal.chars().all(|c| matches!(c, '*' | '?'))
}

#[cfg(test)]
mod tests;
