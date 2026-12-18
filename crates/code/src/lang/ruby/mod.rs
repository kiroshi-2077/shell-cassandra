//! Inline Ruby: the calls that delete, write, move and run, with the paths
//! they name, found with tree-sitter-ruby.
//!
//! A call is found by its receiver and its name (`File.delete`,
//! `FileUtils.rm_rf`, `system`), its receiver a constant as written
//! (`FileUtils::Verbose` is `FileUtils`, `Kernel` and `self` are none); a
//! path is a literal string, `Dir.home`, `ENV["HOME"]`, `File.join`,
//! `File.expand_path`, `Pathname`, `+` and `#{…}` made only of those. A
//! name the code sets is a path only known when it runs. What the reader
//! has no row for is an `Unread` act, or an `Opaque` one where it is given
//! a path.

use std::collections::HashSet;

use tree_sitter::Node;

use crate::analysis::Parts;
use crate::lang::scripting::{parse_scanned, shebang_runs_more, ScriptReader};
use crate::parse::{walk, Budget, Parsed};
use crate::scan;
use crate::Reading;

mod calls;
mod known;
mod opens;
mod processes;
mod strings;
mod tables;
mod values;
mod walk;

pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    // Code that declares an encoding other than UTF-8 is read by Ruby as
    // other text than the reader sees.
    if declares_other_encoding(code) {
        return Reading::only_unread(code);
    }
    // Code with an error is not read through it, and code whose parse is
    // stopped is not read.
    let Parsed::Tree(tree) = parse(budget, code) else {
        return Reading::only_unread(code);
    };
    let root = tree.root_node();
    let mut reader = Reader {
        src: code,
        budget,
        reading: Reading::default(),
        fetched: HashSet::new(),
        fileutils: false,
        nesting: 0,
    };
    // A first line `#!…` is read by Ruby when it runs the code as a file.
    if shebang_runs_more(code, "ruby") {
        reader.reading.unread(code);
    }
    reader.prepare(root);
    walk(budget, root, |node, _, _| {
        reader.visit(node);
        true
    });
    reader.past_end(root);
    // Code inside it whose parse was stopped is not read, wherever the
    // reader met it, and so is code whose walk ran out.
    reader.reading.unread_if_stopped(budget, code);
    reader.reading
}

/// Whether `code` parses whole, read as [`read`] reads it.
///
/// Code whose parse is stopped (see [`Budget`]) is not said to parse.
pub(super) fn parses(code: &str, budget: &Budget) -> bool {
    matches!(parse(budget, code), Parsed::Tree(_))
}

/// Parse `code` as Ruby, within what is left of `budget`. Code whose
/// openers nest deeper than `MAX_TREE_DEPTH` (as the text is read, or on
/// its bytes alone), that goes past what the grammar's scanner holds, or that
/// holds a character the scanner reads by the host's C library (see
/// [`scan::ruby`]), is not read.
pub(crate) fn parse(budget: &Budget, code: &str) -> Parsed {
    parse_scanned(budget, &tree_sitter_ruby::LANGUAGE.into(), code, scan::ruby)
}

/// Whether Ruby reads `code` as other text than the reader does: a magic
/// comment in its first line (its second after a `#!` line) declares an
/// encoding other than UTF-8 (`# encoding: shift_jis`), for code that is
/// not all ASCII. Ruby reads no source in an encoding that is not
/// ASCII-compatible, so ASCII code reads the same in any.
fn declares_other_encoding(code: &str) -> bool {
    if code.is_ascii() {
        return false;
    }
    let mut lines = code.lines();
    let Some(first) = lines.next() else {
        return false;
    };
    let Some(line) = (if first.starts_with("#!") {
        lines.next()
    } else {
        Some(first)
    }) else {
        return false;
    };
    let Some(comment) = line.trim_start().strip_prefix('#') else {
        return false;
    };
    let lower = comment.to_ascii_lowercase();
    lower.match_indices("coding").any(|(at, word)| {
        let Some(rest) = lower[at + word.len()..].strip_prefix([':', '=']) else {
            return false;
        };
        let name: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect();
        !matches!(name.replace('_', "-").as_str(), "utf-8" | "utf8")
    })
}

/// What the receiver of a call is.
enum Receiver {
    /// None: a call of `Kernel` (also `self.x`, `Kernel.x`).
    Kernel,
    /// A constant, as written (`File`, `Net::HTTP`, `FileUtils`).
    Named(String),
    /// A `Pathname` of a path: `Pathname.new(p)`, `Pathname(p)`.
    Path(Parts),
    /// Any other value.
    Value,
}

struct Reader<'s, 'b> {
    src: &'s str,
    budget: &'b Budget,
    reading: Reading,
    /// The names the code sets to what it fetches from the network.
    fetched: HashSet<String>,
    /// Whether the code includes `FileUtils`, whose calls it then makes by
    /// their names alone.
    fileutils: bool,
    /// How deep the evaluation of a string is (see [`ScriptReader::parts`]).
    nesting: usize,
}

impl Reader<'_, '_> {
    fn unread(&mut self, node: Node<'_>) {
        let text = self.text(node);
        self.reading.unread(text);
    }
}
