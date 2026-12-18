// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The files `curl` and `wget` read: the operands, the options that name a file and the
//! variables they read from one.

use super::programs::file_url;
use crate::unit::{option_values, Arg};
use crate::Shell;
use std::borrow::Cow;

/// The files `curl` and `wget` read, in every shell: `curl file:///etc/shadow`
/// reads the file it names, `-K` the file it takes its options from, `-b` the
/// file it takes cookies from and `--netrc-file` the logins it sends; wget
/// reads its options from `--config`, the addresses it fetches from `-i`
/// (`--input-file`), and the cookies, key and certificate it is given.
pub(super) fn fetched<'u>(shell: Shell, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    let urls = args
        .iter()
        .filter(|_| key == "curl")
        .filter_map(|arg| file_url(arg.known()?, shell))
        .map(Arg::Known);
    urls.chain(config_files(key, args))
        .chain(credential_files(key, args))
        .map(Cow::Owned)
        .collect()
}

/// The files `curl` and `wget` take their options or addresses from:
/// curl's `-K` (`--config`) and the files of its `--variable name@file`,
/// wget's `--config` and `-i` (`--input-file`), as a word of their own,
/// after `=`, attached or at the end of a cluster of flags (`-sK f`,
/// `-qi f`); `-` is the input.
pub(crate) fn config_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let mut files = option_files(key, args);
    if key == "curl" {
        files.extend(curl_variable_files(args));
    } else {
        let args = &crate::detect::transfers::expanded(key, args);
        files.extend(option_values(
            args,
            "i",
            &["input-file"],
            crate::detect::send::WGET_VALUES,
        ));
    }
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The long options of wget (and of wget2) that name a file of cookies, a
/// private key or a certificate it presents, as aria2c's do. The type of a key
/// or a certificate (`--private-key-type`) is no file, and the authorities it
/// trusts are no secret.
const WGET_CREDENTIALS: [&str; 3] = ["load-cookies", "private-key", "certificate"];

/// The files `curl` and `wget` read cookies, saved logins, a key or a
/// certificate from: curl's `-b` (`--cookie`), a file only when its value has
/// no `=` (with one it is the cookies themselves), and `--netrc-file`, the
/// file of logins it sends to the host that matches the address; wget's
/// `--load-cookies`, `--private-key` and `--certificate`. Each value is read as
/// the option's is: after `=`, attached, or at the end of a cluster of flags.
pub(crate) fn credential_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let args = &crate::detect::transfers::expanded(key, args);
    if key == "curl" {
        let mut files = option_values(args, "b", &["cookie"], crate::detect::send::CURL_VALUES);
        files.retain(|value| value.known().is_none_or(|text| !text.contains('=')));
        files.extend(option_values(
            args,
            "",
            &["netrc-file"],
            crate::detect::send::CURL_VALUES,
        ));
        files
    } else {
        option_values(
            args,
            "",
            &WGET_CREDENTIALS,
            crate::detect::send::WGET_VALUES,
        )
    }
}

/// The files `curl` and `wget` take options from that the line does not
/// show: curl's `-K` (`--config`), wget's `--config`.
pub(crate) fn option_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let mut files = if key == "curl" {
        // curl's `--expand-config` is `--config`, its value as it is where it
        // runs.
        let args = &crate::detect::transfers::expanded(key, args);
        option_values(args, "K", &["config"], crate::detect::send::CURL_VALUES)
    } else {
        // wget's `--conf` is `--config`, and a value attached to its option
        // is read as a word of its own.
        let args = &crate::detect::transfers::expanded(key, args);
        option_values(args, "", &["config"], crate::detect::send::WGET_VALUES)
    };
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The files curl's `--variable name@file` reads into a variable, `-` the
/// input. A value (`name=text`) with an `@` in its text is no file. The value
/// of a `--variable` or `--expand-variable` that is only known when it runs
/// (`"$X"`, `k@"$F"`, or one that holds `{{`, which is expanded where the
/// line runs) is read as it is written: a name that holds an expansion may be
/// any `name@file`, so any file, and a file that holds one is a file only
/// known when it runs.
pub(crate) fn curl_variable_files(args: &[Arg]) -> Vec<Arg> {
    let args = &crate::detect::transfers::expanded("curl", args);
    option_values(args, "", &["variable"], crate::detect::send::CURL_VALUES)
        .into_iter()
        .filter_map(|value| match &value {
            Arg::Unknown(_) | Arg::Template { .. } => {
                let (text, template) = match &value {
                    Arg::Template { text, .. } => (text.as_str(), true),
                    other => {
                        let text = other.text();
                        let text = text
                            .strip_prefix('"')
                            .and_then(|inner| inner.strip_suffix('"'))
                            .filter(|inner| !inner.contains('"'))
                            .unwrap_or(text);
                        (text, false)
                    }
                };
                // A file that holds a variable the guard cannot name is the
                // template it is, its target the word as written.
                match (expanded_variable_file(text, template)?, &value) {
                    (Arg::Unknown(file), Arg::Template { source, .. }) => {
                        let written = crate::effect::operands::as_written(&file, text, source);
                        Some(Arg::Template {
                            text: file,
                            source: written.into(),
                            runs: false,
                        })
                    }
                    (file, _) => Some(file),
                }
            }
            _ => {
                let text = value.known()?;
                let (name, file) = text.split_once('@')?;
                // A name of its own before the `@`: `%NAME` imports one, and
                // `name=text` sets one.
                (!name.contains('=') && !file.is_empty()).then(|| Arg::Known(file.to_string()))
            }
        })
        .collect()
}

/// The file a `--variable` value only known when it runs reads, as it is
/// written: any file when the name before the first `=` or `@` holds an
/// expansion (what it expands to may be `name@file`), else the part after an
/// `@`, which holds one or is written out (`k@build.log`, when the value is
/// a `template` the guard read: any other is not known past its text).
/// `%NAME` imports a variable of the environment.
fn expanded_variable_file(text: &str, template: bool) -> Option<Arg> {
    if text.starts_with('%') {
        return None;
    }
    let separator = text.find(['@', '=']);
    let name = &text[..separator.unwrap_or(text.len())];
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Some(Arg::Unknown(text.to_string()));
    }
    let file = text[separator?..].strip_prefix('@')?;
    if file.is_empty() {
        return None;
    }
    Some(
        if !template || file.contains(['$', '`', '%', '!', '(', '"', '\'', '{']) {
            Arg::Unknown(file.to_string())
        } else {
            Arg::Known(file.to_string())
        },
    )
}
