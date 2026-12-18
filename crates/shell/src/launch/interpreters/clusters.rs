//! The short options of a shell in one word (`-xec`) and its long options,
//! read as the shell reads them.

use super::{fish_option, fish_valued, ShellFamily};

/// How a shell takes the rest of a word that has a letter taking a value.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Rest {
    /// It takes the next word wherever the letter stands (`-oe NAME`), as
    /// bash does, and the letters after it are flags.
    NextWord,
    /// It takes the rest of the word when there is any (`-ofoo`), as `getopt`
    /// does, and the next word otherwise.
    IsValue,
    /// It is either, in the shells that go by the name: the line is unknown.
    Either,
}

/// What a shell's table says of the letters it has.
pub(super) struct Letters {
    /// Every letter the shell has an option for that is a flag; `None` where
    /// the table is not worth keeping (zsh has one for nearly every letter).
    known: Option<&'static str>,
    /// The letters that take a value.
    valued: &'static str,
    /// The letters that mean one thing in one shell of the name and another
    /// in another.
    ambiguous: &'static str,
    /// Where a valued letter that has more letters after it takes its value.
    rest: Rest,
}

pub(super) fn letters(key: &str) -> Letters {
    match ShellFamily::of(key) {
        Some(ShellFamily::Bash) => Letters {
            known: Some("abcefhiklmnprstuvxBCDEHIPT"),
            valued: "oO",
            ambiguous: "",
            rest: Rest::NextWord,
        },
        // `sh` may be bash, dash, zsh or any other: `O` takes a name in
        // bash and is a flag in zsh, `o` takes the rest of its word or the
        // next, and `T` takes a value in mksh.
        Some(ShellFamily::Sh) => Letters {
            known: Some("abcefhiklmnprstuvxBCEHP"),
            valued: "o",
            ambiguous: "OT",
            rest: Rest::Either,
        },
        Some(ShellFamily::Dash) => Letters {
            known: Some("abcefhiklmnpqstuvxBCEHIPTV"),
            valued: "o",
            ambiguous: "",
            rest: Rest::NextWord,
        },
        Some(ShellFamily::Ash) => Letters {
            known: Some("abcefhiklmnprstuvxBCEHIPT"),
            valued: "o",
            ambiguous: "",
            rest: Rest::NextWord,
        },
        Some(ShellFamily::Ksh) => Letters {
            known: Some("abcefhiklmnprstuvxBCEHIP"),
            valued: "o",
            ambiguous: "T",
            rest: Rest::Either,
        },
        Some(ShellFamily::Yash) => Letters {
            known: Some("abcefhiklmnprstuvxBCEHIPT"),
            valued: "o",
            ambiguous: "",
            rest: Rest::Either,
        },
        Some(ShellFamily::Mksh) => Letters {
            known: Some("abcefhiklmnprstuvxBCEHIP"),
            valued: "oT",
            ambiguous: "",
            rest: Rest::IsValue,
        },
        Some(ShellFamily::Zsh) => Letters {
            known: None,
            valued: "o",
            ambiguous: "",
            rest: Rest::IsValue,
        },
        // `-c`'s value is its command (see [`fish_codes`]); `-C`, `-d`, `-D`,
        // `-f`, `-o` and `-p` take a value.
        Some(ShellFamily::Fish) => Letters {
            known: Some("chilnNPv"),
            valued: "CdDfop",
            ambiguous: "",
            rest: Rest::IsValue,
        },
        // hush: the table of busybox's is not kept, and `-o` is not read.
        Some(ShellFamily::Hush) => Letters {
            known: Some("cefilnsx"),
            valued: "",
            ambiguous: "o",
            rest: Rest::NextWord,
        },
        // csh and tcsh: `-D` of tcsh is `-Dname=value`.
        Some(ShellFamily::Csh | ShellFamily::Tcsh) | None => Letters {
            known: Some("bcefFilmnqstvVxX"),
            valued: "D",
            ambiguous: "",
            rest: Rest::IsValue,
        },
    }
}

/// What the shell `key` makes of a cluster of flags (`-euo`, `+o`).
pub(crate) struct Cluster {
    /// How many words after it the cluster takes as values: each `o` of
    /// bash and the shells that read options as it does takes one wherever
    /// it stands (`-oe NAME`), and so does bash's `O`, `shopt`'s name;
    /// zsh, mksh and fish for their own letters take the rest of the word
    /// when it has any (`-ofoo`, `-d3`), as `getopt` does.
    pub taken: usize,
    /// Whether a letter is one the table does not have, an ambiguous one,
    /// or a valued one that has letters after it in a shell where it may take
    /// either.
    pub unknown: bool,
}

pub(crate) fn cluster(key: &str, text: &str) -> Cluster {
    let table = letters(key);
    let flags = text.get(1..).unwrap_or_default();
    let mut found = Cluster {
        taken: 0,
        unknown: false,
    };
    for (at, letter) in flags.char_indices() {
        let rest = &flags[at + letter.len_utf8()..];
        if !letter.is_ascii_alphabetic() {
            continue;
        }
        if table.ambiguous.contains(letter) {
            found.unknown = true;
        } else if table.valued.contains(letter) {
            if !rest.is_empty() {
                match table.rest {
                    Rest::IsValue => break,
                    Rest::Either => {
                        found.unknown = true;
                        break;
                    }
                    Rest::NextWord => {}
                }
            }
            found.taken += 1;
        } else if table.known.is_some_and(|known| !known.contains(letter)) {
            found.unknown = true;
        }
    }
    found
}

/// What a shell makes of a long option.
pub(crate) struct Long {
    /// The table has it.
    pub known: bool,
    /// It takes the next word.
    pub skip: bool,
}

/// The long options of bash.
pub(super) fn bash_long(name: &str) -> bool {
    matches!(
        name,
        "debugger"
            | "dump-po-strings"
            | "dump-strings"
            | "help"
            | "init-file"
            | "login"
            | "noediting"
            | "noprofile"
            | "norc"
            | "posix"
            | "pretty-print"
            | "rcfile"
            | "restricted"
            | "verbose"
            | "version"
            | "rpm-requires"
    )
}

pub(crate) fn long_option(key: &str, text: &str) -> Long {
    let name = text.trim_start_matches('-');
    let (name, value) = name
        .split_once('=')
        .map_or((name, None), |(name, value)| (name, Some(value)));
    let (known, valued) = match ShellFamily::of(key) {
        Some(ShellFamily::Bash | ShellFamily::Sh) => {
            (bash_long(name), matches!(name, "rcfile" | "init-file"))
        }
        Some(ShellFamily::Zsh) => (true, name == "emulate"),
        Some(ShellFamily::Fish) => {
            let option = fish_option(name);
            (option.is_some(), option.is_some_and(fish_valued))
        }
        _ => (matches!(name, "help" | "version"), false),
    };
    Long {
        known,
        skip: valued && value.is_none(),
    }
}
