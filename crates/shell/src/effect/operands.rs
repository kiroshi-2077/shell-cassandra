// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Argument-to-file-operand tables for POSIX, PowerShell, and cmd readers.

use std::borrow::Cow;

use crate::unit::{Arg, Unit};
use crate::Shell;

mod listed_paths;
mod specs;
mod substitution;

pub(crate) use self::listed_paths::path_places;
pub(super) use self::listed_paths::shape;
use self::specs::{
    none, Spec, ARCHIVE, AWK, BASE64, BAT, CMP, CUT, DF, DIFF, DU, EXPAND, FD, FILE, FOLD, GPG,
    GREP, HEAD, HEXDUMP, LESS, LS, NL, NONE, OD, PASTE, REALPATH, RG, SED, SORT, STAT, STRINGS,
    TAC, TAIL, TAR, UNIQ, WC, XXD, ZIP,
};
pub(crate) use self::substitution::{as_written, expansions, most_bytes, most_words, substituted};

/// The PowerShell cmdlets whose path parameters take pipeline input.
pub(crate) fn binds_pipeline(key: &str) -> bool {
    matches!(
        key,
        "get-childitem"
            | "get-item"
            | "test-path"
            | "resolve-path"
            | "get-content"
            | "cat"
            | "gc"
            | "type"
            | "select-string"
            | "sls"
    )
}

/// Programs that print or test their arguments and open none of them.
pub(crate) fn takes_no_paths(shell: Shell, key: &str) -> bool {
    match shell {
        Shell::Posix => matches!(
            key,
            "echo"
                | "printf"
                | "true"
                | "false"
                | "test"
                | "["
                | "basename"
                | "dirname"
                | "which"
                | "pwd"
                | "pushd"
        ),
        Shell::PowerShell => matches!(
            key,
            "write-output"
                | "write-host"
                | "echo"
                | "where-object"
                | "select-object"
                | "sort-object"
                | "measure-object"
                | "get-location"
                | "pwd"
        ),
        Shell::Cmd => matches!(key, "echo" | "cd" | "chdir"),
    }
}

/// Whether the unit only selects, orders or shows part of what it is handed
/// (so what it hands on is still what the stage before it listed).
pub(crate) fn passes(unit: &Unit) -> bool {
    let Some(key) = unit.key() else {
        return false;
    };
    match unit.shell {
        Shell::Posix => {
            matches!(
                key.as_str(),
                "head" | "tail" | "sort" | "grep" | "egrep" | "fgrep"
            ) && path_places(unit, &key).is_empty()
        }
        Shell::PowerShell => match key.as_str() {
            "where-object" | "sort-object" => true,
            "select-object" => unit.args.iter().all(|arg| {
                arg.known().is_some_and(|text| {
                    let name = text.trim_start_matches('-').to_ascii_lowercase();
                    (text.starts_with('-')
                        && matches!(
                            name.as_str(),
                            "first" | "last" | "skip" | "skiplast" | "unique" | "index" | "wait"
                        ))
                        || text.chars().all(|c| c.is_ascii_digit())
                })
            }),
            _ => false,
        },
        Shell::Cmd => false,
    }
}

/// File operands for programs outside the core read-only table (`awk`, `sed`, `tar`,
/// compressors, hex/text utilities, `gpg`).
pub(crate) fn extra_paths<'a>(unit: &'a Unit, key: &str) -> Option<Vec<Cow<'a, Arg>>> {
    let args = unit.args.as_slice();
    let spec: &Spec = match (unit.shell, key) {
        (Shell::Posix, "tac") => &TAC,
        (Shell::Posix, "rev" | "more" | "most" | "comm") => &NONE,
        (Shell::Posix, "nl") => &NL,
        (Shell::Posix, "fold") => &FOLD,
        (Shell::Posix, "paste") => &PASTE,
        (Shell::Posix, "cut") => &CUT,
        (Shell::Posix, "expand" | "unexpand") => &EXPAND,
        (Shell::Posix, "uniq") => &UNIQ,
        (Shell::Posix, "cmp") => &CMP,
        (Shell::Posix, "od") => &OD,
        (Shell::Posix, "xxd") => &XXD,
        (Shell::Posix, "hexdump" | "hd") => &HEXDUMP,
        (Shell::Posix, "strings") => &STRINGS,
        (Shell::Posix, "base64" | "base32" | "basenc") => &BASE64,
        (Shell::Posix, "bat" | "batcat") => &BAT,
        (Shell::Posix, "awk" | "gawk" | "mawk" | "nawk") => &AWK,
        (Shell::Posix, "sed" | "gsed") => &SED,
        (Shell::Posix, "tar") => {
            let old = args
                .first()
                .and_then(Arg::known)
                .is_some_and(|first| !first.starts_with('-'));
            return Some(paths_of(args.get(usize::from(old)..)?, &TAR));
        }
        (
            Shell::Posix,
            "gzip" | "gunzip" | "zcat" | "gzcat" | "bzip2" | "bunzip2" | "bzcat" | "xz" | "unxz"
            | "xzcat" | "zstd" | "unzstd" | "zstdcat" | "lz4" | "brotli",
        ) => &ARCHIVE,
        (Shell::Posix, "zip") => &ZIP,
        (Shell::Posix, "7z" | "7za" | "7zz") => &NONE,
        (Shell::Posix, "gpg" | "gpg2") => &GPG,
        _ => return None,
    };
    Some(paths_of(args, spec))
}

/// File operands read by `openssl` (`-in`, `-inkey`, `-key`, `-cert`, `-CAfile`, `-passin file:`).
pub(crate) fn openssl_paths(args: &[Arg]) -> Vec<Cow<'_, Arg>> {
    let mut paths = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("-in" | "-inkey" | "-key" | "-keyfile" | "-cert" | "-certfile" | "-CAfile") => {
                paths.extend(iter.next().map(Cow::Borrowed));
            }
            Some("-passin" | "-passout") => {
                if let Some(next) = iter.next() {
                    match next.known().map(|text| text.strip_prefix("file:")) {
                        Some(Some(file)) => paths.push(Cow::Owned(Arg::Known(file.to_string()))),
                        Some(None) => {}
                        None => paths.push(Cow::Borrowed(next)),
                    }
                }
            }
            _ => {}
        }
    }
    paths
}

/// Extract file operands and file-taking option values from `args` according to `spec`.
fn paths_of<'a>(args: &'a [Arg], spec: &Spec) -> Vec<Cow<'a, Arg>> {
    let mut paths: Vec<Cow<'a, Arg>> = Vec::new();
    let mut operands: Vec<&Arg> = Vec::new();
    let mut given = false;
    let mut options = true;
    let mut iter = args.iter();
    let known = |text: &str| Cow::Owned(Arg::Known(text.to_string()));
    while let Some(arg) = iter.next() {
        let flag =
            shape(arg).filter(|(head, _)| options && head.starts_with('-') && head.len() > 1);
        let Some((head, tail)) = flag else {
            operands.push(arg);
            continue;
        };
        if head == "--" && !tail {
            options = false;
            continue;
        }
        if let Some(long) = head.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            if tail && value.is_none() {
                operands.push(arg);
                continue;
            }
            given |= spec.given_longs.contains(&name);
            if spec.list_longs.contains(&name) {
                paths.push(Cow::Owned(Arg::Unknown(head.to_string())));
                if value.is_none() {
                    iter.next();
                }
            } else if spec.file_longs.contains(&name) {
                match value {
                    Some(_) if tail => paths.push(Cow::Borrowed(arg)),
                    Some(value) => paths.push(known(value)),
                    None => paths.extend(taken(iter.next(), true)),
                }
            } else if value.is_some() {
                if tail && !inert(arg) {
                    paths.push(Cow::Borrowed(arg));
                }
            } else if spec.valued_longs.contains(&name) {
                paths.extend(taken(iter.next(), false));
            }
            continue;
        }
        let bundle = &head[1..];
        for (at, letter) in bundle.char_indices() {
            let rest = &bundle[at + letter.len_utf8()..];
            let attached = !rest.is_empty() || tail;
            given |= spec.given.contains(letter);
            if spec.lists.contains(letter) {
                paths.push(Cow::Owned(Arg::Unknown(head.to_string())));
                if !attached {
                    iter.next();
                }
                break;
            }
            if spec.files.contains(letter) {
                if tail {
                    paths.push(Cow::Borrowed(arg));
                } else if attached {
                    paths.push(known(rest));
                } else {
                    paths.extend(taken(iter.next(), true));
                }
                break;
            }
            if spec.valued.contains(letter) {
                if attached {
                    if tail && !inert(arg) {
                        paths.push(Cow::Borrowed(arg));
                    }
                } else {
                    paths.extend(taken(iter.next(), false));
                }
                break;
            }
        }
    }
    if spec.pattern && !given && !operands.is_empty() {
        let pattern = operands.remove(0);
        if !inert(pattern) {
            paths.push(Cow::Borrowed(pattern));
        }
    }
    paths.extend(operands.into_iter().map(Cow::Borrowed));
    paths
}

/// Strip quotes from a PowerShell bare word as PowerShell passes it to a native program.
pub(super) fn unquoted(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None | Some('"'), '`') => value.extend(chars.next()),
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), c) if c == open => {
                if chars.peek() == Some(&open) {
                    value.push(open);
                    chars.next();
                } else {
                    quote = None;
                }
            }
            (_, c) => value.push(c),
        }
    }
    if quote.is_some() {
        text.to_string()
    } else {
        value
    }
}

/// Whether `arg` starts with `-` (and is neither `-` nor a negative number).
pub(super) fn dashed(arg: &Arg) -> bool {
    shape(arg).is_some_and(|(head, _)| {
        head.starts_with('-') && head != "-" && !head[1..].chars().all(|c| c.is_ascii_digit())
    })
}

fn taken(next: Option<&Arg>, file: bool) -> Option<Cow<'_, Arg>> {
    let value = next?;
    if dashed(value) {
        return Some(Cow::Owned(Arg::Unknown(value.text().to_string())));
    }
    (file || !inert(value)).then_some(Cow::Borrowed(value))
}

pub(super) fn inert(arg: &Arg) -> bool {
    match arg {
        Arg::Known(_) => true,
        Arg::Template { source, .. } => expansions(source).iter().all(|found| found.quoted),
        Arg::Unknown(_) | Arg::Input | Arg::Null => false,
    }
}
