//! Inline Perl: the calls that delete, write, move and run, with the paths
//! they name, found with ts-parser-perl (behind the crate's `perl`
//! feature).
//!
//! A call is found by its name as written, bare or qualified
//! (`unlink`, `CORE::unlink`, `File::Path::rmtree`), with or without
//! parentheses. A path is a literal string (`'…'`, `"…"` that interpolates
//! nothing or only `$ENV{HOME}`, `q()`, `qq()`), `$ENV{HOME}` (the home
//! directory), a `.` join of those, `File::Spec->catfile` or `catdir` of
//! those, or `glob('…')`. What the code sets is a path only known when it
//! runs. A call the reader has no row for, that is neither a built-in that
//! only works on values nor a sub the code declares, is an `Unread` act: Perl
//! has no import that is not a `use`, and a `use` of anything beyond a few
//! pragmas and the modules the reader has rows for is `Unread` too.
//!
//! Only a small subset read directly from the text is understood (see
//! [`crate::strict`]): [`read`] finds the acts, and anything outside that
//! subset is `NotUnderstood`.

use std::collections::HashSet;

use tree_sitter::Node;

use crate::lang::scripting::{parse_scanned, shebang_runs_more, ScriptReader};
use crate::parse::{self, walk, Budget, Parsed};
use crate::scan;
use crate::{Act, Reading};

mod calls;
mod opens;
mod shape;
mod tables;
mod values;
mod walk;

/// The reading of Perl `code`: the acts it is certain to do. Code with an
/// error, and code whose parse is stopped, is not read through: an `Unread`
/// alone.
pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    let Parsed::Tree(tree) = parse(budget, code) else {
        return Reading::only_unread(code);
    };
    let root = tree.root_node();
    let mut reader = Reader::new(code, budget);
    // A first line `#!…` is read by Perl when it runs the code as a file.
    if shebang_runs_more(code, "perl") {
        reader.reading.unread(code);
    }
    reader.prepare(root);
    walk(budget, root, |node, field, above| {
        reader.visit(node, field, above);
        true
    });
    // A walk that ran out is code not read.
    reader.reading.unread_if_stopped(budget, code);
    reader.reading
}

/// Whether `code` parses whole, read as [`read`] reads it.
///
/// Code whose parse is stopped (see [`Budget`]) is not said to parse.
pub(super) fn parses(code: &str, budget: &Budget) -> bool {
    matches!(parse(budget, code), Parsed::Tree(_))
}

/// Parse `code` as Perl, within what is left of `budget`. Code whose
/// openers nest deeper than `MAX_TREE_DEPTH`, that goes past what the
/// grammar's scanner holds, or that holds a character the scanner reads by the
/// host's C library (see [`scan::perl`]), is not read.
///
/// The grammar closes some constructs the code leaves open at its end with a
/// token of its own that holds no text (`print (` and `foo(1,` get a `)`
/// that is not there) or with an `unterminated_quote`, where Perl raises:
/// such code is code with an error. And a `pod` that starts a line in the
/// middle of an expression (`my $x` and then `=foo();`) is read by the
/// grammar as a document, where Perl reads an assignment: a document is read
/// only after a statement that ends (see [`Reader::visit`]).
pub(crate) fn parse(budget: &Budget, code: &str) -> Parsed {
    let parsed = parse_scanned(budget, &ts_parser_perl::LANGUAGE.into(), code, scan::perl);
    let Parsed::Tree(tree) = parsed else {
        return parsed;
    };
    let mut closed = true;
    parse::for_each_node(budget, tree.root_node(), |node| {
        if !closed {
            return;
        }
        if node.kind() == "unterminated_quote"
            || (node.child_count() == 0
                && !node.is_named()
                && node.start_byte() == node.end_byte()
                && node.kind() != "\0")
        {
            closed = false;
        }
    });
    if budget.is_spent() {
        return Parsed::Stopped;
    }
    if closed {
        Parsed::Tree(tree)
    } else {
        budget.met_error();
        Parsed::Error
    }
}

struct Reader<'s, 'b> {
    src: &'s str,
    budget: &'b Budget,
    reading: Reading,
    /// The names of the subs the code declares: a call of one is read where
    /// the sub is, and is no call the reader does not know.
    declared: HashSet<String>,
    /// How deep the evaluation of a string is (see [`ScriptReader::parts`]).
    nesting: usize,
}

impl<'s, 'b> Reader<'s, 'b> {
    fn new(src: &'s str, budget: &'b Budget) -> Self {
        Self {
            src,
            budget,
            reading: Reading::default(),
            declared: HashSet::new(),
            nesting: 0,
        }
    }

    fn unread(&mut self, node: Node<'_>) {
        // One act says as much as a run of them.
        if matches!(self.reading.acts.last(), Some(Act::Unread(_))) {
            return;
        }
        let text = self.text(node);
        self.reading.unread(text);
    }
}
