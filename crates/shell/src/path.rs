// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Shell-syntax path resolution (`~`, `~user`, PowerShell drives/providers,
//! `$null`, devices, brace lists, and `cd` directory joins) on top of
//! [`shell_cassandra_core::Resolver`].

use std::collections::HashMap;

use shell_cassandra_core::spelling::glob;
use shell_cassandra_core::{Flavour, Paths, Place, SessionKind};

use crate::unit::Arg;
use crate::Shell;

/// A character put before a PowerShell argument that came from `-LiteralPath`
/// (or one of its aliases): its wildcard characters are part of the name.
/// Stripped again when the argument is resolved or shown.
pub(crate) const LITERAL: char = '\u{1f}';

/// `text`, an argument from `-LiteralPath`, marked as a literal path.
pub(crate) fn literal(text: &str) -> String {
    format!("{LITERAL}{text}")
}

/// Whether `text` is a path from `-LiteralPath`, marked by [`literal`].
pub(crate) fn is_literal(text: &str) -> bool {
    text.starts_with(LITERAL)
}

/// `text` as written, without the `-LiteralPath` mark.
pub(crate) fn without_literal(text: &str) -> &str {
    text.strip_prefix(LITERAL).unwrap_or(text)
}

mod devices;
mod folders;
mod names;
mod resolving;
mod shares;
mod within;

pub(crate) use self::devices::{brace_expansion, brace_list, null_device, sequence};
use self::devices::{device, device_in_any_folder};
pub(crate) use self::folders::user_homes;
pub(crate) use self::names::{
    extension, found_below, found_in, marked_folder, pattern_folder, whole_folder, whole_of, FOUND,
    WHOLE,
};
pub(crate) use self::shares::{directory_drive, drive_of, mounts_windows};
use self::shares::{starts_with_admin_share, starts_with_device_prefix, starts_with_drive, Linked};
pub(crate) use self::within::{listed, within, Found};

/// How `shell` spells paths: a POSIX shell's are POSIX ones, the others'
/// are Windows ones.
fn flavour(shell: Shell) -> Flavour {
    if shell == Shell::Posix {
        Flavour::Posix
    } else {
        Flavour::Windows
    }
}

/// What a path starts from, once the shell's own syntax is read.
enum Start<'a> {
    /// The path as written: absolute, or from the working directory.
    Plain,
    /// The part below `~`.
    Home(&'a str),
    /// A PowerShell drive that is not a disk (`HKLM:`, `Env:`), lower case.
    Provider(String),
    /// PowerShell's `Temp:` drive, the user's temporary folder.
    Temp(&'a str),
    /// A path on a disk's drive with no separator after the colon (`C:x`).
    DriveRelative(char, &'a str),
    /// Another user's home (`~user`): spelling does not say which folder it is.
    Unknown,
}

/// What is done with a `..` when a path is made absolute.
#[derive(Clone, Copy)]
enum Dots {
    /// Applied by spelling.
    Applied,
    /// Left where it was written, as the OS opens it after following links.
    Kept,
}

fn qualifier(text: &str, shell: Shell) -> Option<(&str, &str)> {
    named(text, shell).filter(|(name, _)| !name.starts_with('$'))
}

fn named(text: &str, shell: Shell) -> Option<(&str, &str)> {
    if shell == Shell::Posix {
        return None;
    }
    let (name, rest) = text.split_once(':')?;
    let named = if shell == Shell::PowerShell {
        !name.is_empty()
            && !name.contains(['/', '\\', '.', '~'])
            && !name.contains(flavour(shell).separators())
            && !glob::has_wildcard(name)
    } else {
        is_letter(name)
    };
    named.then_some((name, rest))
}

fn is_letter(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next().is_none()
}

fn start(text: &str, shell: Shell) -> Start<'_> {
    let separators = flavour(shell).separators();
    if let Some((name, rest)) = qualifier(text, shell) {
        if name.eq_ignore_ascii_case("temp") {
            return Start::Temp(rest);
        }
        if !is_letter(name) {
            return Start::Provider(name.to_ascii_lowercase());
        }
        let letter = name.chars().next().unwrap_or_default();
        if rest.is_empty() {
            return Start::DriveRelative(letter, ".");
        }
        if !rest.starts_with(separators) {
            return Start::DriveRelative(letter, rest);
        }
        return Start::Plain;
    }
    let first = text.split(separators).next().unwrap_or_default();
    if glob::has_wildcard(first) {
        return Start::Plain;
    }
    if let Some(rest) = text.strip_prefix('~') {
        return if rest.is_empty() || rest.starts_with(separators) || rest.starts_with(':') {
            Start::Home(rest)
        } else {
            Start::Unknown
        };
    }
    Start::Plain
}

fn stack_name(name: &str) -> bool {
    name == "-"
        || name
            .strip_prefix(['+', '-'])
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Rewrite a bash directory stack entry (`~-`, `~+2`) to `~` when applicable.
pub(crate) fn stack_home(text: &str) -> Option<String> {
    let user = text.strip_prefix('~')?;
    let (name, _) = user.split_once('/').unwrap_or((user, ""));
    let entry = stack_name(name) || (!name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()));
    entry.then(|| format!("~{}", &user[name.len()..]))
}

fn in_temp(rest: &str) -> String {
    format!("\\AppData\\Local\\Temp\\{rest}")
}

fn session(name: &str) -> Option<Place> {
    match name {
        "env" | "environment" => Some(Place::Session(SessionKind::Environment)),
        "variable" => Some(Place::Session(SessionKind::Variables)),
        _ => None,
    }
}

/// A drive the line makes with `New-PSDrive`: its name (lower case) when known,
/// and whether its provider is the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Made {
    pub(crate) name: Option<String>,
    pub(crate) registry: bool,
}

/// Resolves shell path arguments statically against the caller's [`Paths`].
pub(crate) struct ShellResolver {
    core: shell_cassandra_core::Resolver,
    /// Remote paths have no implicit working directory or home.
    unknown_base: bool,
    linked: Linked,
    cwd_drive: Option<char>,
    made: HashMap<String, bool>,
    made_unknown: bool,
}

impl ShellResolver {
    pub(crate) fn new(paths: &Paths) -> Self {
        let core = shell_cassandra_core::Resolver::new(paths);
        Self {
            unknown_base: false,
            linked: if core.wild_links() {
                Linked::Wild
            } else if paths.links.is_empty() {
                Linked::None
            } else {
                Linked::Named
            },
            core,
            cwd_drive: directory_drive(&paths.cwd.to_string_lossy()),
            made: HashMap::new(),
            made_unknown: false,
        }
    }

    /// No drives, links or workspaces cross the SSH boundary.
    pub(crate) fn remote() -> Self {
        Self {
            unknown_base: true,
            ..Self::new(&Paths::new("", "", std::iter::empty::<&str>()))
        }
    }

    /// Record drives created by `New-PSDrive` in the current PowerShell command.
    pub(crate) fn made(&mut self, made: &[Made]) {
        for drive in made {
            match &drive.name {
                Some(name) => {
                    let registry = self.made.entry(name.clone()).or_insert(true);
                    *registry &= drive.registry;
                }
                None => self.made_unknown = true,
            }
        }
    }

    /// What follows `~name` when `name` is the caller's own home user name.
    pub(crate) fn own_home<'a>(&self, text: &'a str, shell: Shell) -> Option<&'a str> {
        let user = text.strip_prefix('~')?;
        let (name, _) = user.split_once('/').unwrap_or((user, ""));
        (shell == Shell::Posix && user_homes(text, false).is_some() && self.core.is_own_name(name))
            .then(|| &user[name.len()..])
    }

    /// Whether `text` names another user's home directory (`~other`).
    pub(crate) fn other_home(&self, text: &str, shell: Shell) -> bool {
        shell == Shell::Posix
            && matches!(start(text, shell), Start::Unknown)
            && user_homes(text, false).is_some()
            && self.own_home(text, shell).is_none()
    }

    /// Whether `arg` (written from `dir` under `shell`) targets a non-file destination:
    /// a null/console device (`/dev/null`, `NUL`, `$null`) or PowerShell session drive
    /// (`Env:`, `Variable:`).
    pub(crate) fn is_non_file(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        if matches!(arg, Arg::Null) {
            return true;
        }
        let shell = self.reading_of(dir, arg, shell);
        let made = dir
            .and_then(Arg::known)
            .is_some_and(|dir| self.is_made_drive(dir, shell));
        if arg
            .known()
            .filter(|_| !made && device_in_any_folder(dir, shell))
            .and_then(|text| device(text, shell))
            == Some(Place::Null)
        {
            return true;
        }
        let joined = within(dir, arg, shell);
        let Some(text) = joined.known() else {
            return false;
        };
        let shell = self.reading(text, shell);
        if brace_list(text) || self.is_made_drive(text, shell) {
            return false;
        }
        if device(text, shell) == Some(Place::Null) || Self::is_session_text(text, shell) {
            return true;
        }
        self.absolute(text, shell)
            .is_some_and(|abs| device(&abs.to_string_lossy(), shell) == Some(Place::Null))
    }

    /// Whether `arg` (written from `dir`) names a PowerShell session drive (`Env:`, `Variable:`).
    pub(crate) fn is_session(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        if shell != Shell::PowerShell {
            return false;
        }
        let joined = within(dir, arg, shell);
        let Some(text) = joined.known() else {
            return false;
        };
        if brace_list(text) || self.is_made_drive(text, shell) {
            return false;
        }
        Self::is_session_text(text, shell)
    }

    fn is_session_text(text: &str, shell: Shell) -> bool {
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier
                    .rsplit('\\')
                    .next()
                    .unwrap_or(qualifier)
                    .to_ascii_lowercase();
                return match provider.as_str() {
                    "filesystem" => Self::is_session_text(rest, shell),
                    other => session(other).is_some(),
                };
            }
        }
        matches!(start(text, shell), Start::Provider(name) if session(&name).is_some())
    }

    fn is_made_drive(&self, text: &str, shell: Shell) -> bool {
        if shell != Shell::PowerShell || (self.made.is_empty() && !self.made_unknown) {
            return false;
        }
        let Some((name, _)) = named(text, shell) else {
            return false;
        };
        self.made_unknown || self.made.contains_key(&name.to_ascii_lowercase())
    }

    fn reading(&self, text: &str, shell: Shell) -> Shell {
        if shell == Shell::Posix
            && self.cwd_drive.is_some()
            && (starts_with_drive(text)
                || starts_with_admin_share(text)
                || starts_with_device_prefix(text))
        {
            Shell::Cmd
        } else {
            shell
        }
    }

    fn reading_of(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Shell {
        let Some(text) = arg.known() else {
            return shell;
        };
        let own = self.reading(text, shell);
        if own != shell || text.starts_with(['/', '~']) {
            return own;
        }
        dir.and_then(Arg::known)
            .map_or(shell, |dir| self.reading(dir, shell))
    }

    fn on_cwd_drive<'a>(&self, letter: char, rest: &'a str) -> Option<&'a str> {
        (self.cwd_drive == Some(letter.to_ascii_uppercase())).then_some(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::names::{extension, last_name};
    use super::*;

    #[test]
    fn a_last_name_is_read_by_the_rules_of_the_shell_given() {
        for (text, posix, windows) in [
            ("a/b.py", Some("b.py"), Some("b.py")),
            (r"a\b.py", Some(r"a\b.py"), Some("b.py")),
            ("C:.py", Some("C:.py"), Some(".py")),
            ("C:x.py", Some("C:x.py"), Some("x.py")),
            ("src/", Some("src"), Some("src")),
            (r"src\", Some(r"src\"), Some("src")),
            ("a/..", None, None),
            ("/", None, None),
            ("C:", Some("C:"), None),
        ] {
            assert_eq!(last_name(text, Shell::Posix), posix, "{text}");
            assert_eq!(last_name(text, Shell::PowerShell), windows, "{text}");
            assert_eq!(last_name(text, Shell::Cmd), windows, "{text}");
        }
    }

    #[test]
    fn an_extension_is_read_as_std_reads_one_whatever_the_host() {
        for (text, posix, windows) in [
            ("build.ts", Some("ts"), Some("ts")),
            ("a/b.tar.gz", Some("gz"), Some("gz")),
            (".bashrc", None, None),
            ("x/.bashrc", None, None),
            (".x.rb", Some("rb"), Some("rb")),
            ("foo.", Some(""), Some("")),
            (".", None, None),
            ("noext", None, None),
            ("C:.py", Some("py"), None),
            (r"a.d\b", Some(r"d\b"), None),
            (r"C:\x\s.PY", Some("PY"), Some("PY")),
        ] {
            assert_eq!(extension(text, Shell::Posix), posix, "{text}");
            assert_eq!(extension(text, Shell::PowerShell), windows, "{text}");
        }
    }
}
