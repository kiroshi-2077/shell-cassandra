//! Where a cmd line goes on or ends: carets, line breaks, labels and `rem`
//! comments.

use tree_sitter::Node;

use super::find_unquoted;
use crate::cmd::kinds;
use crate::unit;

/// The characters that end the name of a built-in command where the line goes
/// on (`rem.x`, `rem/x`, `cd..`, `echo(x`): cmd takes the name before them.
pub(super) const REM_ENDS: &[char] = &['.', '\\', ':', '+', '/', '[', ']', ',', ';', '=', '('];

/// The characters that may make a line more than a label, a comment or a `rem`
/// (see [`Walker::skipped`]): a quote, a variable, an operator, a parenthesis,
/// a `'VBS` marker.
pub(super) const MORE_THAN_SKIPPED: [char; 9] = ['"', '%', '&', '|', '<', '>', '(', ')', '\''];

/// The characters that end a command's name as a space does.
pub(super) const DELIMITERS: &[char] = &[',', ';', '='];

/// Whether the pieces of `source` that end at `end` and start at `start`
/// touch, as cmd reads them: nothing between them, or a `^` and a line
/// break, which joins the next line and escapes its first character, so
/// the word goes on (`r^<LF>d` is `rd`). The grammar may take the `^` into
/// the piece before it, which is then the last character of that piece.
pub(super) fn touches(source: &str, end: usize, start: usize) -> bool {
    if end == start {
        return true;
    }
    let Some(before) = source.get(..start) else {
        return false;
    };
    let Some(caret) = before
        .strip_suffix("\r\n")
        .or_else(|| before.strip_suffix('\n'))
        .and_then(|line| line.strip_suffix('^'))
    else {
        return false;
    };
    // The caret escapes the line break, not another caret, and ends the
    // piece before or follows it.
    let escapes = caret.len() - caret.trim_end_matches('^').len();
    escapes % 2 == 0 && (caret.len() == end || caret.len() + 1 == end)
}

/// Whether the text of `source` at `end`, where a word ends, is a `^` and a
/// line break and then a space or a tab: the grammar may have taken the `^`
/// into the word, so the one before `end` counts too.
pub(super) fn blank_after_join(source: &str, end: usize) -> bool {
    let join = |text: &str| {
        text.strip_prefix('^')
            .and_then(|rest| {
                rest.strip_prefix("\r\n")
                    .or_else(|| rest.strip_prefix('\n'))
            })
            .is_some_and(|rest| rest.starts_with([' ', '\t']))
    };
    source.get(end..).is_some_and(join)
        || source
            .get(end.saturating_sub(1)..)
            .is_some_and(|text| join(text) && source[..end].ends_with('^'))
}

/// The first line of `text`: to the first line break that no `^` joins to the
/// next line (a `^` before it escapes this one, so the break ends the line).
pub(super) fn first_line(text: &str) -> &str {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '^' => {
                // The escaped character, a line break joined to the next line
                // among them, is part of this one.
                if let Some((_, '\r')) = chars.next() {
                    chars.next();
                }
            }
            '\n' => return &text[..at],
            _ => {}
        }
    }
    text
}

/// Whether `text`, the lines a caret joins, are one line to cmd and the
/// grammar alike: every line break in it follows a `^` that joins the next
/// line (but the one the text may end with), and none of them is followed by
/// a caret, a line break or a `%`, which the caret before it escapes, or may.
pub(super) fn one_line(text: &str) -> bool {
    let mut rest = text;
    while let Some((line, next)) = joined_split(rest) {
        if line.contains(['\r', '\n']) || next.starts_with(['\r', '\n', '^', '%']) {
            return false;
        }
        rest = next;
    }
    !rest.trim_end_matches(['\r', '\n']).contains(['\r', '\n'])
}

/// The text of `text` after the first `^` that a line break follows, which
/// joins the next line to it (a `^` before it escapes this one, so the break
/// is a line's end).
pub(super) fn joined_rest(text: &str) -> Option<&str> {
    joined_split(text).map(|(_, rest)| rest)
}

/// [`joined_rest`], with the text before the `^` that joins too.
pub(super) fn joined_split(text: &str) -> Option<(&str, &str)> {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        if c != '^' {
            continue;
        }
        let rest = &text[at + 1..];
        match rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
        {
            Some(rest) => return Some((&text[..at], rest)),
            None => {
                chars.next();
            }
        }
    }
    None
}

/// Whether `text`, a label or a `::` comment, holds what makes it more
/// than a label when cmd runs it as a command: an `&`, `|`, `<` or `>`
/// outside double quotes and not escaped with a `^`, a `%` anywhere (a
/// variable may hold any of them), or a `^` at the end, or before a line
/// break inside (the grammar reads the break as a space after it), that joins
/// the next line to it.
pub(super) fn holds_more(text: &str) -> bool {
    let text = text.trim_end_matches(['\r', '\n']);
    let carets = text.len() - text.trim_end_matches('^').len();
    text.contains('%')
        || carets % 2 == 1
        || text.contains("^\n")
        || text.contains("^\r\n")
        || find_unquoted(text, |c| matches!(c, '&' | '|' | '<' | '>')).is_some()
}

/// Whether `text`, a comment the grammar reads, is the `rem` command the
/// guard trusts: `rem`, with or without an `@`, in any case, then a space,
/// a tab or the end of the line, as the grammar reads one. cmd takes more
/// spellings, which the guard judges as text cmd runs.
pub(super) fn is_rem(text: &str) -> bool {
    let rest = text.strip_prefix('@').unwrap_or(text);
    rest.get(..3)
        .is_some_and(|head| head.eq_ignore_ascii_case("rem"))
        && matches!(rest.as_bytes().get(3), None | Some(b' ' | b'\t'))
}

/// Whether `node`, a comment, follows a label in a `( … )` block: cmd runs
/// the line after a label there as a command, even one that starts with
/// `::`.
pub(super) fn after_label(node: Node<'_>, source: &str) -> bool {
    node.parent()
        .is_some_and(|parent| parent.kind() == kinds::PARENTHESIZED)
        && node.prev_named_sibling().is_some_and(|before| {
            before.kind() == kinds::LABEL
                || (before.kind() == kinds::COMMENT && unit::text(&before, source).starts_with(':'))
        })
}
