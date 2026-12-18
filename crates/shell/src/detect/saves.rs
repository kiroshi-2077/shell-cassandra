// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The files a few programs write that their line names: `sort -o` (and
//! Windows' `sort /o`), the local file a copy from a bucket (`s3cmd get` and
//! `sync`, `mc cp`, `s5cmd cp`), a storage account (`az storage blob
//! download`), a pod (`kubectl cp`) or a release (`gh release download`)
//! writes. Each is judged as a write where it lands, as the file of a copy is.

use crate::unit::{option_values, Arg};
use crate::Shell;

/// The files and folders `key`, a program of this module, writes when it is
/// given `args` (`sort` as GNU reads its long options: see [`crate::longs`]). A file only known when it runs is kept as it is.
pub(super) fn saved_files(key: &str, args: &[Arg], shell: Shell) -> Vec<Arg> {
    match key {
        // GNU `sort`, with the long option as any start of its name.
        "sort" if shell == Shell::Posix => option_values(args, "o", &["output"], "ktST"),
        "sort" => windows_sort(args),
        "s3cmd" => fetched_last(args, &["get", "sync"]),
        "mc" | "s5cmd" => fetched_last(args, &["cp", "mv", "mirror", "sync"]),
        "az" => azure(args),
        "kubectl" | "oc" => kubectl_cp(args),
        "gh" => github(args),
        _ => Vec::new(),
    }
}

/// The file Windows' `sort.exe` writes: the word after `/O` (`/OUTPUT`), in
/// any case.
fn windows_sort(args: &[Arg]) -> Vec<Arg> {
    let mut files = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg.known().is_some_and(|text| {
            text.eq_ignore_ascii_case("/o") || text.eq_ignore_ascii_case("/output")
        }) {
            files.extend(iter.next().cloned());
        }
    }
    files
}

/// The local file a copy `verbs` names writes: the operands after the
/// command word, when two follow it, where the last is the one that lands
/// (see [`landing`]).
fn fetched_last(args: &[Arg], verbs: &[&str]) -> Vec<Arg> {
    let words = words(args);
    let Some(at) = words
        .iter()
        .position(|word| word.arg.known().is_some_and(|word| verbs.contains(&word)))
    else {
        return Vec::new();
    };
    landing(&words[at + 1..], is_remote)
}

/// Where the last operand of `operands` lands, the one a copy writes, unless
/// it is `remote`, which is an upload: the last word, and the last that no
/// option of unknown arity may have taken as its value, which an option after
/// the destination makes of the last word. An option only shifts what follows
/// it, never makes a source the destination. When the last word no option
/// could have taken is remote and the last word is not, the last word is
/// still a place written: a flag between the operands may be a boolean one,
/// and the word after it the destination.
fn landing(operands: &[Word], remote: fn(&Arg) -> bool) -> Vec<Arg> {
    let Some(last) = operands.last() else {
        return Vec::new();
    };
    if operands.len() < 2 {
        return Vec::new();
    }
    let Some(kept) = operands.iter().rev().find(|word| !word.shifted) else {
        return Vec::new();
    };
    let mut places = Vec::new();
    // The last word, when an option of unknown arity may have taken it, may
    // also be a boolean flag's neighbour: the destination after all.
    if !remote(&kept.arg) {
        places.push(kept.arg.clone());
    }
    if !remote(&last.arg) && last.arg != kept.arg {
        places.push(last.arg.clone());
    }
    places
}

/// A word of a command that is no option, and whether an option the guard does
/// not know the arity of comes right before it, which may have taken it as its
/// value.
struct Word {
    arg: Arg,
    shifted: bool,
}

/// The words of `args` that are no options: any option that is not a flag by
/// itself may take the word after it.
fn words(args: &[Arg]) -> Vec<Word> {
    let mut words = Vec::new();
    let mut shifted = false;
    let mut ended = false;
    for arg in args {
        match arg.known() {
            Some("--") if !ended => {
                ended = true;
                shifted = false;
            }
            Some(text) if !ended && text.len() > 1 && text.starts_with('-') => {
                // An option that has its value joined (`--x=y`, `-xy`) takes
                // none of the words; `-r` and `--recursive` alone may.
                shifted = !text.contains('=');
            }
            _ => {
                words.push(Word {
                    arg: arg.clone(),
                    shifted,
                });
                shifted = false;
            }
        }
    }
    words
}

/// Whether a word names a place on another machine: an address with a scheme
/// (`s3://b/k`).
fn is_remote(arg: &Arg) -> bool {
    arg.known().is_some_and(|text| text.contains("://"))
}

/// `az storage blob download --file F`, `az storage file download --dest D`,
/// `az storage blob download-batch -d D`, `az storage blob directory download
/// -d D`: the file or folder the download writes.
fn azure(args: &[Arg]) -> Vec<Arg> {
    let words = words(args);
    let words: Vec<&str> = words.iter().filter_map(|word| word.arg.known()).collect();
    // `download` is the subcommand, after the service and its kind (`storage
    // blob`, `storage fs file`), not any word: it may be the value of an
    // option (`-n download`).
    let download = words
        .iter()
        .position(|word| *word == "storage")
        .is_some_and(|at| {
            let mut verb = at
                + if words.get(at + 1) == Some(&"fs") {
                    3
                } else {
                    2
                };
            // A folder of blobs has the kind `directory` before its verb
            // (`storage blob directory download`).
            if words.get(verb) == Some(&"directory") {
                verb += 1;
            }
            matches!(words.get(verb), Some(&("download" | "download-batch")))
        });
    if !download {
        return Vec::new();
    }
    option_values(
        args,
        "fd",
        &["file", "dest", "destination", "destination-path"],
        AZ_VALUED,
    )
}

/// `kubectl cp POD:PATH LOCAL`: the local file or folder a copy out of a pod
/// writes (a pod's path starts with its name and a `:`).
fn kubectl_cp(args: &[Arg]) -> Vec<Arg> {
    let words = words(args);
    let Some(at) = words.iter().position(|word| word.arg.known() == Some("cp")) else {
        return Vec::new();
    };
    // `kubectl` itself takes options before the verb, and `cp` may be the
    // value of one: it is the verb only as the first word, or after a word an
    // option may have taken.
    if words[..at].iter().any(|word| !word.shifted) {
        return Vec::new();
    }
    let operands = &words[at + 1..];
    if !operands.iter().any(|word| is_pod_path(&word.arg)) {
        return Vec::new();
    }
    landing(operands, is_pod_path)
}

/// Whether a word is a pod's path, `[NAMESPACE/]POD:PATH`: a `:` before any
/// `/` that is not the namespace's.
fn is_pod_path(arg: &Arg) -> bool {
    let Some(text) = arg.known() else {
        return false;
    };
    let name = text.split_once(':').map(|(name, _)| name);
    name.is_some_and(|name| !name.is_empty() && name.matches('/').count() <= 1)
}

/// The short options of `az storage blob download` that take a value and
/// are not the files it writes: the container (`-c`), the blob (`-n`), the
/// source (`-s`), the group (`-g`), the output format (`-o`) and a pattern
/// (`-p`).
const AZ_VALUED: &str = "cnsgop";

/// The short options of `gh release download` and `gh run download` that
/// take a value and are not the files they write: `-R`, `-p`, `-A` and `-n`.
const GH_VALUED: &str = "RpAn";

/// `gh release download -D DIR -O FILE` (`--dir`, `--output`), and `gh run
/// download -D DIR`.
fn github(args: &[Arg]) -> Vec<Arg> {
    let words = words(args);
    let download = matches!(
        (
            words.first().and_then(|word| word.arg.known()),
            words.get(1).and_then(|word| word.arg.known()),
        ),
        (Some("release" | "run"), Some("download"))
    );
    if !download {
        return Vec::new();
    }
    option_values(args, "DO", &["dir", "output"], GH_VALUED)
        .into_iter()
        .filter(|file| file.known() != Some("-"))
        .collect()
}
