// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Readers of a unit's arguments: its flags, the values of its options, its
//! operands and its switches.

use std::borrow::Cow;

use super::options::{has_flag, OptionArgs, OptionSpec};
use super::Arg;
use crate::Shell;

/// The text of a word only known when it runs that a program reads its
/// options from: a template's text, which has no quotes, and a word's source
/// as written (PowerShell's and cmd's `"--pre=$X"`), less the quote that
/// opened it, as the program gets it: the quotes that close and open again
/// (`"--out"put=%X%`) and the backtick PowerShell escapes a letter with
/// (``--out`put=$env:X``) are no part of it.
fn unknown_text(arg: &Arg) -> Option<Cow<'_, str>> {
    match arg {
        Arg::Unknown(text) => {
            let mut open = text.chars().next().filter(|c| matches!(c, '"' | '\''));
            let text = text.strip_prefix(['"', '\'']).unwrap_or(text);
            if !text.contains(['"', '\'', '`']) {
                return Some(Cow::Borrowed(text));
            }
            let mut read = String::with_capacity(text.len());
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                if open == Some(c) {
                    open = None;
                } else if open.is_none() && matches!(c, '"' | '\'') {
                    open = Some(c);
                } else if c == '`' && open != Some('\'') && escapes_letter(chars.peek().copied()) {
                    read.extend(chars.next());
                } else {
                    read.push(c);
                }
            }
            Some(Cow::Owned(read))
        }
        Arg::Template { text, .. } => Some(Cow::Borrowed(text)),
        _ => None,
    }
}

/// Whether the backtick before `next` in PowerShell is only that letter:
/// any letter but the ones a backtick makes another character of in a string
/// in double quotes (`` `n ``, `` `t ``, `` `e ``), which a program that
/// reads the word gets as that character.
fn escapes_letter(next: Option<char>) -> bool {
    next.is_some_and(|c| c.is_ascii_alphabetic() && !"abefnrtuv".contains(c))
}

/// What a word only known when it runs holds after its first `before` bytes
/// of text, as written: the quotes the word is written with and the
/// backslashes that escape in it do not count as text, a quote that closes
/// right there is left out, and so is the quote that opened the whole word
/// (`"--pre=$X"` and `'-x'$X` have the value `$X`; `-x"$X"` has `"$X"`).
pub(crate) fn written_after(arg: &Arg, before: usize) -> Arg {
    let source = arg.text();
    let mut open: Option<char> = None;
    let mut escaped = false;
    let mut seen = 0;
    let mut start = source.len();
    for (at, c) in source.char_indices() {
        if seen >= before && open != Some(c) {
            start = at;
            break;
        }
        if escaped {
            escaped = false;
            seen += c.len_utf8();
        } else if (c == '\\' && open != Some('\''))
            || (c == '`' && open != Some('\'') && escapes_letter(source[at + 1..].chars().next()))
        {
            escaped = true;
        } else if open == Some(c) {
            open = None;
        } else if open.is_none() && matches!(c, '"' | '\'') {
            open = Some(c);
        } else {
            seen += c.len_utf8();
        }
    }
    let value = source.get(start..).unwrap_or_default();
    Arg::Unknown(
        match open {
            Some(quote) => value.strip_suffix(quote).unwrap_or(value),
            None => value,
        }
        .to_string(),
    )
}

/// The value of a long option `long` says is the one, attached with `=` to
/// an argument that is only known when it runs (`--pre="$X"`): what is
/// after the `=`, as written, only known when it runs too.
pub(crate) fn unknown_joined(arg: &Arg, long: impl Fn(&str) -> bool) -> Option<Arg> {
    let text = unknown_text(arg)?;
    let (name, _) = text.strip_prefix("--")?.split_once('=')?;
    long(&format!("--{name}")).then(|| written_after(arg, 2 + name.len() + 1))
}

/// The value of the option `letter`, attached to it in a bundle of short
/// options only known when it runs in the end (`-x$CMD`, `-ix"$CMD"`):
/// what follows the letter, as written, only known when it runs too. A
/// letter of `short` before it takes the rest of the word as its value.
pub(crate) fn unknown_attached(
    arg: &Arg,
    letter: impl Fn(char) -> bool,
    short: &str,
) -> Option<Arg> {
    let text = unknown_text(arg)?;
    let bundle = text
        .strip_prefix('-')
        .filter(|bundle| !bundle.starts_with('-'))?;
    // What stands for an expansion hides every letter after it.
    for (index, found) in bundle
        .char_indices()
        .take_while(|(_, c)| !"$`%".contains(*c))
    {
        if letter(found) {
            return Some(written_after(arg, 1 + index + found.len_utf8()));
        }
        if short.contains(found) {
            return None;
        }
    }
    None
}

/// The operands of a POSIX-style program as [`operands`] reads them, but
/// with its options as `getopt` does: `short` holds the letters that take a
/// value, which is the rest of the word or the next one when the letter ends
/// it (`-db 100 f`, `-sf p f`), `valued` the names of the long options that
/// do, as their own word or after `=`; a long option is read by any prefix of
/// its name that no other of `all` starts with, as GNU programs read it.
pub(crate) fn operands_clustered<'a>(
    args: &'a [Arg],
    short: &str,
    valued: &[&str],
    all: &[&str],
) -> Vec<&'a Arg> {
    let spec = OptionSpec::new()
        .shorts(short)
        .longs(valued)
        .abbreviable(all);
    OptionArgs::read(args, spec).operands().collect()
}

/// The long option of `all` that `name`, written without its `--` and with
/// no `=`, names: exactly, or by the one option it is a prefix of.
pub(crate) fn long_named<'a>(name: &str, all: &[&'a str]) -> Option<&'a str> {
    if let Some(exact) = all.iter().find(|full| **full == name) {
        return Some(exact);
    }
    let mut starts = all
        .iter()
        .filter(|full| !name.is_empty() && full.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// Whether `arg`, a value only known when it runs, may be several words when
/// it does, any of which may be an option or another operand: in a POSIX
/// shell an expansion outside quotes (`$f`, `x$f`, `$(…)`, a backtick), which
/// the shell splits, and a quoted one that is a list (`"$@"`, `"${a[@]}"`,
/// `"${!p@}"`); in PowerShell a variable (not `$env:`), a splat (`@a`) or a
/// subexpression, which hand a program each item of an array as its own
/// argument; in cmd a `%X%` or `!X!`, quoted or not, which is put in as
/// text before the program splits its own command line, so a value that
/// holds a `"` ends the quotes around it; and what a pipeline hands a
/// program (`xargs`). A quoted expansion in a POSIX shell or PowerShell is
/// one word (`"$f"`, `"$(…)"`), and so is a known value.
pub(crate) fn may_split(arg: &Arg, shell: Shell) -> bool {
    let text = match arg {
        Arg::Known(_) | Arg::Null => return false,
        Arg::Input => return true,
        Arg::Unknown(text) => text.as_str(),
        Arg::Template { source, .. } => source,
    };
    match shell {
        Shell::Posix => {
            text.contains("$@")
                || text.contains("${@")
                || text.contains("[@]")
                || (text.contains("${!") && text.contains("@}"))
                || unquoted_expansion(text)
        }
        Shell::PowerShell => {
            text.starts_with('(')
                || text.starts_with("@(")
                || (text.starts_with('$')
                    && !text
                        .get(..5)
                        .is_some_and(|head| head.eq_ignore_ascii_case("$env:")))
                || (text.starts_with('@') && text.len() > 1)
        }
        Shell::Cmd => text.contains(['%', '!']),
    }
}

/// Whether a POSIX word holds a `$` or a backtick outside quotes: an
/// expansion the shell splits into words. `$'…'` and `$"…"` are quotes.
fn unquoted_expansion(text: &str) -> bool {
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            // A backslash keeps the next character, outside quotes and
            // inside double ones.
            (Some('"') | None, '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '$') if !matches!(chars.peek(), Some('\'' | '"') | None) => return true,
            (None, '`') => return true,
            _ => {}
        }
    }
    false
}

/// The text an argument only known when it runs is sure to start with,
/// when that makes it an option, one word though it is: its text up to the
/// first expansion, quotes taken off, when that starts with `-` (or `/`, a
/// switch, in cmd): `"-$F"`, `-"$F"`, `"--remove-$X"`. In a POSIX shell
/// also the start of the value a default or an alternate writes out, which
/// is what the word is when the variable is unset or empty (`"${X:---force}"`,
/// `"${X:+--force}"`), and the text of an ANSI-C or locale quote, which the
/// reader keeps as only known when it runs (`$'--force'`, `$"-f"`); an
/// escape that starts an ANSI-C quote may be any character, a `-` among
/// them, and gives the empty start: any option. `None` when the word starts
/// with what an expansion holds (`"$F"`): a rule takes that as a value.
pub(crate) fn option_start(arg: &Arg, shell: Shell) -> Option<String> {
    let start = unknown_start(arg, shell)?;
    let dashes: &[char] = if shell == Shell::Cmd {
        &['-', '/']
    } else {
        &['-']
    };
    (start.is_empty() || start.starts_with(dashes)).then_some(start)
}

/// The text an argument only known when it runs is sure to start with,
/// whatever that is (see [`option_start`]): `+` for `"+$B"`. `None` for a
/// known value, and when nothing is written before the first expansion.
pub(crate) fn unknown_start(arg: &Arg, shell: Shell) -> Option<String> {
    let text = match arg {
        Arg::Unknown(text) => text.as_str(),
        Arg::Template { source, .. } => source,
        Arg::Known(_) | Arg::Null | Arg::Input => return None,
    };
    match shell {
        Shell::Posix => posix_start(text),
        Shell::PowerShell => Some(literal_start(text, '`', &['$', '@', '('])),
        Shell::Cmd => Some(literal_start(text, '^', &['%', '!'])),
    }
}

/// The text of a word only known when it runs that is an option, as it is
/// written: what starts with a dash, or what is all in one pair of double
/// quotes and starts with one inside them (`"--env=$X"`), quotes left in
/// the rest. `None` for any other. Whether the word may be several is for
/// [`may_split`] to say.
pub(crate) fn written_option(arg: &Arg) -> Option<&str> {
    if arg.known().is_some() {
        return None;
    }
    let text = arg.text();
    let text = text
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .filter(|inner| !inner.contains('"'))
        .unwrap_or(text);
    (text.len() > 1 && text.starts_with('-')).then_some(text)
}

/// The start of a POSIX word up to its first expansion, quotes taken off
/// (see [`option_start`]). `None` when nothing is written before it and no
/// default writes it out.
fn posix_start(text: &str) -> Option<String> {
    let mut start = String::new();
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), c) => start.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, '\\') => start.extend(chars.next()),
            // Inside double quotes a backslash keeps only `$`, a backtick,
            // `"` and itself.
            (_, '\\') => match chars.next() {
                Some(next @ ('$' | '`' | '"' | '\\')) => start.push(next),
                Some(next) => {
                    start.push('\\');
                    start.push(next);
                }
                None => start.push('\\'),
            },
            (_, '$') => match chars.peek() {
                // ANSI-C quoting: its text, up to an escape.
                Some('\'') if quote.is_none() => {
                    chars.next();
                    loop {
                        match chars.next() {
                            Some('\'') | None => break,
                            Some('\\') => return Some(start),
                            Some(c) => start.push(c),
                        }
                    }
                }
                // Locale quoting reads as double quotes.
                Some('"') if quote.is_none() => {
                    chars.next();
                    quote = Some('"');
                }
                Some('{') if start.is_empty() => {
                    chars.next();
                    let mut depth = 1;
                    let inner: String = chars
                        .by_ref()
                        .take_while(|&c| {
                            match c {
                                '{' => depth += 1,
                                '}' => depth -= 1,
                                _ => {}
                            }
                            depth > 0
                        })
                        .collect();
                    return default_start(&inner);
                }
                _ => break,
            },
            (_, '`') => break,
            (_, c) => start.push(c),
        }
    }
    (!start.is_empty()).then_some(start)
}

/// The start of the value a `${NAME:-word}`, `${NAME-word}`, `${NAME:=word}`
/// or `${NAME:+word}` writes out, `inner` being what is between its braces.
fn default_start(inner: &str) -> Option<String> {
    let name = inner
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(inner.len());
    if name == 0 {
        return None;
    }
    let rest = &inner[name..];
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let word = rest.strip_prefix(['-', '=', '+'])?;
    posix_start(word)
}

/// The start of a PowerShell or cmd word up to its first expansion, quotes
/// taken off, `escape` keeping the character after it (see
/// [`option_start`]).
fn literal_start(text: &str, escape: char, expansions: &[char]) -> String {
    let mut start = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => {}
            c if c == escape => start.extend(chars.next()),
            c if expansions.contains(&c) => break,
            c => start.push(c),
        }
    }
    start
}

/// Whether an argument before `--` that is only known when it runs may be an
/// option `could` takes, given the start of its text (see [`option_start`]):
/// one that may split into words when it runs (see [`may_split`]) may be
/// any option.
pub(crate) fn may_be_option(args: &[Arg], shell: Shell, could: impl Fn(&str) -> bool) -> bool {
    args.iter()
        .take_while(|arg| arg.known() != Some("--"))
        .any(|arg| {
            may_split(arg, shell) || option_start(arg, shell).is_some_and(|start| could(&start))
        })
}

/// Whether an argument before `--` that is only known when it runs may be
/// any option (see [`may_be_option`]): a rule that looks for an option that
/// destroys takes it as given.
pub(crate) fn unread_option(args: &[Arg], shell: Shell) -> bool {
    may_be_option(args, shell, |_| true)
}

/// Whether the POSIX-style option `-short` or `--long` may start with
/// `start` (see [`option_start`]): `-` and a bundle of letters may go on
/// with `short`, and `--` with the letters of `long` or a prefix of them,
/// which a program that takes an abbreviation reads as it. The empty start
/// and `-` alone, which a second `-` may follow, may be any option.
pub(crate) fn could_be(start: &str, short: Option<char>, long: Option<&str>) -> bool {
    if start.is_empty() || start == "-" {
        return short.is_some() || long.is_some();
    }
    if let Some(name) = start.strip_prefix("--") {
        return long.is_some_and(|long| {
            long.starts_with(name)
                || name
                    .strip_prefix(long)
                    .is_some_and(|rest| rest.starts_with('='))
        });
    }
    start
        .strip_prefix('-')
        .is_some_and(|bundle| short.is_some() && bundle.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// How an option is given: written out, maybe (by an argument only known
/// when it runs, see [`may_be_option`]), or not at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flagged {
    Absent,
    Unread,
    Written,
}

impl Flagged {
    /// `Written` when `written`, else `Absent`.
    pub(crate) fn written(written: bool) -> Self {
        if written {
            Self::Written
        } else {
            Self::Absent
        }
    }

    /// This, or `Unread` when it is `Absent` and `unread`.
    pub(crate) fn or_unread(self, unread: bool) -> Self {
        if self == Self::Absent && unread {
            Self::Unread
        } else {
            self
        }
    }
}

/// How the POSIX-style option `-short` or `--long` is given: written out
/// ([`has_flag`]), or maybe, by an argument before `--` only known when it
/// runs that may be it (see [`may_be_option`] and [`could_be`]).
pub(crate) fn flagged(
    args: &[Arg],
    shell: Shell,
    short: Option<char>,
    long: Option<&str>,
) -> Flagged {
    Flagged::written(has_flag(args, short, long)).or_unread(may_be_option(args, shell, |start| {
        could_be(start, short, long)
    }))
}

/// The arguments that are not POSIX-style options: everything after `--`,
/// and what does not start with `-` before it. `takes_value` names the
/// options whose next argument is their value, not an operand.
pub(crate) fn operands<'a>(args: &'a [Arg], takes_value: &[&str]) -> Vec<&'a Arg> {
    operands_where(args, takes_value, |_| false)
}

/// As [`operands`], with the value of an option in `takes_value` among them
/// when it may split into words when it runs (`shred -n $N f`, see
/// [`may_split`]): a word after the first is an operand.
pub(crate) fn operands_split<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    shell: Shell,
) -> Vec<&'a Arg> {
    operands_where(args, takes_value, |value| may_split(value, shell))
}

/// The operands as [`operands`] reads them, and each value of an option in
/// `takes_value` that `counts` takes as one.
fn operands_where<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    counts: impl Fn(&Arg) -> bool,
) -> Vec<&'a Arg> {
    let mut operands = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => {
                operands.extend(iter);
                break;
            }
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                if takes_value.contains(&text) {
                    operands.extend(iter.next().filter(|value| counts(value)));
                }
            }
            _ => operands.push(arg),
        }
    }
    operands
}

/// Whether a `/X`-style switch is given, without case, also inside a run
/// like `/s/q`.
pub(crate) fn has_switch(args: &[Arg], name: &str) -> bool {
    args.iter().filter_map(Arg::known).any(|text| {
        text.starts_with('/')
            && text.split('/').skip(1).any(|switch| {
                switch
                    .split(':')
                    .next()
                    .is_some_and(|switch| switch.eq_ignore_ascii_case(name))
            })
    })
}

/// Whether `text` is a `/X`-style switch, not a path: a slash and a switch
/// name (`/q`, `/-y`, `/?`, `/mir`), or a run of short ones (`/s/q`), each
/// with an optional `:value` (`/a:-d`, `/R:3`, `/a:h/s/q`). A name is
/// letters, digits, `-`, `+` and `?`; in a run each is at most [`RUN_NAME`]
/// characters, so `/evil/share/x` is a path with folders.
///
/// Anything else is a path, which can only be judged more strictly than a
/// switch: a text that starts with two separators (`//server/share`,
/// `//?/C:/x`, `/\server`), one core reads as a share or a device
/// (`/dev/sda`), and one with a `\` or a `.` in it. So is a switch whose
/// value starts with a drive or runs on into a path (`/x:C:/Windows`,
/// `/x://evil/s`): its value is a path, and the argument is judged as one.
pub(crate) fn is_switch(text: &str) -> bool {
    switch_names(text).is_some()
}

/// The names of the switches `text` is, in order (`/a:h/s/q` is `a`, `s` and
/// `q`), when it is one by [`is_switch`]; `None` for a path.
pub(crate) fn switch_names(text: &str) -> Option<Vec<&str>> {
    use shell_cassandra_core::{spelling, Flavour};
    let body = text.strip_prefix('/')?;
    if body.is_empty()
        || body.starts_with(['/', '\\'])
        || text.contains(['\\', '.'])
        || spelling::network(text, Flavour::Windows)
        || spelling::device(text, Flavour::Windows).is_some()
    {
        return None;
    }
    let drive = |value: &str| {
        let mut chars = value.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':')
    };
    let parts: Vec<&str> = body.split('/').collect();
    let run = parts.len() > 1;
    parts
        .into_iter()
        .map(|part| {
            let (name, value) = match part.split_once(':') {
                Some((name, value)) => (name, Some(value)),
                None => (part, None),
            };
            let named = !name.is_empty()
                && (!run || name.chars().count() <= RUN_NAME)
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '?'));
            (named && !value.is_some_and(drive)).then_some(name)
        })
        .collect()
}

/// The longest name of a switch written in a run of several (`/s/q`,
/// `/mir/np`): a longer part makes the text a path with folders.
const RUN_NAME: usize = 3;

/// The value of a `/NAME:value` switch whose name is one of `names`, without
/// case (`/LOG:C:\x.txt`, `/exclude:list.txt`): a value that is a path, which
/// [`is_switch`] leaves to be judged as one.
pub(crate) fn switch_value<'a>(text: &'a str, names: &[&str]) -> Option<&'a str> {
    let (name, value) = text.strip_prefix('/')?.split_once(':')?;
    names
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
        .then_some(value)
}

/// The arguments that are not `/X`-style switches.
pub(crate) fn plain(args: &[Arg]) -> Vec<&Arg> {
    args.iter()
        .filter(|arg| !arg.known().is_some_and(is_switch))
        .collect()
}
