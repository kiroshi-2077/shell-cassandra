// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Code the scan of the text refuses or counts: its depth, its length, odd spaces, strings and comments.

use shell_cassandra_code::Language::{JavaScript, Perl, Python, Ruby};
use shell_cassandra_code::{testing, Language, MAX_TREE_DEPTH};

use crate::common::shown;

use super::errors::{not_parsed, refused, refused_unparsed};
use super::{fit, MAX_AWAITED_SLASHES, MAX_LEN};

#[test]
pub(super) fn javascript_with_await_before_a_slash_is_not_read() {
    // tree-sitter-javascript reads an `await` before a `/` both as a name
    // divided and as the keyword before a regular expression; inside a
    // bracket, a template's field or a conditional left open, the two ways
    // merge at each one, and each merge goes back through the whole stack,
    // which grows with the code, in time that grows with its square and
    // recursion as deep as the stack. More than four such `await`s,
    // anywhere in the text, and the
    // code is not read, before it is parsed: alone, after 60 KB of other
    // code and inside `eval`.
    let before = "x = 1;\n".repeat(8_500);
    for opener in ["(", "(a,", "`${", "a?a:", "a?", "a(", "!(", "f(a,", "{a:"] {
        for keyword in ["", "typeof ", "void "] {
            for after in ["/", "/(", "/\t", "/a", "\n/", " /"] {
                let unit = format!("{opener}{keyword}await {after}");
                for kb in [2, 8, 64] {
                    let code = fit("", &unit, "", kb * 1024);
                    let work = not_parsed(JavaScript, &code, &format!("{unit:?}, {kb} KB"));
                    assert!(work.marks > MAX_AWAITED_SLASHES, "{unit:?}: {work:?}");
                }
                let shape = fit("", &unit, "", 4 * 1024);
                not_parsed(JavaScript, &format!("{before}{shape}"), "after code");
                // In `eval`, the code it runs is not read, whatever its
                // escapes hide of it from a scan of the text around it.
                let (reading, work) = testing::read(JavaScript, &format!("eval({shape:?})\n"));
                assert!(shown(&reading.acts).starts_with("unread"), "{unit:?}");
                assert!(work.stopped, "{unit:?} in eval: {work:?}");
            }
        }
    }
    // Past the bound only: four are read, five are not.
    let awaited = |n: usize| {
        let values: Vec<String> = (0..n).map(|i| format!("await /a{i}/")).collect();
        format!(
            "async function f() {{ return [{}]; }}\nrequire('fs').rmSync('/home/me');\n",
            values.join(", ")
        )
    };
    let (reading, work) = testing::read(JavaScript, &awaited(MAX_AWAITED_SLASHES));
    assert_eq!(shown(&reading.acts), "remove /home/me", "{work:?}");
    not_parsed(JavaScript, &awaited(MAX_AWAITED_SLASHES + 1), "five");
}

#[test]
pub(super) fn code_nested_past_the_walk_s_depth_is_not_read() {
    // The parser goes back through its stack, as deep as the openers left
    // unclosed, by recursion: past the depth the reader walks, code is not
    // read, before it is parsed, by bracket, a format string's field and a
    // template's field alike; within it, it is read.
    let rows: [(Language, &str, &str, &str); 17] = [
        (Python, "(", "a", ")"),
        (Python, "[", "a", "]"),
        (Python, "{1:", "a", "}"),
        (Python, "f'{", "a", "}'"),
        (JavaScript, "(", "a", ")"),
        (JavaScript, "[", "a", "]"),
        (JavaScript, "{a:", "a", "}"),
        (JavaScript, "`${", "a", "}`"),
        (Ruby, "(", "a", ")"),
        (Ruby, "[", "a", "]"),
        (Ruby, "{a=>", "a", "}"),
        (Ruby, "begin ", "a", " end"),
        (Ruby, "a do ", "a", " end"),
        (Ruby, "-> { ", "a", " }"),
        (Perl, "(", "a", ")"),
        (Perl, "[", "a", "]"),
        (Perl, "{", "a", "}"),
    ];
    for (language, open, middle, close) in rows {
        let levels = testing::scan(language, open).0;
        let (head, tail) = match language {
            Python => ("x = ", "\nimport shutil\nshutil.rmtree('/home/me')\n"),
            JavaScript => ("x = ", ";\nrequire('fs').rmSync('/home/me');\n"),
            Ruby => ("x = ", "\nFile.delete('/home/me')\n"),
            Perl => ("$x = ", ";\nunlink('/home/me');\n"),
        };
        let nested = |depth: usize| {
            let count = depth / levels;
            format!(
                "{head}{}{middle}{}{tail}",
                open.repeat(count),
                close.repeat(count)
            )
        };
        let at = format!("{language:?} {open:?}");
        let code = nested(MAX_TREE_DEPTH);
        let (_, work) = testing::read(language, &code);
        assert!(!work.stopped && work.reports > 0, "{at}: {work:?}");
        assert!(work.depth <= MAX_TREE_DEPTH, "{at}: {work:?}");
        let work = not_parsed(language, &nested(MAX_TREE_DEPTH + levels), &at);
        assert!(work.depth > MAX_TREE_DEPTH, "{at}: {work:?}");
    }
}

#[test]
pub(super) fn code_past_the_length_limit_is_not_read() {
    // The longest code the reader reads: past it, code is not read, before
    // it is parsed, whatever it is.
    for (language, unit) in [
        (JavaScript, "(await /"),
        (JavaScript, "x = 1;\n"),
        (Python, "x = 1\n"),
        (Ruby, "x = 1\n"),
        (Perl, "$x = 1;\n"),
    ] {
        let code = fit("", unit, "", 4 * MAX_LEN);
        not_parsed(language, &code, unit);
        let code = fit("", unit, "", MAX_LEN + unit.len());
        not_parsed(language, &code, unit);
    }
}

/// The spaces both grammars pass over that are not ASCII ones.
pub(super) const ODD_SPACES: [&str; 12] = [
    "\u{200b}", "\u{2060}", "\u{feff}", "\u{a0}", "\x0b", "\u{3000}", "\u{85}", "\u{1680}",
    "\u{2007}", "\u{202f}", "\u{205f}", "\u{2028}",
];

#[test]
pub(super) fn code_with_spaces_only_its_grammar_passes_over_is_not_read() {
    // A space the grammar passes over where the scan once read a name
    // (`+\u{200b}*a` scanned as `+`, a name and `*`, no star counted, and
    // parsed with its stars; an `await` and a `/` with one between them read
    // as no `await` before a `/`): more than four of them outside the
    // strings and comments, and the code is not read, before it is parsed,
    // whatever the shape; four, and it is parsed.
    for space in ODD_SPACES {
        let rows: [(Language, String); 5] = [
            (Python, format!("+{space}*a")),
            (Python, format!("-{space}*a")),
            (
                Python,
                format!("+{space}*a+{space}*a+{space}*a+{space}*a\n"),
            ),
            (JavaScript, format!("(a,await{space}/(")),
            (JavaScript, format!("(await{space}/")),
        ];
        for (language, unit) in rows {
            for kb in [1, 8, 64] {
                let code = fit("", &unit, "", kb * 1024);
                let work = not_parsed(language, &code, &format!("{unit:?}, {kb} KB"));
                assert!(work.marks > 0 || work.depth > 0, "{unit:?}: {work:?}");
            }
        }
        let tail = |language| match language {
            Python => "import shutil\nshutil.rmtree('/home/me')\n",
            JavaScript => "require('fs').rmSync('/home/me');\n",
            Ruby => "File.delete('/home/me')\n",
            Perl => "unlink('/home/me');\n",
        };
        for language in [Python, JavaScript] {
            let line = format!("x = 1 +{space}2\n");
            // JavaScript's scanner asks the host's C library about such a
            // space, and the libraries disagree past ASCII: one is enough
            // for it not to be read (see `tests/host_classes.rs`).
            if language == JavaScript && !space.is_ascii() {
                not_parsed(language, &(line + tail(language)), "one");
                continue;
            }
            let four = line.repeat(4) + tail(language);
            // Read, and the delete found where the grammar takes the space
            // for one (tree-sitter-python takes no Unicode space but a few).
            let (reading, work) = testing::read(language, &four);
            assert!(!work.stopped, "{space:?}: {work:?}");
            if work.errors == 0 {
                assert_eq!(shown(&reading.acts), "remove /home/me", "{space:?}");
            }
            not_parsed(language, &(line.repeat(5) + tail(language)), "five");
        }
    }
}

#[test]
pub(super) fn python_strings_start_where_its_grammar_starts_them() {
    // tree-sitter-python takes any run of `f`, `t`, `r`, `b` and `u`
    // before a quote for a string's prefix, and a backtick for a quote
    // (a backtick before a triple quote is the start of a string to the
    // grammar, as it is to the scan).
    for prefix in ["ff", "fu", "fff", "Ft", "tR", "uF", "rTb"] {
        let unit = format!("{prefix}'{{a + *b}}'\n");
        refused(&fit("", &unit, "", 4 * 1024), &unit);
    }
    for head in ["x = `'''`\n", "x = `\"\"\"`\n", "`a`\n"] {
        refused(&fit(head, "+*a", "", 4 * 1024), head);
        refused(&format!("{head}x = 1\n"), head);
    }
}

#[test]
pub(super) fn what_hides_from_the_scan_of_the_text_is_counted_on_its_bytes() {
    // A head that the scan of the text reads otherwise than the grammar
    // does hides what comes after it from that scan: a named escape whose
    // braces hold quotes (`f"\N{"""}"`), a format spec that holds a quote
    // (`f"{a:"}"""`), a backslash before a NUL (a line's continuation to
    // tree-sitter-python), a `lambda:` or `:=` in a field; and in
    // JavaScript a BOM, a space or a line before a hashbang, a CR in an
    // HTML-like comment or a regular expression, U+2028 in one, a
    // backslash and a CRLF in a string, and `export` read as a name. Counted on the
    // bytes alone, the stars, the `await`s and the brackets are not read
    // past their bounds, whatever comes before them.
    let python_heads = [
        "x = f\"\\N{\"\"\"}\"\n",
        "x = f\"{a:\"}\"\"\"\n",
        "x = f\"{lambda: 1}\"\n",
        "x = f\"{y:=1}\"\n",
        "",
    ];
    for head in python_heads {
        for unit in ["+*a +*a +*a +*a\n", "+\\\0*a", "(+*a"] {
            for kb in [2, 8] {
                let code = fit(head, unit, "", kb * 1024);
                refused_unparsed(Python, &code, &format!("{head:?} {unit:?}, {kb} KB"));
            }
        }
        let code = format!("{head}{}", "(".repeat(testing::MAX_RAW_DEPTH + 1));
        refused_unparsed(Python, &code, &format!("{head:?} then brackets"));
    }
    let javascript_heads = [
        "\u{feff}#!`\n",
        "\n#!`\n",
        " #!`\n",
        "<!-- a\r`\n",
        "x = 'a\\\r\n`';\n",
        "x = /a\r`/;\n",
        "x = /a\u{2028}`/;\n",
        "x = export <a>\n",
        "",
    ];
    for head in javascript_heads {
        for unit in ["f(...await /", "(a,await /(", "x.await /"] {
            for kb in [2, 48] {
                let code = fit(head, unit, "", kb * 1024);
                let work = not_parsed(JavaScript, &code, &format!("{head:?} {unit:?}, {kb} KB"));
                assert!(
                    work.marks > MAX_AWAITED_SLASHES,
                    "{head:?} {unit:?}: {work:?}"
                );
            }
        }
        let code = format!("{head}{}", "(".repeat(testing::MAX_RAW_DEPTH + 1));
        not_parsed(JavaScript, &code, &format!("{head:?} then brackets"));
    }
    // Real code is within the bounds counted on its bytes: the stars in its
    // strings (`c == '*'`), its brackets in strings and comments.
    let real = "import shutil\nif c == '*' or c in '+-*/':\n    pass\n\"\"\"\n- *a*\n- *b*\n\"\"\"\nshutil.rmtree('/home/me')\n";
    let (reading, work) = testing::read(Python, real);
    assert_eq!(shown(&reading.acts), "remove /home/me", "{work:?}");
}

#[test]
pub(super) fn javascript_conditionals_on_lines_of_their_own_are_read() {
    // A conditional opens no level the scan counts: 405 lines of them
    // without semicolons, which once counted a level for each, are read.
    let lines: String = (0..405)
        .map(|i| "const vN = flagN ? leftN : rightN\n".replace('N', &i.to_string()))
        .collect();
    let code = lines + "require('fs').rmSync('/home/me')\n";
    let (reading, work) = testing::read(JavaScript, &code);
    assert!(!work.stopped, "{work:?}");
    assert_eq!(shown(&reading.acts), "remove /home/me");
}

#[test]
pub(super) fn what_a_comment_holds_cancels_nothing_counted_before_it() {
    // Closers in a comment once cancelled the openers before them on the
    // bytes alone: after a head that misleads the reading of the text,
    // `{a:` 400 times then `/*` and `}` 400 times and `*/`, repeated to
    // 48 KB, nests some 12,000 blocks to the grammar and overflowed a thread
    // of 1 MiB; and a `#` hid the star after it from the back-scan, so
    // `+#\n*a` repeated behind a misleading head took 1.86 GB at 8 KB. Now
    // an opener counts wherever it is and a closer in a comment closes only
    // what the comment opened, and a star is looked for on both sides of a
    // comment.
    let unit = "{a:".repeat(400) + "/*" + &"}".repeat(400) + "*/";
    for head in [
        "<!-- a\r`\n",
        "\n#!`\n",
        "\u{feff}#!`\n",
        "x = 'a\\\r\n`';\n",
        "x = /a\r`/;\n",
        "",
    ] {
        let code = fit(head, &unit, "", 48 * 1024);
        // Whatever the reading of the text sees behind a head, the count on
        // the bytes refuses the code.
        not_parsed(
            JavaScript,
            &code,
            &format!("{head:?} blocks closed in comments"),
        );
    }
    let balanced = "<!-- a\r`\n".to_string() + &unit.repeat(32) + &"}".repeat(12_800);
    not_parsed(
        JavaScript,
        &balanced[..balanced.len().min(MAX_LEN)],
        "balanced on the bytes",
    );
    for head in ["x = f\"\\N{\"\"\"}\"\n", "x = f\"{a:\"}\"\"\"\n", ""] {
        for unit in ["+#\n*a", "-#\n*a", "+ #+\n*a", "+\\\n#\n*a"] {
            for kb in [2, 8, 16] {
                let code = fit(head, unit, "", kb * 1024);
                refused_unparsed(Python, &code, &format!("{head:?} {unit:?}, {kb} KB"));
            }
        }
    }
    // An `await` past an HTML-like comment before a `/`.
    let code = fit("", "(await <!--c\n/", "", 4 * 1024);
    let work = not_parsed(JavaScript, &code, "await past an HTML-like comment");
    assert!(work.marks > MAX_AWAITED_SLASHES, "{work:?}");
    // An `await` past an HTML-like comment that runs past a carriage return
    // and ends at a line feed, U+2028 or U+2029, before a `/`.
    for end in ["\n", "\u{2028}", "\u{2029}"] {
        for comment in ["-->", "<!--"] {
            let unit = format!("await\n{comment}\ra{end}/a/\n");
            let code = unit.repeat(150);
            let work = not_parsed(JavaScript, &code, &format!("{unit:?}"));
            assert!(work.marks > MAX_AWAITED_SLASHES, "{unit:?}: {work:?}");
        }
    }
}

/// A literal of `count` elements made by `element`, between `open` and
/// `close`, after `head`, and a delete of `/home/me` after it.
pub(super) fn literal(
    language: Language,
    open: &str,
    element: &dyn Fn(usize) -> String,
    close: &str,
    count: usize,
) -> String {
    let (head, tail) = match language {
        JavaScript => (
            "const fs = require('fs');\n",
            "\nfs.rmSync('/home/me', {recursive: true});\n",
        ),
        Python => ("import shutil\n", "\nshutil.rmtree('/home/me')\n"),
        Ruby => ("", "\nFile.delete('/home/me')\n"),
        Perl => ("", "\nunlink('/home/me');\n"),
    };
    let elements: Vec<String> = (0..count).map(element).collect();
    format!("{head}{open}{}{close}{tail}", elements.join(", "))
}
