//! How deep the walk is inside what may not run, runs again or runs apart, and
//! the levels of the tree it reads.

/// How deep the walk is inside what may not run, runs again or runs apart, and
/// the levels of the tree it reads.
#[derive(Debug, Default)]
pub(crate) struct Depth {
    /// How deep the line is inside something that may not run, or runs in
    /// a process of its own: the right side of `&&` and `||`, a branch, a
    /// loop, a function body, a background command.
    pub(crate) branches: usize,
    /// How many of [`Depth::branches`] are an `if true; then …; fi` (see
    /// `Walker::always_taken`): it still counts as a branch for everything
    /// else, and is left out only for whether a `cd` in it may not have run.
    pub(crate) always_taken: usize,
    /// How many of [`Depth::branches`] are the right side of `&&` or `||` in
    /// a list (see [`Self::link_start`]): a `cd` there is left out of
    /// whether it may not have run, which the list says for itself, once,
    /// when that side ends.
    pub(in crate::unit) links: usize,
    /// How deep the line is inside a function body or a loop, whose
    /// commands may run after the line has turned the option on.
    pub(crate) bodies: usize,
    /// How deep the line is inside a loop or a function body, whose
    /// commands run again with other values.
    pub(crate) repeats: usize,
    /// How deep the line is inside a script handed to a shell whose input
    /// is a file or what a pipe gives (`type x.py | cmd /c python`, `cmd
    /// /c python < x.py`): what the script runs is handed that input.
    pub(crate) inherits_input: usize,
    /// How deep the line is inside a subshell, a substitution, a pipeline
    /// stage or a script in a process of its own, whose definitions of a
    /// function do not reach the rest of the line.
    pub(crate) subshell: usize,
    /// The tree levels of the scripts above the one being read: each script
    /// a script starts is read with its own levels from 0, and the line's
    /// budget ([`MAX_TREE_DEPTH`]) is for all of them together, as the stack
    /// that reads them is one.
    pub(crate) tree_base: usize,
    /// The level, in its own script, of the node being read: what a script
    /// it starts adds to [`Depth::tree_base`].
    pub(crate) tree_level: usize,
    /// How deep the line is inside a statement that may not run, or a
    /// declaration that may not set what it is given, though the line reads
    /// it as run: a redirect that may fail (a file the shell may not open),
    /// `local` outside a function, an option the guard does not know. A value
    /// it gives a variable is not surely what the variable holds after it.
    pub(crate) failing: usize,
    /// How deep the line is inside `find … -exec find … -exec …`: each
    /// level is read once for every place the one outside it searches.
    pub(crate) find_exec: usize,
}
