// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Where the line is: the folder the `cd`s read so far moved it to, and the
//! others it may be in.

use crate::unit::locations::Dir;
use crate::unit::split::{Place, Pwd};
use crate::Shell;

/// Where the line is: the folder the `cd`s read so far moved it to, and the
/// others it may be in.
#[derive(Debug, Default)]
pub(crate) struct Locations {
    /// Where the `cd`s read so far moved to.
    pub(in crate::unit) dir: Dir,
    /// Whether `dir` is a place the line moved to that may hold code (see
    /// [`holds_code`]) or is only known when it runs, kept as the `cd`s are
    /// read so the folder's whole name is not read again after each one.
    pub(in crate::unit) dir_holds_code: bool,
    /// Whether a `cd` read so far may not have moved the line: it sits in a
    /// branch, a loop, a function body, a pipeline stage or the background,
    /// or is the left side of `||`. Where the next `cd` starts is then not
    /// certain.
    pub(in crate::unit) maybe_moved: bool,
    /// Whether the folders a plain `cd` that failed may have left the line
    /// in were once more than [`MAX_ELSEWHERE`]: from then on a later
    /// command's paths are also judged from a folder only known when it
    /// runs (see [`Unit::others`]), which stands for every folder such a
    /// `cd` may leave the line in, so none is kept (see [`Self::set_stayed`]).
    pub(in crate::unit) adrift: bool,
    /// The other folders the line may be in now, besides [`Locations::dir`]:
    /// where it was before each `cd` that may not have run (in a branch,
    /// after `&&` or `||` or on the left of `||`, in a loop or a function
    /// body, in a pipeline stage or behind a wrapper, but not in an `if
    /// true` body), each moved on by every `cd` read since (a list of `&&`
    /// keeps the folders it may have stopped in until it ends, see
    /// [`Chain::stops`]). A later command's paths and redirects are judged
    /// from each of them as well (see [`Unit::others`]), and a run of a file
    /// the line wrote from each (see [`Unit::elsewhere`]): a file written
    /// before such a `cd` and run after it may be the one the line runs. At
    /// most [`MAX_ELSEWHERE`]; past that, one folder only known when it
    /// runs.
    pub(in crate::unit) elsewhere: Vec<Dir>,
    /// The folders the line is still in when a plain `cd` failed: one that
    /// is not in a branch, a loop, a function body, a pipeline stage or
    /// behind a wrapper (those are [`Locations::elsewhere`]'s). A `cd` to a
    /// folder that is not there prints an error and the shell (POSIX, cmd,
    /// PowerShell) runs the next command where it was, so a later command's
    /// paths and redirects are judged from each of these as well (see
    /// [`Unit::others`]), and a file written before it and run after it may
    /// be the one the line runs (see [`Unit::stayed`]). Each is moved on by
    /// every `cd` read since; a command on the right side of `&&` after the
    /// `cd` runs only when it ran, so the list keeps them until it ends (see
    /// [`Chain::stayed`]). A `cd` that only steps up (`cd ..`) goes back
    /// through a folder the line came through and is taken as run. At most
    /// [`MAX_ELSEWHERE`] are kept. Beyond that the line is [`Locations::adrift`].
    pub(in crate::unit) stayed: Vec<Dir>,
    /// The folders the last unit added to [`Locations::stayed`], when it is a
    /// plain `cd`: the right side of `&&` after it runs only when it ran.
    pub(in crate::unit) last_cd_stayed: Vec<Dir>,
    /// The shell of the last unit the walk added, whose spelling of a folder
    /// [`Self::distinct`] folds; `None` before the first.
    pub(in crate::unit) last_unit_shell: Option<Shell>,
    /// What the line does to `PWD` (see [`Pwd`]).
    pub(in crate::unit) pwd: Pwd,
    /// Every folder the line may be in when it ends (see
    /// [`Split::note_end`]): where zsh runs a `TRAPEXIT` function.
    pub(in crate::unit) at_end: Vec<Dir>,
    /// Where the line was before each folder a wrapper started its program
    /// in (see [`Self::start_in`]), to put it back once that program is
    /// read.
    pub(in crate::unit) wrapped_from: Vec<Place>,
}
