// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Operand parsing, link-following flags, glob-folder splitting, and wrapper
//! option classification shared by [`crate::detect`] and [`crate::launch`].

use std::borrow::Cow;

use crate::unit::{Arg, Unit};
use crate::Shell;

pub(crate) mod git;
pub(crate) mod operands;
mod reach;
mod wrappers;

use self::operands::unquoted;
pub(crate) use self::reach::{flagged, folder_read, follows_links};
pub(crate) use self::wrappers::wrapper;

/// The unit with its arguments as the program receives them: a PowerShell
/// word with quotes in it (`--contents="\\evil\s"`) reaches the program with
/// the quotes taken off.
pub(crate) fn received(unit: &Unit) -> Cow<'_, Unit> {
    if unit.shell == Shell::PowerShell
        && unit
            .args
            .iter()
            .any(|arg| arg.known().is_some_and(|text| text.contains(['"', '\''])))
    {
        let mut copy = unit.clone();
        for arg in &mut copy.args {
            if let Arg::Known(text) = arg {
                *text = unquoted(text);
            }
        }
        return Cow::Owned(copy);
    }
    Cow::Borrowed(unit)
}
