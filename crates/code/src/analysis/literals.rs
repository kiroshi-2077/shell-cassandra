// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What a literal in the code stands for: environment names, modes, signals and the modules a load names.

use super::paths::shorten;
use crate::parse::Arg;
use crate::Act;

/// Exact variable names (not already covered by [`JUDGED_PREFIXES`]) that
/// make a program load code that is not its own or run other than it says.
const JUDGED_EXACT: [&str; 10] = [
    "BASH_ENV",
    "ENV",
    "PATH",
    "SHELLOPTS",
    "PROMPT_COMMAND",
    "PS4",
    "IFS",
    "CDPATH",
    "HOME",
    "PERLLIB",
];

/// Families of environment variables that load code or alter interpreter
/// startup (`LD_*`, `DYLD_*`, `PYTHON*`, `NODE_*`, `BASH_FUNC_*`, `GIT_*`,
/// `PERL5*`).
const JUDGED_PREFIXES: [&str; 7] = [
    "LD_",
    "DYLD_",
    "PYTHON",
    "NODE_",
    "BASH_FUNC_",
    "GIT_",
    "PERL5",
];

/// Whether `text` starts with the ASCII `prefix`, ignoring ASCII case.
fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Whether the variable `name` is one a caller judges: one of
/// [`JUDGED_EXACT`], or one of a family in [`JUDGED_PREFIXES`].
pub(crate) fn judged_variable(name: &str) -> bool {
    JUDGED_EXACT
        .iter()
        .any(|exact| name.eq_ignore_ascii_case(exact))
        || JUDGED_PREFIXES
            .iter()
            .any(|prefix| starts_with_ignore_ascii_case(name, prefix))
}

/// Mark the programs `acts` start as given an environment, when the code
/// writes to its own environment anywhere (a function may be called after
/// the write, a loop's second pass follows the first).
pub(crate) fn mark_environment(acts: Vec<Act>) -> Vec<Act> {
    fn writes(act: &Act) -> bool {
        match act {
            Act::Environment => true,
            Act::In(_, acts) | Act::Started(acts) => acts.iter().any(writes),
            _ => false,
        }
    }
    fn mark(act: Act) -> Act {
        match act {
            Act::Program(_) | Act::Script(_) => Act::Started(vec![act]),
            Act::In(dir, acts) => Act::In(dir, acts.into_iter().map(mark).collect()),
            other => other,
        }
    }
    if acts.iter().any(writes) {
        acts.into_iter().map(mark).collect()
    } else {
        acts
    }
}

/// `next` joined to `base` as `os.path.join` and `path.join` do: an absolute
/// `next` stands alone. A `~` is the home directory wherever it comes in the
/// code, as the shell reads it: code in a double-quoted argument had `$HOME`
/// put in as `~`, so a literal tilde cannot be told from it.
pub(crate) fn join(base: &str, next: &str) -> String {
    if next.starts_with(['/', '~']) || base.is_empty() {
        next.to_string()
    } else if base.ends_with('/') {
        format!("{base}{next}")
    } else {
        format!("{base}/{next}")
    }
}

/// The directory an environment variable names, where one is known: the
/// home directory, the working directory, the temporary one.
pub(crate) fn environment(name: &str) -> Option<String> {
    match name {
        "HOME" | "USERPROFILE" => Some("~".to_string()),
        "PWD" => Some(".".to_string()),
        "TMPDIR" | "TEMP" | "TMP" => Some("/tmp".to_string()),
        _ => None,
    }
}

/// Split an explicit base prefix (`0x`, `0o`, `0b`) off a lower-cased integer
/// literal, returning the remaining digits and radix.
fn split_radix(lower: &str) -> Option<(&str, u32)> {
    if let Some(digits) = lower.strip_prefix("0x") {
        Some((digits, 16))
    } else if let Some(digits) = lower.strip_prefix("0o") {
        Some((digits, 8))
    } else if let Some(digits) = lower.strip_prefix("0b") {
        Some((digits, 2))
    } else {
        None
    }
}

/// An integer literal as the octal digits `chmod` takes: `0o755`, `0755`,
/// `493`, `0x1ED`.
pub(crate) fn mode(literal: &str) -> Option<String> {
    let lower = literal.replace('_', "").to_ascii_lowercase();
    let number = match split_radix(&lower) {
        Some((digits, radix)) => u32::from_str_radix(digits, radix),
        None if lower.len() > 1 && lower.starts_with('0') => u32::from_str_radix(&lower[1..], 8),
        None => lower.parse(),
    };
    number.ok().map(|number| format!("{number:o}"))
}

/// The process id a literal gives, as the decimal text `kill` takes: `9`,
/// `-1`, `(-1)`, `0x1`, `- 1`, `1_0`. `None` for a value only known when it
/// runs, a float, and a number with a leading zero (an octal in one language
/// and no number in the other).
fn pid(literal: &str) -> Option<String> {
    let text: String = literal.chars().filter(|c| !c.is_whitespace()).collect();
    let mut slice = text.as_str();
    while let Some(inner) = slice.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        slice = inner;
    }
    let mut negative = false;
    while let Some(rest) = slice.strip_prefix(['-', '+']) {
        negative ^= slice.starts_with('-');
        slice = rest;
    }
    let lower = slice.replace('_', "").to_ascii_lowercase();
    let number = match split_radix(&lower) {
        Some((digits, radix)) => i64::from_str_radix(digits, radix),
        None if (lower.len() > 1 && lower.starts_with('0'))
            || !lower.bytes().all(|b| b.is_ascii_digit()) =>
        {
            return None;
        }
        None => lower.parse(),
    };
    let number = number.ok()?;
    Some(if negative { -number } else { number }.to_string())
}

/// What `os.kill(PID, …)` and `process.kill(PID, …)` do: the `kill` command
/// with that process id. A process id only known when it runs may be every
/// process (`-1`) or the first (`1`), so it comes back as code the reader
/// does not follow.
pub(crate) fn kill(literal: &str) -> Act {
    match pid(literal) {
        Some(pid) => Act::Program(vec![
            Arg::Known("kill".to_string()),
            Arg::Known("--".to_string()),
            Arg::Known(pid),
        ]),
        None => Act::Unread(shorten(literal)),
    }
}

/// The value of a quoted-style mode argument (`open`'s `'w'`, `fs.openSync`'s
/// flags): whether it writes. `None` mode is the default, which reads.
pub(crate) fn writes(mode: Option<&str>) -> bool {
    mode.is_some_and(|mode| mode.contains(['w', 'a', 'x', '+']))
}

/// Characters of `specifier` as the URL parser reads them: leading control
/// characters and spaces and any tab or newline dropped.
fn clean_specifier(specifier: &str) -> impl Iterator<Item = char> + '_ {
    specifier
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
}

/// Where a module a specifier names is loaded from, when it is not the
/// workspace's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Foreign {
    /// From the network (`https:`, `http:`) or a registry that downloads it
    /// (`jsr:`, `npm:`).
    Downloaded,
    /// From a file outside the workspace: an absolute path, a `file:` URL, or
    /// one that goes up from where the code runs (`../x.js`).
    Outside,
}

/// Where the module `specifier` is loaded from, when it is not a file of the
/// workspace's own (a relative `./x.js`) or a package it installed (`fs`,
/// `node:fs`, `lodash`). As the URL parser reads it, leading control
/// characters and spaces and any tab or newline are dropped and the scheme has
/// no case.
pub(crate) fn foreign_module(specifier: &str) -> Option<Foreign> {
    let cleaned: String = clean_specifier(specifier).collect();
    if ["http:", "https:", "jsr:", "npm:"]
        .iter()
        .any(|scheme| starts_with_ignore_ascii_case(&cleaned, scheme))
    {
        return Some(Foreign::Downloaded);
    }
    let drive = {
        let mut chars = cleaned.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':')
    };
    (starts_with_ignore_ascii_case(&cleaned, "file:")
        || cleaned.starts_with(['/', '\\', '~'])
        || cleaned == ".."
        || cleaned.starts_with("../")
        || cleaned.starts_with("..\\")
        || drive)
        .then_some(Foreign::Outside)
}

/// Whether the module `specifier` is a `data:` URL, whose code runs where it
/// is written, so no one reads it elsewhere. As the URL parser reads it,
/// leading control characters and spaces and any tab or newline are dropped,
/// and the scheme has no case.
#[must_use]
pub fn is_data_url(specifier: &str) -> bool {
    clean_specifier(specifier)
        .take(5)
        .map(|c| c.to_ascii_lowercase())
        .eq("data:".chars())
}

/// Whether the module `specifier` is loaded from outside the workspace: from
/// the network (`https:`, `http:`) or a registry that downloads it (`jsr:`,
/// `npm:`), or from a file that is not the workspace's own (an absolute path,
/// one in the home directory, a `file:` URL, one that goes up from where the
/// code runs). A relative `./x.js` and an installed package (`fs`,
/// `node:fs`, `lodash`) are not. The reader finds code that loads one as an
/// [`Act::Downloaded`] or an [`Act::Loads`]; this is the same answer for a
/// specifier a caller meets outside the code, such as a `--import` option.
#[must_use]
pub fn is_foreign_module(specifier: &str) -> bool {
    foreign_module(specifier).is_some()
}

/// What loading the module `specifier` does when it is not the workspace's
/// own: downloaded and run, or a file outside it.
pub(crate) fn loads(specifier: &str, code: &str) -> Option<Act> {
    Some(match foreign_module(specifier)? {
        Foreign::Downloaded => Act::Downloaded(shorten(code)),
        Foreign::Outside => Act::Loads(shorten(code)),
    })
}
