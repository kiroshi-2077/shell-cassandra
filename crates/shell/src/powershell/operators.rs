//! Whether the grammar left an operator, or an input it refused, in the
//! text of a node.

use std::ops::Range;

use tree_sitter::Node;

use crate::powershell::kinds;
use crate::unit;

/// The text of the first node under `root` that holds a `<` PowerShell reads
/// as an operator: one outside a string, a comment, a variable's name and
/// what `--%` passes on as it is. PowerShell reserves `<` and refuses a line
/// that holds one, in an argument (`sort <x`, `python 0<&3`, `a<b`) as in an
/// expression (`1 < 2`), while the grammar reads it as an input redirect,
/// a word or part of one. A part of a word in quotes (`--author="Me <m>"`)
/// or after a backtick (`` a`<b ``) is text. Only a node that spans a `<`
/// is visited, and each one's own text, apart from its children, is scanned
/// once, so the time grows with the line, and a line with no `<` costs one
/// search of its text.
pub(super) fn refused_input<'s>(root: Node<'_>, source: &'s str) -> Option<&'s str> {
    let marks: Vec<usize> = source.match_indices('<').map(|(at, _)| at).collect();
    if marks.is_empty() {
        return None;
    }
    let mut found = None;
    unit::for_each_node_until(root, |node| {
        if found.is_some() {
            return false;
        }
        let Range { start, end } = node.byte_range();
        let next = marks.partition_point(|&mark| mark < start);
        if marks.get(next).is_none_or(|&mark| mark >= end) {
            return false;
        }
        match node.kind() {
            kinds::COMMENT
            | kinds::STOP_PARSING
            | kinds::VERBATIM_STRING_CHARACTERS
            | kinds::VERBATIM_HERE_STRING_CHARACTERS
            | kinds::VARIABLE
            | kinds::BRACED_VARIABLE => false,
            // The text of a string is text; what a `$(…)` in it holds is code.
            kinds::EXPANDABLE_STRING_LITERAL | kinds::EXPANDABLE_HERE_STRING_LITERAL => true,
            _ => {
                if holds_operator(node, source) {
                    found = Some(unit::text(&node, source));
                    false
                } else {
                    true
                }
            }
        }
    });
    found
}

/// Whether the text of `node` that none of its children covers holds a `<`
/// outside quotes and not escaped by a backtick. A quote opened in that text
/// runs on past a child (`a"$x<"`).
pub(super) fn holds_operator(node: Node<'_>, source: &str) -> bool {
    let Range { start, end } = node.byte_range();
    let mut cursor = node.walk();
    let mut children = node
        .children(&mut cursor)
        .map(|child| child.byte_range())
        .peekable();
    let mut quote: Option<char> = None;
    let mut at = start;
    while at < end {
        if let Some(child) = children.next_if(|child| child.start <= at) {
            at = at.max(child.end);
            continue;
        }
        let Some(c) = source.get(at..).and_then(|rest| rest.chars().next()) else {
            return false;
        };
        at += c.len_utf8();
        match (quote, c) {
            (None, '<') => return true,
            (None | Some('"'), '`') => {
                // The next character is text, unless a child starts there.
                if children.peek().is_none_or(|child| child.start > at) {
                    if let Some(next) = source.get(at..).and_then(|rest| rest.chars().next()) {
                        at += next.len_utf8();
                    }
                }
            }
            (None, '\'' | '"') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
    }
    false
}
