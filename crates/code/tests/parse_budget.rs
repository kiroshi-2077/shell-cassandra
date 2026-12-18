// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The code the reader does not read, or reads only so far, held to a count
//! of the work its readings do within a `Budget` (`REPORT_BYTES`,
//! `HANDED_BYTES` and `LOGGED_WEIGHT`, the drops and merges of versions over
//! the code (`TANGLE_RATE` and `TANGLE_BASE`), the choices between the
//! trees of two ways (`MAX_SELECTED`, `SELECTED_IN_ALL`), `MAX_QUIET` and
//! `QUIET_IN_ALL`, and `WALK_BYTES`, in `src/unit.rs`), to the stars where
//! Python allows none (`MAX_STARS_AFTER_OPERATORS`, in `src/python.rs`), and
//! to the rule that code is not read through an error,
//! never to the clock. The counts depend on the code only, so they are the
//! same on every machine, and this runs in every build.
//!
//! Each shape is read at each size, from a kilobyte to 64 KiB (past the
//! reader's `MAX_LEN`, 64 KiB, which these tests lift to the same: see
//! `MAX_LEN` below), and held to the count that stops it, written out here rather than read
//! from the budget, so that a bound made ten times larger, or taken away,
//! fails here: the count is past its bound (it stopped the reading), and
//! the work stayed within a ceiling far below what reading the code to its
//! end costs. The answer is pinned: code whose reading is stopped, or that
//! meets an error, is an `Unread` act alone, and is not understood. The
//! counts hold for the tree-sitter runtime and grammars of `Cargo.lock`:
//! another release may stop elsewhere, and
//! `the_log_is_read_as_tree_sitter_writes_it` fails when the log the counts
//! read changes its words.

mod common;

use crate::common::shown;
use shell_cassandra_code::testing::{self, Work};
use shell_cassandra_code::{Budget, Language, Understanding};

#[path = "parse_budget/errors.rs"]
mod errors;
#[path = "parse_budget/merges.rs"]
mod merges;
#[path = "parse_budget/perl.rs"]
mod perl;
#[path = "parse_budget/ruby.rs"]
mod ruby;
#[path = "parse_budget/scan.rs"]
mod scan;
#[path = "parse_budget/walk.rs"]
mod walk;

/// The longest code read here: the reader reads no code longer than its
/// `MAX_LEN` (64 KiB), and these tests lift that limit to the length the
/// budget was measured to (the same now), so the budget stays held to every shape it
/// stops at every length it was measured at, as it is within the limit and
/// would be past it should the limit rise.
const MAX_LEN: usize = testing::MEASURED_LEN;

/// The sizes, in KB, each row is read at.
const SIZES: [usize; 7] = [1, 2, 4, 8, 16, 32, 64];

/// The shape that keeps tree-sitter-javascript's recovery from an error
/// going round the same tokens with no end.
const ROUND: &str = "c(.c(''.(X%'''\"';c(=";

/// The bounds, as this file holds them (see `src/unit.rs` for each).
const REPORT_BYTES: usize = 6;
const REPORT_BASE: usize = 64;
const MAX_QUIET: usize = 32;
const QUIET_IN_ALL: usize = 64;
const TANGLE_BASE: usize = 384;
const MAX_STARS_AFTER_OPERATORS: usize = 4;
const MAX_AWAITED_SLASHES: usize = 4;
const MAX_SELECTED: usize = 512;
const SELECTED_IN_ALL: usize = 1024;
const HANDED_BYTES: usize = 64;
const HANDED_BASE: usize = 16 * 1024 * 1024;
const LOGGED_WEIGHT: usize = 12;
const WALK_BYTES: usize = 16;
const WALK_BASE: usize = 64 * 1024;
const WALK_NAME_BYTES: usize = 256;
const NAMES_KEPT: usize = 32 * 1024 * 1024;
const LISTED_BYTES: usize = 16;
const LISTED_BASE: usize = 256 * 1024;

/// How far past a bound a count may go before the reading sees it: the
/// parse looks at its counts at each report (each 100 steps) and each piece
/// of text handed (256 bytes, and three more to end where a character does,
/// counted twelve times with the log on), and the walk at each unit.
const OVER_REPORTS: usize = 1;
const OVER_HANDED: usize = 259 * LOGGED_WEIGHT;
const OVER_TANGLED: usize = 16;
const OVER_SELECTED: usize = 4096;
/// The lists of one call, which the budget sees after it builds them: at
/// most the bytes of one call's lists (`MAX_LISTED_BYTES`) and the shortened
/// text of each word it replaced by one only known when the code runs (up to
/// 243 bytes each, as many as the names' expansions allow; the worst shape
/// measured spends some 11 KiB past the base).
const OVER_LISTED: usize = 256 * 1024 + 64 * 32 * 1024;

/// Whether the reading was stopped by the drops and merges of versions over
/// the code, or by the choices between the trees of two ways.
fn held(work: Work) -> bool {
    work.stopped && (work.tangled > TANGLE_BASE || work.selected > MAX_SELECTED)
}

/// `unit` repeated between `head` and `tail` to fill `size` bytes.
fn fit(head: &str, unit: &str, tail: &str, size: usize) -> String {
    let count = (size - head.len() - tail.len()) / unit.len();
    format!("{head}{}{tail}", unit.repeat(count))
}

/// The work of the readings within a budget made for `len` bytes is within
/// every bound.
fn within(len: usize, work: Work, at: &str) {
    let len = len.min(MAX_LEN);
    let bounds = [
        (
            "reports",
            work.reports,
            len / REPORT_BYTES + REPORT_BASE + OVER_REPORTS,
        ),
        ("quiet", work.quiet, QUIET_IN_ALL + OVER_REPORTS),
        ("tangled", work.tangled, TANGLE_BASE + OVER_TANGLED),
        ("selected", work.selected, SELECTED_IN_ALL + OVER_SELECTED),
        (
            "handed",
            work.handed,
            len * HANDED_BYTES + HANDED_BASE + OVER_HANDED,
        ),
        ("walked", work.walked, len * WALK_BYTES + WALK_BASE + len),
        ("names", work.names, NAMES_KEPT),
        (
            "listed",
            work.listed,
            len * LISTED_BYTES + LISTED_BASE + OVER_LISTED,
        ),
    ];
    for (what, count, most) in bounds {
        assert!(count <= most, "{at}: {what} {count}, over {most}: {work:?}");
    }
}

/// Read and ask of `code` in `language`, each within a budget of its own:
/// the work of both is within it, and when `stopped`, each was stopped and
/// the answer is that the code is not read; when not, neither was.
fn check(language: Language, code: &str, stopped: bool, at: &str) -> (Work, Work) {
    assert!(code.len() <= MAX_LEN, "{at}: {} bytes", code.len());
    let (reading, read) = testing::read(language, code);
    let (understood, asked) = testing::understand(language, code);
    within(code.len(), read, at);
    within(code.len(), asked, at);
    assert_eq!(read.stopped, stopped, "{at}: read {read:?}");
    assert_eq!(asked.stopped, stopped, "{at}: understand {asked:?}");
    if stopped {
        assert_eq!(shown(&reading.acts), "unread", "{at}");
        assert_eq!(understood, Understanding::NotUnderstood, "{at}");
    }
    (read, asked)
}

/// `code` meets an error and is not read through it: an `Unread` alone,
/// not understood and not parsed. The reports leading to the error do not
/// exhaust the budget, and later questions add no work.
fn not_read_for_an_error(language: Language, code: &str, at: &str) -> Work {
    assert!(code.len() <= MAX_LEN, "{at}: {} bytes", code.len());
    let budget = Budget::new(code.len());
    let reading = budget.read(language, code);
    let work = testing::spent(&budget);
    within(code.len(), work, at);
    assert!(!work.stopped, "{at}: {work:?}");
    assert_eq!(work.errors, 1, "{at}: {work:?}");
    assert_eq!(shown(&reading.acts), "unread", "{at}");
    assert_eq!(
        budget.understand(language, code),
        Understanding::NotUnderstood,
        "{at}"
    );
    assert!(!budget.parses(language, code), "{at}");
    // The other questions are answered from what the budget kept.
    assert_eq!(testing::spent(&budget), work, "{at}");
    work
}
