//! The heredocs of Ruby code: where one starts and where its body ends.

use crate::scan::{host_ruby, Next};

use super::names::{ruby_name_end, ruby_space};
use super::state::{Heredoc, Rb, RubyScan};
use super::MAX_HEREDOC_WORD;

/// The heredoc `<<` at `at` starts in Ruby `text`, if it is one: its word,
/// whether its end may be indented, whether it reads `#{…}`, and where the
/// start ends. `Err` for one the grammar's scanner cannot hold (a word not
/// in ASCII, too long, empty and quoted, or a quoted word a line's end
/// cuts).
pub(super) fn ruby_heredoc(text: &[u8], at: usize) -> Option<Result<(Heredoc, usize), ()>> {
    let mut end = at + 2;
    let indent = matches!(text.get(end), Some(b'-' | b'~'));
    if indent {
        end += 1;
    }
    let quote = text.get(end).copied().filter(|b| b"'\"`".contains(b));
    let word = if let Some(quote) = quote {
        let start = end + 1;
        let close = text[start..]
            .iter()
            .position(|&b| b == quote || b == b'\n')
            .map(|found| start + found);
        let Some(close) = close.filter(|close| text[*close] == quote) else {
            return Some(Err(()));
        };
        end = close + 1;
        &text[start..close]
    } else {
        let start = end;
        end = ruby_name_end(text, start);
        if end == start {
            return None;
        }
        &text[start..end]
    };
    if word.is_empty() || word.len() > MAX_HEREDOC_WORD || !word.is_ascii() {
        return Some(Err(()));
    }
    let heredoc = Heredoc {
        word: word.to_vec(),
        indent,
        interp: quote != Some(b'\''),
    };
    Some(Ok((heredoc, end)))
}

/// Where the embedded document `=begin` starts at `at` (a line's start)
/// ends, or `None` when it ends at another place for tree-sitter-ruby than
/// for Ruby, or starts one Ruby does not. The grammar's comment is `=begin`, the rest of the line,
/// and then anything up to the first `=end` there is, wherever it stands (in
/// a line, after spaces and stars: `x=end`, `  =end`, `*=end`, `=endx`) and
/// the rest of that line. Ruby ends a document only at a line that starts
/// with `=end` and then has white space or ends, and starts one only at
/// `=begin` and white space or the end. Where the two ends differ, what is
/// between them is a string or a comment to the grammar and code to Ruby.
pub(super) fn ruby_doc_end(text: &[u8], at: usize) -> Option<usize> {
    if !text.get(at + 6).is_none_or(|&b| ruby_space(b)) {
        return None;
    }
    let Some(newline) = text[at..].iter().position(|&b| b == b'\n') else {
        return Some(at + 6);
    };
    let body = at + newline + 1;
    let grammar = text[body..]
        .windows(4)
        .position(|word| word == b"=end")
        .map(|found| body + found);
    let mut ruby = None;
    let mut line = body;
    loop {
        if text[line..].starts_with(b"=end") && text.get(line + 4).is_none_or(|&b| ruby_space(b)) {
            ruby = Some(line);
            break;
        }
        match text[line..].iter().position(|&b| b == b'\n') {
            Some(found) => line += found + 1,
            None => break,
        }
    }
    // Both ends are the same, or neither is: a document to the end of the
    // code. What stands in it is read once, the next `=begin` in it is text.
    // A document that never ends and holds another `=begin` at a line's
    // start is not read: the scanner of the grammar goes over it again from
    // each of them, and Ruby has a syntax error there, so nothing runs.
    if ruby.is_none()
        && grammar.is_none()
        && text[body..]
            .split(|&b| b == b'\n')
            .any(|line| line.starts_with(b"=begin") && line.get(6).is_none_or(|&b| ruby_space(b)))
    {
        return None;
    }
    (grammar == ruby).then_some(ruby.map_or(text.len(), |end| end + 4))
}

/// Whether the line that holds the `#` at `at` in a heredoc's body ends with
/// the heredoc's `word` (see [`host_ruby::line_ends_with`]), read once for
/// each line: where the line ends is kept, and the answer with it.
pub(super) fn heredoc_word_line(scan: &mut RubyScan, text: &[u8], at: usize, word: &[u8]) -> bool {
    match scan.word_line {
        Some((line_end, ends)) if at < line_end => ends,
        _ => {
            let (line_end, ends) = host_ruby::line_ends_with(text, at, word);
            scan.word_line = Some((line_end, ends));
            ends
        }
    }
}

/// Whether a heredoc ends at `at`, as tree-sitter-ruby's scanner ends one.
pub(super) enum End {
    /// Its word, then spaces or tabs, then a line's end or the code's: the
    /// body ends where the word does.
    Ends(usize),
    /// Its word and then something else, which the grammar's scanner may
    /// read as its end too (its word again, a carriage return).
    Unsure,
    /// Not its word.
    Not,
}

/// Whether the heredoc whose word is `word` ends at `at` in `text`.
pub(super) fn heredoc_end(text: &[u8], at: usize, word: &[u8]) -> End {
    if !text[at..].starts_with(word) {
        return End::Not;
    }
    let end = at + word.len();
    let mut after = end;
    while after < text.len() && matches!(text[after], b' ' | b'\t') {
        after += 1;
    }
    match text.get(after) {
        None | Some(b'\n') => End::Ends(end),
        // A carriage return and a line feed end it as a line feed does.
        Some(b'\r') if text.get(after + 1) == Some(&b'\n') => End::Ends(end),
        Some(_) => End::Unsure,
    }
}

/// The heredoc on top of `scan` has ended: the next one's body starts on
/// the next line.
pub(super) fn heredoc_ended(scan: &mut RubyScan) {
    if scan.queue.is_empty() {
        scan.next = Next::Operator;
    } else {
        let next = scan.queue.remove(0);
        scan.push(Rb::Heredoc(next, false));
    }
}

/// tree-sitter-ruby's scanner reads a heredoc's end again where it reads
/// its text again: after a `#{…}` field and after an escape. Where its word
/// stands there, the heredoc ends as the grammar ends it, or the scan is
/// unsure.
pub(super) fn restart_heredoc(scan: &mut RubyScan, text: &[u8], at: &mut usize) {
    let Some(Rb::Heredoc(index, _)) = scan.top() else {
        return;
    };
    let Some(heredoc) = scan.heredocs.get(index) else {
        return;
    };
    let ends = heredoc_end(text, *at, &heredoc.word);
    match ends {
        End::Ends(end) => {
            scan.pop();
            *at = end;
            heredoc_ended(scan);
        }
        End::Unsure => {
            scan.doubt(text, *at);
            scan.unsure_to_end = true;
        }
        End::Not => {}
    }
}
