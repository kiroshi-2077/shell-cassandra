//! What the walk sets aside of zsh's `repeat` bodies.

/// The `repeat` bodies, `do` lists and waits a script read in the middle
/// of them sets aside (see [`Split::take_repeats`]).
pub(crate) struct Repeats {
    pub(super) repeating: Vec<Repeating>,
    pub(super) dos: usize,
    pub(super) waits: Vec<(usize, usize)>,
}

/// A zsh `repeat` whose body the walk is reading as a loop's (see
/// [`Split::begin_repeat`]): how many groups and `do` lists were open
/// before it, which it closes when they are all that is open again, where
/// its start is among [`Bodies::began`], whether it may close (the
/// command that starts it has been read, and a short body has left its
/// chain), and whether it is short: `repeat N` and a command, which repeats
/// the chain of `&&`, `||` and `|` that command starts, not a group or a
/// list after `do`.
#[derive(Debug)]
pub(crate) struct Repeating {
    pub(super) groups: usize,
    pub(super) dos: usize,
    pub(super) body: usize,
    pub(super) read: bool,
    pub(super) short: bool,
}

/// What the walk keeps of zsh's `repeat` bodies and the groups and lists the
/// grammar did not see.
#[derive(Debug, Default)]
pub(crate) struct ZshRepeat {
    /// How many groups a word that starts a command of its own opened that
    /// the grammar did not see (`coproc { ls; }`, `coproc NAME { { ls; }; }`,
    /// `time { ls; }`, `! { ls; }`, zsh's `repeat 3 { ls; }`): it has no
    /// `coproc` or `repeat`, and reads no group after `time` or `!`, so it
    /// reads each `{` as a word and each `}` that closes one as a command of
    /// its own. The walk takes such a `}` off as it closes one, and runs
    /// nothing for it.
    pub(crate) open_groups: usize,
    /// How many lists a zsh `repeat N do` opened that the grammar did not
    /// see: it reads `do` as a word and the `done` that closes the list as
    /// a command of its own, which the walk takes off as it closes one, and
    /// runs nothing for.
    pub(crate) open_dos: usize,
    /// Each zsh `repeat` whose body the walk is reading (see
    /// [`Split::begin_repeat`]).
    pub(in crate::unit) repeating: Vec<Repeating>,
    /// The short `repeat` bodies that end with the chain of `&&`, `||` and
    /// `|` their last command is in, or with a statement the walk reads as
    /// a body: the node id of that chain or statement, and where the body
    /// is among `repeating` (see [`Split::left`]).
    pub(in crate::unit) waits: Vec<(usize, usize)>,
    /// Set by a zsh `repeat N` whose count ends its command (`repeat 3;
    /// do …; done`, `repeat 3` and a group on the line after it): the walk
    /// reads the statement after it as its body.
    pub(crate) bare_count: bool,
    /// Set when the walk reads a statement that starts with `do` as the
    /// list of a `repeat N` before it (`repeat 3; do …; done`): that `do`
    /// runs the command after it.
    pub(crate) do_next: bool,
}

/// What the body of a zsh `repeat` is, as the command after its count starts it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepeatBody {
    /// A group (`repeat 3 { … }`), which is also what `repeat 3` alone opens
    /// when a group follows it.
    Group,
    /// A list after `do` (`repeat 3 do …; done`).
    Do,
    /// The command after the count and the chain of `&&`, `||` and `|` it
    /// starts, which opens neither (`repeat 3 rm -rf build && cd /`).
    Short,
}
