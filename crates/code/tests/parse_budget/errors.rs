// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Code the reader does not read for an error, or for the stars and slashes its grammar cannot take.

use shell_cassandra_code::testing::Work;
use shell_cassandra_code::Language::{JavaScript, Python, Ruby};
use shell_cassandra_code::{testing, Language, Understanding};

use crate::common::shown;

use super::{
    fit, not_read_for_an_error, within, HANDED_BASE, HANDED_BYTES, MAX_QUIET, MAX_SELECTED,
    MAX_STARS_AFTER_OPERATORS, ROUND, SELECTED_IN_ALL, SIZES, TANGLE_BASE,
};

#[test]
pub(super) fn the_log_is_read_as_tree_sitter_writes_it() {
    // Each count reads tree-sitter's log by its words. Were they to change,
    // the counts would see nothing: these hold that each still counts what
    // it counts, past the reports a parse makes without the log.
    let before = "x = 1\n".repeat(400);
    // An error after the reports without the log: met as the parser starts
    // to recover from it (`resume version`).
    let erring = format!("{before}if (:\n");
    let work = not_read_for_an_error(Python, &erring, "an error after code");
    assert!(work.quiet > 0 && work.reports > work.quiet, "{work:?}");
    // Versions dropped and merged (`condense`).
    let (_, work) = testing::read(JavaScript, &fit("", "- await [a,a]", "", 8 * 1024));
    assert!(work.tangled > TANGLE_BASE && work.stopped, "{work:?}");
    // A step that goes back through versions merged before, and chooses
    // between the trees of two ways (`select_…`).
    // Stopped by the bound of one parse, well before the bound in all.
    let (_, work) = testing::read(JavaScript, &fit("", "- await ", "", 4 * 1024));
    assert!(work.selected > MAX_SELECTED && work.stopped, "{work:?}");
    assert!(work.selected < SELECTED_IN_ALL, "{work:?}");
    // A literal read two ways builds each element as it goes (`reduce`).
    let literal = format!(
        "{before}const o = {{{}}};\n",
        (0..400)
            .map(|i| format!("[k{i}]: v{i}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let (reading, work) = testing::read(JavaScript, &literal);
    assert!(!work.stopped && work.errors == 0, "{work:?}");
    assert!(work.tangled > 0 && work.tangled < 256, "{work:?}");
    assert_eq!(shown(&reading.acts), "");
}

#[test]
pub(super) fn code_with_an_error_is_not_read_through_it() {
    // Every shape the grammars' recovery from an error made costly, or
    // endless, is stopped by the one rule, where the parser starts to
    // recover: tree-sitter-javascript's recovery that goes round the same
    // tokens with no end (alone, after code, in a function),
    // recoveries that wrap an error never closed, versions merged after an
    // error, a short prefix the parser never recovers from before valid
    // code, and a lexer that goes over comments again after an error. Each
    // is an `Unread` alone at every size, after the reports that led to it.
    let js_prefix = "/* ' */a=.c(e t...{{:o+a;,||#,0x]/";
    let py_prefix = "[...if*+(p*{a,a\n# \n~if 1if p%n e None\neval with*";
    let rows: [(Language, &str, &str, &str); 18] = [
        (JavaScript, ROUND, "x", ""),
        (JavaScript, "", "x;\n", ROUND),
        (JavaScript, "function f() {\n", "x;\n", ROUND),
        (JavaScript, "in ", "%c=>; ", ""),
        (Python, "", ")+\"", ""),
        (Python, "", "if/*a", ""),
        (Python, "", "/*a", ""),
        (Python, "", "%*a", ""),
        (Python, &"//".repeat(64), "+ *open ", ""),
        (JavaScript, js_prefix, "x = 1;\n", ""),
        (Python, py_prefix, "x = 1\n", ""),
        (Python, "!=]0x ]", "\n#", ""),
        (JavaScript, "/*xfrom  @catch", "@/*== ", ""),
        (Ruby, "", "a ?b :c;", ""),
        (Ruby, "", "a *b ", ""),
        (Ruby, "", "a /a ", ""),
        (Ruby, "", "`", ""),
        (Ruby, "[", "a b c;", ""),
    ];
    for (language, head, unit, tail) in rows {
        for kb in SIZES {
            if head.len() + unit.len() + tail.len() > kb * 1024 {
                continue;
            }
            let code = fit(head, unit, tail, kb * 1024);
            let at = format!("{language:?} {head:.20?} {unit:?} {tail:.20?}, {kb} KB");
            let work = not_read_for_an_error(language, &code, &at);
            // The valid code before an error costs what it costs to read;
            // one at the start is met within the reports without the log
            // and the first few with it.
            if tail.is_empty() && head.len() < 64 {
                assert!(work.reports <= MAX_QUIET + 8, "{at}: {work:?}");
            }
        }
    }
    // The round with a long name at its end: each round lexes the name
    // again, so at the largest sizes the run without the log is handed its
    // bytes before the parse reaches the log that sees the error. Either way
    // the code is not read.
    for kb in SIZES {
        let code = fit("c(.c(''.(X%'''\"';", "c", "(=", kb * 1024);
        let at = format!("a long name, {kb} KB");
        let (reading, work) = testing::read(JavaScript, &code);
        within(code.len(), work, &at);
        assert_eq!(shown(&reading.acts), "unread", "{at}");
        assert!(
            work.errors == 1 && !work.stopped
                || work.stopped && work.handed > code.len() * HANDED_BYTES + HANDED_BASE,
            "{at}: {work:?}"
        );
    }
}

/// `code` is refused before it is parsed, for its stars where Python
/// allows none: an `Unread` alone, not understood, and no report made.
pub(super) fn refused(code: &str, at: &str) {
    let (reading, work) = testing::read(Python, code);
    within(code.len(), work, at);
    assert_eq!(shown(&reading.acts), "unread", "{at}");
    assert_eq!(
        (work.reports, work.errors, work.stopped),
        (0, 1, false),
        "{at}: {work:?}"
    );
    let (understood, asked) = testing::understand(Python, code);
    assert_eq!(understood, Understanding::NotUnderstood, "{at}");
    assert_eq!(asked.reports, 0, "{at}: {asked:?}");
    assert!(!shell_cassandra_code::parses(Python, code), "{at}");
}

#[test]
pub(super) fn python_with_stars_where_python_allows_none_is_not_parsed() {
    // Python read two ways at once that never part: tree-sitter merges the
    // two at each token, and at an error, or the end of the code, builds
    // each way through them as a tree of its own, in one step no report
    // sees, in time and memory that grow with the square of the code. Every such shape found
    // holds a star where Python allows none, after an operator (`+*a`,
    // `-*a`, `/*a`, `%*a`, `@*a`, `if +*a`), which Python refuses: such code
    // is not parsed, alone, in a list, a call's arguments or a function's
    // body, in lines of four at the top level, after `if`, with a call, a
    // subscript or a pair in each unit, at any
    // size and after 60 KB of other code. Inside `exec` it is code that
    // raises before it runs: the code act it is.
    let rows: [(&str, &str, &str); 24] = [
        ("", "+*a", ""),
        ("", "-*a", ""),
        ("", "/*a", ""),
        ("", "%*a", ""),
        ("", "@*a\n", "def f(): pass\n"),
        ("x = [", "+*a", "]\n"),
        ("f(", "+*a", ")\n"),
        ("def f():\n    ", "+*a", "\n"),
        ("", "+*a+*a+*a+*a\n", ""),
        ("", "-*a-*a-*a-*a\n", ""),
        ("if ", "+*a", ""),
        ("if", "-*a", ""),
        ("while ", "+*a", ""),
        ("with ", "+*a", ""),
        ("", "+*a+*a+*f(a,a)+*a", ""),
        ("", "+*f(a,a)", ""),
        ("", "+*a+*a+*a+*a+*a+*a+*a+*a+*a[a,a]", ""),
        ("", "+*a+*a+*f(*a,*a)+*a", ""),
        ("", "+*a+*a+*f(a=a,b=a)+*a", ""),
        ("", "+*a+*a+*a[a:a,a:a]+*a", ""),
        ("", "-*a-*a-*f(a,a)-*a", ""),
        ("", "(a)+*anot ", ""),
        (&"//".repeat(64), "+ *open ", ""),
        ("", "a == *b\n", ""),
    ];
    let before = "x = 1\n".repeat(10_000);
    for (head, unit, tail) in rows {
        for kb in SIZES {
            if head.len() + unit.len() + tail.len() > kb * 1024 {
                continue;
            }
            let code = fit(head, unit, tail, kb * 1024);
            refused(&code, &format!("{head:.8?} {unit:?} {tail:?}, {kb} KB"));
        }
        let shape = fit(head, unit, tail, 4 * 1024);
        refused(&format!("{before}{shape}"), &format!("{unit:?} after code"));
        // Inside `exec`, a shape of four stars is the code act it is, code
        // that raises before it runs; past the stars counted on the bytes
        // alone, which see into the string, the code around it is not read
        // either.
        let small = fit(head, unit, tail, head.len() + tail.len() + 8 * unit.len());
        let (reading, work) = testing::read(Python, &format!("exec({small:?})\n"));
        assert!(!shown(&reading.acts).contains("unread"), "{unit:?} in exec");
        assert!(work.errors > 0 && !work.stopped, "{unit:?}: {work:?}");
        let (reading, work) = testing::read(Python, &format!("exec({shape:?})\n"));
        assert_eq!(shown(&reading.acts), "unread", "{unit:?} in exec");
        assert!(work.reports == 0, "{unit:?}: {work:?}");
    }
}

#[test]
pub(super) fn stars_are_counted_only_where_python_allows_none() {
    // A starred expression stands after an opening bracket, a comma, a
    // colon, an assignment, plain or augmented, `in`, `for`, `return`,
    // `yield`, `lambda`, `import` or `except`, or in a string or a comment:
    // none is counted. A string ends where Python ends it: in a raw string a
    // backslash keeps the quote after it, and a format string's field may
    // hold strings of its own.
    let stars = |code: &str| testing::scan(Python, code).1;
    for code in [
        "[*a]",
        "f(*a, **k)",
        "x = *a, b",
        "parts += *'ab',",
        "x <<= *a,",
        "a ** b",
        "print(*a, sep='')",
        "for x in *a, b: pass",
        "return *a, b",
        "yield *a, b",
        "def f(*args: *Ts): pass",
        "x: tuple[*Ts, int]",
        "lambda *a: 0",
        "from m import *",
        "except* ValueError: pass",
        "a = b * c",
        "f(a)*b",
        "s = 'a + *b'",
        "s = \"\"\"\n/* a C comment */\n\"\"\"",
        "# a + *b",
        "def f(a, *, b): pass",
        "case [*rest]: pass",
        r#"QUOTE = r"\"" ; HELP = "- *a* - *b* - *c* - *d* - *e*""#,
        r"p = r'[a-z\']*|\*|/' ; h = '- *a* - *b*'",
        "h = f\"{'{'} - *a* - *b* - *c* - *d* - *e*\"",
        "h = f\"{d[\"k\"]} - *a* - *b* - *c* - *d* - *e*\"",
        "h = f'{a!r:*>10}'",
    ] {
        assert_eq!(stars(code), 0, "{code:?}");
    }
    // After an operator, or a keyword that takes an operand, and in a
    // replacement field of a format string: counted.
    for (code, count) in [
        ("+*a+*a", 2),
        ("a == *b", 1),
        ("x <= *a", 1),
        ("not *a", 1),
        ("@*a", 1),
        ("if +*a", 1),
        ("a * *b", 1),
        ("a ** *b", 1),
        ("f\"{a + *b}\"", 1),
        ("x = -*a", 1),
        (r"q = r'\'' + *a", 1),
    ] {
        assert_eq!(stars(code), count, "{code:?}");
    }
}

#[test]
pub(super) fn a_few_stars_where_python_allows_none_refuse_the_code() {
    // Past the bound only, after an operator, after a keyword and in a
    // format string's field alike: four such stars are parsed, and five
    // are not.
    for star in ["y = (-*a)\n", "y = (not *a)\n", "y = f'{a + *b}'\n"] {
        let four = "x = a\n".to_string() + &star.repeat(MAX_STARS_AFTER_OPERATORS);
        assert!(testing::read(Python, &four).1.reports > 0, "{star:?}");
        refused(&(four + star), &format!("five of {star:?}"));
    }
}

#[test]
pub(super) fn real_python_with_stars_in_its_strings_is_read() {
    // Real code whose strings hold what looks like a star after an
    // operator: raw strings that end in an escaped quote (as pygments'
    // lexers write their patterns), a format string's field that holds a
    // string, and a field that holds the string's own quote (Python 3.12).
    // Each is read, and the delete after it found.
    let pattern = r"    (r'([a-z_][a-zA-Z0-9_\']*=?|<<|>>|==|<=|<|>=|>|\+|-|~|\*|/|%|^|&&|&|\||\[\]=?)', Name.Function),";
    let rows = [
        format!(
            "from pygments.token import Name\nTOKENS = [\n{}\n]\n",
            [pattern; 5].join("\n")
        ),
        "QUOTE = r\"\\\"\" ; HELP = \"- *a* - *b* - *c* - *d* - *e*\"\n".to_string(),
        "print(f\"{'{'} - *a* - *b* - *c* - *d* - *e*\")\n".to_string(),
        "d = {\"k\": 1}\nprint(f\"{d[\"k\"]} - *a* - *b* - *c* - *d* - *e*\")\n".to_string(),
    ];
    for row in rows {
        let code = format!("import shutil\n{row}shutil.rmtree('/home/me')\n");
        assert_eq!(testing::scan(Python, &code).1, 0, "{row}");
        let (reading, work) = testing::read(Python, &code);
        assert!(!work.stopped && work.errors == 0, "{row}: {work:?}");
        assert_eq!(shown(&reading.acts), "remove /home/me", "{row}");
    }
}

/// `code` is not parsed, refused as code that does not parse or as code
/// not read: an `Unread` alone, not understood, and no report made.
pub(super) fn refused_unparsed(language: Language, code: &str, at: &str) -> Work {
    let (reading, work) = testing::read(language, code);
    within(code.len(), work, at);
    assert_eq!(shown(&reading.acts), "unread", "{at}");
    assert_eq!(work.reports, 0, "{at}: {work:?}");
    assert!(work.stopped || work.errors == 1, "{at}: {work:?}");
    let (understood, asked) = testing::understand(language, code);
    assert_eq!(understood, Understanding::NotUnderstood, "{at}");
    assert_eq!(asked.reports, 0, "{at}: {asked:?}");
    work
}

/// `code` is not read, and not parsed: an `Unread` alone, not understood,
/// and no report made.
pub(super) fn not_parsed(language: Language, code: &str, at: &str) -> Work {
    let (reading, work) = testing::read(language, code);
    within(code.len(), work, at);
    assert_eq!(shown(&reading.acts), "unread", "{at}");
    assert!(work.stopped && work.reports == 0, "{at}: {work:?}");
    let (understood, asked) = testing::understand(language, code);
    assert_eq!(understood, Understanding::NotUnderstood, "{at}");
    // Not parsed either (the strict subset may refuse the code before it
    // asks for a parse).
    assert_eq!(asked.reports, 0, "{at}: {asked:?}");
    work
}
