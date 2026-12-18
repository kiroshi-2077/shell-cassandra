// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Which operands of each program are files it opens: the table of programs, by shell.

use super::fetchers::fetched;
use super::reaches::recursive;
use crate::detect::files::{remote, rsync_operands};
use crate::detect::{sources_and_destination, COPY_VALUED};
use crate::effect::operands as table;
use crate::powershell::Params;
use crate::unit::{has_flag, option_values, plain, Arg, Unit};
use crate::Shell;
use std::borrow::Cow;

/// Whether the program opens the contents of the files it is given, for the
/// report to look at them. The list is what the guard knows: a program named
/// here and not in the file-operation table is not reads-only, but it shows or
/// passes on what it opens.
pub(crate) fn opens(shell: Shell, key: &str) -> bool {
    match shell {
        Shell::Posix => opens_posix(key),
        Shell::PowerShell => opens_powershell(key),
        Shell::Cmd => opens_cmd(key),
    }
}

/// Whether the POSIX program `key` opens the files it is given.
fn opens_posix(key: &str) -> bool {
    matches!(
        key,
        "cat"
            | "head"
            | "tail"
            | "wc"
            | "grep"
            | "egrep"
            | "fgrep"
            | "rg"
            | "diff"
            | "sort"
            | "less"
            | "source"
            | "."
            | "dd"
            | "cp"
            | "install"
            | "rsync"
            | "openssl"
            | "tac"
            | "rev"
            | "more"
            | "most"
            | "comm"
            | "nl"
            | "fold"
            | "paste"
            | "cut"
            | "expand"
            | "unexpand"
            | "uniq"
            | "cmp"
            | "od"
            | "xxd"
            | "hexdump"
            | "hd"
            | "strings"
            | "base64"
            | "base32"
            | "basenc"
            | "bat"
            | "batcat"
            | "awk"
            | "gawk"
            | "mawk"
            | "nawk"
            | "sed"
            | "gsed"
            | "tar"
            | "gzip"
            | "gunzip"
            | "zcat"
            | "gzcat"
            | "bzip2"
            | "bunzip2"
            | "bzcat"
            | "xz"
            | "unxz"
            | "xzcat"
            | "zstd"
            | "unzstd"
            | "zstdcat"
            | "lz4"
            | "brotli"
            | "zip"
            | "gpg"
            | "gpg2"
            | "7z"
            | "7za"
            | "7zz"
            | "curl"
            | "wget"
            | "aria2c"
            | "docker"
            | "podman"
            | "nerdctl"
            | "split"
            | "csplit"
    )
}

/// Whether the PowerShell command or program `key` opens the files it is given.
fn opens_powershell(key: &str) -> bool {
    matches!(
        key,
        "get-content"
            | "cat"
            | "gc"
            | "type"
            | "select-string"
            | "sls"
            | "import-clixml"
            | "import-csv"
            | "compress-archive"
            | "copy-item"
            | "more"
            | "findstr"
            | "certutil"
            | "tar"
            | "xcopy"
            | "robocopy"
            | "curl"
            | "wget"
    )
}

/// Whether the cmd command or program `key` opens the files it is given.
fn opens_cmd(key: &str) -> bool {
    matches!(
        key,
        "type"
            | "more"
            | "sort"
            | "findstr"
            | "find"
            | "fc"
            | "comp"
            | "copy"
            | "xcopy"
            | "robocopy"
            | "certutil"
            | "tar"
            | "curl"
            | "wget"
    )
}

/// The places the program opens, as the operand table says (see [`opens`]).
pub(crate) fn opened<'u>(unit: &'u Unit, key: &str) -> Vec<Cow<'u, Arg>> {
    let args = unit.args.as_slice();
    match unit.shell {
        Shell::Posix => posix(unit, key, args),
        Shell::PowerShell => powershell(unit, key, args),
        Shell::Cmd => cmd(unit, key, args),
    }
}

pub(super) fn posix<'u>(unit: &'u Unit, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    let borrowed = |args: Vec<&'u Arg>| args.into_iter().map(Cow::Borrowed).collect();
    match key {
        // What a search shows of a file; `rg --files` lists names only.
        "rg" if has_flag(args, None, Some("files")) => Vec::new(),
        "cat" | "head" | "tail" | "wc" | "grep" | "egrep" | "fgrep" | "rg" | "diff" | "sort"
        | "less" => {
            let mut places = table::path_places(unit, key);
            // The file `sort --files0-from` reads the names of its files from.
            if key == "sort" {
                places.extend(
                    option_values(args, "", &["files0-from"], "ktST")
                        .into_iter()
                        .filter(|file| file.known() != Some("-"))
                        .map(Cow::Owned),
                );
            }
            // A search that goes down into folders and is given none is of
            // the working directory, unless a pipeline gives it its text.
            if places.is_empty() && recursive(unit, key) && !from_pipe(unit) {
                places.push(Cow::Owned(Arg::Known(".".to_string())));
            }
            places
        }
        // `source FILE` runs what the file holds.
        "source" | "." => crate::launch::sourced(args),
        "dd" => args
            .iter()
            .filter_map(|arg| arg.known()?.strip_prefix("if="))
            .map(|file| Cow::Owned(Arg::Known(file.to_string())))
            .collect(),
        // The sources of a copy are read whatever the destination is.
        "cp" | "install" => borrowed(sources_and_destination(args, &COPY_VALUED, unit.shell).0),
        "rsync" => {
            let operands = rsync_operands(args);
            match operands.split_last() {
                Some((_, sources)) if !sources.is_empty() => {
                    borrowed(sources.iter().copied().filter(|arg| !remote(arg)).collect())
                }
                _ => Vec::new(),
            }
        }
        "openssl" => table::openssl_paths(args),
        "curl" | "wget" => fetched(unit.shell, key, args),
        // `docker cp FILE CONTAINER:PATH` reads the file to put in the
        // container.
        "docker" | "podman" | "nerdctl" => crate::detect::elsewhere::container_copy(key, args)
            .0
            .into_iter()
            .map(Cow::Owned)
            .collect(),
        // aria2c reads the files it takes options and addresses from
        // (`-i`, `--conf-path`), its cookies, `netrc`, keys and certificates.
        "aria2c" => crate::detect::transfers::aria2c_read_files(args)
            .into_iter()
            .map(Cow::Owned)
            .collect(),
        // `split` and `csplit` read the file they cut into pieces.
        "split" | "csplit" => crate::launch::split_input(key, args)
            .map(Cow::Owned)
            .into_iter()
            .collect(),
        // The files a script reads with `r` and `R`, besides the ones it is
        // given to edit.
        "sed" | "gsed" => {
            let mut places = table::extra_paths(unit, key).unwrap_or_default();
            places.extend(crate::sed::read(args).reads.into_iter().map(Cow::Owned));
            places
        }
        _ => table::extra_paths(unit, key).unwrap_or_default(),
    }
}

pub(super) fn powershell<'u>(unit: &'u Unit, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    if matches!(key, "curl" | "wget") {
        return fetched(unit.shell, key, args);
    }
    if key == "copy-item" {
        let params = Params::read(args);
        let mut operands = params.values(&["path", "literalpath"]);
        operands.extend(params.positional.iter().copied());
        // `-Path` is position 0 and `-Destination` position 1, so with no
        // `-Destination` the last operand is the destination.
        if params.values(&["destination"]).is_empty() && operands.len() > 1 {
            operands.pop();
        }
        if operands.is_empty() && from_pipe(unit) {
            return vec![Cow::Owned(Arg::Input)];
        }
        return operands.into_iter().map(Cow::Borrowed).collect();
    }
    let places = table::path_places(unit, key);
    // A cmdlet given no path of its own opens what the pipeline hands it.
    if places.is_empty() && table::binds_pipeline(key) && from_pipe(unit) {
        return vec![Cow::Owned(Arg::Input)];
    }
    places
}

fn cmd<'u>(unit: &'u Unit, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    match key {
        // `curl.exe` and `wget.exe` are the programs themselves.
        "curl" | "wget" => fetched(unit.shell, key, args),
        // `copy a+b dest`, and `copy a dest`: every operand but the last is
        // read; one alone is copied to the working directory.
        "copy" | "xcopy" => {
            let operands = split_operands(&plain(args));
            let sources = match operands.split_last() {
                Some((_, sources)) if !sources.is_empty() => sources,
                _ => operands.as_slice(),
            };
            sources.to_vec()
        }
        // The folder it copies from comes first.
        "robocopy" => plain(args).into_iter().take(1).map(Cow::Borrowed).collect(),
        // What `find` searches for comes first.
        "find" => args
            .iter()
            .skip_while(|arg| arg.known().is_some_and(|t| t.starts_with('/')))
            .skip(1)
            .map(Cow::Borrowed)
            .collect(),
        // A hash shows nothing of what it hashes.
        "certutil"
            if args.iter().filter_map(Arg::known).any(|text| {
                matches!(
                    text.to_ascii_lowercase().as_str(),
                    "-hashfile" | "/hashfile"
                )
            }) =>
        {
            Vec::new()
        }
        // `findstr` takes switches of its own, which the table reads.
        "findstr" => table::path_places(unit, key),
        // Any other word may be a path: `type /dev/sda` is not a switch, and a
        // switch (`/s`) is no place a secret is at.
        _ => args.iter().map(Cow::Borrowed).collect(),
    }
}

/// The path a `file:` URL names, for a program that opens it:
/// `file:///etc/shadow`, `file://localhost/etc/shadow` and `file:/etc/shadow`
/// are `/etc/shadow`. A word may be the URL or hold it after an `=`
/// (`--url=file://...`). `$HOME` in it is already `~` (`file://$HOME/.ssh/x`),
/// which is the home directory as in a plain path. In PowerShell and cmd a
/// drive stands after the slashes (`file:///C:/Users/me`), and the path is
/// the drive's (`C:/Users/me`).
pub(super) fn file_url(text: &str, shell: Shell) -> Option<String> {
    let value = text.split_once('=').map(|(_, value)| value);
    [Some(text), value].into_iter().flatten().find_map(|url| {
        let rest = url
            .get(..5)
            .filter(|scheme| scheme.eq_ignore_ascii_case("file:"))
            .map(|_| &url[5..])?;
        let rest = rest.strip_prefix("//").unwrap_or(rest);
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        let drive = match path.as_bytes() {
            [b'/', letter, b':', ..] => letter.is_ascii_alphabetic(),
            _ => false,
        };
        if drive && shell != Shell::Posix {
            return Some(path[1..].to_string());
        }
        path.starts_with(['/', '~']).then(|| path.to_string())
    })
}

/// cmd's `copy` ends an operand at `,`, `;` and `=`, and joins files with `+`.
fn split_operands<'a>(args: &[&'a Arg]) -> Vec<Cow<'a, Arg>> {
    args.iter()
        .flat_map(|arg| match arg {
            // A word cmd does not split is the argument itself.
            Arg::Known(text) if !text.is_empty() && !text.contains([',', ';', '=', '+']) => {
                vec![Cow::Borrowed(*arg)]
            }
            Arg::Known(text) => text
                .split([',', ';', '=', '+'])
                .filter(|part| !part.is_empty())
                .map(|part| Cow::Owned(Arg::Known(part.to_string())))
                .collect::<Vec<_>>(),
            other => vec![Cow::Borrowed(*other)],
        })
        .collect()
}

/// Whether a PowerShell cmdlet given no path works on its pipeline input.
fn from_pipe(unit: &Unit) -> bool {
    unit.stage.is_some_and(|stage| stage.index > 0)
}
