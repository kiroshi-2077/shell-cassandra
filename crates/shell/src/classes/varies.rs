//! Whether a POSIX shell text holds a character a host's C library may read
//! in a way of its own, found in one pass with a stack.

use std::collections::VecDeque;

use super::{blank, holds_control_blank};

/// What a POSIX shell is reading at a point of a text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Posix {
    /// Commands: where the scanner asks of every character.
    Code,
    /// Inside `( … )` or `$( … )`: commands, to the matching `)`.
    Paren,
    /// Inside `$(( … ))` or `(( … ))`: arithmetic, to its `))`, where `<<`
    /// is a shift.
    Arith,
    /// Inside a `( … )` of arithmetic.
    Group,
    /// Inside the `[ … ]` of a subscript (`a[1<<2]`, `${a[1<<2]}`, `$[1<<2]`),
    /// where `<<` is a shift.
    Bracket,
    /// Inside backticks: commands, to the closing one.
    Tick,
    /// Inside `${ … }`: a parameter and its operator's words.
    Brace,
    /// Inside double quotes: text, with expansions and substitutions in it.
    Double,
    /// The body of a here-document whose delimiter is not quoted: text as
    /// double quotes read it, a `"` a plain character.
    Here,
    /// Inside single quotes, or the body of a quoted here-document.
    Single,
    /// Inside a `$'…'`, where a backslash escapes.
    Ansi,
}

/// One level of what a POSIX shell is reading.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) kind: Posix,
    /// Whether an arithmetic expression or a subscript is this level or one
    /// that holds it, where `<<` is a shift and no here-document starts.
    pub(super) arith: bool,
}

/// Start reading `kind` inside what the stack holds.
pub(super) fn open(stack: &mut Vec<Frame>, kind: Posix) {
    let arith = matches!(kind, Posix::Arith | Posix::Group | Posix::Bracket)
        || stack.last().is_some_and(|frame| frame.arith);
    stack.push(Frame { kind, arith });
}

/// A here-document whose body is still to come, or being read.
pub(super) struct Document {
    pub(super) word: Vec<char>,
    /// Whether `<<-` takes the tabs off the front of the body's lines.
    pub(super) tabs: bool,
    /// Whether the delimiter had a quote or a backslash: the body is then
    /// plain text.
    pub(super) quoted: bool,
}

/// What a POSIX shell text holds that a host's C library may read in a way
/// of its own (see [`posix_varies`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Varies {
    /// Nothing: the line gets the answer of its ASCII twin.
    No,
    /// A blank where a scanner may ask, or a character past ASCII in the
    /// name of an assignment.
    Unknown,
    /// A here-document with a character past ASCII in its delimiter: the
    /// grammar is handed the same word for two of a length.
    Unreadable,
}

/// Whether a POSIX shell text holds a [`blank`] where a scanner may ask the C
/// library about it, or a character past ASCII in the name of an assignment
/// where a command's name or a prefix assignment may stand (see
/// [`assignment`]), or a here-document whose delimiter holds a character
/// past ASCII, which the grammar is handed as one word for every other
/// of its length. The grammars' scanners are handed a token at its start,
/// and read on through a word, so a blank counts where it
/// stands outside quotes, comments and escapes, inside `$( … )`, a backtick,
/// `$(( … ))` and `${ … }` wherever they stand, in the text of double quotes
/// and an unquoted here-document's body right after a bare `$` (which the
/// grammar reads as the `$` of the word after a space), and at the start of a
/// line of any here-document's body, after its white space. Not inside single
/// quotes, a `$'…'`, a comment, nor in a run of text in double quotes: where
/// it starts, goes on (after the quote, an escape or a line break) or follows
/// an expansion, it is text in every shell and the grammar is handed none. The text
/// is read in one pass, with a stack and no recursion, so its cost grows with
/// its length however it nests.
pub(crate) fn posix_varies(text: &str) -> Varies {
    if text.is_ascii() && !holds_control_blank(text) {
        return Varies::No;
    }
    Scan::new(text).run()
}

/// Why a character read where commands are does not end the usual way.
enum Stop {
    /// The position and the flags are already set: read on from there.
    Skip,
    /// A here-document's delimiter the grammar cannot be handed.
    Unreadable,
}

/// Where the pass stands in a word, a command and a line.
struct Place {
    /// Whether a word starts here.
    word_start: bool,
    /// Whether a command's name or a prefix assignment may stand here.
    cmd_pos: bool,
    line_start: bool,
}

/// The state of the one pass [`posix_varies`] makes, one method per state.
struct Scan {
    chars: Vec<char>,
    stack: Vec<Frame>,
    /// Where the pass stands.
    i: usize,
    unknown: bool,
    place: Place,
    /// Here-documents whose bodies are still to come.
    waiting: VecDeque<Document>,
    /// The body being read: its delimiter and where the stack stood.
    body: Option<(Document, usize)>,
}

impl Scan {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            stack: vec![Frame {
                kind: Posix::Code,
                arith: false,
            }],
            i: 0,
            unknown: false,
            place: Place {
                word_start: true,
                cmd_pos: true,
                line_start: true,
            },
            waiting: VecDeque::new(),
            body: None,
        }
    }

    fn at(&self, i: usize) -> Option<char> {
        self.chars.get(i).copied()
    }

    fn run(mut self) -> Varies {
        while let Some(c) = self.at(self.i) {
            if self.place.line_start {
                self.place.line_start = false;
                if self.body_line() {
                    continue;
                }
            }
            let context = self.stack.last().map_or(Posix::Code, |frame| frame.kind);
            let starts = match context {
                Posix::Single => {
                    if c == '\'' {
                        self.stack.pop();
                    }
                    false
                }
                Posix::Ansi => {
                    match c {
                        '\\' => self.i += 1,
                        '\'' => {
                            self.stack.pop();
                        }
                        _ => {}
                    }
                    false
                }
                Posix::Double | Posix::Here => self.text(c, context),
                Posix::Code
                | Posix::Paren
                | Posix::Arith
                | Posix::Group
                | Posix::Bracket
                | Posix::Tick
                | Posix::Brace => match self.code(c, context) {
                    Ok(starts) => starts,
                    Err(Stop::Skip) => continue,
                    Err(Stop::Unreadable) => return Varies::Unreadable,
                },
            };
            if c == '\n' {
                self.place.line_start = true;
            }
            self.place.word_start = starts;
            self.i += 1;
        }
        if self.unknown {
            Varies::Unknown
        } else {
            Varies::No
        }
    }

    /// Read the line of a here-document's body that starts here, if one is
    /// being read, and say whether the whole line is done with.
    fn body_line(&mut self) -> bool {
        let Some((document, base)) = &self.body else {
            return false;
        };
        let (quoted, base) = (document.quoted, *base);
        let i = self.i;
        let end = self
            .chars
            .get(i..)
            .and_then(|rest| rest.iter().position(|c| *c == '\n'))
            .map_or(self.chars.len(), |found| i + found);
        let line = self.chars.get(i..end).unwrap_or_default();
        let read = if document.tabs {
            let first = line.iter().position(|c| *c != '\t').unwrap_or(line.len());
            line.get(first..).unwrap_or_default()
        } else {
            line
        };
        let ends = read == document.word.as_slice();
        // Where a line starts, past its white space, is asked about.
        let asked = line
            .iter()
            .find(|c| !c.is_ascii_whitespace())
            .is_some_and(|c| blank(*c));
        if ends {
            self.end_body(base, end);
            return true;
        }
        if asked {
            self.unknown = true;
        }
        if quoted && self.stack.len() == base + 1 {
            // Plain text: only where it starts a line is asked.
            self.i = end;
            if self.at(self.i) == Some('\n') {
                self.i += 1;
                self.place.line_start = true;
            }
            return true;
        }
        false
    }

    /// The delimiter's line ends the body, which ends at `end`.
    fn end_body(&mut self, base: usize, end: usize) {
        self.stack.truncate(base);
        self.body = None;
        self.i = end;
        self.place.word_start = true;
        self.place.cmd_pos = true;
        // The next here-document starts after this line.
        if self.at(self.i) == Some('\n') {
            self.i += 1;
            self.place.line_start = true;
            self.start_next_body();
        }
    }

    /// Start reading the body of the next here-document waiting, if any.
    fn start_next_body(&mut self) {
        if let Some(next) = self.waiting.pop_front() {
            push_body(&mut self.stack, &next);
            self.body = Some((next, self.stack.len() - 1));
        }
    }

    /// Read a character of the text of double quotes or of an unquoted
    /// here-document's body, and say whether a word starts after it.
    fn text(&mut self, c: char, context: Posix) -> bool {
        let next = self.at(self.i + 1);
        let mut starts = false;
        match c {
            // An escape is read with the text, not asked about.
            '\\' => self.i += 1,
            '"' if context == Posix::Double => {
                self.stack.pop();
            }
            '$' if next == Some('(') && self.at(self.i + 2) == Some('(') => {
                open(&mut self.stack, Posix::Arith);
                self.i += 2;
            }
            '$' if next == Some('(') => {
                open(&mut self.stack, Posix::Paren);
                starts = true;
                self.place.cmd_pos = true;
                self.i += 1;
            }
            '$' if next == Some('{') => {
                open(&mut self.stack, Posix::Brace);
                self.i += 1;
            }
            // A `$` before a blank: the grammar reads one that some
            // library classes as a space as the end of a bare `$`,
            // and the next word as its name (`"$ x"` is `$x` to it).
            '$' if next.is_some_and(blank) => self.unknown = true,
            '`' => {
                open(&mut self.stack, Posix::Tick);
                starts = true;
                self.place.cmd_pos = true;
            }
            // Where an expansion ends, the text goes on as text in
            // every shell, and the grammar is handed no blank there
            // (`_`, or a character that is no name's where a name
            // ends), so its reading is the shell's: a blank there is
            // read whole (#400).
            _ => {}
        }
        starts
    }

    /// Read a character where commands, arithmetic or a parameter are read,
    /// and say whether a word starts after it.
    fn code(&mut self, c: char, context: Posix) -> Result<bool, Stop> {
        let depth = self.stack.len();
        self.word_head(c, context);
        self.code_char(c, context)?;
        let mut starts = c.is_ascii_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')');
        // A substitution or a group starts commands.
        let opened = self.stack.len() > depth
            && matches!(
                self.stack.last(),
                Some(Frame {
                    kind: Posix::Paren | Posix::Tick,
                    ..
                })
            );
        starts |= opened;
        if opened || matches!(c, ';' | '&' | '|' | '(' | '\n' | '`') {
            self.place.cmd_pos = true;
        }
        Ok(starts)
    }

    /// The word that starts here: a name and a `=` make an assignment, and a
    /// character past ASCII in the name makes zsh read one where bash runs a
    /// command.
    fn word_head(&mut self, c: char, context: Posix) {
        if self.place.word_start
            && self.place.cmd_pos
            && matches!(context, Posix::Code | Posix::Paren | Posix::Tick)
            && !c.is_ascii_whitespace()
            && !";&|()<>#".contains(c)
        {
            match assignment(&self.chars, self.i) {
                Some(true) => self.unknown = true,
                Some(false) => {}
                None => self.place.cmd_pos = keyword(&self.chars, self.i),
            }
        }
    }

    /// What a character does to the stack and the position where commands
    /// are read.
    fn code_char(&mut self, c: char, context: Posix) -> Result<(), Stop> {
        let arith = self.stack.last().is_some_and(|frame| frame.arith);
        let next = self.at(self.i + 1);
        let i = self.i;
        match c {
            '\\' => {
                if next.is_some_and(blank) {
                    self.unknown = true;
                }
                self.i += 1;
            }
            '\'' => open(&mut self.stack, Posix::Single),
            '"' => open(&mut self.stack, Posix::Double),
            '$' if next == Some('\'') => {
                open(&mut self.stack, Posix::Ansi);
                self.i += 1;
            }
            '$' if next == Some('(') && self.at(i + 2) == Some('(') => {
                open(&mut self.stack, Posix::Arith);
                self.i += 2;
            }
            '$' if next == Some('(') => {
                open(&mut self.stack, Posix::Paren);
                self.i += 1;
            }
            '$' if next == Some('{') => {
                open(&mut self.stack, Posix::Brace);
                self.i += 1;
            }
            '$' if next == Some('[') => {
                open(&mut self.stack, Posix::Bracket);
                self.i += 1;
            }
            '(' if self.place.word_start && next == Some('(') && !arith => {
                open(&mut self.stack, Posix::Arith);
                self.i += 1;
            }
            '(' if arith => open(&mut self.stack, Posix::Group),
            '(' => open(&mut self.stack, Posix::Paren),
            ')' if context == Posix::Arith && next == Some(')') => {
                self.stack.pop();
                self.i += 1;
            }
            ')' if matches!(context, Posix::Paren | Posix::Arith | Posix::Group) => {
                self.stack.pop();
            }
            // A subscript: `[` after a name, and inside one.
            '[' if context == Posix::Bracket
                || i.checked_sub(1)
                    .and_then(|p| self.at(p))
                    .is_some_and(|p| p.is_ascii_alphanumeric() || p == '_') =>
            {
                open(&mut self.stack, Posix::Bracket);
            }
            ']' if context == Posix::Bracket => {
                self.stack.pop();
            }
            '`' if context == Posix::Tick => {
                self.stack.pop();
            }
            '`' => open(&mut self.stack, Posix::Tick),
            '}' if context == Posix::Brace => {
                self.stack.pop();
            }
            '#' if self.place.word_start
                && !matches!(
                    context,
                    Posix::Brace | Posix::Arith | Posix::Group | Posix::Bracket
                ) =>
            {
                while self.at(self.i + 1).is_some_and(|c| c != '\n') {
                    self.i += 1;
                }
            }
            '<' if next == Some('<') && self.body.is_none() => {
                return self.shift_or_here(context, arith);
            }
            '\n' if self.body.is_none() && !self.waiting.is_empty() => {
                if !arith {
                    self.start_next_body();
                }
                self.place.line_start = true;
                self.place.word_start = true;
                self.place.cmd_pos = true;
                self.i += 1;
                return Err(Stop::Skip);
            }
            c if blank(c) => self.unknown = true,
            _ => {}
        }
        Ok(())
    }

    /// Read a `<<` that starts at the position: a here-string, a shift, or a
    /// here-document to come.
    fn shift_or_here(&mut self, context: Posix, arith: bool) -> Result<(), Stop> {
        self.i += 1;
        if self.at(self.i + 1) == Some('<') {
            // A here-string's word is a word.
            self.i += 1;
            return Ok(());
        }
        let tabs = self.at(self.i + 1) == Some('-');
        if tabs {
            self.i += 1;
        }
        while self.at(self.i + 1).is_some_and(|c| c == ' ' || c == '\t') {
            self.i += 1;
        }
        let read = delimiter(&self.chars, self.i + 1, tabs);
        if read.wide {
            return Err(Stop::Unreadable);
        }
        // Only where commands are read does `<<` start a here-document; in
        // arithmetic and a subscript it is a shift, and the word is read on.
        if matches!(context, Posix::Code | Posix::Paren | Posix::Tick) && !arith {
            self.waiting.push_back(read.document);
            self.i = read.end;
            self.place.word_start = false;
            return Err(Stop::Skip);
        }
        Ok(())
    }
}

/// Whether the word that starts at `at` is `NAME=` or `NAME+=` (a name of
/// letters, digits, `_` and characters past ASCII), and if it is, whether its
/// name holds a character past ASCII, which zsh reads as part of a name where
/// bash runs a command.
pub(super) fn assignment(chars: &[char], at: usize) -> Option<bool> {
    let mut wide = false;
    for (offset, c) in chars.get(at..)?.iter().enumerate() {
        match c {
            '=' if offset > 0 => return Some(wide),
            '+' if offset > 0 && chars.get(at + offset + 1) == Some(&'=') => return Some(wide),
            c if c.is_ascii_alphanumeric() || *c == '_' => {}
            c if !c.is_ascii() && !blank(*c) => wide = true,
            _ => return None,
        }
    }
    None
}

/// The most characters of a word read to tell whether it is a keyword: the
/// longest of them is `coproc`, six.
const LONGEST_KEYWORD: usize = 8;

/// Whether the word that starts at `at` is one after which a command's name
/// may stand again (`if`, `then`, `do`, `!`, `time` and the like).
pub(super) fn keyword(chars: &[char], at: usize) -> bool {
    let word: String = chars
        .get(at..)
        .unwrap_or_default()
        .iter()
        .take_while(|c| !c.is_whitespace() && !";&|()<>".contains(**c))
        .take(LONGEST_KEYWORD)
        .collect();
    matches!(
        word.as_str(),
        "if" | "then" | "else" | "elif" | "do" | "while" | "until" | "time" | "!" | "{" | "coproc"
    )
}

/// Start reading the body of a here-document: text as double quotes read it
/// when its delimiter was not quoted, plain text when it was.
pub(super) fn push_body(stack: &mut Vec<Frame>, document: &Document) {
    open(
        stack,
        if document.quoted {
            Posix::Single
        } else {
            Posix::Here
        },
    );
}

/// A here-document's delimiter as it is read (see [`delimiter`]).
pub(super) struct Delimiter {
    pub(super) document: Document,
    /// Where the delimiter ends.
    pub(super) end: usize,
    /// Whether a character past ASCII stands in it, quoted or not.
    pub(super) wide: bool,
}

/// The delimiter of a here-document that starts at `start` in `chars`, its
/// quotes and backslashes taken off, and where it ends: at an ASCII space or
/// one of `;&|<>()`, as the grammar reads it (it is handed no space past
/// ASCII). A quote holds spaces (`<<"E F"`).
pub(super) fn delimiter(chars: &[char], start: usize, tabs: bool) -> Delimiter {
    let mut word = Vec::new();
    let mut quoted = false;
    let mut quote: Option<char> = None;
    let mut wide = false;
    let mut i = start;
    while let Some(&c) = chars.get(i) {
        wide |= !c.is_ascii();
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                quoted = true;
            }
            (None, '\\') => {
                quoted = true;
                i += 1;
                if let Some(&next) = chars.get(i) {
                    wide |= !next.is_ascii();
                    word.push(next);
                }
            }
            (None, c)
                if (c.is_ascii() && c.is_whitespace())
                    || matches!(c, ';' | '&' | '|' | '<' | '>' | '(' | ')') =>
            {
                break;
            }
            (None, c) => word.push(c),
        }
        i += 1;
    }
    Delimiter {
        document: Document { word, tabs, quoted },
        end: i,
        wide,
    }
}
