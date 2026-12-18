// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Non-file device and PowerShell session drive classification.

/// Non-file device or session drive category returned by device/provider checks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    /// A null or console device (`/dev/null`, `NUL`, `CON`, `/dev/fd/<n>`).
    Null,
    /// PowerShell session-only provider (`Env:`, `Variable:`).
    Session(SessionKind),
    /// A raw block/disk device (`/dev/sda`, `\\.\PhysicalDrive0`).
    Disk,
}

/// Which part of a PowerShell session a [`Place::Session`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionKind {
    /// The session's environment (`Env:` drive).
    Environment,
    /// The session's variables (`Variable:` drive).
    Variables,
}
