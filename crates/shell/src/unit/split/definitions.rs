// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The functions and aliases the line defines, and the calls of them.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::unit::walk::Reaching;
use crate::unit::Names;

/// The functions and aliases the line defines, and the calls of them.
#[derive(Debug, Default)]
pub(crate) struct Definitions {
    /// Each function the line defines, by name, with the units of its body:
    /// a call runs them, handed the call's input.
    pub(crate) function_bodies: Vec<(String, Range<usize>)>,
    /// The functions the line defines, for a `GLOBIGNORE=x f` in front of a
    /// call.
    pub(in crate::unit) functions: Vec<String>,
    /// The units of each function body and alias the line defines, by name:
    /// what a call of the name runs.
    pub(in crate::unit) called_bodies: HashMap<String, Vec<Range<usize>>>,
    /// The names among [`Definitions::bodies`] an `alias` defines, whose
    /// call is its value followed by the call's words (see
    /// [`Split::is_alias`]).
    pub(in crate::unit) aliases: HashSet<String>,
    /// For each name an `alias` defines, the last command of each value,
    /// by its unit, which a use of the name with words of its own runs with
    /// them after its own; `None` once the name is defined more times than
    /// [`MAX_BODIES`] (see [`Split::alias_command`]).
    pub(in crate::unit) alias_commands: HashMap<String, Option<Vec<usize>>>,
    /// How many words the uses of aliases have taken from the aliases'
    /// commands so far (see [`MAX_ALIAS_WORDS`]).
    pub(crate) alias_words: usize,
    /// The units of the last command the last POSIX script read ran, its
    /// own and not those of its substitutions: an alias's value's last
    /// command (see [`Split::alias_command`]).
    pub(crate) last_read: Range<usize>,
    /// The functions whose body moves the line, or whose definition is
    /// redirected, which a call reaches from a folder the walk cannot always
    /// name.
    pub(in crate::unit) reaching: Vec<Reaching>,
    /// Where each of them is by name, and where each name is first called.
    pub(in crate::unit) names: Names,
    /// How many definitions of them have a body that moves the line.
    pub(in crate::unit) moving_definitions: usize,
    /// Whether a unit added so far may change what a builtin's name stands
    /// for (see [`Split::renames_builtins`]), noted as each is added.
    pub(in crate::unit) renaming: bool,
    /// The first words (the program, and the words after a wrapper) of each
    /// command that has an assignment in front of it: one of them may be a
    /// function the line defines further on, which the assignment is set
    /// for.
    pub(in crate::unit) prefix_words: Vec<String>,
}
