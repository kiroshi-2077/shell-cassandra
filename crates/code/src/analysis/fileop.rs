// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The calls that act on a path or two the same way in Python and JavaScript.

use super::sink::ActSink;
use crate::parse::Arg;
use crate::Act;

/// A call that deletes, moves, links or changes one path or two, and does
/// nothing else with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileOp {
    /// Deletes the first argument.
    Remove,
    /// Moves the first argument to the second.
    Move,
    /// Links the second argument to the first.
    Link,
    /// Changes the owner of the first argument.
    Chown,
    /// Makes the first argument the working folder.
    Chdir,
}

/// A reader whose calls name paths in their arguments, of type `A`.
pub(crate) trait PathArgs<A>: ActSink {
    /// The path argument of a call at position `at`, or named one of `names`
    /// (which only Python has: JavaScript ignores them); unknown when a
    /// splat may hold it, and `None` when the call has none.
    fn path_target(&mut self, args: &A, at: usize, names: &[&str]) -> Option<Arg>;
}

/// Add the act that the call `op` of a reader makes with its `args`.
pub(crate) fn apply_file_op<A, R: PathArgs<A>>(reader: &mut R, op: FileOp, args: &A) {
    let act = match op {
        FileOp::Remove => reader.path_target(args, 0, &["path"]).map(Act::Remove),
        FileOp::Chown => reader.path_target(args, 0, &["path"]).map(Act::Chown),
        FileOp::Chdir => reader.path_target(args, 0, &["path"]).map(Act::Chdir),
        FileOp::Move => reader
            .path_target(args, 0, &["src", "old"])
            .zip(reader.path_target(args, 1, &["dst", "new"]))
            .map(|(from, to)| Act::Move { from, to }),
        FileOp::Link => reader
            .path_target(args, 0, &["src"])
            .zip(reader.path_target(args, 1, &["dst"]))
            .map(|(target, link)| Act::Link { target, link }),
    };
    reader.act(act);
}
