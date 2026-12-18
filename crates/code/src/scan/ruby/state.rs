// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The state of the Ruby scan: its stack of frames and what it has met on the line.

use crate::parse::MAX_TREE_DEPTH;
use crate::scan::Next;

use super::MAX_RUBY_LITERALS;

/// What a literal is, for what the grammar's scanner asks of the host's C
/// library in it (see [`host_ruby`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lit {
    /// A string, a symbol, a command string or a `%` literal that is none of
    /// the others.
    Plain,
    /// A `%w`, `%W`, `%i` or `%I` literal: its words end at a space.
    Words,
    /// A regular expression, `/…/` or `%r(…)`: its flags follow.
    Regex,
}

/// The `?` of conditionals the scan has met and not met the `:` of, and
/// whether it has met one's colon in the statement.
#[derive(Default)]
pub(super) struct Conditionals {
    /// A `:` right after a value with one open may be its colon, which the
    /// grammar reads, and no symbol's.
    pub(super) open: usize,
    /// A name after a colon, given a literal or a heredoc, is a call the
    /// grammar reads, or a value operated on, and the scan cannot tell which.
    pub(super) colon: bool,
}

/// A literal of the Ruby scan's stack: what ends it, what it reads and what
/// it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Quote {
    /// The byte that closes it.
    pub(super) close: u8,
    /// The byte that opens it again inside it (a `%` literal's paired
    /// delimiter), or none.
    pub(super) open: u8,
    /// Whether it reads `#{…}`.
    pub(super) interp: bool,
    /// How deep it nests its delimiter.
    pub(super) nest: usize,
    /// What it is.
    pub(super) kind: Lit,
}

/// What a frame of the Ruby scan's stack is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rb {
    /// An opening bracket of code.
    Bracket(u8),
    /// A block a keyword opened, to its `end`, and whether the head of a
    /// loop is still open (a `do` there is the loop's own).
    Block { head: bool },
    /// A literal.
    Text(Quote),
    /// The code of a `#{…}` field.
    Field,
    /// The body of a heredoc (by its place among the heredocs), and
    /// whether the scan is at the start of one of its lines.
    Heredoc(usize, bool),
}

impl Quote {
    /// A literal that closes at `close`, with the other fields at their
    /// start: no delimiter that opens it again, and not nested.
    pub(super) fn new(close: u8, interp: bool, kind: Lit) -> Self {
        Self {
            close,
            open: 0,
            interp,
            nest: 0,
            kind,
        }
    }
}

/// A heredoc the Ruby scan met: its word, whether its end may be indented
/// (`<<-`, `<<~`) and whether it reads `#{…}`.
pub(super) struct Heredoc {
    pub(super) word: Vec<u8>,
    pub(super) indent: bool,
    pub(super) interp: bool,
}

/// The Ruby scan's state.
#[derive(Default)]
pub(super) struct RubyScan {
    pub(super) frames: Vec<Rb>,
    pub(super) levels: usize,
    pub(super) most: usize,
    pub(super) literals: usize,
    /// The scanner's limits the code goes past (see [`ruby`]).
    pub(super) marks: usize,
    /// The characters past ASCII the code holds where the scanner may ask
    /// the host's C library about them (see [`host_ruby`]).
    pub(super) classed: usize,
    pub(super) heredocs: Vec<Heredoc>,
    /// The heredocs started on this line, whose bodies start at its end.
    pub(super) pending: Vec<usize>,
    /// The heredocs whose bodies come after the one being read, in order:
    /// one body is open at a time, as the grammar reads them.
    pub(super) queue: Vec<usize>,
    pub(super) next: Next,
    /// Whether the last token was a name that may be a call given an
    /// argument after a space (`p /a/`, `puts <<A`).
    pub(super) command: bool,
    /// Whether the scan is unsure of what the text is, to the end of the
    /// line or to the end of the code: every opener counts and no closer
    /// closes.
    pub(super) unsure: bool,
    pub(super) unsure_to_end: bool,
    /// The conditionals of the statement (see [`Conditionals`]).
    pub(super) conditionals: Conditionals,
    /// Where the line of the last `#$` or `#@` in a heredoc's body ends, and
    /// whether it ends with the heredoc's word (see
    /// [`host_ruby::line_ends_with`]): read once for each line.
    pub(super) word_line: Option<(usize, bool)>,
}

impl RubyScan {
    pub(super) fn push(&mut self, frame: Rb) {
        if matches!(frame, Rb::Text(_)) {
            self.literals += 1;
            if self.literals > MAX_RUBY_LITERALS {
                self.marks += 1;
            }
        }
        self.frames.push(frame);
        self.levels += 1;
        self.most = self.most.max(self.levels);
    }

    pub(super) fn pop(&mut self) {
        if let Some(frame) = self.frames.pop() {
            self.levels -= 1;
            if matches!(frame, Rb::Text(_)) {
                self.literals -= 1;
            }
        }
    }

    pub(super) fn top(&self) -> Option<Rb> {
        self.frames.last().copied()
    }

    pub(super) fn set_top(&mut self, frame: Rb) {
        if let Some(top) = self.frames.last_mut() {
            *top = frame;
        }
    }

    /// Be unsure from here: to the end of the code when the rest of the
    /// line may start what a line's end does not end (a literal, a heredoc,
    /// a line that goes on), or a heredoc's body is to come.
    pub(super) fn doubt(&mut self, text: &[u8], at: usize) {
        self.unsure = true;
        let rest = text.get(at + 1..).unwrap_or_default();
        let rest = rest.split(|&b| b == b'\n').next().unwrap_or_default();
        if !self.pending.is_empty() || rest.iter().any(|b| b"\"'`%/\\?:".contains(b) || *b == b'<')
        {
            self.unsure_to_end = true;
        }
    }

    /// Whether the scan has seen enough to refuse the code.
    pub(super) fn refused(&self) -> bool {
        self.most > MAX_TREE_DEPTH || self.marks > 0
    }
}
