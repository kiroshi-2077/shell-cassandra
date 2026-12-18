//! The tests of the Ruby scan.

use super::*;

fn depth(code: &str) -> usize {
    ruby(code).depth
}

#[test]
fn ruby_depth_counts_brackets_blocks_and_literals() {
    assert_eq!(depth("f(a[b], {c: (d)})"), 3);
    assert_eq!(depth("'((((' + \"[[\" # (((\n"), 1);
    assert_eq!(depth("x = \"a#{b(\"#{c}\")}d\""), 5);
    assert_eq!(depth("begin\n  a do\n    b\n  end\nend"), 2);
    assert_eq!(depth("if a\n  b\nend\nx if y\nreturn if z"), 1);
    assert_eq!(depth("while a do\n  b\nend"), 1);
    assert_eq!(depth("x = y.end + z.begin"), 0);
    assert_eq!(depth("def end; end"), 1);
    assert_eq!(depth("{ end: 1, if: 2 }"), 1);
    assert_eq!(depth("x = %q(((a)))"), 1);
    assert_eq!(depth("x = %w[a b] + %i<c>"), 1);
    assert_eq!(depth("x = ?( + ?)"), 0);
    assert_eq!(depth("x = $\" + $'"), 0);
    assert_eq!(depth("x = :\"((\" + :/"), 1);
    assert_eq!(depth("x = /((/ + 1 / (2)"), 1);
    assert_eq!(depth("=begin\n((((\n=end\nx"), 0);
    assert_eq!(depth("x\n__END__\n(((("), 0);
    assert_eq!(depth("def `(c); end"), 2);
    assert_eq!(depth("class << self\nend"), 1);
}

#[test]
fn a_document_that_never_ends_and_holds_another_is_not_read() {
    let raw = |code: &str| ruby_raw(code.as_bytes());
    // The grammar's scanner goes over such a run again from each
    // `=begin`; one document that never ends is read, as before.
    assert_eq!(raw("=begin\n=begin\nx\n"), Some(Raw::Doc));
    assert_eq!(raw("x\n=begin \ny\n=begin\t\n"), Some(Raw::Doc));
    assert_eq!(raw(&"=begin\n".repeat(9000)), Some(Raw::Doc));
    assert_eq!(raw("=begin\nx = 1\n"), None);
    assert_eq!(raw("=begin\n =begin\n"), None);
    assert_eq!(raw("=begin\n=begin\n=end\n"), None);
}

#[test]
fn ruby_heredocs_are_read_as_the_grammar_reads_them() {
    // The body is text, to a line of its word, past spaces for `<<~`.
    assert_eq!(depth("x = <<A\n((((\nA\n"), 1);
    assert_eq!(depth("x = <<~A\n  ((((\n  A\n(("), 2);
    // A field in the body is code, and the word may end the body
    // right after it, as the grammar's scanner reads it.
    assert_eq!(depth("x = <<A\n#{(a)}\nA\n"), 3);
    assert_eq!(depth("x = <<A\n#{a}A\n(("), 2);
    // The bodies of a line's heredocs, one after the other.
    assert_eq!(depth("x = [<<A, <<B]\na\nA\n(b\nB\n((("), 3);
    // After a name the grammar reads `<<WORD` as a heredoc, after a
    // value as a shift.
    assert_eq!(depth("x<<A\n((((\nA\n"), 1);
    assert_eq!(depth("1<<A\n(("), 2);
}

#[test]
fn ruby_marks_what_the_grammar_s_scanner_cannot_hold() {
    let marks = |code: &str| ruby(code).marks;
    assert_eq!(
        marks(&format!("x = <<{}\n", "A".repeat(MAX_HEREDOC_WORD))),
        0
    );
    assert_eq!(
        marks(&format!("x = <<{}\n", "A".repeat(MAX_HEREDOC_WORD + 1))),
        1
    );
    assert_eq!(marks("x = <<\"É\"\n"), 1);
    assert_eq!(marks("x = <<É\n"), 1);
    assert_eq!(marks("x = <<\"A\nA\"\n"), 1);
    let literals = |n: usize| format!("x = {}{}", "\"#{".repeat(n), "}\"".repeat(n));
    assert_eq!(marks(&literals(MAX_RUBY_LITERALS)), 0);
    assert_eq!(marks(&literals(MAX_RUBY_LITERALS + 1)), 1);
    let nesting = |n: usize| format!("x = %q({}{})", "(".repeat(n), ")".repeat(n));
    assert_eq!(marks(&nesting(MAX_RUBY_NESTING)), 0);
    assert_eq!(marks(&nesting(MAX_RUBY_NESTING + 1)), 1);
    let heredocs = |n: usize| format!("x = [{}]\n", vec!["<<A"; n].join(", "));
    assert_eq!(marks(&heredocs(MAX_HEREDOCS)), 0);
    assert_eq!(marks(&heredocs(MAX_HEREDOCS + 1)), 1);
}

#[test]
fn ruby_raw_text_refuses_a_heredoc_word_no_context_can_hold() {
    let raw = |code: &str| ruby_raw(code.as_bytes());
    let word = |n: usize| "A".repeat(n);
    // A heredoc's word, wherever it stands: in a comment, a string, past
    // `__END__`, after a space Ruby does not read as one.
    assert_eq!(raw(&format!("# <<{}", word(65))), Some(Raw::HeredocWord));
    assert_eq!(
        raw(&format!("x = 1\u{a0}<<{}", word(65))),
        Some(Raw::HeredocWord)
    );
    assert_eq!(raw(&format!("<<~{}", word(64))), None);
    assert_eq!(raw("<<-É"), Some(Raw::HeredocWord));
    assert_eq!(raw("<<'É'"), Some(Raw::HeredocWord));
    assert_eq!(raw("<<'A\nA'"), Some(Raw::HeredocWord));
    assert_eq!(raw("<<'A"), Some(Raw::HeredocWord));
    assert_eq!(raw("<<'A'"), None);
    // Right after a quote, a `#` or a method's `.` too: Ruby starts no
    // heredoc there, but the grammar, at an error, takes any token for
    // valid and the scanner reads one.
    assert_eq!(raw("x = \"<<\"\ny = 1 # \"\n"), Some(Raw::HeredocWord));
    assert_eq!(raw("''<<`a\nb`"), Some(Raw::HeredocWord));
    assert_eq!(raw(&format!("''<<{}", word(65))), Some(Raw::HeredocWord));
    assert_eq!(raw(&format!("x.<<{}", word(65))), Some(Raw::HeredocWord));
    assert_eq!(raw("x.<<\"a b\" + c\nd = \"e\""), None);
    assert_eq!(raw("x..<<\"a\nb\""), Some(Raw::HeredocWord));
}

#[test]
fn ruby_raw_text_refuses_an_escape_ruby_reads_with_the_next_character() {
    let raw = |code: &str| ruby_raw(code.as_bytes());
    // Ruby reads `\c`, `\C-` and `\M-` with the character after them.
    for refused in [
        "\"\\c\"",
        "\"\\C-\"",
        "\"\\M-\"",
        "\"\\M-\\C-a\"",
        "\\c#",
        "\\c",
    ] {
        assert_eq!(raw(refused), Some(Raw::Escape), "{refused}");
    }
    for refused in ["\"#$\\\\c\"", "\"#$\\\\M-\"", "%Q(#$\\\\C-)"] {
        assert_eq!(raw(refused), Some(Raw::Escape), "{refused}");
    }
    for read in [
        "\"\\cA\"",
        "\"\\C-b\\M-1\"",
        "\"\\\\c\"",
        "'C:\\\\Cache'",
        "\"\\C\"",
        "'\\Camilo'",
    ] {
        assert_eq!(raw(read), None, "{read}");
    }
}

#[test]
fn ruby_raw_text_refuses_more_heredocs_than_the_scanner_state_holds() {
    let raw = |code: &str| ruby_raw(code.as_bytes());
    let word = |n: usize| "A".repeat(n);
    // All the heredocs the text may start, in the scanner's state.
    let starts = |n: usize| "<<A ".repeat(n);
    assert_eq!(raw(&starts(MAX_RUBY_HEREDOC_BYTES / 5)), None);
    assert_eq!(
        raw(&starts(MAX_RUBY_HEREDOC_BYTES / 5 + 1)),
        Some(Raw::Heredocs)
    );
    // And with the literals a text may start (a quote, a backtick, a `/`
    // or a `%` each), where it starts a heredoc.
    let quoted = |n: usize| format!("x = <<A\nA\n{}", "'".repeat(n));
    let room = (MAX_RUBY_STATE - 2 - 5) / 5;
    assert_eq!(raw(&quoted(room)), None);
    assert_eq!(raw(&quoted(room + 1)), Some(Raw::Heredocs));
    assert_eq!(raw(&format!("x = a\n{}", "'".repeat(1_000))), None);
    assert_eq!(
        raw(&format!("{}x = <<A\nA\n", "/%`\"".repeat(60))),
        Some(Raw::Heredocs)
    );
    assert_eq!(raw(&format!("<<'{}' ", word(60)).repeat(4)), None);
    assert_eq!(
        raw(&format!("<<'{}' ", word(60)).repeat(5)),
        Some(Raw::Heredocs)
    );
}

#[test]
fn ruby_raw_text_refuses_more_interpolations_and_nesting_than_the_scanner_holds() {
    let raw = |code: &str| ruby_raw(code.as_bytes());
    // `#{` beyond what the scanner holds in all.
    let fields = |n: usize| "\"#{a}\" ".repeat(n);
    assert_eq!(raw(&fields(MAX_RUBY_INTERPOLATIONS)), None);
    assert_eq!(
        raw(&fields(MAX_RUBY_INTERPOLATIONS + 1)),
        Some(Raw::Interpolations)
    );
    // A `%` literal's openers, to its close, or with a field to the end.
    let nesting = |n: usize| format!("%q({}{})", "(".repeat(n), ")".repeat(n));
    assert_eq!(raw(&nesting(MAX_RUBY_NESTING)), None);
    assert_eq!(raw(&nesting(MAX_RUBY_NESTING + 1)), Some(Raw::Nesting));
    let fielded = |n: usize| format!("%(#{{a}})\n{}", "f(x) ".repeat(n));
    assert_eq!(raw(&fielded(MAX_RUBY_NESTING)), None);
    assert_eq!(raw(&fielded(MAX_RUBY_NESTING + 1)), Some(Raw::Nesting));
    assert_eq!(raw(&format!("%r{{\\d}}\n{}", "{}".repeat(300))), None);
}

#[test]
fn ruby_predicate_keys_and_operator_symbols_are_read_as_they_are() {
    // `success?: true` is a key, `alias :<< :push` and `wont_be :<, 1`
    // are symbols: nothing to be unsure of after them.
    assert_eq!(depth("double(success?: true)\n(a)"), 1);
    assert_eq!(depth("alias :<< :push\n(a)"), 1);
    assert_eq!(depth("wont_be :<, 1\n(a)"), 1);
    assert_eq!(depth("x.any?{ |y| y }\n(a)"), 1);
    // An escaped line end in a heredoc's body is read as the grammar
    // reads it, and the code after the body as code.
    assert_eq!(ruby("x = <<A\n  \"a\" \\\n  b\nA\n(a)(b)(c)").depth, 1);
}

fn classed(code: &str) -> usize {
    ruby(code).classed
}

#[test]
fn ruby_counts_where_the_scanner_asks_of_the_host_s_c_library() {
    // The words of a `%w` literal end at a space, whatever it is.
    assert_eq!(classed("x = %w[a\u{3000}b]"), 1);
    assert_eq!(classed("x = %w[a\u{3000} \u{a0}b]"), 2);
    assert_eq!(classed("x = %i[a\u{3000}b]"), 1);
    assert_eq!(classed("x = %W[a\u{3000}b#{1}\u{a0}]"), 2);
    assert_eq!(classed("x = %I<a<\u{a0}>b>"), 1);
    assert_eq!(classed("x = %w[caf\u{e9} b\\\u{a0}c]"), 0);
    assert_eq!(classed("x = %q[a\u{3000}b] + 'c\u{a0}' + \"d\u{a0}\""), 0);
    // A regular expression's flags end at a character that is no lower
    // case letter.
    assert_eq!(classed("x = /a/i\u{e9}"), 1);
    assert_eq!(classed("x = %r{a}i\u{e9}"), 1);
    assert_eq!(classed("x = %r/a/\u{e9}"), 1);
    assert_eq!(classed("x = /a\u{e9}/i \u{e9}"), 0);
    assert_eq!(classed("x = %r{a\u{e9}}"), 0);
    // A short interpolation reads a name or a global.
    for literal in ["\"#$\u{e9}\"", "`#@\u{e9}`", "/#@@\u{e9}/", "%Q(#$-\u{e9})"] {
        assert_eq!(classed(&format!("x = {literal}")), 1, "{literal}");
    }
    assert_eq!(classed("x = :\"#$\u{e9}\""), 1);
    assert_eq!(classed("x = '#$\u{e9}' + :'#@\u{e9}' + %q(#$\u{e9})"), 0);
    assert_eq!(classed("x = \"#{1}\u{e9}#$a\u{e9}\\\u{e9}\""), 0);
}

#[test]
fn ruby_counts_where_the_scan_reads_code_and_where_it_reads_a_name_as_its_ascii_twin() {
    // Where the scan reads code: after a `\`, a `&`, a `*`, a `-`, a
    // `<<`, and in a name that ends at a `:` or a `!`.
    assert_eq!(classed("f(*\u{3000}a)"), 1);
    assert_eq!(classed("f(&\u{a0}a, **\u{3000}b)"), 2);
    assert_eq!(classed("x = -\u{e9}"), 1);
    assert_eq!(classed("x = 1 + \\\u{3000}\n2"), 1);
    assert_eq!(classed("x = 1 + \\\r\u{3000}2"), 1);
    assert_eq!(classed("h = {caf\u{e9}: 1}"), 1);
    assert_eq!(classed("caf\u{e9}!"), 1);
    assert_eq!(classed("@caf\u{e9}!"), 1);
    assert_eq!(
        classed("caf\u{e9}::A + caf\u{e9}!=1 + caf\u{e9}? + caf\u{e9}"),
        0
    );
    assert_eq!(classed("def -\u{e9}; end"), 1);
    assert_eq!(classed("def +-\u{e9}; end"), 1);
    assert_eq!(classed("def +*\u{3000}; end"), 1);
    // A name read as its ASCII twin is, and the text of a string, a
    // comment, a document and a heredoc.
    assert_eq!(classed("caf\u{e9} = 1; puts caf\u{e9}, :caf\u{e9}"), 0);
    assert_eq!(
        classed("puts 'x' # caf\u{e9} \u{3000}\n=begin\n\u{3000}\n=end\n"),
        0
    );
    assert_eq!(classed("x = <<~A\n  caf\u{e9}\u{3000}\nA\nputs x"), 0);
    assert_eq!(classed("puts 1\n__END__\n\u{3000}"), 0);
}

#[test]
fn ruby_counts_every_character_past_ascii_where_it_is_unsure() {
    // A `?` that may start a character or a conditional.
    assert_eq!(classed("x ?\"a\" : \"\u{e9}\u{e9}\""), 2);
    // To the end of the line, or of the code where the line may start a
    // literal.
    assert_eq!(classed("x ?a\n\"\u{e9}\""), 0);
    assert_eq!(classed("x ?a \u{e9}\n\"\u{e9}\""), 1);
    assert_eq!(classed("x ?a :b\n\"\u{e9}\""), 1);
    assert_eq!(classed("x ?a :caf\u{e9}"), 1);
    assert_eq!(classed("x ?a :\u{e9}b + \u{e9}"), 2);
    // A short interpolation in a heredoc's body is read as the grammar
    // reads it, and its end is read again after the variable only
    // where the rest of the line is the heredoc's word.
    assert_eq!(classed("x = <<A\n#@a \u{e9} \u{3000}\nA\n"), 0);
    assert_eq!(
        classed("x = <<A\nHi #@name, caf\u{e9}\nA\nputs \"caf\u{e9}\""),
        0
    );
    assert_eq!(classed("x = <<A\n#@a \u{e9} A\nA\n"), 1);
    assert_eq!(classed("x = <<A\n#$\u{e9}\nA\n"), 1);
    assert_eq!(classed("x = <<A\n#@a\n#@b A  \n\u{e9}\nA\n"), 1);
    assert_eq!(classed("x = <<'A'\n#@a \u{e9} A\nA\n"), 0);
}

#[test]
fn ruby_does_not_take_a_colon_that_may_close_a_conditional_for_a_symbol() {
    // A `:` right after a value, with a `?` open, or after a string.
    assert_eq!(classed("x = a ? b :c\u{e9}!"), 1);
    assert_eq!(classed("x = a ?\n b :c\u{e9}!"), 1);
    assert_eq!(classed("x = {\"a\":\u{e9}!}"), 1);
    assert_eq!(classed("x = {\"a\":-\u{10031}}"), 1);
    assert_eq!(classed("x = a ? b :%w[a\u{3000}b]"), 1);
    // A symbol after an operand, a symbol after a symbol, a symbol an
    // operator ends at a space or a closer.
    assert_eq!(classed("x = a ? :b : \"\u{e9}\""), 0);
    assert_eq!(classed("x = a ? b : :c\nputs :d, \"\u{e9}\""), 0);
    assert_eq!(classed("foo ? bar\nputs :x, \"caf\u{e9}\""), 0);
    assert_eq!(classed("foo ? bar; puts :x, \"caf\u{e9}\""), 0);
    assert_eq!(classed("alias :a :b\n\"\u{e9}\""), 0);
    assert_eq!(classed("x = a ? :b :c\u{e9}!"), 1);
    assert_eq!(classed("x = a ? :b :%w[a\u{3000}b]"), 1);
    assert_eq!(classed("alias :a :<<x\n\"\u{e9}\""), 0);
    assert_eq!(classed("foo :[]=\n\"\u{e9}\""), 0);
    assert_eq!(classed("foo :+, \"\u{e9}\""), 0);
    assert_eq!(classed("foo :+ \"\u{e9}\""), 0);
    assert_eq!(classed("foo :) \"\u{e9}\""), 0);
    assert_eq!(classed("x = :<<x\n\"\u{e9}\""), 0);
    assert_eq!(classed("foo :+x \"\u{e9}\""), 1);
    assert_eq!(classed("x = :-\u{e9}"), 1);
}

#[test]
fn ruby_reads_a_name_given_a_literal_after_a_conditional_s_colon_and_a_backtick_call() {
    // A name given a literal or a heredoc after a conditional's colon.
    assert_eq!(classed("x = a ? b : c /\u{e9}/"), 1);
    assert_eq!(classed("x = a ? b : c %w[\u{e9}]"), 1);
    assert_eq!(classed("x = a ? b : c <<A\n\u{e9}\nA\n"), 1);
    assert_eq!(classed("x = a ? b : c\nfoo /\u{e9}/"), 0);
    assert_eq!(classed("h = [{\"a\": 1}, foo /caf\u{e9}/]"), 0);
    // A name and a literal's kind and delimiter, with no space.
    assert_eq!(classed("x = a%w[\u{e9}]"), 1);
    assert_eq!(classed("x = a%q(\u{e9})"), 1);
    assert_eq!(classed("x = a%w=1; \"\u{e9}\""), 0);
    assert_eq!(classed("x = a%w b; \"\u{e9}\""), 0);
    assert_eq!(classed("x = a%2 + \"\u{e9}\""), 0);
    // A call of the backtick method.
    assert_eq!(classed("foo.`%w[a\u{3000}b]"), 1);
}

#[test]
fn ruby_reads_the_colon_after_a_value_as_an_operator_and_stays_sure() {
    assert_eq!(classed("h = {\"name\":\"Jos\u{e9}\"}"), 0);
    assert_eq!(classed("h = {\"a\":1, \"b\":2}\nputs \"caf\u{e9}\""), 0);
    assert_eq!(classed("x = a ? (b) :%w[a\u{3000}b]"), 1);
    assert_eq!(classed("x = a ? 1 :%w[\u{e9}]"), 0);
    assert_eq!(classed("x = {\"a\":-\u{10031}}"), 1);
    assert_eq!(classed("x = a ? :b :c\u{e9}!"), 1);
    assert_eq!(classed("x = a ? b :%w[a\u{1c}b]"), 1);
    assert_eq!(classed("x = a ? b :%w[a\u{1b}b]"), 0);
    // A symbol where no value stands, a name given a literal after a
    // string key's colon only where a conditional's colon came.
    assert_eq!(classed("x = :caf\u{e9}!"), 0);
    assert_eq!(classed("x = (a)::\u{e9}!"), 1);
    assert_eq!(classed("h = {\"a\":c /\u{e9}/}"), 0);
    assert_eq!(classed("x = a ? (b) :c /\u{e9}/"), 1);
}

#[test]
fn ruby_reads_a_carriage_return_in_a_heredoc_as_the_grammar_does() {
    assert_eq!(classed("x = <<A\nfoo\rA\nputs %w[a\u{3000}b]"), 1);
    assert_eq!(classed("x = <<A\rfoo\rA\nputs %w[a\u{3000}b]"), 1);
    assert_eq!(classed("x = <<A\r\nfoo\r\nA\r\nputs \"\u{e9}\""), 0);
    assert_eq!(classed("x = <<A\nfoo\nA\nputs \"\u{e9}\""), 0);
    // A carriage return after the word, and no line feed, may end it.
    assert_eq!(classed("x = <<A\nA\rputs \"\u{e9}\""), 1);
    assert_eq!(classed("x = <<A\nA\r\nputs \"\u{e9}\""), 0);
}

#[test]
fn ruby_ends_at_an_end_marker_after_a_statement_only() {
    for opener in [
        "foo.",
        "x = 1 +",
        "x =",
        "x = a &&",
        "x = a ? b :",
        "x = y if",
        "foo &",
    ] {
        let code = format!("{opener}\n__END__\ny = %w[a{}b]", '\u{3000}');
        assert_eq!(classed(&code), 1, "{code:?}");
    }
    assert_eq!(classed("x = 1\n__END__\ny = %w[a\u{3000}b]"), 0);
    assert_eq!(classed("x = 1\n\n__END__\ny = %w[a\u{3000}b]"), 0);
    assert_eq!(classed("x = 1 # c\n# d\n__END__\ny = %w[a\u{3000}b]"), 0);
    assert_eq!(classed("x = 1 +\n# d\n__END__\ny = %w[a\u{3000}b]"), 1);
    assert_eq!(classed("x = <<A\nhi\nA\n__END__\ny = %w[a\u{3000}b]"), 0);
    assert_eq!(classed("x ?a\n__END__\ny = %w[a\u{3000}b]"), 1);
}

#[test]
fn ruby_literals_end_at_their_delimiter_before_an_escape_or_a_field() {
    assert_eq!(classed("x = %q\\a\\ + 1; y = %w[a\u{3000}b]"), 1);
    assert_eq!(classed("x = %q\\a\\ + \"\u{e9}\\u{3000}\""), 0);
    assert_eq!(classed("foo %#a#{ }\ny = /a/\u{e9}"), 1);
    assert_eq!(classed("foo %Q#a# + \"\u{e9}\" # {"), 0);
    assert_eq!(classed("x = %Q#a\\#b#c"), 0);
    // `__END__` ends the code at its top level only.
    assert_eq!(classed("f(\n__END__\n)\ny = %w[a\u{3000}b]"), 1);
    assert_eq!(classed("begin\n__END__\nend\ny = %w[a\u{3000}b]"), 1);
    assert_eq!(classed("x\n__END__x\ny = %w[a\u{3000}b]"), 1);
    assert_eq!(classed("x\n__END__\ny = %w[a\u{3000}b]"), 0);
    assert_eq!(depth("x\n__END__x\n(((("), 4);
    // A global's name, as any.
    assert_eq!(classed("x = $a\u{e9}!"), 1);
    assert_eq!(classed("x = $a\u{e9}"), 0);
    // The control characters a library reads as a space.
    assert_eq!(classed("x = %w[a\u{1c}b]"), 1);
    assert_eq!(classed("x = %w[a\u{1f}b]"), 1);
    assert_eq!(classed("x = %w[a\u{1b}b\u{20}]"), 0);
}

#[test]
fn ruby_where_the_scan_is_unsure_it_counts_more() {
    // `x ?a :b` may be a conditional or a character: to the end of the
    // line every opener counts and no closer closes.
    assert_eq!(depth("x ?a :b\n(a)"), 1);
    assert_eq!(depth("x ?( ) ( )\n()"), 3);
    // A line that may start a literal makes it so to the end of the
    // code.
    assert_eq!(depth("x ?\"a\n()()"), 2);
}

#[test]
fn ruby_goes_on_where_the_grammar_does_before_an_end_marker() {
    let tail = "\n__END__\ny = %w[a\u{3000}b]";
    // A conditional's `?` open, `defined?` with nothing after it, an
    // `alias` and an `undef` without their names.
    for code in [
        "x = defined?",
        "x = c ? b",
        "x = c ? :b",
        "alias a",
        "alias :a",
        "alias",
        "undef",
        "undef a,",
    ] {
        assert_eq!(classed(&format!("{code}{tail}")), 1, "{code:?}");
    }
    for code in [
        "x = a ? b : c",
        "alias a b",
        "alias :a :b",
        "alias $a $b",
        "undef a",
        "x = defined?(y)",
        "x = defined? y",
        "x = y.empty?",
        "x = y.empty? ? 1 : 2",
    ] {
        assert_eq!(classed(&format!("{code}{tail}")), 0, "{code:?}");
    }
    // Ruby ends the code at `__END__` after the names have come.
    assert_eq!(classed("alias a b\n__END__\ny = %w[a\u{3000}b]"), 0);
    assert_eq!(
        classed("x = c ? b : 1\n__END__\n: 1; y = %w[a\u{3000}b]"),
        0
    );
}

#[test]
fn ruby_is_unsure_where_the_grammar_reads_an_operator_symbol_or_a_range_another_way_than_the_scan()
{
    let wide = "%w[a\u{3000}b]";
    // A symbol of an operator that is not the operator's name alone.
    assert_eq!(classed(&format!("x = :<</{wide}")), 1);
    assert_eq!(classed("x = :<</a\u{e9}"), 1);
    assert_eq!(classed("alias :a :<</a\u{e9}"), 1);
    assert_eq!(classed(":%x /a\u{3000}b/"), 1);
    assert_eq!(classed("1 .. :%x /a\u{3000}b/"), 1);
    assert_eq!(classed("x = [:+, :<<, :[]=, :<=>]; y = \u{e9}"), 0);
    assert_eq!(classed("x = [:+].map(&:-@); y = \u{e9}"), 0);
    assert_eq!(classed("x = a.inject(:+) # \u{e9}"), 0);
    // `alias` and `undef` given a backtick or a `<` for a name.
    assert_eq!(classed("alias `\u{e9}!"), 1);
    assert_eq!(classed("undef `\u{e9}"), 1);
    assert_eq!(classed("alias a `\u{e9}"), 1);
    assert_eq!(classed("alias <<A\ny = \u{e9}"), 1);
    assert_eq!(classed(&format!("alias <<A\nhi\nA\ny = {wide}")), 1);
    assert_eq!(classed("alias a b; x = `ls \u{e9}`"), 0);
    assert_eq!(classed("alias a b\nx = <<A\n\u{e9}\nA\n"), 0);
    // A name after `..`, then a `/`, a `%` or a `<<` the grammar reads as
    // an operator.
    assert_eq!(classed("1 .. x /a\u{3000}b/"), 1);
    assert_eq!(classed(".. x /a\u{3000}b/"), 1);
    assert_eq!(classed("1..x %w[a\u{3000}b]"), 1);
    assert_eq!(classed("1.. x %w[a\u{3000}b]"), 1);
    assert_eq!(classed("1.. x <<A\n\u{e9}\nA"), 1);
    assert_eq!(classed("x = (a..b); y = %w[caf\u{e9} b]"), 0);
    assert_eq!(classed("x = a..b / 2 # \u{e9}"), 0);
}

#[test]
fn ruby_is_unsure_where_the_grammar_reads_a_symbol_after_a_symbol_or_a_name_another_way() {
    // A symbol right after a symbol, or after a name in a hash.
    assert_eq!(classed("x = :s:\u{e9}!"), 1);
    assert_eq!(classed("x = :s:\u{e9}:"), 1);
    assert_eq!(classed("{x.y :\u{e9}!"), 1);
    assert_eq!(classed("{x.y :\u{e9}:"), 1);
    assert_eq!(classed("x = :s; y = :\u{e9}!"), 0);
    assert_eq!(classed("x = [:s, :\u{e9}!]"), 0);
    assert_eq!(classed("{a: :\u{e9}!}"), 0);
    assert_eq!(classed("{x.y :b, z: \"\u{e9}\"}"), 0);
    assert_eq!(classed("foo { x.y :\u{e9} }"), 0);
    assert_eq!(classed("x = a ? :s : :\u{e9}!"), 0);
    // A `%` or a `/` after a name and a space, with a name past ASCII that
    // a `!` ends in the rest.
    assert_eq!(classed("p %x(\u{e9}!)"), 1);
    assert_eq!(classed("z = 1 + p %x(\u{e9}!) ; y = 2"), 1);
    assert_eq!(classed("p /\u{e9}!/"), 1);
    assert_eq!(classed("p %x(\n\u{e9}!\n)"), 1);
    assert_eq!(classed("p %w[caf\u{e9} b]"), 0);
    assert_eq!(classed("p %x(a b) # \u{e9}"), 0);
    assert_eq!(classed("puts %w[caf\u{e9} b].join(\", \")"), 0);
    assert_eq!(classed("x = 1; y = x % 2 + \u{e9}!"), 1);
}
