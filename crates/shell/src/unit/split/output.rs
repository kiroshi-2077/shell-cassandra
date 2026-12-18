// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the walk collects of a line besides its units: loops' bindings,
//! reads, writes and parse notices.

use std::ops::Range;
use std::rc::Rc;

use crate::unit::locations::Dir;
use crate::unit::Arg;
use crate::unit::{Stage, Unit, Write};
use crate::{Problem, Shell};
use std::collections::{HashMap, HashSet};

/// A `for` variable and the words it takes, over the units of the body.
#[derive(Debug, Clone)]
pub(crate) struct Binding {
    pub(crate) variable: String,
    pub(crate) words: Vec<String>,
    /// What an unquoted expansion of the variable is split at.
    pub(crate) ifs: Rc<crate::values::Splits>,
    /// The units added while the loop was read, by index in the split.
    pub(crate) units: Range<usize>,
    /// The redirects from a file added while it was read.
    pub(crate) reads: Range<usize>,
}

/// A read a redirect makes: `< file`.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    pub(crate) shell: Shell,
    pub(crate) target: Arg,
    /// As [`Unit::dir`].
    pub(crate) dir: Dir,
    /// Whether globbing includes dotfiles when this redirect runs.
    pub(crate) hidden: bool,
}

/// What the walk collects of the line: its units, the files they write and
/// read, and what it found.
#[derive(Debug, Default)]
pub(crate) struct Output {
    /// The programs the line runs, in the order the walk read them.
    pub(crate) units: Vec<Unit>,
    /// The files the line's redirects write, in the order the walk read them.
    pub(crate) writes: Vec<Write>,
    /// The files redirected from (`< file`), where the line was.
    pub(crate) reads: Vec<Read>,
    /// The `for` loops over words written out, whose variable the body does
    /// not set: a rule reads the body with each word in place.
    pub(crate) bindings: Vec<Binding>,
    /// What splitting itself found: opaque limits/downloads or unknown parts.
    pub(crate) problems: Vec<Problem>,
    /// At least one inline script could not be read in full.
    pub(crate) unread: bool,
    /// The line contains an operation the parser cannot represent as a unit.
    pub(crate) opaque: bool,
    /// The process substitutions of the line whose commands download, as
    /// written (`<(curl -s https://x)`): run as a script, each is a download.
    pub(crate) downloads: HashSet<String>,
    /// How many pipelines the walk has read.
    pub(in crate::unit) pipeline_count: usize,
    /// The stage of an outer pipeline that a pipeline runs in, when it runs
    /// in a stage of another: `(a | b) | c` runs `a | b` in the first stage.
    pub(crate) pipeline_parents: HashMap<usize, Stage>,
}
