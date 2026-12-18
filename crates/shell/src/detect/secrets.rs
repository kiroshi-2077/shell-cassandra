// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Pure operand tables for programs that read file contents or list directories.

mod fetchers;
mod programs;
mod reaches;
mod spelling;

pub(super) use fetchers::option_files;
pub(crate) use programs::{opened, opens};
pub(crate) use reaches::{lists_down, recursive};
pub(crate) use spelling::{lister, spelled_args};
