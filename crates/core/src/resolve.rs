// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Pure spelling-based path normalization for POSIX and Windows paths.

mod device;
mod render;
mod windows;

pub use device::{device, network, parts};
pub use windows::verbatim;
pub(crate) use windows::windows_name;

use self::windows::{drive, share_root, unc, windows_root};
use crate::spelling::glob;
use crate::Paths;

/// How a path is spelled: its separators and whether it can name a Windows drive or share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flavour {
    /// `/` separates, case-sensitive.
    Posix,
    /// `/` and `\` separate, supports drive letters (`C:`) and UNC shares (`\\server\share`).
    Windows,
}

impl Flavour {
    /// Characters separating path components for this flavour.
    #[must_use]
    pub fn separators(self) -> &'static [char] {
        match self {
            Self::Posix => &['/'],
            Self::Windows => &['/', '\\'],
        }
    }
}

/// A path spelling relative to `cwd` or `home`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spelling<'a> {
    /// Path as written (absolute or relative to `cwd`).
    Plain(&'a str),
    /// Part below `~` (resolved against `home`).
    Home(&'a str),
}

#[derive(Debug, Clone)]
pub(super) struct Loc {
    pub(super) root: Root,
    pub(super) parts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Root {
    Unix,
    Drive(char),
    Unc(String),
}

impl Loc {
    pub(super) fn at(root: Root) -> Self {
        Self {
            root,
            parts: Vec::new(),
        }
    }

    pub(super) fn windows(&self) -> bool {
        !matches!(self.root, Root::Unix)
    }

    /// Render the normalized path as the target OS writes it (`/a/b`, `C:\a\b`, `\\server\share\a`).
    pub(super) fn render(&self) -> String {
        let (root, separator) = match &self.root {
            Root::Unix => ("/".to_string(), "/"),
            Root::Drive(letter) => (format!("{letter}:\\"), "\\"),
            Root::Unc(share) => (format!("\\\\{}\\", share.replace('/', "\\")), "\\"),
        };
        let text = format!("{root}{}", self.parts.join(separator));
        match (&self.root, self.parts.is_empty()) {
            (Root::Unc(_), true) => text.trim_end_matches('\\').to_string(),
            _ => text,
        }
    }

    pub(super) fn walk(self, rest: &str, flavour: Flavour) -> Self {
        self.walk_dots(rest, flavour, false)
    }

    pub(super) fn walk_dots(mut self, rest: &str, flavour: Flavour, keep: bool) -> Self {
        let names: Vec<&str> = rest.split(flavour.separators()).collect();
        for (at, part) in names.iter().enumerate() {
            let part = if flavour == Flavour::Windows {
                windows_name(part, at + 1 == names.len())
            } else {
                part
            };
            match part {
                "" | "." => {}
                ".." if keep && !self.parts.is_empty() => self.parts.push("..".to_string()),
                ".." => {
                    self.parts.pop();
                }
                part => self.parts.push(part.to_string()),
            }
        }
        self
    }

    fn absolute(text: &str) -> Self {
        if let Some((root, rest)) = windows_root(text) {
            return Self::at(root).walk(rest, Flavour::Windows);
        }
        Self::at(Root::Unix).walk(text, Flavour::Posix)
    }
}

fn is_mac(home: &Loc) -> bool {
    matches!(home.root, Root::Unix)
        && match home.parts.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [users, ..] if users.eq_ignore_ascii_case("Users") => true,
            [var, root] => var.eq_ignore_ascii_case("var") && root.eq_ignore_ascii_case("root"),
            [private, var, root] => {
                private.eq_ignore_ascii_case("private")
                    && var.eq_ignore_ascii_case("var")
                    && root.eq_ignore_ascii_case("root")
            }
            _ => false,
        }
}

/// Normalize an absolute POSIX folder string (`//mnt/./` -> `["mnt"]`).
pub(crate) fn folder_parts(text: &str) -> Option<Vec<String>> {
    if !text.starts_with('/') {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part.to_string()),
        }
    }
    Some(parts)
}

/// Normalizes POSIX and Windows path spellings against caller-supplied [`Paths`].
#[derive(Debug, Clone)]
pub struct Resolver {
    pub(super) cwd: Loc,
    mac: bool,
    pub(super) spelled_home: Loc,
    workspaces: Vec<Loc>,
    wild_links: bool,
}

impl Resolver {
    /// Construct a resolver from caller-supplied [`Paths`].
    #[must_use]
    pub fn new(paths: &Paths) -> Self {
        let cwd = Loc::absolute(&paths.cwd.to_string_lossy());
        let spelled_home = Loc::absolute(&paths.home.to_string_lossy());
        let mac = is_mac(&spelled_home);
        let workspaces = paths
            .workspaces
            .iter()
            .map(|ws| Loc::absolute(&ws.to_string_lossy()))
            .collect();
        let wild_links = paths.links.as_slice().iter().any(|link| {
            let text = link.path.to_string_lossy();
            glob::has_wildcard(&text) || text.contains('{')
        });
        Self {
            cwd,
            mac,
            spelled_home,
            workspaces,
            wild_links,
        }
    }

    /// Whether `name` matches the user whose home directory the caller supplied.
    #[doc(hidden)]
    #[must_use]
    pub fn is_own_name(&self, name: &str) -> bool {
        self.spelled_home.parts.last().is_some_and(|own| {
            if self.mac || self.spelled_home.windows() {
                own.eq_ignore_ascii_case(name)
            } else {
                own == name
            }
        })
    }

    /// Whether any caller-supplied link contains a wildcard or brace character.
    #[doc(hidden)]
    #[must_use]
    pub fn wild_links(&self) -> bool {
        self.wild_links
    }

    fn on_callers_share(&self, share: &str) -> bool {
        let on = |loc: &Loc| matches!(&loc.root, Root::Unc(own) if own == share);
        on(&self.cwd) || on(&self.spelled_home) || self.workspaces.iter().any(on)
    }

    pub(super) fn locate_dots(&self, path: Spelling<'_>, flavour: Flavour, keep: bool) -> Loc {
        let separators = flavour.separators();
        let text = match path {
            Spelling::Home(rest) => {
                return self.spelled_home.clone().walk_dots(rest, flavour, keep)
            }
            Spelling::Plain(text) => text,
        };
        if flavour == Flavour::Windows {
            if let Some((letter, rest)) = drive(text) {
                if !rest.starts_with(separators) {
                    return self.cwd.clone().walk_dots(rest, flavour, keep);
                }
                return Loc::at(Root::Drive(letter)).walk_dots(rest, flavour, keep);
            }
            if let Some((share, rest)) = unc(text) {
                let root = if self.on_callers_share(&share) {
                    Root::Unc(share)
                } else {
                    share_root(share)
                };
                return Loc::at(root).walk_dots(rest, flavour, keep);
            }
        }
        if text.starts_with(separators) {
            let root = if self.cwd.windows() {
                self.cwd.root.clone()
            } else {
                Root::Unix
            };
            return Loc::at(root).walk_dots(text, flavour, keep);
        }
        self.cwd.clone().walk_dots(text, flavour, keep)
    }
}
