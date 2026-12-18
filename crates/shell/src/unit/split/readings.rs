// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Which reading of a command the units being added are: as written, with its
//! brace lists spelled out, or with the values of variables.

/// Which reading of a command the units being added are: as written, with its
/// brace lists spelled out, or with the values of variables.
#[derive(Debug, Default)]
pub(crate) struct Readings {
    /// Whether the units being added are the reading of a command with the
    /// words the shell makes of its brace lists, besides the one as the line
    /// writes it.
    pub(crate) spelled: bool,
    /// Whether the units being added are the reading of a command with the
    /// values the line gives the variables it expands in place of them,
    /// besides the one as the line writes it (and a spelled one too): what
    /// changes the line or a variable is not read twice, and says nothing.
    pub(crate) valued: bool,
}
