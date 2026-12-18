// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the walk keeps of a loop, a function body or an action that runs later,
//! to read again from another folder.

use std::ops::Range;

use crate::unit::locations::Dir;
use crate::unit::variables::RubyValue;

/// Where the walk was when an action that runs later began.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Began {
    pub(super) units: usize,
    pub(super) writes: usize,
    pub(super) reads: usize,
    pub(super) moved: usize,
    pub(super) location_steps: usize,
    /// How many values of [`ProgramEnv::argument_variables`] there were.
    pub(super) variables: usize,
}

impl Began {
    /// How many `cd`s the walk had read in all.
    pub(crate) fn moved(&self) -> usize {
        self.moved
    }
}

/// Where the walk was when a loop or a function body began: how much of
/// the line it had read, how many `cd`s this shell had run, and the walk
/// had read, and every folder the line may have been in.
#[derive(Debug)]
pub(crate) struct BodyStart {
    pub(super) units: usize,
    pub(super) writes: usize,
    pub(super) reads: usize,
    pub(super) moves: usize,
    pub(super) moved: usize,
    /// Where the body's own redirects end and the ones written on a
    /// function's definition begin, once the walk is there.
    pub(super) redirects: Option<(usize, usize)>,
    /// Where the walk had the line, then each other folder it may have
    /// been in ([`Locations::elsewhere`], [`Locations::stayed`]).
    pub(super) places: Vec<Dir>,
    pub(super) adrift: bool,
    /// [`Cds::relative`] then.
    pub(super) relative_moves: usize,
    /// How many values of [`ProgramEnv::argument_variables`] there were.
    pub(super) variables: usize,
}

/// What the walk added while it read a loop or a function body that may
/// run again from another folder: its units and its redirects' writes and
/// reads, and the folders the walk knows it may run again from (see
/// [`Unit::rerun`]).
#[derive(Debug)]
pub(crate) struct Body {
    pub(super) units: Range<usize>,
    pub(super) writes: Range<usize>,
    pub(super) reads: Range<usize>,
    pub(super) from: Vec<Dir>,
    /// Whether it may also run again from a folder only known when it runs.
    pub(super) again: bool,
}

/// A function body read (see [`Split::end_body`]): how many `cd`s the walk
/// had read when it began, and the function's name as a call names it.
#[derive(Debug)]
pub(crate) struct FunctionRun {
    pub(super) body: Body,
    pub(super) moved: usize,
    pub(super) name: String,
}

/// An action that runs later, in this shell, from wherever the line has
/// moved to by then (a `trap`'s script, a PowerShell event's block): the
/// units and writes it added, and how many `cd`s the line had read when it
/// ended.
#[derive(Debug)]
pub(crate) struct Later {
    pub(super) units: Range<usize>,
    pub(super) writes: Range<usize>,
    pub(super) reads: Range<usize>,
    /// The `cd`s this shell had run, and all the `cd`s read, when it ended.
    pub(super) moves: usize,
    pub(super) moved: usize,
    /// Whether a subshell copies it (`ERR`, `DEBUG`, `RETURN`): then it also
    /// runs from where a subshell moved to, so any `cd` counts.
    pub(super) inherited: bool,
    /// The values the variables Ruby loads code through were given in the
    /// action, and how many values the line had when it ended: the action
    /// runs after the ones the line gives later, and a `DEBUG` trap's runs
    /// before each command.
    pub(super) own: Vec<RubyValue>,
    pub(super) after: usize,
}

impl Later {
    /// Whether a `cd` has come since, given how many the shell has run and
    /// how many the walk has read.
    pub(super) fn moved_since(&self, moves: usize, moved: usize) -> bool {
        if self.inherited {
            self.moved != moved
        } else {
            self.moves != moves
        }
    }
}

/// The loops, function bodies and actions that run later that the walk has
/// read, and what each added.
#[derive(Debug, Default)]
pub(crate) struct Bodies {
    /// A function or loop produced units that may need a second reading.
    pub(in crate::unit) has_units: bool,
    pub(in crate::unit) write_in_body: Vec<usize>,
    pub(in crate::unit) read_in_body: Vec<usize>,
    /// For each loop and function body the walk is reading, where it began
    /// (see [`Split::end_body`]).
    pub(in crate::unit) began: Vec<BodyStart>,
    /// Each function body read: once the line is read, a body a `cd` came
    /// after runs from a folder only known when it runs, and from where each
    /// call is made (see [`Split::settle_bodies`]).
    pub(in crate::unit) function_runs: Vec<FunctionRun>,
    /// The loops and function bodies that may run again from a folder only
    /// known when it runs (see [`Split::settle_bodies`]).
    pub(in crate::unit) reruns: Vec<Body>,
    /// The actions that run later in this shell (a `trap`'s script).
    pub(in crate::unit) later: Vec<Later>,
    /// Whether the line has an action that runs later (see [`Bodies::later`]),
    /// kept once those are settled.
    pub(in crate::unit) ever_later: bool,
    /// The values of the variables Ruby loads code through that each loop
    /// body gave, with the units of the body (see [`Split::settle_later`]).
    pub(in crate::unit) loop_values: Vec<(Range<usize>, Vec<RubyValue>)>,
}
