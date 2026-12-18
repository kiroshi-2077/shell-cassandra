//! The long options of the GNU programs whose options the guard reads, as
//! `getopt_long` takes them: by their whole name, or by any start of it that
//! no other long option of the program starts with. The reading of a program's
//! options knows each by its name, so a line that writes the start of the name
//! of an option that names a file the program writes, reads, runs or takes its
//! words from is read as the line that writes the whole name. Only those
//! options are rewritten: the other starts of names are read where they were,
//! some of them (`tar`'s and `grep`'s) with the reading of a name the guard
//! does not know, which is the riskier one.

use std::borrow::Cow;

use crate::detect::curl_long_names;
use crate::unit::{long_named, written_option, Arg};

/// The long options of GNU `cp`.
const CP: &[&str] = &[
    "archive",
    "attributes-only",
    "backup",
    "context",
    "copy-contents",
    "debug",
    "dereference",
    "force",
    "help",
    "interactive",
    "keep-directory-symlink",
    "link",
    "no-clobber",
    "no-dereference",
    "no-preserve",
    "no-target-directory",
    "one-file-system",
    "parents",
    "preserve",
    "recursive",
    "reflink",
    "remove-destination",
    "sparse",
    "strip-trailing-slashes",
    "suffix",
    "symbolic-link",
    "target-directory",
    "update",
    "verbose",
    "version",
];

/// The long options of GNU `mv`.
const MV: &[&str] = &[
    "backup",
    "context",
    "debug",
    "exchange",
    "force",
    "help",
    "interactive",
    "no-clobber",
    "no-copy",
    "no-target-directory",
    "strip-trailing-slashes",
    "suffix",
    "target-directory",
    "update",
    "verbose",
    "version",
];

/// The long options of GNU `ln`.
const LN: &[&str] = &[
    "backup",
    "directory",
    "force",
    "help",
    "interactive",
    "logical",
    "no-dereference",
    "no-target-directory",
    "physical",
    "relative",
    "suffix",
    "symbolic",
    "target-directory",
    "verbose",
    "version",
];

/// The long options of GNU `install`.
const INSTALL: &[&str] = &[
    "backup",
    "compare",
    "context",
    "debug",
    "directory",
    "group",
    "help",
    "mode",
    "no-target-directory",
    "owner",
    "preserve-context",
    "preserve-timestamps",
    "strip",
    "strip-program",
    "suffix",
    "target-directory",
    "unprivileged",
    "verbose",
    "version",
];

/// The long options of GNU `sed`.
const SED: &[&str] = &[
    "binary",
    "debug",
    "expression",
    "file",
    "follow-symlinks",
    "help",
    "in-place",
    "line-length",
    "null-data",
    "posix",
    "quiet",
    "regexp-extended",
    "sandbox",
    "separate",
    "silent",
    "unbuffered",
    "version",
    "zero-terminated",
];

/// The long options of GNU `grep`.
const GREP: &[&str] = &[
    "after-context",
    "basic-regexp",
    "before-context",
    "binary",
    "binary-files",
    "byte-offset",
    "color",
    "colour",
    "context",
    "count",
    "dereference-recursive",
    "devices",
    "directories",
    "exclude",
    "exclude-dir",
    "exclude-from",
    "extended-regexp",
    "file",
    "files-with-matches",
    "files-without-match",
    "fixed-strings",
    "group-separator",
    "help",
    "ignore-case",
    "include",
    "initial-tab",
    "invert-match",
    "label",
    "line-buffered",
    "line-number",
    "line-regexp",
    "max-count",
    "no-filename",
    "no-group-separator",
    "no-ignore-case",
    "no-messages",
    "null",
    "null-data",
    "only-matching",
    "perl-regexp",
    "quiet",
    "recursive",
    "regexp",
    "silent",
    "text",
    "unix-byte-offsets",
    "version",
    "with-filename",
    "word-regexp",
];

/// The long options of GNU `sort`.
const SORT: &[&str] = &[
    "batch-size",
    "buffer-size",
    "check",
    "check-silent",
    "compress-program",
    "debug",
    "dictionary-order",
    "field-separator",
    "files0-from",
    "general-numeric-sort",
    "help",
    "human-numeric-sort",
    "ignore-case",
    "ignore-leading-blanks",
    "ignore-nonprinting",
    "key",
    "merge",
    "month-sort",
    "numeric-sort",
    "output",
    "parallel",
    "random-sort",
    "random-source",
    "reverse",
    "sort",
    "stable",
    "temporary-directory",
    "unique",
    "version",
    "version-sort",
    "zero-terminated",
];

/// The long options of GNU `diff`.
const DIFF: &[&str] = &[
    "binary",
    "brief",
    "changed-group-format",
    "color",
    "context",
    "ed",
    "exclude",
    "exclude-from",
    "expand-tabs",
    "forward-ed",
    "from-file",
    "help",
    "horizon-lines",
    "ifdef",
    "ignore-all-space",
    "ignore-blank-lines",
    "ignore-case",
    "ignore-file-name-case",
    "ignore-matching-lines",
    "ignore-space-change",
    "ignore-tab-expansion",
    "ignore-trailing-space",
    "initial-tab",
    "label",
    "left-column",
    "line-format",
    "minimal",
    "new-file",
    "new-group-format",
    "new-line-format",
    "no-dereference",
    "no-ignore-file-name-case",
    "normal",
    "paginate",
    "rcs",
    "recursive",
    "report-identical-files",
    "show-c-function",
    "show-function-line",
    "side-by-side",
    "speed-large-files",
    "starting-file",
    "strip-trailing-cr",
    "suppress-blank-empty",
    "suppress-common-lines",
    "tabsize",
    "text",
    "to-file",
    "unchanged-group-format",
    "unchanged-line-format",
    "unidirectional-new-file",
    "unified",
    "version",
    "width",
];

/// The long options of GNU `tar`.
const TAR: &[&str] = &[
    "absolute-names",
    "acls",
    "add-file",
    "after-date",
    "anchored",
    "append",
    "atime-preserve",
    "auto-compress",
    "backup",
    "block-compress",
    "block-number",
    "blocking-factor",
    "bzip2",
    "catenate",
    "checkpoint",
    "checkpoint-action",
    "check-device",
    "clamp-mtime",
    "compare",
    "compress",
    "concatenate",
    "confirmation",
    "create",
    "delay-directory-restore",
    "delete",
    "dereference",
    "diff",
    "directory",
    "exclude",
    "exclude-backups",
    "exclude-caches",
    "exclude-caches-all",
    "exclude-caches-under",
    "exclude-from",
    "exclude-ignore",
    "exclude-ignore-recursive",
    "exclude-tag",
    "exclude-tag-all",
    "exclude-tag-under",
    "exclude-vcs",
    "exclude-vcs-ignores",
    "extract",
    "file",
    "files-from",
    "force-local",
    "format",
    "full-time",
    "get",
    "group",
    "group-map",
    "gunzip",
    "gzip",
    "hard-dereference",
    "help",
    "hole-detection",
    "ignore-case",
    "ignore-command-error",
    "ignore-failed-read",
    "ignore-zeros",
    "incremental",
    "index-file",
    "info-script",
    "interactive",
    "keep-directory-symlink",
    "keep-newer-files",
    "keep-old-files",
    "label",
    "level",
    "list",
    "listed-incremental",
    "lzip",
    "lzma",
    "lzop",
    "mode",
    "mtime",
    "multi-volume",
    "new-volume-script",
    "newer",
    "newer-mtime",
    "no-acls",
    "no-anchored",
    "no-auto-compress",
    "no-check-device",
    "no-delay-directory-restore",
    "no-ignore-case",
    "no-ignore-command-error",
    "no-null",
    "no-overwrite-dir",
    "no-quote-chars",
    "no-recursion",
    "no-same-owner",
    "no-same-permissions",
    "no-seek",
    "no-selinux",
    "no-unquote",
    "no-verbatim-files-from",
    "no-wildcards",
    "no-wildcards-match-slash",
    "no-xattrs",
    "null",
    "numeric-owner",
    "occurrence",
    "old-archive",
    "one-file-system",
    "one-top-level",
    "overwrite",
    "overwrite-dir",
    "owner",
    "owner-map",
    "pax-option",
    "portability",
    "posix",
    "preserve",
    "preserve-order",
    "preserve-permissions",
    "quote-chars",
    "quoting-style",
    "read-full-records",
    "record-size",
    "recursion",
    "recursive-unlink",
    "remove-files",
    "restrict",
    "rmt-command",
    "rsh-command",
    "same-order",
    "same-owner",
    "same-permissions",
    "seek",
    "selinux",
    "show-defaults",
    "show-omitted-dirs",
    "show-snapshot-field-ranges",
    "show-stored-names",
    "show-transformed-names",
    "skip-old-files",
    "sort",
    "sparse",
    "sparse-version",
    "starting-file",
    "strip-components",
    "suffix",
    "tape-length",
    "test-label",
    "to-command",
    "to-stdout",
    "totals",
    "touch",
    "transform",
    "ungzip",
    "uncompress",
    "unlink-first",
    "unquote",
    "update",
    "use-compress-program",
    "utc",
    "verbatim-files-from",
    "verbose",
    "verify",
    "version",
    "volno-file",
    "warning",
    "wildcards",
    "wildcards-match-slash",
    "xattrs",
    "xattrs-exclude",
    "xattrs-include",
    "xform",
    "xz",
    "zstd",
];

/// The long options of curl whose value names a file it reads, sends or takes
/// its options from, or the folder it saves in, and the option that makes it
/// save every address by its name (`--remote-name-all`), that the guard reads
/// by their whole names only. The files it writes besides are read by their
/// starts elsewhere.
const CURL_FILES: &[&str] = &[
    "config",
    "data",
    "data-ascii",
    "data-binary",
    "data-urlencode",
    "form",
    "header",
    "json",
    "netrc-file",
    "output-dir",
    "remote-name-all",
    "upload-file",
    "variable",
];

/// The long options the guard knows of the program `key`, when it reads them
/// as `getopt_long` does, and those of them it reads by their whole name
/// only: the one that names the folder a copy lands in, `sed`'s script and
/// option to edit in place, the patterns and files of patterns of `grep`, the
/// files `diff` and `tar` take their words from, and the files curl reads,
/// sends and takes its options from, and the folder it saves in.
fn table(key: &str) -> Option<(Cow<'static, [&'static str]>, &'static [&'static str])> {
    let (all, rewritten): (&'static [&'static str], &'static [&'static str]) = match key {
        "cp" => (CP, &["target-directory"]),
        "mv" => (MV, &["target-directory"]),
        "ln" => (LN, &["target-directory"]),
        "install" => (INSTALL, &["target-directory", "strip-program"]),
        "sort" => (SORT, &["output", "files0-from"]),
        "sed" | "gsed" => (SED, &["expression", "file", "in-place"]),
        "grep" | "egrep" | "fgrep" => (GREP, &["exclude-from", "file", "regexp"]),
        "diff" => (DIFF, &["exclude-from", "from-file", "to-file"]),
        "tar" | "gtar" => (TAR, &["exclude-from", "files-from"]),
        // curl's: the files it reads and sends, takes its options from, and the
        // folder it saves in.
        "curl" => return Some((Cow::Owned(curl_long_names()), CURL_FILES)),
        _ => return None,
    };
    Some((Cow::Borrowed(all), rewritten))
}

/// The arguments of `key` with each long option written as the start of the
/// name of one the program has (`--target=DIR`), read by its whole name
/// (`--target-directory=DIR`), as `getopt_long` reads it: exactly, or by the
/// one it is the start of. `None` when no word changes, and for a program the
/// guard does not read this way. Options end at `--`.
pub(crate) fn whole(key: &str, args: &[Arg]) -> Option<Vec<Arg>> {
    let (all, rewritten) = table(key)?;
    let mut changed = false;
    let mut ended = false;
    let read: Vec<Arg> = args
        .iter()
        .map(|arg| {
            if ended {
                return arg.clone();
            }
            // A template keeps its own text and source; a word only known
            // when it runs is an option as it is written.
            if let Arg::Template { text, source, runs } = arg {
                if text == "--" {
                    return arg.clone();
                }
                let Some((name, value)) = option_parts(text) else {
                    return arg.clone();
                };
                let Some(full) = rewritten_name(name, &all, rewritten) else {
                    return arg.clone();
                };
                changed = true;
                let text = match value {
                    Some(value) => format!("--{full}={value}"),
                    None => format!("--{full}"),
                };
                // A name the source writes some other way (an escape) cannot
                // be lengthened there: the word is then written anew, the
                // whole name and the value as the source spells it
                // (`--upload-\f=$X/a` is `--upload-file=$X/a`), or, where the
                // value cannot be told apart in the source, read by its text.
                let source = lengthened_source(source, name, &full[name.len()..]).or_else(|| {
                    let value = value?;
                    let written = crate::effect::operands::as_written(value, &text, source);
                    (written != source.as_ref()).then(|| format!("--{full}={written}"))
                });
                return match source {
                    Some(source) => Arg::Template {
                        text,
                        source: source.into(),
                        runs: *runs,
                    },
                    None => Arg::Unknown(text),
                };
            }
            let Some(text) = arg.known().or_else(|| written_option(arg)) else {
                return arg.clone();
            };
            if text == "--" {
                ended = true;
                return arg.clone();
            }
            let Some((name, value)) = option_parts(text) else {
                return arg.clone();
            };
            match rewritten_name(name, &all, rewritten) {
                Some(full) => {
                    changed = true;
                    let text = match value {
                        Some(value) => format!("--{full}={value}"),
                        None => format!("--{full}"),
                    };
                    if arg.known().is_some() {
                        Arg::Known(text)
                    } else {
                        Arg::Unknown(text)
                    }
                }
                None => arg.clone(),
            }
        })
        .collect();
    changed.then_some(read)
}

/// The name of the long option `text` writes, without its `--`, and the value
/// after its `=`, if any. `None` for a word that is no long option.
fn option_parts(text: &str) -> Option<(&str, Option<&str>)> {
    let rest = text.strip_prefix("--")?;
    Some(
        rest.split_once('=')
            .map_or((rest, None), |(name, value)| (name, Some(value))),
    )
}

/// The whole name of the option `name` starts, when it is not already whole
/// and the guard reads that option by its whole name.
fn rewritten_name(name: &str, all: &[&'static str], rewritten: &[&str]) -> Option<&'static str> {
    long_named(name, all).filter(|full| *full != name && rewritten.contains(full))
}

/// The source of a template whose option name `name` is written as a start of
/// a longer one, with the rest of the name, `missing`, put in where the name
/// ends: quotes may stand between its characters and after it
/// (`--t"=$X/.ssh"`). `None` when the source writes the name some other way
/// (an escape).
fn lengthened_source(source: &str, name: &str, missing: &str) -> Option<String> {
    let mut wanted = "--".chars().chain(name.chars());
    let mut next = wanted.next();
    let mut end = 0;
    for (at, c) in source.char_indices() {
        let Some(want) = next else { break };
        if c == want {
            end = at + c.len_utf8();
            next = wanted.next();
        } else if !matches!(c, '"' | '\'') {
            return None;
        }
    }
    if next.is_some() {
        return None;
    }
    let (head, tail) = source.split_at(end);
    Some(format!("{head}{missing}{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(words: &[&str]) -> Vec<Arg> {
        words
            .iter()
            .map(|word| Arg::Known((*word).to_string()))
            .collect()
    }

    #[test]
    fn a_start_of_one_option_is_the_option() {
        let args = known(&["--target=/x", "a", "b"]);
        let read = whole("cp", &args).unwrap_or_default();
        assert_eq!(read, known(&["--target-directory=/x", "a", "b"]));
    }

    #[test]
    fn only_the_options_the_guard_reads_by_name_are_rewritten() {
        // `--mod` of `tar` starts `--mode`, which the guard reads as it reads
        // a name it does not know.
        assert!(whole("tar", &known(&["--mod", "-C", "/etc"])).is_none());
        assert!(whole("grep", &known(&["--recurs", "x"])).is_none());
        assert!(whole("cp", &known(&["--no-t", "x", "y"])).is_none());
    }

    #[test]
    fn a_start_of_two_options_is_neither_and_a_whole_name_is_itself() {
        // `--s` of `sed` starts three options.
        assert!(whole("sed", &known(&["--s", "--expression=p"])).is_none());
        assert!(whole("cp", &known(&["--target-directory=/x"])).is_none());
        assert!(whole("cp", &known(&["--force", "x"])).is_none());
    }

    #[test]
    fn a_start_of_one_option_of_curl_is_the_option() {
        let read = whole("curl", &known(&["--conf=x", "--data-bin", "@y"])).unwrap_or_default();
        assert_eq!(read, known(&["--config=x", "--data-binary", "@y"]));
        let read = whole("curl", &[Arg::Unknown("--upload-f=$F".to_string())]);
        assert_eq!(
            read,
            Some(vec![Arg::Unknown("--upload-file=$F".to_string())])
        );
        // Two options, and an option that reads no file.
        assert!(whole("curl", &known(&["--con", "--data-", "--form-s"])).is_none());
    }

    #[test]
    fn options_end_at_two_dashes_and_other_programs_are_left_alone() {
        assert!(whole("cp", &known(&["--", "--target=/x"])).is_none());
        assert!(whole("ls", &known(&["--target=/x"])).is_none());
        // A value only known when it runs is a part of the option's word.
        let read = whole("cp", &[Arg::Unknown("--target=$D".to_string())]);
        assert_eq!(
            read,
            Some(vec![Arg::Unknown("--target-directory=$D".to_string())])
        );
        assert!(whole("cp", &[Arg::Unknown("$D".to_string())]).is_none());
    }

    #[test]
    fn a_whole_name_that_starts_a_longer_one_is_its_own() {
        // `--file` of `tar` starts `--files-from`.
        assert!(whole("tar", &known(&["--file=x"])).is_none());
        let read = whole("tar", &known(&["--files-f=x"])).unwrap_or_default();
        assert_eq!(read, known(&["--files-from=x"]));
    }

    #[test]
    fn a_template_stays_a_template() {
        let template = |text: &str, source: &str| Arg::Template {
            text: text.to_string(),
            source: source.into(),
            runs: false,
        };
        let read = whole("curl", &[template("--upload-f=$X/a", "--upload-f=$X/a")]);
        assert_eq!(
            read,
            Some(vec![template("--upload-file=$X/a", "--upload-file=$X/a")])
        );
        // Quotes around the word, and inside it after the name.
        let read = whole("curl", &[template("--upload-f=$X", "\"--upload-f=$X\"")]);
        assert_eq!(
            read,
            Some(vec![template("--upload-file=$X", "\"--upload-file=$X\"")])
        );
        let read = whole("cp", &[template("--t=$X/a", "--t\"=$X/a\"")]);
        assert_eq!(
            read,
            Some(vec![template(
                "--target-directory=$X/a",
                "--target-directory\"=$X/a\""
            )])
        );
        // A name the source writes with an escape is written anew, its
        // value as the source spells it.
        let read = whole("cp", &[template("--t=$__v/a", "--\\t=$X/a")]);
        assert_eq!(
            read,
            Some(vec![template(
                "--target-directory=$__v/a",
                "--target-directory=$X/a"
            )])
        );
        // A whole name, a start of two and an option not read by name stay.
        let whole_name = template("--target-directory=$X", "--target-directory=$X");
        assert!(whole("cp", &[whole_name]).is_none());
        assert!(whole("sed", &[template("--s=$X", "--s=$X")]).is_none());
        assert!(whole("cp", &[template("--no-t=$X", "--no-t=$X")]).is_none());
    }
}
