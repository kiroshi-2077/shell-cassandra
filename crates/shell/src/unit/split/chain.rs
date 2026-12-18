//! The lists of commands joined by `&&` or `||`, and what they leave for the
//! commands after them.

use crate::unit::locations::Dir;

/// A list of commands joined by `&&` or `||` being read, from
/// [`Split::list_start`] to [`Split::list_end`].
#[derive(Debug)]
pub(crate) struct List {
    /// How many `cd`s this shell had run when the list began.
    pub(super) moves: usize,
    /// Every folder the line may have been in when the list began.
    pub(super) places: Vec<Dir>,
    /// The chain of the list this one is in, given back when this one ends;
    /// `None` when this list is the left side of the one being read, whose
    /// chain it is part of.
    pub(super) outer: Option<Chain>,
}

/// The right side of `&&` or `||` in a list, from [`Split::link_start`] to
/// [`Split::link_end`].
#[derive(Debug)]
pub(crate) struct Link {
    /// How many `cd`s this shell had run when it began.
    pub(super) moves: usize,
    /// Every folder the line may have been in when it began.
    pub(super) places: Vec<Dir>,
    /// Whether the left side ends with a plain `cd` that may have failed
    /// (see [`Locations::stayed`]): when this side does not run, that `cd`
    /// failed, and the line is where it stayed, not where it went.
    pub(super) after_cd: bool,
}

/// What a list of commands joined by `&&` or `||` (its left sides that are
/// lists themselves included) leaves for the commands after it.
#[derive(Debug, Default)]
pub(crate) struct Chain {
    /// The folders the list may have stopped in: where the line was before
    /// each right side that moved it, which may not have run, and where the
    /// list began. A command later in the list runs only when the ones
    /// before it let it, so only a command after the list may be in one of
    /// them, until an `||` (see [`Self::or`]).
    pub(super) stops: Vec<Dir>,
    /// The same for a plain `cd` that may have failed (see
    /// [`Locations::stayed`]): the folders the line stayed in, kept from the
    /// right side of the `&&` after it, which runs only when it ran.
    pub(super) stayed: Vec<Dir>,
    /// Whether the list has an `||`: a command after one runs when a side
    /// before it failed, or when the left of the `||` ran without the ones
    /// between, so from then on each folder the list may have stopped in is
    /// one the rest of it may run in too.
    pub(super) or: bool,
}

/// The list of commands joined by `&&` or `||` being read.
#[derive(Debug, Default)]
pub(crate) struct Lists {
    /// The list of commands joined by `&&` or `||` being read (see
    /// [`Chain`]).
    pub(in crate::unit) chain: Chain,
    /// Whether the next list read is the left side of the one being read
    /// (`a && b && c` is `(a && b) && c`), and so part of its chain.
    pub(in crate::unit) joins: bool,
}
