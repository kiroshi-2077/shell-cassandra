// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the walk knows of the shell whose commands it reads, to put back after
//! a script of another shell.

use crate::program::ShellFamily;

/// What the walk knows of the shell whose commands it reads, to put back after
/// a script of another shell.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ReadingShell {
    /// The shell whose commands are being read, when the grammar reads them
    /// as POSIX ones and they are csh's, tcsh's or fish's: its `setenv` and
    /// `set -x` export a variable as
    /// `export` does.
    pub(crate) family: Option<ShellFamily>,
    /// Whether the commands being read are known to be another shell's than
    /// fish's (`bash -c`, `zsh -c`, csh, tcsh): fish's builtins and functions
    /// (`set -U`, `alias -s`, `abbr`) are not read in them.
    pub(crate) other: bool,
    /// Whether the commands being read are dash's or ash's, or the second
    /// reading of a script handed to a `sh` (`sh -c`, the text `watch` hands
    /// to `sh -c`), which may be dash: they have no `time` word, and `time`
    /// there is the program.
    pub(crate) plain: bool,
    /// Whether the script about to be read is the second reading of one a
    /// `sh` is given (see [`crate::launch`]): `time` in it is the program.
    pub(crate) plain_reading: bool,
}

impl ReadingShell {
    /// Put back what `outer` knew of the shell, after a script of another
    /// shell is read. `plain_reading` is left as it is: it is taken by the
    /// next script a `sh` reads, wherever that is, not by this one's end.
    pub(crate) fn restore(&mut self, outer: Self) {
        self.family = outer.family;
        self.other = outer.other;
        self.plain = outer.plain;
    }
}
