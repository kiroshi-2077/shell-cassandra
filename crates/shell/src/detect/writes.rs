// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The rules about what a line writes: a write, a copy, `dd`, and
//! where a copy's sources land.

use std::collections::HashSet;

use super::{files, Checker};
use crate::unit::{may_split, unknown_start, Arg};
use crate::Shell;

/// A destination given by `-t`, which is a folder: spelled with a trailing
/// separator, so that what lands in it is read as landing in a folder.
pub(super) fn folder(arg: &Arg) -> Arg {
    match arg {
        Arg::Known(text) if !text.ends_with('/') => Arg::Known(format!("{text}/")),
        other => other.clone(),
    }
}

/// The name a copied source lands as when the line shows none of its own:
/// a folder's contents (`.`, `..`), the home folder and the root. It may
/// be any name.
pub(super) const CONTENTS: &str = ".";

/// Options of `cp`, `install`, `mv` and `ln` that take a value.
pub(super) const COPY_VALUED: [&str; 8] = [
    "-S", "--suffix", "-m", "--mode", "-o", "--owner", "-g", "--group",
];

/// `mv`/`cp`-style operands: the sources and the destination, with `-t
/// DIR` (`-tDIR`, `--target-directory[=]DIR`) naming the destination when
/// given. The value of an option that may split into words when it runs
/// (`-S $X`, see [`may_split`]) is an operand too, since a word after the
/// first is one.
pub(super) fn sources_and_destination<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    shell: Shell,
) -> (Vec<&'a Arg>, Option<Arg>) {
    let mut operands = Vec::new();
    let mut target = None;
    let mut options = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known().filter(|_| options) else {
            match unread_target(arg, shell).filter(|_| options) {
                Some(dir) => target = Some(dir),
                None => operands.push(arg),
            }
            continue;
        };
        let mut value = |value: Option<&'a Arg>| {
            operands.extend(value.filter(|value| may_split(value, shell)));
            value
        };
        if text == "--" {
            options = false;
        } else if text == "-t" || text == "--target-directory" {
            target = value(iter.next()).map(folder);
        } else if let Some(dir) = text.strip_prefix("--target-directory=") {
            target = Some(folder(&Arg::Known(dir.to_string())));
        } else if takes_value.contains(&text) {
            value(iter.next());
        } else if text.starts_with("--") {
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            // `-t` in a bundle (`cp -rt DIR`) takes the rest of the bundle,
            // or the next argument when it ends the bundle.
            if let Some(at) = bundle.find('t') {
                let rest = &bundle[at + 1..];
                target = if rest.is_empty() {
                    value(iter.next()).map(folder)
                } else {
                    Some(folder(&Arg::Known(rest.to_string())))
                };
            }
        } else {
            operands.push(arg);
        }
    }
    if target.is_some() {
        return (operands, target);
    }
    match operands.split_last() {
        Some((destination, sources)) if !sources.is_empty() => {
            (sources.to_vec(), Some((*destination).clone()))
        }
        _ => (Vec::new(), None),
    }
}

/// The destination folder an argument only known when it runs names, when
/// its readable start is `-t` given its value (`--target-directory=$T`,
/// `--target-directory="$T"`, `-t"$T"`, `-rt$T`): a folder only known when
/// it runs, the value as written.
fn unread_target(arg: &Arg, shell: Shell) -> Option<Arg> {
    let start = unknown_start(arg, shell)?;
    let written = arg.text();
    let value = if start.starts_with("--target-directory=") {
        written.split_once('=')?.1
    } else {
        let bundle = start
            .strip_prefix('-')
            .filter(|bundle| !bundle.starts_with('-'))?;
        let letters = bundle.find('t')?;
        if !bundle[..letters].chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        written.split_once('t')?.1
    };
    Some(Arg::Unknown(value.to_string()))
}

/// The files `dd` writes: the value of each `of=` operand, and a file only
/// known when it runs for each operand that may be one: an `of=` whose value
/// is only known then (`of=$DISK`, `of="$(…)"`), an operand wholly only known
/// then (`"$OUT"`), and one that may split into words when it runs
/// (`bs=$B`, see [`may_split`]), any of which may be an `of=`. An `of=` whose
/// value is a string with an expansion in it stays one in a POSIX shell, so
/// that a name below a folder only known when it runs is read as a name there
/// (`of=$X/.ssh/authorized_keys`); the other shells' words are read from
/// their source text.
pub(crate) fn dd_outputs(args: &[Arg], shell: Shell) -> Vec<Arg> {
    args.iter()
        .filter_map(|arg| {
            let readable = match arg {
                Arg::Known(text) => {
                    return text
                        .strip_prefix("of=")
                        .map(|file| Arg::Known(file.to_string()));
                }
                Arg::Null => return None,
                Arg::Unknown(text) | Arg::Template { text, .. } => text.as_str(),
                Arg::Input => "",
            };
            let key = readable
                .split_once('=')
                .map(|(key, _)| key)
                .filter(|key| !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphabetic()));
            let written = arg.text();
            match key {
                Some("of") => Some(match arg {
                    Arg::Template { text, source, runs } if shell == Shell::Posix => {
                        Arg::Template {
                            text: text.strip_prefix("of=").unwrap_or(text).to_string(),
                            source: source.strip_prefix("of=").unwrap_or(source).into(),
                            runs: *runs,
                        }
                    }
                    _ => Arg::Unknown(written.strip_prefix("of=").unwrap_or(written).to_string()),
                }),
                Some(_) if !may_split(arg, shell) => None,
                _ => Some(Arg::Unknown(written.to_string())),
            }
        })
        .collect()
}

/// A `$null` destination of `Copy-Item` or `Move-Item` is no destination, so
/// the item goes to the folder the line is in.
pub(super) fn or_here(destination: &Arg) -> Arg {
    match destination {
        Arg::Null => Arg::Known(".".to_string()),
        other => other.clone(),
    }
}

/// Whether the paths `names` land at in `folder`, each the folder and a
/// name, add up to no more than [`MAX_LANDING_BYTES`].
fn landings_in_bound(folder: &str, names: &[&str]) -> bool {
    names
        .iter()
        .map(|name| folder.len().saturating_add(name.len()).saturating_add(1))
        .try_fold(0_usize, |total, each| {
            Some(total.saturating_add(each)).filter(|total| *total <= MAX_LANDING_BYTES)
        })
        .is_some()
}

/// The most bytes the paths the files of one copy, move or link land at may
/// add up to, each the folder they go into and a name, before they are not
/// read one by one: each is placed whole, so a line of thousands of names
/// into a folder thousands of bytes long (well inside the longest line)
/// would place gigabytes, and take seconds. A real copy names a few files
/// into a short folder; past the bound a copy is `unreadable`, `names too
/// many paths to read`, and what it writes may be any file of the folder.
const MAX_LANDING_BYTES: usize = 256 * 1024;

impl Checker<'_> {
    pub(super) fn write(&mut self, shell: Shell, dir: Option<&'_ Arg>, target: &Arg) {
        self.record_write(shell, dir, target, false);
    }

    /// A write into a folder, as an archive unpacked into it makes.
    pub(super) fn write_folder(&mut self, shell: Shell, dir: Option<&'_ Arg>, target: &Arg) {
        self.record_write(shell, dir, target, true);
    }

    fn record_write(&mut self, shell: Shell, dir: Option<&'_ Arg>, target: &Arg, recursive: bool) {
        self.record_op(crate::detect::collector::RecordSpec {
            op: crate::OpKind::Write,
            dir,
            arg: target,
            shell,
            mode: crate::targets::TargetMode {
                recursive,
                follows_links: false,
            },
            certainty: crate::Certainty::Exact,
        });
    }

    /// A copy, move or link of files named `leaves` to `destination`.
    pub(super) fn copy_to(
        &mut self,
        shell: Shell,
        dir: Option<&'_ Arg>,
        leaves: &[String],
        destination: &Arg,
        recursive: bool,
    ) {
        self.copy_to_each(
            shell,
            dir,
            leaves,
            std::slice::from_ref(destination),
            recursive,
        );
    }

    /// As [`copy_to`](Self::copy_to) for each of `destinations`.
    pub(super) fn copy_to_each(
        &mut self,
        shell: Shell,
        dir: Option<&'_ Arg>,
        leaves: &[String],
        destinations: &[Arg],
        recursive: bool,
    ) {
        let mut seen = HashSet::new();
        let distinct: Vec<&str> = leaves
            .iter()
            .map(String::as_str)
            .filter(|leaf| seen.insert(*leaf))
            .collect();
        if destinations.len() > 1 {
            let places: HashSet<&Arg> = destinations.iter().collect();
            if places.len().saturating_mul(distinct.len()) > files::MAX_ITEM_PAIRS {
                self.flags.opaque = true;
                return;
            }
        }
        for destination in destinations {
            self.copy_into(
                shell,
                dir,
                (&distinct, leaves.len() > 1),
                destination,
                recursive,
            );
        }
    }

    /// As [`copy_to`](Self::copy_to), with the names of the files each once,
    /// and whether there are several files (a name given twice is two).
    pub(super) fn copy_into(
        &mut self,
        shell: Shell,
        dir: Option<&'_ Arg>,
        (leaves, several): (&[&str], bool),
        destination: &Arg,
        recursive: bool,
    ) {
        let separators: &[char] = if shell == Shell::Posix {
            &['/']
        } else {
            &['/', '\\']
        };
        let folder_for_sure = super::ops::is_definite_folder(destination, several, separators);
        self.record_copy_ops(super::ops::CopyOp {
            shell,
            dir,
            leaves,
            destination,
            folder_for_sure,
            recursive,
        });
        if let Some(text) = destination.known() {
            let folder = text.trim_end_matches(separators);
            if !landings_in_bound(folder, leaves) {
                self.flags.opaque = true;
            }
        }
    }
}
