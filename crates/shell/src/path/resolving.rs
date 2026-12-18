// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Resolving a path text against the working folder into an absolute [`PathBuf`].

use std::path::PathBuf;

use shell_cassandra_core::Spelling;

use super::{brace_list, device, flavour, in_temp, start, Dots, Linked, ShellResolver, Start};
use crate::Shell;

impl ShellResolver {
    /// Absolute path with `~` and `..` applied by spelling (`None` for devices,
    /// non-disk providers, other drive's working dirs, or `~otheruser`).
    pub(crate) fn absolute(&self, text: &str, shell: Shell) -> Option<PathBuf> {
        self.resolved(text, shell, Dots::Applied)
    }

    /// Absolute path as the OS opens it (`~` applied, `..` preserved after links).
    pub(crate) fn opened(&self, text: &str, shell: Shell) -> Option<PathBuf> {
        self.resolved(text, shell, Dots::Kept)
    }

    /// A known absolute cd has already been joined to the operand.
    pub(crate) fn needs_remote_base(&self, text: &str) -> bool {
        self.unknown_base && !text.starts_with('/')
    }

    pub(super) fn resolved(&self, text: &str, shell: Shell, dots: Dots) -> Option<PathBuf> {
        if self.needs_remote_base(text) {
            return None;
        }
        let shell = self.reading(text, shell);
        if brace_list(text) || device(text, shell).is_some() || self.is_made_drive(text, shell) {
            return None;
        }
        let flavour = flavour(shell);
        let make = |spelling| match dots {
            Dots::Applied => self.core.absolute(spelling, flavour),
            Dots::Kept => self.core.opened(spelling, flavour),
        };
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.resolved(rest, shell, dots))
                    .flatten();
            }
        }
        match start(text, shell) {
            Start::Plain => make(Spelling::Plain(text)),
            Start::Home(rest) => make(Spelling::Home(rest)),
            Start::Temp(rest) => make(Spelling::Home(&in_temp(rest))),
            Start::DriveRelative(..) if shell == Shell::Cmd => None,
            Start::DriveRelative(letter, rest) => self
                .on_cwd_drive(letter, rest)
                .and_then(|rest| make(Spelling::Plain(rest))),
            Start::Provider(_) | Start::Unknown => None,
        }
    }

    /// Whether a link the caller named has a wildcard or brace in its name.
    pub(crate) fn wild_links(&self) -> bool {
        self.linked == Linked::Wild
    }
}
