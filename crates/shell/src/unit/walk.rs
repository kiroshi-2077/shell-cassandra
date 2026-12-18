// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the walk of a line keeps as it goes: the flags it latches, where a unit
//! opens from, and what a redirect, an opening or a function definition holds.

use super::locations::Dir;

/// One of the two options in [`Hidden`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum Flag {
    Bash,
    Zsh,
}

/// The two options that let a wildcard match a leading dot: bash's (`shopt
/// -s dotglob`, `GLOBIGNORE`) and zsh's (`setopt globdots`). Each has its own
/// off switch, which is an error in the other shell and so clears only its
/// own; hidden names match when either is on.
///
/// zsh's `extendedglob` (see [`crate::extended`]) is kept with them: it
/// does not make a wildcard match a leading dot, but reaches as far and is
/// given back the same way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Hidden {
    pub(super) bash: bool,
    pub(super) zsh: bool,
    pub(super) extended: bool,
}

impl Hidden {
    pub(super) const ON: Self = Self {
        bash: true,
        zsh: true,
        extended: false,
    };

    pub(super) fn any(self) -> bool {
        self.bash || self.zsh
    }

    /// Either shell's flag on in `self` or `other`.
    pub(crate) fn or(self, other: Self) -> Self {
        Self {
            bash: self.bash || other.bash,
            zsh: self.zsh || other.zsh,
            extended: self.extended || other.extended,
        }
    }
}

/// The folder a redirect opens its file from. A redirect on a `cd` is opened
/// before the `cd` runs, so from the folder the `cd` starts in, not the one
/// it goes to.
#[derive(Debug, Clone, Default)]
pub(crate) enum OpensFrom {
    /// Where the line is when the redirect is read.
    #[default]
    Line,
    /// The folder a unit starts in, with the others the line may be in then
    /// (see [`Start`]).
    Start(Box<Start>),
    /// The folder a unit starts in, with the others the line may be in then,
    /// and also where the line is when the redirect is read (where the unit
    /// goes): the folder the unit starts in is not certain, because its body
    /// runs more than once or an earlier `cd` may not have moved the line,
    /// so either may be the one.
    Both(Box<Start>),
    /// Any of these folders, and also where the line is when the redirect is
    /// read: a call to a function whose body moves the line starts in the
    /// folder the line is in when it is called, which is not known; the
    /// folders it was defined in are the ones the walk can name.
    Among(Vec<Dir>),
}

/// The folder a unit starts in, as [`OpensFrom`] names it. Kept behind a
/// box, so an [`OpensFrom`], which the walk holds at every level it
/// recurses through, stays small.
#[derive(Debug, Clone)]
pub(crate) struct Start {
    /// As [`Unit::dir`]; `None`: where the line began.
    pub(super) dir: Dir,
    /// The other folders the line may be in then (as [`Unit::others`]).
    pub(super) others: Vec<Dir>,
    /// For [`OpensFrom::Both`], where the unit went.
    pub(super) went: Went,
}

/// Where a unit that [`OpensFrom::Both`] names went.
#[derive(Debug, Clone)]
pub(super) enum Went {
    /// Where the line is when the redirect is read.
    Here,
    /// This folder (`None`: where the line began). It is not where the line
    /// is while what the unit's command expands is read from where it
    /// started (see [`Split::enter_start`]).
    To(Dir),
}

impl OpensFrom {
    pub(super) fn start(dir: Dir, others: Vec<Dir>) -> Self {
        Self::Start(Box::new(Start {
            dir,
            others,
            went: Went::Here,
        }))
    }

    pub(super) fn both(dir: Dir, others: Vec<Dir>, went: Went) -> Self {
        Self::Both(Box::new(Start { dir, others, went }))
    }
}

/// The last commands of the values an `alias` gives one name (see
/// [`Definitions::alias_commands`]).
pub(crate) enum AliasCommands<'a> {
    /// The line defines the name more times than the guard keeps.
    Unread,
    /// The unit of each value's last command.
    Known(&'a [usize]),
}

/// A function definition, noted where it begins (see [`Split::defining`]).
#[derive(Debug)]
pub(crate) struct Defining {
    /// The function's name, as a call names it.
    pub(crate) name: String,
    /// Where the line is when the definition begins.
    pub(super) dir: Dir,
    /// How many `cd`s this shell had run, as the walk counts them (a
    /// subshell gives them back), and how many units the walk had.
    pub(super) moves: usize,
    pub(super) first: usize,
    /// Whether where the line is then is not certain (see
    /// [`Split::opens_here`]).
    pub(super) unsure: bool,
    /// Whether the definition has a redirect of a file named by a folder.
    pub(super) opens: bool,
    /// Whether the definition surely runs in the line's own shell, and so
    /// takes the place of an earlier definition of the same name.
    pub(super) replaces: bool,
    /// Where the definition's redirect opens its file from: at each call,
    /// from the folder the call is made in.
    pub(crate) here: OpensFrom,
}

/// A function that a call reaches from a folder the walk cannot always name:
/// its body moves the line, which the walk applies once, where the function
/// is defined; or its definition is redirected, which is opened at each call.
#[derive(Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact about the function that the walk latches"
)]
pub(super) struct Reaching {
    pub(super) name: String,
    /// Where the line was when the definition began.
    pub(super) dir: Dir,
    /// How many `cd`s the walk had read when the definition ended.
    pub(super) moved: usize,
    /// Whether where the line was then is not certain.
    pub(super) unsure: bool,
    /// Whether the body moves the line, or calls a function that does.
    pub(super) moves: bool,
    /// Whether the definition has a redirect of a file named by a folder.
    pub(super) opens: bool,
    /// How many units that may call it the walk has read.
    pub(super) calls: usize,
    /// Whether it is called in a loop or a function body.
    pub(super) looped: bool,
    /// Whether a finding has said so already.
    pub(super) flagged: bool,
}
