// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The words and redirects the grammar cuts apart or drops from a command,
//! and the checks that find them: a dropped `-`, a word the grammar splits
//! at a redirect, a pattern that names a file.

use std::ops::Range;

use tree_sitter::Node;

use super::{gap_has_escaped_blank, Walker};
use crate::launch;
use crate::posix::kinds;
use crate::source_text;
use crate::unit::{self, Arg};
use crate::Problem;

/// The node the grammar cut the word `node` is the first piece of: a word
/// that holds an expansion and then, after more text, a variable's `$`
/// followed by a name and more text is read as a concatenation that ends in
/// that bare `$` and, as the next node that touches it, a word that starts
/// with the variable's name. The shell reads them as one word. The word may
/// be an argument, a command's name, the value of a variable the command sets
/// or a redirect's file: the piece after the last two is the command's name,
/// and after a name, the first argument.
pub(super) fn cut_after<'t>(node: Node<'t>, source: &str) -> Option<Node<'t>> {
    let node = match node.kind() {
        kinds::COMMAND_NAME => node.named_child(0)?,
        kinds::VARIABLE_ASSIGNMENT => node.child_by_field_name("value")?,
        kinds::FILE_REDIRECT => {
            let mut cursor = node.walk();
            let last = node
                .children_by_field_name("destination", &mut cursor)
                .last();
            last?
        }
        kinds::HERESTRING_REDIRECT => {
            let mut cursor = node.walk();
            let last = node.named_children(&mut cursor).last();
            last?
        }
        _ => node,
    };
    if node.kind() != kinds::CONCATENATION {
        return None;
    }
    let last = node.child(u32::try_from(node.child_count().checked_sub(1)?).ok()?)?;
    if last.is_named() || last.kind() != kinds::DOLLAR || last.end_byte() != node.end_byte() {
        return None;
    }
    let next = node.next_sibling().or_else(|| {
        let parent = node.parent()?;
        matches!(
            parent.kind(),
            kinds::VARIABLE_ASSIGNMENT
                | kinds::FILE_REDIRECT
                | kinds::HERESTRING_REDIRECT
                | kinds::COMMAND_NAME
        )
        .then(|| parent.next_sibling())
        .flatten()
    })?;
    (next.start_byte() == node.end_byte()
        && matches!(
            next.kind(),
            kinds::WORD | kinds::NUMBER | kinds::CONCATENATION | kinds::COMMAND_NAME
        )
        && after_name(unit::text(&next, source)).is_some())
    .then_some(next)
}

/// The word a node starts, as far as the grammar cut it at `$` (see
/// [`cut_after`]).
pub(super) struct CutChain {
    /// How many nodes after the first are the rest of the word.
    pub(super) joined: usize,
    /// Where the whole word ends.
    pub(super) end: usize,
}

/// How many nodes after `node` are the rest of the word it starts (see
/// [`cut_after`]), and where the word ends.
pub(super) fn cut_chain(node: Node<'_>, source: &str) -> CutChain {
    let mut chain = CutChain {
        joined: 0,
        end: node.end_byte(),
    };
    let mut at = node;
    while let Some(next) = cut_after(at, source) {
        chain.joined += 1;
        chain.end = next.end_byte();
        at = next;
    }
    chain
}

/// Whether `node` is a piece the grammar cut off a word, the one after it.
fn cut_off(node: Node<'_>, source: &str) -> bool {
    node.prev_sibling()
        .and_then(|before| cut_after(before, source))
        .is_some_and(|next| next.id() == node.id())
}

/// Whether `name`, the name of the command `command`, is the piece the
/// grammar cut off the value of a variable the command sets or off the file of
/// a redirect before it. The node before it is found among the command's own
/// children, which costs no walk down the tree from its root.
pub(super) fn cut_before(command: Node<'_>, name: Node<'_>, source: &str) -> bool {
    let mut cursor = command.walk();
    let before = command
        .children(&mut cursor)
        .take_while(|child| child.id() != name.id())
        .last();
    before
        .and_then(|before| cut_after(before, source))
        .is_some_and(|next| next.id() == name.id())
}

/// What follows the name of the variable a `$` ends the piece before starts
/// in `text`: a name, a digit or one of the signs a variable is named by.
/// `None` when `text` starts with none of them.
pub(super) fn after_name(text: &str) -> Option<&str> {
    let mut chars = text.chars();
    let first = chars.next()?;
    if first.is_ascii_alphabetic() || first == '_' {
        let end = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(text.len());
        text.get(end..)
    } else if first.is_ascii_digit() || matches!(first, '@' | '?' | '#' | '*' | '!' | '-') {
        Some(chars.as_str())
    } else {
        None
    }
}

/// Whether `text` is a number the shell takes for a descriptor when it is
/// written right against a redirect: all ASCII digits, and one an `int` holds
/// (a longer one, `0x1` or `16#10` is a word like any other).
pub(super) fn is_descriptor(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text.parse::<i32>().is_ok()
}

/// Whether `word` is the number the grammar took into the redirect before it
/// that is the descriptor of the redirect after it, written right against it
/// (`0` in `bash 3< x.sh 0<&3`): the shell reads it as that redirect's own.
pub(super) fn names_redirect(word: Node<'_>, source: &str) -> bool {
    is_descriptor(unit::text(&word, source))
        && source
            .get(word.end_byte()..)
            .is_some_and(|rest| rest.starts_with(['<', '>']))
}

/// The lone `-` words the grammar drops before each redirect that starts with
/// a digit (`python3 - 2>x foo` is the command `python3` and the redirect, the
/// `-` in no node), by the node id of the redirect: where each is in the text,
/// to be put back as a word of the command. `None` when other text that is in
/// no node stands there, which the guard does not know. A redirect that does
/// not start with a digit, or follows nothing but blanks, and a line
/// continued, has no entry.
///
/// The gap of a redirect is what lies between the end of the node before it
/// (its previous sibling) and its start. One walk of the tree with a cursor
/// finds all of them, keeping the end of the node last left at each level and
/// scanning each gap once: asking each node for its previous sibling walks
/// from its parent, which a long line pays for at each redirect.
pub(super) fn dropped_dashes(
    root: Node<'_>,
    source: &str,
) -> std::collections::HashMap<usize, Option<Vec<Range<usize>>>> {
    let mut gaps = std::collections::HashMap::new();
    let mut cursor = root.walk();
    // The end of the node before the one the cursor is on, at its level.
    let mut before = None;
    loop {
        let node = cursor.node();
        if let Some(from) = before.filter(|_| {
            matches!(
                node.kind(),
                kinds::FILE_REDIRECT | kinds::HERESTRING_REDIRECT | kinds::HEREDOC_REDIRECT
            ) && source
                .get(node.start_byte()..)
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        }) {
            let dashes = gap_dashes(from, node.start_byte(), source);
            if dashes.as_ref().is_none_or(|dashes| !dashes.is_empty()) {
                gaps.insert(node.id(), dashes);
            }
        }
        if cursor.goto_first_child() {
            before = None;
            continue;
        }
        loop {
            before = Some(cursor.node().end_byte());
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return gaps;
            }
        }
    }
}

/// The lone `-` words in the text from `from`, the end of the node before a
/// redirect, to `to`, where the redirect starts (see [`dropped_dashes`]);
/// `None` when other text stands there.
fn gap_dashes(from: usize, to: usize, source: &str) -> Option<Vec<Range<usize>>> {
    let gap = source.get(from..to)?.as_bytes();
    let mut dashes = Vec::new();
    let mut at = 0;
    while at < gap.len() {
        let rest = gap.get(at..).unwrap_or_default();
        if rest.starts_with(b"\\\n") {
            at += 2;
        } else if rest.first().is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        } else {
            let len = rest
                .iter()
                .position(u8::is_ascii_whitespace)
                .unwrap_or(rest.len());
            if rest.get(..len) != Some(b"-") {
                return None;
            }
            dashes.push(from + at..from + at + 1);
            at += len;
        }
    }
    Some(dashes)
}

/// The words the grammar took into `redirect` that the shell reads as
/// arguments of the command (see [`Lost`]): after the first file of a file
/// redirect, which the grammar reads each word after the operator as, and
/// after the delimiter of a here-document on the line it starts (`rm <<EOF
/// -rf ~`). None for any other redirect.
pub(super) fn lost_in<'t>(redirect: Node<'t>, source: &str) -> Vec<Node<'t>> {
    let mut cursor = redirect.walk();
    match redirect.kind() {
        kinds::FILE_REDIRECT => redirect
            .children_by_field_name("destination", &mut cursor)
            .skip(1)
            .filter(|word| !cut_off(*word, source) && !names_redirect(*word, source))
            .collect(),
        kinds::HEREDOC_REDIRECT => {
            let opened = redirect
                .named_children(&mut cursor)
                .find(|child| child.kind() == kinds::HEREDOC_START)
                .map(|start| start.end_position().row);
            let mut cursor = redirect.walk();
            redirect
                .children_by_field_name("argument", &mut cursor)
                .filter(|word| opened.is_some_and(|row| word.start_position().row <= row))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Whether `name`, a command's name, holds a wildcard the shell expands
/// (`./*`, `??`, `[r]m`): one outside quotes, an expansion and a backslash.
/// The program is then the first name it matches, only known when it runs.
pub(super) fn names_by_pattern(name: Node<'_>, source: &str) -> bool {
    let start = name.start_byte();
    let mut plain = unit::text(&name, source).as_bytes().to_vec();
    unit::for_each_node(name, |part| {
        if part.is_named()
            && !matches!(
                part.kind(),
                kinds::COMMAND_NAME | kinds::CONCATENATION | kinds::WORD
            )
        {
            let from = part.start_byte().saturating_sub(start);
            let to = part.end_byte().saturating_sub(start).min(plain.len());
            for byte in plain.get_mut(from..to).unwrap_or_default() {
                *byte = b'_';
            }
        }
    });
    let mut escaped = false;
    let mut unquoted = Vec::with_capacity(plain.len());
    for byte in plain {
        if escaped {
            escaped = false;
            unquoted.push(b'_');
        } else if byte == b'\\' {
            escaped = true;
        } else {
            unquoted.push(byte);
        }
    }
    unit::pattern(&String::from_utf8_lossy(&unquoted))
}

impl Walker<'_> {
    /// Whether the command at `node`, with the words after the file of a
    /// redirect (`lost`), holds a word the grammar cut apart (see
    /// [`Self::cut_in`]): its own nodes, and the redirects of the statement it
    /// is the body of, whose own text is not a gap.
    pub(super) fn cut_apart(&self, node: Node<'_>, lost: &[Range<usize>]) -> bool {
        let mut cursor = node.walk();
        let mut ranges: Vec<Range<usize>> = node
            .children(&mut cursor)
            .map(|child| child.byte_range())
            .collect();
        // The redirects of the statement it is the body of (kept as it was
        // entered: the parent of a node is found by a search from the root).
        if let Some((body, redirects)) = &self.statement_redirects {
            if *body == node.id() {
                ranges.extend(redirects.iter().cloned());
            }
        }
        ranges.extend(lost.iter().cloned());
        self.cut_in(ranges)
    }

    /// The ranges of the redirects of `statement`, and of their named parts:
    /// the redirect, and its file, which a word cut after it is not part of.
    pub(super) fn redirect_ranges(statement: Node<'_>) -> Vec<Range<usize>> {
        let mut cursor = statement.walk();
        let mut ranges = Vec::new();
        for redirect in statement
            .children(&mut cursor)
            .filter(|child| child.kind().ends_with("redirect"))
        {
            ranges.push(redirect.byte_range());
            let mut inner = redirect.walk();
            ranges.extend(
                redirect
                    .named_children(&mut inner)
                    .map(|child| child.byte_range()),
            );
        }
        ranges
    }

    /// [`Self::cut_in`] for the named parts of `node`, and of the redirects
    /// among them: the words of a statement, an assignment, an array, an
    /// `unset`, a `case` item, a test, an expansion.
    pub(super) fn cut_named(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let mut ranges = Vec::new();
        for child in node.named_children(&mut cursor) {
            ranges.push(child.byte_range());
            if child.kind().ends_with("redirect") {
                let mut inner = child.walk();
                ranges.extend(
                    child
                        .named_children(&mut inner)
                        .map(|part| part.byte_range()),
                );
            }
        }
        self.cut_in(ranges)
    }

    /// [`Self::cut_in`] for the parts of `node`: the words of a `for` or a
    /// `case`, the arguments of a declaration.
    pub(super) fn cut_children(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let ranges = node
            .children(&mut cursor)
            .map(|child| child.byte_range())
            .collect();
        self.cut_in(ranges)
    }

    /// Whether `ranges`, the nodes of a command in the line, show that the
    /// grammar cut a word in two: an escaped blank between two of them (it
    /// drops the blank, and the comment a `#` after it makes), or a backslash
    /// right after the end of one (a word is never over just before one). One
    /// pass over the gaps, with no model of what is quoted. A line
    /// continuation is no blank, and the line has none left to see.
    fn cut_in(&self, mut ranges: Vec<Range<usize>>) -> bool {
        ranges.sort_by_key(|range| range.start);
        let mut end = ranges.first().map_or(0, |range| range.start);
        for range in &ranges {
            if (range.start > end
                && self
                    .source
                    .get(end..range.start)
                    .is_some_and(gap_has_escaped_blank))
                || self.source.as_bytes().get(range.end) == Some(&b'\\')
            {
                return true;
            }
            end = end.max(range.end);
        }
        false
    }

    /// The program of `command`, which the cut of a word left with none
    /// (see [`cut_after`]), when a redirect on it holds words after its file
    /// (see [`Lost`]): the first of them that is no assignment is the
    /// program, taken out of them, and the rest are
    /// its arguments. An assignment among them is not read as one: the line
    /// is unknown. A program that is a pattern is only known when it runs.
    /// `None` when there is no such word.
    pub(super) fn lost_program(&mut self, command: Node<'_>) -> Option<Arg> {
        let source = self.source;
        let lost = self
            .lost
            .as_mut()
            .filter(|lost| lost.command == command.id())?;
        let mut unknown = false;
        // The words taken so far, dropped once at the end.
        let mut taken = 0;
        let program = loop {
            let (Some(word), Some(at)) = (lost.words.get(taken), lost.ranges.get(taken)) else {
                break None;
            };
            taken += 1;
            let written = source_text::slice(source, at.clone());
            if launch::is_assignment(written) {
                unknown = true;
                continue;
            }
            break Some(match word {
                Arg::Known(text) if text.contains(['*', '?', '[', '{']) => {
                    Arg::Unknown(text.clone())
                }
                word => word.clone(),
            });
        };
        lost.words.drain(..taken.min(lost.words.len()));
        lost.ranges.drain(..taken.min(lost.ranges.len()));
        if unknown {
            self.split.problem(Problem::Unknown);
        }
        program
    }
}
