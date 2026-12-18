// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the reader reads of code before it hands it to a grammar: a scan of
//! its text, in one pass with a stack of its own (no recursion), that says
//! how deep its brackets nest and counts the marks of the shapes a grammar
//! reads two ways at a cost no count of the parse sees. It only ever refuses
//! code: code it passes is parsed and read as before.

use crate::parse::MAX_TREE_DEPTH;

mod host;
#[cfg(feature = "ruby")]
mod host_ruby;
mod javascript;
#[cfg(feature = "perl")]
mod perl;
mod python;
#[cfg(feature = "ruby")]
mod ruby;

pub(crate) use javascript::{javascript, javascript_refusal};
#[cfg(feature = "perl")]
pub(crate) use perl::{perl, perl_refusal};
#[cfg(all(feature = "perl", feature = "__testing"))]
pub(crate) use perl::{perl_raw, Raw as PerlRaw};
pub(crate) use python::python;
#[cfg(feature = "ruby")]
pub(crate) use ruby::{ruby, ruby_refusal};
#[cfg(all(feature = "ruby", feature = "__testing"))]
pub(crate) use ruby::{ruby_raw, Raw};

/// What a scan found in code.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Scanned {
    /// The most openers left unclosed at once (see [`python`] and
    /// [`javascript`]), counted up to one past [`MAX_TREE_DEPTH`].
    pub(crate) depth: usize,
    /// The marks of a costly shape: in Python the stars where Python allows
    /// none, in JavaScript an `await` read before a `/`.
    pub(crate) marks: usize,
    /// The spaces the grammar passes over that the scan only reads as such
    /// by what the grammar's own rule says (see [`odd_space`]), outside a
    /// string or a comment: past [`MAX_ODD_SPACES`] the scan is not sure
    /// enough of what it read, and the code is not read.
    pub(crate) odd: usize,
    /// Backticks outside a string or a comment, in Python: no Python 3
    /// reads one, and tree-sitter-python takes one for a string's quote.
    pub(crate) backticks: usize,
    /// The same depth and marks counted on the bytes alone, with no
    /// reading of strings, comments, escapes or regular expressions (see
    /// [`raw_depth`], [`raw_stars`] and [`raw_awaits`]): no misreading of
    /// one can hide what they count, and code past their bounds is not read
    /// whatever the scan above found.
    pub(crate) raw_depth: usize,
    pub(crate) raw_marks: usize,
    /// The characters past ASCII JavaScript or Ruby holds where its
    /// grammar's scanner may ask the host's C library about them (see
    /// [`host::javascript`] and `host_ruby`): code that holds any is not
    /// read.
    pub(crate) classed: usize,
}

/// How many brackets may be left open at once, counted so that no
/// misreading of the text can make the count less than the grammar's (see
/// [`raw_depth`]), before the code is not read. That count is higher than
/// the grammar's in real code, whose strings and comments hold brackets
/// (the most real code comes to is 1,493); tree-sitter's parse overflowed a thread
/// of 1 MiB at 11,000 blocks nested by labels, with no more `await`s before
/// a `/` than [`MAX_AWAITED_SLASHES`] allows (shapes with an `await` at
/// each level overflow from some 2,200 levels, and need as many `await`s).
pub(crate) const MAX_RAW_DEPTH: usize = 2000;

/// How many stars after an operator (see [`raw_stars`]) Python may hold,
/// counted on its bytes alone, before it is not read. Strings and comments
/// count too (`c == '*'`, a list in a docstring): real code holds at most a
/// few dozen, and the costly shapes one for each few bytes, whose cost
/// grows with the square of the run (256 of them cost a few milliseconds).
pub(crate) const MAX_RAW_STARS: usize = 256;

/// Whether the character of `code` at byte `at` may be part of a name: an
/// ASCII letter or digit, `_`, `$` (for JavaScript), or a letter or digit
/// of Unicode, and the joiners a name may hold. Anything else is not.
fn raw_name_at(code: &str, at: usize) -> bool {
    let text = code.as_bytes();
    match text.get(at) {
        Some(&b) if b < 0x80 => b.is_ascii_alphanumeric() || b == b'_' || b == b'$',
        Some(_) => code
            .get(at..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '\u{200c}' | '\u{200d}')),
        None => false,
    }
}

/// The most brackets (`(`, `[` and `{`) left open at once in `text`,
/// counted so that no misreading of it can make the count less than the
/// grammar's. Every opener counts, in strings and comments too. A closer
/// closes the last opener left open where the scan of the text read code
/// (`code`) and no comment may be open by the bytes alone (in Python after
/// a `#` on its line, in JavaScript after `//`, `<!--` or `-->` on its line,
/// or between a `/*` and the next `*/`). Anywhere else it closes that
/// opener only when it is of its kind and nothing between them could start
/// or end a string, a comment, a regular expression, a template's text or
/// JSX (a quote, a backtick, `/`, `\`, `#`, `<`, `>`, `$` or anything not
/// ASCII): the grammar reads both as code, or both inside the same string or
/// comment, whatever reading of the text came before.
pub(crate) fn raw_depth(text: &[u8], code: &[bool], python: bool) -> usize {
    // How many bytes before each that could start or end a string, a
    // comment, a regular expression, a template's text or JSX.
    let plain = |byte: u8| {
        byte.is_ascii_alphanumeric() || b" \t\n\r_.,;:=+-*!?&|^%~@()[]{}".contains(&byte)
    };
    let mut marked = Vec::with_capacity(text.len() + 1);
    let mut non_plain = 0usize;
    marked.push(0usize);
    for &byte in text {
        non_plain += usize::from(!plain(byte));
        marked.push(non_plain);
    }
    let mut open: Vec<(usize, u8)> = Vec::new();
    let mut most = 0;
    // Whether a comment may be open, to the line's end and to a `*/`.
    let mut line_comment = false;
    let mut block_comment = false;
    let mut at = 0;
    while at < text.len() {
        let byte = text[at];
        let mut step = 1;
        match byte {
            b'\n' | b'\r' => line_comment = false,
            b'#' if python => line_comment = true,
            b'/' if !python && text.get(at + 1) == Some(&b'/') => line_comment = true,
            b'/' if !python && text.get(at + 1) == Some(&b'*') => {
                block_comment = true;
                step = 2;
            }
            b'*' if !python && block_comment && text.get(at + 1) == Some(&b'/') => {
                block_comment = false;
                step = 2;
            }
            b'<' if !python && text[at..].starts_with(b"<!--") => line_comment = true,
            b'-' if !python && text[at..].starts_with(b"-->") => line_comment = true,
            0xe2 if !python
                && (text[at..].starts_with("\u{2028}".as_bytes())
                    || text[at..].starts_with("\u{2029}".as_bytes())) =>
            {
                line_comment = false;
            }
            _ => {}
        }
        match byte {
            b'(' | b'[' | b'{' => {
                open.push((at, byte));
                most = most.max(open.len());
            }
            b')' | b']' | b'}' => {
                let sure = code.get(at) == Some(&true) && !line_comment && !block_comment;
                if open.last().is_some_and(|&(from, kind)| {
                    sure || (kind == opening(byte) && marked[at] == marked[from + 1])
                }) {
                    open.pop();
                }
            }
            _ => {}
        }
        at += step;
    }
    most
}

/// How many stars (`*` or `**`) of Python `code` stand after an operator, on
/// its bytes alone, counted up to one past [`MAX_RAW_STARS`]. Between the
/// operator and the star every byte that is not part of a name, an operator
/// or a bracket is passed over (spaces of any kind, line ends, a NUL, a
/// backslash, quotes), so no reading of a string, an escape or a comment can
/// hide one. An operator is `+ - * / % @ & | ^ ~ < > !`, `==`, `!=`, `<=`,
/// `>=` and `:=`, or a keyword of [`STARLESS_KEYWORDS`]; an assignment,
/// plain or augmented, may unpack, and a bracket, a comma or a colon may
/// stand before a star, and those are not counted.
pub(crate) fn raw_stars(code: &str) -> usize {
    let text = code.as_bytes();
    // Whether the byte at `j` is an operator, or ends a keyword, that a
    // star may not follow.
    let operator_at = |j: usize| match text[j] {
        b'=' => {
            let one = j.checked_sub(1).map(|i| text[i]);
            let two = j.checked_sub(2).map(|i| text[i]);
            match one {
                Some(b'=' | b'!' | b':') => true,
                Some(b'<') => two != Some(b'<'),
                Some(b'>') => two != Some(b'>'),
                _ => false,
            }
        }
        b'+' | b'-' | b'*' | b'/' | b'%' | b'@' | b'&' | b'|' | b'^' | b'~' | b'<' | b'>'
        | b'!' => true,
        byte if byte.is_ascii_alphanumeric() || byte == b'_' => {
            let mut start = j;
            while start > 0 && (text[start - 1].is_ascii_alphanumeric() || text[start - 1] == b'_')
            {
                start -= 1;
            }
            let starts_word = start == 0 || !raw_name_at(code, start - 1);
            starts_word && STARLESS_KEYWORDS.contains(&&text[start..=j])
        }
        _ => false,
    };
    let passed = |c: char| {
        c.is_whitespace()
            || matches!(c, '\0' | '\\' | '\'' | '"' | '`')
            || (!c.is_ascii() && !c.is_alphanumeric())
    };
    let mut count = 0;
    let mut at = 0;
    while at < text.len() && count <= MAX_RAW_STARS {
        if text[at] != b'*' || (at > 0 && text[at - 1] == b'*') {
            at += 1;
            continue;
        }
        // Back over what is passed over, and over a comment: past a line's
        // end, a line that holds a `#` is read both ways, its last byte (no
        // comment) and what stands before its first `#` (a comment), and
        // the star counts if either is an operator.
        let mut counted = false;
        let mut back = at;
        while let Some(c) = code.get(..back).and_then(|head| head.chars().next_back()) {
            if c == '\n' || c == '\r' {
                let end = back - 1;
                let start = text[..end]
                    .iter()
                    .rposition(|&b| b == b'\n' || b == b'\r')
                    .map_or(0, |i| i + 1);
                back = if let Some(hash) = text[start..end].iter().position(|&b| b == b'#') {
                    let last = code[start..end]
                        .char_indices()
                        .rev()
                        .find(|&(_, c)| !passed(c))
                        .map(|(i, _)| start + i);
                    if last.is_some_and(operator_at) {
                        counted = true;
                        break;
                    }
                    start + hash
                } else {
                    end
                };
                continue;
            }
            if !passed(c) {
                counted = operator_at(back - c.len_utf8());
                break;
            }
            back -= c.len_utf8();
        }
        if counted {
            count += 1;
        }
        at += 1;
    }
    count
}

/// How many times the word `await` (not part of a longer name, wherever it
/// stands: after a `.` or `...` too) is followed in JavaScript `code`, past
/// anything that is not part of a name, by a `/`, on its bytes alone,
/// counted up to one past [`MAX_AWAITED_SLASHES`]: so no reading of a comment,
/// a string, a regular expression or a space can hide one.
pub(crate) fn raw_awaits(code: &str) -> usize {
    let text = code.as_bytes();
    // Whether a `/` comes from each byte on, past anything that is not part
    // of a name; an HTML-like comment (`<!--`, `-->`) read both as one, to
    // where the grammar ends it (a line feed, U+2028 or U+2029, and not a
    // carriage return), and as none. Worked out from the end, so the whole
    // is read once.
    let mut slash = vec![false; text.len() + 1];
    let mut line_end = text.len();
    for at in (0..text.len()).rev() {
        if text[at] == b'\n'
            || text[at..].starts_with("\u{2028}".as_bytes())
            || text[at..].starts_with("\u{2029}".as_bytes())
        {
            line_end = at;
        }
        slash[at] = if text[at] == b'/' {
            true
        } else if raw_name_at(code, at) {
            false
        } else if text[at..].starts_with(b"<!--") || text[at..].starts_with(b"-->") {
            slash[at + 1] || slash[line_end]
        } else {
            slash[at + 1]
        };
    }
    let mut count = 0;
    let mut from = 0;
    while let Some(found) = text[from..].windows(5).position(|w| w == b"await") {
        let at = from + found;
        from = at + 5;
        let before = code.get(..at).and_then(|head| head.chars().next_back());
        if before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
            || raw_name_at(code, from)
        {
            continue;
        }
        if slash[from] {
            count += 1;
            if count > MAX_AWAITED_SLASHES {
                break;
            }
        }
    }
    count
}

/// How many spaces of [`odd_space`] code may hold outside its strings and
/// comments before it is not read. Real code holds none there (a byte-order
/// mark at the start is no such space).
pub(crate) const MAX_ODD_SPACES: usize = 4;

/// Whether `c` is a space other than an ASCII space, tab, line feed,
/// carriage return or form feed that a grammar passes over: Unicode's white
/// space (U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F,
/// U+205F, U+3000), the vertical tab, and U+200B, U+2060 and U+FEFF, which
/// both grammars' rules for what they pass over name.
pub(crate) fn odd_space(c: char) -> bool {
    !matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
        && (c.is_whitespace() || matches!(c, '\u{200b}' | '\u{2060}' | '\u{feff}'))
}

/// The bytes of the space of [`odd_space`] at `at` in `code`, if one is
/// there.
fn odd_at(code: &str, at: usize) -> Option<usize> {
    let &byte = code.as_bytes().get(at)?;
    if byte == 0x0b {
        return Some(1);
    }
    if byte < 0x80 {
        return None;
    }
    code.get(at..)?
        .chars()
        .next()
        .filter(|&c| odd_space(c))
        .map(char::len_utf8)
}

/// How many stars where Python allows none (see [`python`]) code may hold
/// before it is not parsed. Valid Python holds none: of the real files
/// measured, the most one held is noted in the crate's design page. Every
/// costly shape of code tree-sitter-python reads two ways at once found
/// holds one in each few bytes.
pub(crate) const MAX_STARS_AFTER_OPERATORS: usize = 4;

/// How many times an `await` may come before a `/` in JavaScript (see
/// [`javascript`]) before the code is not read. tree-sitter-javascript
/// reads such an `await` both as a name divided and as the keyword before
/// a regular expression, and inside brackets, a template's field or a
/// ternary left open the two ways merge at each one over a stack that
/// grows with the code, in time that grows with its square and recursion
/// as deep as the stack.
/// Real code divides an awaited value as `(await x) / y`, and an `await`
/// directly before a regular expression is rare.
pub(crate) const MAX_AWAITED_SLASHES: usize = 4;

/// The keywords after which a starred expression is never Python: those
/// that take an expression as an operand or a condition (`in`, `for`,
/// `return`, `yield`, `lambda`, `import` and `except` may take one).
const STARLESS_KEYWORDS: [&[u8]; 12] = [
    b"not", b"and", b"or", b"is", b"if", b"elif", b"else", b"while", b"with", b"assert", b"del",
    b"await",
];

/// What a frame of a scan's stack is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// An opening bracket of code: `(`, `[` or `{`, and whether the `(`
    /// is the head of a JavaScript `if`, `while`, `for` or `with`.
    Bracket(u8, bool),
    /// The text of a Python string, by its quote, whether it has three,
    /// and whether it is a format string (an `f` or `t` prefix).
    Text {
        quote: u8,
        triple: bool,
        format: bool,
    },
    /// The code of a replacement field of a Python format string, or of a
    /// `${…}` of a JavaScript template.
    Field,
    /// The format specification of a Python replacement field (after its
    /// `:`), text that may hold fields of its own.
    Spec,
    /// The text of a JavaScript template.
    Template,
    /// A JSX tag, to its `>` or `/>`.
    Tag,
    /// The children of a JSX element, to its closing tag.
    Children,
}

impl Frame {
    /// Whether the frame is a level of the grammar's nesting.
    fn nests(self) -> bool {
        !matches!(self, Self::Spec | Self::Tag)
    }
}

/// A scan's stack, and the most levels it nested.
#[derive(Default)]
struct Stack {
    frames: Vec<Frame>,
    levels: usize,
    most: usize,
}

impl Stack {
    fn push(&mut self, frame: Frame) {
        self.frames.push(frame);
        if frame.nests() {
            self.levels += 1;
            self.most = self.most.max(self.levels);
        }
    }

    fn pop(&mut self) -> Option<Frame> {
        let frame = self.frames.pop()?;
        if frame.nests() {
            self.levels -= 1;
        }
        Some(frame)
    }

    fn top(&self) -> Option<Frame> {
        self.frames.last().copied()
    }

    /// Whether the scan has seen enough to refuse the code.
    fn too_deep(&self) -> bool {
        self.most > MAX_TREE_DEPTH
    }
}

/// Whether `byte` may be part of a name.
fn name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// The opening bracket a closing one closes.
fn opening(close: u8) -> u8 {
    match close {
        b')' => b'(',
        b']' => b'[',
        _ => b'{',
    }
}

/// What may come next in JavaScript, by what came last: a value (a `/` is
/// a division), an operand (a `/` starts a regular expression), or either.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Next {
    Operator,
    #[default]
    Operand,
    Either,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_depth_counts_brackets_and_fields_of_code() {
        assert_eq!(python("f(a[b], {c: (d)})").depth, 3);
        assert_eq!(python("'((((' + \"[[\" # (((\n").depth, 1);
        assert_eq!(python("f'{a[(b)]}'").depth, 4);
        assert_eq!(python("f'{{((('").depth, 1);
        assert_eq!(python(r"r'\\' + '('").depth, 1);
        assert_eq!(python("x = f'{a:{b}>{c}}'").depth, 3);
        assert_eq!(python(&"(".repeat(500)).depth, MAX_TREE_DEPTH + 1);
    }

    #[test]
    fn python_strings_end_where_python_ends_them() {
        // In a raw string, a backslash keeps the quote after it.
        assert_eq!(python(r#"q = r"\"" ; h = "- *a* - *b*""#).marks, 0);
        assert_eq!(python(r"q = r'\'' + *a").marks, 1);
        assert_eq!(python("h = f\"{'{'} - *a* - *b*\"").marks, 0);
        assert_eq!(python("h = f\"{d[\"k\"]} - *a* - *b*\"").marks, 0);
        assert_eq!(python("h = f'{a + *b}'").marks, 1);
        assert_eq!(python("h = f'{a!r:*>10}'").marks, 0);
        assert_eq!(python("parts += *'ab',\nx <<= *a,\nx == *a").marks, 1);
        assert_eq!(python("x <= *a").marks, 1);
        assert_eq!(python("ifx'+*a'").marks, 0);
    }

    #[test]
    fn javascript_depth_counts_what_is_left_open() {
        assert_eq!(javascript("f(a[b], {c: (d)})").depth, 3);
        assert_eq!(javascript("'((((' + \"[[\" // (((\n/* ((( */").depth, 0);
        assert_eq!(javascript("`a${b(`${c}`)}d`").depth, 5);
        assert_eq!(javascript("x = /(((/.test(y)").depth, 1);
        assert_eq!(javascript("x = (a) / (b) / (c)").depth, 1);
        assert_eq!(javascript("if (a) /(((/.test(b)").depth, 1);
        assert_eq!(javascript("a ? b : c ? d : e ? f : g").depth, 0);
        assert_eq!(javascript("f(a ? b : c, d ? e : f)").depth, 1);
        assert_eq!(javascript("a?.b ?? c?.[d]").depth, 1);
        // Where a `/` may be either, every opener to the line's end counts.
        assert_eq!(javascript("{}\n/(((/.test(a)").depth, 4);
        assert_eq!(javascript("x = <a b={(c)}>((((<d/>{[e]}</a>; (((").depth, 3);
        assert_eq!(javascript("x = y\n<a>((((</a>; (((").depth, 7);
        assert_eq!(javascript("x = a << 4 | b <c; (((").depth, 3);
    }

    #[test]
    fn python_reads_spaces_and_prefixes_as_its_grammar_does() {
        // A space the grammar passes over is a space, and counted.
        for space in [
            "\u{200b}", "\u{2060}", "\u{feff}", "\u{a0}", "\x0b", "\u{3000}",
        ] {
            let scanned = python(&format!("x = a +{space}*b"));
            assert_eq!((scanned.marks, scanned.odd), (1, 1), "{space:?}");
        }
        assert_eq!(python("\u{feff}x = 1").odd, 0);
        assert_eq!(python("s = 'a\u{a0}b' # \u{a0}").odd, 0);
        // Any run of prefix letters makes a string, a format string with
        // `f` or `t` among them.
        assert_eq!(
            python("h = fu'{a + *b}' + ff'{a + *b}' + Rt'{a + *b}'").marks,
            3
        );
        assert_eq!(python("h = ub'{a + *b}' + bu'*a'").marks, 0);
        // A backtick outside a string.
        assert_eq!(python("x = `'''`\n+*a").backticks, 1);
        assert_eq!(python("x = '`'").backticks, 0);
    }

    #[test]
    fn javascript_reads_spaces_and_comments_as_its_grammar_does() {
        for space in [
            "\u{200b}", "\u{2060}", "\u{feff}", "\u{a0}", "\u{3000}", "\u{2028}",
        ] {
            let scanned = javascript(&format!("(await{space}/a/)"));
            assert_eq!((scanned.marks, scanned.odd), (1, 1), "{space:?}");
        }
        assert_eq!(javascript("(await\u{200c}/a/)").marks, 0);
        assert_eq!(javascript("s = 'a\u{a0}b' // \u{a0}").odd, 0);
        // HTML-like comments where an operand goes, and comments in a tag.
        assert_eq!(javascript("<!-- `\n(((").depth, 3);
        assert_eq!(javascript("x;\n--> `\n(((").depth, 3);
        assert_eq!(javascript("x-->0; (((").depth, 3);
        assert_eq!(javascript("x = <a /* > */ b/>;\n(((").depth, 3);
        assert_eq!(javascript("x = <a b=<c/> // >\n />;\n(((").depth, 3);
    }

    #[test]
    fn javascript_counts_await_before_a_slash() {
        // On the bytes alone: past anything but a name, wherever the
        // `await` stands, and a comment's or a string's too.
        assert_eq!(javascript("(await /a/)").marks, 1);
        assert_eq!(
            javascript("await /* c */ /a/; await\n/b/; x.await / 2; f(...await /a/)").marks,
            4
        );
        assert_eq!(javascript("await // c\n'await /'").marks, 2);
        assert_eq!(
            javascript("await <!--c\n/; await -->c\n/; await <!-- /").marks,
            3
        );
        assert_eq!(
            javascript("(await x) / y; awaited / 2; await\u{200c}/").marks,
            0
        );
        assert_eq!(
            javascript(&"(await /".repeat(10)).marks,
            MAX_AWAITED_SLASHES + 1
        );
    }

    #[test]
    fn raw_counts_see_through_strings_comments_and_escapes() {
        // Stars after an operator, whatever stands between them but a name.
        for (code, count) in [
            ("+*a+*a", 2),
            ("+\\\0*a", 1),
            ("x = f\"\\N{\"\"\"}\"\n+*a +*a", 2),
            ("x = f\"{a:\"}\"\"\"\n+*a", 1),
            ("f\"{lambda: +*a}\"", 1),
            ("not\u{200b}*a; c == '*'; x != *a", 3),
            // Past a comment, read both as a comment and as none.
            ("+#\n*a; -#\n*a; + #+\n*a; +\\\n#\n*a; f(a, # (\n*b)", 4),
            (
                "print(*a); x = [*a, *b]; x += *a,; f(a, *b); a ** b; x <<= *a,",
                0,
            ),
        ] {
            assert_eq!(python(code).raw_marks, count, "{code:?}");
        }
        // Every opener counts; a closer in a comment, or in what the scan
        // read as a string, closes only what was opened there.
        assert_eq!(python("'(((' # [[\n)").raw_depth, 5);
        assert_eq!(python("f(a, '()', # )\nb)").raw_depth, 2);
        assert_eq!(javascript("f(a)[b]{c} ))) (").raw_depth, 1);
        assert_eq!(javascript("{a:{a:/*}}*/").raw_depth, 2);
        assert_eq!(javascript("{a:{a:// }}\n").raw_depth, 2);
        assert_eq!(javascript("f('(', /* ) */ x) // )").raw_depth, 2);
        // A closer the reading of the text took for code, in a comment that
        // may be open by the bytes, closes nothing before it.
        assert_eq!(javascript("x = /a\r`/;\n{a:{a:/*`}}*/{a:{a:").raw_depth, 4);
        // Nor does one of another kind, nor one past a line's end in a
        // string Python's grammar reads on with.
        assert_eq!(python("s = '(]'\n(").raw_depth, 2);
        assert_eq!(python("{{-'\n]'(").raw_depth, 3);
        // The scan of the text, misread by an escape, counts none of it.
        let blinded = "x = f\"\\N{\"\"\"}\"\n".to_string() + &"(".repeat(500);
        assert!(python(&blinded).depth < 4);
        assert_eq!(python(&blinded).raw_depth, 501);
    }

    #[test]
    fn python_names_end_at_an_odd_space() {
        assert_eq!(python("not\u{200b}*a").marks, 1);
    }
}
