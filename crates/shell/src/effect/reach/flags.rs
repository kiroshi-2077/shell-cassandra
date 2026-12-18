//! The flags of the programs that list or search a folder, as tables, and
//! which of them go below it.

use crate::effect::operands::shape;
use crate::unit::Arg;

/// The flags of one walker that are known not to make it open what it finds
/// through symbolic links, for [`follows_links`]. Everything else is not on
/// the list.
pub(super) struct Flags {
    /// Short flags that take no value, in a bundle (`-rn`).
    pub(super) short: &'static str,
    /// Short flags that take a value, attached or in the next word: the rest
    /// of the bundle is that value.
    pub(super) valued: &'static str,
    /// Long flags that take no value, spelled out (an abbreviation is not on
    /// the list: programs read it, so it could be any flag).
    pub(super) long: &'static [&'static str],
    /// Long flags that take a value (`--glob=x` or `--glob x`).
    pub(super) long_valued: &'static [&'static str],
    /// Words with a single dash, for the programs that spell their flags so
    /// (`find -name`). Empty for the rest, whose single dash is a bundle.
    pub(super) words: &'static [&'static str],
}

pub(super) const LS: Flags = Flags {
    short: "aAlhFpdRrtSucUfgGinosCxmqbBk1",
    valued: "ITw",
    long: &[
        "all",
        "almost-all",
        "human-readable",
        "recursive",
        "reverse",
        "classify",
        "directory",
        "inode",
        "numeric-uid-gid",
        "size",
        "group-directories-first",
        "literal",
        "hide-control-chars",
        "si",
        "no-group",
        "author",
        "escape",
    ],
    long_valued: &[
        "color",
        "sort",
        "time",
        "format",
        "time-style",
        "hide",
        "ignore",
        "block-size",
        "width",
        "tabsize",
        "indicator-style",
        "quoting-style",
    ],
    words: &[],
};

pub(super) const DU: Flags = Flags {
    short: "ahkmscxbSP0",
    valued: "dBt",
    long: &[
        "all",
        "human-readable",
        "summarize",
        "total",
        "one-file-system",
        "apparent-size",
        "bytes",
        "separate-dirs",
        "count-links",
        "si",
        "no-dereference",
        "null",
        "inodes",
    ],
    long_valued: &[
        "max-depth",
        "block-size",
        "threshold",
        "exclude",
        "time",
        "time-style",
    ],
    words: &[],
};

pub(super) const GREP: Flags = Flags {
    short: "abcEFGhHiIlLnoOpPqrsTUvVwxyzZ",
    valued: "efmABCDd",
    long: &[
        "recursive",
        "ignore-case",
        "no-ignore-case",
        "line-number",
        "count",
        "files-with-matches",
        "files-without-match",
        "no-messages",
        "quiet",
        "silent",
        "invert-match",
        "word-regexp",
        "line-regexp",
        "only-matching",
        "no-filename",
        "with-filename",
        "extended-regexp",
        "fixed-strings",
        "perl-regexp",
        "basic-regexp",
        "text",
        "null",
        "null-data",
        "initial-tab",
        "no-group-separator",
        "byte-offset",
        "unix-byte-offsets",
    ],
    long_valued: &[
        "regexp",
        "file",
        "max-count",
        "after-context",
        "before-context",
        "context",
        "include",
        "exclude",
        "exclude-dir",
        "exclude-from",
        "color",
        "colour",
        "binary-files",
        "devices",
        "directories",
        "label",
        "group-separator",
    ],
    words: &[],
};

pub(super) const RG: Flags = Flags {
    short: "nNiIsSuUvwxlcqoHhzaFP.",
    valued: "ABCefgjmMrtTE",
    long: &[
        "ignore-case",
        "case-sensitive",
        "smart-case",
        "line-number",
        "no-line-number",
        "with-filename",
        "no-filename",
        "files-with-matches",
        "files-without-match",
        "count",
        "count-matches",
        "only-matching",
        "quiet",
        "invert-match",
        "word-regexp",
        "line-regexp",
        "fixed-strings",
        "hidden",
        "no-heading",
        "heading",
        "no-ignore",
        "no-ignore-vcs",
        "unrestricted",
        "multiline",
        "text",
        "binary",
        "pcre2",
        "json",
        "stats",
        "files",
        "vimgrep",
        "column",
        "null",
        "trim",
        "no-messages",
        "no-config",
        "pretty",
    ],
    long_valued: &[
        "regexp",
        "file",
        "glob",
        "iglob",
        "type",
        "type-not",
        "max-count",
        "after-context",
        "before-context",
        "context",
        "max-depth",
        "threads",
        "replace",
        "color",
        "colors",
        "sort",
        "sortr",
        "max-columns",
        "encoding",
        "max-filesize",
    ],
    words: &[],
};

pub(super) const FD: Flags = Flags {
    short: "HIsiaFpg0",
    valued: "etEdSj",
    long: &[
        "hidden",
        "no-ignore",
        "no-ignore-vcs",
        "case-sensitive",
        "ignore-case",
        "glob",
        "fixed-strings",
        "absolute-path",
        "full-path",
        "print0",
    ],
    long_valued: &[
        "extension",
        "type",
        "exclude",
        "max-depth",
        "min-depth",
        "size",
        "color",
        "threads",
        "changed-within",
        "changed-before",
    ],
    words: &[],
};

pub(super) const FIND: Flags = Flags {
    short: "",
    valued: "",
    long: &[],
    long_valued: &[],
    words: &[
        "-H",
        "-P",
        "-name",
        "-iname",
        "-path",
        "-ipath",
        "-wholename",
        "-iwholename",
        "-regex",
        "-iregex",
        "-regextype",
        "-type",
        "-size",
        "-mtime",
        "-atime",
        "-ctime",
        "-mmin",
        "-amin",
        "-cmin",
        "-newer",
        "-empty",
        "-perm",
        "-user",
        "-group",
        "-uid",
        "-gid",
        "-nouser",
        "-nogroup",
        "-maxdepth",
        "-mindepth",
        "-depth",
        "-prune",
        "-print",
        "-print0",
        "-printf",
        "-quit",
        "-o",
        "-a",
        "-and",
        "-or",
        "-not",
        "-readable",
        "-writable",
        "-executable",
        "-links",
        "-inum",
        "-true",
        "-false",
        "-mount",
        "-xdev",
        "-noleaf",
        "-ls",
    ],
};

/// Whether every flag in `args` is one `flags` lists. What is not a flag (an
/// operand, a pattern, a value) is not judged; a flag that is only partly
/// known is not on the list.
pub(super) fn only_listed(args: &[Arg], flags: &Flags) -> bool {
    for arg in args {
        let Some((head, tail)) = shape(arg) else {
            return false;
        };
        if head == "--" && !tail {
            return true;
        }
        // A number is the value of a test (`find -mtime -3`), not a flag.
        let number = !flags.words.is_empty()
            && head.len() > 1
            && head.starts_with('-')
            && head[1..].chars().all(|c| c.is_ascii_digit());
        if !head.starts_with('-') || head == "-" || number {
            continue;
        }
        if tail {
            return false;
        }
        let listed = if let Some(long) = head.strip_prefix("--") {
            let name = long.split('=').next().unwrap_or_default();
            flags.long.contains(&name) || flags.long_valued.contains(&name)
        } else if !flags.words.is_empty() {
            flags.words.contains(&head)
        } else {
            let mut bundle = head[1..].chars();
            loop {
                match bundle.next() {
                    None => break true,
                    Some(letter) if flags.valued.contains(letter) => break true,
                    Some(letter) if flags.short.contains(letter) => {}
                    Some(_) => break false,
                }
            }
        };
        if !listed {
            return false;
        }
    }
    true
}
