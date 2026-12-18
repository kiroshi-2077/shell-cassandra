// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the Ruby and Perl readers share: reading the text of a node, adding
//! an act, checking `#!` lines, scanning before parsing, and the paths an
//! argument names.

use tree_sitter::Node;

use crate::analysis::{path, read_path, Parts};
use crate::parse::{self, Arg, Budget, Parsed, Refusal, MAX_TREE_DEPTH};
use crate::scan::Scanned;
use crate::{Act, Reading};

/// Whether the first line of `code`, a `#!` line, makes `interpreter` (such as
/// `"ruby"` or `"perl"`) run more than the code when executed as a file: it
/// applies switches on the line (`-r`, `-I`, `-n`, `-p`, `-M`, `-x`, …) or
/// executes another program when the line does not name `interpreter`.
pub(crate) fn shebang_runs_more(code: &str, interpreter: &str) -> bool {
    let Some(line) = code.lines().next().and_then(|line| line.strip_prefix("#!")) else {
        return false;
    };
    !line.contains(interpreter) || line.split_whitespace().any(|word| word.starts_with('-'))
}

/// Parse `code` with `language` after checking it with `scan`: code whose
/// openers nest deeper than [`MAX_TREE_DEPTH`] (scanned or raw), that goes
/// past what the grammar's scanner holds, or that holds a host-classified
/// character is stopped before parsing.
pub(crate) fn parse_scanned(
    budget: &Budget,
    language: &tree_sitter::Language,
    code: &str,
    scan: impl Fn(&str) -> Scanned,
) -> Parsed {
    parse::parse(budget, language, code, |code| {
        let scanned = scan(code);
        let refused = scanned.depth > MAX_TREE_DEPTH
            || scanned.raw_depth > MAX_TREE_DEPTH
            || scanned.marks > 0
            || scanned.classed > 0;
        (scanned, refused.then_some(Refusal::Stopped))
    })
}

/// A reader of a language that builds the paths of its arguments from the
/// strings it finds in them, and calls them as written.
pub(crate) trait ScriptReader<'s> {
    /// The code the reader reads.
    fn src(&self) -> &'s str;

    /// The work the parses of this code may do.
    fn budget(&self) -> &Budget;

    /// The reading the acts go to.
    fn reading_mut(&mut self) -> &mut Reading;

    /// How deep the evaluation of a string is (see [`Self::parts`]).
    fn nesting_mut(&mut self) -> &mut usize;

    /// The string `node` is made of, found one level of the tree down.
    fn parts_of(&mut self, node: Node<'_>, level: usize) -> Parts;

    /// Each path `node` names: the elements of a list, or the one path. The
    /// paths of a `read` are folders when only their start is known.
    fn paths(&mut self, node: Node<'_>, read: bool) -> Vec<Arg>;

    /// The text of `node` in the code.
    fn text(&self, node: Node<'_>) -> &'s str {
        parse::text(&node, self.src())
    }

    /// Add `act` to the reading.
    fn act(&mut self, act: Act) {
        self.reading_mut().acts.push(act);
    }

    /// What `node` is as a string, as far as the reader knows it. However
    /// the evaluation goes back into itself (an interpolation, a join, a
    /// call), it goes no deeper than [`MAX_TREE_DEPTH`], so no code
    /// overflows the stack.
    fn parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        if level > MAX_TREE_DEPTH || *self.nesting_mut() > MAX_TREE_DEPTH || !self.budget().walk(1)
        {
            return Parts::unknown();
        }
        *self.nesting_mut() += 1;
        let parts = self.parts_of(node, level);
        *self.nesting_mut() -= 1;
        parts
    }

    /// The path `node` names, as a delete or a write takes it.
    fn arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        path(parts.value(), self.text(node))
    }

    /// The path `node` names, as a read takes it: a folder when only its
    /// start is known.
    fn read_arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        read_path(parts, self.text(node))
    }

    /// The paths from the argument `at` on, each made into an act.
    fn each(&mut self, args: &[Node<'_>], at: usize, read: bool, act: fn(Arg) -> Act) {
        let Some(arg) = args.get(at) else {
            return;
        };
        for path in self.paths(*arg, read) {
            self.act(act(path));
        }
    }
}
