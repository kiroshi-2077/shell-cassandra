// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Ruby that the grammar scanner cannot hold is not read.

use shell_cassandra_code::testing::Work;
use shell_cassandra_code::Language::Ruby;
use shell_cassandra_code::{testing, Understanding};

use crate::common::shown;

use super::errors::not_parsed;
use super::within;

#[test]
pub(super) fn ruby_past_what_tree_sitter_ruby_s_scanner_holds_is_not_read() {
    // tree-sitter-ruby's scanner keeps the literals open at once and the
    // heredocs with their words in a state of 1 KB, and a `%` literal's
    // nesting of its delimiter and a heredoc word's length in a byte: past
    // what it holds it keeps nothing and reads what follows otherwise than
    // Ruby does, or, for a word longer than it holds, fails an assertion
    // that aborts the process. A word it reads by its bytes and compares by
    // its characters (`<<"É"`) it never finds again, so the rest of the code
    // is the heredoc's text, where Ruby runs it. Code past the scan's bounds
    // is not read, before it is parsed; at them, it is read whole.
    let delete = "\nFile.delete('/home/me')\n";
    let literals = |n: usize| format!("x = {}a{}{delete}", "\"#{".repeat(n), "}\"".repeat(n));
    let nesting = |n: usize| format!("x = %q({}a{}){delete}", "(".repeat(n), ")".repeat(n));
    let word = |n: usize| {
        let word = "A".repeat(n);
        format!("x = <<~{word}\n  a\n{word}{delete}")
    };
    let quoted = |word: &str| format!("x = <<~\"{word}\"\n  a\n{word}{delete}");
    let heredocs = |n: usize| {
        format!(
            "x = [{}]\n{}{delete}",
            vec!["<<A"; n].join(", "),
            "a\nA\n".repeat(n)
        )
    };
    for (at, within, past) in [
        ("literals", literals(64), literals(65)),
        ("a delimiter's nesting", nesting(200), nesting(201)),
        ("a heredoc's word", word(64), word(65)),
        ("heredocs", heredocs(8), heredocs(9)),
    ] {
        let (reading, work) = testing::read(Ruby, &within);
        within_len(&within, work, at);
        assert_eq!(shown(&reading.acts), "remove /home/me", "{at}: {work:?}");
        assert_eq!((work.marks, work.errors), (0, 0), "{at}: {work:?}");
        let work = not_parsed(Ruby, &past, at);
        assert!(work.marks > 0, "{at}: {work:?}");
    }
    for (at, code) in [
        ("a word the grammar aborts on", word(300)),
        ("a quoted word it aborts on", quoted(&"B".repeat(300))),
        ("a word not in ASCII", quoted("É")),
        ("a bare word not in ASCII", format!("x = <<É\nÉ{delete}")),
        (
            "a quoted word a line's end cuts",
            format!("x = <<\"A\nA\"\nA{delete}"),
        ),
        ("an empty quoted word", format!("x = <<\"\"\n{delete}")),
    ] {
        // Code not in ASCII is not understood before it is parsed.
        let (reading, work) = testing::read(Ruby, &code);
        assert_eq!(shown(&reading.acts), "unread", "{at}");
        assert!(
            work.stopped && work.reports == 0 && work.marks > 0,
            "{at}: {work:?}"
        );
        assert_eq!(
            shell_cassandra_code::understand(Ruby, &code),
            Understanding::NotUnderstood,
            "{at}"
        );
    }
}

/// [`within`] for `code`.
pub(super) fn within_len(code: &str, work: Work, at: &str) {
    within(code.len(), work, at);
}

/// Ruby that took tree-sitter-ruby's scanner to the assertion that aborts the
/// process (a heredoc's word longer than it holds), each past a context the scan
/// before a parse once misread: a `%` literal, `__dir__`, `__END__`,
/// `=begin`, a `/` after a value, a quoted word, and white space or a
/// character Ruby or the grammar reads otherwise (a no-break space, U+3000,
/// a zero-width space, U+FEFF, U+2028, an em space, `\v`, `\f`, `\r`). The
/// raw text alone refuses each.
pub(super) fn ruby_crashes() -> Vec<String> {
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

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread of 1 MiB"
)]
pub(super) fn ruby_that_took_the_grammar_s_scanner_to_its_abort_is_not_read() {
    // Each is refused by its raw text before any scan of its context, on a
    // thread of 1 MiB: not read, not understood, not parsed, and the
    // process goes on.
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            for code in ruby_crashes() {
                let at = format!("{:?}", &code[..code.len().min(24)]);
                let (reading, work) = testing::read(Ruby, &code);
                assert_eq!(shown(&reading.acts), "unread", "{at}");
                assert!(
                    work.stopped && work.reports == 0 && work.marks > 0,
                    "{at}: {work:?}"
                );
                // A document ended at `=end` and a space only the grammar
                // reads as one is the document's mismatch first.
                let raw = testing::ruby_raw(&code);
                assert!(
                    raw == Some("heredoc word") || raw == Some("embedded document"),
                    "{at}: {raw:?}"
                );
                assert_eq!(
                    shell_cassandra_code::understand(Ruby, &code),
                    Understanding::NotUnderstood,
                    "{at}"
                );
                assert!(!shell_cassandra_code::parses(Ruby, &code), "{at}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
