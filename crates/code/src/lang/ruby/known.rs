//! The Ruby calls the reader has a row for: what they are, by what they are
//! made on and what they are called.

use super::tables::{
    FILEUTILS_COPY, FILEUTILS_LINK, FILEUTILS_MAKE, FILEUTILS_REMOVE, HARMLESS, NAMES_ONLY, OPEN3,
    PIPELINES, RUNS,
};

/// What a call is made on, as the table of calls reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Owner<'r> {
    /// No receiver, `self` or `Kernel`.
    Kernel,
    /// A constant, as written (`File`, `Net::HTTP`, `FileUtils`).
    Constant(&'r str),
    /// Any other value.
    Value,
}

impl Owner<'_> {
    /// Whether the call is made on the constant `IO`.
    pub(super) fn is_io(self) -> bool {
        self == Owner::Constant("IO")
    }
}

/// A call the reader knows what to do with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Known {
    /// `system`, `exec`, `spawn`, `PTY.spawn` and `Open3`'s calls that take
    /// the arguments of `spawn`.
    Spawn,
    /// `Open3`'s pipelines: each command is a line, or an array of what
    /// `spawn` takes.
    Pipelines,
    /// `IO.popen`.
    Popen,
    /// `Process.kill`.
    Kill,
    /// `trap`.
    Trap,
    /// `File.delete`: every argument is a path to remove.
    Delete,
    /// A call that removes its first argument.
    Remove,
    /// `File.write` and `IO.write`.
    Write,
    /// `File.read` and `IO.read`, and their kin.
    Read,
    /// `File.open` and `File.new`.
    Open,
    /// `open` on `Kernel` or `URI`, where a URL may be opened.
    OpenUrl,
    /// A call that makes or truncates its first argument.
    Make,
    /// `FileUtils.cp` and its kin.
    Copy,
    /// `IO.copy_stream`.
    CopyStream,
    /// `File.rename` and `FileUtils.mv`.
    Move,
    /// `File.symlink` and `File.link`.
    Symlink,
    /// `FileUtils.ln` and its kin.
    Link,
    /// `chmod` and its kin.
    Chmod,
    /// `chown` and its kin.
    Chown,
    /// `Dir.chdir`.
    Chdir,
    /// A call on `ENV`.
    Environment,
    /// A call that does nothing to a file and runs nothing.
    Nothing,
}

/// The row of the call `name` made on `owner`, if the reader has one.
pub(super) fn known(owner: Owner<'_>, name: &str) -> Option<Known> {
    Some(match (owner, name) {
        (Owner::Kernel | Owner::Constant("Process"), run) if RUNS.contains(&run) => Known::Spawn,
        (Owner::Constant("PTY"), "spawn" | "getpty") => Known::Spawn,
        (Owner::Constant("Open3"), run) if OPEN3.contains(&run) => Known::Spawn,
        (Owner::Constant("Open3"), run) if PIPELINES.contains(&run) => Known::Pipelines,
        (Owner::Constant("IO"), "popen") => Known::Popen,
        (Owner::Constant("Process"), "kill") => Known::Kill,
        (Owner::Kernel | Owner::Constant("Signal"), "trap") => Known::Trap,
        (Owner::Constant("File"), "delete" | "unlink") => Known::Delete,
        (Owner::Constant("FileUtils"), remove) if FILEUTILS_REMOVE.contains(&remove) => {
            Known::Remove
        }
        (Owner::Constant("Dir"), "rmdir" | "delete" | "unlink") => Known::Remove,
        (Owner::Constant("File" | "IO"), "write" | "binwrite") => Known::Write,
        (Owner::Constant("File" | "IO"), "read" | "binread" | "readlines" | "foreach") => {
            Known::Read
        }
        (Owner::Constant("File"), "open" | "new") => Known::Open,
        (Owner::Kernel | Owner::Constant("URI"), "open") => Known::OpenUrl,
        (Owner::Constant("File"), "truncate" | "mkfifo") | (Owner::Constant("Dir"), "mkdir") => {
            Known::Make
        }
        (Owner::Constant("FileUtils"), make) if FILEUTILS_MAKE.contains(&make) => Known::Make,
        (Owner::Constant("FileUtils"), copy) if FILEUTILS_COPY.contains(&copy) => Known::Copy,
        (Owner::Constant("File" | "IO"), "copy_stream") => Known::CopyStream,
        (Owner::Constant("File"), "rename") | (Owner::Constant("FileUtils"), "mv" | "move") => {
            Known::Move
        }
        (Owner::Constant("File"), "symlink" | "link") => Known::Symlink,
        (Owner::Constant("FileUtils"), link) if FILEUTILS_LINK.contains(&link) => Known::Link,
        (Owner::Constant("File" | "FileUtils"), "chmod" | "lchmod" | "chmod_R") => Known::Chmod,
        (Owner::Constant("File" | "FileUtils"), "chown" | "lchown" | "chown_R") => Known::Chown,
        (Owner::Constant("Dir" | "FileUtils"), "chdir" | "cd") => Known::Chdir,
        (Owner::Constant("ENV"), _) => Known::Environment,
        (Owner::Kernel | Owner::Value, harmless) if HARMLESS.contains(&harmless) => Known::Nothing,
        (Owner::Constant("File" | "Dir"), names) if NAMES_ONLY.contains(&names) => Known::Nothing,
        (Owner::Constant("Pathname"), "new") | (Owner::Kernel, "Pathname") => Known::Nothing,
        _ => return None,
    })
}
