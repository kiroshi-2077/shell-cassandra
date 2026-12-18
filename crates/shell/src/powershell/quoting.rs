//! Words that are a variable and a path (`$HOME\.ssh\id_rsa`), which the
//! grammar fails on, and the quotes that put them right so the line can be
//! read again.

use std::borrow::Cow;

use tree_sitter::Node;

use crate::powershell::kinds;

/// `text` with each bare word that is a variable followed by a path
/// (`$HOME\.ssh\id_rsa`, `$env:USERPROFILE/.aws`) put in double quotes, which
/// is what PowerShell reads it as: an expandable string. The grammar reads
/// such a word as a member access and loses the path, so without this a
/// line that names a key through a variable cannot be read.
///
/// Only a word of plain path characters after a name is wrapped, and only
/// where a word can begin (after white space, `(`, `,` or the `:` of
/// `-Path:`). Text the scan cannot follow with certainty (a here-string, a
/// subexpression in a string) leaves the whole line as written.
pub(super) fn variable_paths<'t>(
    text: &'t str,
    mut quoted: Option<&mut Vec<usize>>,
) -> Cow<'t, str> {
    if !text.contains(['\\', '/']) || !text.contains('$') {
        return Cow::Borrowed(text);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut changed = false;
    let mut at = 0;
    // Where the last backtick and the character it escapes end.
    let mut escaped = usize::MAX;
    while let Some(&c) = chars.get(at) {
        let previous = at.checked_sub(1).and_then(|before| chars.get(before));
        match c {
            // A here-string: its end is not one this scan reads.
            '@' if matches!(chars.get(at + 1), Some('\'' | '"')) => {
                return Cow::Borrowed(text);
            }
            '\'' => {
                let Some(end) = single_quoted(&chars, at) else {
                    return Cow::Borrowed(text);
                };
                out.extend(&chars[at..end]);
                at = end;
            }
            '"' => {
                let Some(end) = double_quoted(&chars, at) else {
                    return Cow::Borrowed(text);
                };
                out.extend(&chars[at..end]);
                at = end;
            }
            '`' => {
                out.push(c);
                out.extend(chars.get(at + 1));
                at += 2;
                escaped = at;
            }
            '<' if chars.get(at + 1) == Some(&'#') => {
                // A block comment runs to `#>`.
                let Some(end) = (at + 2..chars.len().saturating_sub(1))
                    .find(|&i| chars[i] == '#' && chars[i + 1] == '>')
                else {
                    return Cow::Borrowed(text);
                };
                out.extend(&chars[at..end + 2]);
                at = end + 2;
            }
            '#' if previous.is_none_or(|p| p.is_whitespace() || matches!(p, ';' | '(' | '{')) => {
                // A line comment runs to the end of the line.
                let end = (at..chars.len())
                    .find(|&i| chars[i] == '\n')
                    .unwrap_or(chars.len());
                out.extend(&chars[at..end]);
                at = end;
            }
            // What a backtick escapes is part of the word it is in: after an
            // escaped space (``echo` $HOME\x``) a `$` is no word of its own.
            '$' if escaped != at
                && previous.is_none_or(|p| p.is_whitespace() || matches!(p, '(' | ',' | ':')) =>
            {
                if let Some(end) = variable_word(&chars, at) {
                    if let Some(quoted) = quoted.as_deref_mut() {
                        quoted.push(out.len());
                    }
                    out.push('"');
                    out.extend(&chars[at..end]);
                    if let Some(quoted) = quoted.as_deref_mut() {
                        quoted.push(out.len());
                    }
                    out.push('"');
                    changed = true;
                    at = end;
                } else {
                    out.push(c);
                    at += 1;
                }
            }
            _ => {
                out.push(c);
                at += 1;
            }
        }
    }
    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether every word [`variable_paths`] put in quotes, whose quotes are at
/// `quoted` in the text `tree` is the reading of, is a command's argument in
/// `tree`: a string that is a whole word of the arguments, not a part of an
/// expression, of a subexpression or of an array.
pub(super) fn quoted_arguments(tree: &tree_sitter::Tree, quoted: &[usize]) -> bool {
    // The opening quotes are every other one.
    quoted.iter().step_by(2).all(|&at| {
        let at_quote = tree.root_node().descendant_for_byte_range(at, at);
        std::iter::successors(at_quote, Node::parent)
            .find(|node| node.kind() == kinds::STRING_LITERAL)
            .is_some_and(|string| {
                [
                    kinds::UNARY_EXPRESSION,
                    kinds::ARRAY_LITERAL_EXPRESSION,
                    kinds::COMMAND_ELEMENTS,
                ]
                .iter()
                .try_fold(string, |below, kind| {
                    below.parent().filter(|above| above.kind() == *kind)
                })
                .is_some()
            })
    })
}

/// Where the single-quoted string that opens at `at` ends (after its closing
/// quote); `''` inside is a quote.
fn single_quoted(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    while let Some(&c) = chars.get(i) {
        if c == '\'' {
            if chars.get(i + 1) == Some(&'\'') {
                i += 2;
                continue;
            }
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// Where the double-quoted string that opens at `at` ends. A backtick
/// escapes, `""` is a quote; a `$(` inside is a subexpression with quotes of
/// its own, which is not followed, so the scan gives up on it.
fn double_quoted(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    while let Some(&c) = chars.get(i) {
        match c {
            '`' => i += 2,
            '$' if chars.get(i + 1) == Some(&'(') => return None,
            '"' => {
                if chars.get(i + 1) == Some(&'"') {
                    i += 2;
                } else {
                    return Some(i + 1);
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Where a word of the form `$name\path` that begins at `at` ends, when it is
/// one: a variable name (`$HOME`, `$env:USERPROFILE`, `${HOME}`), a `\` or
/// `/` right after it, and plain path characters up to a character that ends
/// a word. `None` for anything else: a variable alone, a member access, a
/// word with another expansion, a quote or a backtick in it.
pub(super) fn variable_word(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    if chars.get(i) == Some(&'{') {
        let close = (i + 1..chars.len()).find(|&j| chars[j] == '}')?;
        if chars[i + 1..close]
            .iter()
            .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':')))
        {
            return None;
        }
        i = close + 1;
    } else {
        let start = i;
        while chars
            .get(i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
        {
            i += 1;
        }
        if i == start || chars[start..i].ends_with(&[':']) {
            return None;
        }
    }
    if !matches!(chars.get(i), Some('\\' | '/')) {
        return None;
    }
    while let Some(&c) = chars.get(i) {
        if c.is_whitespace() || matches!(c, ';' | '|' | '&' | ')' | '}' | ',') {
            break;
        }
        // A backtick escapes the next character, a space included.
        if c == '`' {
            if chars
                .get(i + 1)
                .is_some_and(|next| !matches!(next, '\n' | '\r'))
            {
                i += 2;
                continue;
            }
            return None;
        }
        if matches!(c, '$' | '\'' | '"' | '(' | '{' | '<' | '>' | '@') {
            return None;
        }
        i += 1;
    }
    Some(i)
}
