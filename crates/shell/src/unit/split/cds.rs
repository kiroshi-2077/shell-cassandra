//! The `cd`s the walk has read, and where each is among the units.

use std::collections::{HashMap, HashSet};

use crate::unit::locations::Dir;
use crate::unit::split::Moved;

/// The `cd`s the walk has read, and where each is among the units.
#[derive(Debug, Default)]
pub(crate) struct Cds {
    /// How many `cd`s this shell has run so far: a later one means an action
    /// that runs later may run from somewhere else. A subshell or a script
    /// in a process of its own gives the count back as it was, as it does
    /// the directory.
    pub(in crate::unit) in_shell: usize,
    /// How many `cd`s the walk has read in all, in a subshell or not, which
    /// nothing gives back: how an action that runs later tells it holds one.
    pub(in crate::unit) all: usize,
    /// For each of those `cd`s, in order, where it is among the units: the
    /// `cd`'s own unit, or the first unit read after it, or, in a loop, where
    /// the outermost loop or body around it begins, since what the loop runs
    /// before it runs again after it (see [`Self::uncalled_since`]).
    pub(in crate::unit) unit_places: Vec<usize>,
    /// How many of them go to a folder that is not a whole path the line
    /// writes out (`cd sub`, `cd ..`, `cd -`, `cd "$d"`, a folder a location
    /// stack gives back): one that goes to where it starts from. A loop
    /// whose `cd`s all go to a whole path (`cd /srv/app`) starts each pass
    /// in a folder its first pass may end in (see [`Split::end_body`]).
    pub(in crate::unit) relative: usize,
    /// The units that move the line from a folder that is not certain (see
    /// [`Locations::maybe_moved`]; a loop or a function body runs again from
    /// where
    /// its last `cd` went), by their place in `units`.
    pub(in crate::unit) unsure_starts: HashSet<usize>,
    /// The units that move the line from a folder that may hold code (see
    /// [`Locations::dir_code`]), by their place in `units`: what the shell
    /// expands
    /// for one before it runs is read from there (see [`Self::enter_start`]).
    pub(in crate::unit) code_starts: HashSet<usize>,
    /// For each [`Self::enter_start`] not yet put back, where the command it
    /// read from moved the line to; `None` for one that does not move it.
    pub(in crate::unit) entered_starts: Vec<Option<Moved>>,
    /// For each range of units [`Self::starts_in`] has read, the index of the
    /// unit in it that moves the line, if one does: a command with many
    /// redirects asks for its range once for each, and the answers must not
    /// read the command's units again, whatever runs in between.
    pub(in crate::unit) starts_cache: HashMap<(usize, usize), Option<usize>>,
    /// The same for the folders of the functions a range of units calls that
    /// move the line (see [`Self::function_starts`]).
    pub(in crate::unit) called_cache: HashMap<(usize, usize), Vec<Dir>>,
}

impl Cds {
    /// Count one more `cd`, run by this shell and read by the walk.
    pub(crate) fn count(&mut self) {
        self.in_shell += 1;
        self.all += 1;
    }
}
