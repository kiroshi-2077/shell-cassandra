//! The tests of the count of pipes, here-documents and brackets in a line.

use super::*;

fn read(text: &str, shell: Shell) -> String {
    let counted = match shell {
        Shell::Posix => posix(text.as_bytes()),
        _ => cmd(text.as_bytes()),
    };
    String::from_utf8_lossy(&counted.bytes).into_owned()
}

#[test]
fn literals_are_skipped_and_what_cannot_be_followed_is_counted() {
    for (text, counted) in [
        ("echo 'a(b' c", "echo x c"),
        ("echo $'a\\'(' c", "echo $x c"),
        ("echo \\'(( c", "echo \\'(( c"),
        ("echo \"it's\" '('", "echo \"it's\" x"),
        ("echo 'open (", "echo 'open ("),
        // A comment's quote starts nothing.
        ("# it's\necho ((", "# it's\necho (("),
        ("a#'b' 'c'", "a#x x"),
        // Bodies: quoted, plain, and those that may run something.
        ("cat <<'E'\n(((\nE\necho", "cat <<'E'\necho"),
        ("cat <<\"E\" >x\n(((\nE\n", "cat <<\"E\" >x\n"),
        ("cat <<-\\E\n(\n\tE\n'('", "cat <<-\\E\nx"),
        ("cat <<E\na(b\nE\n", "cat <<E\n"),
        // A plain delimiter may start with an underscore and hold one.
        ("cat <<_E\na(b\n_E\n", "cat <<_E\n"),
        ("cat <<E_1\na(b\nE_1\n", "cat <<E_1\n"),
        ("cat <<E\n$(a)\nE\n", "cat <<E\n$(a)\nE\n"),
        ("cat <<E\na \\\nE\n", "cat <<E\na \\\nE\n"),
        ("cat <<'E'\n(\n", "cat <<'E'\n(\n"),
        ("echo $((1<<2))\n'('", "echo $((1<<2))\nx"),
        ("cat <<$x\n'('\n$x\n", "cat <<$x\n'('\n$x\n"),
        ("cat <<'A' <<B\na\nA\n(\nB\n'('", "cat <<'A' <<B\nx"),
        // A body that starts with a backslash (after blank lines) is
        // read by the grammar as code, so it is counted; one whose first
        // line is anything else is a literal, a later backslash or not.
        ("cat <<'E'\n\\x(\nE\necho", "cat <<'E'\n\\x(\nE\necho"),
        ("cat <<'E'\n \n\t\\x(\nE\n", "cat <<'E'\n \n\t\\x(\nE\n"),
        ("cat <<E\n\\x(\nE\n", "cat <<E\n\\x(\nE\n"),
        ("cat <<'E'\nq\n\\x(\nE\necho", "cat <<'E'\necho"),
        ("cat <<'E'\n (\n\\x\nE\necho", "cat <<'E'\necho"),
        // The grammar ends a body at a line that starts with the
        // delimiter after the blanks at the start of the line (for every
        // here-document, not only `<<-`), and reads the rest as code, so
        // the rest is counted, and all that follows it: the body before
        // it is a literal as before. A delimiter and a blank, a `\r` or
        // more is one, and so is one after blanks, the first or the last
        // of several here-documents and one in a substitution.
        ("cat <<'E'\nq(\nE x(\n'('", "cat <<'E'\nE x(\n'('"),
        ("cat <<'E'\nE(\n'('", "cat <<'E'\nE(\n'('"),
        ("cat <<'E'\nEOF\n'('", "cat <<'E'\nEOF\n'('"),
        ("cat <<E\nE\r\n'('", "cat <<E\nE\r\n'('"),
        ("cat <<-E\n\t\tE (\n'('", "cat <<-E\n\t\tE (\n'('"),
        ("cat <<'E'\n E(\n'('", "cat <<'E'\n E(\n'('"),
        (
            "cat <<E\n \t\x0b\x0cE (\n'('",
            "cat <<E\n \t\x0b\x0cE (\n'('",
        ),
        ("cat <<'E'\n x\n E\n'('", "cat <<'E'\n E\n'('"),
        (
            "cat <<'A' <<'B'\nA\nB x(\n'('",
            "cat <<'A' <<'B'\nB x(\n'('",
        ),
        (
            "cat <<'A' <<'B'\nA x\nB(\n'('",
            "cat <<'A' <<'B'\nA x\nB(\n'('",
        ),
        (
            "echo $(cat <<'E'\nE (\n) '('",
            "echo $(cat <<'E'\nE (\n) '('",
        ),
        // The exact line that comes first ends the body, and what
        // follows it is code as ever.
        ("cat <<'E'\n(\nE\nE(\n'('", "cat <<'E'\nE(\nx"),
        // A substitution is walked to its `)`, in a string or not; a
        // backquote in a string ends the walk.
        ("echo \"$(echo ')')\" '('", "echo \"$(echo x)\" x"),
        (
            "echo \"a $(b \"$(c)\" ')') d\" '('",
            "echo \"a $(b \"$(c)\" x) d\" x",
        ),
        (
            "git commit -m \"$(cat <<'EOF'\n| a | (b |\nEOF\n)\" '('",
            "git commit -m \"$(cat <<'EOF'\n)\" x",
        ),
        ("echo $(cat <<'E'\n(\nE\n) '('", "echo $(cat <<'E'\n) x"),
        ("echo \"$((1<<2))\" '('", "echo \"$((1<<2))\" x"),
        ("echo \"`a`\" '('", "echo \"`a`\" '('"),
        // A `case` in brackets ends the walk: its `)` opened nothing.
        (
            "x=\"$(case a in a) ;; esac)\" '('",
            "x=\"$(case a in a) ;; esac)\" '('",
        ),
        // In arithmetic, `<<` is a shift and starts no here-document.
        ("((x=1<<y))\n'('\ny\n", "((x=1<<y))\nx\ny\n"),
        ("echo $((1<<y))\n'('\ny\n", "echo $((1<<y))\nx\ny\n"),
        ("echo $[1<<y]\n'('\ny\n", "echo $[1<<y]\nx\ny\n"),
        ("echo $[a[1]<<y]\n'('\ny\n", "echo $[a[1]<<y]\nx\ny\n"),
        ("((x=1)); cat <<y\n'('\ny\n", "((x=1)); cat <<y\n"),
    ] {
        assert_eq!(read(text, Shell::Posix), counted, "{text:?}");
    }
    for (text, counted) in [
        ("echo \"a & b\" & c", "echo x & c"),
        ("echo ^\"a & b\" & c", "echo ^\"a & b\" & c"),
        ("echo \"a &\nb\"", "echo \"a &\nb\""),
    ] {
        assert_eq!(read(text, Shell::Cmd), counted, "{text:?}");
    }
}

#[test]
fn a_pair_in_cmd_counts_once() {
    for separator in ["& ", "| ", "&& ", "|| "] {
        let line = |n| format!("echo {}", separator.repeat(n));
        assert!(
            too_tangled(&line(400), Shell::Cmd, &mut 0).is_none(),
            "{separator}"
        );
        assert!(
            too_tangled(&line(401), Shell::Cmd, &mut 0).is_some(),
            "{separator}"
        );
    }
}

#[test]
fn a_pipe_in_double_quotes_is_text() {
    let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0);
    assert!(pipes(&format!("echo \"{}\"", "| a ".repeat(1_000))).is_none());
    assert!(pipes(&format!("echo a # {}", "| a ".repeat(1_000))).is_none());
    assert!(pipes(&"a | ".repeat(401)).is_some());
    assert!(pipes(&"a | ".repeat(400)).is_none());
    assert!(pipes(&"a || ".repeat(1_000)).is_none());
}

#[test]
fn a_here_document_body_past_its_code_lines_adds_no_pipes_to_the_line() {
    let total = |text: &str| {
        let mut piped = 0;
        let found = too_tangled(text, Shell::Posix, &mut piped);
        (found.is_some(), piped)
    };
    // The lines the grammar reads as code count, in a body that starts
    // with a backslash; the body after them does not, however many
    // pipes it holds, and the pipes of a pipeline in it count for the
    // pipeline as they did.
    assert_eq!(total("cat <<'E'\n\\a|b|c\n$|x|\nE\n"), (false, 2));
    assert_eq!(
        total("cat <<'E'\n\\a|b\n\\c|d\n$|x|\n\\e|f\nE\n"),
        (false, 2)
    );
    assert_eq!(total("cat <<'E'\n\\a|b\n$|x|\nE\na|b\n"), (false, 2));
    let body = format!("cat <<'E'\n\\a\n{}E\n", "x|y|z\n".repeat(5_000));
    assert!(!total(&body).0, "a table is no pipes");
    let body = format!("cat <<'E'\n\\a\nx\n{}E\n", "\\a|b\n".repeat(5_000));
    assert!(!total(&body).0, "the lines past the first are the body");
    let body = format!("cat <<'E'\n{}E\n", "\\a|b\n".repeat(5_000));
    assert!(total(&body).0, "lines that start with one are code");
    // An escaped `|` is a word, and the one after it a pipe.
    assert_eq!(total("a \\| b"), (false, 0));
    assert_eq!(total("a \\|| b"), (false, 1));
    assert!(!total(&"a \\| b;".repeat(5_000)).0);
}

#[test]
fn the_lines_of_a_body_the_grammar_reads_as_code_stop_where_it_cannot_tell() {
    let lines = |body: &str| code_lines(body.as_bytes());
    assert_eq!(lines("\\a\n\\b\nx\n\\c\n"), 6);
    assert_eq!(lines("\n  \n\t\\a\r\nx\n"), 9);
    assert_eq!(lines("x\n\\a\n"), 0);
    assert_eq!(lines("\\a\n  \nx\n"), 6);
    assert_eq!(lines(""), 0);
    // A line that may go on, or open something that does, makes all of
    // the body code.
    for line in [
        "\\a\\", "\\a|", "\\a&&", "\\a \"", "\\a '", "\\a `", "\\a (", "\\a <<E",
    ] {
        let body = format!("{line}\nx\n");
        assert_eq!(lines(&body), body.len(), "{line:?}");
    }
    // An even run of backslashes, and a trailing blank, do not.
    for line in ["\\a\\\\", "\\a ", "\\a \r", "\\a&", "\\a||b", "\\a<b"] {
        let body = format!("{line}\nx\n");
        assert_eq!(lines(&body), line.len() + 1, "{line:?}");
    }
}

#[test]
fn the_first_word_of_a_line_is_in_command_position() {
    // `case` opens its group, so the `)` that ends a pattern leaves the
    // next word in command position, and a `{` there opens a group that
    // a `;` in it ends the pipeline back to: the two pipes of the
    // pattern, not none.
    let pipes = |n: usize| {
        let line = format!("case x in a|b|c) {{ :; {}:; }}", ":|".repeat(n));
        too_tangled(&line, Shell::Posix, &mut 0).is_some()
    };
    assert!(!pipes(398));
    assert!(pipes(399));
}

#[test]
fn an_escaped_operator_is_a_word_and_a_pipe_after_it_is_a_pipe() {
    let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0).is_some();
    // `\||` is an escaped pipe, which counts as one as `\|` does, and
    // a pipe: not a `||`, which the grammar reads as a pipeline of this
    // many stages (4 GB at the length limit).
    for unit in ["\\||", "\\|\\||"] {
        let stages = if unit.len() == 3 { 100 } else { 67 };
        let line = |n: usize| format!("echo {}", unit.repeat(n));
        assert!(!pipes(&line(stages)), "{unit}");
        assert!(pipes(&line(stages * 2 + 2)), "{unit}");
        let body = |n: usize| format!("cat <<'E'\n{}\nE", unit.repeat(n));
        assert!(pipes(&body(stages * 2 + 2)), "{unit}");
        // Not at the start of the body: it is a literal.
        let later = format!("cat <<'E'\nq\n{}\nE", unit.repeat(500));
        assert!(!pipes(&later), "{unit}");
    }
    // A `;` or `&` that is escaped ends no pipeline, so the pipes
    // around it are one.
    for unit in ["\\;a|", "\\&a|", "\\;|", "\\&|"] {
        assert!(pipes(&format!("a{}", unit.repeat(401))), "{unit}");
        assert!(!pipes(&format!("a{}", unit.repeat(399))), "{unit}");
    }
    // An escaped backslash escapes nothing: `\\||` is a list, and
    // `\\;` ends the pipeline.
    for unit in ["a\\\\|| ", "a\\\\; a | "] {
        assert!(!pipes(&unit.repeat(1_000)), "{unit}");
    }
    // The word `a||` and a `||` after a blank are lists as before.
    assert!(!pipes(&"a || ".repeat(1_000)));
    assert!(!pipes(&"\\| ||".repeat(1_000)));
}

#[test]
fn a_line_that_starts_with_the_delimiter_ends_the_body_and_the_rest_is_code() {
    let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0).is_some();
    // The grammar ends a body at a line that starts with the delimiter
    // after the blanks at the start of the line (for every here-document,
    // not only `<<-`), and reads the rest of the line as code (4.9 s and
    // 4.5 GB at the length limit for `\||`, 11 s and 9 GB for `a|`, 14.6 s
    // and 6.7 GB after a blank), where the shell ends it only at the
    // delimiter alone: the count follows the grammar.
    for (head, tail) in [
        ("cat <<'E'\nE", "\nE"),
        ("cat <<'E'\nE ", "\nE"),
        ("cat <<'E'\nE\r", "\nE"),
        ("cat <<E\nE ", "\nE"),
        ("cat <<E >f\nE;", "\nE"),
        ("cat <<-E\n\t\tE ", "\nE"),
        ("cat <<'E'\n E", "\nE"),
        ("cat <<'E'\n E ", "\nE"),
        ("cat <<-'E'\n  E ", "\nE"),
        ("cat <<E\n\r\x0b\x0cE ", "\nE"),
        ("python3 <<'E'\n\tE ", "\nE"),
        ("python3 <<'E'\nE ", "\nE"),
        ("cat <<'A' <<'B'\nx\nA\nB ", "\nB"),
        ("cat <<'A' <<'B'\nA ", "\nB\nB"),
        ("echo \"$(cat <<'E'\nE ", "\nE\n)\""),
    ] {
        for unit in ["\\||", "\\;a|", "a|"] {
            let at = |n: usize| format!("{head}{}{tail}", unit.repeat(n));
            assert!(pipes(&at(401)), "{head:?} {unit}");
            assert!(!pipes(&at(100)), "{head:?} {unit}");
        }
    }
    // A line that does not start with it, after its blanks, is body, and
    // a body of text is a literal; so is the body before the line that
    // does.
    for (head, tail) in [
        ("cat <<'E'\nq", "\nE"),
        ("cat <<'E'\n x E", "\nE"),
        ("cat <<-'E'\n\tx E", "\nE"),
        ("cat <<'E'\n\tx E", "\nE"),
        ("cat <<'EE'\nE", "\nEE"),
        ("cat <<'A'\nq", "\nA\n(;) "),
    ] {
        let line = format!("{head}{}{tail}", "a|".repeat(1_000));
        assert!(!pipes(&line), "{head:?}");
    }
    let before = format!("cat <<'E'\n{}\nE \\|||\n", "a|".repeat(1_000));
    assert!(!pipes(&before));
    // The first line that starts with it is the end, as the grammar
    // reads it: what is after it is not a literal even if the exact
    // line comes later.
    let later = format!("cat <<'E'\nE {}\nE\n", "a|".repeat(401));
    assert!(pipes(&later));
}

#[test]
fn a_line_break_ends_a_pipeline_after_an_escaped_backslash() {
    let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0).is_some();
    // `\\` is a backslash and the line break after it is a line break
    // (a LaTeX row ends so): one after an odd run joins the lines.
    for (unit, joined) in [
        ("a | b \\\\\n", false),
        ("a | b \\\\\\\n", true),
        ("a | b \\\\\\\\\n", false),
        ("a | \\\\\n\\|b\\\\\n", false),
        ("a | b \\\n", true),
        ("\\|x\\| \\le \\|y\\| \\\\\n", false),
    ] {
        let line = |n: usize| unit.repeat(n);
        assert_eq!(pipes(&line(1_000)), joined, "{unit:?}");
        // The same in the body of a here-document, which is code when
        // it starts with a backslash.
        let body = format!("cat <<'E' > a.tex\n\\section{{A}}\n{}E\n", line(1_000));
        assert_eq!(pipes(&body), joined, "{unit:?}");
    }
    // The line break that ends a text is one whatever precedes it.
    assert!(!pipes("a | b \\"));
}

#[test]
fn pipes_are_counted_in_each_pipeline() {
    let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0).is_some();
    // A pipeline ends at a list's separators and a line break.
    for separator in ["; ", "& ", "&& ", "|| ", "\n"] {
        let line = format!("a{}", format!(" | a{separator}a").repeat(1_000));
        assert!(!pipes(&line), "{separator:?}");
    }
    // It goes on past a line break after a `|`, a backslash and line
    // break, `|&` and a redirect of a descriptor.
    for stage in [
        "a |\n",
        "a | # b\n",
        "a \\\n| ",
        "a |& ",
        "a 2>&1 | ",
        "a &>x | ",
        "a >&2 | ",
    ] {
        assert!(pipes(&stage.repeat(401)), "{stage:?}");
        assert!(!pipes(&stage.repeat(400)), "{stage:?}");
    }
    // A list in brackets ends a pipeline only inside them: what it
    // pipes adds to the pipeline around it.
    for stage in [
        "a | (b; c) | ",
        "a | { b; } | ",
        "a | $(b; c) | ",
        "a | (b | c; d) | ",
    ] {
        assert!(pipes(&stage.repeat(201)), "{stage:?}");
    }
    assert!(!pipes(&"(a | b; c | d); ".repeat(1_000)));
}
