//! The scan of Python code: how deep its brackets, strings and replacement
//! fields nest, and how many stars stand after an operator, counted in one
//! pass over its bytes before a grammar reads it.

use super::{
    name_byte, odd_at, opening, raw_depth, raw_stars, Frame, Scanned, Stack, MAX_ODD_SPACES,
    MAX_STARS_AFTER_OPERATORS, STARLESS_KEYWORDS,
};

/// What a scan of Python `code` finds.
///
/// Its depth counts the brackets of code left open, and each string and
/// replacement field of a format string a field holds, as Python's own
/// tokenizer reads them: a string ends at its quote (in a raw string too, a
/// backslash keeps the character after it from ending it), a format string's
/// fields are code (`{{` is text), and a comment runs to the end of its
/// line.
///
/// Its marks are the stars (`*`, not `**`) that stand directly after an
/// operator (`+ - * / % @ & | ^ ~ < > ! =`, and `**`, but not after an
/// assignment, plain or augmented, which may unpack) or after a keyword of
/// [`STARLESS_KEYWORDS`]: `+*a`, `a == *b`, `not *a`, `@*a`. A starred
/// expression stands after an opening bracket, a comma, a colon, an
/// assignment (`x = *a, b`, `x += *a,`) or `in`, `for`, `return`, `yield`,
/// `lambda`, `import` or `except`, and those are not counted, nor is a star
/// in a string or a comment (but one in a replacement field is).
pub(crate) fn python(code: &str) -> Scanned {
    PythonLexer::new(code).run()
}

/// The bytes that stand for an operator, after which a star is no
/// starred expression.
const OPERATOR_BYTES: &[u8] = b"+-*/%@&|^~<>=!";

/// What the last token of code that is no space was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last<'t> {
    /// None yet.
    Start,
    /// A name, the bytes it is made of, and where it ends.
    Name { word: &'t [u8], end: usize },
    /// A string.
    String,
    /// Any other, by its byte.
    Byte(u8),
}

/// The scan of Python code: where it is in the code, and what it has met.
struct PythonLexer<'t> {
    code: &'t str,
    text: &'t [u8],
    at: usize,
    stack: Stack,
    marks: usize,
    last: Last<'t>,
    /// Whether the last `=` was an assignment, not `==` or `<=`.
    assigned: bool,
    odd: usize,
    backticks: usize,
    /// The bytes the scan reads as code.
    code_at: Vec<bool>,
}

impl<'t> PythonLexer<'t> {
    fn new(code: &'t str) -> Self {
        Self {
            code,
            text: code.as_bytes(),
            at: 0,
            stack: Stack::default(),
            marks: 0,
            last: Last::Start,
            assigned: false,
            odd: 0,
            backticks: 0,
            code_at: vec![false; code.len()],
        }
    }

    /// Walk the whole code, and what the scan found in it.
    fn run(mut self) -> Scanned {
        while self.at < self.text.len()
            && !self.stack.too_deep()
            && self.marks <= MAX_STARS_AFTER_OPERATORS
            && self.odd <= MAX_ODD_SPACES
            && self.backticks == 0
        {
            let byte = self.text[self.at];
            match self.stack.top() {
                Some(Frame::Text {
                    quote,
                    triple,
                    format,
                }) => self.in_string(byte, quote, triple, format),
                Some(Frame::Spec) => self.in_spec(byte),
                _ => self.in_code(byte),
            }
        }
        Scanned {
            depth: self.stack.most,
            marks: self.marks,
            odd: self.odd,
            backticks: self.backticks,
            raw_depth: raw_depth(self.text, &self.code_at, true),
            raw_marks: raw_stars(self.code),
            classed: 0,
        }
    }

    /// A replacement field opens at the cursor.
    fn open_field(&mut self) {
        self.stack.push(Frame::Field);
        self.last = Last::Byte(b'{');
    }

    /// Read `byte` in a string of the quote `quote`, a triple one or not,
    /// and a format string or not.
    fn in_string(&mut self, byte: u8, quote: u8, triple: bool, format: bool) {
        let text = self.text;
        if byte == b'\\' {
            // A backslash keeps the character after it from ending the
            // string, raw or not; a `{` after it still opens a field.
            let next = text.get(self.at + 1).copied();
            self.at += if matches!(next, Some(b'\\' | b'\'' | b'"' | b'\n' | b'\r')) {
                2
            } else {
                1
            };
            return;
        }
        if byte == quote && (!triple || text[self.at..].starts_with(&[quote; 3])) {
            self.stack.pop();
            self.at += if triple { 3 } else { 1 };
            self.last = Last::String;
            return;
        }
        // A line's end does not end a string of one quote: Python takes it
        // for an error, after which the reader reads nothing, and
        // tree-sitter-python reads on past one that comes before anything
        // else in the string (`'\n]'`).
        if format && byte == b'{' {
            if text.get(self.at + 1) == Some(&b'{') {
                self.at += 1;
            } else {
                self.open_field();
            }
        }
        self.at += 1;
    }

    /// Read `byte` in the format specification of a replacement field.
    fn in_spec(&mut self, byte: u8) {
        match byte {
            b'{' => self.open_field(),
            b'}' => {
                // The end of the field the specification is of.
                self.stack.pop();
                self.stack.pop();
            }
            // A quote is text to the grammar here: a specification ends at a
            // `}`, never at a quote.
            _ => {}
        }
        self.at += 1;
    }

    /// Read `byte` in code.
    fn in_code(&mut self, byte: u8) {
        let (text, code, at) = (self.text, self.code, self.at);
        self.code_at[at] = true;
        if byte == b'#' {
            while self.at < text.len() && text[self.at] != b'\n' {
                self.at += 1;
            }
            return;
        }
        if let Some(len) = odd_at(code, at) {
            // A space the grammar passes over, as it does any space; not a
            // byte-order mark that starts the code.
            if at > 0 || text[at] != 0xef {
                self.odd += 1;
            }
            self.at += len;
            return;
        }
        if byte == b'`' {
            self.backticks += 1;
            self.at += 1;
            return;
        }
        if byte == b'\'' || byte == b'"' {
            self.string_start(byte);
            return;
        }
        if name_byte(byte) {
            self.name();
            return;
        }
        if !self.punctuation(byte) {
            return;
        }
        if !byte.is_ascii_whitespace() && byte != b'\\' {
            if byte == b'=' {
                self.assigned = self.assigns();
            }
            self.last = Last::Byte(byte);
        }
        self.at += 1;
    }

    /// A string starts with the quote `byte`: as tree-sitter-python reads a
    /// string's start, any run of the letters `f`, `t`, `r`, `b` and `u`, in
    /// any case, directly before its quote, and a format string if `f` or
    /// `t` is among them.
    fn string_start(&mut self, byte: u8) {
        let prefix = match self.last {
            Last::Name { word, end }
                if end == self.at && word.iter().all(|b| b"ftrbuFTRBU".contains(b)) =>
            {
                Some(word)
            }
            _ => None,
        };
        let format = prefix.is_some_and(|word| word.iter().any(|b| b"ftFT".contains(b)));
        let triple = self.text[self.at..].starts_with(&[byte; 3]);
        self.stack.push(Frame::Text {
            quote: byte,
            triple,
            format,
        });
        self.at += if triple { 3 } else { 1 };
    }

    /// A name at the cursor.
    fn name(&mut self) {
        let start = self.at;
        while self.at < self.text.len()
            && name_byte(self.text[self.at])
            && odd_at(self.code, self.at).is_none()
        {
            self.at += 1;
        }
        self.last = Last::Name {
            word: &self.text[start..self.at],
            end: self.at,
        };
    }

    /// Whether the `=` at the cursor is an assignment, not `==`, `!=`, `:=`,
    /// `<=` or `>=` (but `<<=` and `>>=` are).
    fn assigns(&self) -> bool {
        let (text, at) = (self.text, self.at);
        let before = at.checked_sub(1).map(|i| text[i]);
        let twice = |b: u8| at >= 2 && text[at - 2] == b;
        text.get(at + 1) != Some(&b'=')
            && match before {
                Some(b'=' | b'!' | b':') => false,
                Some(b'<') => twice(b'<'),
                Some(b'>') => twice(b'>'),
                _ => true,
            }
    }

    /// A byte that is none of the above: a star, a bracket, a colon of a
    /// replacement field. Whether the scan goes on by remembering it: not
    /// when it read more than the byte.
    fn punctuation(&mut self, byte: u8) -> bool {
        match byte {
            b'*' if self.text.get(self.at + 1) == Some(&b'*') => {
                self.last = Last::Byte(b'*');
                self.at += 2;
                return false;
            }
            b'*' => {
                let after_operator = matches!(self.last, Last::Byte(last)
                    if OPERATOR_BYTES.contains(&last) && !(last == b'=' && self.assigned));
                let starless = matches!(self.last, Last::Name { word, .. }
                    if STARLESS_KEYWORDS.contains(&word));
                if after_operator || starless {
                    self.marks += 1;
                }
            }
            b'(' | b'[' | b'{' => self.stack.push(Frame::Bracket(byte, false)),
            b')' | b']' | b'}' => match self.stack.top() {
                Some(Frame::Bracket(open, _)) if open == opening(byte) => {
                    self.stack.pop();
                }
                Some(Frame::Field) if byte == b'}' => {
                    self.stack.pop();
                }
                _ => {}
            },
            b':' if self.stack.top() == Some(Frame::Field) => self.stack.push(Frame::Spec),
            b'!' if self.stack.top() == Some(Frame::Field)
                && self.text.get(self.at + 1) != Some(&b'=') =>
            {
                // A conversion (`!r`): its letter, then `:` or `}`.
                self.at += 2;
                return false;
            }
            _ => {}
        }
        true
    }
}
