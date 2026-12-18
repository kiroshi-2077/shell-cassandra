// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Rendering normalized absolute paths (`Resolver::absolute` and `Resolver::opened`).

use std::path::PathBuf;

use super::device::device;
use super::windows::{drive, verbatim, windows_root};
use super::{Flavour, Resolver, Root, Spelling};

impl Resolver {
    /// Absolute path `path` names by spelling (`~`, `.`, and `..` applied; `None` for
    /// devices or drive-relative paths on another drive).
    #[must_use]
    pub fn absolute(&self, path: Spelling<'_>, flavour: Flavour) -> Option<PathBuf> {
        self.render_absolute(path, flavour, false)
    }

    /// Absolute path as the OS opens it (`~` and `.` applied, `..` preserved after links).
    #[must_use]
    pub fn opened(&self, path: Spelling<'_>, flavour: Flavour) -> Option<PathBuf> {
        self.render_absolute(path, flavour, true)
    }

    fn render_absolute(&self, path: Spelling<'_>, flavour: Flavour, keep: bool) -> Option<PathBuf> {
        let is_device = matches!(path, Spelling::Plain(text) if device(text, flavour).is_some());
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if is_device || self.elsewhere(path, flavour) {
            return None;
        }
        Some(PathBuf::from(
            self.locate_dots(path, flavour, keep).render(),
        ))
    }

    fn plain(&self, path: Spelling<'_>, flavour: Flavour) -> Option<String> {
        let Spelling::Plain(text) = path else {
            return None;
        };
        if flavour != Flavour::Windows || verbatim(text).is_none() {
            return None;
        }
        match windows_root(text)? {
            (Root::Drive(letter), rest) => Some(format!("{letter}:\\{rest}")),
            (Root::Unc(share), rest) => Some(format!("\\\\{}\\{rest}", share.replace('/', "\\"))),
            (Root::Unix, _) => None,
        }
    }

    fn elsewhere(&self, path: Spelling<'_>, flavour: Flavour) -> bool {
        let Spelling::Plain(text) = path else {
            return false;
        };
        flavour == Flavour::Windows
            && drive(text).is_some_and(|(letter, rest)| {
                !rest.starts_with(flavour.separators())
                    && !matches!(self.cwd.root, Root::Drive(cwd) if cwd == letter)
            })
    }
}
