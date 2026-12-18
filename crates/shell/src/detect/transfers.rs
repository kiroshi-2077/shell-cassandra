// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The files `curl` and `wget` write besides the download: what they log, and
//! the state they keep; and what `aria2c` runs, reads its options from and
//! writes besides the download.

use super::send;
use crate::unit::{long_named, option_values, written_option, Arg};
use crate::Shell;

mod aria2c;
mod tables;

use aria2c::aria2c_expanded;
pub(crate) use aria2c::aria2c_hooks;
pub(super) use aria2c::{
    aria2c_logged_to, aria2c_option_files, aria2c_read_files, aria2c_where, ARIA2C_VALUED,
};
pub(super) use tables::WGET_PLUGINS;
use tables::{
    CURL_LONG, CURL_OTHER, CURL_VALUED, CURL_WRITE_OUT, WGET_LONG, WGET_OTHER, WGET_STATS,
    WGET_WARC,
};

/// How many words gcloud's release track takes: one for `alpha`, `beta` or
/// `preview` as the first operand of `gcloud`, which stands before the
/// command group (`gcloud beta storage cp`) and changes nothing of what the
/// command does; none for any other word or program. A global option before
/// it (`gcloud --project p alpha storage`) is not an operand, so the track
/// is still the first.
pub(super) fn gcloud_track(key: &str, first: Option<&str>) -> usize {
    usize::from(key == "gcloud" && matches!(first, Some("alpha" | "beta" | "preview")))
}

/// A word of the line of a copy tool that names a place of this machine
/// written as a remote one, as the place: rclone's `:local:PATH` (the
/// `local` backend, with or without options before the second colon, which
/// may hold quoted colons: `:local,copy_links:PATH`), and the `file://PATH`
/// of `gsutil` and `gcloud storage`, whose path is what follows the scheme
/// (a `localhost` host is this machine's). `None` for any other word.
pub(super) fn local_form(key: &str, arg: &Arg) -> Option<Arg> {
    let text = arg.known()?;
    let path = match key {
        "rclone" => {
            let spec = text.strip_prefix(':')?;
            let mut quote = None;
            let end = spec.char_indices().find_map(|(at, c)| match (quote, c) {
                (Some(open), c) if c == open => {
                    quote = None;
                    None
                }
                (Some(_), _) => None,
                (None, '\'' | '"') => {
                    quote = Some(c);
                    None
                }
                (None, ':') => Some(at),
                _ => None,
            })?;
            let backend = spec[..end].split(',').next().unwrap_or_default();
            backend
                .eq_ignore_ascii_case("local")
                .then(|| spec[end + 1..].to_string())?
        }
        "gsutil" | "gcloud" => {
            let path = text.get(7..).filter(|_| {
                text.get(..7)
                    .is_some_and(|s| s.eq_ignore_ascii_case("file://"))
            })?;
            path.strip_prefix("localhost")
                .filter(|rest| rest.starts_with('/'))
                .unwrap_or(path)
                .to_string()
        }
        _ => return None,
    };
    Some(Arg::Known(if path.is_empty() {
        ".".to_string()
    } else {
        path
    }))
}

/// The options of `key` as the program reads them, written one way: the
/// option and its value as two words, the value only known when it runs
/// where it is written as one word with the option (see [`attached_value`]).
///
/// For curl, `--expand-NAME` is `--NAME`, whose value (curl 8.3 and later) has
/// each `{{variable}}` in it replaced where the line runs, so a value that
/// holds one is only known when it runs; a form with `=` is split into the
/// option and its value. For wget, each long option written as the start of
/// its name is the option it names, as getopt reads it: by any start of its
/// name that no other long option of wget is, and by its own name before any
/// longer one it starts; options end at `--`. Anything else is as it was.
pub(super) fn expanded(key: &str, args: &[Arg]) -> Vec<Arg> {
    match key {
        "curl" => curl_expanded(args),
        "wget" => wget_expanded(args),
        "aria2c" => aria2c_expanded(args),
        _ => args.to_vec(),
    }
}

/// The long options of curl that start with the name of one it reads a file
/// with, and that it has added since 8.5, the last version that takes any
/// start of the name of an option: a start of such a name is read as the
/// older option, which the older curl takes it for.
const CURL_NEWER: [&str; 1] = ["upload-flags"];

/// Every long option of curl whose start curl 8.5 and before take for it: the
/// whole of its names the guard knows, but the options added since.
pub(crate) fn curl_long_names() -> Vec<&'static str> {
    [CURL_LONG.as_slice(), &[CURL_WRITE_OUT], CURL_OTHER]
        .concat()
        .into_iter()
        .filter(|name| !CURL_NEWER.contains(name))
        .collect()
}

/// The options of curl, with each `--expand-NAME` read as `--NAME`.
fn curl_expanded(args: &[Arg]) -> Vec<Arg> {
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(rest) = arg.known().and_then(|text| text.strip_prefix("--expand-")) else {
            match attached_value("curl", arg) {
                Some((option, value)) => {
                    out.push(Arg::Known(option));
                    out.push(value);
                }
                None => out.push(arg.clone()),
            }
            continue;
        };
        let value = |text: &str| {
            if text.contains("{{") {
                Arg::Unknown(text.to_string())
            } else {
                Arg::Known(text.to_string())
            }
        };
        if let Some((name, attached)) = rest.split_once('=') {
            out.push(Arg::Known(format!("--{name}")));
            out.push(value(attached));
        } else {
            out.push(Arg::Known(format!("--{rest}")));
            match iter.next() {
                Some(Arg::Known(next)) => out.push(value(next)),
                Some(other) => out.push(other.clone()),
                None => {}
            }
        }
    }
    out
}

/// Every long option of wget, by name.
fn wget_names() -> Vec<&'static str> {
    [
        WGET_LONG.as_slice(),
        &[WGET_WARC],
        &WGET_STATS,
        &WGET_PLUGINS,
        WGET_OTHER,
    ]
    .concat()
}

/// The options of wget, each long option by its whole name and each value
/// attached to its option split from it.
fn wget_expanded(args: &[Arg]) -> Vec<Arg> {
    let names = wget_names();
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg.known() == Some("--") {
            out.push(arg.clone());
            out.extend(iter.by_ref().cloned());
            break;
        }
        if let Some(text) = arg.known().and_then(|text| text.strip_prefix("--")) {
            let (name, value) = text
                .split_once('=')
                .map_or((text, None), |(name, value)| (name, Some(value)));
            out.push(match (long_named(name, &names), value) {
                (Some(full), Some(value)) => Arg::Known(format!("--{full}={value}")),
                (Some(full), None) => Arg::Known(format!("--{full}")),
                (None, _) => arg.clone(),
            });
            continue;
        }
        match attached_value("wget", arg) {
            Some((option, value)) => {
                let name = option.strip_prefix("--");
                let full = name.and_then(|name| long_named(name, &names));
                out.push(Arg::Known(
                    full.map_or(option.clone(), |full| format!("--{full}")),
                ));
                out.push(value);
            }
            None => out.push(arg.clone()),
        }
    }
    out
}

/// An option of curl or wget written as one word that is only known when it
/// runs (`-d@"$F"`, `--upload-file="$F"`, `-sT"$F"`, `"-T$F"`, wget's
/// `-O"$F"`, `-qo"$F"`, `--output-file="$F"`), as the option and its value as
/// two words, the value as it is written and only known when it runs: the
/// option is the same whether its value is a word of its own or attached to
/// it. `None` for a word that is not an option with a value attached to it,
/// or whose name is not all written.
fn attached_value(key: &str, arg: &Arg) -> Option<(String, Arg)> {
    let text = written_option(arg)?;
    if let Some(long) = text.strip_prefix("--") {
        let (name, value) = long.split_once('=')?;
        let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        return plain.then(|| (format!("--{name}"), Arg::Unknown(value.to_string())));
    }
    let (valued, sent) = match key {
        "curl" => (send::CURL_VALUES, "dFTH"),
        "aria2c" => (ARIA2C_VALUED, ""),
        _ => (send::WGET_VALUES, ""),
    };
    for (at, letter) in text.char_indices().skip(1) {
        if !letter.is_ascii_alphanumeric() {
            return None;
        }
        if valued.contains(letter) || sent.contains(letter) {
            let end = at + letter.len_utf8();
            let value = &text[end..];
            return (!value.is_empty())
                .then(|| (text[..end].to_string(), Arg::Unknown(value.to_string())));
        }
    }
    None
}

/// The options of `key` with each long option of the files it writes that is
/// written as the start of its name read as the whole, as getopt reads it:
/// by any start of its name that no other option of the program is, and by
/// its own name before any longer one it starts.
fn whole_names(key: &str, args: &[Arg]) -> Vec<Arg> {
    let curl = key == "curl";
    let (writers, others) = if curl {
        (
            [CURL_LONG.as_slice(), &[CURL_WRITE_OUT]].concat(),
            CURL_OTHER.to_vec(),
        )
    } else {
        (
            [WGET_LONG.as_slice(), &[WGET_WARC], &WGET_STATS[..5]].concat(),
            [WGET_OTHER, &WGET_PLUGINS, &["stats-all"]].concat(),
        )
    };
    args.iter()
        .map(|arg| {
            let Some(rest) = arg.known().and_then(|text| text.strip_prefix("--")) else {
                return arg.clone();
            };
            let (name, value) = rest
                .split_once('=')
                .map_or((rest, None), |(name, value)| (name, Some(value)));
            // An option of its own, or the start of more than the one.
            if name.is_empty() || others.iter().any(|other| other.starts_with(name)) {
                return arg.clone();
            }
            match (long_named(name, &writers), value) {
                (Some(full), Some(value)) => Arg::Known(format!("--{full}={value}")),
                (Some(full), None) => Arg::Known(format!("--{full}")),
                (None, _) => arg.clone(),
            }
        })
        .collect()
}

/// The files `curl` and `wget` write besides the download: what they log,
/// and the state they keep. curl's `-D` (`--dump-header`), `-c`
/// (`--cookie-jar`), `--trace`, `--trace-ascii`, `--stderr`, `--etag-save`,
/// `--hsts`, `--alt-svc`, `--libcurl`, `--ssl-sessions` and the `%output{FILE}`
/// of `-w`; wget's `-o` (`--output-file`), `-a` (`--append-output`),
/// `--save-cookies`, `--rejected-log`, `--hsts-file` and `--warc-file`, which
/// writes the archive `PREFIX.warc.gz`. Each value is read as the option's
/// value is: after `=`, attached, at the end of a cluster of flags, and a
/// long option by any start of its name that no other option of the program
/// is (curl's `--expand-NAME` options by their value only known when it runs
/// when it holds `{{`). A `-w` format only known when it runs may write any
/// file. `-`, the output a program writes to, is no file.
pub(crate) fn logged_to(key: &str, args: &[Arg], shell: Shell) -> Vec<Arg> {
    let curl = key == "curl";
    let (short, long, valued) = if curl {
        ("Dc", CURL_LONG.as_slice(), CURL_VALUED)
    } else {
        ("oa", WGET_LONG.as_slice(), send::WGET_VALUES)
    };
    let args = whole_names(key, &expanded(key, args));
    let mut files = option_values(&args, short, long, valued);
    if curl {
        // `-w '%output{FILE}'` (`%output{>>FILE}` appends) writes a file.
        for format in write_outs(&args) {
            match format.known() {
                Some(text) => files.extend(written_by_format(text)),
                None if holds_expansion(format.text(), shell) => files.push(format),
                None => {}
            }
        }
    } else {
        // wget2's statistics files, `[FORMAT:]FILE`, and `--stats-all`'s, a file
        // only when it is written after `=`.
        let unformatted = |value: &str| -> String {
            match value.split_once(':') {
                Some(("human" | "csv" | "json" | "html" | "tsv", file)) => file.to_string(),
                _ => value.to_string(),
            }
        };
        for value in option_values(&args, "", &WGET_STATS[..5], valued) {
            files.push(match value.known() {
                Some(text) => Arg::Known(unformatted(text)),
                None => value,
            });
        }
        files.extend(args.iter().filter_map(Arg::known).filter_map(|text| {
            let file = text.strip_prefix("--stats-all=")?;
            Some(Arg::Known(unformatted(file)))
        }));
        // wget writes the archive `PREFIX.warc.gz`, not the prefix.
        files.extend(
            option_values(&args, "", &[WGET_WARC], valued)
                .into_iter()
                .map(|prefix| match prefix.known() {
                    Some(text) => Arg::Known(format!("{text}.warc.gz")),
                    None => Arg::Unknown(format!("{}.warc.gz", prefix.text())),
                }),
        );
    }
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The option of wget2 that loads a plugin (`--plugin`, `--plugin-dirs`,
/// `--plugin-opt`), each by any start of its name no other option of the
/// program shares: a library it runs, which the guard does not read.
pub(super) fn plugin_option(args: &[Arg]) -> Option<Arg> {
    expanded("wget", args).into_iter().find(|arg| {
        arg.known()
            .and_then(|text| text.strip_prefix("--"))
            .is_some_and(|rest| {
                let name = rest.split('=').next().unwrap_or(rest);
                WGET_PLUGINS.contains(&name)
            })
    })
}

/// Whether the text of a format only known when it runs holds an expansion
/// that may be, or hold, a `%output{FILE}`: its own `%output`, a `$` or a
/// backtick (a variable or a command), a `{{` (a variable of curl's own, which
/// an `--expand-…` option puts in where it runs), or a name between two `%` or
/// two `!` (cmd's, with the `:` and what follows it that cmd gives a name:
/// `%F:x=y%`, `%F:~0,40%`); in PowerShell too a `(` (an expression) and a
/// leading `@` (a splat). A cmd line's `%{http_code}` has none: curl's own
/// `%{…}` is no name.
fn holds_expansion(text: &str, shell: Shell) -> bool {
    let named = |mark: char| {
        let mut parts = text.split(mark).skip(1).peekable();
        while let Some(name) = parts.next() {
            // A name, and after it a `:` and anything: cmd's substitution
            // and slice of a variable.
            let name = name.split_once(':').map_or(name, |(name, _)| name);
            if parts.peek().is_some()
                && !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return true;
            }
        }
        false
    };
    text.contains("%output")
        || text.contains(['$', '`'])
        || text.contains("{{")
        || named('%')
        || named('!')
        || (shell == Shell::PowerShell && (text.contains('(') || text.starts_with('@')))
}

/// The formats `curl -w` (`--write-out`) is given.
fn write_outs(args: &[Arg]) -> Vec<Arg> {
    option_values(args, "w", &[CURL_WRITE_OUT], CURL_VALUED)
}

/// The formats curl takes from a file or its input (`-w @FILE`, `-w @-`):
/// options the guard does not read, as the file of `-K` is.
pub(crate) fn formats_from_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    if key != "curl" {
        return Vec::new();
    }
    write_outs(&whole_names(key, &expanded(key, args)))
        .into_iter()
        .filter(|format| format.known().is_some_and(|text| text.starts_with('@')))
        .collect()
}

/// The files the `%output{FILE}` and `%output{>>FILE}` of a `curl --write-out`
/// format write.
fn written_by_format(format: &str) -> Vec<Arg> {
    format
        .split("%output{")
        .skip(1)
        .filter_map(|rest| {
            let name = rest.split_once('}')?.0;
            let name = name.strip_prefix(">>").unwrap_or(name);
            (!name.is_empty() && name != "-").then(|| Arg::Known(name.to_string()))
        })
        .collect()
}
