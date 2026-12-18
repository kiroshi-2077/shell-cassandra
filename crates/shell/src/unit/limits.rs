//! The bounds on what a line may make the guard read: how deep, how long, how
//! often. Past them the line is unreadable, and so risky.

/// How deep shells may start shells (`bash -c "sh -c '…'"`) before the line
/// is too nested to read.
pub(crate) const MAX_DEPTH: usize = 8;

/// How deep a parse tree is walked before the line is too nested to read:
/// walking deeper would risk overflowing the stack.
pub(crate) const MAX_TREE_DEPTH: usize = 400;

/// How many of the line's levels (see [`MAX_TREE_DEPTH`]) may be above inline
/// code for it to be read: the code reader walks its own tree, up to as many
/// levels again, with the line's frames under it.
#[cfg(feature = "inline")]
pub(crate) const MAX_LEVELS_ABOVE_CODE: usize = MAX_TREE_DEPTH / 4;

/// The longest line read: past it, the line is not read at all.
pub(crate) const MAX_LEN: usize = 64 * 1024;

/// The most nested script text read for one line, in bytes, with the parts
/// of the line read again (see [`read_again`]): past it, the line is
/// unreadable. A nested script is read once for each time the line starts
/// it, so this bounds the work whatever the nesting does. It is a
/// few times the longest line, which a plain line never nears.
pub(super) const MAX_NESTED_READ: usize = 4 * MAX_LEN;

/// How much the grammars' lexers may read for a line before the parse is
/// stopped and the text is unreadable: [`MAX_LEXED_BASE`] bytes, and
/// [`MAX_LEXED`] times the text parsed for the line (its scripts and inline
/// code too), in the bytes the grammar is handed: [`LEXED_PIECE`] at a time,
/// so what its lexer reads, again or for the first time, is counted to
/// within a piece. That needs no clock, so the answer is the same on every
/// machine.
///
/// A line a person or an agent writes is read once or twice over, and a few
/// shapes a few hundred times over a short text (cmd's chain of 400
/// commands, its brackets 400 deep, a here-document after a long group):
/// under a megabyte. The noise that stalls a grammar goes back over the rest
/// of the line at every token, and reads gigabytes at the length limit (a
/// lexer reads a megabyte in a few milliseconds).
pub(crate) const MAX_LEXED: usize = 32;

/// See [`MAX_LEXED`].
pub(crate) const MAX_LEXED_BASE: usize = 4 * 1024 * 1024;

/// The most bytes the grammar is handed at once (more only to end where a
/// character does): see [`MAX_LEXED`].
pub(crate) const LEXED_PIECE: usize = 256;

/// How many times the POSIX and PowerShell grammars may start to recover
/// from an error in a line before the parse is stopped and the line is
/// unreadable, as the grammar's log says (`resume version`, see
/// [`Recovery::Counted`]). Each start tries every token the grammar knows as
/// a missing one, with every reduction that token allows: up to some tens of
/// microseconds in PowerShell, whose grammar has hundreds of tokens and a
/// dozen levels of expression, so noise that recovers at every token (`${a}`
/// or `1 2 ` repeated) took half a second at the length limit while it read
/// no more text, and took no more steps, than a plain line. A line with any
/// error is unreadable already; past this many only the findings beside the
/// errors are lost. A line people write recovers a few times, if at all.
pub(super) const MAX_RECOVERIES: usize = 256;

/// How many of the reports of its progress the POSIX and PowerShell grammars
/// make (one each 100 steps of the parser) a line's parses may take without
/// the log that counts recoveries (see [`parse`]). The log has an entry for
/// each character and each step, and made the lines that read the same 30 to
/// 70 per cent slower; a line people write takes a few hundred steps, and
/// one of some kilobytes fits. Without the log nothing counts recoveries, so
/// these steps are what noise can cost before the log is kept: each step
/// recovers from an error at most a few times, and the noisiest measured,
/// PowerShell's `1 2 ` and `-a ` repeated, took about 0.4 ms for each 100,
/// so these take at most some tens of milliseconds, and the run stops at the
/// first report that says the parse is in error.
pub(super) const MAX_QUIET: usize = 32;

/// How many characters the lexers of the grammars whose recoveries are
/// counted may move over for a line before the parse is stopped and the line
/// is unreadable: [`MAX_SCANNED_BASE`], and [`MAX_SCANNED`] times the text
/// parsed for the line, as the grammar's log says (one entry for each
/// character the lexer moves over, again or for the first time). The log
/// that counts recoveries makes each character dearer to read, so these
/// grammars are held to less than what [`MAX_LEXED`] allows: their real
/// shapes move over a few times the text at most (a double-quoted `${` 400
/// deep, 160 KiB), where noise that goes back over the rest of the line at
/// every token moves over gigabytes.
pub(super) const MAX_SCANNED: usize = 4;

/// See [`MAX_SCANNED`].
pub(super) const MAX_SCANNED_BASE: usize = 512 * 1024;

/// Whether the grammar a text is parsed with has its recoveries from errors
/// counted (see [`MAX_RECOVERIES`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recovery {
    /// cmd's grammar: it has few tokens and recovers in microseconds, and
    /// what makes it slow is its lexer going back over the line, which
    /// [`MAX_LEXED`] stops. The log that counts would make every character
    /// it reads several times dearer, and its real shapes read hundreds of
    /// times their text (a chain of 400 commands), so it is not kept.
    Cheap,
    /// The POSIX and PowerShell grammars: the parse keeps the grammar's log,
    /// counts the recoveries it starts and the characters its lexer moves
    /// over, and stops past [`MAX_RECOVERIES`] or [`MAX_SCANNED`].
    Counted,
}

/// The most folders a redirect is placed from for the calls it covers to
/// functions that move the line: each is a place the redirect is judged
/// from, and a line that calls more than this many (each from another
/// folder) under one redirect is unknown, not read from them all.
pub(super) const MAX_CALL_STARTS: usize = 32;

/// The most other folders the line is kept as maybe being in (see
/// [`Locations::elsewhere`]): each is a folder a run of a file the line wrote
/// is
/// judged from, and past this many the line may be anywhere, so such a run is
/// unknown.
pub(super) const MAX_ELSEWHERE: usize = 8;

/// The longest spelling of the folder the line is in that is followed (the
/// `cd`s joined, `a/b/../c`), in bytes and in separators. Every path the rules
/// read after a `cd` is read from that folder, so its length is paid once for
/// each, and a line that went one folder down at every `cd` would pay for all
/// its `cd`s again at every path. A spelling past either is folded as a `cd`
/// folds it, each `..` after a name taken off with the name (`a/../a/..` is
/// `.`), so going down and back up costs nothing; past either still, or when
/// a `cd` may have followed a link physically (`cd -P`, `cd link/../etc`), the
/// folder is only known when it runs. 1,024 bytes is the longest path macOS
/// opens (`PATH_MAX`), and no real folder is 128 deep.
pub(super) const MAX_DIR_LEN: usize = 1024;

/// See [`MAX_DIR_LEN`].
pub(super) const MAX_DIR_PARTS: usize = 128;

/// The most functions that move the line or whose definition is redirected
/// that a line may define (a name defined again counts again, kept or
/// replaced) before the line is unknown instead of placed call by call from
/// where each function was defined: a line that defines more is not one a
/// person wrote to be read call by call, and it bounds what a call has to
/// look through.
pub(super) const MAX_MOVING_FUNCTIONS: usize = 256;

/// The most words the uses of aliases on one line take from the aliases'
/// commands, each use the words of the command it runs: as many as the
/// longest line holds. Past them, a use is not expanded and the line is
/// unreadable, so a long alias used many times is not read again for each
/// use.
pub(crate) const MAX_ALIAS_WORDS: usize = MAX_LEN / 2;

/// The most bodies kept apart for one function or alias name (see
/// [`Split::body`]): a name defined again runs the last definition, or one of
/// those before it when a later one may not have run. Each body a call may
/// run is followed for the secrets it reads and sends, so the work a line
/// can make stays bounded however often it defines one name; the ones before
/// are kept together, as one range that holds them all.
pub(super) const MAX_BODIES: usize = 4;
