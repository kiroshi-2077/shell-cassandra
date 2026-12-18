// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the walk learned of a unit as it added it, in groups.

/// What the line was like where the unit stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Standing {
    /// Whether it sits in a loop or a function body, which runs it again
    /// with other values: a variable it reads can name a different thing
    /// each time, so every one of them together.
    pub(crate) repeated: bool,
    /// Whether the plain `cd`s before it that may have failed left the line
    /// in more folders than the guard follows (see [`Locations::adrift`]): it
    /// may then be in a folder only known when it runs.
    pub(crate) adrift: bool,
}

/// How the walk came to read the unit.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ReadAs {
    /// Whether it is a reading of a command with the words the shell makes
    /// of its brace lists, besides the one as the line writes it: what it
    /// finds that the other found too is said once. Set as it is added.
    pub(crate) spelled: bool,
    /// Whether it is a POSIX command of one word, no builtin, run after the
    /// line may have turned zsh's `autocd` on: zsh runs it as a `cd` to the
    /// word when that names a folder (see [`Autocd::on`]).
    pub(crate) autocd: bool,
    /// Whether it is what a use of an alias the line defines runs: the
    /// alias's last command with the use's words after its own (see
    /// [`Split::alias_command`]). It is not expanded again.
    pub(crate) aliased: bool,
}

/// What shape the unit's program word has.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Form {
    /// Whether its program is the program `time` and not the shell's word of
    /// that name, which steps over assignments: written as a path, or quoted
    /// or escaped (`/usr/bin/time`, `'time'`, `\time`), or read by a shell
    /// that has no such word (dash). Its first word is the program to run,
    /// whatever it looks like.
    pub(crate) plain_time: bool,
    /// Whether PowerShell's call operator or dot-sourcing runs it (`& x`,
    /// `. x`): a name that is a path is run whatever it is called, a script
    /// when it has no extension, where a bare path alone is run as the
    /// program it names.
    pub(crate) called: bool,
}

/// What running the unit does beyond what its words say.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Acts {
    /// Whether the script it runs is a download (`Invoke-Expression` given
    /// `(iwr url)`), which only runs when it does.
    pub(crate) downloaded: bool,
    /// Whether it may move a PowerShell session to a place the guard cannot
    /// follow: a script block or a script run by a name only known when it
    /// runs (`& $b`, `. $b`) may hold a `cd`, and the session has one
    /// location, whatever scope the block runs in.
    pub(crate) relocates: bool,
    /// Whether it is run for each file a `find` that follows the places it
    /// searches finds (`find -L data -exec rm -rf {} +`): a link among them
    /// is gone through, so a program that acts on a link it is given acts
    /// on what the link points to.
    pub(crate) followed: bool,
}
