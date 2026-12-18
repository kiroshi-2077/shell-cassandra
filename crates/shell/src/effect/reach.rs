// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Glob-folder splitting and recursive link-following flag classification.

use shell_cassandra_core::spelling::{glob, verbatim};

use crate::path;
use crate::unit::{Arg, Unit};
use crate::Shell;

mod flags;

use self::flags::{only_listed, DU, FD, FIND, GREP, LS, RG};

/// Split `text` into the fixed directory a glob expands in and the remaining
/// glob pattern (`src/*.rs` -> `("src", Some("*.rs"))`), or `(text, None)` for
/// a literal path.
pub(crate) fn folder_read(text: &str, shell: Shell) -> (String, Option<String>) {
    let mut skip = 0;
    while let Some(len) = verbatim(&text[skip..])
        .map(|rest| text.len() - skip - rest.len())
        .or_else(|| {
            let (provider, _) = text[skip..]
                .split_once("::")
                .filter(|_| shell == Shell::PowerShell)?;
            Some(provider.len() + 2)
        })
    {
        skip += len;
    }
    let (prefix, body) = text.split_at(skip);
    if !glob::has_wildcard(body) {
        return (text.to_string(), None);
    }
    let folder = path::pattern_folder(body);
    let drive = shell != Shell::Posix
        && body.len() > 2
        && body.as_bytes()[0].is_ascii_alphabetic()
        && body.as_bytes()[1] == b':';
    let folder = match body[if drive { 2 } else { 0 }..].chars().next() {
        Some(separator @ ('/' | '\\')) if drive && folder.len() == 2 => {
            format!("{folder}{separator}")
        }
        _ if drive && folder == "." => body[..2].to_string(),
        _ => folder,
    };
    let separators = flavour_separators(shell);
    let rest = match body.strip_prefix(folder.as_str()) {
        Some(rest)
            if rest.is_empty()
                || rest.starts_with(separators)
                || folder.ends_with(separators)
                || folder.ends_with(':') =>
        {
            rest
        }
        _ => body,
    };
    let rest = rest.trim_start_matches(separators);
    (format!("{prefix}{folder}"), Some(rest.to_string()))
}

fn flavour_separators(shell: Shell) -> &'static [char] {
    if shell == Shell::Posix {
        &['/']
    } else {
        &['/', '\\']
    }
}

/// Whether `cp` with `args` follows symbolic links (`-L`, `-H`, `-r`, `--dereference`).
fn cp_follows(args: &[Arg]) -> bool {
    let mut follows = false;
    for arg in args {
        let Some(text) = arg.known() else {
            return true;
        };
        if text == "--" {
            break;
        }
        match text.strip_prefix("--") {
            Some(name) => match name.split('=').next().unwrap_or_default() {
                "dereference" => follows = true,
                "no-dereference" => follows = false,
                _ => {}
            },
            None if text.starts_with('-') => {
                for flag in text[1..].chars() {
                    match flag {
                        'L' | 'H' | 'r' => follows = true,
                        'P' => follows = false,
                        _ => {}
                    }
                }
            }
            None => {}
        }
    }
    follows
}

/// Whether a word of `args` is the short flag `short` (alone or bundled) or one
/// of the long flags `long`; a dynamic word conservatively returns `true`.
pub(crate) fn flagged(args: &[Arg], short: char, long: &[&str]) -> bool {
    args.iter().any(|arg| match arg.known() {
        None => true,
        Some(text) => match text.strip_prefix("--") {
            Some(name) => long.contains(&name.split('=').next().unwrap_or_default()),
            None => text.starts_with('-') && text.len() > 1 && text[1..].contains(short),
        },
    })
}

/// Whether `unit` (known as `key`) opens files through symbolic links when walking
/// a directory tree.
pub(crate) fn follows_links(unit: &Unit, key: &str) -> bool {
    if unit.shell != Shell::Posix {
        return true;
    }
    let args = unit.args.as_slice();
    let flags = match key {
        "ls" => &LS,
        "du" => &DU,
        "grep" | "egrep" | "fgrep" => &GREP,
        "rg" => &RG,
        "fd" => &FD,
        "find" => &FIND,
        "tar" | "gtar" | "bsdtar" => return flagged(args, 'h', &["dereference"]),
        "cp" => return cp_follows(args),
        "rsync" => {
            return flagged(args, 'L', &["copy-links", "copy-unsafe-links"])
                || flagged(args, 'k', &["copy-dirlinks"])
                || flagged(args, 'K', &["keep-dirlinks"]);
        }
        "zip" => return !flagged(args, 'y', &["symlinks"]),
        _ => return true,
    };
    !only_listed(args, flags)
}
