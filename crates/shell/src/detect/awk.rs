// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! awk code that runs commands or writes files, with the options and libraries gawk reads.

use crate::detect::Checker;
use crate::unit::{Arg, Flagged, Unit};

impl Checker<'_> {
    /// Record gawk output flags and in-place edits. Scripts, extensions and
    /// dynamic options we cannot read lower coverage for the whole line.
    pub(super) fn awk(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let read = awk_options(args);
        let mut programs: Vec<Value<'_>> = Vec::new();
        let mut file = false;
        let mut libraries: Vec<Library> = Vec::new();
        for &(name, value) in &read.options {
            match name {
                "file" | "exec" => file = true,
                "load" => self.flags.unknown = true,
                "source" => programs.extend(value),
                "include" => libraries.push(value.map_or(Library::Other, library)),
                "dump-variables" | "pretty-print" | "profile" => {
                    if let Some(value) = value {
                        self.write(unit.shell, unit.dir.as_deref(), &value.arg());
                    }
                }
                _ => {}
            }
        }
        self.flags.unknown |= read.unread || file;
        let mut operands = args.get(read.end..).unwrap_or_default();
        if programs.is_empty() && !file {
            if let Some((program, rest)) = operands.split_first() {
                programs.push(Value::Word(program));
                operands = rest;
            }
        }
        self.read_awk_programs(programs, &mut libraries);
        self.flags.unknown |= libraries.iter().any(|library| *library != Library::InPlace);
        let in_place = in_place_of(&libraries);
        // Each file awk reads, but `-` (its input) and an assignment
        // (`x=1`), which it reads as one.
        self.flagged(in_place, |checker| {
            for operand in operands.iter().filter(|operand| {
                !operand
                    .known()
                    .is_some_and(|text| text == "-" || assigns(text))
            }) {
                checker.write(unit.shell, unit.dir.as_deref(), operand);
            }
        });
    }

    /// Reads the awk code of each program, for what it runs and the libraries
    /// and extensions it loads.
    fn read_awk_programs(&mut self, programs: Vec<Value<'_>>, libraries: &mut Vec<Library>) {
        for program in programs {
            let Some(code) = program.known() else {
                self.flags.unknown = true;
                continue;
            };
            self.flags.unknown |= awk_runs_commands(code);
            for directive in directives(code) {
                match directive {
                    Directive::Include(library) => libraries.push(library),
                    Directive::Load => self.flags.unknown = true,
                }
            }
        }
    }
}

/// A library awk loads with `-i`, `--include` or `@include`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Library {
    /// gawk's `inplace`, which edits each file awk reads.
    InPlace,
    /// Any other, which the guard does not read.
    Other,
    /// One only known when it runs, which may be either.
    Unread,
}

/// The library an `-i` value names.
fn library(value: Value<'_>) -> Library {
    match value {
        Value::Joined(name) => named_library(name),
        Value::Word(arg) => match arg.known() {
            Some(name) => named_library(name),
            None => Library::Unread,
        },
    }
}

/// How a gawk option takes a value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Takes {
    Nothing,
    /// The rest of the word, or else the next word.
    Value,
    /// Only the rest of the word (`-oFILE`, `--profile=FILE`).
    Optional,
}

/// gawk's options as its `getopt_long` table has them: the long name, the
/// letter (none for a space), and how it takes a value.
const AWK_OPTIONS: [(&str, char, Takes); 33] = [
    ("assign", 'v', Takes::Value),
    ("bignum", 'M', Takes::Nothing),
    ("characters-as-bytes", 'b', Takes::Nothing),
    ("copyright", 'C', Takes::Nothing),
    ("csv", 'k', Takes::Nothing),
    ("debug", 'D', Takes::Optional),
    ("dump-variables", 'd', Takes::Optional),
    ("exec", 'E', Takes::Value),
    ("field-separator", 'F', Takes::Value),
    ("file", 'f', Takes::Value),
    ("gen-pot", 'g', Takes::Nothing),
    ("help", 'h', Takes::Nothing),
    ("include", 'i', Takes::Value),
    ("lint", 'L', Takes::Optional),
    ("lint-old", 't', Takes::Nothing),
    ("load", 'l', Takes::Value),
    ("locale", 'Z', Takes::Value),
    ("no-optimize", 's', Takes::Nothing),
    ("non-decimal-data", 'n', Takes::Nothing),
    ("nostalgia", ' ', Takes::Nothing),
    ("optimize", 'O', Takes::Nothing),
    ("parsedebug", 'Y', Takes::Nothing),
    ("persist", ' ', Takes::Optional),
    ("posix", 'P', Takes::Nothing),
    ("pretty-print", 'o', Takes::Optional),
    ("profile", 'p', Takes::Optional),
    ("re-interval", 'r', Takes::Nothing),
    ("sandbox", 'S', Takes::Nothing),
    ("source", 'e', Takes::Value),
    ("trace", 'I', Takes::Nothing),
    ("traditional", 'c', Takes::Nothing),
    ("use-lc-numeric", 'N', Takes::Nothing),
    ("version", 'V', Takes::Nothing),
];

/// An option's value: the rest of its word, or the next word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Value<'a> {
    Joined(&'a str),
    Word(&'a Arg),
}

impl<'a> Value<'a> {
    fn known(self) -> Option<&'a str> {
        match self {
            Self::Joined(text) => Some(text),
            Self::Word(arg) => arg.known(),
        }
    }

    fn arg(self) -> Arg {
        match self {
            Self::Joined(text) => Arg::Known(text.to_string()),
            Self::Word(arg) => arg.clone(),
        }
    }
}

/// What gawk's options say.
#[derive(Default)]
struct AwkOptions<'a> {
    /// Each option given, by its long name, with its value.
    options: Vec<(&'static str, Option<Value<'a>>)>,
    /// Ambiguous long option or dynamic value of `-W`.
    unread: bool,
    /// Where the operands start: past the options, `--` and `-E`'s file.
    end: usize,
}

/// gawk's options, read as its `getopt_long` reads them up to the first word
/// that is not one (its option list starts with `+`): a bundle one letter
/// at a time (`-bf s.awk`), a letter that takes a value taking the rest of
/// the bundle or else the next word, and one that may take one only the
/// rest; a long option by any prefix only one name starts with
/// (`--incl=inplace`), its value after `=` or in the next word; `-W name`
/// as `--name`. `-E` is the last option gawk reads.
fn awk_options(args: &[Arg]) -> AwkOptions<'_> {
    let mut read = AwkOptions::default();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            break;
        };
        if text == "--" {
            at += 1;
            break;
        }
        let Some(option) = text.strip_prefix('-').filter(|option| !option.is_empty()) else {
            break;
        };
        at += 1;
        if let Some(long) = option.strip_prefix('-') {
            awk_long(long, args, &mut at, &mut read);
        } else {
            awk_bundle(option, args, &mut at, &mut read);
        }
        if read.options.last().is_some_and(|(name, _)| *name == "exec") {
            break;
        }
    }
    read.end = at.min(args.len());
    read
}

/// The letters of `bundle` after its dash. A value in the next word is the one at `at`.
fn awk_bundle<'a>(bundle: &'a str, args: &'a [Arg], at: &mut usize, read: &mut AwkOptions<'a>) {
    for (index, letter) in bundle.char_indices() {
        let rest = &bundle[index + letter.len_utf8()..];
        if letter == 'W' {
            if rest.is_empty() {
                let word = args.get(*at);
                *at += 1;
                match word.map(Arg::known) {
                    Some(None) => read.unread = true,
                    Some(Some(long)) => awk_long(long, args, at, read),
                    None => {}
                }
            } else {
                awk_long(rest, args, at, read);
            }
            return;
        }
        let Some(&(name, _, takes)) = AWK_OPTIONS
            .iter()
            .find(|(_, short, _)| *short == letter && letter != ' ')
        else {
            continue;
        };
        let value = match takes {
            Takes::Nothing => {
                read.options.push((name, None));
                continue;
            }
            Takes::Optional => (!rest.is_empty()).then_some(Value::Joined(rest)),
            Takes::Value if rest.is_empty() => {
                *at += 1;
                args.get(*at - 1).map(Value::Word)
            }
            Takes::Value => Some(Value::Joined(rest)),
        };
        read.options.push((name, value));
        return;
    }
}

/// Read `name` or `name=value` after the dashes. A value in the next word is the one at `at`.
fn awk_long<'a>(text: &'a str, args: &'a [Arg], at: &mut usize, read: &mut AwkOptions<'a>) {
    let (name, joined) = match text.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (text, None),
    };
    if name.is_empty() {
        return;
    }
    let prefixed: Vec<_> = AWK_OPTIONS
        .iter()
        .filter(|(full, _, _)| full.starts_with(name))
        .collect();
    let found =
        AWK_OPTIONS
            .iter()
            .find(|(full, _, _)| *full == name)
            .or(match prefixed.as_slice() {
                [only] => Some(*only),
                _ => None,
            });
    let Some(&(full, _, takes)) = found else {
        // A prefix more than one name starts with: gawk stops there, and
        // the guard cannot tell which it would have been.
        if prefixed.len() > 1 {
            read.unread = true;
        }
        return;
    };
    let value = match (takes, joined) {
        (Takes::Nothing, _) | (Takes::Optional, None) => None,
        (_, Some(value)) => Some(Value::Joined(value)),
        (Takes::Value, None) => {
            *at += 1;
            args.get(*at - 1).map(Value::Word)
        }
    };
    read.options.push((full, value));
}

/// The library `name` is: gawk finds `inplace` as `inplace.awk` in its own
/// folder.
fn named_library(name: &str) -> Library {
    if matches!(name, "inplace" | "inplace.awk") {
        Library::InPlace
    } else {
        Library::Other
    }
}

/// A directive in awk code: `@include "name"` or `@load "name"`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Directive {
    /// A library `@include` loads.
    Include(Library),
    /// A shared library `@load` loads.
    Load,
}

/// The directives in awk code, read as gawk's lexer reads them: `@` is a
/// token of its own, and the word after it, past spaces, tabs, carriage
/// returns and backslash-newlines, is a directive when it is `include` or
/// `load`. Only a word made of ASCII letters, digits and `_` is a name, so
/// `@loader` is no directive. An `@include` whose name is not a plain
/// string is a library the guard does not read. A directive is found in a
/// string or regex too, where gawk reads none: risky, not safe.
fn directives(code: &str) -> Vec<Directive> {
    code.split('@')
        .skip(1)
        .filter_map(|after| {
            let after = skip_blanks(after);
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            let (word, rest) = after.split_at(end);
            match word {
                "load" => Some(Directive::Load),
                "include" => Some(Directive::Include(
                    skip_blanks(rest)
                        .strip_prefix('"')
                        .and_then(|name| name.split_once('"'))
                        .map_or(Library::Other, |(name, _)| named_library(name)),
                )),
                _ => None,
            }
        })
        .collect()
}

/// awk code past the blanks gawk's lexer skips between two tokens: spaces,
/// tabs, carriage returns, and a backslash before a newline, with or
/// without a carriage return between.
fn skip_blanks(mut code: &str) -> &str {
    loop {
        let trimmed = code.trim_start_matches([' ', '\t', '\r']);
        match trimmed
            .strip_prefix("\\\n")
            .or_else(|| trimmed.strip_prefix("\\\r\n"))
        {
            Some(rest) => code = rest,
            None => return trimmed,
        }
    }
}

/// Whether an awk operand is an assignment (`x=1`, `ns::x=1`), which awk
/// reads as one and not as a file.
fn assigns(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
    })
}

/// Whether awk code runs a command or writes a file: `system`, a single
/// `|` (`"cmd" | getline`, `print | "sh"`; `||` is a logical or), or `>`
/// into a quoted file other than `/dev/stdout` or `/dev/stderr`.
fn awk_runs_commands(code: &str) -> bool {
    if code.contains("system") {
        return true;
    }
    let bytes = code.as_bytes();
    bytes.iter().enumerate().any(|(at, &byte)| {
        let before = at
            .checked_sub(1)
            .and_then(|before| bytes.get(before))
            .copied();
        let after = bytes.get(at + 1).copied();
        match byte {
            b'|' => before != Some(b'|') && after != Some(b'|'),
            b'>' if before != Some(b'>') && after != Some(b'=') => code[at + 1..]
                .trim_start_matches('>')
                .trim_start()
                .strip_prefix('"')
                .is_some_and(|target| !target.starts_with("/dev/std")),
            _ => false,
        }
    })
}

/// What the libraries an awk program includes say of editing in place: an
/// `inplace` library does so, one the guard does not read may.
fn in_place_of(libraries: &[Library]) -> Flagged {
    if libraries.contains(&Library::InPlace) {
        Flagged::Written
    } else if libraries.contains(&Library::Unread) {
        Flagged::Unread
    } else {
        Flagged::Absent
    }
}
