// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Whatever the code, reading it ends, never panics, gives the same answer
//! twice, and never takes code it cannot read for understood.

mod common;

use common::cases::What;
use common::shown;
use shell_cassandra_code::testing::{
    self, HANDED_BASE, HANDED_BYTES, LOGGED_WEIGHT, PIECE, QUIET_IN_ALL, REPORT_BASE, REPORT_BYTES,
    SELECTED_IN_ALL, TANGLE_BASE, WALK_BASE, WALK_BYTES,
};
use shell_cassandra_code::Language::{self, JavaScript, Perl, Python, Ruby};
use shell_cassandra_code::{read, understand, Act, Understanding, MAX_LEN};

/// Pieces of Python syntax, joined at random into code no parser expects.
const PYTHON: [&str; 44] = [
    "import os\n",
    "import shutil, sys, json, re\n",
    "from os import remove as rm\n",
    "os.remove(",
    "shutil.rmtree(",
    "open(",
    "print(",
    "subprocess.run([",
    "exec(",
    "eval(",
    "'/home/me'",
    "'~'",
    "'../x'",
    "\"x\"",
    "f\"{x}\"",
    "b'x'",
    "x = ",
    "x",
    "n",
    "+",
    ", ",
    ")",
    "]",
    "[",
    "{",
    "}",
    ":",
    "\n",
    "\n    ",
    "\t",
    "if 1:",
    "def f():",
    "for i in x:",
    "lambda: ",
    "# c\n",
    "\\\n",
    "\"\"\"",
    "'''",
    "\u{0}",
    "\u{ff3f}",
    "é",
    "\r",
    "\u{2028}",
    "*",
];

/// Pieces of JavaScript syntax.
const JAVASCRIPT: [&str; 44] = [
    "require('fs')",
    "require('child_process')",
    "import('x')",
    "import x from 'y'\n",
    ".rmSync(",
    ".writeFileSync(",
    ".execSync(",
    "console.log(",
    "process.env",
    "process.kill(",
    "Deno.remove(",
    "Bun.write(",
    "'/home/me'",
    "'~'",
    "`x${y}`",
    "\"x\"",
    "const x = ",
    "let y = ",
    "x",
    "+",
    ", ",
    ")",
    "]",
    "[",
    "{",
    "}",
    "=>",
    ";",
    "\n",
    "/* c */",
    "// c\n",
    "function f() {",
    "if (1) ",
    "for (;;) ",
    "new ",
    "...",
    "await ",
    "async ",
    "\u{0}",
    "\u{ff43}",
    "é",
    "\r",
    "\u{2028}",
    "#!/usr/bin/env node\n",
];

/// Pieces of Ruby syntax.
const RUBY: [&str; 48] = [
    "require 'fileutils'\n",
    "File.delete(",
    "FileUtils.rm_rf ",
    "File.read(",
    "File.open(",
    "system(",
    "system ",
    "`ls`",
    "%x(",
    "eval(",
    "puts ",
    "p ",
    "'/home/me'",
    "'~'",
    "\"x#{y}\"",
    "\"x\"",
    ":sym",
    "%w(a b)",
    "%q(",
    "/a/",
    "?a",
    "<<A\n",
    "<<~'B'\n",
    "A\n",
    "x = ",
    "x",
    "@x",
    "$x",
    "+",
    ", ",
    ")",
    "]",
    "[",
    "{",
    "}",
    "|x| ",
    " do ",
    " end",
    "begin\n",
    "if x\n",
    "def f\n",
    "\n",
    "# c\n",
    "=begin\n",
    "=end\n",
    "\u{0}",
    "é",
    "\r",
];

/// Punctuation Ruby reads as a literal's start, beside [`PUNCTUATION`].
const RUBY_PUNCTUATION: [&str; 6] = ["#{", "<<", "<<A", "%(", "?(", ":\""];

/// Pieces of Perl syntax: sigils, the quote-like operators with their
/// delimiters, heredocs, pod, `__END__` and the arrows and colons of its
/// names.
const PERL: [&str; 56] = [
    "unlink(",
    "unlink ",
    "rmtree(",
    "open(my $fh, '>', ",
    "system(",
    "exec ",
    "`ls`",
    "qx{ls}",
    "eval ",
    "print ",
    "'/home/me'",
    "'~/.ssh/id_rsa'",
    "\"x@{[ 1 ]}y\"",
    "\"$x->[0]{k}\"",
    "q(a (b) c)",
    "qq{a $x}",
    "qw[a b]",
    "s/a/b/g",
    "s{a}{b}e",
    "m/a/",
    "m{a{2}}x",
    "qr/a/i",
    "tr/a/b/",
    "y/a/b/",
    "<<EOF\n",
    "<<~\"EOF\"\n",
    "<<'EOF'\n",
    "EOF\n",
    "$x",
    "@y",
    "%z",
    "$#a",
    "$#{",
    "@{[",
    " = ",
    " =~ ",
    ", ",
    ")",
    "]",
    "[",
    "{",
    "}",
    "->",
    "::",
    ";\n",
    "# c\n",
    "=pod\n",
    "=cut\n",
    "__END__\n",
    "<>",
    "<$fh>",
    "\\",
    "\u{0}",
    "\u{a0}",
    "é",
    "\r",
];

/// Pieces of Perl that join into code inside the subset now and then: a
/// call, a string, a number, a declaration, a name, an operator, a block.
const PERL_PLAIN: [&str; 40] = [
    "print ",
    "say ",
    "print STDERR ",
    "1",
    "42",
    "'a'",
    "\"b $x\"",
    "\"\\n\"",
    " + ",
    " . ",
    " x 3",
    " / ",
    " == ",
    " ? 1 : 2",
    ", ",
    ";\n",
    "# c\n",
    "my $x = ",
    "my @a = (1, 2);\n",
    "my %h = (a => 1);\n",
    "$x",
    "$a[0]",
    "$h{a}",
    "$h{'b'}",
    "@a",
    "if ($x) {",
    "unless (1) {",
    "} else {",
    "}",
    " if $x",
    "time",
    "uc ",
    "join(',', ",
    ")",
    "(",
    "push @a, ",
    "keys %h",
    "length ",
    "open(F, '>x');",
    "system 'ls';",
];

/// Punctuation Perl reads as a quote's start, beside [`PUNCTUATION`].
const PERL_PUNCTUATION: [&str; 10] = [
    "<<", "<<A", "<<~", "q(", "qq{", "s/", "m/", "tr/", "@{[", "<$",
];

#[path = "common/lcg.rs"]
mod lcg;
use lcg::Lcg;

fn noise(random: &mut Lcg, pieces: &[&str]) -> String {
    let length = random.next() % 24;
    (0..length)
        .map(|_| pieces[random.next() % pieces.len()])
        .collect()
}

/// What code that is understood may do to a file: open one.
fn opens_only(act: &Act) -> bool {
    matches!(act, Act::Read(_) | Act::Write(_) | Act::Opaque(_))
}

#[test]
fn random_code_never_panics_and_reads_the_same_twice() {
    for (language, pieces, seed) in [
        (Python, &PYTHON[..], 7),
        (JavaScript, &JAVASCRIPT[..], 11),
        (Ruby, &RUBY[..], 29),
        (Perl, &PERL[..], 43),
    ] {
        let mut random = Lcg(seed);
        for _ in 0..4_000 {
            let code = noise(&mut random, pieces);
            let first = read(language, &code);
            let second = read(language, &code);
            assert_eq!(shown(&first.acts), shown(&second.acts), "{code:?}");
            assert_eq!(first.deep, second.deep, "{code:?}");
            assert_eq!(
                understand(language, &code),
                understand(language, &code),
                "{code:?}"
            );
        }
    }
}

#[test]
fn understood_code_only_ever_opens_a_file() {
    for (language, pieces, seed) in [
        (Python, &PYTHON[..], 13),
        (JavaScript, &JAVASCRIPT[..], 17),
        (Ruby, &RUBY[..], 31),
        (Perl, &PERL_PLAIN[..], 53),
    ] {
        let mut random = Lcg(seed);
        let mut understood = 0;
        for _ in 0..6_000 {
            let code = noise(&mut random, pieces);
            if let Understanding::Understood { imports } = understand(language, &code) {
                understood += 1;
                // Only Python loads a module when it runs without an import.
                assert_eq!(imports, language == Python, "{code:?}");
                // No control character and no line separator is understood.
                assert!(
                    !code.chars().any(|c| {
                        (c.is_control() && !matches!(c, '\n' | '\t'))
                            || matches!(c, '\u{2028}' | '\u{2029}')
                    }),
                    "{code:?}"
                );
                let acts = read(language, &code).acts;
                assert!(acts.iter().all(opens_only), "{code:?}: {}", shown(&acts));
            }
        }
        // The noise does hit the subset now and then, or the check is empty.
        assert!(understood > 0, "no random code was understood");
    }
}

/// Code nested `depth` deep in each language.
fn nested(language: Language, depth: usize) -> String {
    match language {
        Python => format!("print({}1{})", "(".repeat(depth), ")".repeat(depth)),
        JavaScript => format!("console.log({}1{})", "(".repeat(depth), ")".repeat(depth)),
        Ruby => format!("puts({}1{})", "(".repeat(depth), ")".repeat(depth)),
        Perl => format!("print({}1{});", "(".repeat(depth), ")".repeat(depth)),
    }
}

#[test]
fn code_nested_very_deeply_ends() {
    for language in [Python, JavaScript, Ruby, Perl] {
        // The tree is walked without recursion, so no depth overflows the
        // stack; what the reader does not walk in full it says (`deep`).
        for depth in [2_000, 20_000] {
            let code = nested(language, depth);
            let _ = read(language, &code);
            assert_eq!(
                understand(language, &code),
                Understanding::NotUnderstood,
                "{language:?} {depth}"
            );
        }
        // Nested code of a sensible depth is read as any other.
        assert_ne!(
            understand(language, &nested(language, 20)),
            Understanding::NotUnderstood,
            "{language:?}"
        );
    }
}

#[test]
fn code_longer_than_the_limit_is_unread_and_never_understood() {
    // The longest code the reader reads is `MAX_LEN` (64 KiB): a byte more,
    // whatever it is, is an `unread` act alone and not understood, never a
    // reading of the part that is harmless.
    for language in [Python, JavaScript, Ruby, Perl] {
        let line = if language == Perl {
            "my $x = 1;\n"
        } else {
            "x = 1\n"
        };
        let at_limit = line.repeat(MAX_LEN / line.len());
        let past = format!("{at_limit}{}", "#".repeat(MAX_LEN - at_limit.len() + 1));
        assert_eq!(past.len(), MAX_LEN + 1, "{language:?}");
        assert_eq!(shown(&read(language, &past).acts), "unread", "{language:?}");
        assert_eq!(
            understand(language, &past),
            Understanding::NotUnderstood,
            "{language:?}"
        );
        // Within the limit the same code is read whole.
        assert_ne!(
            understand(language, &at_limit),
            Understanding::NotUnderstood,
            "{language:?}"
        );
    }
}

#[test]
fn long_code_and_strings_that_grow_end() {
    for language in [Python, JavaScript, Ruby, Perl] {
        let long = match language {
            Python => format!("x = '{}'\nprint(x)", "a".repeat(MAX_LEN * 4)),
            JavaScript => format!("let x = '{}'; console.log(x)", "a".repeat(MAX_LEN * 4)),
            Ruby => format!("x = '{}'\nputs x", "a".repeat(MAX_LEN * 4)),
            Perl => format!("$x = '{}';\nprint $x;", "a".repeat(MAX_LEN * 4)),
        };
        let _ = read(language, &long);
        let _ = understand(language, &long);
        // A name set to a string built from itself doubles with each line; a
        // path read from it is bounded, not a gigabyte.
        let doubling = match language {
            Python => format!("a = '/home/me/'\n{}open(a)", "a = a + a\n".repeat(60)),
            JavaScript => format!(
                "let a = '/home/me/'; {}require('fs').readFileSync(a)",
                "a = a + a; ".repeat(60)
            ),
            Ruby => format!("a = '/home/me/'\n{}File.read(a)", "a = a + a\n".repeat(60)),
            Perl => format!(
                "$a = '/home/me/';\n{}open(F, $a);",
                "$a = $a . $a;\n".repeat(60)
            ),
        };
        let reading = read(language, &doubling);
        // The read is of a path the reader does not know, never of a string
        // of that length.
        for act in &reading.acts {
            if let Act::Read(arg) = act {
                assert!(arg.text().len() <= MAX_LEN, "{language:?}");
            }
        }
    }
}

#[test]
fn many_names_and_calls_end() {
    // A line of names set to several strings each, read together.
    let python: String = (0..200)
        .map(|n| format!("n{n} = 'a'\nn{n} = 'b'\n"))
        .chain(std::iter::once(format!(
            "open({})\n",
            (0..200)
                .map(|n| format!("n{n}"))
                .collect::<Vec<_>>()
                .join(" + ")
        )))
        .collect();
    let _ = read(Python, &python);
    let javascript: String = (0..200)
        .map(|n| format!("let n{n} = 'a'; n{n} = 'b';\n"))
        .chain(std::iter::once(format!(
            "require('fs').readFileSync({});\n",
            (0..200)
                .map(|n| format!("n{n}"))
                .collect::<Vec<_>>()
                .join(" + ")
        )))
        .collect();
    let _ = read(JavaScript, &javascript);
    let ruby: String = (0..200)
        .map(|n| format!("n{n} = 'a'\nn{n} = 'b'\n"))
        .chain(std::iter::once(format!(
            "File.read({})\n",
            (0..200)
                .map(|n| format!("n{n}"))
                .collect::<Vec<_>>()
                .join(" + ")
        )))
        .collect();
    let _ = read(Ruby, &ruby);
    let perl: String = (0..200)
        .map(|n| format!("$n{n} = 'a';\n$n{n} = 'b';\n"))
        .chain(std::iter::once(format!(
            "open(F, {});\n",
            (0..200)
                .map(|n| format!("$n{n}"))
                .collect::<Vec<_>>()
                .join(" . ")
        )))
        .collect();
    let _ = read(Perl, &perl);
}

/// Shapes of code that nest `depth` deep, each followed by a statement the
/// reader only reads if it walks past the deep part: a write, in Python.
fn deep_then_write(language: Language, depth: usize) -> Vec<String> {
    match language {
        Perl => vec![
            format!(
                "print({}1{});\nopen(F, '>', '/home/me/.bashrc');",
                "(".repeat(depth),
                ")".repeat(depth)
            ),
            format!(
                "$x = {}1{};\nopen(F, '>', '/home/me/.bashrc');",
                "[".repeat(depth),
                "]".repeat(depth)
            ),
            format!(
                "$x = {}1{};\nopen(F, '>', '/home/me/.bashrc');",
                "{".repeat(depth),
                "}".repeat(depth)
            ),
            format!(
                "$x = 1;\n$x{}->b;\nopen(F, '>', '/home/me/.bashrc');",
                "->a".repeat(depth)
            ),
        ],
        Python => vec![
            format!(
                "x = 1\nx{}.b()\nopen('/home/me/.bashrc', 'w')",
                ".a".repeat(depth)
            ),
            format!(
                "print({}1{})\nopen('/home/me/.bashrc', 'w')",
                "(".repeat(depth),
                ")".repeat(depth)
            ),
            format!(
                "x = {}1{}\nopen('/home/me/.bashrc', 'w')",
                "[".repeat(depth),
                "]".repeat(depth)
            ),
            format!(
                "x = {}\nopen('/home/me/.bashrc', 'w')",
                "-".repeat(depth) + "1"
            ),
        ],
        JavaScript => vec![
            format!(
                "console.log({}1{})\nconsole.log(2)",
                "(".repeat(depth),
                ")".repeat(depth)
            ),
            format!("let x = 1\nconsole.log(x{})", ".length".repeat(depth)),
            format!(
                "let x = {}1{}\nconsole.log(x)",
                "[".repeat(depth),
                "]".repeat(depth)
            ),
            format!("let x = {}1\nconsole.log(x)", "-".repeat(depth)),
        ],
        Ruby => vec![
            format!(
                "x = 1\nx{}.b\nFile.write('/home/me/.bashrc', 'x')",
                ".a".repeat(depth)
            ),
            format!(
                "puts({}1{})\nFile.write('/home/me/.bashrc', 'x')",
                "(".repeat(depth),
                ")".repeat(depth)
            ),
            format!(
                "x = {}1{}\nFile.write('/home/me/.bashrc', 'x')",
                "[".repeat(depth),
                "]".repeat(depth)
            ),
            format!(
                "x = {}1\nFile.write('/home/me/.bashrc', 'x')",
                "- ".repeat(depth)
            ),
        ],
    }
}

#[test]
fn code_the_reader_does_not_walk_whole_is_not_understood() {
    for language in [Python, JavaScript, Ruby] {
        for depth in [
            10, 100, 199, 200, 201, 300, 399, 400, 401, 420, 450, 800, 1_000,
        ] {
            for code in deep_then_write(language, depth) {
                if read(language, &code).deep {
                    assert_eq!(
                        understand(language, &code),
                        Understanding::NotUnderstood,
                        "{language:?}, {depth} deep: {}",
                        &code[..code.len().min(80)]
                    );
                }
            }
        }
        // Some of the deepest shapes within the length limit are past the
        // reader's walk, so the check is not empty (the Ruby reader walks
        // every tree it parses whole, and deep code is never understood);
        // one it walks whole still finds the write after it.
        let deepest = deep_then_write(language, 420);
        assert!(
            language == Ruby || deepest.iter().any(|code| read(language, code).deep),
            "{language:?}"
        );
        for code in &deepest {
            if language == Ruby {
                assert_eq!(
                    understand(language, code),
                    Understanding::NotUnderstood,
                    "{}",
                    &code[..code.len().min(80)]
                );
            }
        }
        if language != JavaScript {
            for code in &deepest {
                let reading = read(language, code);
                assert!(
                    reading.deep || !reading.acts.is_empty(),
                    "{}",
                    &code[..code.len().min(80)]
                );
            }
        }
    }
}

#[test]
fn perl_with_a_write_deep_down_is_not_understood_and_finds_it_or_is_unread() {
    for depth in [10, 100, 400, 401, 1_000, 5_000] {
        for code in deep_then_write(Perl, depth) {
            assert_eq!(understand(Perl, &code), Understanding::NotUnderstood);
            let shown = shown(&read(Perl, &code).acts);
            assert!(
                shown == "unread" || shown.contains("write /home/me/.bashrc"),
                "{depth}: {shown}"
            );
            if depth <= 100 {
                assert!(shown.contains("write /home/me/.bashrc"), "{depth}: {shown}");
            }
        }
    }
}

/// Single characters and short pieces of punctuation, which the pieces above
/// never give alone: a quote by itself, a `.`, a `%`. The noise above joins
/// whole tokens (strings with both their quotes, keywords, calls), so it
/// never made the shape that keeps tree-sitter-javascript's recovery from
/// an error going round with no end (`c(.c(''.(X%'''"';c(=`: lone quotes
/// beside a member and an operator, and a call left open after them).
const PUNCTUATION: [&str; 36] = [
    "(", ")", "[", "]", "{", "}", ".", ",", ";", ":", "=", "%", "'", "\"", "`", "\\", "#", "@",
    "+", "-", "*", "/", "<", ">", "&", "|", "!", "?", "\n", " ", "X", "c", "1", "${", "\n    ",
    "'''",
];

/// `code` changed in one to six places at random: a piece put in, a
/// character taken out or replaced, a few characters repeated, two
/// swapped.
fn mutated(random: &mut Lcg, code: &str) -> String {
    let mut chars: Vec<char> = code.chars().collect();
    for _ in 0..=random.next() % 6 {
        let len = chars.len();
        let piece = PUNCTUATION[random.next() % PUNCTUATION.len()];
        let at = random.next() % (len + 1);
        match random.next() % 5 {
            0 => {
                chars.splice(at..at, piece.chars());
            }
            1 if at < len => {
                chars.remove(at);
            }
            2 if at < len => {
                chars.splice(at..=at, piece.chars());
            }
            3 if at < len => {
                let end = (at + 1 + random.next() % 8).min(len);
                let again: Vec<char> = chars[at..end].to_vec();
                chars.splice(at..at, again);
            }
            4 if len > 1 => chars.swap(at % len, random.next() % len),
            _ => {}
        }
    }
    chars.into_iter().collect()
}

/// Read and ask of `code`: the work its parses do is within the budget, a
/// count, so no noise can hang the test; code whose parse is stopped is not
/// read and not understood; and the reading is the same twice. Whether the
/// parse was stopped, and whether one of its parses met an error.
fn within_budget(language: Language, code: &str) -> (bool, bool) {
    let (reading, read_work) = testing::read(language, code);
    let (understood, asked) = testing::understand(language, code);
    for work in [read_work, asked] {
        let len = code.len();
        assert!(
            work.reports <= len / REPORT_BYTES + REPORT_BASE + 1,
            "{code:?}: {work:?}"
        );
        assert!(work.quiet <= QUIET_IN_ALL + 1, "{code:?}: {work:?}");
        assert!(work.tangled <= TANGLE_BASE + 16, "{code:?}: {work:?}");
        assert!(
            work.selected <= SELECTED_IN_ALL + 4096,
            "{code:?}: {work:?}"
        );
        assert!(
            work.walked <= len * WALK_BYTES + WALK_BASE + len,
            "{code:?}: {work:?}"
        );
        assert!(
            work.handed <= len * HANDED_BYTES + HANDED_BASE + 2 * PIECE * LOGGED_WEIGHT,
            "{code:?}: {work:?}"
        );
    }
    if read_work.stopped {
        assert!(
            reading.acts.iter().any(|act| matches!(act, Act::Unread(_))),
            "{code:?}"
        );
    }
    if read_work.stopped || asked.stopped {
        assert_eq!(understood, Understanding::NotUnderstood, "{code:?}");
    }
    assert_eq!(
        shown(&reading.acts),
        shown(&read(language, code).acts),
        "{code:?}"
    );
    (read_work.stopped, read_work.errors > 0)
}

#[test]
fn punctuation_and_code_changed_at_random_are_read_within_the_budget() {
    // The code of every case, the shape that goes round with no end, and
    // Python read two ways at once, each changed at random; and
    // punctuation joined at random.
    let (mut stopped, mut erred) = (0, 0);
    for (language, what, seed) in [
        (Python, What::Python, 19),
        (JavaScript, What::JavaScript, 23),
        (Ruby, What::Ruby, 37),
        (Perl, What::Perl, 47),
    ] {
        let mut seeds: Vec<String> = ["acts", "understand"]
            .iter()
            .flat_map(|name| common::cases::load(name))
            .filter(|case| case.what == what)
            .map(|case| case.code)
            .collect();
        if language == JavaScript {
            seeds.push("c(.c(''.(X%'''\"';c(=".to_string());
            seeds.push("- await [a,a]".repeat(700));
        } else if language == Ruby {
            seeds.push("x = <<A\n#{y}A\nputs 1\n".repeat(40));
            seeds.push("p %q(".repeat(100));
        } else if language == Perl {
            seeds.push("print <<A;\n$x@{[ 1 ]}\nA\nprint 1;\n".repeat(40));
            seeds.push("print \"@{[ qq{".repeat(100));
            seeds.push("=pod\n\n=cut\ns/a/b/g;\n__END__\n".repeat(40));
        } else {
            seeds.push("+*a".repeat(400));
        }
        let mut random = Lcg(seed);
        for _ in 0..3_000 {
            let base = &seeds[random.next() % seeds.len()];
            let code = mutated(&mut random, base);
            let (stop, error) = within_budget(language, &code);
            stopped += usize::from(stop);
            erred += usize::from(error);
            let length = 1 + random.next() % 48;
            let noise: String = (0..length)
                .map(|_| {
                    let more: &[&str] = match language {
                        Ruby => &RUBY_PUNCTUATION,
                        Perl => &PERL_PUNCTUATION,
                        _ => return PUNCTUATION[random.next() % PUNCTUATION.len()],
                    };
                    let at = random.next() % (PUNCTUATION.len() + more.len());
                    PUNCTUATION
                        .get(at)
                        .copied()
                        .unwrap_or_else(|| more[at - PUNCTUATION.len()])
                })
                .collect();
            let (stop, error) = within_budget(language, &noise);
            stopped += usize::from(stop);
            erred += usize::from(error);
        }
    }
    // The shapes are met again now and then, or the check is empty.
    assert!(
        stopped > 0 && erred > 0,
        "{stopped} stopped, {erred} met an error"
    );
}
