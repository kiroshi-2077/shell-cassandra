//! Whether one pattern part matches one name, under the POSIX, PowerShell and cmd rules.

use super::git::NameShape;
use super::tokens::{cases, tokens, tokens_in, Token};
use super::{Case, Dotglob};
use crate::Flavour;

/// Whether the cmd pattern `pattern` (or, without its trailing dots and
/// spaces, which are not part of a name) can match one of `names`; `dos`
/// reads cmd's own `<`, `>` and `"` as wildcards.
pub(super) fn can_match_cmd<'a>(
    pattern: &str,
    names: impl Iterator<Item = &'a &'a str> + Clone,
    shapes: &[NameShape],
    dos: bool,
) -> bool {
    let trimmed = pattern.trim_end_matches(['.', ' ']);
    [pattern, trimmed].iter().any(|pattern| {
        if pattern.is_empty() {
            return false;
        }
        let (tokens, optional) = cmd_tokens(pattern, dos);
        names
            .clone()
            .any(|name| matches_cmd(&tokens, &optional, name))
            || shapes.iter().any(|shape| {
                matches_by(&tokens, &optional, shape.len(), &|at, token| {
                    shape[at].iter().any(|c| token.takes(*c, Case::Folded))
                })
            })
    })
}

/// The tokens of a cmd pattern and which of them can match nothing: a `?` in
/// a run at the end or just before a `.`, a `.` followed by `*` or `?`
/// (cmd's DOS dot, which can match nothing at the end of a name; any such dot
/// is taken to, to err to Risky), and cmd's own `>` and `"` anywhere.
pub(super) fn cmd_tokens(pattern: &str, dos: bool) -> (Vec<Token>, Vec<bool>) {
    let tokens = tokens_in(pattern, Flavour::Windows, false, dos);
    let mut optional: Vec<bool> = tokens
        .iter()
        .map(|token| matches!(token, Token::DosAny | Token::DosDot))
        .collect();
    let wild = |token: &Token| matches!(token, Token::Star | Token::Any | Token::DosAny);
    // The tail of wildcards at the end, and the dot before it.
    let tail = tokens
        .iter()
        .rposition(|token| !wild(token))
        .map_or(0, |at| at + 1);
    optional[tail..].fill(true);
    if tail > 0 && tokens[tail - 1] == Token::Literal('.') {
        optional[tail - 1] = true;
    }
    for (at, token) in tokens.iter().enumerate() {
        if *token == Token::Literal('.') {
            if matches!(tokens.get(at + 1), Some(Token::Star | Token::Any)) {
                optional[at] = true;
            }
            let run = tokens[..at]
                .iter()
                .rev()
                .take_while(|token| matches!(token, Token::Any | Token::DosAny))
                .count();
            optional[at - run..at].fill(true);
        }
    }
    (tokens, optional)
}

/// Whether the cmd pattern given as `tokens` (see [`cmd_tokens`]) matches
/// `name`, with no case and with the leading dot open to wildcards.
pub(super) fn matches_cmd(tokens: &[Token], optional: &[bool], name: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    matches_by(tokens, optional, name.len(), &|at, token| {
        token.takes(name[at], Case::Folded)
    })
}

/// Whether `tokens` can match a name of `len` characters, where
/// `takes(at, token)` says whether the token (not a `*`) takes the character
/// at position `at`. A token marked in `optional` can also match nothing. The
/// name is read position by position, so a position that can be any of
/// several characters is asked once.
pub(super) fn matches_by(
    tokens: &[Token],
    optional: &[bool],
    len: usize,
    takes: &dyn Fn(usize, &Token) -> bool,
) -> bool {
    let mut start = vec![false; tokens.len() + 1];
    start[0] = true;
    run(tokens, optional, start, len, takes)[tokens.len()]
}

/// The token positions `tokens` can stand at after reading a name of `len`
/// characters (see [`matches_by`]), from the positions marked in `states`.
pub(super) fn run(
    tokens: &[Token],
    optional: &[bool],
    marks: Vec<bool>,
    len: usize,
    takes: &dyn Fn(usize, &Token) -> bool,
) -> Vec<bool> {
    run_at(tokens, optional, marks, len, |position, at| {
        takes(position, &tokens[at])
    })
}

/// As [`run`], where `takes(position, at)` says whether the token at `at`
/// (not a `*`) takes the character at `position`. Only the positions that
/// are live are visited, so a long pattern of which little is live costs
/// little for each character.
pub(super) fn run_at(
    tokens: &[Token],
    optional: &[bool],
    mut marks: Vec<bool>,
    len: usize,
    takes: impl Fn(usize, usize) -> bool,
) -> Vec<bool> {
    let mut live: Vec<usize> = (0..marks.len()).filter(|at| marks[*at]).collect();
    settle(tokens, optional, &mut marks, &mut live);
    let mut next_marks = vec![false; marks.len()];
    let mut next_live = Vec::new();
    for position in 0..len {
        for &at in &live {
            let Some(token) = tokens.get(at) else {
                continue;
            };
            let to = if *token == Token::Star {
                at
            } else if takes(position, at) {
                at + 1
            } else {
                continue;
            };
            if !next_marks[to] {
                next_marks[to] = true;
                next_live.push(to);
            }
        }
        settle(tokens, optional, &mut next_marks, &mut next_live);
        for &at in &live {
            marks[at] = false;
        }
        std::mem::swap(&mut marks, &mut next_marks);
        std::mem::swap(&mut live, &mut next_live);
        next_live.clear();
    }
    marks
}

/// Marks, and adds to `live`, every position reached from a live one by
/// skipping tokens that can match nothing (a `*`, or one marked in
/// `optional`).
pub(super) fn settle(
    tokens: &[Token],
    optional: &[bool],
    marks: &mut [bool],
    live: &mut Vec<usize>,
) {
    let mut next = 0;
    while let Some(&from) = live.get(next) {
        next += 1;
        let mut at = from;
        while at < tokens.len() && (tokens[at] == Token::Star || optional[at]) && !marks[at + 1] {
            marks[at + 1] = true;
            live.push(at + 1);
            at += 1;
        }
    }
}

/// Whether the pattern part `pattern` matches the file name `name`.
///
/// `*` is any run of characters, `?` is one character, and `[...]` is one
/// character of a class (`a-z` is a range; a `]` first in the class is
/// itself). A `[` with no `]` after it is just a `[`. A part never holds a
/// separator, so neither does a name.
///
/// `flavour` says how the pattern is read and how names compare:
/// - `Posix`: `[!x]` and `[^x]` are any other character, and names compare
///   with case.
/// - `Windows`: PowerShell has no negation, so `!` and `^` are members of the
///   class; a backtick makes the next character itself (`` `* `` is a star);
///   names compare without case, by the Unicode lower and upper case of each
///   character, so that `ı` and `İ` count as an `i`.
///
/// `hidden` says whether a wildcard can match a name's leading dot, as
/// PowerShell and cmd wildcards do. When it is `false`, the POSIX rule holds:
/// a name that starts with `.` is matched only by a pattern that starts with
/// a literal `.`.
#[must_use]
pub fn matches(pattern: &str, name: &str, flavour: Flavour, hidden: bool) -> bool {
    matches_case(pattern, name, flavour, hidden.into(), Case::Sensitive)
}

/// As [`matches()`], with names compared without case on POSIX too when
/// `fold` (`find -iname`, `-ipath`).
#[must_use]
pub fn matches_ignoring_case(pattern: &str, name: &str, flavour: Flavour, hidden: bool) -> bool {
    matches_case(pattern, name, flavour, hidden.into(), Case::Folded)
}

/// As [`matches()`] on POSIX, for a name that may be stored in other cases:
/// whether the pattern, compared with case, matches the name with any of its
/// characters in its lower or upper case, as a file system that ignores case
/// may hold it. A character is taken when the pattern takes it, its lower
/// case or its upper case, each read with case: `[!R]ules.md` matches
/// `rules.md`, which a fold of both would refuse. On Windows names compare
/// without case, as in [`matches()`].
#[must_use]
pub fn matches_in_any_case(pattern: &str, name: &str, flavour: Flavour, hidden: bool) -> bool {
    if flavour == Flavour::Windows {
        return matches_case(pattern, name, flavour, hidden.into(), Case::Folded);
    }
    let name: Vec<char> = name.chars().collect();
    [false, true].iter().any(|&zsh| {
        let tokens = tokens(pattern, flavour, zsh);
        matches_tokens(&tokens, &name, hidden.into(), |token, c| {
            let (lower, upper) = cases(c);
            let takes = |c: char| token.takes(c, Case::Sensitive);
            takes(c) || takes(lower) || takes(upper)
        })
    })
}

/// [`matches()`], with names compared without case when `fold` or on
/// Windows.
pub(super) fn matches_case(
    pattern: &str,
    name: &str,
    flavour: Flavour,
    dotglob: Dotglob,
    case: Case,
) -> bool {
    let case = case.on(flavour);
    // `[.x.]` and `[=x=]` are elements in bash and plain members in zsh, and
    // a pattern on POSIX may be read by either: it matches when either
    // reading of it does.
    let name: Vec<char> = name.chars().collect();
    let readings: &[bool] = if case.is_folded() {
        &[false]
    } else {
        &[false, true]
    };
    readings.iter().any(|&zsh| {
        let tokens = tokens(pattern, flavour, zsh);
        matches_tokens(&tokens, &name, dotglob, |token, c| token.takes(c, case))
    })
}

/// Whether the `tokens` of a pattern match the file name `name`, where
/// `takes` says whether a token (not a `*`) takes a character.
pub(super) fn matches_tokens(
    tokens: &[Token],
    name: &[char],
    dotglob: Dotglob,
    takes: impl Fn(&Token, char) -> bool,
) -> bool {
    if !dotglob.is_on()
        && name.first() == Some(&'.')
        && tokens.first() != Some(&Token::Literal('.'))
    {
        return false;
    }
    let (mut at, mut on) = (0, 0);
    // Where the last `*` was and the name position it has taken up to.
    let mut star: Option<(usize, usize)> = None;
    while on < name.len() {
        match tokens.get(at) {
            Some(Token::Star) => {
                star = Some((at, on));
                at += 1;
            }
            Some(token) if takes(token, name[on]) => {
                at += 1;
                on += 1;
            }
            _ => match star {
                Some((from, taken)) => {
                    star = Some((from, taken + 1));
                    at = from + 1;
                    on = taken + 1;
                }
                None => return false,
            },
        }
    }
    tokens[at..].iter().all(|token| *token == Token::Star)
}
