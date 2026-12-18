// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The counts taken before a script is parsed: shapes a grammar takes too
//! long over, or that are too deep to read whatever it makes of them, found
//! by counting bytes.
//!
//! Text the shell surely reads as a literal is not counted, since nothing in
//! it is a command: in a POSIX shell a single-quoted string (`'…'`, `$'…'`)
//! and the body of a here-document whose delimiter is quoted (`<<'EOF'`), or
//! is a plain name and whose body holds no `$(`, backquote or backslash, and
//! in either case does not start with a backslash (the bash grammar reads the
//! lines a body starts with, while they start with one, as code: see
//! [`Heredoc::literal`]), and ends at a line that is the delimiter and
//! nothing else (the grammar ends it at one that starts with it, after
//! the blanks at the start of the line, and reads the rest as code: see
//! [`Heredoc::body_end`]); in cmd a string
//! quoted on one line. Each is found
//! by a walk that keeps track of double quotes, escapes, comments and
//! brackets: a command substitution (`$( … )`), in a double-quoted string or
//! not, is walked as code up to the `)` that closes it, and a `<<` in
//! arithmetic (`(( … ))`, `$(( … ))`, `$[ … ]`) is a shift, not a
//! here-document. The walk stops skipping for
//! the rest of the text at anything it cannot follow for sure (a backquote
//! in double quotes, a quote or a here-document that is not closed, a
//! here-document delimiter with an expansion, a `case` inside brackets,
//! whose patterns close with a `)` that opened nothing): there it counts
//! everything, so a mistake can only count more. The walk is one pass over
//! the text.

use std::ops::ControlFlow;

use crate::unit::MAX_TREE_DEPTH;
use crate::Shell;

/// The most here-documents a POSIX script may start on one line before it is
/// not read: the bash grammar holds each until the line ends and takes time
/// that grows with the square of how many are waiting (a second, at the
/// length limit), and no real script starts this many on a line. Here-
/// documents on lines of their own that follow a command (`cat <<A` and a
/// line break, repeated) cost no more than the text does, and here-strings
/// (`<<<`) are not here-documents.
const MAX_HEREDOCS: usize = 256;

/// The most `&`, and the most `|`, a cmd line may hold before it is not
/// read: cmd's grammar nests a chain one level for each, so a line past
/// the depth the walk goes is unreadable whatever else it holds, and its
/// grammar takes time that grows with the square of the chain to find that
/// out (seconds, at the length limit).
const MAX_CMD_SEPARATORS: usize = MAX_TREE_DEPTH;

/// The most pipes (`|`, not `||`) one POSIX pipeline may hold outside
/// quotes before the line is not read: the bash grammar takes time and
/// memory that grow with the square of the stages of a pipeline that ends in
/// an error (`a|` repeated to the length limit takes 20 to 30 seconds in a
/// release build, and `\||`, which is the same pipeline, 4 GB), and no real
/// pipeline has this many stages. A pipeline ends at `;`, `&`, `&&`, `||` and
/// a line break that does not follow a `|`, each as an operator (the `;` and
/// `&` of `\;` and `\&` end nothing, and the `|` after a `\|` is a pipe, not
/// the second of a `||`; the `&` after a `\|`, `\<` or `\>` is no redirect, and a
/// line break after an even run of backslashes is a line break, not a joined
/// line), so a line
/// may hold many short ones (a script of 450 `grep x f | wc -l`); a list in
/// brackets (`( … )`, `$( … )`, `{ … }`) is part of the pipeline around it,
/// whose pipes it adds to. A `|` in a double-quoted string or a comment is
/// text (a table in a pull request's body) and is not counted.
const MAX_PIPES: usize = MAX_TREE_DEPTH;

/// The most pipes a POSIX line may hold in all, its scripts (`bash -c '…'`)
/// included, whatever pipelines they make. They are counted as [`MAX_PIPES`]
/// counts them, but for a `|` a backslash escapes (a word to the grammar) and
/// the body of a here-document past the lines the grammar reads as code (text
/// to it, which a table or a log written through `cat <<'EOF'` is full of).
/// Each stage is a command the line has to judge, and the grammar takes about
/// twice as long over a stage as over a command that ends in `;`, so a line
/// of pipelines each under [`MAX_PIPES`] still took just over a quarter of a
/// second at the length limit (`echo ` and `a|` three hundred times and `a;`,
/// repeated: 0.29 s; `a|` twenty times and `a&`, repeated: 0.27 s). With this
/// many, such a line takes under a fifth of a second; no real line has so
/// many (the most of the everyday ones is five, and a script of 450
/// `grep x f | wc -l` has 450).
const MAX_LINE_PIPES: usize = 4096;

/// Whether the grammar of `shell` would take too long over `text`, and why,
/// found by counting bytes without parsing, outside the literals the module
/// comment names:
///
/// - more brackets opened, with none closed in between, than a parse tree
///   is walked deep: the line is unreadable whatever the grammar makes of
///   it, and the grammars take seconds to find that out at the length limit
///   (see [`Openers`]);
/// - in cmd, more `&`, or more `|`, than [`MAX_CMD_SEPARATORS`] (`&&` and
///   `||` count once);
/// - in a POSIX shell, more here-documents started on one line (a `\` before
///   the line break continues it) than [`MAX_HEREDOCS`], and more pipes in
///   one pipeline, outside double quotes, than [`MAX_PIPES`], or more in
///   all than [`MAX_LINE_PIPES`]: `piped` is how many the line's scripts
///   read before this one held, and has this one's added.
pub(crate) fn too_tangled(text: &str, shell: Shell, piped: &mut usize) -> Option<&'static str> {
    let mut pipelines = Pipelines {
        command: true,
        total: *piped,
        ..Pipelines::default()
    };
    let found = count(text, shell, &mut pipelines);
    *piped = pipelines.total;
    found
}

/// [`too_tangled`] with the pipes of `pipelines` counted into it.
fn count(text: &str, shell: Shell, pipelines: &mut Pipelines) -> Option<&'static str> {
    let counted = match shell {
        Shell::Posix => posix(text.as_bytes()),
        Shell::Cmd => cmd(text.as_bytes()),
        Shell::PowerShell => Counted::raw(text.as_bytes()),
    };
    let bytes = counted.bytes.as_slice();
    let mut openers = Openers::default();
    let mut heredocs = 0_usize;
    let (mut ands, mut pipes) = (0_usize, 0_usize);
    // How many `<` in a row end just before `at`, and whether the `&` or `|`
    // just before it was the second of a pair.
    let (mut run, mut paired) = (0_usize, false);
    // A line break after the text settles a run of `<` at its end.
    for (at, byte) in bytes
        .iter()
        .copied()
        .chain(std::iter::once(b'\n'))
        .enumerate()
    {
        if shell == Shell::Posix
            && counted.code(at)
            && pipelines.too_many(bytes, at, !counted.body(at))
        {
            return Some("chains too many commands to read");
        }
        if byte == b'<' {
            run += 1;
            continue;
        }
        // `<<EOF` starts a here-document, `<<<` a here-string; more than
        // three in a row is noise, which counts.
        if shell == Shell::Posix && (run == 2 || run >= 4) {
            heredocs += 1;
            if heredocs > MAX_HEREDOCS {
                return Some("starts too many here-documents to read");
            }
        }
        run = 0;
        if openers.too_deep(bytes, at, shell) {
            return Some("nests too deeply to read");
        }
        match byte {
            b'\n' if at == 0 || bytes[at - 1] != b'\\' => heredocs = 0,
            b'&' | b'|' if shell == Shell::Cmd => {
                // The second of two the same is part of `&&` or `||`.
                let second = !paired && at >= 1 && bytes[at - 1] == byte;
                paired = second;
                if !second {
                    let count = if byte == b'&' { &mut ands } else { &mut pipes };
                    *count += 1;
                    if *count > MAX_CMD_SEPARATORS {
                        return Some("chains too many commands to read");
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// The brackets a script opens and has not closed, counted byte by byte,
/// each kind apart, so a closer counts off only the kind it closes: `(` in
/// every shell; `${` in a POSIX shell, where a `{` elsewhere is a word as
/// often as a group; `{` and `[` in PowerShell, which open a block, a hash
/// table, a variable's name (`${…}`), a type or an index. To find a line
/// of them unreadable, cmd's grammar takes time that grows with the square
/// of the depth, PowerShell's lexer reads on to the next `}` at each `${`,
/// and the grammars recover from an error at each, up to a second at the
/// length limit; the count reads the line once.
#[derive(Default)]
struct Openers {
    parens: usize,
    braces: usize,
    squares: usize,
}

impl Openers {
    /// Count the byte at `at`; whether more are open now than a parse tree
    /// is walked deep.
    fn too_deep(&mut self, bytes: &[u8], at: usize, shell: Shell) -> bool {
        let count = match bytes.get(at) {
            Some(b'(' | b')') => &mut self.parens,
            Some(b'{') if shell == Shell::PowerShell => &mut self.braces,
            Some(b'{') if shell == Shell::Posix && at > 0 && bytes[at - 1] == b'$' => {
                &mut self.braces
            }
            // Only a `${` is counted in a POSIX shell, but any `}` may
            // close it.
            Some(b'}') if shell != Shell::Cmd => &mut self.braces,
            Some(b'[' | b']') if shell == Shell::PowerShell => &mut self.squares,
            _ => return false,
        };
        if matches!(bytes.get(at), Some(b')' | b'}' | b']')) {
            *count = count.saturating_sub(1);
            return false;
        }
        *count += 1;
        self.parens + self.braces + self.squares > MAX_TREE_DEPTH
    }
}

/// The pipes of each POSIX pipeline, counted byte by byte over the code
/// (see [`MAX_PIPES`]).
#[derive(Default)]
struct Pipelines {
    /// The pipes of the pipeline the count is in.
    piped: usize,
    /// The pipes of the line so far, in this script and in the scripts read
    /// before it.
    total: usize,
    /// The pipes of the pipeline a separator just ended: a `|` right after
    /// it is an error the grammar reads as going on with that pipeline.
    held: Option<usize>,
    /// The brackets and compound commands open, innermost last, each with
    /// the pipes counted when it opened: a list in it ends a pipeline only
    /// back to there.
    open: Vec<(Group, usize)>,
    /// Whether a word that starts now is in command position, where a
    /// reserved word is one.
    command: bool,
    /// The last byte of code before this one that is not a blank.
    last: u8,
    /// Whether the next byte is escaped: a backslash that is not itself
    /// escaped comes right before it.
    escaping: bool,
    /// Whether the byte just before this one was escaped.
    after_escaped: bool,
}

/// A bracket or compound command a pipeline may go on around.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Paren,
    Brace,
    Test,
    If,
    Loop,
    Case,
}

impl Pipelines {
    /// Count the byte of code at `at`; whether the pipeline it is in now
    /// has too many pipes. A line break is the last byte.
    fn too_many(&mut self, bytes: &[u8], at: usize, counted: bool) -> bool {
        let byte = bytes.get(at).copied().unwrap_or(b'\n');
        // A byte a backslash escapes is part of a word whatever it is: a `;`
        // or `&` ends nothing, and a `|` is neither the first nor the second
        // of a `||` (so `\||` is two pipes, one of them escaped, as `\|`
        // alone is: it pipes nothing, but the count errs towards more).
        let escaped = self.escaping;
        self.escaping = !escaped && byte == b'\\';
        let before_escaped = std::mem::replace(&mut self.after_escaped, escaped);
        if matches!(byte, b' ' | b'\t') {
            return false;
        }
        let before = at.checked_sub(1).and_then(|at| bytes.get(at)).copied();
        let after = bytes.get(at + 1).copied();
        let last = std::mem::replace(&mut self.last, byte);
        let separator = match byte {
            // `||` is a list, not a pipe.
            b'|' if !escaped
                && (after == Some(b'|') || (before == Some(b'|') && !before_escaped)) =>
            {
                true
            }
            b'|' => {
                if let Some(held) = self.held.take() {
                    self.piped = self.piped.max(held);
                }
                self.piped += 1;
                // An escaped `|` is no pipe to the grammar, and the body of
                // a here-document is text to it: neither is work for the
                // line (the pipeline's count errs towards more).
                self.total += usize::from(counted && !escaped);
                self.command = true;
                return self.piped > MAX_PIPES || self.total > MAX_LINE_PIPES;
            }
            // `|&`, `>&`, `<&` and `&>` are not lists.
            b'&' => {
                let redirect = matches!(before, Some(b'|' | b'<' | b'>')) && !before_escaped;
                !escaped && !redirect && after != Some(b'>')
            }
            b';' => !escaped,
            // A line break after a `|` goes on with the pipeline, and one
            // that a backslash escapes (one after an odd run of them: after
            // `\\\\` it is not) joins the lines.
            b'\n' => last != b'|' && !escaped,
            _ => false,
        };
        if separator {
            let base = self.open.last().map_or(0, |(_, base)| *base);
            self.held = Some(self.held.map_or(self.piped, |held| held.max(self.piped)));
            self.piped = base;
            self.command = true;
            return false;
        }
        if matches!(byte, b'&' | b'\n' | b'<' | b'>') {
            return false;
        }
        self.held = None;
        match byte {
            b'(' => {
                self.opened(Group::Paren);
                self.command = true;
            }
            // In a `case`, a `)` that opened nothing ends a pattern.
            b')' if self.open.last().map(|(group, _)| *group) == Some(Group::Case) => {
                self.command = true;
            }
            b')' => {
                self.closed(Group::Paren);
                self.command = false;
            }
            _ if before.is_none_or(breaks_word) => {
                let word = &bytes[at..];
                let word = &word[..word
                    .iter()
                    .position(|byte| breaks_word(*byte))
                    .unwrap_or(word.len())];
                self.word(word);
            }
            _ => {}
        }
        false
    }

    /// Read a word, which may be a reserved one.
    fn word(&mut self, word: &[u8]) {
        let command = std::mem::replace(&mut self.command, false);
        if !command {
            if word == b"]]" {
                self.closed(Group::Test);
            }
            return;
        }
        match word {
            b"if" => self.opened(Group::If),
            b"while" | b"until" => self.opened(Group::Loop),
            b"for" | b"select" => {
                self.opened(Group::Loop);
                return;
            }
            b"case" => {
                self.opened(Group::Case);
                return;
            }
            b"{" => self.opened(Group::Brace),
            b"[[" => {
                self.opened(Group::Test);
                return;
            }
            b"then" | b"else" | b"elif" | b"do" | b"!" | b"time" => {}
            b"fi" => return self.closed(Group::If),
            b"done" => return self.closed(Group::Loop),
            b"esac" => return self.closed(Group::Case),
            b"}" => return self.closed(Group::Brace),
            _ => return,
        }
        self.command = true;
    }

    fn opened(&mut self, group: Group) {
        self.open.push((group, self.piped));
    }

    /// Close `group` if it is the innermost open; a word or bracket that
    /// closes another is an error, and closes nothing.
    fn closed(&mut self, group: Group) {
        if self.open.last().map(|(open, _)| *open) == Some(group) {
            self.open.pop();
        }
    }
}

/// A text as the counts read it.
struct Counted {
    /// The bytes counted: the text, with each literal skipped left as one
    /// `x` (so the words beside it stay apart), and each here-document body
    /// skipped left out.
    bytes: Vec<u8>,
    /// What each byte is.
    kinds: Vec<Kind>,
}

/// What a byte of a POSIX script is, to the count of pipes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Code,
    /// In the body of a here-document that is counted as code (see
    /// [`Heredoc::literal`]) past the lines the grammar reads as code, which
    /// it reads as the body: counted as code for a pipeline, but its pipes
    /// are no work for the grammar, so they are not counted for the line.
    Body,
    /// In a double-quoted string, where a `|` is text.
    Text,
    /// In a comment.
    Comment,
}

impl Counted {
    fn raw(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.to_vec(),
            kinds: vec![Kind::Code; bytes.len()],
        }
    }

    fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
            kinds: Vec::with_capacity(capacity),
        }
    }

    fn push(&mut self, byte: u8, kind: Kind) {
        self.bytes.push(byte);
        self.kinds.push(kind);
    }

    fn extend(&mut self, bytes: &[u8], kind: Kind) {
        self.bytes.extend_from_slice(bytes);
        self.kinds.resize(self.bytes.len(), kind);
    }

    /// Whether the byte at `at` is code.
    fn code(&self, at: usize) -> bool {
        matches!(self.kinds.get(at), Some(Kind::Code | Kind::Body))
    }

    /// Whether the byte at `at` is the text of a here-document body counted
    /// as code (see [`Kind::Body`]).
    fn body(&self, at: usize) -> bool {
        self.kinds.get(at) == Some(&Kind::Body)
    }

    /// The body of a here-document counted as code, as the grammar reads it:
    /// the lines it reads as code are code, and the rest is [`Kind::Body`].
    fn heredoc_body(&mut self, body: &[u8]) {
        let code = code_lines(body);
        self.extend(&body[..code], Kind::Code);
        self.extend(&body[code..], Kind::Body);
    }

    /// Everything from `at` on counted, and the walk over: what comes next
    /// cannot be followed for sure.
    fn rest(mut self, bytes: &[u8], at: usize) -> Self {
        self.extend(bytes.get(at..).unwrap_or_default(), Kind::Code);
        self
    }
}

/// A bracket the POSIX walk is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bracket {
    /// `(`: a subshell, a function's `()`, a pattern.
    Plain,
    /// `$(`; `string` says it is in a double-quoted string, which goes on
    /// after the `)`.
    Substitution { string: bool },
    /// The outer `(` of `((` or `$((`.
    Arithmetic,
    /// `$[`, and a `[` in it.
    Square,
}

/// The brackets a POSIX walk is in, innermost last.
#[derive(Default)]
struct Brackets {
    open: Vec<Bracket>,
    /// How many of them are arithmetic, where `<<` is a shift.
    arithmetic: usize,
}

impl Brackets {
    fn push(&mut self, bracket: Bracket) {
        if matches!(bracket, Bracket::Arithmetic | Bracket::Square) {
            self.arithmetic += 1;
        }
        self.open.push(bracket);
    }

    /// Close the innermost bracket on `byte` (`)` or `]`), if it is one
    /// that byte closes.
    fn close(&mut self, byte: u8) -> Option<Bracket> {
        let last = *self.open.last()?;
        if (byte == b']') != (last == Bracket::Square) {
            return None;
        }
        self.open.pop();
        if matches!(last, Bracket::Arithmetic | Bracket::Square) {
            self.arithmetic -= 1;
        }
        Some(last)
    }

    /// Open `$(` at `at` (just past the `$`), or `$((`; `string` says it is
    /// in a double-quoted string. Where the walk goes on.
    fn substitution(
        &mut self,
        counted: &mut Counted,
        bytes: &[u8],
        at: usize,
        string: bool,
    ) -> usize {
        self.push(Bracket::Substitution { string });
        counted.push(b'(', Kind::Code);
        if bytes.get(at + 1) == Some(&b'(') {
            self.push(Bracket::Arithmetic);
            counted.push(b'(', Kind::Code);
            return at + 2;
        }
        at + 1
    }
}

/// What a POSIX script's counts read (see the module comment).
fn posix(bytes: &[u8]) -> Counted {
    let mut walk = Walk {
        bytes,
        counted: Counted::with_capacity(bytes.len()),
        at: 0,
        double: false,
        comment: false,
        dollar: false,
        waiting: Vec::new(),
        brackets: Brackets::default(),
    };
    while let Some(&byte) = bytes.get(walk.at) {
        if let ControlFlow::Break(from) = walk.step(byte) {
            return walk.counted.rest(bytes, from);
        }
    }
    walk.counted
}

/// The state of the walk over a POSIX script that [`posix`] makes. A method
/// that returns `Break(from)` ends the walk: everything from `from` on is
/// counted as code.
struct Walk<'b> {
    bytes: &'b [u8],
    counted: Counted,
    /// Where the walk stands.
    at: usize,
    /// Whether it is in a double-quoted string.
    double: bool,
    /// Whether it is in a comment, which ends at a line break.
    comment: bool,
    /// Whether the byte before was a `$`.
    dollar: bool,
    /// The here-documents the line started, whose bodies follow it.
    waiting: Vec<Heredoc>,
    brackets: Brackets,
}

impl Walk<'_> {
    /// Count `byte`, at the position, as `kind` and move past it.
    fn take(&mut self, byte: u8, kind: Kind) {
        self.counted.push(byte, kind);
        self.at += 1;
    }

    /// Count the two bytes at the position (an escape) as `kind`.
    fn escape(&mut self, kind: Kind) {
        let at = self.at;
        self.counted.extend(
            self.bytes.get(at..at + 2).unwrap_or(&self.bytes[at..]),
            kind,
        );
        self.at += 2;
    }

    fn step(&mut self, byte: u8) -> ControlFlow<usize> {
        if self.comment && byte != b'\n' {
            self.take(byte, Kind::Comment);
            return ControlFlow::Continue(());
        }
        self.comment = false;
        if self.double {
            return self.in_string(byte);
        }
        let after_dollar = std::mem::replace(&mut self.dollar, false);
        let (bytes, at) = (self.bytes, self.at);
        match byte {
            b'\\' => self.escape(Kind::Code),
            b'\'' => match single_closed(bytes, at + 1, after_dollar) {
                Some(end) => {
                    self.counted.push(b'x', Kind::Code);
                    self.at = end + 1;
                }
                None => return ControlFlow::Break(at),
            },
            b'"' => {
                self.take(byte, Kind::Text);
                self.double = true;
            }
            b'#' if at == 0 || breaks_word(bytes[at - 1]) => {
                self.take(byte, Kind::Comment);
                self.comment = true;
            }
            b'(' if after_dollar => {
                self.at = self
                    .brackets
                    .substitution(&mut self.counted, bytes, at, false);
            }
            b'(' => {
                let arithmetic = bytes.get(at + 1) == Some(&b'(');
                self.brackets.push(if arithmetic {
                    Bracket::Arithmetic
                } else {
                    Bracket::Plain
                });
                self.take(byte, Kind::Code);
            }
            b'[' if after_dollar || self.brackets.open.last() == Some(&Bracket::Square) => {
                self.brackets.push(Bracket::Square);
                self.take(byte, Kind::Code);
            }
            b')' | b']' => {
                if self.brackets.close(byte) == Some(Bracket::Substitution { string: true }) {
                    self.double = true;
                }
                self.take(byte, Kind::Code);
            }
            // A `case` pattern closes with a `)` that opened nothing, which
            // in brackets would close the wrong one.
            b'c' if !self.brackets.open.is_empty()
                && (at == 0 || breaks_word(bytes[at - 1]))
                && bytes[at..].starts_with(b"case")
                && bytes.get(at + 4).is_none_or(|byte| breaks_word(*byte)) =>
            {
                return ControlFlow::Break(at);
            }
            b'<' => return self.angle(),
            b'\n' => return self.heredoc_bodies(),
            _ => {
                self.take(byte, Kind::Code);
                self.dollar = byte == b'$';
            }
        }
        ControlFlow::Continue(())
    }

    /// A byte in a double-quoted string.
    fn in_string(&mut self, byte: u8) -> ControlFlow<usize> {
        match byte {
            b'\\' => self.escape(Kind::Text),
            b'"' => {
                self.take(byte, Kind::Text);
                self.double = false;
            }
            // A backquote's substitution in a string holds quotes and
            // backslashes of its own.
            b'`' => return ControlFlow::Break(self.at),
            // A `$(` in a string is code up to its `)`, and the string
            // goes on after it.
            b'$' if self.bytes.get(self.at + 1) == Some(&b'(') => {
                self.counted.push(byte, Kind::Code);
                self.at =
                    self.brackets
                        .substitution(&mut self.counted, self.bytes, self.at + 1, true);
                self.double = false;
            }
            _ => self.take(byte, Kind::Text),
        }
        ControlFlow::Continue(())
    }

    /// A run of `<`, which is a here-document's start when it is `<<`.
    fn angle(&mut self) -> ControlFlow<usize> {
        let (bytes, at) = (self.bytes, self.at);
        let run = bytes[at..].iter().take_while(|byte| **byte == b'<').count();
        self.counted.extend(&bytes[at..at + run], Kind::Code);
        self.at += run;
        // In arithmetic, `<<` is a shift.
        if run == 2 && self.brackets.arithmetic == 0 {
            let Some((heredoc, end)) = heredoc(bytes, self.at) else {
                return ControlFlow::Break(self.at);
            };
            self.counted.extend(&bytes[self.at..end], Kind::Code);
            self.at = end;
            self.waiting.push(heredoc);
        }
        ControlFlow::Continue(())
    }

    /// A line break, and the bodies of the here-documents the line started,
    /// which follow it in order.
    fn heredoc_bodies(&mut self) -> ControlFlow<usize> {
        self.take(b'\n', Kind::Code);
        let bytes = self.bytes;
        for heredoc in self.waiting.drain(..) {
            let at = self.at;
            let Some(close) = heredoc.body_end(bytes, at) else {
                return ControlFlow::Break(at);
            };
            if !close.exact {
                // The grammar ends the body at a line that starts
                // with the delimiter after the blanks at the start
                // of the line, and reads the rest of that line, and
                // what follows, as code.
                if !heredoc.literal(&bytes[at..close.line]) {
                    self.counted.heredoc_body(&bytes[at..close.line]);
                }
                return ControlFlow::Break(close.line);
            }
            if !heredoc.literal(&bytes[at..close.end]) {
                self.counted.heredoc_body(&bytes[at..close.end]);
            }
            self.at = close.end;
        }
        ControlFlow::Continue(())
    }
}

/// How many bytes of the start of `body`, a here-document's body that is
/// counted as code, the grammar reads as code: the lines it starts with while
/// they start with a backslash (after any blank ones), which is all of `body`
/// when it cannot be told that the code stops there. A line that may go on
/// onto the next (an odd run of backslashes, or a `|`, `&&` or `||`, at its
/// end), start a quote, a substitution, a group or a here-document of its own
/// (`"`, `'`, a backquote, `(`, `<<`) holds code the lines after it may be
/// part of, so the whole body is code.
fn code_lines(body: &[u8]) -> usize {
    let blank = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c);
    let mut end = 0;
    for line in body.split_inclusive(|byte| *byte == b'\n') {
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        let text = text.trim_ascii_end();
        let start = text.iter().position(|byte| !blank(byte));
        let Some(start) = start else {
            end += line.len();
            continue;
        };
        if text[start] != b'\\' {
            return end;
        }
        let slashes = text.iter().rev().take_while(|byte| **byte == b'\\').count();
        let goes_on = slashes % 2 == 1 || text.ends_with(b"|") || text.ends_with(b"&&");
        let opens = text
            .iter()
            .any(|byte| matches!(byte, b'"' | b'\'' | b'`' | b'('))
            || text.windows(2).any(|pair| pair == b"<<");
        if goes_on || opens {
            return body.len();
        }
        end += line.len();
    }
    body.len()
}

/// Where the single-quoted string whose text starts at `from` closes; `ansi`
/// says it is a `$'…'` string, in which a backslash escapes the next byte.
fn single_closed(bytes: &[u8], from: usize, ansi: bool) -> Option<usize> {
    let mut at = from;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\'' => return Some(at),
            b'\\' if ansi => at += 2,
            _ => at += 1,
        }
    }
    None
}

/// Whether `byte` ends a word, so a `#` after it starts a comment.
fn breaks_word(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'<' | b'>'
    )
}

/// A here-document a line started, waiting for its body.
struct Heredoc {
    /// The delimiter, its quotes taken off.
    word: Vec<u8>,
    /// Whether the delimiter was quoted, which makes the body a literal.
    quoted: bool,
    /// `<<-`: tabs before the closing delimiter are taken off.
    tabs: bool,
}

/// Where a here-document's body ends (see [`Heredoc::body_end`]).
struct Close {
    /// The start of the line that closes it.
    line: usize,
    /// Just past that line.
    end: usize,
    /// Whether the line is the delimiter and nothing else.
    exact: bool,
}

impl Heredoc {
    /// Where the body that starts at `from` ends; `None` when no line closes
    /// it. The grammar's scanner skips the whitespace at the start of every
    /// line (`while (iswspace(lexer->lookahead))`: a space, a tab, a vertical
    /// tab, a form feed, a `\r`), for every here-document and not only for
    /// `<<-`, and ends the body at the first line that then starts with the
    /// delimiter, whatever follows it on the line; it reads what follows as
    /// code. The shell ends a body only at a line that is the delimiter (after
    /// the tabs `<<-` takes off). So the first line that starts with it, after
    /// that whitespace, closes the body here; it is exact only when the shell
    /// would end the body there too, and any other is counted as code.
    fn body_end(&self, bytes: &[u8], from: usize) -> Option<Close> {
        let mut start = from;
        while start < bytes.len() {
            let end = bytes[start..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(bytes.len(), |at| start + at);
            let full = &bytes[start..end];
            let mut line = full;
            while self.tabs && line.first() == Some(&b'\t') {
                line = &line[1..];
            }
            let blanks = full
                .iter()
                .take_while(|byte| matches!(**byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c))
                .count();
            if full[blanks..].starts_with(&self.word) {
                return Some(Close {
                    line: start,
                    end: (end + 1).min(bytes.len()),
                    exact: line == self.word.as_slice(),
                });
            }
            start = end + 1;
        }
        None
    }

    /// Whether `body` (up to the line that closes it, see
    /// [`body_end`](Self::body_end)) is a literal to the shell: the delimiter
    /// was quoted, or is a plain name (not the operand of a shift in
    /// arithmetic) and the body expands nothing that runs and joins no
    /// lines.
    ///
    /// A body that starts with a backslash is not counted as one, whatever
    /// the shell does with it: the bash grammar reads the lines a body starts
    /// with as code while they start with a backslash (after any blank
    /// ones), a whole command line each, quotes and substitutions that span
    /// lines included, and takes memory and time that grow with the square of
    /// a pipeline in them that ends in an error. The first line that starts
    /// with anything else, and a later line that starts with a backslash,
    /// are body.
    fn literal(&self, body: &[u8]) -> bool {
        let first = body
            .iter()
            .find(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c));
        first != Some(&b'\\')
            && (self.quoted
                || (self
                    .word
                    .first()
                    .is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
                    && self
                        .word
                        .iter()
                        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                    && !body.contains(&b'`')
                    && !body.contains(&b'\\')
                    && !body.windows(2).any(|pair| pair == b"$(")))
    }
}

/// The here-document whose delimiter follows `<<` at `at`, and where the
/// delimiter ends; `None` for one the walk cannot follow (no delimiter, or
/// one with an expansion in it).
fn heredoc(bytes: &[u8], mut at: usize) -> Option<(Heredoc, usize)> {
    let tabs = bytes.get(at) == Some(&b'-');
    at += usize::from(tabs);
    while matches!(bytes.get(at), Some(b' ' | b'\t')) {
        at += 1;
    }
    let (mut word, mut quoted) = (Vec::new(), false);
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\'' => {
                let end = single_closed(bytes, at + 1, false)?;
                word.extend_from_slice(&bytes[at + 1..end]);
                quoted = true;
                at = end + 1;
            }
            b'"' => {
                at += 1;
                loop {
                    match *bytes.get(at)? {
                        b'"' => break,
                        b'$' | b'`' => return None,
                        b'\\' => {
                            word.push(*bytes.get(at + 1)?);
                            at += 2;
                        }
                        other => {
                            word.push(other);
                            at += 1;
                        }
                    }
                }
                quoted = true;
                at += 1;
            }
            b'\\' => {
                word.push(*bytes.get(at + 1)?);
                quoted = true;
                at += 2;
            }
            b'$' | b'`' => return None,
            byte if breaks_word(byte) => break,
            byte => {
                word.push(byte);
                at += 1;
            }
        }
    }
    (!word.is_empty()).then_some((Heredoc { word, quoted, tabs }, at))
}

/// What a cmd script's counts read: a string closed on its line is a
/// literal; `^` escapes the byte after it, a `"` too.
fn cmd(bytes: &[u8]) -> Counted {
    let mut counted = Counted::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'^' => {
                counted.extend(bytes.get(at..at + 2).unwrap_or(&bytes[at..]), Kind::Code);
                at += 2;
            }
            b'"' => {
                let close = bytes[at + 1..]
                    .iter()
                    .position(|byte| matches!(byte, b'"' | b'\n'))
                    .map(|end| at + 1 + end)
                    .filter(|end| bytes[*end] == b'"');
                if let Some(end) = close {
                    counted.push(b'x', Kind::Code);
                    at = end + 1;
                } else {
                    counted.push(byte, Kind::Code);
                    at += 1;
                }
            }
            _ => {
                counted.push(byte, Kind::Code);
                at += 1;
            }
        }
    }
    counted
}

#[cfg(test)]
mod tests;
