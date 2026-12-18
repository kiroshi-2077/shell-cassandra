//! What the script of a `sed` runs, writes and reads besides editing its
//! text: the `e` command and the `e` flag of `s` run a command, `w` and `W`
//! and the `w` flag of `s` write a file, and `r` and `R` read one. The script
//! is split only as far as it takes to find them: its addresses, its
//! commands and their flags, the text of `a`, `i` and `c`, and the parts of
//! `s` and `y` between their delimiters. A script that cannot be split
//! cleanly (a delimiter that is unusual, a part that ends differently in
//! GNU's reading and in BSD's, an escaped new line, an expansion where a
//! command or a flag stands) is unread, and so is a script a file holds.
//!
//! GNU `sed` ends the part of an `s` or `y` at the first delimiter that no
//! backslash escapes, and BSD's, like POSIX, not inside a bracket
//! expression of a pattern (`s/[^/]*$//`), where a backslash is a character
//! like any other and `[:class:]`, `[.symbol.]` and `[=class=]` are read
//! whole. The script is split both ways and each way that makes sense
//! counts: what either finds is found.

use std::collections::HashSet;

use crate::posix::OPAQUE;
use crate::unit::Arg;

/// What stands for a shell expansion in a script that holds some: the text
/// it expands to is not known, and only a place where any text may stand
/// takes it.
const HOLE: char = '\u{1}';

/// The delimiters of `s` and `y` that are read: any other is unusual.
const DELIMITERS: &str = "/|,#:;@%!_-+=~^.?*<>&'\"";

/// What the script of a `sed` line does besides editing its text.
#[derive(Debug, Default)]
pub(crate) struct Acts<'a> {
    /// The script that runs a command (`e`), when one does.
    pub(crate) runs: Option<&'a Arg>,
    /// The script that is not read: one the guard cannot split, one only
    /// known when it runs.
    pub(crate) unread: Option<&'a Arg>,
    /// The file a script is taken from (`-f`).
    pub(crate) script_file: Option<&'a Arg>,
    /// The files it writes (`w`, `W`, the `w` flag of `s`).
    pub(crate) writes: Vec<Arg>,
    /// The files it reads (`r`, `R`).
    pub(crate) reads: Vec<Arg>,
}

/// One piece of script as it was written, the same piece read by each way.
struct Piece {
    /// The characters, with a [`HOLE`] for each expansion.
    chars: Vec<char>,
    /// The text of each expansion, in order.
    holes: Vec<String>,
}

/// What the parts of one reading of a script found.
#[derive(Default)]
struct Found {
    runs: bool,
    writes: Vec<Arg>,
    reads: Vec<Arg>,
}

/// The script of the `sed` that is given `args`, and what it does.
pub(crate) fn read(args: &[Arg]) -> Acts<'_> {
    let mut acts = Acts::default();
    // Each script with how many bytes of its word are the option it is
    // joined to.
    let mut scripts: Vec<(&Arg, usize)> = Vec::new();
    let mut given = false;
    let mut operands: Vec<&Arg> = Vec::new();
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            operands.push(arg);
            continue;
        };
        if text == "--" {
            operands.extend(iter.by_ref());
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            match name {
                "expression" => {
                    given = true;
                    match value {
                        Some(_) => scripts.push((arg, "--expression=".len())),
                        None => scripts.extend(iter.next().map(|script| (script, 0))),
                    }
                }
                "file" => {
                    given = true;
                    acts.script_file = acts.script_file.or(Some(arg));
                    if value.is_none() {
                        iter.next();
                    }
                }
                "line-length" if value.is_none() => {
                    iter.next();
                }
                _ => {}
            }
            continue;
        }
        if text.len() < 2 || !text.starts_with('-') {
            operands.push(arg);
            continue;
        }
        for (at, letter) in text[1..].char_indices() {
            let rest = &text[1 + at + letter.len_utf8()..];
            match letter {
                'e' | 'f' | 'l' => {
                    if letter != 'l' {
                        given = true;
                    }
                    // The rest of the word is its value, or the next word.
                    let joined = text.len() - rest.len();
                    let value = if rest.is_empty() {
                        iter.next().map(|next| (next, 0))
                    } else {
                        Some((arg, joined))
                    };
                    match (letter, value) {
                        ('e', Some(value)) => scripts.push(value),
                        ('f', Some((file, _))) => {
                            acts.script_file = acts.script_file.or(Some(file));
                        }
                        _ => {}
                    }
                    break;
                }
                // The suffix of an edit in place, attached; BSD's, the next
                // word, when it is empty or starts with a dot.
                'i' => {
                    if rest.is_empty()
                        && iter
                            .peek()
                            .and_then(|next| next.known())
                            .is_some_and(|next| next.is_empty() || next.starts_with('.'))
                    {
                        iter.next();
                    }
                    break;
                }
                _ => {}
            }
        }
    }
    if !given {
        if let Some(first) = operands.first().copied() {
            scripts.push((first, 0));
        }
    }
    read_scripts(&scripts, &mut acts);
    acts
}

/// Read the scripts, joined in the order they were given, one to a line.
fn read_scripts<'a>(scripts: &[(&'a Arg, usize)], acts: &mut Acts<'a>) {
    let mut pieces = Vec::with_capacity(scripts.len());
    for &(arg, skip) in scripts {
        let Some(piece) = piece(arg, skip) else {
            acts.unread = acts.unread.or(Some(arg));
            return;
        };
        pieces.push(piece);
    }
    let mut chars = Vec::new();
    let mut holes = Vec::new();
    for piece in &pieces {
        if !chars.is_empty() {
            chars.push('\n');
        }
        chars.extend_from_slice(&piece.chars);
        holes.extend(piece.holes.iter().cloned());
    }
    let first = scripts.first().map(|(arg, _)| *arg);
    // For each position, how many holes come before it.
    let mut before = Vec::new();
    if !holes.is_empty() {
        let mut count = 0;
        before.reserve(chars.len() + 1);
        for c in &chars {
            before.push(count);
            count += usize::from(*c == HOLE);
        }
        before.push(count);
    }
    let mut found: Option<Found> = None;
    for brackets in [false, true] {
        let mut reading = Reading {
            chars: &chars,
            at: 0,
            brackets,
            holes: &holes,
            before: &before,
            found: Found::default(),
        };
        if reading.script().is_some() {
            let one = reading.found;
            found = Some(match found {
                None => one,
                Some(mut other) => {
                    other.runs |= one.runs;
                    other.writes.extend(one.writes);
                    other.reads.extend(one.reads);
                    other
                }
            });
        }
    }
    let Some(found) = found else {
        acts.unread = acts.unread.or(first);
        return;
    };
    if found.runs {
        acts.runs = scripts
            .iter()
            .zip(&pieces)
            .find(|(_, piece)| piece.chars.contains(&'e'))
            .map(|((arg, _), _)| *arg)
            .or(first);
    }
    for (files, found) in [
        (&mut acts.writes, found.writes),
        (&mut acts.reads, found.reads),
    ] {
        let mut seen = HashSet::new();
        for file in found {
            if seen.insert(file.clone()) {
                files.push(file);
            }
        }
    }
}

/// The characters of `arg`, with a hole for each expansion; `None` for a
/// word only known when it runs, whose script is not its text.
fn piece(arg: &Arg, skip: usize) -> Option<Piece> {
    match arg {
        Arg::Known(text) if !text.contains(HOLE) => Some(Piece {
            chars: text.get(skip..)?.chars().collect(),
            holes: Vec::new(),
        }),
        // Each expansion of a template stands as `$__v`.
        Arg::Template { text, .. } if !text.contains(HOLE) => {
            let mut chars = Vec::new();
            let mut holes = Vec::new();
            let mut parts = text.get(skip..)?.split(OPAQUE);
            chars.extend(parts.next().unwrap_or_default().chars());
            for part in parts {
                chars.push(HOLE);
                holes.push(OPAQUE.to_string());
                chars.extend(part.chars());
            }
            Some(Piece { chars, holes })
        }
        _ => None,
    }
}

/// One reading of the joined script.
struct Reading<'a> {
    chars: &'a [char],
    at: usize,
    /// Whether a bracket expression holds a delimiter (BSD's and POSIX's
    /// reading) or not (GNU's).
    brackets: bool,
    /// The text of each expansion, in order, and for each position of the
    /// script how many expansions come before it.
    holes: &'a [String],
    before: &'a [usize],
    found: Found,
}

impl Reading<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn take(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    fn blanks(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.at += 1;
        }
    }

    /// The commands of the script; `None` when it cannot be split.
    fn script(&mut self) -> Option<()> {
        loop {
            while matches!(self.peek(), Some(' ' | '\t' | '\n' | ';')) {
                self.at += 1;
            }
            if self.peek().is_none() {
                return Some(());
            }
            self.address()?;
            self.blanks();
            while self.peek() == Some('!') {
                self.at += 1;
                self.blanks();
            }
            let command = self.take()?;
            match command {
                '{' => {}
                '}' | '=' | 'd' | 'D' | 'g' | 'G' | 'h' | 'H' | 'n' | 'N' | 'p' | 'P' | 'x'
                | 'z' | 'F' => self.end()?,
                '#' => self.line(),
                ':' => {
                    self.blanks();
                    self.label()?;
                }
                'b' | 't' | 'T' => {
                    self.blanks();
                    self.label_or_none();
                    self.end()?;
                }
                'q' | 'Q' | 'l' | 'L' => {
                    self.blanks();
                    self.number();
                    self.end()?;
                }
                's' => self.substitute()?,
                'y' => self.transliterate()?,
                'a' | 'i' | 'c' => self.text(),
                'r' | 'R' => {
                    let name = self.file()?;
                    self.found.reads.push(name);
                }
                'w' | 'W' => {
                    let name = self.file()?;
                    self.found.writes.push(name);
                }
                'e' => {
                    self.found.runs = true;
                    self.line();
                }
                _ => return None,
            }
        }
    }

    /// The rest of the line, to its new line.
    fn line(&mut self) {
        while let Some(c) = self.take() {
            if c == '\n' {
                break;
            }
        }
    }

    /// After a command: a blank, then the end of the script, of the line, a
    /// `;`, a `}` or a comment.
    fn end(&mut self) -> Option<()> {
        self.blanks();
        match self.peek() {
            None | Some('\n' | ';' | '}' | '#') => Some(()),
            Some(_) => None,
        }
    }

    /// The digits of a line number in an address; `None` when an expansion
    /// stands among them.
    fn digits(&mut self) -> Option<()> {
        while matches!(self.peek(), Some('0'..='9')) {
            self.at += 1;
        }
        (self.peek() != Some(HOLE)).then_some(())
    }

    fn number(&mut self) {
        while matches!(self.peek(), Some('0'..='9' | HOLE)) {
            self.at += 1;
        }
    }

    /// The name of a label (`:a`), which a hole cannot make and which ends
    /// at a blank or a `;`.
    fn label(&mut self) -> Option<()> {
        let from = self.at;
        while !matches!(self.peek(), None | Some(' ' | '\t' | '\n' | ';')) {
            if self.peek() == Some(HOLE) {
                return None;
            }
            self.at += 1;
        }
        (self.at > from).then_some(())
    }

    fn label_or_none(&mut self) {
        while !matches!(self.peek(), None | Some(' ' | '\t' | '\n' | ';' | '}')) {
            self.at += 1;
        }
    }

    /// The addresses before a command, if any.
    fn address(&mut self) -> Option<()> {
        if !self.one()? {
            return Some(());
        }
        self.blanks();
        if self.peek() == Some(',') {
            self.at += 1;
            self.blanks();
            if matches!(self.peek(), Some('+' | '~')) {
                self.at += 1;
                self.digits()?;
            } else if !self.one()? {
                return None;
            }
        }
        Some(())
    }

    /// One address: a line number, `first~step`, `$` or a pattern with its
    /// flags; whether there was one.
    fn one(&mut self) -> Option<bool> {
        match self.peek() {
            // An expansion in a line number may be more script than a number
            // (`${X}p` with `X` set to `1e cmd;1`): the script is not read.
            Some(HOLE) => None,
            Some('0'..='9') => {
                self.digits()?;
                if self.peek() == Some('~') {
                    self.at += 1;
                    self.digits()?;
                }
                Some(true)
            }
            Some('$') => {
                self.at += 1;
                Some(true)
            }
            Some('/') => {
                self.at += 1;
                self.pattern('/', true)?;
                self.pattern_flags();
                Some(true)
            }
            Some('\\') => {
                self.at += 1;
                let delimiter = self.take()?;
                if !DELIMITERS.contains(delimiter) {
                    return None;
                }
                self.pattern(delimiter, true)?;
                self.pattern_flags();
                Some(true)
            }
            _ => Some(false),
        }
    }

    fn pattern_flags(&mut self) {
        while matches!(self.peek(), Some('I' | 'M')) {
            self.at += 1;
        }
    }

    /// Past one part that a `delimiter` ends: a backslash escapes the next
    /// character, and a bracket expression of a `regex` holds the
    /// delimiter, if this reading says so. An escaped new line is not read.
    fn pattern(&mut self, delimiter: char, regex: bool) -> Option<()> {
        while let Some(c) = self.take() {
            match c {
                '\\' => {
                    let escaped = self.take()?;
                    if escaped == '\n' {
                        return None;
                    }
                }
                '\n' => return None,
                '[' if regex && self.brackets => self.bracket()?,
                c if c == delimiter => return Some(()),
                _ => {}
            }
        }
        None
    }

    /// Past a bracket expression, its `[` read: a `^` and a `]` first belong
    /// to it, `[:class:]`, `[.symbol.]` and `[=class=]` are read whole, and a
    /// backslash is a character like any other.
    fn bracket(&mut self) -> Option<()> {
        if self.peek() == Some('^') {
            self.at += 1;
        }
        if self.peek() == Some(']') {
            self.at += 1;
        }
        while let Some(c) = self.take() {
            match c {
                ']' => return Some(()),
                '\n' => return None,
                '[' if matches!(self.peek(), Some(':' | '.' | '=')) => {
                    let kind = self.take()?;
                    let mut last = ' ';
                    loop {
                        let c = self.take()?;
                        if c == '\n' {
                            return None;
                        }
                        if c == ']' && last == kind {
                            break;
                        }
                        last = c;
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The delimiter of `s` and `y`.
    fn delimiter(&mut self) -> Option<char> {
        let delimiter = self.take()?;
        DELIMITERS.contains(delimiter).then_some(delimiter)
    }

    fn substitute(&mut self) -> Option<()> {
        let delimiter = self.delimiter()?;
        self.pattern(delimiter, true)?;
        self.pattern(delimiter, false)?;
        loop {
            match self.peek() {
                Some('g' | 'p' | 'i' | 'I' | 'm' | 'M' | '0'..='9') => self.at += 1,
                Some('e') => {
                    self.at += 1;
                    self.found.runs = true;
                }
                Some('w') => {
                    self.at += 1;
                    let name = self.file()?;
                    self.found.writes.push(name);
                    return Some(());
                }
                Some(HOLE) => return None,
                _ => return self.end(),
            }
        }
    }

    fn transliterate(&mut self) -> Option<()> {
        let delimiter = self.delimiter()?;
        self.pattern(delimiter, false)?;
        self.pattern(delimiter, false)?;
        self.end()
    }

    /// The text of `a`, `i` and `c`: after a backslash and a new line, or a
    /// blank, to the end of the line, which a backslash continues.
    fn text(&mut self) {
        self.blanks();
        if self.peek() == Some('\\') {
            self.at += 1;
            self.blanks();
            if self.peek() == Some('\n') {
                self.at += 1;
            }
        }
        while let Some(c) = self.take() {
            match c {
                '\\' => {
                    self.take();
                }
                '\n' => break,
                _ => {}
            }
        }
    }

    /// The file name that ends the command, to the end of the line: a file
    /// only known when it runs if it holds an expansion.
    fn file(&mut self) -> Option<Arg> {
        self.blanks();
        let from = self.at;
        while !matches!(self.peek(), None | Some('\n')) {
            self.at += 1;
        }
        let name = &self.chars[from..self.at];
        if name.is_empty() {
            return None;
        }
        if !name.contains(&HOLE) {
            return Some(Arg::Known(name.iter().collect()));
        }
        let mut next = self.before.get(from).copied().unwrap_or(0);
        let mut text = String::new();
        for c in name {
            if *c == HOLE {
                text.push_str(self.holes.get(next).map_or("$", String::as_str));
                next += 1;
            } else {
                text.push(*c);
            }
        }
        Some(Arg::Unknown(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(text: &str) -> Arg {
        Arg::Template {
            text: text.to_string(),
            source: format!("\"{text}\"").into(),
            runs: false,
        }
    }

    #[test]
    fn an_expansion_in_an_address_is_not_read() {
        // It may be more script than a number (#391).
        let args = [Arg::Known("-n".into()), template("$__vp")];
        let acts = read(&args);
        assert!(acts.unread.is_some(), "{acts:?}");
        let piece = piece(&args[1], 0).map(|piece| piece.chars);
        assert_eq!(piece, Some(vec![HOLE, 'p']));
    }
}
