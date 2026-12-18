//! The scan of JavaScript code: how deep its brackets, templates and JSX
//! nest, told apart from regular expressions and divisions, and how many
//! times an `await` stands before a `/`, counted in one pass over its
//! bytes before a grammar reads it.

use super::{
    host, name_byte, odd_at, opening, raw_awaits, raw_depth, Frame, Next, Scanned, Stack,
    MAX_ODD_SPACES,
};

/// The keywords after which JavaScript reads an operand: a `/` after one
/// starts a regular expression.
const OPERAND_KEYWORDS: [&[u8]; 14] = [
    b"return",
    b"typeof",
    b"instanceof",
    b"in",
    b"new",
    b"delete",
    b"void",
    b"throw",
    b"case",
    b"do",
    b"else",
    b"extends",
    b"export",
    b"default",
];

/// The names that are keywords in some places and names in others: a `/`
/// after one may be either.
const EITHER_KEYWORDS: [&[u8]; 4] = [b"await", b"yield", b"of", b"let"];

/// The keywords whose `(` opens the head of a statement: a `/` after its
/// `)` starts a regular expression.
const HEAD_KEYWORDS: [&[u8]; 4] = [b"if", b"while", b"for", b"with"];

/// Whether `text` at `at` ends a line, as JavaScript ends one: `\n`, `\r`,
/// U+2028 or U+2029.
fn line_end(text: &[u8], at: usize) -> bool {
    matches!(text[at], b'\n' | b'\r') || line_end_unicode(text, at)
}

/// Whether U+2028 or U+2029 stands at `at` in `text`.
fn line_end_unicode(text: &[u8], at: usize) -> bool {
    text[at..].starts_with("\u{2028}".as_bytes()) || text[at..].starts_with("\u{2029}".as_bytes())
}

/// Where the white space and comments at `at` in JavaScript `code` end, and
/// how many spaces of [`odd_space`] were among them, outside the comments.
fn blank(code: &str, at: usize) -> (usize, usize) {
    let text = code.as_bytes();
    let mut odd = 0;
    let mut end = at;
    while end < text.len() {
        if text[end..].starts_with(b"//") {
            while end < text.len() && !line_end(text, end) {
                end += 1;
            }
        } else if text[end..].starts_with(b"/*") {
            end = text[end + 2..]
                .windows(2)
                .position(|pair| pair == b"*/")
                .map_or(text.len(), |found| end + 2 + found + 2);
        } else if text[end].is_ascii_whitespace() {
            end += 1;
        } else if let Some(len) = odd_at(code, end) {
            if end > 0 || text[end] != 0xef {
                odd += 1;
            }
            end += len;
        } else {
            break;
        }
    }
    (end, odd)
}

/// What a scan of JavaScript `code` finds.
///
/// Its marks are the times an `await` stands before a `/` (see
/// [`raw_awaits`]), counted on the bytes alone.
///
/// Its depth counts the brackets of code left open, and each template and
/// `${…}` field. Strings, comments, templates' text, regular expressions
/// and the text of JSX are passed over, and each JSX element and `{…}` in
/// one counts. Where it cannot tell a regular expression from a division (a
/// `/` after a `}`, or after `await`, `yield`, `of` or `let`), or JSX from a
/// `<` (at the start of a line after a value), it only counts more: to the
/// end of the line every opener counts, no closer closes and nothing is
/// passed over; and to the end of the code if that line holds a template, a
/// block comment, a backslash or a `<`, which a line's end may not end. The
/// depth counted on the bytes alone ([`raw_depth`]) holds where this reads
/// the text otherwise than the grammar does.
pub(crate) fn javascript(code: &str) -> Scanned {
    JavaScriptLexer::new(code).run()
}

/// How far the scan of JavaScript is unsure of what the text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doubt {
    /// Sure.
    No,
    /// Unsure to the end of the line.
    ToLineEnd,
    /// Unsure to the end of the code.
    ToEnd,
}

/// What the last token that came before a name or an operator tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    /// Any other.
    Other,
    /// A keyword whose `(` heads a statement.
    Head,
    /// A `.`: a member's name follows, and no keyword is one.
    Member,
}

/// Where the walk goes on after a step of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// The step moved on: read the byte the cursor is at.
    Next,
    /// The step read a byte or less of the text: go on one byte past it.
    Onward,
}

/// The scan of JavaScript code: where it is in the code, and what it has met.
struct JavaScriptLexer<'t> {
    code: &'t str,
    text: &'t [u8],
    at: usize,
    marks: usize,
    stack: Stack,
    next: Next,
    doubt: Doubt,
    last: Last,
    odd: usize,
    /// The bytes the scan reads as code.
    code_at: Vec<bool>,
}

impl<'t> JavaScriptLexer<'t> {
    fn new(code: &'t str) -> Self {
        Self {
            code,
            text: code.as_bytes(),
            at: 0,
            marks: raw_awaits(code),
            stack: Stack::default(),
            next: Next::Operand,
            doubt: Doubt::No,
            last: Last::Other,
            odd: 0,
            code_at: vec![false; code.len()],
        }
    }

    /// Walk the whole code, and what the scan found in it.
    fn run(mut self) -> Scanned {
        self.skip_hashbang();
        while self.at < self.text.len() && !self.stack.too_deep() && self.odd <= MAX_ODD_SPACES {
            let byte = self.text[self.at];
            if self.doubt != Doubt::No {
                self.in_unsure(byte);
                continue;
            }
            match self.stack.top() {
                Some(Frame::Tag) => self.in_tag(byte),
                Some(Frame::Children) => self.in_children(byte),
                Some(Frame::Template) => self.in_template(byte),
                _ => self.in_code(byte),
            }
        }
        Scanned {
            depth: self.stack.most,
            marks: self.marks,
            odd: self.odd,
            backticks: 0,
            raw_depth: raw_depth(self.text, &self.code_at, false),
            raw_marks: self.marks,
            classed: host::javascript(self.code),
        }
    }

    /// The grammar reads a hashbang after the white space and the comments
    /// that start the code too (a byte-order mark, a line, a space).
    fn skip_hashbang(&mut self) {
        let (lead, spaces) = blank(self.code, 0);
        if self.text[lead..].starts_with(b"#!") {
            self.odd += spaces;
            self.at = lead;
            while self.at < self.text.len() && !line_end(self.text, self.at) {
                self.at += 1;
            }
        }
    }

    /// Read `byte` where the scan is unsure what the text is.
    fn in_unsure(&mut self, byte: u8) {
        let (text, at) = (self.text, self.at);
        if let Some(len) = odd_at(self.code, at) {
            self.odd += 1;
            self.at += len;
            return;
        }
        if line_end(text, at) && self.doubt == Doubt::ToLineEnd {
            self.doubt = Doubt::No;
            self.next = Next::Either;
        } else {
            match byte {
                b'(' | b'[' | b'{' => self.stack.push(Frame::Bracket(byte, false)),
                b'`' | b'\\' | b'<' => self.doubt = Doubt::ToEnd,
                b'/' if text.get(at + 1) == Some(&b'*') => self.doubt = Doubt::ToEnd,
                _ => {}
            }
        }
        self.at += 1;
    }

    /// Read `byte` inside a JSX tag.
    fn in_tag(&mut self, byte: u8) {
        let (text, at) = (self.text, self.at);
        let (blank_end, spaces) = blank(self.code, at);
        if blank_end > at {
            // A tag may hold comments: none of it ends the tag.
            self.odd += spaces;
            self.at = blank_end;
            return;
        }
        match byte {
            b'<' => self.stack.push(Frame::Tag),
            b'/' if text.get(at + 1) == Some(&b'>') => {
                self.stack.pop();
                self.at += 1;
                if self.stack.top() != Some(Frame::Children) {
                    self.next = Next::Operator;
                }
            }
            b'>' => {
                self.stack.pop();
                self.stack.push(Frame::Children);
            }
            b'{' => {
                self.stack.push(Frame::Field);
                self.next = Next::Operand;
            }
            b'"' | b'\'' => {
                self.at += 1;
                while self.at < text.len() && text[self.at] != byte {
                    self.at += 1;
                }
            }
            _ => {}
        }
        self.at += 1;
    }

    /// Read `byte` among the children of a JSX element.
    fn in_children(&mut self, byte: u8) {
        let text = self.text;
        match byte {
            b'{' => {
                self.stack.push(Frame::Field);
                self.next = Next::Operand;
            }
            b'<' if text.get(self.at + 1) == Some(&b'/') => {
                while self.at < text.len() && text[self.at] != b'>' {
                    self.at += 1;
                }
                self.stack.pop();
                if self.stack.top() != Some(Frame::Children) {
                    self.next = Next::Operator;
                }
            }
            b'<' => self.stack.push(Frame::Tag),
            _ => {}
        }
        self.at += 1;
    }

    /// Read `byte` in the text of a template.
    fn in_template(&mut self, byte: u8) {
        match byte {
            b'\\' => self.at += 1,
            b'`' => {
                self.stack.pop();
                self.next = Next::Operator;
            }
            b'$' if self.text.get(self.at + 1) == Some(&b'{') => {
                self.stack.push(Frame::Field);
                self.next = Next::Operand;
                self.at += 1;
            }
            _ => {}
        }
        self.at += 1;
    }

    /// Read `byte` in code.
    fn in_code(&mut self, byte: u8) {
        let (text, at) = (self.text, self.at);
        self.code_at[at] = true;
        let (blank_end, spaces) = blank(self.code, at);
        if blank_end > at {
            self.odd += spaces;
            // A line's end after a value may end a statement, after which
            // a `/` starts a regular expression; or not, when the next line
            // goes on with it: either.
            if self.next == Next::Operator && (at..blank_end).any(|i| line_end(text, i)) {
                self.next = Next::Either;
            }
            self.at = blank_end;
            return;
        }
        if name_byte(byte) || matches!(byte, b'$' | b'#' | b'\\') {
            self.name(byte);
            return;
        }
        if (text[at..].starts_with(b"<!--") || text[at..].starts_with(b"-->"))
            && self.html_comment() == Flow::Next
        {
            return;
        }
        let was_head = self.last == Last::Head;
        self.last = Last::Other;
        if self.operator(byte, was_head) == Flow::Onward {
            self.at += 1;
        }
    }

    /// A name, a keyword or a number, which starts with `byte`.
    fn name(&mut self, byte: u8) {
        let (text, code) = (self.text, self.code);
        let start = self.at;
        while self.at < text.len()
            && (name_byte(text[self.at]) || matches!(text[self.at], b'$' | b'#'))
            && odd_at(code, self.at).is_none()
        {
            self.at += 1;
        }
        if text.get(self.at) == Some(&b'\\') || start == self.at {
            // An escape in a name (`aw\u0061it`): a name, never a keyword.
            self.at = (self.at + 1).min(text.len());
            self.next = Next::Operator;
            self.last = Last::Other;
            return;
        }
        let word = &text[start..self.at];
        let member = self.last == Last::Member;
        // `for await (…)` heads a statement too.
        let head = !member
            && (HEAD_KEYWORDS.contains(&word) || (self.last == Last::Head && word == b"await"));
        self.last = if head { Last::Head } else { Last::Other };
        self.next = if member || byte.is_ascii_digit() {
            Next::Operator
        } else if OPERAND_KEYWORDS.contains(&word) {
            Next::Operand
        } else if EITHER_KEYWORDS.contains(&word) {
            Next::Either
        } else {
            Next::Operator
        };
        if byte.is_ascii_digit() && matches!(text.get(self.at), Some(b'.')) {
            // The fraction of a number: `1.5`, `1.e3`.
            self.at += 1;
            while self.at < text.len() && (name_byte(text[self.at]) || text[self.at] == b'.') {
                self.at += 1;
            }
        }
    }

    /// An HTML-like comment (`<!--`, `-->`) where one may stand. [`Flow::Next`]
    /// when the scan read it, [`Flow::Onward`] when it is operators.
    fn html_comment(&mut self) -> Flow {
        match self.next {
            // Where an operand goes, an HTML-like comment, to the end of the
            // line, as tree-sitter-javascript reads one.
            Next::Operand => {
                // It runs to a line feed or U+2028, U+2029, not to a carriage
                // return.
                while self.at < self.text.len()
                    && !(self.text[self.at] == b'\n' || line_end_unicode(self.text, self.at))
                {
                    self.at += 1;
                }
                Flow::Next
            }
            // After a value, `<`, `!`, `--` or `--`, `>`.
            Next::Operator => Flow::Onward,
            Next::Either => {
                self.doubt = Doubt::ToEnd;
                Flow::Next
            }
        }
    }

    /// A token that is no name, at the byte `byte`; `was_head` says the
    /// word before was a keyword whose `(` heads a statement.
    fn operator(&mut self, byte: u8, was_head: bool) -> Flow {
        let text = self.text;
        let at = self.at;
        match byte {
            b'\'' | b'"' => self.string(byte),
            b'`' => {
                self.stack.push(Frame::Template);
                self.next = Next::Operand;
            }
            b'/' => return self.slash(),
            b'(' => {
                self.stack.push(Frame::Bracket(b'(', was_head));
                self.next = Next::Operand;
            }
            b'[' | b'{' => {
                self.stack.push(Frame::Bracket(byte, false));
                self.next = Next::Operand;
            }
            b')' | b']' | b'}' => self.close(byte),
            b'?' if text.get(at + 1) == Some(&b'?') => {
                self.at += 1;
                self.next = Next::Operand;
            }
            b'?' if text.get(at + 1) == Some(&b'.')
                && !text.get(at + 2).is_some_and(u8::is_ascii_digit) =>
            {
                self.at += 1;
                self.last = Last::Member;
                self.next = Next::Operator;
            }
            b'?' | b':' | b',' | b';' => self.next = Next::Operand,
            b'.' => return self.dot(),
            b'+' | b'-' if text.get(at + 1) == Some(&byte) => {
                // `++` and `--` after a value leave a value.
                self.at += 1;
                if self.next != Next::Operator {
                    self.next = Next::Operand;
                }
            }
            b'<' => return self.less(),
            _ => self.next = Next::Operand,
        }
        Flow::Onward
    }

    /// A string, whose quote `byte` the cursor is at: it ends at its quote or
    /// at a line break that no escape holds.
    fn string(&mut self, byte: u8) {
        let text = self.text;
        self.at += 1;
        while self.at < text.len()
            && !matches!(text[self.at], b'\n' | b'\r')
            && text[self.at] != byte
        {
            if text[self.at] == b'\\' {
                self.at += 1;
                // A line break of a carriage return and a line feed (or `?`
                // and a line feed, as the grammar's escape sequence is
                // written) is one escape.
                if matches!(text.get(self.at), Some(b'\r' | b'?'))
                    && text.get(self.at + 1) == Some(&b'\n')
                {
                    self.at += 1;
                }
            }
            self.at += 1;
        }
        self.next = Next::Operator;
    }

    /// A `/`: a division, or the start of a regular expression.
    fn slash(&mut self) -> Flow {
        match self.next {
            Next::Operand => {
                let text = self.text;
                self.at += 1;
                let mut class = false;
                // The grammar's pattern runs to a line feed, no other line's
                // end.
                while self.at < text.len() && text[self.at] != b'\n' {
                    match text[self.at] {
                        b'\\' => self.at += 1,
                        b'[' => class = true,
                        b']' => class = false,
                        b'/' if !class => break,
                        _ => {}
                    }
                    self.at += 1;
                }
                self.next = Next::Operator;
            }
            Next::Operator => self.next = Next::Operand,
            Next::Either => {
                self.doubt = Doubt::ToLineEnd;
                return Flow::Next;
            }
        }
        Flow::Onward
    }

    /// A `)`, `]` or `}`, which `byte` is, closes what it can.
    fn close(&mut self, byte: u8) {
        self.next = match self.stack.top() {
            Some(Frame::Bracket(open, heads)) if open == opening(byte) => {
                self.stack.pop();
                if heads {
                    Next::Operand
                } else if byte == b'}' {
                    // A block, after which a `/` starts a regular
                    // expression, or an object, after which it divides.
                    Next::Either
                } else {
                    Next::Operator
                }
            }
            Some(Frame::Field) if byte == b'}' => {
                self.stack.pop();
                Next::Operator
            }
            _ => Next::Operator,
        };
    }

    /// A `.`: a spread, the fraction of a number, or a member.
    fn dot(&mut self) -> Flow {
        let (text, at) = (self.text, self.at);
        if text[at..].starts_with(b"...") {
            self.at += 2;
            self.next = Next::Operand;
        } else if text.get(at + 1).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
            while self.at < text.len() && name_byte(text[self.at]) {
                self.at += 1;
            }
            self.next = Next::Operator;
            return Flow::Next;
        } else {
            self.last = Last::Member;
            self.next = Next::Operator;
        }
        Flow::Onward
    }

    /// A `<`: a shift, a JSX element, or a comparison.
    fn less(&mut self) -> Flow {
        let (text, at) = (self.text, self.at);
        if text.get(at + 1) == Some(&b'<') {
            self.at += 1;
            self.next = Next::Operand;
        } else if self.next != Next::Operator
            && text
                .get(at + 1)
                .is_some_and(|&b| b.is_ascii_alphabetic() || b"_$>".contains(&b) || b >= 0x80)
        {
            if self.next == Next::Operand {
                // A JSX element: its tag, then its children.
                self.stack.push(Frame::Tag);
            } else {
                // JSX, or a `<` that goes on from the line before.
                self.doubt = Doubt::ToEnd;
                return Flow::Next;
            }
        } else {
            self.next = Next::Operand;
        }
        Flow::Onward
    }
}

/// Why the reader does not read JavaScript `code` that holds a character a
/// grammar's scanner reads by the host's C library, in words, or `None` when
/// it holds none.
pub(crate) fn javascript_refusal(code: &str) -> Option<&'static str> {
    (host::javascript(code) > 0)
        .then_some("holds a character that some systems read as a space or a letter")
}
