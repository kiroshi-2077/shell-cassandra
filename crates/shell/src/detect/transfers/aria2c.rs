// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The options of `aria2c` that name a file, run a program or say where a download goes.

use super::attached_value;
use crate::unit::{option_values, Arg};

/// The short options of aria2c that take a value, so that a value's letters
/// in a cluster are not read as options.
pub(crate) const ARIA2C_VALUED: &str = "dilojsxkmtUMTOu";

/// The long options of aria2c that run a program when a download starts,
/// stops, pauses, fails or completes.
const ARIA2C_HOOKS: [&str; 6] = [
    "on-bt-download-complete",
    "on-download-complete",
    "on-download-error",
    "on-download-pause",
    "on-download-start",
    "on-download-stop",
];

/// The long options of aria2c that name a file it takes options from: its
/// configuration (`--conf-path`), and the file of addresses (`--input-file`),
/// whose lines may carry options of their own.
const ARIA2C_OPTION_FILES: [&str; 2] = ["conf-path", "input-file"];

/// The long options of aria2c that name a file it writes besides the
/// download: its log, the cookies and the session it saves, the statistics of
/// its servers and the file of its DHT routing table.
const ARIA2C_LONG: [&str; 6] = [
    "log",
    "save-cookies",
    "save-session",
    "server-stat-of",
    "dht-file-path",
    "dht-file-path6",
];

/// The long options of aria2c that name where the download goes: the folder,
/// the name, and the names of the files of a torrent by their place in it.
const ARIA2C_WHERE: [&str; 3] = ["dir", "out", "index-out"];

/// The long options of aria2c that name a file it reads besides those it
/// takes options from: the cookies, the `netrc` and the keys and
/// certificates it presents.
const ARIA2C_READ: [&str; 6] = [
    "load-cookies",
    "netrc-path",
    "private-key",
    "certificate",
    "rpc-private-key",
    "rpc-certificate",
];

/// The options of aria2c the guard reads, in the order they are looked up
/// when a name is the start of more than one: an option that runs a program
/// before the files it takes options from, those before the ones that write.
fn aria2c_names() -> Vec<&'static str> {
    [
        ARIA2C_HOOKS.as_slice(),
        &ARIA2C_OPTION_FILES,
        &ARIA2C_LONG,
        &ARIA2C_WHERE,
        &ARIA2C_READ,
    ]
    .concat()
}

/// The options of aria2c with each long option written as the start of the
/// name of one the guard reads, as `getopt_long` reads it, read as the whole
/// name. The guard has not the table of every option of aria2c, so a start
/// of the name of more than one that it reads is the first of them, in the
/// order of [`aria2c_names`], the riskier reading: a name that is the start
/// of an option it does not read too is one aria2c refuses.
pub(super) fn aria2c_expanded(args: &[Arg]) -> Vec<Arg> {
    let names = aria2c_names();
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg.known() == Some("--") {
            out.push(arg.clone());
            out.extend(iter.by_ref().cloned());
            break;
        }
        let Some(text) = arg.known().and_then(|text| text.strip_prefix("--")) else {
            // An option and a value only known when it runs, written as one
            // word (`--dir="$D"`, `-d"$D"`), is the option and its value.
            match attached_value("aria2c", arg) {
                Some((option, value)) => {
                    let full = option
                        .strip_prefix("--")
                        .and_then(|name| aria2c_full(name, &names));
                    out.push(Arg::Known(
                        full.map_or(option.clone(), |full| format!("--{full}")),
                    ));
                    out.push(value);
                }
                None => out.push(arg.clone()),
            }
            continue;
        };
        let (name, value) = text
            .split_once('=')
            .map_or((text, None), |(name, value)| (name, Some(value)));
        let full = aria2c_full(name, &names);
        out.push(match (full, value) {
            (Some(full), Some(value)) => Arg::Known(format!("--{full}={value}")),
            (Some(full), None) => Arg::Known(format!("--{full}")),
            (None, _) => arg.clone(),
        });
    }
    out
}

/// The option of `names` that `name`, a long option written without its `--`
/// and its value, is the whole or the start of: exactly, or the first of
/// those it starts.
fn aria2c_full<'a>(name: &str, names: &[&'a str]) -> Option<&'a str> {
    names
        .iter()
        .copied()
        .find(|full| *full == name)
        .or_else(|| {
            names
                .iter()
                .copied()
                .find(|full| !name.is_empty() && full.starts_with(name))
        })
}

/// The programs `aria2c` runs when a download starts, stops, pauses, fails
/// or completes (`--on-download-complete` and the others), by the value of
/// each of those options: aria2c runs the program with the download's number
/// and files as its arguments.
pub(crate) fn aria2c_hooks(args: &[Arg]) -> Vec<Arg> {
    let args = aria2c_expanded(args);
    option_values(&args, "", &ARIA2C_HOOKS, ARIA2C_VALUED)
        .into_iter()
        .filter(|hook| hook.known() != Some(""))
        .collect()
}

/// The files `aria2c` takes options from that the line does not show: its
/// `--conf-path` and `-i` (`--input-file`), `-` the input.
pub(crate) fn aria2c_option_files(args: &[Arg]) -> Vec<Arg> {
    let args = aria2c_expanded(args);
    option_values(&args, "i", &ARIA2C_OPTION_FILES, ARIA2C_VALUED)
}

/// The files `aria2c` reads: those it takes options from, the cookies, the
/// `netrc` and the keys and certificates it presents; `-` is the input.
pub(crate) fn aria2c_read_files(args: &[Arg]) -> Vec<Arg> {
    let args = aria2c_expanded(args);
    let mut files = option_values(&args, "i", &ARIA2C_OPTION_FILES, ARIA2C_VALUED);
    files.extend(option_values(&args, "", &ARIA2C_READ, ARIA2C_VALUED));
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The files `aria2c` writes besides the download: its log (`-l`), the
/// cookies (`--save-cookies`) and the session (`--save-session`) it saves,
/// the statistics of its servers and the file of its DHT routing table.
/// `-`, the output a program writes to, is no file.
pub(crate) fn aria2c_logged_to(args: &[Arg]) -> Vec<Arg> {
    let args = aria2c_expanded(args);
    let mut files = option_values(&args, "l", &ARIA2C_LONG, ARIA2C_VALUED);
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The folder, the name and the names by place in a torrent (`INDEX=PATH`)
/// aria2c saves the download as: each of `--dir`, `--out` and `--index-out`
/// by the last value it is given, read as its option reads it.
pub(crate) fn aria2c_where(args: &[Arg]) -> (Option<Arg>, Option<Arg>, Vec<Arg>) {
    let args = aria2c_expanded(args);
    let last = |short: &str, long: &str| option_values(&args, short, &[long], ARIA2C_VALUED).pop();
    // `-O 1=PATH`: the name is after the first `=`.
    let indexed = option_values(&args, "O", &["index-out"], ARIA2C_VALUED)
        .into_iter()
        .map(|value| match value.known() {
            Some(text) => Arg::Known(
                text.split_once('=')
                    .map_or(text, |(_, path)| path)
                    .to_string(),
            ),
            None => value,
        })
        .collect();
    (last("d", "dir"), last("o", "out"), indexed)
}
