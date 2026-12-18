//! `atool` and its `aunpack`, `apack` and `arepack`: the modes and options it is given, read into
//! what it unpacks and writes.

use super::here;
use crate::detect::archives::{long_option, Archiving, Unpack};
use crate::unit::{could_be, may_split, unknown_start, Arg};
use crate::Shell;

/// What atool is asked to do. `aunpack` (`atool -x`, `--extract`) unpacks
/// into the folder `-X` (`--extract-to`) names, or the working directory;
/// `apack` (`atool -a`, `--add`) writes the archive its first operand
/// names; `arepack` (`atool -r`, `--repack`) writes the archive its second
/// operand names, or with `-e` (`--each`) each archive it is given again,
/// beside itself in the format `-F` names, judged by the name as written;
/// `--save-outdir` writes the file it names; `-S` (`--simulate`)
/// writes nothing. A word only known when it runs may be a mode of
/// `atool`, which may write any operand, and one that may be `-X` names a
/// folder only known when it runs.
/// atool reads its options with Perl's `Getopt::Long`, which takes any
/// unique prefix of a long name (`--extract-t`, `--ad`, `--rep`, `--sav`): the
/// options that make it write are read from a prefix, and those that make
/// it write less (`--simulate`, `--list`) only from the whole name.
pub(super) fn atool(key: &str, args: &[Arg], shell: Shell) -> Archiving {
    let mut reading = AtoolReading {
        modes: AtoolModes {
            extract: key == "aunpack",
            add: key == "apack",
            repack: key == "arepack",
        },
        ..AtoolReading::default()
    };
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            reading.unknown_word(arg, shell, &mut iter);
            continue;
        };
        if text == "--" {
            reading.operands.extend(iter.by_ref().cloned());
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            reading.long_option(long, &mut iter);
            continue;
        }
        let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.is_empty()) else {
            reading.operands.push(arg.clone());
            continue;
        };
        reading.short_options(letters, &mut iter);
    }
    reading.finish(key)
}

/// The modes atool is asked for, each one a word has given.
#[derive(Default)]
pub(super) struct AtoolModes {
    pub(super) extract: bool,
    add: bool,
    repack: bool,
}

/// The options that change how atool reads the modes.
#[derive(Default)]
pub(super) struct AtoolSwitches {
    /// `-e`, `--each`.
    each: bool,
    /// A mode that writes nothing (`-l`, `-c`, `-d`).
    pub(super) other_mode: bool,
    /// `-S`, `--simulate`.
    simulate: bool,
}

/// What `atool` has read of its command line.
#[derive(Default)]
pub(super) struct AtoolReading {
    modes: AtoolModes,
    switches: AtoolSwitches,
    /// Whether a word is only known when it runs.
    pub(super) unknown: bool,
    pub(super) folders: Vec<Arg>,
    pub(super) maybe: Vec<Arg>,
    pub(super) written: Vec<Arg>,
    pub(super) operands: Vec<Arg>,
}

/// The words of an atool command line still to be read.
type AtoolWords<'a> = std::iter::Peekable<std::slice::Iter<'a, Arg>>;

impl AtoolReading {
    /// Reads a word only known when it runs, which may be an option, or an
    /// operand, or the value of `-X`.
    fn unknown_word(&mut self, arg: &Arg, shell: Shell, iter: &mut AtoolWords<'_>) {
        self.unknown |= arg.is_unknown();
        let start = unknown_start(arg, shell);
        let option = start.as_deref().is_some_and(|start| start.starts_with('-'));
        if may_split(arg, shell) {
            self.maybe.push(Arg::Unknown(arg.text().to_string()));
        } else if start
            .as_deref()
            .is_none_or(|start| option && could_be(start, Some('X'), Some("extract-to")))
        {
            // It may be `-X`, which takes the word after it.
            self.maybe.extend(
                iter.peek()
                    .filter(|next| !next.known().is_some_and(|t| t.starts_with('-')))
                    .map(|next| (*next).clone()),
            );
        }
        if !option {
            self.operands.push(arg.clone());
        }
    }

    /// Reads a long option, `long` being what follows its `--`.
    pub(super) fn long_option(&mut self, long: &str, iter: &mut AtoolWords<'_>) {
        const LONG_VALUES: [&str; 5] = ["format", "format-option", "option", "config", "verbosity"];
        let (name, attached) = match long.split_once('=') {
            Some((name, value)) => (name, Some(Arg::Known(value.to_string()))),
            None => (long, None),
        };
        let mut value = || attached.clone().or_else(|| iter.next().cloned());
        // `--extract-` and longer is `--extract-to`; a shorter prefix is
        // `--extract`, or one Getopt::Long refuses as ambiguous.
        if long_option(name, "extract-to", "extract-".len()) {
            self.modes.extract = true;
            self.folders.extend(value());
        } else if long_option(name, "extract", 1) {
            self.modes.extract = true;
        } else if long_option(name, "add", 1) {
            self.modes.add = true;
        } else if long_option(name, "repack", 1) {
            self.modes.repack = true;
        } else if long_option(name, "each", 2) {
            self.switches.each = true;
        } else if long_option(name, "save-outdir", 2) {
            self.written.extend(value());
        } else if matches!(name, "list" | "cat" | "diff") {
            self.switches.other_mode = true;
        } else if name == "simulate" {
            self.switches.simulate = true;
        } else if attached.is_none() && LONG_VALUES.contains(&name) {
            value();
        }
    }

    /// Reads a bundle of short options up to the first that takes a value.
    fn short_options(&mut self, letters: &str, iter: &mut AtoolWords<'_>) {
        // The letters that take a value, which ends the bundle.
        const VALUES: &str = "XFOoV";
        for (at, letter) in letters.char_indices() {
            if VALUES.contains(letter) {
                let rest = &letters[at + letter.len_utf8()..];
                let value = if rest.is_empty() {
                    iter.next().cloned()
                } else {
                    Some(Arg::Known(rest.to_string()))
                };
                if letter == 'X' {
                    self.modes.extract = true;
                    self.folders.extend(value);
                }
                break;
            }
            match letter {
                'x' => self.modes.extract = true,
                'a' => self.modes.add = true,
                'r' => self.modes.repack = true,
                'e' => self.switches.each = true,
                'l' | 'c' | 'd' => self.switches.other_mode = true,
                'S' => self.switches.simulate = true,
                _ => {}
            }
        }
    }

    /// What the command line does, once read whole.
    fn finish(mut self, key: &str) -> Archiving {
        let AtoolModes {
            extract,
            add,
            repack,
        } = self.modes;
        if self.switches.simulate {
            return Archiving::default();
        }
        // `atool` with no mode read but a word only known when it runs may
        // unpack, or add.
        let mode_unknown = key == "atool"
            && self.unknown
            && !extract
            && !add
            && !repack
            && !self.switches.other_mode;
        if add {
            self.written.extend(self.operands.first().cloned());
        }
        // `arepack old.tgz new.zip` writes `new.zip`; `arepack -e -F zip a.tgz`
        // writes `a.zip`, beside `a.tgz`, and one operand alone is read so too.
        if repack {
            let skip = usize::from(!self.switches.each && self.operands.len() > 1);
            self.written
                .extend(self.operands.iter().skip(skip).cloned());
        }
        // A mode only known when it runs may add to the first operand, or
        // repack into any.
        if mode_unknown {
            self.written.extend(self.operands.iter().cloned());
        }
        let unpack = (extract || mode_unknown).then(|| {
            if self.folders.is_empty() {
                self.folders.push(here());
            }
            self.folders.extend(self.maybe);
            Unpack::filling(self.folders)
        });
        Archiving {
            unpack,
            written: self.written,
            may_write: mode_unknown,
            may_unpack: mode_unknown,
            ..Archiving::default()
        }
    }
}
