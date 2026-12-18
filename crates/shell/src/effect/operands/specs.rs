// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The options of the programs that read files, as one table row each,
//! saying which take a value or a file.

/// How a program's arguments divide: which options take a value that is not
/// a place, which take a file, and whether the first operand is a pattern.
#[derive(Default)]
pub(super) struct Spec {
    /// Short options whose value is not a place.
    pub(super) valued: &'static str,
    pub(super) valued_longs: &'static [&'static str],
    /// Short options whose value is a file the program reads.
    pub(super) files: &'static str,
    pub(super) file_longs: &'static [&'static str],
    /// Options whose value is a file that lists files to open: the guard
    /// never sees the list, so the line is `Unknown` whatever it names.
    pub(super) lists: &'static str,
    pub(super) list_longs: &'static [&'static str],
    /// Whether the first operand is a pattern.
    pub(super) pattern: bool,
    /// The options that give the pattern or the places instead, so that no
    /// operand is the pattern.
    pub(super) given: &'static str,
    pub(super) given_longs: &'static [&'static str],
}

pub(super) const LS: Spec = Spec {
    valued: "IwT",
    valued_longs: &[
        "hide",
        "ignore",
        "block-size",
        "color",
        "format",
        "indicator-style",
        "quoting-style",
        "sort",
        "time",
        "time-style",
        "tabsize",
        "width",
    ],
    ..none()
};
pub(super) const HEAD: Spec = Spec {
    valued: "nc",
    valued_longs: &["lines", "bytes"],
    ..none()
};
pub(super) const TAIL: Spec = Spec {
    valued: "ncs",
    valued_longs: &[
        "lines",
        "bytes",
        "pid",
        "sleep-interval",
        "max-unchanged-stats",
    ],
    ..none()
};
pub(super) const STAT: Spec = Spec {
    valued: "c",
    valued_longs: &["format", "printf"],
    ..none()
};
pub(super) const WC: Spec = Spec {
    list_longs: &["files0-from"],
    ..none()
};
pub(super) const DU: Spec = Spec {
    valued: "dBtI",
    valued_longs: &[
        "max-depth",
        "block-size",
        "threshold",
        "exclude",
        "time",
        "time-style",
    ],
    files: "X",
    file_longs: &["exclude-from"],
    list_longs: &["files0-from"],
    ..none()
};
pub(super) const DF: Spec = Spec {
    valued: "Btx",
    valued_longs: &["block-size", "type", "exclude-type"],
    ..none()
};
pub(super) const REALPATH: Spec = Spec {
    file_longs: &["relative-to", "relative-base"],
    ..none()
};
pub(super) const DIFF: Spec = Spec {
    valued: "UCxILDWF",
    valued_longs: &[
        "unified",
        "context",
        "exclude",
        "ignore-matching-lines",
        "label",
        "ifdef",
        "width",
        "show-function-line",
    ],
    files: "SX",
    file_longs: &["starting-file", "exclude-from", "from-file", "to-file"],
    ..none()
};
pub(super) const SORT: Spec = Spec {
    valued: "kotST",
    valued_longs: &[
        "key",
        "field-separator",
        "buffer-size",
        "temporary-directory",
        "parallel",
        "batch-size",
        "output",
    ],
    file_longs: &["random-source"],
    list_longs: &["files0-from"],
    ..none()
};
pub(super) const FILE: Spec = Spec {
    valued: "eP",
    files: "m",
    file_longs: &["magic-file"],
    lists: "f",
    list_longs: &["files-from"],
    ..none()
};
pub(super) const LESS: Spec = Spec {
    valued: "bhjpPtxyz#",
    files: "T",
    ..none()
};
pub(super) const GREP: Spec = Spec {
    valued: "mABCdDe",
    valued_longs: &[
        "max-count",
        "after-context",
        "before-context",
        "context",
        "include",
        "exclude",
        "exclude-dir",
        "label",
        "color",
        "colour",
        "binary-files",
        "directories",
        "devices",
        "regexp",
        "group-separator",
    ],
    files: "f",
    file_longs: &["file", "exclude-from"],
    pattern: true,
    given: "ef",
    given_longs: &["regexp", "file"],
    ..none()
};
pub(super) const RG: Spec = Spec {
    valued: "gtTmABCjEMrde",
    valued_longs: &[
        "glob",
        "iglob",
        "type",
        "type-not",
        "type-add",
        "type-clear",
        "max-count",
        "after-context",
        "before-context",
        "context",
        "threads",
        "encoding",
        "max-columns",
        "replace",
        "max-depth",
        "maxdepth",
        "sort",
        "sortr",
        "colors",
        "color",
        "context-separator",
        "field-context-separator",
        "field-match-separator",
        "max-filesize",
        "path-separator",
        "engine",
        "dfa-size-limit",
        "regex-size-limit",
        "regexp",
        "hyperlink-format",
        "pre-glob",
    ],
    files: "f",
    file_longs: &["file", "ignore-file"],
    pattern: true,
    given: "ef",
    given_longs: &["regexp", "file", "files", "type-list", "help", "version"],
    ..none()
};
pub(super) const FD: Spec = Spec {
    valued: "eEtdSjco",
    valued_longs: &[
        "extension",
        "exclude",
        "type",
        "max-depth",
        "min-depth",
        "exact-depth",
        "size",
        "threads",
        "color",
        "owner",
        "changed-within",
        "changed-before",
        "max-results",
        "format",
        "hyperlink",
    ],
    file_longs: &["base-directory", "search-path", "ignore-file"],
    pattern: true,
    ..none()
};

/// A spec with nothing set, for `..none()` in the constants.
pub(super) const fn none() -> Spec {
    Spec {
        valued: "",
        valued_longs: &[],
        files: "",
        file_longs: &[],
        lists: "",
        list_longs: &[],
        pattern: false,
        given: "",
        given_longs: &[],
    }
}

/// A spec with nothing set.
pub(super) const NONE: Spec = none();

// Programs that are not reads-only (they may write, or the report has not been
// taught them) but show or pass on what is in the files they open, for the
// rule that reports a read of a secret. Each entry says what the program's
// own options take, so a value is not mistaken for a file.

pub(super) const NL: Spec = Spec {
    valued: "bfhdilnsvw",
    valued_longs: &[
        "body-numbering",
        "footer-numbering",
        "header-numbering",
        "section-delimiter",
        "line-increment",
        "join-blank-lines",
        "number-format",
        "number-separator",
        "starting-line-number",
        "number-width",
    ],
    ..none()
};
pub(super) const TAC: Spec = Spec {
    valued: "s",
    valued_longs: &["separator"],
    ..none()
};
pub(super) const FOLD: Spec = Spec {
    valued: "w",
    valued_longs: &["width"],
    ..none()
};
pub(super) const PASTE: Spec = Spec {
    valued: "d",
    valued_longs: &["delimiters"],
    ..none()
};
pub(super) const CUT: Spec = Spec {
    valued: "bcdf",
    valued_longs: &[
        "bytes",
        "characters",
        "delimiter",
        "fields",
        "output-delimiter",
    ],
    ..none()
};
pub(super) const EXPAND: Spec = Spec {
    valued: "t",
    valued_longs: &["tabs"],
    ..none()
};
pub(super) const UNIQ: Spec = Spec {
    valued: "fsw",
    valued_longs: &[
        "skip-fields",
        "skip-chars",
        "check-chars",
        "group",
        "all-repeated",
    ],
    ..none()
};
pub(super) const CMP: Spec = Spec {
    valued: "ni",
    valued_longs: &["bytes", "ignore-initial"],
    ..none()
};
pub(super) const OD: Spec = Spec {
    valued: "AjNtSwv",
    valued_longs: &[
        "address-radix",
        "skip-bytes",
        "read-bytes",
        "format",
        "strings",
        "width",
    ],
    ..none()
};
pub(super) const XXD: Spec = Spec {
    valued: "cglosn",
    ..none()
};
pub(super) const HEXDUMP: Spec = Spec {
    valued: "nseL",
    files: "f",
    valued_longs: &["length", "skip", "format", "color"],
    file_longs: &["format-file"],
    ..none()
};
pub(super) const STRINGS: Spec = Spec {
    valued: "nTte",
    valued_longs: &["bytes", "target", "encoding", "radix"],
    ..none()
};
pub(super) const BASE64: Spec = Spec {
    valued: "w",
    valued_longs: &["wrap"],
    ..none()
};
pub(super) const BAT: Spec = Spec {
    valued: "lLHrm",
    valued_longs: &[
        "language",
        "theme",
        "style",
        "paging",
        "pager",
        "wrap",
        "tabs",
        "color",
        "decorations",
        "line-range",
        "highlight-line",
        "map-syntax",
        "terminal-width",
        "file-name",
        "diff-context",
    ],
    ..none()
};
// The first operand is the program, unless `-e` or `-f` gives it; `-f FILE`
// is a program file.
pub(super) const AWK: Spec = Spec {
    valued: "Fv",
    valued_longs: &["field-separator", "assign"],
    files: "f",
    file_longs: &["file"],
    pattern: true,
    given: "f",
    given_longs: &["file"],
    ..none()
};
pub(super) const SED: Spec = Spec {
    valued: "el",
    valued_longs: &["expression", "line-length"],
    files: "f",
    file_longs: &["file"],
    pattern: true,
    given: "ef",
    given_longs: &["expression", "file"],
    ..none()
};
// `tar -cf out.tar dir`, `-C dir`, `-T list`: every other operand is read.
pub(super) const TAR: Spec = Spec {
    valued: "CILbNVgHKs",
    valued_longs: &[
        "directory",
        "use-compress-program",
        "blocking-factor",
        "transform",
        "strip-components",
        "owner",
        "group",
        "label",
        "exclude",
        "level",
        "newer",
    ],
    files: "fTX",
    file_longs: &["file", "files-from", "exclude-from"],
    ..none()
};
pub(super) const ARCHIVE: Spec = Spec {
    valued: "STMbBo",
    valued_longs: &["suffix", "threads", "memlimit", "output"],
    files: "D",
    file_longs: &["dictionary"],
    ..none()
};
pub(super) const ZIP: Spec = Spec {
    valued: "bnPtTOsF",
    ..none()
};
pub(super) const GPG: Spec = Spec {
    valued: "ruRoz",
    valued_longs: &[
        "recipient",
        "local-user",
        "output",
        "homedir",
        "passphrase",
        "cipher-algo",
        "digest-algo",
        "compress-algo",
        "default-key",
        "keyring",
        "status-fd",
        "logger-fd",
    ],
    file_longs: &["passphrase-file"],
    ..none()
};
