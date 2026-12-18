// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Joining a line's backslash-newlines before it is parsed, and the scan
//! that tells where quotes, substitutions and here-document words stand
//! while it joins.

use std::ops::Range;

/// Whether a character may stand in a zsh glob qualifier the guard reads:
/// the file tests and flags, digits for `m`, `u` and the like, `^` to
/// negate, `-` to follow links, `,` to separate. Not `e` (runs a string),
/// `+` (runs a function), `P` (adds a string it holds as a word before each
/// match: `*(DP./usr.)` is `/usr` and every name), `:` (a modifier), `[` (a
/// subscript) or anything that can hold a substitution.
fn qualifier_char(c: char) -> bool {
    (c.is_ascii_alphanumeric() && !"eP".contains(c)) || ".^/@=%*,-".contains(c)
}

/// How many characters of `rest`, the text after a `(`, make a zsh glob
/// qualifier that holds `D` (`*git(D)`, `*(.D)`), the `)` included. `word` is
/// the text in front of the `(`, back to the last space: it must end a word,
/// so not a space or what makes `$(`, `<(`, `>(`, `((`, `a=(`, `+(` and `!(`
/// something else. The `)` must end the word too.
///
/// A word that holds `^`, `#`, or a `~` that does not start it is left as it
/// is: with `extendedglob` they are operators, and `^x(D)`, `*git~x(D)` and
/// `.#git(D)` match `.git`, which a guard that reads them as plain text
/// would not see.
///
/// `word` gives the last character of the word and whether it holds one of
/// those operators; it is asked only once `rest` is a qualifier, and kept as
/// the text grows (see [`Word`]), so a line of many `(` in one long word is
/// not read back to its start at each.
pub(super) fn qualifier(word: impl FnOnce() -> WordEnding, rest: &[char]) -> Option<usize> {
    // The body is qualifier characters only, so the scan for its `)` stops
    // at the first other one.
    let end = rest.iter().position(|c| !qualifier_char(*c))?;
    let body = &rest[..end];
    let ends = rest
        .get(end + 1)
        .is_none_or(|next| next.is_whitespace() || ";&|)<>".contains(*next));
    if rest[end] != ')' || !ends || !body.contains(&'D') {
        return None;
    }
    let ending = word();
    ending
        .last
        .filter(|c| !c.is_whitespace() && !"$<>=(;&|{}`!+@)".contains(*c))?;
    (!ending.operators).then_some(end + 1)
}

/// How the last word of a text ends, as [`qualifier`] needs it.
pub(super) struct WordEnding {
    /// Its last character.
    last: Option<char>,
    /// Whether it holds `^` or `#`, or a `~` that does not start it.
    operators: bool,
}

/// The last word of a text that only grows, the part after its last space,
/// as [`qualifier`] reads it: each part added is looked through once.
#[derive(Default)]
struct Word {
    /// How much of the text has been looked through.
    seen: usize,
    /// Whether the word has started (a character after the last space).
    started: bool,
    /// Its last character.
    last: Option<char>,
    /// Whether it holds `^` or `#`, or a `~` that does not start it.
    operators: bool,
}

impl Word {
    fn of(&mut self, text: &str) -> WordEnding {
        for c in text.get(self.seen..).unwrap_or_default().chars() {
            if c.is_whitespace() {
                *self = Self {
                    last: Some(c),
                    ..Self::default()
                };
            } else {
                self.operators |= c == '^' || c == '#' || (c == '~' && self.started);
                self.started = true;
                self.last = Some(c);
            }
        }
        self.seen = text.len();
        WordEnding {
            last: self.last.filter(|_| self.started),
            operators: self.operators,
        }
    }
}

/// `text` with each backslash-newline taken out, as the shell does before
/// it reads a line (`r\<newline>m` is `rm`), except inside single quotes,
/// comments and the bodies of here-documents with a quoted delimiter, where
/// it stays. Such a body is copied as it is, so a quote in it (`don't`)
/// cannot leave the rest of the line looking quoted. The body of an unquoted
/// delimiter is fed to the shell as the inside of a double-quoted word: a
/// backslash-newline in it is joined, before the body is expanded. A line that
/// took one in and is, or is near, the delimiter (joined, or in any piece) is
/// refused: bash, sh and zsh compare the joined line, dash and ksh do not, so
/// they disagree on where the body ends. With `<<-` the tabs of the line that
/// goes on stay, as in every shell.
///
/// It also takes out zsh's `(D)` glob qualifier (see [`qualifier`]), which
/// the grammar cannot read: `rm -rf *git(D)` becomes `rm -rf *git`. Each is
/// given back as the offset in the new text where it was, the end of its
/// word, for [`Walker::qualified`].
pub(super) fn join_continuations(text: &str) -> Joined {
    Joiner::new(text).join()
}

/// How the scan of a line is quoted at a point.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    /// Not in quotes.
    None,
    /// In double quotes.
    Double,
    /// In single quotes, which `$'…'` (`ansi`) lets a backslash escape the
    /// next character in, so `\'` does not end them.
    Single { ansi: bool },
}

/// An open `$(…)`, `$((…))`, `((…))`, `${…}` or backtick in the scan.
#[derive(Clone, Copy)]
struct Open {
    sub: Sub,
    /// Whether it sits in double quotes: inside one the quoting starts
    /// afresh, so a here-document in `"$(psql <<'EOF' …)"` is a here-document.
    in_double: bool,
}

/// A here-document opened on the current line, whose body starts on the next
/// one.
struct PendingHeredoc {
    delimiter: String,
    /// Whether `<<-` lets the delimiter be indented with tabs.
    strip_tabs: bool,
    /// Whether the word had a quote or a backslash (a body fed as it is).
    quoted: bool,
}

/// The word that ends a here-document, as the line writes it.
struct HeredocWord {
    text: String,
    /// Whether it had a quote or a backslash.
    quoted: bool,
}

/// One line of a here-document's body, read to its line break.
struct BodyLine {
    text: String,
    /// Where in `text` each backslash-newline was taken out: the pieces of
    /// the physical lines.
    joins: Vec<usize>,
}

impl BodyLine {
    /// The pieces of the physical lines the line is made of.
    fn pieces(&self) -> Vec<&str> {
        let mut start = 0;
        let mut pieces = Vec::new();
        for cut in self.joins.iter().copied().chain([self.text.len()]) {
            pieces.push(self.text.get(start..cut).unwrap_or_default());
            start = cut;
        }
        pieces
    }
}

/// The scan that joins a line's backslash-newlines (see
/// [`join_continuations`]).
struct Joiner {
    chars: Vec<char>,
    /// Where in `chars` the scan is.
    at: usize,
    joined: String,
    /// Where a `(D)` glob qualifier was taken out.
    marks: Vec<usize>,
    /// Whether a body has a line only near its delimiter (see
    /// [`near_delimiter`]).
    near: bool,
    /// Whether quotes or a substitution never close: a shell refuses such
    /// text, so the scan has misread it, and what follows was not joined.
    open: bool,
    quote: Quote,
    /// The substitutions open at this point.
    subs: Vec<Open>,
    /// Here-documents opened on the current line, read from the next one.
    pending: Vec<PendingHeredoc>,
    /// The last word of `joined` (see [`qualifier`]).
    last_word: Word,
}

impl Joiner {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            at: 0,
            joined: String::with_capacity(text.len()),
            marks: Vec::new(),
            near: false,
            open: false,
            quote: Quote::None,
            subs: Vec::new(),
            pending: Vec::new(),
            last_word: Word::default(),
        }
    }

    fn join(mut self) -> Joined {
        while let Some(&c) = self.chars.get(self.at) {
            self.at += 1;
            if let Quote::Single { ansi } = self.quote {
                self.single_quoted(c, ansi);
                continue;
            }
            // zsh's `(D)` glob qualifier at the end of a word.
            if c == '(' && self.quote != Quote::Double && self.glob_qualifier() {
                continue;
            }
            self.step(c);
        }
        self.open |= self.quote != Quote::None || !self.subs.is_empty();
        Joined {
            text: self.joined,
            marks: self.marks,
            near: self.near,
            open: self.open,
        }
    }

    /// Whether the character `offset` after the next is `c`.
    fn next_is(&self, offset: usize, c: char) -> bool {
        self.chars.get(self.at + offset) == Some(&c)
    }

    /// Whether the scan is in a `${…}`, where a parenthesis is text.
    fn in_brace(&self) -> bool {
        matches!(
            self.subs.last(),
            Some(Open {
                sub: Sub::Brace,
                ..
            })
        )
    }

    /// Whether the scan is in arithmetic.
    fn in_arithmetic(&self) -> bool {
        matches!(
            self.subs.last(),
            Some(Open {
                sub: Sub::Arith(_),
                ..
            })
        )
    }

    /// Open `sub` at the current quoting.
    fn open_sub(&mut self, sub: Sub) {
        self.subs.push(Open {
            sub,
            in_double: self.quote == Quote::Double,
        });
    }

    /// `c`, a character in single quotes: copied, and the quotes end at the
    /// next `'` (a backslash escapes the next character in `$'…'`).
    fn single_quoted(&mut self, c: char, ansi: bool) {
        self.joined.push(c);
        if ansi && c == '\\' {
            if let Some(&next) = self.chars.get(self.at) {
                self.joined.push(next);
                self.at += 1;
            }
        } else if c == '\'' {
            self.quote = Quote::None;
        }
    }

    /// A `(D)` glob qualifier that starts after the `(` just read: take it
    /// out, and say whether there was one.
    fn glob_qualifier(&mut self) -> bool {
        let rest = self.chars.get(self.at..).unwrap_or_default();
        let last_word = &mut self.last_word;
        let joined = &self.joined;
        let Some(length) = qualifier(|| last_word.of(joined), rest) else {
            return false;
        };
        self.at += length;
        self.marks.push(self.joined.len());
        true
    }

    /// Read `c`, a character outside single quotes.
    fn step(&mut self, c: char) {
        let in_brace = self.in_brace();
        let in_double = self.quote == Quote::Double;
        match c {
            '\\' => self.backslash(),
            '\'' if !in_double => {
                self.quote = Quote::Single {
                    ansi: ansi_quote(&self.joined),
                };
                self.joined.push(c);
            }
            '"' => {
                self.quote = if in_double {
                    Quote::None
                } else {
                    Quote::Double
                };
                self.joined.push(c);
            }
            // Arithmetic, `$((…))`: a `<<` in it is a shift.
            '$' if self.next_is(0, '(') && self.next_is(1, '(') => {
                self.joined.push_str("$((");
                self.at += 2;
                self.open_sub(Sub::Arith(2));
                self.quote = Quote::None;
            }
            // A substitution: outside the quotes of the line around it.
            '$' if self.next_is(0, '(') => {
                self.joined.push_str("$(");
                self.at += 1;
                self.open_sub(Sub::Paren(1));
                self.quote = Quote::None;
            }
            // A `${…}`: a parenthesis in it (`${x/(/y}`, `${x%(*}`) is text,
            // not the end of the substitution around it. The quotes in it
            // are the ones of the word around it, so it ends at a `}` in the
            // same state.
            '$' if self.next_is(0, '{') => {
                self.joined.push_str("${");
                self.at += 1;
                self.open_sub(Sub::Brace);
            }
            '}' if matches!(self.subs.last(), Some(open) if matches!(open.sub, Sub::Brace) && open.in_double == in_double) =>
            {
                self.joined.push(c);
                self.subs.pop();
            }
            // Arithmetic, `((…))`, unless already in some.
            '(' if !in_double && !in_brace && self.next_is(0, '(') && !self.in_arithmetic() => {
                self.joined.push_str("((");
                self.at += 1;
                self.open_sub(Sub::Arith(2));
            }
            '`' => self.backtick(c),
            '(' if !in_double && !in_brace => {
                if let Some(Open {
                    sub: Sub::Paren(depth) | Sub::Arith(depth),
                    ..
                }) = self.subs.last_mut()
                {
                    *depth += 1;
                }
                self.joined.push(c);
            }
            ')' if !in_double && !in_brace => self.close_paren(c),
            '#' if !in_double && !in_brace && self.starts_comment() => self.comment(c),
            // A `<<` in arithmetic is a shift (`$((1<<2))`), but the shell
            // reads `$((cat <<EOF` and the like as a subshell with a
            // here-document: a word and the end of the line after it could be
            // either, and is not guessed at.
            '<' if !in_double && !in_brace && self.next_is(0, '<') && self.in_arithmetic() => {
                self.near |=
                    ends_like_heredoc_start(self.chars.get(self.at + 1..).unwrap_or_default());
                self.joined.push(c);
            }
            // `<<WORD` (not `<<<`): a here-document whose body starts on
            // the next line.
            '<' if !in_double
                && !in_brace
                && self.next_is(0, '<')
                && !self.next_is(1, '<')
                && self
                    .at
                    .checked_sub(2)
                    .and_then(|before| self.chars.get(before))
                    != Some(&'<') =>
            {
                self.heredoc_start();
            }
            '\n' if !in_double && !self.pending.is_empty() => self.heredoc_bodies(),
            _ => self.joined.push(c),
        }
    }

    /// A backslash: with a line break after it, both are taken out.
    fn backslash(&mut self) {
        match self.chars.get(self.at) {
            Some('\n') => {
                self.at += 1;
            }
            Some(&next) => {
                self.joined.push('\\');
                self.joined.push(next);
                self.at += 1;
            }
            None => self.joined.push('\\'),
        }
    }

    /// A backtick, which opens a substitution or closes the one open.
    fn backtick(&mut self, c: char) {
        self.joined.push(c);
        if let Some(&Open {
            sub: Sub::Backtick,
            in_double,
        }) = self.subs.last()
        {
            self.subs.pop();
            self.quote = if in_double {
                Quote::Double
            } else {
                Quote::None
            };
        } else {
            self.open_sub(Sub::Backtick);
            self.quote = Quote::None;
        }
    }

    /// A `)`, which ends the substitution open when its parentheses are
    /// all closed.
    fn close_paren(&mut self, c: char) {
        self.joined.push(c);
        if let Some(Open {
            sub: Sub::Paren(depth) | Sub::Arith(depth),
            in_double,
        }) = self.subs.last_mut()
        {
            *depth = depth.saturating_sub(1);
            if *depth == 0 {
                let outer = *in_double;
                self.quote = if outer { Quote::Double } else { Quote::None };
                self.subs.pop();
            }
        }
    }

    /// Whether a `#` here starts a comment: it starts a word.
    fn starts_comment(&self) -> bool {
        self.joined
            .chars()
            .last()
            .is_none_or(|before| before.is_whitespace() || ";&|()<>".contains(before))
    }

    /// A comment, which is copied to the end of its line.
    fn comment(&mut self, c: char) {
        self.joined.push(c);
        while let Some(&next) = self.chars.get(self.at).filter(|next| **next != '\n') {
            self.joined.push(next);
            self.at += 1;
        }
    }

    /// `<<WORD`: copy the operator and its word, and note the here-document
    /// whose body starts on the next line.
    fn heredoc_start(&mut self) {
        self.joined.push_str("<<");
        self.at += 1;
        let strip_tabs = self.chars.get(self.at) == Some(&'-');
        if strip_tabs {
            self.joined.push('-');
            self.at += 1;
        }
        while let Some(&space) = self
            .chars
            .get(self.at)
            .filter(|c| **c == ' ' || **c == '\t')
        {
            self.joined.push(space);
            self.at += 1;
        }
        let word = self.heredoc_word();
        if !word.text.is_empty() {
            self.pending.push(PendingHeredoc {
                delimiter: word.text,
                strip_tabs,
                quoted: word.quoted,
            });
        }
    }

    /// The word after `<<`: a quoted part is read through its closing quote
    /// (`<<'E;F'` is `E;F`), the rest stops at a space or an operator.
    fn heredoc_word(&mut self) -> HeredocWord {
        let mut word = HeredocWord {
            text: String::new(),
            quoted: false,
        };
        while let Some(&next) = self.chars.get(self.at) {
            if next.is_whitespace() || ";&|<>()".contains(next) {
                break;
            }
            self.joined.push(next);
            self.at += 1;
            word.quoted |= matches!(next, '\\' | '\'' | '"');
            match next {
                '\\' => {
                    if let Some(&escaped) = self.chars.get(self.at).filter(|c| **c != '\n') {
                        self.joined.push(escaped);
                        word.text.push(escaped);
                        self.at += 1;
                    }
                }
                '\'' | '"' => {
                    let closed = self.quoted_part(next, &mut word.text);
                    // A quote that never closes is not a word the shell would
                    // take.
                    self.open |= !closed;
                }
                _ => word.text.push(next),
            }
        }
        word
    }

    /// The part of a here-document's word in `quote`, copied into `text`:
    /// whether the quote closes.
    fn quoted_part(&mut self, quote: char, text: &mut String) -> bool {
        while let Some(&inner) = self.chars.get(self.at) {
            self.joined.push(inner);
            self.at += 1;
            if inner == quote {
                return true;
            }
            if inner == '\\' && quote == '"' {
                if let Some(&escaped) = self.chars.get(self.at) {
                    self.joined.push(escaped);
                    text.push(escaped);
                    self.at += 1;
                }
                continue;
            }
            text.push(inner);
        }
        false
    }

    /// A line break that starts the bodies of the here-documents opened on
    /// the line: each is copied as it is, to its delimiter.
    fn heredoc_bodies(&mut self) {
        self.joined.push('\n');
        for heredoc in std::mem::take(&mut self.pending) {
            while self.at < self.chars.len() {
                if self.heredoc_line(&heredoc) {
                    break;
                }
            }
        }
    }

    /// One line of the body of `heredoc`: whether it is the delimiter.
    fn heredoc_line(&mut self, heredoc: &PendingHeredoc) -> bool {
        let line = self.body_line(heredoc.quoted);
        self.joined.push_str(&line.text);
        if self.at < self.chars.len() {
            self.joined.push('\n');
            self.at += 1;
        }
        let content = if heredoc.strip_tabs {
            line.text.trim_start_matches('\t')
        } else {
            line.text.as_str()
        };
        // A line that took in a backslash-newline: bash, sh and zsh join it
        // before they compare it with the delimiter, dash and ksh do not
        // (and then end the body at a piece that is the delimiter). If the
        // joined line or any piece is, or is near, the delimiter, the shells
        // disagree on where the body ends, so the line is refused.
        if !line.joins.is_empty() {
            self.near |= near_delimiter(content, &heredoc.delimiter)
                || line
                    .pieces()
                    .iter()
                    .any(|piece| near_delimiter(piece, &heredoc.delimiter));
        }
        if content == heredoc.delimiter {
            return true;
        }
        self.near |= near_delimiter(content, &heredoc.delimiter);
        false
    }

    /// A line of a body, to its line break. With `quoted` it is copied as it
    /// is. Otherwise a backslash-newline is joined, any other escape (`\\`)
    /// is kept whole, so `\\<newline>` is not one. The tabs of the line that
    /// goes on stay, also with `<<-`: shells keep them.
    fn body_line(&mut self, quoted: bool) -> BodyLine {
        let mut line = BodyLine {
            text: String::new(),
            joins: Vec::new(),
        };
        while let Some(&c) = self.chars.get(self.at).filter(|c| **c != '\n') {
            self.at += 1;
            if c != '\\' || quoted {
                line.text.push(c);
            } else if let Some(&next) = self.chars.get(self.at) {
                self.at += 1;
                if next == '\n' {
                    line.joins.push(line.text.len());
                } else {
                    line.text.push(c);
                    line.text.push(next);
                }
            } else {
                line.text.push(c);
            }
        }
        line
    }
}

/// A line with its backslash-newlines joined (see [`join_continuations`]).
pub(super) struct Joined {
    pub(super) text: String,
    /// Where a `(D)` glob qualifier was taken out.
    pub(super) marks: Vec<usize>,
    /// Whether a here-document has a line only near its delimiter.
    pub(super) near: bool,
    /// Whether quotes or a substitution never close.
    pub(super) open: bool,
}

/// An open `$(…)`, `$((…))` or `((…))` (with the depth of the parentheses in
/// it) or backtick, see [`join_continuations`].
#[derive(Clone, Copy)]
enum Sub {
    Paren(usize),
    Arith(usize),
    Backtick,
    /// A `${…}`, in which a parenthesis is not counted.
    Brace,
}

/// Whether the quote that follows `before` opens `$'…'`: a `$` that is not
/// escaped and does not pair with another (`$$'` is the process id and a plain
/// quote). A backslash in `$'…'` escapes the next character.
fn ansi_quote(before: &str) -> bool {
    let dollars = before.chars().rev().take_while(|c| *c == '$').count();
    let rest = &before[..before.len() - dollars];
    let slashes = rest.chars().rev().take_while(|c| *c == '\\').count();
    let unescaped = if slashes % 2 == 1 {
        dollars.saturating_sub(1)
    } else {
        dollars
    };
    unescaped % 2 == 1
}

/// Whether `rest`, the text after a `<<` in arithmetic, has the look of a
/// here-document's start: an optional `-`, one word, then the end of the line.
fn ends_like_heredoc_start(rest: &[char]) -> bool {
    let mut rest = rest.iter().peekable();
    rest.next_if(|c| **c == '-');
    while rest.next_if(|c| **c == ' ' || **c == '\t').is_some() {}
    let mut word = 0;
    while rest
        .next_if(|c| !c.is_whitespace() && !";&|<>()".contains(**c))
        .is_some()
    {
        word += 1;
    }
    while rest.next_if(|c| **c == ' ' || **c == '\t').is_some() {}
    word > 0 && rest.next() == Some(&'\n')
}

/// Whether a line of a here-document's body is only near its delimiter: the
/// shell ends the body at a line that is exactly the delimiter (for `<<-`,
/// after its leading tabs), but the grammar also ends it at ` EOF`, `EOF `,
/// `EOF #…` and `EOF ;…`. The line's first word, without spaces, quotes and
/// backslashes, is the delimiter while the line is not. A line that is the
/// delimiter in quotes or with a backslash (`'EOF'`) ends the body for
/// neither the grammar nor the shell, but is refused too: it is no body
/// anyone writes, and one rule is simpler than two.
fn near_delimiter(line: &str, delimiter: &str) -> bool {
    let word = line
        .trim_start()
        .split(|c: char| c.is_whitespace() || ";&|()<>#".contains(c))
        .next()
        .unwrap_or_default();
    word.replace(['\'', '"', '\\'], "") == delimiter
}

/// The code of each backtick substitution in the body of an unquoted
/// here-document, which the shell runs and the grammar does not read. `skip`
/// are the byte ranges of the parts of the body the grammar read itself (a
/// `$(…)`, a `${…}`): a backtick in them is theirs. The shell takes the first
/// backtick that no backslash escapes as the end, whatever quotes lie between,
/// and then takes one backslash off `\``, `\\` and `\$` in what it found
/// (`\` and any other character stay). Shells differ on `\"`: bash keeps the
/// backslash, dash takes it off (its body is read as the inside of double
/// quotes, where `"` is special). A code that holds one is returned twice,
/// once for each reading, so that what either shell runs is judged. `None`
/// when a backtick never closes, which a shell refuses. With `strips` (`<<-`)
/// the tabs at the start of each line after the first are taken off, since
/// the shell strips them from the body before it reads any code in it.
pub(super) fn backtick_codes(
    body: &str,
    skip: &[Range<usize>],
    strips: bool,
) -> Option<Vec<String>> {
    let bytes = body.as_bytes();
    let mut codes = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        if let Some(part) = skip.iter().find(|part| part.contains(&at)) {
            at = part.end;
            continue;
        }
        match byte {
            b'\\' => at += 2,
            b'`' => {
                // The code with a backslash kept before `"` (bash) and taken
                // off (dash).
                let mut code = Vec::new();
                let mut dash = Vec::new();
                at += 1;
                loop {
                    match bytes.get(at)? {
                        b'`' => break,
                        b'\\' => {
                            let next = *bytes.get(at + 1)?;
                            if matches!(next, b'`' | b'\\' | b'$') {
                                code.push(next);
                                dash.push(next);
                                at += 2;
                            } else if next == b'"' {
                                code.extend_from_slice(b"\\\"");
                                dash.push(b'"');
                                at += 2;
                            } else {
                                code.push(b'\\');
                                dash.push(b'\\');
                                at += 1;
                            }
                        }
                        other => {
                            code.push(*other);
                            dash.push(*other);
                            at += 1;
                        }
                    }
                }
                at += 1;
                let mut readings = vec![String::from_utf8(code).ok()?];
                if dash != readings[0].as_bytes() {
                    readings.push(String::from_utf8(dash).ok()?);
                }
                for code in readings {
                    codes.push(if strips {
                        code.split('\n')
                            .enumerate()
                            .map(|(line, text)| {
                                if line == 0 {
                                    text
                                } else {
                                    text.trim_start_matches('\t')
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        code
                    });
                }
            }
            _ => at += 1,
        }
    }
    Some(codes)
}
