// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Ways of reading the same code that are merged, and held within the bounds of a parse.

use shell_cassandra_code::Language::{JavaScript, Python};
use shell_cassandra_code::{testing, Budget, Language};

use crate::common::shown;

use super::scan::literal;
use super::{fit, held, within, MAX_LEN, QUIET_IN_ALL, REPORT_BASE, REPORT_BYTES, ROUND};

#[test]
pub(super) fn ways_merged_around_a_list_s_elements_are_stopped() {
    // JavaScript's `await` read as a name between operators, with a list's
    // element every few units (`- await ` sixteen times, then `[a,a]`: 3.8 s
    // for 64 KB, each step costing more than the last as merged ways
    // multiply), which a count that started again at a list's element let
    // through: held at every size by the drops and merges over the code and
    // the choices between the trees of two ways, alone, after 60 KB of other
    // code and inside `eval`.
    let before = "x = 1;\n".repeat(8_500);
    for element in ["[a,a]", "(a,a)", "{a,a}", "f(a,a)", "`${a}${a}`"] {
        for every in [1, 2, 4, 16, 32, 64] {
            for (op, name) in [("- ", "await "), ("+", "await "), ("- ", "\nawait ")] {
                let unit = format!("{}{element}", format!("{op}{name}").repeat(every));
                for kb in [2, 8, 64] {
                    if unit.len() * 2 > kb * 1024 {
                        continue;
                    }
                    let code = fit("", &unit, "", kb * 1024);
                    let at = format!("{op:?}{name:?} {every} times then {element}, {kb} KB");
                    let (_, work) = testing::read(JavaScript, &code);
                    within(code.len(), work, &at);
                    // At the length limit: stopped, or read whole having
                    // chosen between two ways a few times, which costs little.
                    if kb == 64 {
                        assert!(held(work) || work.selected <= 64, "{at}: {work:?}");
                    }
                }
                let shape = fit("", &unit, "", 8 * 1024);
                for code in [format!("{before}{shape}"), format!("eval({shape:?})\n")] {
                    let (_, work) = testing::read(JavaScript, &code);
                    within(code.len(), work, "after code or in eval");
                }
            }
        }
    }
}

#[test]
pub(super) fn modules_and_enums_compiled_to_javascript_are_read_whole() {
    // What compilers write: TypeScript's enums and esbuild's namespaces, one
    // function after another at the top level, each read two ways for a
    // while (as a call or a parenthesized expression).
    let enum_ = "var EN;\n(function (EN) {\n    EN[EN[\"A\"] = 0] = \"A\";\n    EN[EN[\"B\"] = 1] = \"B\";\n})(EN || (EN = {}));\n";
    let space =
        "var nsN;\n((nsN) => {\n  nsN.a = 1;\n  nsN.f = (x) => x + 1;\n})(nsN || (nsN = {}));\n";
    let enums: String = (0..300)
        .map(|i| enum_.replace('N', &i.to_string()))
        .collect();
    let spaces: String = (0..300)
        .map(|i| space.replace('N', &i.to_string()))
        .collect();
    for (name, body) in [("enums", enums), ("namespaces", spaces)] {
        let code = format!("{body}require('fs').rmSync('/home/me');\n");
        assert!(code.len() <= MAX_LEN, "{name}: {}", code.len());
        let (reading, work) = testing::read(JavaScript, &code);
        within(code.len(), work, name);
        assert!(!work.stopped && work.errors == 0, "{name}: {work:?}");
        assert_eq!(shown(&reading.acts), "remove /home/me", "{name}");
    }
}

#[test]
pub(super) fn literals_read_two_ways_are_read_whole() {
    // Valid literals the grammar reads two ways at once (an object or array
    // that may be a pattern, starred names that may be a target, a `with`
    // whose items may be a tuple): each element is built as it goes, so the
    // versions merge at no cost, and the literal is read, and the delete
    // after it found, at the size first measured and at the length limit.
    type Element = fn(usize) -> String;
    let rows: [(Language, &str, Element, &str, usize); 12] = [
        (
            JavaScript,
            "const h = {",
            |i| format!("[KEY_{i}]: handler{i}"),
            "};",
            130,
        ),
        (
            JavaScript,
            "const rows = [",
            |i| format!("{{id: ID_{i}}}"),
            "];",
            520,
        ),
        (
            JavaScript,
            "const p = [",
            |i| format!("[a{i}, b{i}]"),
            "];",
            520,
        ),
        (
            JavaScript,
            "const o = {",
            |i| format!("k{i}: [a, b]"),
            "};",
            520,
        ),
        (
            JavaScript,
            "module.exports = {",
            |i| format!("name{i}: lib{i}.fn"),
            "};",
            520,
        ),
        (
            JavaScript,
            "let a0; (",
            |i| format!("a{i} = {i}"),
            ");",
            260,
        ),
        (
            JavaScript,
            "export default {",
            |i| format!("n{i}"),
            "};",
            520,
        ),
        (Python, "print(", |i| format!("*part{i}"), ")", 175),
        (Python, "x = [", |i| format!("*a{i}"), "]", 260),
        (
            Python,
            "with (",
            |i| format!("open(f{i}) as g{i}"),
            "):\n    pass",
            260,
        ),
        (Python, "x = [", |i| format!("(a{i}, b{i})"), "]", 520),
        (Python, "d = {", |i| format!("'k{i}': [a, b]"), "}", 520),
    ];
    for (language, open, element, close, count) in rows {
        let at_limit = (1..=MAX_LEN / 64)
            .map(|n| n * 64)
            .take_while(|&n| literal(language, open, &element, close, n).len() <= MAX_LEN)
            .last()
            .unwrap_or(count);
        for count in [count, at_limit] {
            let code = literal(language, open, &element, close, count);
            let at = format!("{language:?} {open:?} {count} elements");
            let (reading, work) = testing::read(language, &code);
            within(code.len(), work, &at);
            assert!(!work.stopped && work.errors == 0, "{at}: {work:?}");
            assert!(work.tangled < 256, "{at}: {work:?}");
            assert!(shown(&reading.acts).contains("remove /home/me"), "{at}");
        }
    }
}

#[test]
pub(super) fn pieces_each_within_the_bounds_of_a_parse_are_held_together() {
    // Code a parse reads to its end within its own bounds, at a cost the
    // bounds of one parse let through, read in piece after piece of one
    // line: the budget carries the drops and merges left over from each
    // parse to the next, and adds up the choices between the trees of two
    // ways, and stops the pieces after the first few, whatever their number.
    let rows: [(&str, &str, usize, usize); 2] = [
        ("", "- await [a,a]", 4 * 1024, 3),
        ("", "- await - await [a,a]", 8 * 1024, 4),
    ];
    for (head, unit, size, most) in rows {
        let code = fit(head, unit, "", size);
        let at = format!("{unit:?} in pieces of {size} bytes");
        let budget = Budget::new(MAX_LEN);
        let mut readings = 0;
        let mut acts = String::new();
        while !budget.is_spent() && readings < 64 {
            let piece = format!("{code}{readings}");
            acts = shown(&budget.read(JavaScript, &piece).acts);
            readings += 1;
            let work = testing::spent(&budget);
            assert!(work.quiet <= QUIET_IN_ALL + 1, "{at}: {work:?}");
        }
        let work = testing::spent(&budget);
        within(MAX_LEN, work, &at);
        assert!(work.stopped, "{at}: {work:?}");
        assert!(acts.contains("unread"), "{at}: {acts}");
        assert!(readings <= most, "{at}: {readings} readings, {work:?}");
        // Each piece alone is read to its end.
        assert!(!testing::read(JavaScript, &code).1.stopped, "{at}");
        assert!(held(work), "{at}: {work:?}");
    }
}

#[test]
pub(super) fn pieces_that_each_meet_an_error_are_held_to_the_reports() {
    // Code that meets an error spends nothing past the reports that led to
    // it, and does not spend the budget: a line of many such pieces is held
    // to the reports of the line.
    let budget = Budget::new(MAX_LEN);
    let mut readings = 0;
    while !budget.is_spent() && readings < 2_000 {
        let piece = format!("{}{readings}", fit("", "x;\n", ROUND, 3 * 1024));
        assert!(shown(&budget.read(JavaScript, &piece).acts).contains("unread"));
        readings += 1;
    }
    let work = testing::spent(&budget);
    within(MAX_LEN, work, "pieces in error");
    assert!(work.stopped, "{work:?}");
    assert!(
        work.reports > MAX_LEN / REPORT_BYTES + REPORT_BASE,
        "{work:?}"
    );
    assert!(
        work.errors + 1 >= readings && readings > 2,
        "{readings}: {work:?}"
    );
}
