// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The work of the walk over the tree, held to its units and the bytes names may take.

use shell_cassandra_code::Language::{JavaScript, Python};
use shell_cassandra_code::{testing, Budget, Language, Understanding};

use crate::common::shown;

use super::{
    check, common, fit, within, HANDED_BASE, HANDED_BYTES, MAX_LEN, MAX_QUIET, NAMES_KEPT,
    WALK_BASE, WALK_BYTES, WALK_NAME_BYTES,
};

/// Python of `before` KB of statements, then a function whose body holds a
/// run of `lines` comment lines of `width` characters each.
pub(super) fn comments_in_a_block(before: usize, width: usize, lines: usize) -> String {
    let mut code = "x = 1\n".repeat(before * 1024 / 6);
    code.push_str("import shutil\nshutil.rmtree('/home/me')\ndef f():\n    x = 1\n");
    let line = format!("    #{}\n", "c".repeat(width - 6));
    code.push_str(&line.repeat(lines));
    code.push_str("    y = 2\n");
    code
}

#[test]
pub(super) fn a_run_of_comment_lines_in_a_block_is_read_up_to_the_bytes_handed() {
    // tree-sitter-python's scanner reads the rest of a run of comment lines
    // in a block again at each line of it: a run of `n` lines is handed some
    // `4·n²` bytes. At the start of the code, read without the log, a run of
    // 2,109 short lines is read; after code longer than the reports without
    // the log, read with it, each byte handed counts twelve times, and a run
    // is read up to some 600 short lines, 270 of 40 characters and 190 of
    // 78; past them it is stopped by the bytes handed. Each row gives the
    // longest run read, which the next line stops, as measured.
    let rows: [(usize, usize, usize); 7] = [
        (0, 8, 2_109),
        (0, 40, 979),
        (4, 8, 596),
        (4, 40, 268),
        (4, 78, 192),
        (20, 8, 607),
        (50, 8, 628),
    ];
    for (before, width, read) in rows {
        let at = format!("{read} lines of {width} after {before} KB");
        let code = comments_in_a_block(before, width, read);
        let (reading, work) = testing::read(Python, &code);
        within(code.len(), work, &at);
        assert!(!work.stopped, "{at}: {work:?}");
        assert_eq!(shown(&reading.acts), "remove /home/me", "{at}");
        let code = comments_in_a_block(before, width, read + 1);
        let (reading, work) = testing::read(Python, &code);
        within(code.len(), work, &at);
        assert!(work.stopped, "{at}: {work:?}");
        assert!(
            work.handed > code.len() * HANDED_BYTES + HANDED_BASE,
            "{at}: {work:?}"
        );
        assert_eq!(shown(&reading.acts), "unread", "{at}");
    }
}

/// The units of the walk a reading of a chain of `unit`, at the length
/// limit, may take: a few for each byte, never the square of the chain.
pub(super) const CHAIN_UNITS: usize = 12;

#[test]
pub(super) fn the_reader_s_own_work_is_held_to_its_units() {
    // A chain of calls or of members that names the same thing again from
    // each link, past the depth the walk reads: each link once cost the walk
    // the depth again (some thousands of units for each link at the length
    // limit, and a second). The names are kept once worked out, and code
    // found too deep is not read further, so the work grows with the
    // chain: a few units for each byte, far below the units the budget
    // allows, and the code is too deep to read, never read as safe.
    let rows: [(Language, &str, &str, &str); 8] = [
        (JavaScript, "x", "()", ""),
        (JavaScript, "x", "``", ""),
        (JavaScript, "x", ".a()", ""),
        (JavaScript, "x = a", ".b(a,a,a,a,a,a,a,a,a,a)", ";\n"),
        (JavaScript, "x = a", ".b(a,a,a)", ";\n"),
        (Python, "x", "()", ""),
        (Python, "x", " = a", ""),
        (Python, "x = a", ".b(a,a,a,a,a,a,a,a,a,a)", "\n"),
    ];
    for (language, head, unit, tail) in rows {
        let code = fit(head, unit, tail, MAX_LEN);
        let at = format!("{language:?} {head}{unit}…");
        let (reading, work) = testing::read(language, &code);
        within(code.len(), work, &at);
        assert!(!work.stopped, "{at}: {work:?}");
        assert!(work.walked <= code.len() * CHAIN_UNITS, "{at}: {work:?}");
        assert!(reading.deep, "{at}");
        assert_eq!(
            shell_cassandra_code::understand(language, &code),
            Understanding::NotUnderstood,
            "{at}"
        );
    }
}

#[test]
pub(super) fn a_chain_below_the_depth_the_walk_reads_is_read_in_work_that_grows_with_it() {
    // The same chains, as many links in a statement as the walk's depth
    // lets a name be worked out from (each link a level or two), repeated
    // to the length limit: each statement's names are worked out once, so
    // the work is a few units for each byte however the links divide.
    for links in [20, 100, 190, 199] {
        for (language, head, link, tail) in [
            (JavaScript, "x = a", ".b(a,a,a,a,a,a,a,a,a,a)", ";\n"),
            (JavaScript, "x = a", "(a)", ";\n"),
            (Python, "x = a", ".b(a,a,a,a,a,a,a,a,a,a)", "\n"),
            (Python, "x = a", ".b", "\n"),
        ] {
            let statement = format!("{head}{}{tail}", link.repeat(links));
            let code = statement.repeat(MAX_LEN / statement.len());
            let at = format!("{language:?} {links} links of {link}");
            let (reading, work) = testing::read(language, &code);
            within(code.len(), work, &at);
            assert!(!work.stopped, "{at}: {work:?}");
            assert!(work.walked <= code.len() * CHAIN_UNITS, "{at}: {work:?}");
            assert!(!reading.deep, "{at}");
        }
    }
}

#[test]
pub(super) fn the_units_of_the_walk_stop_a_reading_when_they_run_out() {
    // The units the readings of one budget may spend: past them a reading
    // stops where it is and the code is not read, and so is every reading
    // after it.
    for code in ["x = 1", "f(a)"] {
        let budget = nearly_spent(code.len());
        let _ = budget.read(JavaScript, "f(a)\n".repeat(1_000).as_str());
        assert!(budget.is_spent(), "{code}");
        assert_eq!(shown(&budget.read(JavaScript, code).acts), "unread");
        assert_eq!(
            budget.understand(JavaScript, code),
            Understanding::NotUnderstood
        );
    }
}

#[test]
pub(super) fn every_reading_within_one_budget_draws_from_it() {
    // A caller that reads several pieces of one line through one budget:
    // once a reading is stopped, every one after it is too, before it
    // starts, so reading again, or the code inside code, adds no work.
    let budget = Budget::new(1024);
    assert!(!budget.is_spent());
    let _ = budget.read(JavaScript, &fit("", "- await [a,a]", "", 8 * 1024));
    let spent = testing::spent(&budget);
    assert!(budget.is_spent(), "{spent:?}");
    assert_eq!(
        shown(&budget.read(JavaScript, "console.log(1)").acts),
        "unread"
    );
    assert_eq!(
        budget.understand(JavaScript, "console.log(1)"),
        Understanding::NotUnderstood
    );
    assert_eq!(
        budget.understand_python2("print 1"),
        Understanding::NotUnderstood
    );
    assert!(!budget.parses(JavaScript, "console.log(1)"));
    let after = testing::spent(&budget);
    assert_eq!((after.reports, after.handed), (spent.reports, spent.handed));
    // The code `eval` runs, nested four deep, is read within the budget of
    // the code: nesting does not multiply the work.
    let mut nested = fit("", "- await [a,a]", "", 30_000);
    for _ in 0..4 {
        nested = format!("eval({nested:?})");
    }
    let (reading, work) = testing::read(JavaScript, &nested);
    within(nested.len(), work, "nested four deep");
    assert!(work.stopped, "{work:?}");
    assert!(shown(&reading.acts).contains("unread"));
}

#[test]
pub(super) fn a_long_name_read_through_member_chains_is_held_by_the_bytes_of_its_names() {
    // A name set to 0.45 of the code, then member chains of 300 links on it
    // on each line: each link worked out is the name copied again, past the
    // names the reading keeps. The bytes of each name worked out are units
    // of the walk, so the work is held to the budget at every size: read in
    // full where the copies are few (16 KiB), stopped where they are many
    // (64 KiB), and never worked out again without count.
    for size in [4, 16, 32, 64] {
        for (what, language, code) in common::shapes::costly(size * 1024) {
            if !what.starts_with("a long name read through member chains") {
                continue;
            }
            let at = format!("{what}, {language:?}, {size} KiB");
            let (reading, work) = testing::read(language, &code);
            within(code.len(), work, &at);
            if size <= 16 {
                assert!(!work.stopped, "{at}: {work:?}");
            }
            if size == 64 {
                assert!(work.stopped, "{at}: {work:?}");
                assert!(shown(&reading.acts).contains("unread"), "{at}");
            }
        }
    }
}

#[test]
pub(super) fn a_name_worked_out_costs_a_unit_of_the_walk_for_each_256_bytes() {
    // The member `aaa…a.b` of a call is a name of `len` bytes that is not a
    // plain identifier, and each reading works it out twice. Past a name of
    // 3 bytes (the cost without the bytes) the walk is charged one unit for
    // each `WALK_NAME_BYTES` of it, each time: none below 256 bytes, one at
    // 256 and 511, two at 512, so a bound made larger, smaller, or taken
    // away, or a name of exactly the bound counted free, changes the count.
    for language in [JavaScript, Python] {
        let walked = |len: usize| {
            let code = format!("{}.b()", "a".repeat(len - 2));
            let (_, work) = testing::read(language, &code);
            assert!(!work.stopped, "{language:?}, {len}: {work:?}");
            work.walked
        };
        let base = walked(3);
        for len in [
            WALK_NAME_BYTES - 1,
            WALK_NAME_BYTES,
            WALK_NAME_BYTES + 1,
            2 * WALK_NAME_BYTES - 1,
            2 * WALK_NAME_BYTES,
            2 * WALK_NAME_BYTES + 1,
            3 * WALK_NAME_BYTES,
            4 * WALK_NAME_BYTES,
        ] {
            assert_eq!(
                walked(len) - base,
                2 * (len / WALK_NAME_BYTES),
                "{language:?}, a name of {len} bytes"
            );
        }
    }
}

/// A budget made for `len` bytes whose units of the walk earlier readings
/// spent but a few thousand: not spent, and a question whose own walk is
/// longer runs out of them inside.
pub(super) fn nearly_spent(len: usize) -> Budget {
    let budget = Budget::new(len);
    let units = len * WALK_BYTES + WALK_BASE;
    while testing::spent(&budget).walked + 2_000 < units {
        let _ = budget.read(JavaScript, "f(a);");
    }
    assert!(!budget.is_spent());
    budget
}

#[test]
pub(super) fn a_question_whose_walk_runs_out_answers_the_cautious_way() {
    // A walk that runs out of units before reaching the removal at the
    // end must still report that the code is not understood.
    let js = format!(
        "{}require('fs').rmSync('/home/me/x');",
        "f(a, b);\n".repeat(600)
    );
    let py = format!(
        "{}import os\nos.remove('/home/me/x')\n",
        "f(a, b)\n".repeat(600)
    );
    type Question<'q> = &'q dyn Fn(&Budget, &str) -> bool;
    let questions: [(Language, &str, Question<'_>); 3] = [
        (JavaScript, "understand", &|b, c| {
            b.understand(JavaScript, c) == Understanding::NotUnderstood
        }),
        (Python, "understand", &|b, c| {
            b.understand(Python, c) == Understanding::NotUnderstood
        }),
        (Python, "understand_python2", &|b, c| {
            b.understand_python2(c) == Understanding::NotUnderstood
        }),
    ];
    for (language, name, question) in questions {
        let code = if language == JavaScript { &js } else { &py };
        // With a fresh budget the code is read to its end and not understood.
        let whole = Budget::new(code.len());
        assert!(question(&whole, code), "{language:?} {name}, whole");
        assert!(!whole.is_spent(), "{language:?} {name}");
        // With it, the walk runs out first: the same answer, and the budget
        // spent.
        let budget = nearly_spent(code.len());
        let answer = question(&budget, code);
        assert!(
            budget.is_spent(),
            "{language:?} {name}: never ran out inside"
        );
        assert!(answer, "{language:?} {name}: {:?}", testing::spent(&budget));
    }
}

#[test]
pub(super) fn literal_code_whose_parse_is_stopped_is_not_read() {
    // The code `exec` and `eval` run is parsed within the same budget: a
    // stopped parse there is code not read, never code that does not parse
    // (which raises before it runs a thing), and the walk of the code
    // around it goes on, so what is beside it is found.
    let stopped = fit("", "- await [a,a]", "", 8 * 1024);
    let code = format!("const m = require('fs');\neval({stopped:?});\nm.rmSync('/home/me');\n");
    let (reading, work) = testing::read(JavaScript, &code);
    within(code.len(), work, "exec of a stopped parse");
    assert!(work.stopped, "{work:?}");
    let acts = shown(&reading.acts);
    assert!(acts.starts_with("unread"), "{acts}");
    assert!(acts.ends_with("remove /home/me"), "{acts}");
    // Literal code with an error raises before it runs: it is code run, and
    // what is beside it is read; the budget is not spent.
    let code = "import shutil\nexec('if (:')\nshutil.rmtree('/home/me')\n";
    let (reading, work) = testing::read(Python, code);
    assert!(!work.stopped && work.errors == 1, "{work:?}");
    assert_eq!(shown(&reading.acts), "python if (:, remove /home/me");
}

#[test]
pub(super) fn short_code_is_read_whole() {
    // Code of a few lines is read with the few reports it allows, and with
    // the log on only when it needs more than the reports without it.
    for (language, code) in [
        (Python, "import os\nos.remove('/tmp/x')\n"),
        (JavaScript, "require('fs').rmSync('/tmp/x')"),
        (Python, "x = 1"),
        (JavaScript, ""),
    ] {
        let (_, work) = check(language, code, false, code);
        assert!(work.reports <= MAX_QUIET, "{code:?}: {work:?}");
    }
}

#[test]
pub(super) fn dense_code_at_the_length_limit_is_read_whole() {
    // Valid code written to be dense, at the length limit: within every
    // count, and read whole.
    let rows: [(Language, &str, &str, &str); 4] = [
        (Python, "x = (", "a,", ")\n"),
        (Python, "", "a\n", ""),
        (JavaScript, "x = [", "a,", "];\n"),
        (JavaScript, "", "a;\n", ""),
    ];
    for (language, head, unit, tail) in rows {
        let code = fit(head, unit, tail, MAX_LEN);
        let at = format!("{language:?} {unit:?}");
        let (read, asked) = check(language, &code, false, &at);
        for work in [read, asked] {
            assert!(work.tangled <= 16, "{at}: {work:?}");
            assert_eq!(work.errors, 0, "{at}: {work:?}");
        }
    }
}

#[test]
pub(super) fn code_nested_as_deep_as_the_walk_reads_is_not_stopped() {
    // Brackets nested as deep as the walk reads: read whole (the walk then
    // says it is too deep), not stopped by any count.
    for (language, open, close) in [(Python, "(", ")"), (JavaScript, "[", "]")] {
        let code = format!("x = {}1{}\n", open.repeat(390), close.repeat(390));
        let at = format!("{language:?} {open}");
        let _ = check(language, &code, false, &at);
    }
}

#[test]
pub(super) fn a_chain_of_assignments_is_read_in_work_that_grows_with_it() {
    // `x = a = a = …`: the chain is followed to its end once for the chain,
    // not again from each assignment, and the names of its links are kept:
    // the work is a few units for each byte, and past the depth the walk
    // reads the code is too deep, never read as safe.
    for (kb, deep) in [(1, false), (4, true), (64, true)] {
        let code = fit("x", " = a", "", kb * 1024);
        let at = format!("{kb} KB of assignments");
        let (reading, work) = testing::read(Python, &code);
        within(code.len(), work, &at);
        assert!(!work.stopped, "{at}: {work:?}");
        assert!(work.walked <= code.len() * 40, "{at}: {work:?}");
        assert_eq!(reading.deep, deep, "{at}");
    }
}

#[test]
pub(super) fn a_name_read_many_times_is_kept_within_the_bytes_names_may_take() {
    // `x = aaaa…` binds `x` to a name of half the code, and each read of `x`
    // is that name again: kept for each of the thousands of reads, the
    // names took the square of the code (546 MB at the length limit). Past
    // the bytes names may take they are worked out again where they are
    // asked, and held no more.
    for (language, read) in [(Python, "x\n"), (JavaScript, "x;"), (JavaScript, "x=1;x;")] {
        let mut kept = 0;
        for kb in [8, 16, 32, 64] {
            let size = kb * 1024;
            let code = fit(&format!("x = {}\n", "a".repeat(size / 2)), read, "", size);
            let at = format!("{language:?} {read:?}, {kb} KB");
            let (reading, work) = testing::read(language, &code);
            within(code.len(), work, &at);
            assert!(!work.stopped, "{at}: {work:?}");
            assert!(!reading.deep, "{at}");
            assert!(work.names > 0, "{at}: {work:?}");
            kept = kept.max(work.names);
        }
        // The bytes held reached the bound, and stayed at it.
        assert!(kept > NAMES_KEPT - 4096, "{language:?} {read:?}: {kept}");
    }
}

#[test]
pub(super) fn the_other_questions_of_stopped_code_are_held_to_the_budget() {
    // A stopped parse stays within the budget and never counts as a success.
    for kb in [4, 32] {
        let code = fit("", "- await [a,a]", "", kb * 1024 * 2);
        let at = format!("{kb} KB");
        let (parses, work) = testing::parses(JavaScript, &code);
        assert!(!parses && work.stopped, "{at}: {work:?}");
        within(code.len(), work, &at);
        assert!(testing::stops(JavaScript, &code).0, "{at}");
    }
}

#[test]
pub(super) fn the_same_code_asked_again_is_parsed_once() {
    // Each question asked of the same code within one budget is answered
    // from what its first parse gave: the reports, and the bytes handed,
    // are those of one parse, for the last four pieces asked about, in
    // their own language.
    let pieces: Vec<(Language, String)> = (0..4)
        .map(|piece| {
            if piece % 2 == 0 {
                (
                    Python,
                    "import os\nos.remove('/tmp/x')\n".repeat(200 + piece),
                )
            } else {
                (
                    JavaScript,
                    "require('fs').rmSync('/tmp/x');\n".repeat(200 + piece),
                )
            }
        })
        .collect();
    let budget = Budget::new(MAX_LEN);
    let readings: Vec<String> = pieces
        .iter()
        .map(|(language, code)| shown(&budget.read(*language, code).acts))
        .collect();
    let once = testing::spent(&budget);
    for ((language, code), reading) in pieces.iter().zip(&readings) {
        let _ = budget.understand(*language, code);
        assert!(budget.parses(*language, code));
        assert_eq!(&shown(&budget.read(*language, code).acts), reading);
    }
    let after = testing::spent(&budget);
    assert_eq!(
        (after.reports, after.handed),
        (once.reports, once.handed),
        "{after:?}"
    );
    // What was kept is kept for its language: Python's `def` is no
    // JavaScript.
    let budget = Budget::new(MAX_LEN);
    assert!(budget.parses(Python, "def f(): pass"));
    assert!(!budget.parses(JavaScript, "def f(): pass"));
    // Code that met an error is kept as such.
    let budget = Budget::new(MAX_LEN);
    assert!(!budget.parses(JavaScript, "if ("));
    let once = testing::spent(&budget);
    assert_eq!(shown(&budget.read(JavaScript, "if (").acts), "unread");
    assert_eq!(testing::spent(&budget), once);
}

#[test]
pub(super) fn a_budget_shows_what_it_spent_and_never_the_code() {
    let budget = Budget::new(usize::MAX);
    let code = "require('fs').rmSync('/home/secret-name')";
    let _ = budget.read(JavaScript, code);
    let shown = format!("{budget:?}");
    assert!(!shown.contains("secret-name"), "{shown}");
    assert!(shown.contains("kept: 1"), "{shown}");
    // A length past the limit is the limit.
    let most = Budget::new(MAX_LEN);
    let _ = most.read(JavaScript, code);
    assert_eq!(testing::spent(&most), testing::spent(&budget));
}
