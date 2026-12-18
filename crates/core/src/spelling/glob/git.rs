//! Which names of a repository's `.git` a pattern can match, and the short names Windows gives them.

use super::matching::{can_match_cmd, matches, matches_by, matches_case};
use super::tokens::{tokens, Token};
use super::{Case, Dotglob};
use crate::Flavour;

/// The hidden names the path model protects inside a workspace.
pub(super) const PROTECTED: [&str; 1] = [".git"];

/// What a repository's `.git` folder holds at its top level: a pattern that
/// reaches one of these through `.git` takes the repository's history.
pub(super) const GIT_ENTRIES: [&str; 18] = [
    "HEAD",
    "config",
    "index",
    "objects",
    "refs",
    "hooks",
    "info",
    "logs",
    "packed-refs",
    "modules",
    "lfs",
    "worktrees",
    "shallow",
    "ORIG_HEAD",
    "MERGE_HEAD",
    "rebase-merge",
    "rebase-apply",
    "sequencer",
];

/// Files deeper in `.git` whose loss hurts as much (a branch's tip, the
/// repository's description, the last message, `stash`, which is the only
/// reference to every stash entry, a pack): a name search of
/// every folder that finds one of these takes history with it.
pub(super) const GIT_FILES: [&str; 8] = [
    "description",
    "COMMIT_EDITMSG",
    "FETCH_HEAD",
    "stash",
    "main",
    "master",
    "pack-0.pack",
    "pack-0.idx",
];

/// Folders below the top level whose loss takes history with it: the packs
/// (`objects/pack`), every branch tip and its reflog (`refs/heads`,
/// `logs/refs/heads`), the tags, the remote-tracking branches and the default
/// remote, `origin`, which is as well known as `main`.
pub(super) const GIT_FOLDERS: [&str; 5] = ["pack", "heads", "tags", "remotes", "origin"];

/// The hex digits an object's name is spelled with (lower case, as git writes
/// them; a Windows name compares without case).
pub(super) const HEX: &str = "0123456789abcdef";

/// The digits of an 8.3 short name's `~n` tail.
pub(super) const TAIL_DIGITS: &str = "123456789";

/// The 8.3 short names Windows gives the long names above on a drive that
/// creates them (the system drive does by default): cmd matches its wildcards
/// against these as well as the long names, which is why `*.pac` finds a pack.
/// A name of at most eight characters with an extension of at most three has
/// none.
pub(super) const GIT_SHORT_NAMES: [&str; 12] = [
    "PACKED~1",
    "COMMIT~1",
    "DESCRI~1",
    "ORIG_H~1",
    "FETCH_~1",
    "MERGE_~1",
    "REBASE~1",
    "REBASE~2",
    "SEQUEN~1",
    "WORKTR~1",
    "PACK-0~1.PAC",
    "PACK-0~1.IDX",
];

/// Whether the name pattern `pattern` can match the name of something a
/// repository's `.git` holds: one of its top-level entries (`HEAD`, `config`,
/// `index`, `objects`, ...), a well-known file deeper in (`description`,
/// `COMMIT_EDITMSG`, a branch named `main` or `master`), a well-known folder
/// deeper in (`pack`, `heads`, `tags`, `remotes`, `origin`), or an object by
/// the shape of its name: a loose object's folder (two hex digits), its file
/// (thirty-eight) and a pack (`pack-` and forty hex digits, then `.pack` or
/// `.idx`).
///
/// It is for a search that goes into every folder below one (`del /s`, a
/// recursive `Get-ChildItem`), which finds `.git`'s own files whatever folder
/// they lie in. On Windows the pattern is read as cmd reads it, which is not
/// how PowerShell does:
/// - a trailing dot or space is not part of a name, so the pattern is read
///   both with and without it;
/// - a `.` followed by `*` or `?` also matches nothing, as cmd turns it into
///   a DOS dot (`main.*` finds `main`, as `dir foo.*` lists `foo`, and
///   `HEAD.*.*` finds `HEAD`);
/// - a run of `?` at the end of the pattern, or just before a `.`, can match
///   nothing (`HEAD?` finds `HEAD`, `main?.x` finds `main.x`);
/// - the 8.3 short names of the long ones are tried as well (`PACKED~1`,
///   `*.pac`, and the six hex digits and `~1` of a loose object's).
///
/// A hex-shaped name is judged by shape: the pattern is asked whether it can
/// match some string of that many hex digits, so `??`, `1*` and `*7*` are
/// told, and `bin`, `obj`, `*.tmp` and `*.log` are not. Only the names above
/// are tried: a pattern that matches a branch with some other name (`dev`) is
/// not told.
///
/// `flavour` is as for [`matches()`]; a name is matched with `hidden` on.
#[must_use]
pub fn can_match_git_entry(pattern: &str, flavour: Flavour) -> bool {
    let names = git_names();
    if flavour != Flavour::Windows {
        return !pattern.is_empty()
            && (names
                .clone()
                .any(|name| matches(pattern, name, flavour, true))
                || can_match_shape(pattern, flavour, &hex_shapes(false), Case::Sensitive));
    }
    can_match_cmd(
        pattern,
        names.chain(&GIT_SHORT_NAMES),
        &hex_shapes(true),
        true,
    )
}

/// As [`can_match_git_entry`] on POSIX, with names compared without case, as
/// `find -iname` compares them: `head` and `*.PACK` can match.
#[must_use]
pub fn can_match_git_entry_ignoring_case(pattern: &str) -> bool {
    !pattern.is_empty()
        && (git_names()
            .any(|name| matches_case(pattern, name, Flavour::Posix, Dotglob::On, Case::Folded))
            || can_match_shape(pattern, Flavour::Posix, &hex_shapes(false), Case::Folded))
}

/// The names [`can_match_git_entry`] tries: `.git`'s top-level entries, and
/// the files and folders deeper in.
pub(super) fn git_names() -> impl Iterator<Item = &'static &'static str> + Clone {
    GIT_ENTRIES.iter().chain(&GIT_FILES).chain(&GIT_FOLDERS)
}

/// As [`can_match_git_entry`] on Windows, for PowerShell's own matching (an
/// `-Include`), where cmd's DOS wildcards (`<`, `>`, `"`) are plain
/// characters.
#[must_use]
pub fn can_match_git_entry_powershell(pattern: &str) -> bool {
    let names = git_names();
    can_match_cmd(
        pattern,
        names.chain(&GIT_SHORT_NAMES),
        &hex_shapes(true),
        false,
    )
}

/// One position of a name's shape: the characters it can be.
pub(super) type Slot = Vec<char>;

/// A name's shape: what each of its positions can be.
pub(super) type NameShape = Vec<Slot>;

/// The shape of a name that is `head`, then `hex` positions that can each be
/// a hex digit, then `tail`.
pub(super) fn shape_of(head: &str, hex: usize, tail: &[Slot]) -> NameShape {
    let mut slots: NameShape = head.chars().map(|c| vec![c]).collect();
    slots.extend((0..hex).map(|_| HEX.chars().collect::<Slot>()));
    slots.extend(tail.iter().cloned());
    slots
}

/// The shapes of the names git gives objects: a loose object's folder and
/// file, and a pack with its index. With `short`, the 8.3 short names of the
/// long ones as well (six hex digits and `~n`, `PACK-` and a digit, `~n`, and
/// the three-letter extension).
pub(super) fn hex_shapes(short: bool) -> Vec<NameShape> {
    let literal = |text: &str| -> Vec<Slot> { text.chars().map(|c| vec![c]).collect() };
    let mut shapes = vec![
        shape_of("", 2, &[]),
        shape_of("", 38, &[]),
        shape_of("pack-", 40, &literal(".pack")),
        shape_of("pack-", 40, &literal(".idx")),
    ];
    if short {
        let tilde_n: Vec<Slot> = vec![vec!['~'], TAIL_DIGITS.chars().collect()];
        shapes.push(shape_of("", 6, &tilde_n));
        for extension in [".pac", ".idx"] {
            let mut tail = tilde_n.clone();
            tail.extend(literal(extension));
            shapes.push(shape_of("pack-", 1, &tail));
        }
    }
    shapes
}

/// Whether the (non-cmd) pattern can match a name of one of `shapes`. As in
/// [`matches()`], a pattern on POSIX may be read by bash or by zsh (`[.x.]`
/// and `[=x=]` differ), and can match when either reading does. Names
/// compare without case on Windows, and with `fold`.
pub(super) fn can_match_shape(
    pattern: &str,
    flavour: Flavour,
    shapes: &[NameShape],
    case: Case,
) -> bool {
    let case = case.on(flavour);
    let readings: &[bool] = if case.is_folded() {
        &[false]
    } else {
        &[false, true]
    };
    readings.iter().any(|&zsh| {
        let tokens = tokens(pattern, flavour, zsh);
        let optional = vec![false; tokens.len()];
        shapes.iter().any(|shape| {
            matches_by(&tokens, &optional, shape.len(), &|at, token| {
                shape[at].iter().any(|c| token.takes(*c, case))
            })
        })
    })
}

/// The name of the repository's folder.
pub(super) const GIT_FOLDER_NAME: &str = ".git";

/// The 8.3 short name of the `.git` folder itself on a drive that creates
/// them.
pub(super) const GIT_FOLDER_SHORT_NAME: &str = "GIT~1";

/// Whether the name pattern `pattern` can match `GIT~1`, the 8.3 short name
/// of the `.git` folder, read as cmd reads a wildcard (see
/// [`can_match_git_entry`]).
///
/// It is for a search that hands its pattern to the file system's own
/// matching, as Windows PowerShell's `-Filter` does through `FindFirstFile`,
/// which compares a pattern with the short name as well as the long one: `g*`,
/// `*~1`, `GIT~?` and `?????` find `.git` there, though none matches the name
/// `.git`.
#[must_use]
pub fn can_match_git_short_name(pattern: &str) -> bool {
    can_match_cmd(pattern, [GIT_FOLDER_SHORT_NAME].iter(), &[], true)
}

/// Whether the name pattern `pattern`, handed to the file system's own
/// matching (a `-Filter`), can match the `.git` folder: by its long name or
/// its short one, read as cmd reads a wildcard (see [`can_match_git_entry`]),
/// so `.gi<`, `<` and `.git"` find it.
#[must_use]
pub fn can_match_git_folder(pattern: &str) -> bool {
    can_match_cmd(
        pattern,
        [GIT_FOLDER_NAME, GIT_FOLDER_SHORT_NAME].iter(),
        &[],
        true,
    )
}

/// The characters a short name of `.git` is made of, in the order of the
/// bits of a [`Takes`]: `g`, `i`, `t`, `~`, `0` to `9`, `a` to `f`.
pub(super) const SHORT_CHARS: [char; 20] = [
    'g', 'i', 't', '~', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e',
    'f',
];

/// Which of [`SHORT_CHARS`] a set holds, one bit each.
pub(super) type Takes = u32;

/// The bits of the characters of [`SHORT_CHARS`] that `holds` accepts, asked
/// only of those whose bit is in `of`.
pub(super) fn bits(of: Takes, holds: impl Fn(char) -> bool) -> Takes {
    SHORT_CHARS
        .iter()
        .enumerate()
        .filter(|(at, c)| of & (1 << at) != 0 && holds(**c))
        .fold(0, |all, (at, _)| all | 1 << at)
}

/// Whether the pattern `part` can match the 8.3 short name of `.git`: `git`,
/// then `~` and a number; or, once names collide, `gi` and four hex digits,
/// then `~` and a number. A name compares without case, as on Windows.
///
/// Only a pattern that writes the `~` can match one: it takes a number of
/// any length and may match the hashed form. One that does not (`*2024*`,
/// `*cafe*`, `GI*`, `git*`, `*1`) is an ordinary pattern. A hashed name
/// exists only once `GIT~1` to `GIT~4` are taken and every `*a*` would match
/// it; and `git*` or `*1` matching `GIT~1` is no reason to judge the line
/// risky, since PowerShell does not match short names and `cmd` skips a
/// folder a wildcard matches.
pub(super) fn matches_short_git(part: &str, flavour: Flavour) -> bool {
    let tokens = tokens(part, flavour, false);
    if !tokens.contains(&Token::Literal('~')) {
        return false;
    }
    // What each token takes of the characters asked about so far: those
    // asked about, and which of them it takes. Each is worked out once and
    // not again for each state (a class can hold many members).
    let mut takes: Vec<(Takes, Takes)> = vec![(0, 0); tokens.len()];
    let one = |wanted: char| bits(!0, |c| c == wanted);
    let hex = bits(!0, |c| c.is_ascii_hexdigit());
    let digits = bits(!0, |c| c.is_ascii_digit());
    let plain = vec![one('g'), one('i'), one('t'), one('~')];
    let hashed = vec![one('g'), one('i'), hex, hex, hex, hex, one('~')];
    // Each form; the number after it has any length.
    let forms = [plain, hashed];
    forms.iter().any(|form| {
        // A state is a token and how much of the name is taken: a place in
        // `form`, then `form.len()` (no digit yet) and one past it (a digit
        // or more, where the name may end).
        let last = form.len() + 1;
        let mut seen = vec![vec![false; last + 1]; tokens.len() + 1];
        let mut todo = vec![(0, 0)];
        seen[0][0] = true;
        while let Some((at, taken)) = todo.pop() {
            if taken == last && tokens[at..].iter().all(|token| *token == Token::Star) {
                return true;
            }
            let Some(token) = tokens.get(at) else {
                continue;
            };
            let allowed = form.get(taken).copied().unwrap_or(digits);
            let next = (taken + 1).min(last);
            let mut go = |at: usize, taken: usize| {
                if !seen[at][taken] {
                    seen[at][taken] = true;
                    todo.push((at, taken));
                }
            };
            if *token == Token::Star {
                go(at + 1, taken);
                go(at, next);
            } else {
                let (asked, taken_by) = &mut takes[at];
                let new = allowed & !*asked;
                *asked |= new;
                *taken_by |= bits(new, |c| token.takes(c, Case::Folded));
                if *taken_by & allowed != 0 {
                    go(at + 1, next);
                }
            }
        }
        false
    })
}
