//! Where Ruby holds a character its grammar's scanner reads by the C library
//! of the host (see [`super::ruby()`], which counts them).
//!
//! tree-sitter-ruby's scanner asks the C library whether a character is a
//! space (`iswspace`), a letter (`iswalpha`, `iswupper`, `iswlower`), a letter
//! or a digit (`iswalnum`) or a digit (`iswdigit`), and the libraries disagree
//! past ASCII: glibc's and Apple's C locale class no other character, musl's
//! and Microsoft's class Unicode's, each by its own table, and Microsoft's
//! reads a character past U+FFFF by its low 16 bits. The same code could then
//! be read one way on one host and another way on the next, so code that holds
//! a character past ASCII where the scanner asks of it is not read. The
//! places it asks, in `src/scanner.c` of tree-sitter-ruby 0.23.1:
//!
//! - in code, after a `\`, and after a `&`, a `*` and a `**`, whether the
//!   character is a space (`scan_whitespace` and the operators): [`in_code`];
//! - in code, after a `-`, whether it is a digit; and after `<<`, `<<-` and
//!   `<<~`, whether the unquoted word of a heredoc starts with a letter, a
//!   digit or `_`, and goes on for as long as it does: [`in_code`];
//! - in code, at the start of a word, whether it is a letter or an upper
//!   case one, and through it whether each is a letter or a digit, to see
//!   whether a `:` or a `!` follows (a hash key `é:`, a method's name
//!   `é!`): [`word`];
//! - in a string, a symbol, a regular expression, a command string, a `%`
//!   literal and a heredoc that reads `#{…}`, after `#$`, `#$-`, `#@` and
//!   `#@@`, whether the character is a letter, a digit or a name's (a
//!   variable interpolated, `"#$é"`): [`interpolated`];
//! - in a `%w`, `%W`, `%i` or `%I` literal, whether a character is a space,
//!   which cuts a word: [`blank_at`];
//! - right after the end of a regular expression, whether a character is a
//!   lower case letter, which is a flag: [`after_regex`].
//!
//! A character past ASCII anywhere else (a string's text, a comment, a name
//! not followed by `:` or `!`, a `%` literal's delimiter, which the scanner
//! reads as one it does not know) is read as its ASCII twin is, whatever the
//! host. Where the scan cannot tell what the text is, every character past
//! ASCII counts (see [`super::ruby()`]).

use super::host::blank;

/// Whether the character that starts at byte `at` of `code` is a space or a
/// blank past ASCII that some C library reads as one (see [`blank`]). `at`
/// follows an ASCII byte or a character, so it is where one starts.
pub(super) fn blank_at(code: &str, at: usize) -> bool {
    code.get(at..)
        .and_then(|rest| rest.chars().next())
        .is_some_and(blank)
}

/// Whether the byte at `at` of `text` is one of a character past ASCII.
fn past_ascii(text: &[u8], at: usize) -> bool {
    text.get(at).is_some_and(|&byte| byte >= 0x80)
}

/// How many characters of `code` past ASCII the scanner asks about at the
/// byte at `at`, in code: right after a `\` (past a `\r` there too), a `&`,
/// a `*` (a blank), a `-` (any, as a digit may be one) and a `<<`, `<<-` or
/// `<<~` (any: the word of a heredoc).
pub(super) fn in_code(code: &str, at: usize) -> usize {
    let text = code.as_bytes();
    let asked = match text.get(at) {
        Some(b'\\') => {
            let after = at + 1 + usize::from(text.get(at + 1) == Some(&b'\r'));
            blank_at(code, after)
        }
        Some(b'&' | b'*') => blank_at(code, at + 1),
        Some(b'-') => past_ascii(text, at + 1),
        Some(b'<') if text.get(at + 1) == Some(&b'<') => {
            let start = at + 2 + usize::from(matches!(text.get(at + 2), Some(b'-' | b'~')));
            past_ascii(text, start)
        }
        _ => false,
    };
    usize::from(asked)
}

/// How many characters past ASCII the scanner asks about where a literal that
/// reads `#{…}` holds a `#` at `at`: after `#$`, `#$-`, `#@` and `#@@`.
pub(super) fn interpolated(text: &[u8], at: usize) -> usize {
    let asked = match text.get(at + 1) {
        Some(b'$') => {
            let start = at + 2 + usize::from(text.get(at + 2) == Some(&b'-'));
            past_ascii(text, start)
        }
        Some(b'@') => {
            let start = at + 2 + usize::from(text.get(at + 2) == Some(&b'@'));
            past_ascii(text, start)
        }
        _ => false,
    };
    usize::from(asked)
}

/// How many characters past ASCII the scanner asks about right after the
/// regular expression that ends before `at`: the first character past its
/// flags (`/a/i`), which it asks of whether it is a lower case letter.
pub(super) fn after_regex(text: &[u8], at: usize) -> usize {
    let flags = text
        .get(at..)
        .unwrap_or_default()
        .iter()
        .take_while(|byte| byte.is_ascii_lowercase())
        .count();
    usize::from(past_ascii(text, at + flags))
}

/// Where the line that holds `at` ends (at its line feed or carriage return,
/// or the end of the text), and whether the text from `at` to there, but the
/// spaces and tabs that end it, ends with `word`: where the grammar reads a
/// heredoc's end again (after a variable a `#$` or a `#@` interpolates), the
/// heredoc ends only if that is so.
pub(super) fn line_ends_with(text: &[u8], at: usize, word: &[u8]) -> (usize, bool) {
    let rest = text.get(at..).unwrap_or_default();
    let length = rest
        .iter()
        .position(|&byte| byte == b'\n' || byte == b'\r')
        .unwrap_or(rest.len());
    let line = &rest[..length];
    let trimmed = line
        .iter()
        .rposition(|&byte| !matches!(byte, b' ' | b'\t'))
        .map_or(&line[..0], |last| &line[..=last]);
    (at + length, trimmed.ends_with(word))
}

/// How many characters past ASCII the scanner asks about in the word of
/// `text` from `start` to `end`: whether a `:` or a `!` follows the word as
/// the scanner reads it, which it reads as far as its C library classes the
/// characters as letters and digits. One word, two readings, only when it
/// holds a character past ASCII and ends at a `:` (not a `::`) or a `!` (not
/// a `!=`).
pub(super) fn word(text: &[u8], start: usize, end: usize) -> usize {
    let holds = text
        .get(start..end)
        .unwrap_or_default()
        .iter()
        .any(|&byte| byte >= 0x80);
    let ends = match text.get(end) {
        Some(b':') => text.get(end + 1) != Some(&b':'),
        Some(b'!') => text.get(end + 1) != Some(&b'='),
        _ => false,
    };
    usize::from(holds && ends)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_asks_of_a_blank_after_a_backslash_an_ampersand_and_a_star() {
        assert_eq!(in_code("\\\u{3000}", 0), 1);
        assert_eq!(in_code("\\\r\u{3000}", 0), 1);
        assert_eq!(in_code("&\u{a0}", 0), 1);
        assert_eq!(in_code("*\u{2028}", 0), 1);
        assert_eq!(in_code("**\u{3000}", 1), 1);
        // A letter is no space on any host.
        assert_eq!(in_code("\\\u{e9}", 0), 0);
        assert_eq!(in_code("&\u{e9}", 0), 0);
        assert_eq!(in_code("*\u{e9}", 0), 0);
        assert_eq!(in_code("*\u{1f389}", 0), 0);
        // A character past U+FFFF whose low 16 bits are a space is one to
        // Microsoft's library.
        assert_eq!(in_code("&\u{10020}", 0), 1);
    }

    #[test]
    fn code_asks_of_any_character_after_a_minus_and_a_heredoc_start() {
        assert_eq!(in_code("-\u{e9}", 0), 1);
        assert_eq!(in_code("-\u{663}", 0), 1);
        assert_eq!(in_code("<<\u{e9}", 0), 1);
        assert_eq!(in_code("<<-\u{e9}", 0), 1);
        assert_eq!(in_code("<<~\u{e9}", 0), 1);
        assert_eq!(in_code("<<~'\u{e9}'", 0), 0);
        assert_eq!(in_code("<<\"\u{e9}\"", 0), 0);
        assert_eq!(in_code("<\u{e9}", 0), 0);
        assert_eq!(in_code("<<A", 0), 0);
        assert_eq!(in_code("-a", 0), 0);
        assert_eq!(in_code("a\u{e9}", 0), 0);
    }

    #[test]
    fn a_short_interpolation_asks_of_the_character_after_its_sigil() {
        let asked = |text: &str| interpolated(text.as_bytes(), 0);
        assert_eq!(asked("#$\u{e9}"), 1);
        assert_eq!(asked("#$-\u{e9}"), 1);
        assert_eq!(asked("#@\u{e9}"), 1);
        assert_eq!(asked("#@@\u{e9}"), 1);
        assert_eq!(asked("#$a\u{e9}"), 0);
        assert_eq!(asked("#@a\u{e9}"), 0);
        assert_eq!(asked("#\u{e9}"), 0);
        assert_eq!(asked("#{\u{e9}"), 0);
        assert_eq!(asked("#$"), 0);
        assert_eq!(asked("#@@"), 0);
        assert_eq!(asked("#$-"), 0);
        assert_eq!(interpolated(b"a#@\xc3\xa9", 1), 1);
    }

    #[test]
    fn a_regular_expression_asks_of_the_character_after_its_flags() {
        let asked = |text: &str, at: usize| after_regex(text.as_bytes(), at);
        assert_eq!(asked("/a/\u{e9}", 3), 1);
        assert_eq!(asked("/a/im\u{e9}", 3), 1);
        assert_eq!(asked("/a/ \u{e9}", 3), 0);
        assert_eq!(asked("/a/I\u{e9}", 3), 0);
        assert_eq!(asked("/a/", 3), 0);
        assert_eq!(asked("/a/i", 4), 0);
        assert_eq!(asked("/a/", 9), 0);
    }

    #[test]
    fn a_word_with_a_character_past_ascii_asks_where_a_colon_or_a_bang_ends_it() {
        let asked = |text: &str| word(text.as_bytes(), 0, text.find([':', '!']).unwrap_or(0));
        assert_eq!(asked("caf\u{e9}: 1"), 1);
        assert_eq!(asked("caf\u{e9}:1"), 1);
        assert_eq!(asked("\u{e9}!"), 1);
        assert_eq!(asked("a\u{e9}b!x"), 1);
        assert_eq!(asked("caf\u{e9}::A"), 0);
        assert_eq!(asked("caf\u{e9}!= 1"), 0);
        assert_eq!(asked("cafe: 1"), 0);
        assert_eq!(asked("cafe!"), 0);
        assert_eq!(word("caf\u{e9}?".as_bytes(), 0, 5), 0);
        assert_eq!(word("caf\u{e9}".as_bytes(), 0, 5), 0);
        assert_eq!(word("caf\u{e9} :".as_bytes(), 0, 5), 0);
        assert_eq!(word(b"a:", 5, 9), 0);
    }
}
