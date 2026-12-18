// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! A Windows program a POSIX line starts on Windows (Git Bash, MSYS2,
//! Cygwin), read as cmd and PowerShell read it.
//!
//! `xcopy`, `robocopy` and `schtasks` are programs on the `PATH`, not
//! builtins of cmd: a POSIX shell on Windows runs them, and they take the
//! words the shell hands them as they take them from cmd. The rules for them
//! are cmd's, which read `/E` as an option and `C:\x` as a path. This module
//! makes the units those rules read from the POSIX unit: the words as the
//! program is given them, and the unit is judged by them in place of the
//! POSIX rules, which know nothing of these programs or only a part.
//!
//! - The shell turns a word `/c/Users/me` (or `/cygdrive/c/Users/me`) into
//!   the drive's `C:/Users/me`. A `~` is the home directory to both.
//! - Where the program takes `-` for `/` in an option (`xcopy -E`, `robocopy
//!   -MIR`, `schtasks -create`, `findstr -s`), `-E` is the option `/E`.
//! - A word that is a brace list is only known when it runs.
//! - A word `//E` is `/E` already: the walk took the extra `/` off.
//! - A word `~name` is the home directory of the user it names: the caller's
//!   own is `~`, another's is only known when it runs.
//! - The value of a switch that is a path of a drive (`-d:/c/Users/me`) is
//!   `C:/Users/me`.
//! - A word written with one `/` is read both ways, and every finding of
//!   each is kept. Git Bash hands the program a path: `/d` is the drive's
//!   `D:/`, and any other (`/etc`, `/usr/bin`, `/MIR`) is a folder of Git for
//!   Windows. Cygwin hands it on as written, an option to the program. Which
//!   shell runs the line is not known.
//!
//! Only where the line runs on Windows: the working directory or the home is on
//! a drive, or the caller names the root of Git Bash (`/`) or Cygwin
//! (`/cygdrive`) as a mount of the drives. Anywhere else these are names the
//! guard knows nothing of, as they were. And not a `format` that a package
//! runner starts (`pnpm format`, `uv run format`), which is a script of the
//! project, unless it is given a drive (`pnpm format D:`); any other program
//! a runner starts is the Windows one.

use crate::path::ShellResolver;
use crate::unit::{Arg, Unit};
use crate::Shell;
use std::collections::HashSet;

/// The Windows programs on the `PATH` that cmd and PowerShell judge and a
/// POSIX line does not. Not the ones a POSIX shell has its own of (`find`,
/// `sort`, `tar`, `curl`, `kill`, and `fc`, a builtin of bash), nor the
/// builtins of cmd (`del`, `copy`, `move`, `type`, `mklink`), which are no
/// programs a POSIX shell can start.
const PROGRAMS: &[&str] = &[
    "xcopy", "robocopy", "schtasks", "format", "forfiles", "findstr", "certutil", "cipher", "comp",
];

/// The programs that take `-` for the `/` that starts an option.
const DASHED: &[&str] = &[
    "xcopy", "robocopy", "schtasks", "format", "forfiles", "cipher", "findstr",
];

/// The folder Git for Windows is installed in, which a word `/etc` or
/// `/usr/bin` is below when it is handed to a Windows program.
const GIT_ROOT: &str = "C:/Program Files/Git";

/// Whether `text` is a word written with one `/`, which Git Bash hands a
/// Windows program as a path and Cygwin as written.
pub(crate) fn slashed(text: &str) -> bool {
    text.len() > 1 && text.starts_with('/') && !text.starts_with("//") && !text.starts_with("/\\")
}

/// The units cmd's rules read in place of `unit`, a POSIX command that runs
/// a Windows program: the words as the program is given them, and when
/// `raw` holds a word of it that is read two ways, another with those words
/// as paths. Empty for any other command.
pub(crate) fn views(unit: &Unit, raw: &HashSet<String>, resolver: &ShellResolver) -> Vec<Unit> {
    if unit.shell != Shell::Posix {
        return Vec::new();
    }
    if !runs_windows_program(unit) {
        return Vec::new();
    }
    let Some(key) = unit.key() else {
        return Vec::new();
    };
    let dashed = DASHED.contains(&key.as_str());
    let mut view = unit.clone();
    view.shell = Shell::Cmd;
    for arg in &mut view.args {
        if let Some(read) = arg
            .known()
            .and_then(|text| tilde(text, resolver).or_else(|| reading(text, dashed)))
        {
            *arg = read;
        }
    }
    if let Some(read) = view
        .dir
        .as_deref()
        .and_then(Arg::known)
        .and_then(|text| tilde(text, resolver).or_else(|| reading(text, false)))
    {
        view.dir = Some(std::rc::Rc::new(read));
    }
    // The words that are paths for Git Bash.
    let mut paths = view.clone();
    let mut two = false;
    for arg in &mut paths.args {
        if let Some(path) = arg
            .known()
            .filter(|text| raw.contains(*text))
            .and_then(handed_on)
        {
            *arg = Arg::Known(path);
            two = true;
        }
    }
    let mut views = vec![view];
    if two {
        views.push(paths);
    }
    views
}

/// The unit the POSIX rules read in place of `unit`, a Windows program the
/// POSIX line of a host that names the mount starts, judged again without it:
/// the words as the shell hands them to the program, a drive's `/c/Users/me`
/// as `C:/Users/me`, `//E` as `/E` and `/LOG:/c/x` as `/LOG:C:/x`, so the
/// same path is not said twice under two spellings. `None` for any other
/// command, and for one with no such word.
pub(crate) fn switches(unit: &Unit) -> Option<Unit> {
    if unit.shell != Shell::Posix || !runs_windows_program(unit) {
        return None;
    }
    let mut read = unit.clone();
    let mut changed = false;
    for arg in &mut read.args {
        if let Some(word) = arg.known().and_then(|text| {
            drive(text)
                .or_else(|| crate::posix::msys_switch(text))
                .or_else(|| switch_value(text, false))
        }) {
            *arg = Arg::Known(word);
            changed = true;
        }
    }
    changed.then_some(read)
}

/// Whether `unit` starts a Windows program of [`PROGRAMS`] and not a script of
/// the project that is called so.
fn runs_windows_program(unit: &Unit) -> bool {
    let Some(key) = unit.key() else {
        return false;
    };
    // What a package runner starts under the name `format` may be a script of
    // the project (`pnpm format`, `npm run format`, `uv run format`): no
    // other program is called so, and the runners that start the program
    // itself (`cross-env`, `shx`) start the Windows one. Given a drive
    // (`pnpm format D:`), it is read as the Windows program, which a runner
    // starts from the `PATH` when the project has no such script.
    let script = key == "format"
        && unit.wrappers.iter().any(|wrapper| {
            crate::program::RUNNERS.contains(&wrapper.as_str())
                && !matches!(wrapper.as_str(), "cross-env" | "shx")
        })
        && !unit.args.iter().filter_map(Arg::known).any(names_drive);
    PROGRAMS.contains(&key.as_str())
        && unit.program.known().is_some_and(is_windows_program)
        && !script
}

/// Whether `text` names a drive as `format` takes it: a letter and a colon
/// (`D:`), with a separator or nothing after it.
fn names_drive(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(
        (chars.next(), chars.next(), chars.as_str()),
        (Some(letter), Some(':'), "" | "/" | "\\") if letter.is_ascii_alphabetic()
    )
}

/// Whether `program`, the word a POSIX line starts a program by, names the
/// Windows program and not a script of the project that is called so: a bare
/// name, a path of a drive (`C:/Windows/System32/xcopy.exe`,
/// `/c/Windows/System32/format`) or an absolute path to an `.exe`. A relative
/// path (`./scripts/format`, `tools/format`) or any other absolute one
/// (`/usr/local/bin/format`) is not.
fn is_windows_program(program: &str) -> bool {
    if !program.contains(['/', '\\']) {
        return true;
    }
    let on_drive =
        crate::path::drive_of(program).is_some() && program[2..].starts_with(['/', '\\']);
    on_drive
        || drive(program).is_some()
        || (program.starts_with(['/', '\\']) && program.to_ascii_lowercase().ends_with(".exe"))
}

/// A word `~name` as the shell reads it, which cmd's rules do not: the home
/// directory of the user the caller's is (`~me/.ssh` is `~/.ssh`), and the
/// home directory of another user, which on Windows is the folder of that
/// name in `C:\Users` (`~bob/.ssh` is `C:\Users\bob/.ssh`), as the POSIX
/// rules read it there (see [`crate::path::user_homes`]).
fn tilde(text: &str, resolver: &ShellResolver) -> Option<Arg> {
    if let Some(rest) = resolver.own_home(text, Shell::Posix) {
        return Some(Arg::Known(format!("~{rest}")));
    }
    if !resolver.other_home(text, Shell::Posix) {
        return None;
    }
    Some(
        crate::path::user_homes(text, true)
            .and_then(|homes| homes.into_iter().next())
            .map_or_else(|| Arg::Unknown(text.to_string()), Arg::Known),
    )
}

/// The word `text` as the program is given it, when that is not the text:
/// `None` when it is. The home directory, `~`, is the same word to cmd's
/// rules (they read `%USERPROFILE%` as it).
fn reading(text: &str, dashed: bool) -> Option<Arg> {
    // The shell spells a brace list out into words: one only the line's other
    // reading, with those words, knows.
    if crate::path::brace_expansion(text) {
        return Some(Arg::Unknown(text.to_string()));
    }
    if let Some(path) = drive(text) {
        return Some(Arg::Known(path));
    }
    // The shell takes an extra `/` off a word `//E` (a host with a drive has
    // read it so already, where the working directory or the home is on one).
    if let Some(switch) = crate::posix::msys_switch(text) {
        return Some(Arg::Known(switch));
    }
    if let Some(valued) = switch_value(text, dashed) {
        return Some(Arg::Known(valued));
    }
    if dashed {
        return slashed_option(text).map(Arg::Known);
    }
    None
}

/// The option `/NAME` a word `-NAME` is to a program that takes either.
fn slashed_option(text: &str) -> Option<String> {
    let name = text.strip_prefix('-')?;
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        .then(|| format!("/{name}"))
}

/// The Windows programs cmd and PowerShell run that take `-` for the `/` that
/// starts an option, as `robocopy -E -MOVE` and `schtasks -delete` do.
const DASHED_NATIVE: &[&str] = &["robocopy", "schtasks"];

/// The unit cmd's and PowerShell's rules read in place of `unit`, a
/// [`DASHED_NATIVE`] program given an option written `-NAME`: the words with
/// each such option as `/NAME`, which those rules read. `None` for any other
/// command, and for one with no such word.
pub(crate) fn dashes(unit: &Unit) -> Option<Unit> {
    if unit.shell == Shell::Posix
        || !unit
            .key()
            .is_some_and(|key| DASHED_NATIVE.contains(&key.as_str()))
    {
        return None;
    }
    let mut read = unit.clone();
    let mut changed = false;
    for arg in &mut read.args {
        if let Some(option) = arg.known().and_then(slashed_option) {
            *arg = Arg::Known(option);
            changed = true;
        }
    }
    changed.then_some(read)
}

/// A switch with a value that is a path of a drive (`-d:/c/Users/me`,
/// `/f:/cygdrive/c/x`, `/LOG+:/c/x`) as the program is given it, with the value `C:/…` and
/// the switch `/` where the program takes either.
fn switch_value(text: &str, dashed: bool) -> Option<String> {
    let (head, value) = text.split_once(':')?;
    let name = head.strip_prefix(['-', '/'])?;
    // A switch that appends to its file ends in a `+` (`/LOG+:`, `/UNILOG+:`).
    let letters = name.strip_suffix('+').unwrap_or(name);
    if letters.is_empty() || !letters.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let path = drive(value)?;
    let sign = if dashed { '/' } else { head.chars().next()? };
    Some(format!("{sign}{name}:{path}"))
}

/// The path Git Bash hands a Windows program for a word `text` written with
/// one `/`: the drive's root for `/d`, and below Git for Windows's folder for
/// any other name (`/etc`). `None` for a word that is an option with a value
/// (`/R:1`, `/LOG=x`) or help (`/?`), which the shell does not take for a
/// path.
fn handed_on(text: &str) -> Option<String> {
    let name = text.strip_prefix('/')?;
    if name.contains([':', '=', '?']) {
        return None;
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), None) if letter.is_ascii_alphabetic() => {
            Some(format!("{}:/", letter.to_ascii_uppercase()))
        }
        _ => Some(format!("{GIT_ROOT}{text}")),
    }
}

/// The drive's path a word `/c/x` or `/cygdrive/c/x` is to a Windows program:
/// `C:/x`. A word `/c` alone is an option as well as a drive (see [`views`]).
fn drive(text: &str) -> Option<String> {
    let (rest, cygwin) = match text.strip_prefix("/cygdrive") {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    let mut chars = rest.strip_prefix('/')?.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    let tail = chars.as_str();
    (tail.starts_with('/') || (cygwin && tail.is_empty()))
        .then(|| format!("{}:{tail}", letter.to_ascii_uppercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_is_read_as_windows_reads_it() {
        assert_eq!(drive("/c/Users/me"), Some("C:/Users/me".to_string()));
        assert_eq!(drive("/D/x"), Some("D:/x".to_string()));
        assert_eq!(drive("/cygdrive/c/x"), Some("C:/x".to_string()));
        assert_eq!(drive("/cygdrive/c"), Some("C:".to_string()));
        assert_eq!(drive("/c/"), Some("C:/".to_string()));
    }

    #[test]
    fn a_word_that_is_not_a_drive_is_not_read_as_one() {
        for text in ["/c", "/E", "/cmd/x", "/home/me", "c/x", "//c/x", "/1/x", ""] {
            assert_eq!(drive(text), None, "{text}");
        }
    }

    #[test]
    fn a_word_with_one_slash_is_a_path_to_git_bash() {
        assert_eq!(handed_on("/d"), Some("D:/".to_string()));
        assert_eq!(handed_on("/C"), Some("C:/".to_string()));
        assert_eq!(
            handed_on("/etc"),
            Some("C:/Program Files/Git/etc".to_string())
        );
        assert_eq!(
            handed_on("/usr/bin"),
            Some("C:/Program Files/Git/usr/bin".to_string())
        );
        assert_eq!(handed_on("/1"), Some("C:/Program Files/Git/1".to_string()));
        for text in ["/R:1", "/LOG=x", "/?", "x"] {
            assert_eq!(handed_on(text), None, "{text}");
        }
    }

    #[test]
    fn a_word_is_slashed_when_it_starts_with_one_slash() {
        for text in ["/d", "/etc", "/usr/bin", "/c/Users", "/R:1"] {
            assert!(slashed(text), "{text}");
        }
        for text in ["/", "//d", "/\\d", "d", "-d", "C:/x", ""] {
            assert!(!slashed(text), "{text}");
        }
    }

    #[test]
    fn a_program_is_the_windows_one_by_its_name_or_its_drive() {
        for text in [
            "xcopy",
            "xcopy.exe",
            "C:/Windows/System32/xcopy.exe",
            "C:\\Windows\\System32\\xcopy.exe",
            "/c/Windows/System32/format",
            "/cygdrive/c/Windows/System32/format",
            "/Windows/System32/xcopy.exe",
        ] {
            assert!(is_windows_program(text), "{text}");
        }
        for text in [
            "./format",
            "./scripts/format",
            "script/format",
            "bin/format",
            "tools/format",
            "node_modules/.bin/format",
            "/usr/local/bin/format",
            "../format.exe",
            "~/bin/format",
        ] {
            assert!(!is_windows_program(text), "{text}");
        }
    }

    #[test]
    fn the_value_of_a_switch_is_a_drive_path() {
        assert_eq!(
            switch_value("-d:/c/Users/me", true),
            Some("/d:C:/Users/me".to_string())
        );
        assert_eq!(
            switch_value("/d:/c/Users/me", false),
            Some("/d:C:/Users/me".to_string())
        );
        assert_eq!(
            switch_value("-d:/c/Users/me", false),
            Some("-d:C:/Users/me".to_string())
        );
        assert_eq!(
            switch_value("-f:/cygdrive/c/x", true),
            Some("/f:C:/x".to_string())
        );
        for text in [
            "-d:x",
            "-d:/etc/x",
            "-:/c/x",
            "-1:/c/x",
            "C:/c/x",
            "d:/c/x",
            "-d",
        ] {
            assert_eq!(switch_value(text, true), None, "{text}");
        }
    }

    #[test]
    fn a_brace_list_is_only_known_when_it_runs() {
        assert_eq!(
            reading("{C:/Windows/x,y}", true),
            Some(Arg::Unknown("{C:/Windows/x,y}".to_string()))
        );
        assert_eq!(reading("{a}", true), None);
    }

    #[test]
    fn a_dash_is_a_slash_only_where_the_program_takes_it() {
        assert_eq!(reading("-E", true), Some(Arg::Known("/E".to_string())));
        assert_eq!(
            reading("-exclude:x", true),
            Some(Arg::Known("/exclude:x".to_string()))
        );
        assert_eq!(reading("-E", false), None);
        for text in ["-", "--", "--help", "-1", "src"] {
            assert_eq!(reading(text, true), None, "{text}");
        }
    }
}
