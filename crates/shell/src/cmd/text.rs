// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Reading the text of a cmd command: unquoted operators, carets, variables
//! and escapes.

use std::ops::Range;

use super::{percent, place};
use crate::unit::{Arg, Split};

/// How many bytes of `rest`, the text after a `^`, the caret escapes: the
/// character after it, and when that is a line break (`\r\n` or `\n`), which
/// joins the next line, the first character of that line too.
pub(super) fn caret_escapes(rest: &str) -> usize {
    let line = if rest.starts_with("\r\n") {
        2
    } else {
        usize::from(rest.starts_with('\n'))
    };
    line + rest[line..].chars().next().map_or(0, char::len_utf8)
}

/// Where the first character of `text` that `stop` takes is, outside
/// double quotes and `%…%` (cmd puts a variable's value in before it reads
/// the word) and not escaped with `^`.
pub(super) fn find_unquoted(text: &str, stop: impl Fn(char) -> bool) -> Option<usize> {
    let mut quoted = false;
    let mut skip = 0;
    for (at, c) in text.char_indices() {
        if at < skip {
            continue;
        }
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '^' => skip = at + 1 + caret_escapes(&text[at + 1..]),
            '%' => {
                if let Some(close) = text[at + 1..].find('%') {
                    skip = at + close + 2;
                }
            }
            _ if stop(c) => return Some(at),
            _ => {}
        }
    }
    None
}

/// The text cmd runs for `text`, a comment the grammar reads, with a caret
/// before each `'VBS` outside double quotes, so the grammar no longer reads
/// a comment for it. cmd takes the caret off: `rd /s /q C:\ ^'VBS` runs as
/// `rd /s /q C:\ 'VBS` does. In quotes a caret stays, so a `'VBS` there
/// that the grammar may read a comment for (after a space or a tab, or at
/// the start) cannot be read: `None`, as for a comment with no `'VBS`
/// outside quotes to put a caret before.
pub(super) fn vbs_read(text: &str) -> Option<String> {
    let mut read = String::with_capacity(text.len() + 16);
    let mut quoted = false;
    let mut escaped = false;
    let mut changed = false;
    let mut previous = None;
    for (at, c) in text.char_indices() {
        if !escaped && c == '\'' && text[at..].starts_with("'VBS") {
            if !quoted {
                read.push('^');
                changed = true;
            } else if matches!(previous, None | Some(' ' | '\t')) {
                return None;
            }
        }
        read.push(c);
        if escaped {
            escaped = false;
        } else if c == '"' {
            quoted = !quoted;
        } else if c == '^' && !quoted {
            escaped = true;
        }
        previous = Some(c);
    }
    changed.then_some(read)
}

/// An argument and where it is in the source.
pub(super) type Placed = (Arg, Range<usize>);

/// Where the first `&` or `|` outside double quotes and not escaped with
/// `^` is.
pub(super) fn unquoted_operator(text: &str) -> Option<usize> {
    match unquoted_any(text, &['&', '|']) {
        Scan::Found(at) => Some(at),
        Scan::Missing | Scan::Opaque(_) => None,
    }
}

/// `text` with each `%…%` taken out.
pub(super) fn without_substitutions(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        kept.push_str(&rest[..at]);
        let Some(close) = rest[at + 1..].find('%') else {
            kept.push_str(&rest[at..]);
            return kept;
        };
        rest = &rest[at + close + 2..];
    }
    kept.push_str(rest);
    kept
}

/// What a scan of a command's text for characters finds.
pub(super) enum Scan {
    /// The first of them outside double quotes and not escaped with `^`.
    Found(usize),
    Missing,
    /// A `%…%` in the text holds a quote, a caret or an operator, which cmd
    /// puts its value in for before it reads the quotes, the carets and the
    /// operators: where they are is only known when it runs. The first of
    /// the characters outside every `%…%`, wherever the quotes are.
    Opaque(Option<usize>),
}

/// Where the first of `found` outside double quotes (where a `^` is a
/// character) and not escaped with `^` is, as cmd reads the text: it puts in
/// the value of each `%…%` first (see [`percent::read`]).
pub(super) fn unquoted_any(text: &str, found: &[char]) -> Scan {
    let phase = percent::read(text, found, true);
    if phase.uncertain {
        Scan::Opaque(phase.first)
    } else {
        phase.unquoted.map_or(Scan::Missing, Scan::Found)
    }
}

/// `text` with cmd's escapes taken off (`^&` is `&`) and the variables that
/// name a known place put in; `None` when any other variable (`%X%`, `%%f`,
/// `!X!`), or one the line sets (or the PowerShell line that starts this
/// cmd), makes it known only when it runs.
pub(super) fn expand(text: &str, split: &Split) -> Option<String> {
    expand_variables(&unescape(text), split)
}

/// `text` with the variables that name a known place put in (see
/// [`expand`]), its carets left as they are.
pub(super) fn expand_variables(text: &str, split: &Split) -> Option<String> {
    if text.matches('!').count() >= 2 {
        return None;
    }
    let mut value = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        value.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after.find('%')?;
        let name = &after[..end];
        // A PowerShell line that starts this cmd may have changed it
        // (`$env:TEMP = …`, `Set-Item Env:TEMP …`): cmd is handed the
        // session's environment.
        if split.reassigned(name) || split.reassigned(&format!("env:{name}")) {
            return None;
        }
        value.push_str(place(name)?);
        rest = &after[end + 1..];
    }
    value.push_str(rest);
    Some(value)
}

/// `text` as cmd hands it to a program: the carets outside double quotes
/// taken off (`^"` is a quote cmd does not read as one, but the program
/// does), the ones inside kept. A caret and a line break go together.
pub(super) fn uncaret(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '^' if !quoted => {
                skip_line_break(&mut chars);
                if let Some(next) = chars.next() {
                    value.push(next);
                }
            }
            '"' => {
                quoted = !quoted;
                value.push(c);
            }
            _ => value.push(c),
        }
    }
    value
}

/// Take a line break, `\r\n` or `\n`, off `chars`, after the `^` that joins
/// the next line to this one.
pub(super) fn skip_line_break(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if chars.peek() == Some(&'\r') {
        chars.next();
    }
    if chars.peek() == Some(&'\n') {
        chars.next();
    }
}

/// cmd's escape character is `^`: `^&` is `&`, and a `^` before a line
/// break joins the next line.
pub(super) fn unescape(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '^' {
            skip_line_break(&mut chars);
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(c);
        }
    }
    value
}
