//! What the caller and the line say of the machine the line runs on.

use std::collections::HashSet;

/// What the caller and the line say of the machine the line runs on.
#[derive(Debug, Default)]
pub(crate) struct Platform {
    /// Whether the line runs on Windows: the working directory or the home is
    /// on a drive.
    pub(in crate::unit) windows: bool,
    /// Whether the caller names the root of Git Bash (`/`) or Cygwin
    /// (`/cygdrive`) as a mount of the drives (see
    /// [`crate::path::mounts_windows`]): only for the commands that run
    /// Windows programs and add findings, never for how a word is read.
    pub(in crate::unit) mounted: bool,
    /// Whether the line has a `start` that only a host that names the mount
    /// reads as cmd's: without the mount it is a program the guard does not
    /// know, so what the line does is only known when it runs.
    pub(in crate::unit) mounted_start: bool,
    /// The words the line writes with one `/`, which Git Bash hands a Windows
    /// program as a path (`/d` is `D:/`, `/etc` is a folder of Git) and
    /// Cygwin as written: an option or a path (see [`crate::gitbash`]). Not
    /// the words written `//`, which are options.
    pub(crate) slashed: HashSet<String>,
}
