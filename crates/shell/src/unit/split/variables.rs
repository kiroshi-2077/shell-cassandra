//! What the line does to shell variables: which it sets, reads into, makes
//! read-only or gives attributes.

use std::collections::{HashMap, HashSet};

use crate::unit::variables::Attributes;

/// What the line does to shell variables: which it sets, reads into, makes
/// read-only or gives attributes.
#[derive(Debug, Default)]
pub(crate) struct Variables {
    /// Variables the line sets, unsets or reads into (lower case): a path
    /// built from one of them is no longer the place its name says.
    pub(in crate::unit) reassigned: Vec<String>,
    /// Whether a POSIX declaration (`export`, `declare` and the like) has a
    /// word, as written, whose name the guard does not read: the part before
    /// its `=` is not a plain name (`export "PATH=./bin"`, `export
    /// PA''TH=./bin`, `export {PATH,X}=./bin`, `export "$v=./bin"`), so it may
    /// set any variable.
    pub(crate) declares_unread: bool,
    /// Variables a `for` loop or a `read` sets (lower case): each holds one
    /// item of what the loop walks, so a rule that counts what a command
    /// reaches reads `"$c"` as every item, not one.
    pub(in crate::unit) loop_variables: Vec<String>,
    /// What a POSIX line sets its variables to, for the places bash reads a
    /// value again as code (arithmetic, `${!x}`, `${x@P}`).
    pub(crate) values: crate::values::Values,
    /// The variables the line made read-only, whose later assignments fail
    /// (`readonly`, `declare -r`), so what an assignment gives one is not
    /// surely what it holds after.
    pub(in crate::unit) locked: HashSet<String>,
    /// The variables the line gave an attribute that changes what an
    /// assignment gives them (`declare -l`, `-u`, `-i`, `-A`, `-n`): what is
    /// assigned to one is one more value it may hold, next to the value as
    /// written (see [`Self::attributed`]).
    pub(in crate::unit) attributes: HashMap<String, Attributes>,
    /// Whether a declaration named a variable only known when it runs, which
    /// may be any variable of the two lists above.
    pub(in crate::unit) locked_unknown: bool,
}
