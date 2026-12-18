// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The raw scan of Ruby and of Perl, and the reason `refusal` gives, read a
//! text of 256 KB in time linear in its length: a run of embedded documents
//! that never end (`=begin` on every line) once took seconds, each `=begin`
//! looking for its `=end` again. `just timing` runs this binary alone in an
//! optimized build. Every test of the reader that reads the clock is here.
//!
//! The time is measured here: the crate keeps no clock.

#![allow(
    clippy::disallowed_methods,
    reason = "the reader keeps no clock; only this test times it, to catch a quadratic read"
)]

mod common;

use std::time::{Duration, Instant};

/// Far above what a linear read of this size takes, far below a quadratic one.
const LIMIT: Duration = Duration::from_secs(2);

/// Whether `took` is under `LIMIT`, saying on standard output how near it
/// came, as `timing: 41.0% <the row>` (CONTRIBUTING.md).
#[allow(
    clippy::disallowed_macros,
    reason = "a timing test prints each row's time, for the timing job's log"
)]
fn under(what: &str, took: Duration) -> bool {
    let share = took.as_secs_f64() / LIMIT.as_secs_f64();
    println!(
        "timing: {:5.1}% {took:.1?} of {LIMIT:?}: {what}",
        share * 100.0
    );
    took < LIMIT
}

#[cfg(feature = "ruby")]
#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn documents_that_never_end_are_scanned_in_a_bound() {
    use shell_cassandra_code::testing;
    use shell_cassandra_code::{refusal, Language};
    for (name, unit) in [
        ("a document opened on every line", "=begin\n"),
        (
            "documents ended where the grammar ends them",
            "=begin\n=end\n",
        ),
        ("documents with text", "=begin\nx = 1\n"),
    ] {
        let text = unit.repeat((256 << 10) / unit.len());
        let started = Instant::now();
        let _ = testing::ruby_raw(&text);
        let took = started.elapsed();
        assert!(under(&format!("{name}, raw"), took), "{name}: {took:?}");
        let started = Instant::now();
        let _ = refusal(Language::Ruby, &text);
        let took = started.elapsed();
        assert!(under(&format!("{name}, refusal"), took), "{name}: {took:?}");
    }
}

#[cfg(feature = "perl")]
#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn perl_texts_that_stress_the_raw_scan_are_scanned_in_a_bound() {
    use shell_cassandra_code::testing;
    use shell_cassandra_code::{refusal, Language};
    for (name, unit) in [
        ("a heredoc started on every line", "<<A\n"),
        ("a quoted heredoc word that never ends", "<<'AAAAAAA"),
        ("a heredoc word that goes on", "<<AAAAAAAAAAAAAAAA"),
        ("a quote on every line", "'a\n"),
        ("a quote-like word on every line", "q\n"),
        ("a blank past ASCII on every line", "a\u{a0}\n"),
        ("brackets that never close", "{ $x"),
        ("pod opened on every line", "=pod\n"),
        ("plain statements", "foo(1, 2);\n"),
        ("one long line", "foo(1, 2); "),
    ] {
        let text = unit.repeat((256 << 10) / unit.len());
        let started = Instant::now();
        let _ = testing::perl_raw(&text);
        let took = started.elapsed();
        assert!(
            under(&format!("{name}, perl raw"), took),
            "{name}: {took:?}"
        );
        let started = Instant::now();
        let _ = refusal(Language::Perl, &text);
        let took = started.elapsed();
        assert!(
            under(&format!("{name}, perl refusal"), took),
            "{name}: {took:?}"
        );
    }
}

/// Code at the reader's length limit, the costliest shapes measured when the
/// limit rose from 3 KiB to 16 KiB and then to 64 KiB (see "The length limit"
/// in `docs/design/code.md`), is read and understood in a bound, each call on a
/// thread of 1 MiB: a plain chain of calls (the slowest), a run of comment
/// lines in a block, `await` read as a name between operators with a list's
/// element every few units, Python the grammar reads two ways at once, a
/// bracket nested to the most the scan lets through on the first line of
/// many, a Ruby document opened on every line, and each shape with a real
/// head and with a half of the code as plain lines before it. Each is read,
/// or stopped by the budget, in time that grows with the code, not with its
/// square: a quadratic read of 64 KiB takes minutes.
#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
#[allow(
    clippy::disallowed_types,
    reason = "the readings run on a thread of 1 MiB, as a caller's may"
)]
fn code_at_the_length_limit_is_read_in_a_bound() {
    use shell_cassandra_code::Language::{self, JavaScript, Perl, Python, Ruby};
    use shell_cassandra_code::{read, understand, MAX_LEN};

    let nested = format!("x = {}a{}\n", "(".repeat(399), ")".repeat(399));
    let comments = format!("    #{}\n", "c".repeat(72));
    let rows: [(&str, Language, &str, &str); 20] = [
        ("a chain of calls", JavaScript, "x = a", ".b()"),
        ("a chain of members", Python, "x = a", ".b"),
        (
            "comment lines in a block",
            Python,
            "def f():\n    x = 1\n",
            &comments,
        ),
        ("comment lines at the top", Python, "", "# cccccccccc\n"),
        (
            "`await` between operators",
            JavaScript,
            "",
            "- await - await [a,a]",
        ),
        ("`await` before a slash", JavaScript, "", "(await /"),
        ("stars after operators", Python, "", "+*a"),
        ("starred names in a list", Python, "x = [", "*a, "),
        ("brackets nested deep, line after line", Python, "", &nested),
        (
            "brackets nested deep, line after line",
            JavaScript,
            "",
            &nested,
        ),
        ("a document opened on every line", Ruby, "", "=begin\n"),
        // Perl: the scanner walks the line back to ask for its column at a
        // `=` (dense `=`s on one line and on many), reads a heredoc's body to
        // its end, and pod to its `=cut`.
        ("`=` in a call, on one line", Perl, "", "foo(1) = 3; "),
        ("`=` in a call, line after line", Perl, "", "foo(1) = 3;\n"),
        ("a heredoc's body", Perl, "print <<A;\n", "plain text\n"),
        ("a pod that never ends", Perl, "=pod\n", "plain text\n"),
        ("plain calls", Perl, "", "foo(1, 2);\n"),
        // Each call is an act, with the paths and the words it names.
        (
            "calls that run a program",
            Perl,
            "",
            "system('ls', '-l', $x);\n",
        ),
        (
            "calls that open a file",
            Perl,
            "",
            "open(F, '>', '/tmp/x') or die;\n",
        ),
        (
            "calls that open a pipe",
            Perl,
            "",
            "open(F, \"ls $x |\");\n",
        ),
        ("brackets nested deep, line after line", Perl, "", &nested),
    ];
    let real_head = "import os\nimport sys\n\n\ndef main(argv):\n    return os.getcwd()\n\n\n";
    let plain = "x = 1\n";
    for (name, language, head, unit) in rows {
        for (label, before) in [
            ("", String::new()),
            (" after a head", real_head.to_string()),
            (
                " after plain lines",
                plain.repeat(MAX_LEN / 2 / plain.len()),
            ),
        ] {
            let tail = if matches!(unit, ".b()" | ".b" | "*a, ") {
                "\n"
            } else {
                ""
            };
            let size = MAX_LEN - before.len() - head.len() - tail.len() - 8;
            let code = format!("{before}{head}{}{tail}", unit.repeat(size / unit.len()));
            assert!(code.len() <= MAX_LEN, "{name}: {} bytes", code.len());
            let what = format!("{name}{label}, {language:?}, {} bytes", code.len());
            let (took_read, took_understood) = std::thread::Builder::new()
                .stack_size(1 << 20)
                .spawn(move || {
                    let started = Instant::now();
                    let _ = read(language, &code);
                    let took_read = started.elapsed();
                    let started = Instant::now();
                    let _ = understand(language, &code);
                    (took_read, started.elapsed())
                })
                .unwrap()
                .join()
                .unwrap();
            assert!(
                under(&format!("{what}, read"), took_read),
                "{what}: {took_read:?}"
            );
            assert!(
                under(&format!("{what}, understand"), took_understood),
                "{what}: {took_understood:?}"
            );
        }
    }
}

/// How many times what a read of plain code of the same length takes a
/// reading of a costly shape may take, and a margin for a short read: a
/// machine's speed, and the load another gate puts on it, cancel out of it.
/// The shapes below took ten to twenty times what plain code takes (a chain
/// of calls named again from each link: 720 to 900 ms at the length limit,
/// where plain code takes 35 to 70 ms); held by the budget they take about
/// as long.
const TIMES_PLAIN: u32 = 5;
const MARGIN: Duration = Duration::from_millis(50);

/// The least of three runs of `read` and of `understand` of `code`, each on
/// a thread of 1 MiB.
#[allow(
    clippy::disallowed_types,
    reason = "the readings run on a thread of 1 MiB, as a caller's may"
)]
#[allow(
    clippy::unwrap_used,
    reason = "a thread that cannot start or panics fails the test"
)]
fn least_of_three(language: shell_cassandra_code::Language, code: &str) -> (Duration, Duration) {
    use shell_cassandra_code::{read, understand};
    let mut least = (Duration::MAX, Duration::MAX);
    for _ in 0..3 {
        let code = code.to_string();
        let (took_read, took_understood) = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let started = Instant::now();
                let _ = read(language, &code);
                let took_read = started.elapsed();
                let started = Instant::now();
                let _ = understand(language, &code);
                (took_read, started.elapsed())
            })
            .unwrap()
            .join()
            .unwrap();
        least = (least.0.min(took_read), least.1.min(took_understood));
    }
    least
}

/// The costly shapes the review of the length limit found (`common::shapes`),
/// at the limit, are read and understood in a few times what plain code of
/// the same length takes, not in the time of a count that grows with the
/// square of the code: a chain of calls with arguments, named again from
/// each link past the depth the walk reads (720 to 900 ms), the same of a
/// chain of plain calls, a name of half the code read thousands of times
/// (each read a copy of it), and seven names of two strings among thousands
/// of words (128 lists that each held every word), and a name set to a long
/// value (0.45 of the code) read through member chains of 300 links on each
/// line, which cost 14 ms at 16 KiB and 938 ms (Python; 1.5 s JavaScript) at
/// 64 KiB until the bytes of each name worked out were counted as work
/// (camiloazula/milo-guards#402): the reason the limit stopped at 16 KiB. The
/// counts that hold them are in `parse_budget.rs` and `argument_lists.rs`,
/// which run in every build; this is the time they cost in the build a caller
/// runs.
#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_costly_shapes_of_the_review_are_read_in_a_few_times_plain_code() {
    use shell_cassandra_code::Language::{JavaScript, Python};
    use shell_cassandra_code::MAX_LEN;
    for (language, plain) in [(JavaScript, "x = 1;\n"), (Python, "x = 1\n")] {
        let code = plain.repeat(MAX_LEN / plain.len());
        let (plain_read, plain_understood) = least_of_three(language, &code);
        for (what, shape_language, code) in common::shapes::costly(MAX_LEN) {
            if shape_language != language {
                continue;
            }
            assert!(code.len() <= MAX_LEN, "{what}: {} bytes", code.len());
            let (took_read, took_understood) = least_of_three(language, &code);
            let at = format!("{what}, {language:?}, {} bytes", code.len());
            assert!(
                under_plain(&format!("{at}, read"), took_read, plain_read),
                "{at}: read {took_read:?}, plain {plain_read:?}"
            );
            assert!(
                under_plain(
                    &format!("{at}, understand"),
                    took_understood,
                    plain_understood
                ),
                "{at}: understand {took_understood:?}, plain {plain_understood:?}"
            );
        }
    }
}

/// Whether `took` is within [`TIMES_PLAIN`] times `plain` and [`MARGIN`],
/// saying on standard output how near it came, as `timing: 41.0% <the
/// row>`.
#[allow(
    clippy::disallowed_macros,
    reason = "a timing test prints each row's time, for the timing job's log"
)]
fn under_plain(what: &str, took: Duration, plain: Duration) -> bool {
    let limit = plain * TIMES_PLAIN + MARGIN;
    let share = took.as_secs_f64() / limit.as_secs_f64();
    println!(
        "timing: {:5.1}% {took:.1?} of {limit:.1?} ({TIMES_PLAIN} times plain code's {plain:.1?} and {MARGIN:?}): {what}",
        share * 100.0
    );
    took < limit
}
