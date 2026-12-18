//! Where the line was: the `PWD` it leaves, and the places a walk sets aside to put back.

use super::LocationStacks;
use crate::unit::locations::Dir;

/// What the line does to `PWD`, read from the whole line.
#[derive(Debug, Default)]
pub(crate) struct Pwd {
    /// Whether a `cd` or `pushd` of the line, anywhere in it (a loop, a
    /// function, a trap action, a subshell), ever landed on a name that may
    /// hold code: `PWD` was that name for as long as the line stayed there.
    pub(super) unplain: bool,
    /// Whether the line makes `PWD` the physical path, which resolves the
    /// links on the way: `cd -P`, `set -P`, `set -o physical`.
    pub(super) physical: bool,
    /// Whether a POSIX `cd` of the line went to a target with a name after a
    /// `..` (`link/../etc`, `../x`): bash and zsh follow it physically when
    /// the folded folder does not exist, so the `..` the line's folder holds
    /// are not folded by spelling.
    pub(super) climbed: bool,
    /// The first `PS4` or `BASH_ENV` value the line wrote with `$PWD` in it,
    /// to judge against every `cd` of the line once it is all read.
    pub(super) used: Option<String>,
}

/// Where a command moved the line to, set aside while what the shell
/// expands for it before it runs is read from where it started (see
/// [`Split::enter_start`]).
#[derive(Debug)]
pub(crate) struct Moved {
    /// The unit that moves the line, by its place in [`Output::units`].
    pub(super) mover: usize,
    /// How many `cd`s this shell had run then (see [`Split::moves_so_far`]).
    pub(super) moves: usize,
    pub(super) dir: Dir,
    pub(super) dir_code: bool,
    pub(super) elsewhere: Vec<Dir>,
    pub(super) stayed: Vec<Dir>,
    pub(super) adrift: bool,
    pub(super) last_stayed: Vec<Dir>,
}

/// Where the line was, to put back after a subshell or a nested script
/// whose `cd` must not reach the rest of the line.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub(super) dir: Dir,
    pub(super) dir_code: bool,
    pub(super) drive: Option<char>,
    pub(super) drive_guess: bool,
    pub(super) moves: usize,
    pub(super) later: usize,
    pub(super) maybe_moved: bool,
    pub(super) elsewhere: Vec<Dir>,
    pub(super) stayed: Vec<Dir>,
    pub(super) locations: LocationStacks,
}

/// Where the line is when the right side of an `||` ends the shell (see
/// [`Split::exits_after`]): the rest of the line runs only when the left side
/// did not fail.
#[derive(Debug)]
pub(crate) struct Exit {
    pub(super) dir: Dir,
    pub(super) dir_code: bool,
    pub(super) drive: Option<char>,
    pub(super) drive_guess: bool,
    pub(super) maybe_moved: bool,
    pub(super) elsewhere: Vec<Dir>,
    pub(super) stayed: Vec<Dir>,
}
