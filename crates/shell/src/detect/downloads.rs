// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The rules about what a line downloads: `curl` and `wget` writing a file,
//! `certutil`, and the addresses they fetch.

use super::{expanded, send};
use crate::unit::{option_values, Arg};

/// The files `curl` or `wget` downloads into: `curl -o FILE` (also at the
/// end of a bundle, `-fsSLo FILE`), `curl -O` and plain `wget` (the URL's
/// last part), `wget -O FILE` (`-qO FILE`) and `-P DIR`.
pub(super) fn downloads_to(key: &str, args: &[Arg]) -> Vec<Arg> {
    // curl's `--expand-output` is `--output`, its value as it is where it runs.
    let args = &expanded(key, args);
    // curl's short options that take no value: only after these does an
    // `o` or `O` in a bundle start an option, not a value's letters.
    const CURL_FLAGS: &str = "sSLfkviI#N46ORZjlnqgGaBp";
    let (output, remote_flag, flags) = if key == "curl" {
        ('o', 'O', CURL_FLAGS)
    } else {
        ('O', '\0', "qvnNcrkpSxdFmb4")
    };
    let mut files = Vec::new();
    let mut remote = key == "wget";
    let mut prefix: Option<Arg> = None;
    let mut folder: Option<Arg> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        match text {
            "--output" | "--output-document" => {
                files.extend(iter.next().cloned());
                remote = false;
            }
            "--remote-name" | "--remote-name-all" => remote = true,
            "-P" | "--directory-prefix" => prefix = iter.next().cloned(),
            // curl saves every file it names in this folder (`-o x`, `-O`).
            "--output-dir" if key == "curl" => {
                folder = iter.next().cloned();
            }
            _ => {
                if let Some(file) = text
                    .strip_prefix("--output=")
                    .or_else(|| text.strip_prefix("--output-document="))
                {
                    files.push(Arg::Known(file.to_string()));
                    remote = false;
                } else if let Some(dir) = text.strip_prefix("--directory-prefix=") {
                    prefix = Some(Arg::Known(dir.to_string()));
                } else if let Some(dir) =
                    text.strip_prefix("--output-dir=").filter(|_| key == "curl")
                {
                    folder = Some(Arg::Known(dir.to_string()));
                } else if let Some(bundle) = text
                    .strip_prefix('-')
                    .filter(|bundle| !bundle.starts_with('-'))
                {
                    for (at, letter) in bundle.char_indices() {
                        if letter == remote_flag {
                            remote = true;
                        } else if letter == 'P' && key == "wget" {
                            let rest = &bundle[at + 1..];
                            prefix = if rest.is_empty() {
                                iter.next().cloned()
                            } else {
                                Some(Arg::Known(rest.to_string()))
                            };
                            break;
                        } else if letter == output {
                            let rest = &bundle[at + 1..];
                            if rest.is_empty() {
                                files.extend(iter.next().cloned());
                            } else {
                                files.push(Arg::Known(rest.to_string()));
                            }
                            remote = false;
                            break;
                        } else if !flags.contains(letter) {
                            break;
                        }
                    }
                }
            }
        }
    }
    if remote {
        files.extend(remote_names(key, args, prefix.as_ref()));
    }
    files.retain(|file| file.known() != Some("-"));
    match folder {
        Some(folder) => in_folder(files, &folder),
        None => files,
    }
}

/// What each address is saved as, in the folder `-P` names (`prefix`): its last
/// part, or `index.html` when it has none.
///
/// An address only known when it runs, or the addresses of a file `-i` reads,
/// are saved as names only known when it runs: the folder is written to.
fn remote_names(key: &str, args: &[Arg], prefix: Option<&Arg>) -> Vec<Arg> {
    let mut unnamed = key == "wget" && has_input_file(args);
    let mut names = Vec::new();
    for url in addresses(key, args) {
        match url {
            Some(url) => names.push(address_name(&url)),
            None => unnamed = true,
        }
    }
    let joined = |name: &str| match prefix {
        None => Arg::Known(name.to_string()),
        Some(dir) => match dir.known() {
            Some(dir) => Arg::Known(format!("{dir}/{name}")),
            None => Arg::Unknown(format!("{}/{name}", dir.text())),
        },
    };
    let mut files: Vec<Arg> = names.iter().map(|name| joined(name)).collect();
    if unnamed {
        if let Some(dir) = prefix {
            files.push(match dir.known() {
                Some(dir) => Arg::Known(format!("{dir}/")),
                None => Arg::Unknown(format!("{}/", dir.text())),
            });
        }
    }
    files
}

/// The files put below the folder curl's `--output-dir` names, but those that
/// are given from the root or the home directory.
fn in_folder(files: Vec<Arg>, folder: &Arg) -> Vec<Arg> {
    files
        .into_iter()
        .map(|file| match (folder.known(), file.known()) {
            (_, Some(name)) if name.starts_with(['/', '~']) => file,
            (Some(dir), Some(name)) => Arg::Known(format!("{dir}/{name}")),
            _ => Arg::Unknown(format!("{}/{}", folder.text(), file.text())),
        })
        .collect()
}

/// Whether `wget` is given a file of addresses (`-i`, `--input-file`).
fn has_input_file(args: &[Arg]) -> bool {
    !option_values(args, "i", &["input-file"], send::WGET_VALUES).is_empty()
}

/// The addresses `wget` (and curl's `-O`) is given: each word with a scheme,
/// each word that has none but is written as an address (a name with a dot, a
/// slash or a colon in it: wget fetches it over HTTP), and, as `None`, one
/// only known when it runs. A word that is the value of an option that takes
/// one is none.
fn addresses(key: &str, args: &[Arg]) -> Vec<Option<String>> {
    let mut found = Vec::new();
    let mut iter = args.iter();
    let mut options = true;
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // A word that starts as an option is one; any other is an
            // address, which is only known when it runs.
            let written = arg.text().trim_start_matches(['"', '\'']);
            if !written.starts_with('-') && !matches!(arg, Arg::Input | Arg::Null) {
                found.push(None);
            }
            continue;
        };
        if options && text == "--" {
            options = false;
            continue;
        }
        if options && text.starts_with('-') && text.len() > 1 {
            // The value of an option is not an address: the next word of
            // one that ends a cluster in a letter that takes one.
            if !text.starts_with("--") && key == "wget" {
                let bundle = &text[1..];
                if let Some((at, letter)) = bundle
                    .char_indices()
                    .find(|(_, letter)| send::WGET_VALUES.contains(*letter))
                {
                    if at + letter.len_utf8() == bundle.len() {
                        iter.next();
                    }
                }
            } else if text.starts_with("--") && !text.contains('=') && key == "wget" {
                let name = text.trim_start_matches('-');
                if WGET_VALUED_LONG
                    .iter()
                    .any(|long| long.starts_with(name) && !name.is_empty())
                {
                    iter.next();
                }
            }
            continue;
        }
        if text.contains("://") || (key == "wget" && text.contains(['.', '/', ':'])) {
            found.push(Some(text.to_string()));
        }
    }
    found
}

/// The long options of wget that take their value as the next word, so that
/// the value is not read as an address (any start of one that is no other's).
const WGET_VALUED_LONG: [&str; 33] = [
    "output-document",
    "output-file",
    "append-output",
    "input-file",
    "directory-prefix",
    "user",
    "password",
    "http-user",
    "http-password",
    "ftp-user",
    "ftp-password",
    "proxy-user",
    "proxy-password",
    "header",
    "post-data",
    "post-file",
    "body-data",
    "body-file",
    "method",
    "timeout",
    "dns-timeout",
    "connect-timeout",
    "read-timeout",
    "tries",
    "wait",
    "waitretry",
    "limit-rate",
    "user-agent",
    "referer",
    "execute",
    "config",
    "level",
    "cut-dirs",
];

/// The name a download of the address `url` is saved as: its last part, or
/// `index.html` when it has none.
fn address_name(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.trim_start_matches('/');
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    match path.split_once('/') {
        Some((_, path)) => path
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("index.html")
            .to_string(),
        None => "index.html".to_string(),
    }
}

/// The last part of a URL's path, the name a download given no file saves
/// to: `None` when the path ends in `/` or names no file.
pub(super) fn remote_name(url: &str) -> Option<&str> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && !name.contains(':'))
}

/// What a `certutil` line holds: its verb (the first of `-urlcache`,
/// `-decode`, `-encode`, `-decodehex` and `-encodehex`), whether `-split` is
/// given, every option's name in lower case, and its operands. A verb or an
/// option is `-`, `/` or a Unicode dash (U+2010 to U+2015, U+2212, which
/// certutil reads as `-`) and a name, in any case; every other word is an
/// operand, so an option's value only adds a file judged where it lands.
struct Certutil<'a> {
    verb: Option<String>,
    split: bool,
    options: Vec<String>,
    operands: Vec<&'a Arg>,
}

impl<'a> Certutil<'a> {
    fn read(args: &'a [Arg]) -> Self {
        let mut line = Self {
            verb: None,
            split: false,
            options: Vec::new(),
            operands: Vec::new(),
        };
        for arg in args {
            let name = arg.known().and_then(|text| {
                text.strip_prefix(|c: char| {
                    matches!(c, '-' | '/' | '\u{2010}'..='\u{2015}' | '\u{2212}')
                })
                .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()))
            });
            let Some(name) = name else {
                line.operands.push(arg);
                continue;
            };
            let name = name.to_ascii_lowercase();
            if name == "split" {
                line.split = true;
            } else if line.verb.is_none()
                && matches!(
                    name.as_str(),
                    "urlcache" | "decode" | "encode" | "decodehex" | "encodehex"
                )
            {
                line.verb = Some(name.clone());
            }
            line.options.push(name);
        }
        line
    }
}

/// The files `certutil` writes: `-urlcache` downloads its URL to each
/// operand after it, or with `-split` and none to the URL's name in the
/// folder the line is in (`-urlcache * delete` works on the cache, no file);
/// `-decode`, `-encode`, `-decodehex` and `-encodehex` write each operand
/// after the first.
pub(crate) fn certutil_writes(args: &[Arg]) -> Vec<Arg> {
    let line = Certutil::read(args);
    let Some((first, rest)) = line.operands.split_first() else {
        return Vec::new();
    };
    match line.verb.as_deref() {
        Some("urlcache") if first.known() == Some("*") => Vec::new(),
        // A URL only known when it runs saves to a name only known then.
        Some("urlcache") if rest.is_empty() && line.split => match first.known() {
            Some(url) => {
                remote_name(url).map_or_else(Vec::new, |name| vec![Arg::Known(name.to_string())])
            }
            None => vec![(*first).clone()],
        },
        Some(_) => rest.iter().map(|&arg| arg.clone()).collect(),
        None => Vec::new(),
    }
}
