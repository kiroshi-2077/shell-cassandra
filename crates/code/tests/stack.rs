// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The code reader's readings of code at the bounds of the code reader's scan before a parse fit a
//! thread of a small stack. tree-sitter's parser goes back through its
//! stack by recursion as it merges the ways it reads code, and the reader
//! walks the tree it builds by recursion too: within the bounds of the scan,
//! a reading needs less than half a mebibyte (the most measured, 0.45 MiB,
//! a shell line's here-document of Python nested 399 deep), against the
//! 2 MiB a thread Rust or tokio starts is given; under a shell line's own
//! levels, in the shell guard's `tests/stack.rs`, the most is 0.64 MiB.
//! `just timing` runs this in an optimized build too, where the thread has
//! 1 MiB.

use shell_cassandra_code::Language::{JavaScript, Perl, Python, Ruby};
use shell_cassandra_code::{parses, read, understand, Act, MAX_LEN, MAX_TREE_DEPTH};

/// The most stack a reading may take: a thread of 1 MiB in an optimized
/// build, as a caller runs it; 2 MiB in a debug build, whose frames are
/// larger (the most measured there 1.73 MiB, under a shell line), and 4 MiB
/// in the instrumented one of `just coverage`.
const STACK: usize = if cfg!(coverage) {
    4 << 20
} else if cfg!(debug_assertions) {
    2 << 20
} else {
    1 << 20
};

/// Code at the bounds of the reader's scan before a parse, each within the
/// length limit, as `(python, code)`: nested just within the depth the scan
/// lets through, by each opener it counts; the `await`s before a `/` and
/// the stars where Python allows none it lets through, nested so; chains
/// no scan counts; and shapes it refuses.
fn at_the_bounds() -> Vec<(bool, String)> {
    let deep = MAX_TREE_DEPTH - 1;
    let fill = |head: &str, unit: &str| {
        let count = (MAX_LEN - 64 - head.len()) / unit.len();
        format!("{head}{}a\n", unit.repeat(count))
    };
    let nested = |open: &str, middle: &str, close: &str, count: usize| {
        format!(
            "x = {}{middle}{}\n",
            open.repeat(count),
            close.repeat(count)
        )
    };
    // Lines nested just within the depth, as many as the length limit holds:
    // every one is read whole, at the longest length the reader reads.
    let lines = |open: &str, close: &str| {
        let line = nested(open, "a", close, deep);
        line.repeat((MAX_LEN - 64) / line.len())
    };
    vec![
        (true, lines("(", ")")),
        (true, lines("f(", ")")),
        (true, lines("[", "]")),
        (false, lines("(", ")")),
        (false, lines("f(", ")")),
        (false, lines("{a:", "}")),
        (true, nested("(", "a", ")", deep)),
        (true, nested("{1:", "a", "}", deep)),
        (true, nested("f'{", "a", "}'", deep / 2)),
        (true, "(".repeat(deep - 4) + &"+*a".repeat(4)),
        (true, fill("x = ", "not ")),
        (true, fill("x = ", "a if b else ")),
        (true, fill("", "(")),
        (true, fill("", "+*a")),
        (false, nested("(", "a", ")", deep)),
        (false, nested("`${", "a", "}`", deep / 2)),
        (false, nested("a?", "b", ":c", deep)),
        (false, "(".repeat(deep - 4) + &"(await /".repeat(4)),
        (false, "`${".repeat(deep / 2 - 4) + &"`${await /".repeat(4)),
        (false, fill("x = ", "await ")),
        (false, fill("x = ", "await a=")),
        (false, fill("", "(")),
        (false, fill("", "(await /")),
        (false, fill("", "(a,await /(")),
        (true, "(".repeat(MAX_LEN - 64) + &"+*a".repeat(4)),
        (false, "(".repeat(MAX_LEN - 64) + &"(await /".repeat(4)),
        // Spaces the grammars pass over and the lexers' own comments,
        // where a scan that read them otherwise once read no mark and no
        // depth: a zero-width space between an operator and its star, or
        // an `await` and its `/`, an HTML-like comment holding a backtick,
        // a comment holding a `>` in a JSX tag, and a backtick before a
        // triple quote in Python.
        (true, fill("", "+\u{200b}*a")),
        (true, fill("", "+\x0b*a")),
        (true, fill("x = `\'\'\'`\n", "+*a")),
        (false, fill("<!-- `\n", "(a,await\u{200b}/(")),
        (false, fill("<!-- `\n", "(await\u{200b}/")),
        (false, fill("x = <a /* > */ b/>;\n", "(a,await\u{200b}/(")),
        (false, fill("", "(a,await\u{a0}/(")),
        // Closers in comments once cancelled the openers before them, and a
        // `#` hid a star.
        (
            false,
            fill(
                "<!-- a\r`\n",
                &("{a:".repeat(400) + "/*" + &"}".repeat(400) + "*/"),
            ),
        ),
        (
            false,
            fill(
                "x = /a\r`/;\n",
                &("{a:".repeat(400) + "//" + &"}".repeat(400) + "\n"),
            ),
        ),
        (true, fill("x = f\"\\N{\"\"\"}\"\n", "+#\n*a")),
        (true, fill("x = f\"{a:\"}\"\"\"\n", "+ #+\n*a")),
        (false, fill("", "(await <!--c\n/")),
    ]
}

/// Ruby at the bounds of the reader's scan before a parse, each within the
/// length limit: nested just within the depth the scan lets through, by
/// each opener it counts (brackets, the blocks of `begin`, `do` and `->`,
/// literals and their `#{…}` fields as deep as the grammar's scanner holds
/// them), heredocs as many as it holds, a path worked out of a chain the
/// reader follows, chains no scan counts, and shapes it refuses.
fn ruby_at_the_bounds() -> Vec<String> {
    let deep = MAX_TREE_DEPTH - 1;
    let fill = |head: &str, unit: &str, tail: &str| {
        let count = (MAX_LEN - 64 - head.len() - tail.len()) / unit.len();
        format!("{head}{}{tail}\n", unit.repeat(count))
    };
    // As many levels as fit the length limit, at most `count`: a block of
    // `begin` and `end` takes ten bytes, so the limit holds fewer than the
    // depth the scan allows.
    let nested = |open: &str, middle: &str, close: &str, count: usize| {
        let fits = (MAX_LEN - 64 - middle.len()) / (open.len() + close.len());
        let count = count.min(fits);
        format!(
            "x = {}{middle}{}\n",
            open.repeat(count),
            close.repeat(count)
        )
    };
    let strings = 64;
    let lines = |open: &str, close: &str| {
        let line = nested(open, "a", close, deep);
        line.repeat((MAX_LEN - 64) / line.len())
    };
    // The brackets of each of eight heredocs' fields: eight of them fit the
    // length limit together.
    let each = deep.min(((MAX_LEN - 256) / 8 - 16) / 2);
    vec![
        lines("(", ")"),
        lines("f(", ")"),
        lines("begin ", " end"),
        nested("(", "a", ")", deep),
        nested("[", "a", "]", deep),
        nested("{a=>", "a", "}", deep),
        nested("begin ", "a", " end", deep),
        nested("a do ", "a", " end", deep),
        nested("-> { ", "a", " }", deep),
        format!(
            "x = {}{}a{}{}\n",
            "\"#{".repeat(strings),
            "(".repeat(deep - 2 * strings),
            ")".repeat(deep - 2 * strings),
            "}\"".repeat(strings)
        ),
        format!(
            "x = [{}]\n{}",
            ["<<A"; 8].join(", "),
            format!("#{{{}a{}}}\nA\n", "(".repeat(each), ")".repeat(each)).repeat(8)
        ),
        format!(
            "File.read({}'a'{})\n",
            "(".repeat(deep - 1),
            ")".repeat(deep - 1)
        ),
        fill("File.read(", "'a' + ", "'a')"),
        fill("File.read(Pathname.new('/a')", " / 'b'", ")"),
        fill("File.read(File.join(", "'a', ", "'a'))"),
        fill("", "p /a/;", "a"),
        fill("x = ", "a ? b : ", "a"),
        fill("", "p ", "a"),
        fill("x = ", "- ", "a"),
        fill("x = ", "not ", "a"),
        fill("x = ", "a.", "a"),
        fill("x = ", "a = ", "a"),
        fill("", "(", "a"),
        fill("", "begin ", "a"),
        "(".repeat(MAX_LEN - 64),
    ]
}

/// Perl at the bounds of the reader's scan before a parse, each within the
/// length limit and each parsed: nested just within the depth the scan lets
/// through, by each bracket it counts, the quotes and the heredocs the
/// grammar's scanner holds, and a run of statements as long as the limit.
fn perl_at_the_bounds() -> Vec<String> {
    let deep = MAX_TREE_DEPTH - 1;
    let nested = |open: &str, close: &str| {
        let count = deep / open.len();
        format!("$x = {}1{};\n", open.repeat(count), close.repeat(count))
    };
    let quotes = |n: usize| format!("print {};\n", vec!["\"a\""; n / 2].join(", "));
    let heredocs = |n: usize| {
        format!(
            "print({});\n{}",
            vec!["<<A"; n].join(", "),
            "a\nA\n".repeat(n)
        )
    };
    let word = "A".repeat(8);
    vec![
        nested("(", ")"),
        nested("[", "]"),
        nested("{", "}"),
        nested("[{", "}]"),
        quotes(40),
        heredocs(7),
        format!("print <<~{word};\n  a\n{word}\n"),
        // A `=` is where the scanner asks for its column, which it walks
        // the line back to find: the work budget stops code as dense with
        // them as `$x = 1;` is (see the crate's design page).
        "foo(1, 2);\n".repeat((MAX_LEN - 64) / 11),
        format!(
            "print \"a\";\n{}",
            "foo(1 + 1, 2);\n".repeat((MAX_LEN - 64) / 15)
        ),
        // Quotes nested in the field of a string, 30 levels (the scanner
        // keeps 43).
        format!("print {}1{};\n", "qq{@{[ ".repeat(30), " ]}}".repeat(30)),
    ]
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn readings_at_the_bounds_fit_a_small_stack() {
    // Each shape is read on a thread of [`STACK`] bytes: a reading that
    // overflows it aborts the test.
    let shapes = at_the_bounds();
    let ruby = ruby_at_the_bounds();
    let perl = perl_at_the_bounds();
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            for code in &perl {
                let _ = read(Perl, code);
                let _ = understand(Perl, code);
                assert!(parses(Perl, code), "{}", &code[..code.len().min(60)]);
            }
            for (python, code) in &shapes {
                let python = *python;
                let language = if python { Python } else { JavaScript };
                let _ = read(language, code);
                let _ = understand(language, code);
            }
            for code in ruby.iter().chain(&ruby_crashes()) {
                let _ = read(Ruby, code);
                let _ = understand(Ruby, code);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Valid JavaScript and Python, each with a delete after it, that one bound
/// of the scan alone stops: whether it is Python, and the code.
fn javascript_and_python_shapes() -> Vec<(bool, String)> {
    let deep = MAX_TREE_DEPTH * 5;
    let awaited: Vec<String> = (0..5).map(|i| format!("await /a{i}/")).collect();
    vec![
        (
            false,
            format!(
                "x = {}a{};\nrequire('fs').rmSync('/home/me');\n",
                "(".repeat(deep),
                ")".repeat(deep)
            ),
        ),
        (
            false,
            format!(
                "async function f() {{ return [{}]; }}\nrequire('fs').rmSync('/home/me');\n",
                awaited.join(", ")
            ),
        ),
        (
            false,
            "x = 1 +\u{a0}2;\n".repeat(5) + "require('fs').rmSync('/home/me');\n",
        ),
        (
            true,
            "x = a\n".to_string()
                + &"y = (-*a)\n".repeat(5)
                + "import shutil\nshutil.rmtree('/home/me')\n",
        ),
        (
            true,
            "x = 1 +\u{2060}2\n".repeat(5) + "import shutil\nshutil.rmtree('/home/me')\n",
        ),
        (
            true,
            "s = '- *a*'\n".repeat(300) + "import shutil\nshutil.rmtree('/home/me')\n",
        ),
        (
            true,
            format!(
                "s = '{}'\nimport shutil\nshutil.rmtree('/home/me')\n",
                "(".repeat(shell_cassandra_code::testing::MAX_RAW_DEPTH + 1)
            ),
        ),
        (
            false,
            format!(
                "s = '{}';\nrequire('fs').rmSync('/home/me');\n",
                "(".repeat(shell_cassandra_code::testing::MAX_RAW_DEPTH + 1)
            ),
        ),
        (
            true,
            "x = `a`\nimport shutil\nshutil.rmtree('/home/me')\n".to_string(),
        ),
    ]
}

/// Ruby code, each past one bound alone.
fn ruby_one_bound() -> Vec<String> {
    // Ruby, each past one bound alone: a heredoc's word longer than it holds, a
    // ninth heredoc open at once, 65 literals open one in another's field,
    // a `%` literal nested 201 deep, 151 `#{` in a string that reads none
    // (counted on the bytes alone), 52 heredocs' starts in a string, past
    // the 256 bytes the scanner's state may hold for them, and, on the bytes
    // alone, brackets past the depth in a string, and nested past it as code.
    let delete = "File.delete('/home/me')\n";
    let heredocs = |count: usize| {
        let words: Vec<String> = (0..count).map(|i| format!("<<W{i}")).collect();
        let mut bodies = String::new();
        for i in 0..count {
            bodies.push_str("a\nW");
            bodies.push_str(&i.to_string());
            bodies.push('\n');
        }
        format!("x = [{}]\n{bodies}{delete}", words.join(", "))
    };
    vec![
        format!(
            "x = <<{}\na\n{}\n{delete}",
            "W".repeat(300),
            "W".repeat(300)
        ),
        heredocs(9),
        format!("x = {}1{}\n{delete}", "\"#{".repeat(65), "}\"".repeat(65)),
        format!("x = %q({}a{})\n{delete}", "(".repeat(201), ")".repeat(201)),
        format!("s = '{}'\n{delete}", "#{".repeat(151)),
        format!("s = '{}'\n{delete}", "<<A ".repeat(52)),
        format!("x = <<A\nA\n# {}\n{delete}", "'".repeat(210)),
        format!("s = '{}'\n{delete}", "(".repeat(MAX_TREE_DEPTH + 1)),
        // Twice the depth, past what the scan lets through.
        format!(
            "x = {}a{}\n{delete}",
            "(".repeat(2 * MAX_TREE_DEPTH),
            ")".repeat(2 * MAX_TREE_DEPTH)
        ),
    ]
}

/// Perl code, each past one bound alone.
fn perl_one_bound() -> Vec<String> {
    // Perl, each past one bound alone (and not parsed): 41 quotes that are no plain strings, a ninth
    // heredoc, a word of nine characters, a quoted one a line's end cuts,
    // brackets past the depth in a string and nested past it as code, and a
    // blank the libraries class differently.
    let delete = "unlink('/home/me');\n";
    vec![
        format!("print {};\n{delete}", vec!["\"a)\""; 21].join(", ")),
        format!("print({});\n{delete}", ["<<A"; 8].join(", ")),
        format!(
            "print <<~{};\n  a\n{}\n{delete}",
            "W".repeat(9),
            "W".repeat(9)
        ),
        format!("print <<\"A\nA\";\n{delete}"),
        format!("print '{}';\n{delete}", "(".repeat(MAX_TREE_DEPTH + 1)),
        format!(
            "$x = {}1{};\n{delete}",
            "(".repeat(2 * MAX_TREE_DEPTH),
            ")".repeat(2 * MAX_TREE_DEPTH)
        ),
        format!("print \"a@\u{a0}b\";\n{delete}"),
    ]
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn code_only_one_bound_stops_is_not_read() {
    // Valid code, each with a delete after it, that one bound of the scan
    // alone stops, so that a bound taken away fails here: nested past the
    // depth, five `await`s before a `/`, five spaces only the grammar
    // passes over, five stars where Python allows none, a backtick in
    // Python, and, counted on the bytes alone, 300 stars after an operator
    // and brackets past the depth, all in strings; and Ruby's (below). Read
    // on a thread of [`STACK`] bytes, each is an `Unread` alone.
    let shapes = javascript_and_python_shapes();
    let ruby = ruby_one_bound();
    let perl = perl_one_bound();
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            for code in &perl {
                let acts = read(Perl, code).acts;
                assert!(
                    matches!(acts.as_slice(), [Act::Unread(_)]),
                    "{}: {acts:?}",
                    &code[..code.len().min(60)]
                );
                assert!(!parses(Perl, code), "{}", &code[..code.len().min(60)]);
            }
            for code in &ruby {
                let acts = read(Ruby, code).acts;
                assert!(
                    matches!(acts.as_slice(), [Act::Unread(_)]),
                    "{}: {acts:?}",
                    &code[..code.len().min(60)]
                );
            }
            for (python, code) in &shapes {
                let language = if *python { Python } else { JavaScript };
                let acts = read(language, code).acts;
                assert!(
                    matches!(acts.as_slice(), [Act::Unread(_)]),
                    "{}: {acts:?}",
                    &code[..code.len().min(60)]
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Ruby that took tree-sitter-ruby's scanner to the assertion that aborts the
/// process (a heredoc's word longer than it holds), each past a context the scan
/// before a parse once misread: a `%` literal, `__dir__`, `__END__`,
/// `=begin`, a `/` after a value, a quoted word, and white space or a
/// character Ruby or the grammar reads otherwise (a no-break space, U+3000,
/// a zero-width space, U+FEFF, U+2028, an em space, `\v`, `\f`, `\r`). The
/// raw text alone refuses each.
fn ruby_crashes() -> Vec<String> {
    let word = "A".repeat(300);
    let plain = [
        "y = <<W\nW\n",
        "x%(\")\ny = <<W\nW\n\"\n",
        "%\u{1}\ny = <<W\nW\n\u{1}\n",
        "x = 1 %q\u{1}\ny = <<W\nW\n\u{1}\n",
        "__dir__ <<W\nW\n",
        "x = (\n__END__\n<<W\nW\n)\n",
        "=begin\n=end\u{b}\ny = <<W\nW\n=end\n",
        "@x /2; y = <<W\nW\n#/\n",
        "x = {} /2; y = <<W\nW\n#/\n",
        "y = <<\"W\"\nW\n",
        // Right after a quote or a method's `.`, where Ruby starts no
        // heredoc but the grammar, at an error, may.
        "x = ''<<`W`\n",
        "x = a.<<\"W\"\n",
        "x = \"<<`W`\"\n",
    ];
    let around = [
        "x = 1S<<W\nW\n",
        "y = 1\nS=begin\n=end\n<<W\nW\n",
        "=begin\n=endS\nx = <<W\nW\n=end\n",
        "x = 1 #S\ny = <<W\nW\n",
        "x = yS/2; z = <<W\nW\n#/\n",
        "x = 'S'; z = <<W\nW\n",
        "p :aS?b; z = <<W\nW\n",
        "x = 1\nS__END__\ny = <<W\nW\n",
    ];
    let spaces = [
        "\u{a0}", "\u{3000}", "\u{200b}", "\u{feff}", "\u{2028}", "\u{2003}", "\u{b}", "\u{c}",
        "\r",
    ];
    let mut shapes: Vec<String> = plain
        .iter()
        .map(|shape| shape.replace('W', &word))
        .collect();
    for shape in around {
        for space in spaces {
            shapes.push(shape.replace('S', space).replace('W', &word));
        }
    }
    shapes
}
