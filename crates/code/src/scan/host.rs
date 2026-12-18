//! Where JavaScript holds a character its grammar's scanner reads by the C
//! library of the host.
//!
//! tree-sitter-javascript's scanner asks the C library whether a character is
//! a space (`iswspace`) at the start of a token, after a statement, in the
//! text of JSX and in the lookahead of an automatic semicolon; whether it is a
//! letter (`iswalpha`) in that lookahead right after `in` and `instanceof`;
//! and whether it is a digit (`iswdigit`) right after a `.` there and after a
//! `?.`. The libraries disagree past ASCII: glibc's and Apple's C locale class
//! no other character, musl's and Microsoft's class Unicode's, each by its own
//! table, and Microsoft's reads a character past U+FFFF by its low 16 bits.
//! The same code could then be read one way on one host and another way on
//! the next, so code that holds a blank where the scanner may ask, or a
//! character past ASCII at the places it asks about a letter or a digit, is
//! not read, and the reader's answer is the same on every host. A letter, an
//! identifier, an emoji or a word of another script anywhere else is read as
//! its ASCII twin is.
//!
//! The scanner asks nothing inside the token of a string, of a template's
//! text, of a regular expression or of a comment: those are the places a
//! character past ASCII may stand. Anything else counts, so where the scan
//! cannot tell code from a regular expression (a `/` after a `)`, a `]`, a
//! `}`, `++`, `--` or a keyword that may end a value), or from JSX (a `<`
//! where an operand goes), and where an HTML-like comment may start, every
//! character that counts after it does. A string, a template and a regular
//! expression end where the grammar ends them: an escape is read as the
//! grammar reads it (a backslash and a line break of `\r\n` is one), and a
//! regular expression ends at a `\n` and no other line break.

/// What the last token that is not white space was.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    /// Nothing, or an operator or a keyword after which an operand goes: a
    /// `/` starts a regular expression.
    Operand,
    /// A name, a number, a string, a template or a regular expression: a `/`
    /// divides.
    Value,
    /// Something a `/` may follow either way (`)`, `]`, `}`, `++`, `--`,
    /// `await`).
    Either,
}

/// What the scan is reading at a point of the code.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Code, and how many `{` it is inside of a template's `${`.
    Code(usize),
    Quote(char),
    Template,
    Line,
    Block,
    Regex {
        class: bool,
    },
}

/// Whether `c` ends a line in JavaScript.
fn line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The keywords after which JavaScript reads an operand: a `/` after one
/// starts a regular expression.
const OPERAND_KEYWORDS: [&str; 14] = [
    "return",
    "typeof",
    "instanceof",
    "in",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "extends",
    "export",
    "default",
];

/// How many characters past ASCII JavaScript `code` holds where the grammar's
/// scanner may ask the C library about them (see the module's documentation):
/// outside strings, templates' text, regular expressions and comments, and
/// everywhere after a place the scan cannot tell code from them. Linear in the
/// length of the code, with no recursion.
pub(crate) fn javascript(code: &str) -> usize {
    if code.is_ascii() && !code.bytes().any(|byte| matches!(byte, 0x1c..=0x1f)) {
        return 0;
    }
    HostScan::new(code).run()
}

/// Whether the cursor moves on past the character a step read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cursor {
    /// One character on.
    Advance,
    /// Not: the step changed the state, and the same character is read in
    /// it.
    Stay,
}

/// The scan of the characters a JavaScript code holds where the grammar's
/// scanner asks the host's C library about them.
struct HostScan {
    chars: Vec<char>,
    /// Where the cursor is.
    i: usize,
    stack: Vec<State>,
    /// The characters found.
    found: usize,
    /// Whether the scan is past a place it cannot tell code from the rest.
    loose: bool,
    last: Last,
    /// The name being read.
    word: String,
    /// Whether only white space came since the line began.
    first: bool,
    /// Whether only white space and comments came since the code began,
    /// where a hashbang may stand.
    head: bool,
}

impl HostScan {
    fn new(code: &str) -> Self {
        Self {
            chars: code.chars().collect(),
            i: 0,
            stack: vec![State::Code(0)],
            found: 0,
            loose: false,
            last: Last::Operand,
            word: String::new(),
            first: true,
            head: true,
        }
    }

    /// Walk the whole code, and how many characters it holds where the
    /// scanner asks.
    fn run(mut self) -> usize {
        while let Some(&c) = self.chars.get(self.i) {
            let next = self.chars.get(self.i + 1).copied();
            let state = self.stack.last().copied().unwrap_or(State::Code(0));
            if self.loose {
                self.found += usize::from(asked(&self.chars, self.i));
                self.i += 1;
                continue;
            }
            let cursor = match state {
                State::Quote(open) => {
                    self.in_quote(c, open);
                    Cursor::Advance
                }
                State::Template => {
                    self.in_template(c, next);
                    Cursor::Advance
                }
                State::Line => {
                    self.in_line(c);
                    Cursor::Advance
                }
                State::Block => {
                    if c == '*' && next == Some('/') {
                        self.stack.pop();
                        self.i += 1;
                    }
                    Cursor::Advance
                }
                State::Regex { class } => {
                    self.in_regex(c, class);
                    Cursor::Advance
                }
                State::Code(depth) => self.in_code(c, next, depth),
            };
            if cursor == Cursor::Advance {
                self.i += 1;
            }
        }
        self.found
    }

    /// A token ends: a value, an operand or either.
    fn pop_to(&mut self, last: Last) {
        self.stack.pop();
        self.last = last;
    }

    /// Read `c` in a string quoted with `open`.
    fn in_quote(&mut self, c: char, open: char) {
        match c {
            '\\' => self.i += escape(&self.chars, self.i),
            c if c == open => self.pop_to(Last::Value),
            '\n' | '\r' => {
                // A string does not run past a line.
                self.pop_to(Last::Value);
                self.first = true;
            }
            _ => {}
        }
    }

    /// Read `c` in a template's text.
    fn in_template(&mut self, c: char, next: Option<char>) {
        match c {
            '\\' => self.i += escape(&self.chars, self.i),
            '`' => self.pop_to(Last::Value),
            '$' if next == Some('{') => {
                self.stack.push(State::Code(1));
                self.last = Last::Operand;
                self.i += 1;
            }
            _ => {}
        }
    }

    /// Read `c` in a line comment.
    fn in_line(&mut self, c: char) {
        if line_end(c) {
            self.stack.pop();
            self.found += usize::from(asked(&self.chars, self.i));
            self.first = true;
        }
    }

    /// Read `c` in a regular expression, in a class (`[…]`) or not.
    fn in_regex(&mut self, c: char, class: bool) {
        match c {
            '\\' => self.i += 1,
            '[' => {
                self.stack.pop();
                self.stack.push(State::Regex { class: true });
            }
            ']' if class => {
                self.stack.pop();
                self.stack.push(State::Regex { class: false });
            }
            '/' if !class => self.pop_to(Last::Value),
            '\n' => {
                // A regular expression does not run past a line.
                self.pop_to(Last::Value);
                self.first = true;
            }
            _ => {}
        }
    }

    /// Read `c` in code inside `depth` braces of a template's `${`.
    fn in_code(&mut self, c: char, next: Option<char>, depth: usize) -> Cursor {
        if self.i == 0 && c == '\u{feff}' && !comment_follows(&self.chars, 1) {
            // A byte-order mark at the very start: the scanner asks about it
            // only to see whether an HTML-like comment follows, and none
            // does.
            return Cursor::Advance;
        }
        let at_line_start = self.first;
        if c.is_ascii() && !(c.is_ascii_alphanumeric() || matches!(c, '_' | '$')) {
            self.word.clear();
        }
        if line_end(c) {
            self.first = true;
        } else if !c.is_whitespace() {
            self.first = false;
        }
        if self.head && self.hashbang(c, next) {
            return Cursor::Stay;
        }
        if c.is_ascii() && blank(c) {
            // An ASCII control Microsoft's library reads as a space.
            self.found += 1;
        }
        if !c.is_ascii() {
            self.found += usize::from(asked(&self.chars, self.i));
            // A name, as far as the scan needs to know.
            self.last = Last::Value;
            self.word.clear();
            return Cursor::Advance;
        }
        self.ascii(c, next, depth, at_line_start);
        Cursor::Advance
    }

    /// Whether `c` starts a hashbang at the start of the code, as the grammar
    /// reads one after the white space and comments that start it: then it
    /// is a line comment.
    fn hashbang(&mut self, c: char, next: Option<char>) -> bool {
        if c == '#' && next == Some('!') {
            self.head = false;
            self.stack.push(State::Line);
            return true;
        }
        if !(c.is_whitespace() || blank(c) || (c == '/' && matches!(next, Some('/' | '*')))) {
            self.head = false;
        }
        false
    }

    /// Read the ASCII character `c` in code: it starts a string, a comment,
    /// a template, JSX, or is a name, a bracket or an operator.
    fn ascii(&mut self, c: char, next: Option<char>, depth: usize, at_line_start: bool) {
        match c {
            '\'' | '"' => self.stack.push(State::Quote(c)),
            '`' => self.stack.push(State::Template),
            '/' if next == Some('/') => {
                self.stack.push(State::Line);
                self.i += 1;
            }
            '/' if next == Some('*') => {
                self.stack.push(State::Block);
                self.i += 1;
            }
            '/' => match self.last {
                Last::Operand => self.stack.push(State::Regex { class: false }),
                Last::Value => self.last = Last::Operand,
                Last::Either => self.loose = true,
            },
            '{' if depth > 0 => {
                self.stack.pop();
                self.stack.push(State::Code(depth + 1));
                self.last = Last::Operand;
            }
            '}' if depth == 1 => {
                // The end of a template's `${ … }`.
                self.stack.pop();
            }
            '}' if depth > 1 => {
                self.stack.pop();
                self.stack.push(State::Code(depth - 1));
                self.last = Last::Either;
            }
            ')' | ']' | '}' => self.last = Last::Either,
            '<' if i_starts(&self.chars, self.i, "<!--") => self.loose = true,
            '-' if i_starts(&self.chars, self.i, "-->") => self.loose = true,
            '<' if next.is_some_and(|b| {
                !b.is_ascii() || b.is_ascii_alphabetic() || matches!(b, '_' | '$' | '>' | '/')
            }) && (self.last != Last::Value || at_line_start) =>
            {
                // JSX.
                self.loose = true;
            }
            '+' | '-' if next == Some(c) => {
                self.last = Last::Either;
                self.i += 1;
            }
            c if c.is_ascii_alphanumeric() || c == '_' || c == '$' => self.name_char(c, next),
            c if c.is_whitespace() => {}
            '.' if next.is_some_and(|n| n.is_ascii_digit()) => self.last = Last::Value,
            _ => self.last = Last::Operand,
        }
    }

    /// A character of a name; at its end, what the name makes of the `/`
    /// after it.
    fn name_char(&mut self, c: char, next: Option<char>) {
        self.word.push(c);
        let ends = next.is_none_or(|n| !(n.is_ascii_alphanumeric() || n == '_' || n == '$'));
        if ends {
            self.last = if OPERAND_KEYWORDS.contains(&self.word.as_str()) {
                Last::Operand
            } else if matches!(self.word.as_str(), "await" | "yield" | "of" | "let") {
                Last::Either
            } else {
                Last::Value
            };
        }
    }
}

/// How many characters after a backslash in a string or a template the grammar
/// reads as its escape: the one, or two when it is a line break written with
/// a carriage return (`\r\n`, `\r` and U+2028, `?` and `\n`, as its escape
/// sequence is written).
fn escape(chars: &[char], at: usize) -> usize {
    let long = matches!(chars.get(at + 1), Some('\r' | '?'))
        && matches!(chars.get(at + 2), Some('\n' | '\u{2028}' | '\u{2029}'));
    if long {
        2
    } else {
        1
    }
}

/// A character past ASCII that some C library reads as a space or a blank:
/// Unicode's white space (U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028,
/// U+2029, U+202F, U+205F, U+3000) and U+180E, U+200B to U+200D, U+2060 and
/// U+FEFF, the ASCII controls U+001C to U+001F, and a character past U+FFFF
/// whose low 16 bits are one or an ASCII white space (U+10009 to U+1000D, U+1001C to U+1001F and U+10020 are;
/// Microsoft's library reads it so). Unicode's properties are the same on
/// every host; the libraries' tables are not, so this is a fixed one that
/// holds all of them.
pub(super) fn blank(c: char) -> bool {
    let low = |c: char| {
        if c.is_ascii() {
            matches!(c, '\u{9}'..='\u{d}' | '\u{1c}'..='\u{1f}' | ' ')
        } else {
            c.is_whitespace()
                || matches!(
                    c,
                    '\u{180e}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
                )
        }
    };
    let code = u32::from(c);
    if code > 0xFFFF {
        char::from_u32(code & 0xFFFF).is_some_and(low)
    } else {
        // The ASCII control characters U+001C to U+001F are white space to a
        // library whose table classes them so (Microsoft's), and no other
        // ASCII character is read differently by any.
        matches!(c, '\u{1c}'..='\u{1f}') || (!c.is_ascii() && low(c))
    }
}

/// Whether the character at `at` is one the scanner may ask the C library
/// about where it stands in code: a blank, or any character past ASCII right
/// after a `?.` (where `iswdigit` is asked of the next character), or right
/// after a `.` or the word `in` or `instanceof` that starts a line (where
/// the lookahead of an automatic semicolon asks `iswdigit` and `iswalpha`).
fn asked(chars: &[char], at: usize) -> bool {
    let Some(&c) = chars.get(at) else {
        return false;
    };
    if blank(c) {
        return true;
    }
    if c.is_ascii() {
        return false;
    }
    let before = chars.get(..at).unwrap_or_default();
    if before.last() == Some(&'.') {
        let dot = before.len() - 1;
        return before.get(dot.wrapping_sub(1)) == Some(&'?')
            || starts_line(before.get(..dot).unwrap_or_default());
    }
    let word: Vec<char> = before
        .iter()
        .rev()
        .take(11)
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
        .copied()
        .collect();
    let word: String = word.into_iter().rev().collect();
    (word == "in" || word == "instanceof")
        && starts_line(before.get(..before.len() - word.len()).unwrap_or_default())
}

/// Whether nothing but white space, or a block comment, stands in `before`
/// since the last line break: what follows starts a line, where an automatic
/// semicolon may be looked for.
fn starts_line(before: &[char]) -> bool {
    for (at, &c) in before.iter().enumerate().rev() {
        if line_end(c) {
            return true;
        }
        if !(c.is_whitespace() || blank(c)) {
            return c == '/' && at > 0 && before.get(at - 1) == Some(&'*');
        }
    }
    true
}

/// Whether an HTML-like comment (`<!--` or `-->`) starts at `at` or after the
/// white space from there: what the scanner looks for at the start of the
/// code, after it has skipped white space.
fn comment_follows(chars: &[char], at: usize) -> bool {
    let rest = chars.get(at..).unwrap_or_default();
    let start = rest
        .iter()
        .position(|&c| !(c.is_whitespace() || blank(c)))
        .unwrap_or(rest.len());
    let at = at + start;
    i_starts(chars, at, "<!--") || i_starts(chars, at, "-->")
}

/// Whether `chars` holds `needle` at `at`.
fn i_starts(chars: &[char], at: usize, needle: &str) -> bool {
    needle
        .chars()
        .enumerate()
        .all(|(offset, c)| chars.get(at + offset) == Some(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_in_code_counts() {
        assert_eq!(javascript("x\u{3000}= 1"), 1);
        assert_eq!(javascript("a;\u{a0}b"), 1);
        assert_eq!(javascript("a\u{2028}b"), 1);
        assert_eq!(javascript("a\u{feff}"), 1);
        assert_eq!(javascript("x = `${y\u{3000}}`"), 1);
        assert_eq!(javascript("x = `a${`b${c\u{3000}}`}`"), 1);
        assert_eq!(javascript("x\u{13000}= 1"), 1);
    }

    #[test]
    fn a_byte_order_mark_that_starts_the_code_does_not_unless_a_comment_follows() {
        assert_eq!(javascript("\u{feff}a"), 0);
        assert_eq!(javascript("\u{feff}// c\na"), 0);
        assert_eq!(javascript("\u{feff}\"use strict\"; caf\u{e9}"), 0);
        assert_eq!(javascript("\u{feff}<!-- a\nb"), 1);
        assert_eq!(javascript("\u{feff} \u{3000}<!-- a\nb"), 2);
        assert_eq!(javascript("\u{feff}\n--> a\nb"), 1);
        assert_eq!(javascript("\u{feff}-->a"), 1);
        assert_eq!(javascript("\u{feff}\u{feff}a"), 1);
        assert_eq!(javascript("\u{feff}\u{3000}a"), 1);
        assert_eq!(javascript("a\n\u{feff}b"), 1);
    }

    #[test]
    fn an_ascii_control_a_library_reads_as_a_space_counts_in_code_only() {
        assert_eq!(javascript("x\u{1c}= 1; '\u{e9}'"), 1);
        assert_eq!(javascript("x\u{1f}= 1; '\u{e9}'"), 1);
        assert_eq!(javascript("x\u{1b}= 1; '\u{e9}'"), 0);
        assert_eq!(javascript("x\u{20}= 1; '\u{e9}'"), 0);
        assert_eq!(javascript("x = '\u{1c}' // \u{1d}"), 0);
        assert_eq!(javascript("f(a) / b; '\u{1c}'"), 1);
        assert!(blank('\u{1c}') && blank('\u{1f}') && !blank('\u{1b}') && !blank(' '));
    }

    #[test]
    fn a_letter_an_identifier_or_an_emoji_in_code_does_not() {
        assert_eq!(javascript("const caf\u{e9} = 1"), 0);
        assert_eq!(javascript("let \u{540d}\u{524d} = 2"), 0);
        assert_eq!(javascript("x = \u{1f389}"), 0);
        assert_eq!(javascript("a\nbegin\u{e9} + 1"), 0);
        assert_eq!(javascript("a\n\u{e9}b = 1"), 0);
        assert_eq!(javascript("x = `${caf\u{e9}}`"), 0);
    }

    #[test]
    fn where_the_scanner_asks_of_a_letter_or_a_digit_a_character_counts() {
        assert_eq!(javascript("a\n.\u{663}"), 1);
        assert_eq!(javascript("a?.\u{663}"), 1);
        assert_eq!(javascript("a ?.\u{e9}b"), 1);
        assert_eq!(javascript("a\nin\u{e9}"), 1);
        assert_eq!(javascript("a\ninstanceof\u{e9}"), 1);
        assert_eq!(javascript("a\n  .\u{e9}"), 1);
        assert_eq!(javascript("a\n/* c */ .\u{e9}"), 1);
        assert_eq!(javascript("a // c\n.\u{e9}"), 1);
        assert_eq!(javascript(".\u{e9}"), 1);
        assert_eq!(javascript("a\nin \u{e9}"), 0);
    }

    #[test]
    fn a_character_after_a_dot_or_in_that_starts_no_line_does_not() {
        assert_eq!(javascript("this.\u{e9}tat = 1"), 0);
        assert_eq!(javascript("console.log(Math.\u{3c0})"), 0);
        assert_eq!(javascript("[...\u{e9}l\u{e9}ments]"), 0);
        assert_eq!(javascript("f({...donn\u{e9}es})"), 0);
        assert_eq!(javascript("x = in\u{e9}l\u{e9}gant"), 0);
        assert_eq!(javascript("a\nx = in\u{e9}"), 0);
        assert_eq!(javascript("a.b\n.c.\u{e9}"), 0);
        assert_eq!(javascript("a\nx.in\u{e9}"), 0);
        assert_eq!(javascript("a\nxin\u{e9}"), 0);
        assert_eq!(javascript("a\n\u{e9}in\u{e9}"), 0);
    }

    #[test]
    fn a_string_a_template_and_a_regular_expression_end_where_the_grammar_ends_them() {
        // A backslash and a line break of a carriage return and a line feed
        // is one escape: the string goes on, and ends at its quote.
        assert_eq!(javascript("x = \"a\\\r\n`\"\n\u{3000}"), 1);
        assert_eq!(javascript("x = 'a\\\r\n`'\n\u{3000}"), 1);
        assert_eq!(javascript("x = `a\\\r\n`\n\u{3000}"), 1);
        assert_eq!(javascript("x = 'a\\?\n`'\n\u{3000}"), 1);
        assert_eq!(javascript("x = 'a\\\r\u{2028}`'\n\u{3000}"), 1);
        assert_eq!(javascript("x = 'a\\\n`'\n\u{3000}"), 1);
        // A regular expression ends at a line feed, not at another break.
        assert_eq!(javascript("x = /a\r`/\n\u{3000}"), 1);
        assert_eq!(javascript("x = /a\u{2028}`/\n\u{3000}"), 1);
        assert_eq!(javascript("x = /a\u{2029}`/\n\u{3000}"), 1);
        assert_eq!(javascript("x = /[a\r`]/\n\u{3000}"), 1);
        // A string holds a character past ASCII to its end.
        assert_eq!(javascript("x = 'a\\\r\n\u{3000}'"), 0);
    }

    #[test]
    fn a_hashbang_is_a_comment_after_white_space_and_comments_too() {
        assert_eq!(javascript("#!/usr/bin/env caf\u{e9}`\n\u{3000}"), 1);
        assert_eq!(javascript(" #!`\n\u{3000}"), 1);
        assert_eq!(javascript("\n#!`\n\u{3000}"), 1);
        assert_eq!(javascript("/* a */ #!`\n\u{3000}"), 1);
        assert_eq!(javascript("// a\n#!`\n\u{3000}"), 1);
        assert_eq!(javascript("\u{feff}#!`\n\u{3000}"), 1);
        // After code it is no comment: the backtick starts a template.
        assert_eq!(javascript("x\n#!`\n\u{3000}`"), 0);
    }

    #[test]
    fn a_tag_named_past_ascii_is_read_as_jsx() {
        assert_eq!(javascript("x = <\u{e9}>`</\u{e9}>\n\u{3000}"), 1);
        assert_eq!(javascript("x = <a>`</a>\n\u{3000}"), 1);
        assert_eq!(javascript("x = <\u{65e5}\u{672c} />\n'\u{3000}'"), 1);
        assert_eq!(javascript("a < \u{e9}; 'a\u{3000}'"), 0);
    }

    #[test]
    fn a_character_past_u_ffff_with_an_ascii_white_space_in_its_low_bits_is_a_blank() {
        for blank in [
            "\u{10009}",
            "\u{1000a}",
            "\u{1000d}",
            "\u{1001c}",
            "\u{10020}",
        ] {
            assert_eq!(javascript(&format!("x{blank}= 1")), 1, "{blank:?}");
        }
        assert_eq!(javascript("x\u{10041}= 1"), 0);
        assert_eq!(javascript("x\u{1000e}= 1"), 0);
    }

    #[test]
    fn strings_templates_comments_and_expressions_hold_them() {
        assert_eq!(javascript("console.log('caf\u{e9}')"), 0);
        assert_eq!(javascript("console.log(\"\u{3000}\")"), 0);
        assert_eq!(javascript("console.log(`caf\u{e9} ${x}`)"), 0);
        assert_eq!(javascript("x // caf\u{e9}\ny"), 0);
        assert_eq!(javascript("x /* caf\u{e9}\n\u{3000} */ y"), 0);
        assert_eq!(javascript("x = /caf\u{e9}\u{3000}/.test(y)"), 0);
        assert_eq!(javascript("x = 1 / 2; 'caf\u{e9}'"), 0);
        assert_eq!(javascript("#!/usr/bin/env node\u{2028}x"), 1);
        assert_eq!(javascript("#!/usr/bin/env caf\u{e9}\nx"), 0);
        // A line break ends a comment, and the character after it is code.
        assert_eq!(javascript("x // a\u{2028}\u{3000}"), 2);
    }

    #[test]
    fn where_code_cannot_be_told_from_the_rest_every_character_counts() {
        assert_eq!(javascript("f(a) / b; 'a\u{3000}'"), 1);
        assert_eq!(javascript("if (a) /x/.test(b); 'a\u{3000}'"), 1);
        assert_eq!(javascript("a++ / 2; 'a\u{3000}'"), 1);
        assert_eq!(javascript("x = <a>a\u{3000}</a>"), 1);
        assert_eq!(javascript("<!-- a\n'a\u{3000}'"), 1);
        assert_eq!(javascript("a\n<b>'a\u{3000}'"), 1);
        assert_eq!(javascript("a < b; 'a\u{3000}'"), 0);
        assert_eq!(javascript("await / 2; 'a\u{3000}'"), 1);
    }
}
