//! fish's words, spelled the way the POSIX grammar reads them.
//!
//! The commands fish is given (`fish -c '…'`, `-C`) are read with the POSIX
//! grammar, and fish does not read them as POSIX does: outside quotes a
//! backslash and a letter or a digit is an escape (`\x72\x6d` is `rm`, `\057`
//! is `/`), inside single quotes `\'` and `\\` are escapes (POSIX ends the
//! quote at the first), `(…)` is a command substitution (as `$(…)` is, and
//! what is in it is fish's), a backtick is no substitution, `>|` is a pipe, and
//! `>?` and `<?` are a redirect. [`to_posix`] says what the grammar must be
//! handed to read what fish reads: the same commands with each of these
//! spelled the POSIX way, or that it cannot say so exactly, which the caller
//! makes `unknown`.
//!
//! An escape is spelled out only when it is one character that no shell
//! reads as more than itself (a letter, a digit, or one of `/ . - _ : @ + ,`),
//! and then as that character, with a backslash before it when it stands in
//! the name of a word that has an `=` (fish takes no such word for an
//! assignment, and the grammar would, as plain text); every other (`\n`, `\e`, `\cA`, `\x7e`, a
//! `\u` or `\U` of anything else, a byte past ASCII) is not read, and nor is
//! a backtick, a `#` that may or may not start a comment, an `&` in a word
//! before a character of the word (fish before 3.4 ends the command there),
//! or a quote or substitution that is not closed. `(… | psub)`, fish's process
//! substitution, is spelled `<(…)` among commands when `psub` is given
//! nothing but its plain options (`-f`, `-F`, `-s` with a plain suffix); in a
//! double quote, or given anything else (arguments, a redirect), it is not
//! read. The forms of a pipe other than `>|`, `1>|` and `2>|` are not read.
//!
//! `begin;` (or `begin` and a newline) among commands, and the `end` that
//! closes it, are the group `{ …; }`, so that a pipe into or out of the block
//! is a pipe into or out of the group, as it is in fish. That is done only
//! when every such block is closed in the code or substitution it opens in,
//! and holds no other block (`if`, `for`, `while`, `switch`, `function`,
//! `begin` given a command, or `begin` after `and`, `or` or `not`) and is not
//! empty; otherwise nothing of the kind is spelled, and the grammar reads
//! `begin` and `end` as the commands they look like.

use std::iter::Peekable;
use std::str::Chars;

/// The deepest nesting of quotes and substitutions that is read.
const MAX_NESTING: usize = 32;

/// What fish's commands are, in POSIX.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Spelling {
    /// The same text.
    Same,
    /// Another text, the same commands.
    Other(String),
    /// What they say cannot be said exactly.
    Unsure,
}

/// The POSIX spelling of the fish commands `code`.
pub(crate) fn to_posix(code: &str) -> Spelling {
    match spell(code) {
        Some(out) if out == code => Spelling::Same,
        Some(out) => Spelling::Other(out),
        None => Spelling::Unsure,
    }
}

/// Where the scan of fish's code is: in the commands (the top of the code
/// and each substitution) or in a double quote.
enum Frame {
    /// The commands. A substitution has the place of its `$(` in the text
    /// spelled so far, and where the last separator of its commands is
    /// (with whether it is a plain `|`); how many blocks of `begin;` are
    /// open in it; and the word it is in the middle of, in the commands
    /// around it.
    Code {
        open: Option<usize>,
        last: Option<(usize, bool)>,
        groups: usize,
        outer: Option<Words>,
    },
    Double,
}

/// Why the scan of fish's code gave nothing.
enum Fail {
    /// What the code says cannot be said exactly.
    Unsure,
    /// A block of `begin;` is not one that is spelled as a group.
    Blocks,
}

/// The word of fish's commands the scan is in, to see the `begin` and `end`
/// of a block.
#[derive(Default)]
struct Words {
    /// The word being read, if any: where it starts in the text spelled, and
    /// whether it is plain characters only (no quote, escape or substitution).
    word: Option<Word>,
    /// Whether the next word is the first of a command.
    command: bool,
    /// Whether a command's first word is after `and`, `or`, `not`, `time` or
    /// `!`, which take the command that follows.
    modified: bool,
}

/// A word being read, as [`Words`] has it.
struct Word {
    start: usize,
    plain: bool,
    command: bool,
    modified: bool,
}

impl Words {
    /// The words at the start of commands.
    fn commands() -> Self {
        Self {
            word: None,
            command: true,
            modified: false,
        }
    }

    /// A character that is part of a word is about to be spelled at `at`,
    /// `plain` when it is a plain one.
    fn touch(&mut self, at: usize, plain: bool) {
        match &mut self.word {
            Some(word) => word.plain &= plain,
            None => {
                self.word = Some(Word {
                    start: at,
                    plain,
                    command: self.command,
                    modified: self.modified,
                });
            }
        }
    }

    /// A separator: the next word starts a command.
    fn separate(&mut self) {
        self.command = true;
        self.modified = false;
    }
}

/// What the end of a word did to the text after it.
#[derive(PartialEq)]
enum Ended {
    /// Nothing: the character that ended it is spelled as it is.
    Nothing,
    /// It was the `begin` of a block, and the separator after it is spelled
    /// with it.
    Block,
}

type Scan<'a> = Peekable<Chars<'a>>;

/// The POSIX spelling of `code`, with its blocks of `begin;` spelled as
/// groups, or, when they cannot be, without.
fn spell(code: &str) -> Option<String> {
    scan(code, true).or_else(|_| scan(code, false)).ok()
}

/// Spell `code` the POSIX way, with its blocks of `begin;` as groups when
/// `blocks` says so.
fn scan(code: &str, blocks: bool) -> Result<String, Fail> {
    Speller::new(code, blocks).run()
}

/// The state of one pass of [`scan`], with a method per kind of character.
struct Speller<'a> {
    out: String,
    frames: Vec<Frame>,
    words: Words,
    chars: Scan<'a>,
    /// Whether the next character starts a word: where a `#` is a comment.
    starts: bool,
    /// Whether the character being read started one.
    was: bool,
    blocks: bool,
}

impl<'a> Speller<'a> {
    fn new(code: &'a str, blocks: bool) -> Self {
        Self {
            out: String::with_capacity(code.len()),
            frames: vec![Frame::Code {
                open: None,
                last: None,
                groups: 0,
                outer: None,
            }],
            words: Words::commands(),
            chars: code.chars().peekable(),
            starts: true,
            was: false,
            blocks,
        }
    }

    fn run(mut self) -> Result<String, Fail> {
        while let Some(c) = self.chars.next() {
            self.was = std::mem::replace(&mut self.starts, false);
            if matches!(self.frames.last().ok_or(Fail::Unsure)?, Frame::Double) {
                self.double(c)?;
                continue;
            }
            // A character that ends a word ends the one it is after.
            if matches!(c, ' ' | '\t' | ';' | '\n' | '|' | '&' | '<' | '>' | ')')
                && end_word(
                    &mut self.words,
                    &mut self.out,
                    &mut self.chars,
                    &mut self.frames,
                    Some(c),
                    self.blocks,
                )? == Ended::Block
            {
                self.starts = true;
                continue;
            }
            self.code(c)?;
        }
        end_word(
            &mut self.words,
            &mut self.out,
            &mut self.chars,
            &mut self.frames,
            None,
            self.blocks,
        )?;
        match self.frames.as_slice() {
            [Frame::Code {
                open: None,
                groups: 0,
                ..
            }] => Ok(self.out),
            [Frame::Code { open: None, .. }] => Err(Fail::Blocks),
            _ => Err(Fail::Unsure),
        }
    }

    /// A character in double quotes.
    fn double(&mut self, c: char) -> Result<(), Fail> {
        match c {
            '"' => {
                self.frames.pop();
                self.out.push(c);
            }
            '\\' => {
                self.out.push(c);
                if let Some(next) = self
                    .chars
                    .next_if(|next| matches!(next, '\\' | '"' | '$' | '\n'))
                {
                    self.out.push(next);
                }
            }
            '$' if self.chars.peek() == Some(&'(') => {
                self.chars.next();
                open(&mut self.frames, &mut self.out, &mut self.words)?;
                self.starts = true;
            }
            '`' => return Err(Fail::Unsure),
            _ => self.out.push(c),
        }
        Ok(())
    }

    /// A character among commands, after the ones that end a word.
    fn code(&mut self, c: char) -> Result<(), Fail> {
        match c {
            '\\' => self.escaped()?,
            '\'' => {
                self.words.touch(self.out.len(), false);
                single(&mut self.chars, &mut self.out).ok_or(Fail::Unsure)?;
            }
            '"' => {
                self.words.touch(self.out.len(), false);
                nest(&mut self.frames, Frame::Double)?;
                self.out.push(c);
            }
            '$' if self.chars.peek() == Some(&'(') => {
                self.chars.next();
                self.words.touch(self.out.len(), false);
                open(&mut self.frames, &mut self.out, &mut self.words)?;
                self.starts = true;
            }
            '(' => {
                self.words.touch(self.out.len(), false);
                open(&mut self.frames, &mut self.out, &mut self.words)?;
                self.starts = true;
            }
            ')' => self.close_substitution()?,
            '>' => self.redirect_out()?,
            '<' => {
                // `<?` is a read in fish 4.
                if !self.out.ends_with('<') {
                    self.chars.next_if_eq(&'?');
                }
                self.out.push(c);
            }
            '&' if !self.was
                && !self.out.ends_with(['<', '>', '&', '|'])
                && self.chars.peek().is_some_and(|next| in_word(*next)) =>
            {
                // fish 3.4 and later: an `&` before a character of a word,
                // in a word, is part of it; an earlier fish ends the word
                // there and puts the command in the background. The guard
                // cannot know which fish runs the line.
                return Err(Fail::Unsure);
            }
            '`' => return Err(Fail::Unsure),
            '#' => self.hash(c)?,
            '|' | '&' | ';' | '\n' => {
                let plain = c == '|' && !self.out.ends_with(['|', '&']);
                self.set_last(self.out.len(), plain);
                self.out.push(c);
                self.words.separate();
                self.starts = true;
            }
            _ => {
                self.starts = c == ' ' || c == '\t';
                if !self.starts {
                    self.words.touch(self.out.len(), true);
                }
                self.out.push(c);
            }
        }
        Ok(())
    }

    /// Record where the last stage of the commands in the innermost frame
    /// ends, and whether it is a plain one.
    fn set_last(&mut self, at: usize, plain: bool) {
        if let Some(Frame::Code { last, .. }) = self.frames.last_mut() {
            *last = Some((at, plain));
        }
    }

    /// A backslash and the character after it.
    fn escaped(&mut self) -> Result<(), Fail> {
        self.words.touch(self.out.len(), false);
        let next = self.chars.next().ok_or(Fail::Unsure)?;
        if next == '\n' || next.is_ascii_punctuation() || next == ' ' {
            self.out.push('\\');
            self.out.push(next);
        } else if next.is_ascii_alphanumeric() {
            let spelled = escape(next, &mut self.chars).ok_or(Fail::Unsure)?;
            // A digit before a redirect would make it one of a file
            // descriptor.
            if spelled.is_ascii_digit() && matches!(self.chars.peek(), Some('<' | '>')) {
                return Err(Fail::Unsure);
            }
            // An escape in the name of what reads as `NAME=value`
            // makes the word no assignment to fish, and plain text
            // would make it one to the grammar: it is spelled with a
            // backslash, which the grammar reads as no assignment
            // either.
            let name = self
                .words
                .word
                .as_ref()
                .and_then(|word| self.out.get(word.start..))
                .is_some_and(|word| !word.contains('='));
            if name && equals_ahead(&self.chars) {
                self.out.push('\\');
            }
            self.out.push(spelled);
        } else {
            return Err(Fail::Unsure);
        }
        Ok(())
    }

    /// The `)` that ends a substitution.
    fn close_substitution(&mut self) -> Result<(), Fail> {
        let Some(Frame::Code {
            open: Some(at),
            last,
            groups: 0,
            outer,
        }) = self.frames.pop()
        else {
            return Err(Fail::Blocks);
        };
        // The substitution is a part of the word it is in.
        self.words = outer.unwrap_or_default();
        // A process substitution is one only among commands: in a
        // double quote POSIX reads `<(` as text.
        let among_commands = matches!(self.frames.last(), Some(Frame::Code { .. }));
        close(&mut self.out, at, last, among_commands).ok_or(Fail::Unsure)?;
        Ok(())
    }

    /// A `>` and what makes it a redirect or a pipe.
    fn redirect_out(&mut self) -> Result<(), Fail> {
        if let Redirect::Pipe(at, plain) =
            redirect_out(&mut self.chars, &mut self.out).ok_or(Fail::Unsure)?
        {
            self.set_last(at, plain);
            self.words.separate();
            self.starts = true;
        }
        Ok(())
    }

    /// A `#`: part of a word, or a comment to the end of the line.
    fn hash(&mut self, c: char) -> Result<(), Fail> {
        if !self.was {
            // Part of a word, unless a redirect or a space fish and
            // the grammar may not agree on stands before it.
            let before = self.out.chars().next_back().ok_or(Fail::Unsure)?;
            if before == '<' || before == '>' || !before.is_ascii_graphic() {
                return Err(Fail::Unsure);
            }
            self.words.touch(self.out.len(), false);
            self.out.push(c);
            return Ok(());
        }
        self.out.push(c);
        for rest in self.chars.by_ref() {
            self.out.push(rest);
            if rest == '\n' {
                self.starts = true;
                self.words.separate();
                break;
            }
        }
        self.set_last(self.out.len(), false);
        Ok(())
    }
}

/// The word `words` is in ends, at `by` (`None` at the end of the code),
/// which is not yet spelled. A `begin` that opens a block (see the module's
/// docs) is spelled `{`, with the `;` that follows it taken off, an `end`
/// that closes one `}`. A block of `begin` that is not one of these, while
/// one is open, is [`Fail::Blocks`].
fn end_word(
    words: &mut Words,
    out: &mut String,
    chars: &mut Scan<'_>,
    frames: &mut [Frame],
    by: Option<char>,
    blocks: bool,
) -> Result<Ended, Fail> {
    let Some(word) = words.word.take() else {
        return Ok(Ended::Nothing);
    };
    words.command = false;
    words.modified = false;
    if word.command {
        let text = out.get(word.start..).ok_or(Fail::Unsure)?;
        // fish reads a quoted or escaped `begin` or `end` as the keyword, and
        // the grammar reads a command of that name: a block is not told from
        // what it opens and closes with.
        if !word.plain && is_keyword(text) {
            return Err(Fail::Unsure);
        }
        // So is a `begin` that a comment, or a line continuation, stands
        // after: fish opens the block there, and the grammar reads a command.
        if word.plain && !word.modified && text == "begin" && continues(chars, by) {
            return Err(Fail::Unsure);
        }
    }
    if !blocks || !word.plain || !word.command {
        return Ok(Ended::Nothing);
    }
    let Some(Frame::Code { groups, .. }) = frames.last_mut() else {
        return Ok(Ended::Nothing);
    };
    let text = out.get(word.start..).ok_or(Fail::Unsure)?;
    match text {
        "and" | "or" | "not" | "time" | "!" => {
            words.command = true;
            words.modified = true;
        }
        "begin" if !word.modified && opens_block(chars, by) => {
            out.truncate(word.start);
            out.push_str("{ ");
            *groups += 1;
            words.separate();
            // The `;` after it is part of `{ `; a newline is spelled as it is.
            if matches!(by, Some(' ' | '\t')) {
                while chars.next_if(|next| matches!(next, ' ' | '\t')).is_some() {}
                chars.next_if_eq(&';');
            }
            if by != Some('\n') {
                return Ok(Ended::Block);
            }
        }
        "begin" | "if" | "for" | "while" | "switch" | "function" if *groups > 0 => {
            return Err(Fail::Blocks);
        }
        "end" if *groups > 0 => {
            // An empty block is no group.
            if out
                .get(..word.start)
                .is_some_and(|before| before.trim_end().ends_with('{'))
            {
                return Err(Fail::Blocks);
            }
            out.truncate(word.start);
            out.push('}');
            *groups -= 1;
        }
        _ => {}
    }
    Ok(Ended::Nothing)
}

/// Whether `text`, a word as it is spelled, is `begin` or `end` once its
/// quotes and escapes are taken away.
fn is_keyword(text: &str) -> bool {
    let bare: String = text
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
        .collect();
    matches!(bare.as_str(), "begin" | "end")
}

/// Whether what follows the `begin` that ended at `by`, after its blanks, is
/// a comment or a backslash and a newline: fish goes on to the block there.
fn continues(chars: &Scan<'_>, by: Option<char>) -> bool {
    if !matches!(by, Some(' ' | '\t')) {
        return false;
    }
    let mut ahead = chars.clone();
    while ahead.next_if(|next| matches!(next, ' ' | '\t')).is_some() {}
    match ahead.next() {
        Some('#') => true,
        Some('\\') => ahead.peek() == Some(&'\n'),
        _ => false,
    }
}

/// Whether the `begin` that ended at `by` is followed by a `;` or a newline,
/// which makes it the start of a block rather than a command's word.
fn opens_block(chars: &Scan<'_>, by: Option<char>) -> bool {
    match by {
        Some(';' | '\n') => true,
        Some(' ' | '\t') => {
            let mut ahead = chars.clone();
            while ahead.next_if(|next| matches!(next, ' ' | '\t')).is_some() {}
            matches!(ahead.peek(), Some(';' | '\n'))
        }
        _ => false,
    }
}

/// Push `frame` on the scan, unless it is nested too deep.
fn nest(frames: &mut Vec<Frame>, frame: Frame) -> Result<(), Fail> {
    if frames.len() >= MAX_NESTING {
        return Err(Fail::Unsure);
    }
    frames.push(frame);
    Ok(())
}

/// A command substitution starts: `$(` in the POSIX spelling. Its commands
/// start with words of their own, and the word it is in is kept for when it
/// ends.
fn open(frames: &mut Vec<Frame>, out: &mut String, words: &mut Words) -> Result<(), Fail> {
    let outer = std::mem::replace(words, Words::commands());
    nest(
        frames,
        Frame::Code {
            open: Some(out.len()),
            last: None,
            groups: 0,
            outer: Some(outer),
        },
    )?;
    out.push_str("$(");
    Ok(())
}
/// A command substitution ends, at `)`: whose last command is `psub` on a
/// pipe is a process substitution, `<(…)`, when it is among commands (not in
/// a double quote) and `psub` is given only options with a plain value, as
/// `psub -f` or `psub -s .fish`; it is spelled that way, and one that is not
/// that exactly (a psub given arguments, a redirect, a quote or a
/// substitution, in a double quote) cannot be spelled. A redirect before it
/// is left as a substitution, where `<<(` would be a here-document.
fn close(
    out: &mut String,
    at: usize,
    last: Option<(usize, bool)>,
    among_commands: bool,
) -> Option<()> {
    if let Some((pipe, true)) = last {
        let stage = out.get(pipe + 1..).map(str::trim)?;
        let is_psub = stage
            .split_whitespace()
            .next()
            .is_some_and(|word| word == "psub");
        let redirected = out
            .get(..at)
            .is_some_and(|before| before.ends_with(['<', '>']));
        if is_psub && !redirected {
            if !among_commands || !plain_psub(stage) {
                return None;
            }
            out.truncate(pipe);
            let kept = out.trim_end().len();
            out.truncate(kept);
            out.replace_range(at..at + 2, "<(");
        }
    }
    out.push(')');
    Some(())
}

/// Whether `stage` is `psub` and plain options of it: `-f`, `-F`, and `-s`
/// with a value that is a plain literal.
fn plain_psub(stage: &str) -> bool {
    let plain = |value: &str| {
        !value.is_empty()
            && !value.starts_with('-')
            && value.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | ',' | ':')
            })
    };
    let mut words = stage.split_whitespace().skip(1);
    while let Some(word) = words.next() {
        let fine = match word {
            "-f" | "--file" | "-F" | "--fifo" => true,
            "-s" | "--suffix" => words.next().is_some_and(plain),
            _ => word.strip_prefix("--suffix=").is_some_and(plain),
        };
        if !fine {
            return false;
        }
    }
    true
}

/// Whether an `=` stands in the rest of the word that `chars` is in, which
/// ends at a blank, a separator, a redirect or the end of a substitution.
fn equals_ahead(chars: &Scan<'_>) -> bool {
    chars
        .clone()
        .take_while(|next| in_word(*next))
        .any(|next| next == '=')
}

/// Whether `c` goes on a word: not a space, a separator, a redirect or the
/// end of a substitution.
fn in_word(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, ';' | '|' | '&' | '<' | '>' | ')')
}

/// What a `>` outside quotes is, as it is spelled.
enum Redirect {
    /// A write.
    Write,
    /// A pipe, whose `|` is at the place, and is a plain `|` or not.
    Pipe(usize, bool),
}

/// A `>` outside quotes, with what follows it, is read. `>?` is a write that
/// does not clobber, spelled as `>` is. `>|`, `1>|` and `2>|` are a pipe of
/// stdout and of stderr, spelled `|` and `2>&1 |`, and the place of that pipe
/// is given (with whether it is a plain `|`); the other forms of a pipe
/// (`>>|`, `&>|`, a descriptor past 2) cannot be spelled.
fn redirect_out(chars: &mut Scan<'_>, out: &mut String) -> Option<Redirect> {
    let appends = chars.next_if_eq(&'>').is_some();
    if chars.next_if_eq(&'|').is_none() {
        chars.next_if_eq(&'?');
        out.push('>');
        if appends {
            out.push('>');
        }
        return Some(Redirect::Write);
    }
    if appends || out.ends_with('&') {
        return None;
    }
    // The descriptor is the digits that are a word of their own.
    let digits = out.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let alone = out
        .get(..digits)
        .and_then(|before| before.chars().next_back())
        .is_none_or(|before| matches!(before, ' ' | '\t' | '\n' | ';' | '|' | '&' | '('));
    let descriptor = if alone { out.get(digits..)? } else { "" };
    match descriptor {
        "" => {}
        "1" => out.truncate(digits),
        "2" => {
            out.truncate(digits);
            out.push_str("2>&1 ");
        }
        _ => return None,
    }
    let plain = !out.ends_with(['|', '&']);
    let at = out.len();
    out.push('|');
    Some(Redirect::Pipe(at, plain))
}

/// A single-quoted word of fish, after its opening quote, in POSIX: `\'`
/// is a quote and `\\` a backslash in fish.
fn single(chars: &mut Scan<'_>, out: &mut String) -> Option<()> {
    out.push('\'');
    loop {
        match chars.next()? {
            '\'' => {
                out.push('\'');
                return Some(());
            }
            '\\' => match chars.peek() {
                Some('\'') => {
                    chars.next();
                    out.push_str("'\\''");
                }
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                _ => out.push('\\'),
            },
            c => out.push(c),
        }
    }
}

/// The character the escape `\` `first` … is, when it is one that is read
/// as itself.
fn escape(first: char, chars: &mut Scan<'_>) -> Option<char> {
    let (radix, most) = match first {
        'x' | 'X' => (16, 2),
        'u' => (16, 4),
        'U' => (16, 8),
        '0'..='7' => (8, 3),
        _ => return None,
    };
    // An octal escape's first digit is the character after the backslash.
    let (mut value, mut digits) = if radix == 8 {
        (first.to_digit(8)?, 1)
    } else {
        (0, 0)
    };
    while digits < most {
        let Some(digit) = chars
            .next_if(|next| next.is_digit(radix))
            .and_then(|next| next.to_digit(radix))
        else {
            break;
        };
        value = value.checked_mul(radix)?.checked_add(digit)?;
        digits += 1;
    }
    if digits == 0 {
        return None;
    }
    let spelled = char::from_u32(value)?;
    let plain = spelled.is_ascii_alphanumeric()
        || matches!(spelled, '/' | '.' | '-' | '_' | ':' | '@' | '+' | ',');
    plain.then_some(spelled)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spelling of `code`, or `None` when it is not read.
    fn spelled(code: &str) -> Option<String> {
        match to_posix(code) {
            Spelling::Same => Some(code.to_string()),
            Spelling::Other(text) => Some(text),
            Spelling::Unsure => None,
        }
    }

    /// [`spelled`], or `"unsure"`.
    fn said(code: &str) -> String {
        spelled(code).unwrap_or_else(|| "unsure".to_string())
    }

    #[test]
    fn what_is_alike_is_left_alone() {
        assert_eq!(to_posix("echo hi"), Spelling::Same);
        assert_eq!(
            to_posix("echo 'a b' \"c d\" $x \\$y # it's"),
            Spelling::Same
        );
        assert_eq!(to_posix("echo \"a\\nb\" \"\\$(x)\""), Spelling::Same);
        assert_eq!(to_posix("echo a#b"), Spelling::Same);
    }

    #[test]
    fn an_escape_is_the_character_it_makes() {
        assert_eq!(said("\\x72\\x6d -rf x"), "rm -rf x");
        assert_eq!(said("\\057bin\\057rm"), "/bin/rm");
        assert_eq!(said("\\X72m"), "rm");
        assert_eq!(said("a\\x2d"), "a-");
        // In the name of a word with an `=` it keeps a backslash: no
        // assignment to fish, and so none to the grammar.
        assert_eq!(said("\\x58=v"), "\\X=v");
        assert_eq!(said("X\\x5f=v"), "X\\_=v");
        assert_eq!(said("a=\\x58"), "a=X");
        assert_eq!(said("\\x58 b=c"), "X b=c");
        assert_eq!(said("\\x72\\x"), "unsure");
        assert_eq!(said("\\x7e"), "unsure");
        assert_eq!(said("\\x3b"), "unsure");
        assert_eq!(said("\\n"), "unsure");
        assert_eq!(said("\\e"), "unsure");
        assert_eq!(said("\\cA"), "unsure");
        assert_eq!(said("\\x32>f"), "unsure");
        assert_eq!(said("a\\ b\\$c\\\\"), "a\\ b\\$c\\\\");
        assert_eq!(said("echo \\"), "unsure");
    }

    #[test]
    fn a_single_quote_has_fish_escapes() {
        assert_eq!(said("echo 'a\\'b'"), "echo 'a'\\''b'");
        assert_eq!(said("echo 'a\\\\'"), "echo 'a\\'");
        assert_eq!(said("echo 'a\\b'"), "echo 'a\\b'");
        assert_eq!(said("echo 'a"), "unsure");
    }

    #[test]
    fn a_substitution_is_spelled_the_posix_way() {
        assert_eq!(said("ls (pwd)"), "ls $(pwd)");
        assert_eq!(said("ls $(pwd)"), "ls $(pwd)");
        assert_eq!(said("ls \"$(pwd)\""), "ls \"$(pwd)\"");
        assert_eq!(said("ls \"(pwd)\""), "ls \"(pwd)\"");
        assert_eq!(said("a (b (c))"), "a $(b $(c))");
        assert_eq!(said("a (\\x72m)"), "a $(rm)");
        assert_eq!(said("a \"$(\\x72m)\""), "a \"$(rm)\"");
        assert_eq!(said("a (b"), "unsure");
        assert_eq!(said("a b)"), "unsure");
        assert_eq!(said("a (# )\n)"), "a $(# )\n)");
        assert_eq!(said("a >#b"), "unsure");
    }

    #[test]
    fn psub_is_a_process_substitution() {
        assert_eq!(said("source (curl -s u | psub)"), "source <(curl -s u)");
        assert_eq!(said("s (a | psub -f)"), "s <(a)");
        assert_eq!(said("s (a | psub -s .fish)"), "s <(a)");
        assert_eq!(said("s (a | psub --suffix=.x -F)"), "s <(a)");
        assert_eq!(said("s (a; b | psub)"), "s <(a; b)");
        assert_eq!(said("s (a | psub; b)"), "s $(a | psub; b)");
        assert_eq!(said("s (a || psub)"), "s $(a || psub)");
        assert_eq!(said("s (a | psubx)"), "s $(a | psubx)");
        assert_eq!(said("s <(a | psub)"), "s <$(a | psub)");
        assert_eq!(said("s \"$(echo (a | psub))\""), "s \"$(echo <(a))\"");
    }

    #[test]
    fn a_psub_that_is_not_plain_is_not_read() {
        assert_eq!(said("s \"$(a | psub)\""), "unsure");
        assert_eq!(said("s (a | psub (b))"), "unsure");
        assert_eq!(said("s (a | psub -s (b))"), "unsure");
        assert_eq!(said("s (a | psub > f)"), "unsure");
        assert_eq!(said("s (a | psub 2>f)"), "unsure");
        assert_eq!(said("s (a | psub -s)"), "unsure");
        assert_eq!(said("s (a | psub -s 'x')"), "unsure");
        assert_eq!(said("s (a | psub -x)"), "unsure");
    }

    #[test]
    fn an_ampersand_in_a_word_is_not_read() {
        assert_eq!(said("echo a&#b"), "unsure");
        assert_eq!(said("echo {a&#,b}"), "unsure");
        assert_eq!(said("echo a&b"), "unsure");
        assert_eq!(said("echo \"a\"&b"), "unsure");
        assert_eq!(said("echo a& b"), "echo a& b");
        assert_eq!(said("echo a&"), "echo a&");
        assert_eq!(said("echo a&&b"), "echo a&&b");
        assert_eq!(said("echo a 2>&1"), "echo a 2>&1");
        assert_eq!(said("echo a &b"), "echo a &b");
        assert_eq!(said("echo (echo a&)"), "echo $(echo a&)");
    }

    #[test]
    fn a_redirect_is_spelled_the_posix_way() {
        assert_eq!(said("a >| b"), "a | b");
        assert_eq!(said("a >|b"), "a |b");
        assert_eq!(said("a 1>| b"), "a | b");
        assert_eq!(said("a 2>| b"), "a 2>&1 | b");
        assert_eq!(said("a2 >| b"), "a2 | b");
        assert_eq!(said("a >>| b"), "unsure");
        assert_eq!(said("a &>| b"), "unsure");
        assert_eq!(said("a 5>| b"), "unsure");
        assert_eq!(said("a >? b"), "a > b");
        assert_eq!(said("a 2>? b"), "a 2> b");
        assert_eq!(said("a >>? b"), "a >> b");
        assert_eq!(said("a >?b"), "a >b");
        assert_eq!(said("a <? b"), "a < b");
        assert_eq!(said("a > b < c"), "a > b < c");
        assert_eq!(said("a 2>&1 | b"), "a 2>&1 | b");
        assert_eq!(said("s (a >| psub)"), "s <(a)");
    }

    #[test]
    fn a_backtick_is_not_read() {
        assert_eq!(said("echo `x`"), "unsure");
        assert_eq!(said("echo \"`x`\""), "unsure");
        assert_eq!(said("echo '`x`'"), "echo '`x`'");
    }

    #[test]
    fn a_block_of_begin_is_a_group() {
        assert_eq!(said("begin; a; end"), "{  a; }");
        assert_eq!(said("begin\n a\n end"), "{ \n a\n }");
        assert_eq!(said("begin ; a ; end"), "{  a ; }");
        assert_eq!(said("begin;a;end"), "{ a;}");
        assert_eq!(said("x | begin; a; end | y"), "x | {  a; } | y");
        assert_eq!(said("begin; begin; a; end; end"), "{  {  a; }; }");
        assert_eq!(said("a; begin; b; end; c"), "a; {  b; }; c");
        assert_eq!(said("echo (begin; a; end)"), "echo $({  a; })");
        assert_eq!(
            said("begin; echo (begin; a; end); end"),
            "{  echo $({  a; }); }"
        );
        assert_eq!(said("begin; a; end > f"), "{  a; } > f");
    }

    #[test]
    fn begin_and_end_are_words_unless_they_are_commands() {
        assert_eq!(said("echo begin; echo end"), "echo begin; echo end");
        assert_eq!(said("begin; echo begin end; end"), "{  echo begin end; }");
        assert_eq!(said("begin; echo 'end'; end"), "{  echo 'end'; }");
        assert_eq!(said("begin; echo \"end\"; end"), "{  echo \"end\"; }");
        assert_eq!(said("begin a; end"), "begin a; end");
        assert_eq!(said("beginx; a; end"), "beginx; a; end");
        assert_eq!(said("and begin; a; end"), "and begin; a; end");
        assert_eq!(said("end"), "end");
    }

    #[test]
    fn a_keyword_that_is_quoted_or_escaped_is_not_read() {
        assert_eq!(said("begin; a; 'end'"), "unsure");
        assert_eq!(said("begin; a; \"end\""), "unsure");
        assert_eq!(said("begin; a; \\x65nd"), "unsure");
        assert_eq!(said("begin; a; e''nd"), "unsure");
        assert_eq!(said("'begin'; a; end"), "unsure");
        assert_eq!(said("\\x62egin; a; end"), "unsure");
        assert_eq!(said("a; 'end'"), "unsure");
        assert_eq!(said("echo 'end' \"begin\""), "echo 'end' \"begin\"");
        assert_eq!(said("echo (a; 'end')"), "unsure");
        assert_eq!(said("a | 'begin'"), "unsure");
        assert_eq!(said("'beginning'; end"), "'beginning'; end");
    }

    #[test]
    fn a_begin_with_a_comment_or_a_continuation_is_not_read() {
        assert_eq!(said("begin # c\n a; end"), "unsure");
        assert_eq!(said("begin   # c\n a; end"), "unsure");
        assert_eq!(said("begin \\\n; a; end"), "unsure");
        assert_eq!(said("begin;# c\n a; end"), "{ # c\n a; }");
        assert_eq!(said("echo begin # c"), "echo begin # c");
        assert_eq!(said("a # begin # c"), "a # begin # c");
        assert_eq!(said("begin x # c"), "begin x # c");
        assert_eq!(said("and begin # c\n a; end"), "and begin # c\n a; end");
    }

    #[test]
    fn a_block_that_is_not_a_group_is_left_alone() {
        assert_eq!(said("begin; a"), "begin; a");
        assert_eq!(said("begin; end"), "begin; end");
        assert_eq!(said("begin; if x; a; end; end"), "begin; if x; a; end; end");
        assert_eq!(
            said("begin; for x in y; a; end; end"),
            "begin; for x in y; a; end; end"
        );
        assert_eq!(said("begin; begin a; end; end"), "begin; begin a; end; end");
        assert_eq!(
            said("begin; and begin; a; end; end"),
            "begin; and begin; a; end; end"
        );
        assert_eq!(said("echo (begin; a)"), "echo $(begin; a)");
        assert_eq!(said("begin; echo (a; end)"), "begin; echo $(a; end)");
    }

    #[test]
    fn nesting_is_bounded() {
        let deep = format!("{}x{}", "(".repeat(40), ")".repeat(40));
        assert_eq!(spelled(&deep), None);
        let fine = format!("{}x{}", "(".repeat(8), ")".repeat(8));
        assert!(spelled(&fine).is_some());
    }
}
