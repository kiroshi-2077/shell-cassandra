// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Work budgets, length and depth limits, and call arguments.

use std::cell::{Cell, RefCell};
use std::fmt;

use crate::scan::Scanned;

/// One value the code hands to a call, as far as the reader knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// Its value is in the text: `'target'`, `'~/x'`.
    Known(String),
    /// Only known when the code runs (a name nothing sets, a call's result):
    /// its source text.
    Unknown(String),
    /// A path that starts as the code says and ends in something only known
    /// when it runs: somewhere in a folder (`'/home/me/.ssh/id_' + name` is a
    /// file in `/home/me/.ssh/`). Not a value, but the folder is known, and a
    /// caller judges a read of the path by it.
    Below {
        /// The folder, as the code spells it, with its closing `/`.
        folder: String,
        /// The value as written.
        source: String,
    },
}

impl Arg {
    /// The value, when the code gives it whole.
    #[must_use]
    pub fn known(&self) -> Option<&str> {
        match self {
            Self::Known(text) => Some(text),
            Self::Unknown(_) | Self::Below { .. } => None,
        }
    }

    /// The value, or the source text of what is only known when the code runs.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Known(text) | Self::Unknown(text) | Self::Below { source: text, .. } => text,
        }
    }
}

/// How deep code may run code (`exec("…")` inside `exec("…")`) before the
/// reader stops following it.
pub const MAX_DEPTH: usize = 8;

/// How deep a parse tree is walked before the code is too nested to read:
/// walking deeper would risk overflowing the stack. Code whose brackets
/// (and Python's format strings, JavaScript's templates and JSX)
/// nest deeper than this is not read at all, before it is parsed: the
/// parser goes back through its stack, as deep as what is left open, by
/// recursion, and within this depth a reading needs less than half a
/// mebibyte of stack. Real code nests 36 deep at most.
pub const MAX_TREE_DEPTH: usize = 400;

/// The longest code the reader reads, 64 KiB: longer code is not read, before
/// it is scanned or parsed. It is a limit set by measurement, as 3 KiB was in
/// 0.2.0, and held to the same bar: the grammars read some code in time and
/// memory that grow faster than the code, and the scan and the budget below
/// hold every such shape found, as do the bounds on what a reading keeps (the
/// names it has worked out, `NAMES_KEPT`, the argument lists of a call,
/// `MAX_LISTED`, and the lists of all the calls, `LISTED_BYTES`) and the bytes
/// of each name it works out (`WALK_NAME_BYTES`), so that at this length every
/// shape measured costs at most a quarter of a second and a quarter of a
/// gibibyte, and fits a thread of 1 MiB, whatever the scan before a parse
/// makes of it. The limit was 16 KiB while a name set to a long value and read
/// through a few hundred member chains took 938 ms (Python) and 1.5 s
/// (JavaScript) at 64 KiB (camiloazula/milo-guards#402). The shell guard's
/// own limit on a line is the same (64 KiB), so a line holds inline code of
/// any length the reader reads, less the words around it.
pub const MAX_LEN: usize = 64 * 1024;

/// The longest code the budget's counts were measured to, 64 KiB, the
/// reader's limit before 0.3.9 lowered it and again now: the reader's own
/// tests of the budget read code to it, so the budget stays held at every
/// length it was measured at, which the reader's limit may not fall below.
pub(crate) const MEASURED_LEN: usize = 64 * 1024;

/// The budget was measured to [`MEASURED_LEN`] and its tests read code to
/// it: a limit below it would leave those tests reading code the reader
/// refuses whole.
const _: () = assert!(MAX_LEN >= MEASURED_LEN);

/// The reports of its progress tree-sitter makes (one each 100 steps of its
/// parser) that the parses of a [`Budget`] may make in all: one for each
/// this many bytes it is made for. A count, never a clock, so the answer is
/// the same on every machine.
///
/// Each question asked of the same code is answered from one parse (see
/// [`super::KEPT`]), but the code `exec` and `eval` run inside it is parsed again,
/// and a line may hold many pieces of code, so this allows some three parses
/// of the densest real code: valid code written to be dense (`x=(a,a,…)`)
/// takes a report for 13 bytes. It is the backstop for a parse that moves
/// on at a cost the counts below do not see, and what bounds a line of many
/// pieces that each meet an error, each stopped where the parser starts to
/// recover from it.
pub(crate) const REPORT_BYTES: usize = 6;

/// The reports any [`Budget`] may make beside [`REPORT_BYTES`] for each
/// byte: enough for short code that meets an error to make the report with
/// the log that sees it.
pub(crate) const REPORT_BASE: usize = 64;

/// The bytes the lexers may be handed for the parses of a [`Budget`], for
/// each byte it is made for, beside [`HANDED_BASE`]; 256 bytes at a time
/// ([`PIECE`]), so what a lexer reads again is counted to within a piece.
/// A byte handed while the log is kept counts as [`LOGGED_WEIGHT`] bytes.
/// Past it the text ends where the lexer is, and the parse is stopped. A
/// lexer can go back over the same text: tree-sitter-python's scanner reads
/// the rest of a run of comment lines in a block again at each line of it,
/// so a run of `n` lines is handed some `4·n²` bytes.
pub(crate) const HANDED_BYTES: usize = 64;

/// The bytes the lexers may be handed for any [`Budget`], beside
/// [`HANDED_BYTES`] for each byte: little enough that a lexer that goes over
/// the same text again is handed it all in about 0.13 s (0.2 s with the walk
/// and the rest of a reading).
pub(crate) const HANDED_BASE: usize = 16 * 1024 * 1024;

/// How many bytes each byte handed to a lexer while the log is kept counts
/// for (see [`HANDED_BYTES`]): the log writes an entry for each character a
/// lexer moves over, which costs some eight times the move itself.
pub(crate) const LOGGED_WEIGHT: usize = 12;

/// The most bytes a grammar is handed at once (more only to end where a
/// character does).
pub(crate) const PIECE: usize = 256;

/// How many drops and merges of the versions of a parse (its log's
/// `condense`) the parses of a [`Budget`] may make beside the code they move
/// through: each counts one, each byte the lexers move on to takes back this
/// many thousandths of one, and past [`TANGLE_BASE`] the parse is stopped (a
/// bound on the drops and merges of every stretch of the code, of this many
/// for each KB and the base). Where the grammar reads the code two ways at
/// once and the two never part, at an error, or the end of the code, each
/// way through the versions it merged is built as a tree of its own, in one
/// step of the parser, which no report sees, in time and memory that grow
/// with the square of the code. Real code reads two ways often (an object that
/// may be a pattern, a parenthesis that may be an arrow's parameters,
/// starred names that may be a target), so this is a loose bound: code
/// generated for exact arithmetic, minified, drops and merges versions 140
/// times for each KB, and comes to 175 past this rate. The costly Python
/// found is refused before it is parsed (`scan::python`), and the costly
/// JavaScript held by the choices it makes ([`MAX_SELECTED`]) or refused
/// before it is parsed (`scan::javascript`).
pub(crate) const TANGLE_RATE: usize = 256;

/// See [`TANGLE_RATE`]: real code comes to at most 175 (JavaScript; Python
/// at most 31).
pub(crate) const TANGLE_BASE: usize = 384;

/// How many times one parse may choose between the trees of two ways a
/// step went back through, as its log says (`select_…`), before the parse
/// is stopped; and [`SELECTED_IN_ALL`] for a [`Budget`]. A reduce that goes
/// back through versions merged before builds a tree for each way through
/// them and keeps one: the work of each step grows with the ways, which no
/// count of steps sees (in steps that each cost more than the last). Real
/// code chooses so at most 44 times in a file
/// (most never); Python that calls a function with a starred argument at
/// the start of a statement (`print(*a)`) more than some 500 times, after a
/// kilobyte or two of other code, is stopped by it.
pub(crate) const MAX_SELECTED: usize = 512;

/// See [`MAX_SELECTED`].
pub(crate) const SELECTED_IN_ALL: usize = 2 * MAX_SELECTED;

/// How many reports of its progress one parse may make before it keeps the
/// log, which makes a parse some four times slower: a parse is first run
/// without it, for as many reports as this, and stops at the first report
/// that says it is in error; code it reads to its end in them is read at the
/// grammar's own speed. Any other is read again from its start with the log,
/// which sees an error the moment the parser starts to recover from it, and
/// two ways of reading the code that never part. Without the log these
/// reports are what such code can cost: some milliseconds.
pub(crate) const MAX_QUIET: usize = 32;

/// How many reports the parses of a [`Budget`] may make without the log in
/// all (see [`MAX_QUIET`]): past them each parse keeps the log from its
/// start. Code read in many pieces, each short enough to be read to its end
/// without the log, would otherwise cost what no count sees once for each
/// piece, and a line holds a hundred of them.
pub(crate) const QUIET_IN_ALL: usize = 2 * MAX_QUIET;

/// The units of the reader's own work, walking the tree and naming what
/// it finds, its readings within a [`Budget`] may spend, for each byte it
/// is made for, beside [`WALK_BASE`]: one for each node a walk visits and
/// each name worked out. Past it the reading stops where it is and the
/// code is not read. A backstop: the names worked out are kept, and code
/// found too deep to read is worked out no further, so a name worked out
/// again from each of thousands of calls in a chain (`x()()()…`, which cost
/// 1.6 s at the length limit and, with arguments, 0.7 s with the names not
/// kept) takes some ten units for each byte; real code takes at most six.
/// The bytes of the names worked out count too (see [`WALK_NAME_BYTES`]).
pub(crate) const WALK_BYTES: usize = 16;

/// The bytes of a name worked out that count as one unit of the reader's own
/// work (see [`WALK_BYTES`]): a name is as long as the value the code sets a
/// name to, which may be most of the code, and each link of a member chain on
/// it is that name copied once more, so the units a name costs are in its
/// bytes and not only in the one for working it out; a name given again from
/// those kept is a copy the kept bytes already bound. A count, never a clock.
/// At 64 KiB it lets about 40 MB of names be worked out, some 0.1 s.
pub(crate) const WALK_NAME_BYTES: usize = 256;

/// See [`WALK_BYTES`].
pub(crate) const WALK_BASE: usize = 64 * 1024;

/// The bytes of argument lists the readings within a [`Budget`] may build for
/// the calls that start a program, for each byte it is made for, beside
/// [`LISTED_BASE`]: the lists of each call, as they end, with every word of
/// the call in each, each word counting its bytes or [`LISTED_WORD`], the
/// more. A call is bounded alone (`MAX_LISTED`, `MAX_LISTED_BYTES`), but many
/// calls that each hold names of two long strings among their words each
/// build the most, and the shell guard judges every list: 4,900 lists of
/// 15 KB were 76 MB and 0.33 s at the length limit, and the same with names
/// of two short strings among sixty words 0.3 s. What is left of it bounds the
/// lists a call forks into; once it is spent a call is one list, and each
/// word of several choices, and each word longer than `LONG_WORD`, is a word
/// only known when the code runs. The reading is never stopped for it: every
/// act after such a call is read as it was, a later `rm -rf ~` too, so no act
/// is lost, only the lists of the later calls are fewer. Real code writes few
/// words, short: a call of a few hundred bytes, a hundred times in a file of
/// 16 KiB, takes a few tens of KB.
pub(crate) const LISTED_BYTES: usize = 16;

/// The bytes a word of a list counts at least (see [`LISTED_BYTES`]): what
/// a list costs to build and to judge is in its words as much as in their
/// bytes.
pub(crate) const LISTED_WORD: usize = 8;

/// See [`LISTED_BYTES`]: what any code may build whatever its length, as
/// much as one call may hold in its lists (`MAX_LISTED_BYTES`, with
/// [`LISTED_WORD`] for the words shorter than it, which `MAX_LISTED` holds
/// to as much again), so a call alone is built whole. A call may spend more
/// than this: its lists are bounded by what is left (and by `MAX_LISTED_BYTES`),
/// and a word it replaces by one only known when the code runs spends the
/// bytes of its shortened text (60 characters and an ellipsis, up to 243
/// bytes), whose count the names' expansions (`MAX_EXPANDED`) bound.
pub(crate) const LISTED_BASE: usize = 256 * 1024;

/// The bytes the dotted names a reader has worked out may take together
/// while it keeps them for the next time they are asked (each with
/// [`NAME_ENTRY`] bytes for its entry): 32 MiB, four times what a member chain
/// of the most the walk reads (400 levels, a hundred bytes at each) takes to
/// keep the name of each of its links, and far above what the names of real
/// code take. A name is the one the code binds a name to,
/// which may be as long as the code (`x = aaaa…`), and is given back to each
/// read of the name: kept for each of thousands of reads, it would take the
/// square of the code's length (546 MB at the length limit). Past it a name
/// is worked out again where it is asked, which the work counted by
/// [`WALK_BYTES`] bounds.
pub(crate) const NAMES_KEPT: usize = 32 * 1024 * 1024;

/// What an entry of the names a reader keeps takes beside the name.
pub(crate) const NAME_ENTRY: usize = 48;

/// What the readings within a [`Budget`] have done so far, against what
/// they may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Spent {
    /// The reports of its progress the parser made.
    pub(crate) reports: usize,
    /// The reports the parses made without the log.
    pub(crate) quiet: usize,
    /// The drops and merges of versions left over the code moved through
    /// (see [`TANGLE_RATE`]), in thousandths, and the most they came to, in
    /// whole drops.
    pub(crate) level: usize,
    pub(crate) tangled: usize,
    /// The choices between the trees of two ways (see [`MAX_SELECTED`]).
    pub(crate) selected: usize,
    /// The bytes the lexers were handed, each handed with the log on
    /// counted [`LOGGED_WEIGHT`] times.
    pub(crate) handed: usize,
    /// The units of the reader's own work.
    pub(crate) walked: usize,
    /// The bytes of argument lists built for the calls that start a program
    /// (see [`LISTED_BYTES`]): what was spent, which may be more than the
    /// budget allows by the lists of one call, and of one call for each
    /// reading a shell line shares the budget with.
    pub(crate) listed: usize,
    /// The most bytes of names (with their entries) a reader held at once
    /// (see [`NAMES_KEPT`]).
    pub(crate) names: usize,
    /// The parses that met an error, and were stopped there.
    pub(crate) errors: usize,
    /// The most a scan of the code before its parse found its openers
    /// nested, and its marks of a costly shape (see [`Scanned`]).
    pub(crate) depth: usize,
    pub(crate) marks: usize,
    /// Whether a reading went past a limit and was stopped: every reading
    /// after it within the same budget is stopped before it starts.
    pub(crate) stopped: bool,
}

/// What a [`Budget`] keeps of a parse (see [`super::KEPT`]): the tree, or that the
/// parse met an error.
pub(super) struct Kept {
    pub(super) language: tree_sitter::Language,
    pub(super) code: Box<str>,
    pub(super) tree: Option<tree_sitter::Tree>,
}

/// The work the reader may do for code, or for a line that holds code: one
/// budget for every reading a caller makes of it, so that reading the same
/// code again, or the code inside it, draws from the same work and does not
/// multiply it.
///
/// [`crate::read`] and the reader's other functions make one for the code
/// they are given. A caller that asks several questions of a piece of code
/// (`read`, then `understand`), reads several pieces of one line, or the
/// code inside code, makes one for the whole ([`Budget::new`] with its
/// length) and asks each question through it ([`Budget::read`] and the
/// others): the budget keeps the last few trees its parses built, so a
/// question asked again of the same code is answered from its tree, with no
/// parse, where the functions parse it again each time. The work is counted
/// as the grammars go and never by a clock, so the answer is the same on
/// every machine: past it a reading is stopped and the code is not read
/// ([`crate::Act::Unread`], not understood, not taken to parse). Every
/// subsequent reading within the same budget is also stopped.
///
/// A budget is [`Send`], and not [`Sync`]: one thread asks its questions at
/// a time. Its [`Debug`] shows what it has spent, never the code it keeps.
pub struct Budget {
    pub(super) reports: usize,
    pub(super) handed: usize,
    walk: usize,
    listed: usize,
    pub(super) spent: Cell<Spent>,
    pub(super) kept: RefCell<Vec<Kept>>,
}

impl fmt::Debug for Budget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Budget")
            .field("spent", &self.spent.get())
            .field("kept", &self.kept.borrow().len())
            .finish_non_exhaustive()
    }
}

impl Budget {
    /// The work the reader may do for code, or a line, of `len` bytes: the
    /// length of the code, or of the line that holds the code asked about.
    /// A length past [`MAX_LEN`], the longest code the reader reads, is
    /// taken as [`MAX_LEN`] (so `Budget::new(usize::MAX)` is the most any
    /// budget allows).
    #[must_use]
    pub fn new(len: usize) -> Self {
        let len = len.min(MAX_LEN);
        Self {
            reports: len / REPORT_BYTES + REPORT_BASE,
            handed: len * HANDED_BYTES + HANDED_BASE,
            walk: len * WALK_BYTES + WALK_BASE,
            listed: len * LISTED_BYTES + LISTED_BASE,
            spent: Cell::default(),
            kept: RefCell::default(),
        }
    }

    /// Whether a reading within it was stopped: every reading after it is
    /// stopped before it starts.
    #[must_use]
    pub fn is_spent(&self) -> bool {
        self.spent.get().stopped
    }

    /// What the readings have done so far.
    #[cfg(feature = "__testing")]
    pub(crate) fn spent(&self) -> Spent {
        self.spent.get()
    }

    fn update_spent<T>(&self, update: impl FnOnce(&mut Spent) -> T) -> T {
        let mut spent = self.spent.get();
        let out = update(&mut spent);
        self.spent.set(spent);
        out
    }

    /// Note a parse that met an error without being run (see
    /// `scan::python`).
    pub(crate) fn met_error(&self) {
        self.update_spent(|spent| spent.errors = spent.errors.saturating_add(1));
    }

    /// Stop the readings within it: the code is not read, and no reading
    /// after it starts.
    pub(crate) fn stop(&self) {
        self.update_spent(|spent| spent.stopped = true);
    }

    /// Note the bytes of names a reader holds.
    pub(crate) fn names_held(&self, bytes: usize) {
        self.update_spent(|spent| spent.names = spent.names.max(bytes));
    }

    /// Note what a scan of code before its parse found.
    pub(super) fn scanned(&self, scanned: Scanned) {
        self.update_spent(|spent| {
            spent.depth = spent.depth.max(scanned.depth);
            spent.marks = spent.marks.max(scanned.marks);
        });
    }

    /// Spend `units` of the reader's own work: `false`, and the budget
    /// spent, when that is more than it may do.
    ///
    /// A parse stopped within the budget stops every later parse, not the
    /// walk of what was parsed, so the acts beside a piece of code inside
    /// the code that is not read are still found.
    pub(crate) fn walk(&self, units: usize) -> bool {
        self.update_spent(|spent| {
            spent.walked = spent.walked.saturating_add(units);
            let within = spent.walked <= self.walk;
            spent.stopped |= !within;
            within
        })
    }

    /// Spend the units a name of `bytes` costs, worked out (see
    /// [`WALK_NAME_BYTES`]): `false`, and the budget spent, when that is more
    /// than it may do.
    pub(crate) fn walk_name(&self, bytes: usize) -> bool {
        bytes < WALK_NAME_BYTES || self.walk(bytes / WALK_NAME_BYTES)
    }

    /// Spend `bytes` of argument lists built for a call that starts a
    /// program. Never stops the reading: what is left (see
    /// [`Self::listed_left`]) bounds the lists the calls after it fork into.
    pub(crate) fn list(&self, bytes: usize) {
        self.update_spent(|spent| spent.listed = spent.listed.saturating_add(bytes));
    }

    /// The bytes of argument lists the calls after this one may still build
    /// (see [`LISTED_BYTES`]).
    pub(crate) fn listed_left(&self) -> usize {
        self.listed.saturating_sub(self.spent.get().listed)
    }
}
