//! The options of the shell reading the line that change what a word reaches:
//! `dotglob`, `extendedglob`, `autocd` and `cdablevars`.

use crate::unit::walk::Hidden;

/// The options of the shell reading the line that change what a word reaches.
#[derive(Debug, Default)]
pub(crate) struct ShellOptions {
    /// What the line did with the option that lets a wildcard match a
    /// leading dot.
    pub(crate) dotglob: Dotglob,
    /// What the line did with zsh's `extendedglob`.
    pub(crate) extended: ExtendedGlob,
    /// What the line did with `autocd`.
    pub(crate) autocd: Autocd,
    /// Whether the shell reading the line has turned on a option that lets a
    /// wildcard match a leading dot, bash's or zsh's. Once on it stays on,
    /// except that a subshell or a script in a process of its own gives it
    /// back as it was, and only a certain off switch turns it off.
    pub(in crate::unit) hidden: Hidden,
    /// Whether the line may have turned on bash's `cdable_vars` or zsh's
    /// `cdablevars`: a `cd` to a name that is not a folder then goes to the
    /// folder the variable of that name holds, as one by `CDPATH` goes to
    /// a place only known when it runs (see [`by_cdpath`]).
    pub(in crate::unit) cdable: bool,
}

/// What the line did with the option that lets a wildcard match a leading dot.
#[derive(Debug, Default)]
pub(crate) struct Dotglob {
    /// Whether the command being added hands the option to a shell it
    /// starts, and not to itself: `GLOBIGNORE=x bash -c '…'`. The shell that
    /// expands the command's own wildcards has run them before it applies.
    pub(in crate::unit) scoped: bool,
    /// Whether the line ever turned the option on, in this shell or in a
    /// script it ran, even if it turned it off again.
    pub(in crate::unit) ever: bool,
    /// Whether the command being added has a word with zsh's `(D)` glob
    /// qualifier, which lets that command's wildcards match a leading dot
    /// without any option on: `rm -rf *git(D)`. It belongs to the command
    /// alone, so it is not part of [`ShellOptions::hidden`].
    pub(in crate::unit) qualified: bool,
}

/// What the line did with zsh's `extendedglob`.
#[derive(Debug, Default)]
pub(crate) struct ExtendedGlob {
    /// Whether the line ever turned zsh's `extendedglob` on, in this shell or
    /// in a script it ran, even if it turned it off again.
    pub(in crate::unit) ever: bool,
    /// Whether the line is read a second time because it turns
    /// `extendedglob` on and has a function body or a loop, which may run
    /// after that: what they hold is read with it on (see [`split`]).
    pub(in crate::unit) bodies: bool,
}

/// What the line did with `autocd`.
#[derive(Debug, Default)]
pub(crate) struct Autocd {
    /// Whether the line may have turned on zsh's `autocd`: a command of one
    /// word that is no builtin and no function or alias the line defines
    /// (`/etc`, `..`, `src`) then runs as a `cd` to it when it names a
    /// folder, and as itself when it does not, so as a plain `cd` that may
    /// fail (see [`Unit::autocd`]). zsh reads it only from commands it reads
    /// on its input, and bash (`shopt -s autocd`) only in an interactive
    /// shell, which may be how the line is given; turning it off is not
    /// read, so once on it stays on.
    pub(crate) on: bool,
    /// Whether the line ever turned `autocd` on, in this shell or in a
    /// script it ran (see [`Self::turn_autocd_on`]).
    pub(in crate::unit) ever: bool,
    /// Whether the line is read a second time because it turns `autocd` on
    /// and has a function body, a loop, an alias or a trap, which may run
    /// after that: what they hold is read with it on (see [`split`]).
    pub(in crate::unit) bodies: bool,
}

impl Autocd {
    /// Turn `autocd` on for the rest of the shell, and note the line did.
    pub(crate) fn turn_on(&mut self) {
        self.on = true;
        self.ever = true;
    }

    /// Whether a command of one word that names a folder runs as a `cd`:
    /// `autocd` is on, or the line turns it on somewhere and the command is
    /// in a body (`in_body`), which may run after.
    pub(crate) fn applies(&self, in_body: bool) -> bool {
        self.on || (self.bodies && in_body)
    }
}

impl ShellOptions {
    /// Whether the words of what comes next are read as zsh reads them with
    /// `extendedglob` on: it is on, or the line turns it on somewhere and
    /// the words are in a body (`in_body`), which may run after.
    pub(crate) fn extended_glob(&self, in_body: bool) -> bool {
        self.hidden.extended || (self.extended.bodies && in_body)
    }
}
