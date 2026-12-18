//! The walk over what is not a name: operators, brackets, and the starts of
//! literals, symbols and heredocs.

use super::{Before, Flow, LastToken, Range, RubyLexer};
use crate::scan::ruby::heredoc::{restart_heredoc, ruby_heredoc};
use crate::scan::ruby::names::{
    last_name_ends_past_ascii, name_ends_past_ascii, ruby_name_end, utf8_len, RUBY_OPERATOR_NAME,
};
use crate::scan::ruby::state::{Conditionals, Lit, Quote, Rb};
use crate::scan::ruby::MAX_HEREDOCS;
use crate::scan::{host_ruby, name_byte, opening, Next};

/// The operators a symbol may name (`:+`, `:<=>`, `:[]=`).
const RUBY_OPERATOR_SYMBOLS: [&str; 30] = [
    "+", "-", "*", "/", "%", "**", "==", "!=", "=~", "!~", "===", "<=>", "<", "<=", ">", ">=",
    "<<", ">>", "&", "|", "^", "~", "!", "[]", "[]=", "+@", "-@", "~@", "!@", "`",
];

/// The kinds a `%` may be followed by that make a literal (`%q(…)`).
const PERCENT_KINDS: &[u8] = b"qQwWiIsrx";

/// What the scan knows of the token it is at, from what came before and
/// after it.
struct Context {
    before: Before,
    /// The byte after the token.
    after: Option<u8>,
    /// What may start a literal after a name and a space, with no space after
    /// it, may be its argument or an operator.
    either: bool,
    /// Whether a space, a line end, an `=` or the end of the code follows.
    spaced_after: bool,
    /// The last name came right after a `..`.
    range_named: bool,
}

impl Context {
    /// Whether the token before was `last`: `.`, `&.` or `::` for a member,
    /// `class`, or a symbol.
    fn was(&self, last: LastToken) -> bool {
        self.before.last == last
    }

    /// Whether the token may start a literal as a call's argument, after a
    /// name and a space with no space after it.
    fn argument_start(&self) -> bool {
        self.either && !self.spaced_after
    }

    /// Whether `after` is a byte that makes a colon one of a conditional or
    /// of a symbol: not a second colon and no space.
    fn colon_follows(&self) -> bool {
        self.after
            .is_some_and(|b| b != b':' && !b.is_ascii_whitespace())
    }
}

impl RubyLexer<'_> {
    /// The step of a token that is no name, at the byte `byte`.
    pub(super) fn operator(&mut self, byte: u8, before: Before) -> Flow {
        let after = self.text.get(self.at + 1).copied();
        let cx = Context {
            before,
            after,
            either: self.scan.next == Next::Either && before.command,
            spaced_after: after.is_none_or(|b| b.is_ascii_whitespace() || b == b'='),
            range_named: self.range == Range::Named,
        };
        self.range = Range::None;
        self.last = LastToken::Other;
        match byte {
            b'`' => self.backtick(&cx),
            b'<' => self.less(&cx),
            b'/' => self.slash(&cx),
            b'%' => self.percent(&cx),
            b'"' | b'\'' => {
                self.scan
                    .push(Rb::Text(Quote::new(byte, byte == b'"', Lit::Plain)));
                Flow::Onward
            }
            b'?' => self.question(&cx),
            b':' => self.colon(&cx),
            b'(' | b'[' | b'{' => {
                self.scan.push(Rb::Bracket(byte));
                self.scan.next = Next::Operand;
                Flow::Onward
            }
            b')' | b']' => {
                if self.scan.top() == Some(Rb::Bracket(opening(byte))) {
                    self.scan.pop();
                }
                self.scan.next = Next::Operator;
                Flow::Onward
            }
            b'}' => self.close_brace(),
            b';' => {
                self.end_head();
                self.scan.conditionals = Conditionals::default();
                self.scan.next = Next::Operand;
                Flow::Onward
            }
            b'.' => self.dot(&cx),
            b'&' if after == Some(b'.') => {
                self.last = LastToken::Member;
                self.at += 2;
                self.scan.next = Next::Operator;
                Flow::Next
            }
            _ => {
                self.scan.next = Next::Operand;
                Flow::Onward
            }
        }
    }

    /// The head of a loop ends where the line or the statement does.
    pub(super) fn end_head(&mut self) {
        if let Some(Rb::Block { head: true }) = self.scan.top() {
            self.scan.set_top(Rb::Block { head: false });
        }
    }

    /// A backtick: a command string, or a call to the backtick method.
    fn backtick(&mut self, cx: &Context) -> Flow {
        // Where an `alias` or an `undef` waits for a name, the grammar reads
        // a backtick as the operator's name, where the scan reads the start
        // of a string.
        if cx.before.naming {
            self.doubt();
            return Flow::Next;
        }
        // A method's name after a `.`, `&.` or `::`: a call to the backtick
        // method, which takes an argument as any other.
        if cx.was(LastToken::Member) {
            self.scan.next = Next::Operator;
            self.scan.command = true;
            return Flow::Onward;
        }
        self.scan.push(Rb::Text(Quote::new(b'`', true, Lit::Plain)));
        Flow::Onward
    }

    /// A `<`: a shift, a comparison, or the start of a heredoc.
    fn less(&mut self, cx: &Context) -> Flow {
        let shifts = cx.after == Some(b'<');
        // Where an `alias` or an `undef` waits for a name, the grammar reads
        // a `<` as the operator's name, where the scan reads the start of a
        // heredoc.
        let doubted = cx.before.naming
            // After `.. x` the grammar reads the `<<` as an operator.
            || (cx.range_named && shifts && cx.before.command)
            || (self.scan.conditionals.colon && shifts && !cx.was(LastToken::Class) && cx.before.command);
        if doubted {
            self.doubt();
            return Flow::Next;
        }
        // After a name, spaced or not, the grammar reads `<<WORD` as a
        // heredoc (`x<<A`), after a value as a shift (`1<<A`).
        if shifts
            && !cx.was(LastToken::Class)
            && (self.scan.next == Next::Operand || cx.before.command)
        {
            return self.heredoc_start();
        }
        self.scan.next = Next::Operand;
        Flow::Onward
    }

    /// A `<<` that starts a heredoc, or does not.
    fn heredoc_start(&mut self) -> Flow {
        match ruby_heredoc(self.text, self.at) {
            Some(Err(())) => {
                self.scan.marks += 1;
                Flow::Next
            }
            Some(Ok((heredoc, end))) => {
                let open = self
                    .scan
                    .frames
                    .iter()
                    .filter(|frame| matches!(frame, Rb::Heredoc(..)))
                    .count();
                if open > 0 {
                    // A heredoc started in another's body.
                    self.doubt_to_end();
                    return Flow::Next;
                }
                self.scan.heredocs.push(heredoc);
                self.scan.pending.push(self.scan.heredocs.len() - 1);
                if self.scan.pending.len() > MAX_HEREDOCS {
                    self.scan.marks += 1;
                }
                self.at = end;
                self.scan.next = Next::Operator;
                Flow::Next
            }
            None => {
                self.at += 2;
                self.scan.next = Next::Operand;
                Flow::Next
            }
        }
    }

    /// Whether a `/` or a `%` after a name and a space, with no space after
    /// it, is read as the start of a literal where it may divide or take a
    /// modulo, and then a name past ASCII that a `!` or a `:` ends, in what
    /// the scan reads as the literal's text, is code the scanner asks of the
    /// host about (`p %x(é!)`): unsure when the rest of the code holds one,
    /// to its end, as a literal may go on to there.
    fn literal_may_hold_late_name(&self) -> bool {
        let text = self.text;
        let at = self.at;
        (*self.late.get_or_init(|| last_name_ends_past_ascii(text))).is_some_and(|last| last >= at)
    }

    /// A `/`: a division, or the start of a regular expression.
    fn slash(&mut self, cx: &Context) -> Flow {
        if let Some(flow) = self.doubted_slash_or_percent(cx) {
            return flow;
        }
        if self.doubted_after_colon(cx) {
            return Flow::Next;
        }
        if self.scan.next == Next::Operand || cx.argument_start() {
            self.scan.push(Rb::Text(Quote::new(b'/', true, Lit::Regex)));
        } else {
            self.scan.next = Next::Operand;
        }
        Flow::Onward
    }

    /// The cases where the scan cannot tell a `/` or a `%` that starts a
    /// literal from an operator, in the order they are asked.
    fn doubted_slash_or_percent(&mut self, cx: &Context) -> Option<Flow> {
        // After `.. x` the grammar reads the `/` or the `%` as an operator,
        // where it reads a name and a space and a `/` as a literal elsewhere.
        if cx.range_named && cx.argument_start() {
            self.doubt();
            return Some(Flow::Next);
        }
        if cx.argument_start() && self.literal_may_hold_late_name() {
            self.doubt_to_end();
            return Some(Flow::Next);
        }
        None
    }

    /// The case after the ones of [`Self::doubted_slash_or_percent`] shared
    /// by the `/` and the `%`: after a name and a space, the grammar reads a
    /// `/` or a `%` with no space after it as a literal's start, as Ruby
    /// reads a call's argument (`p /a/`): where Ruby reads a division of a
    /// local (`x = 1; x /2`) the grammar reads more as literal than Ruby
    /// does, and this scan reads it as the grammar does.
    fn doubted_after_colon(&mut self, cx: &Context) -> bool {
        let doubted = self.scan.conditionals.colon && cx.argument_start();
        if doubted {
            self.doubt();
        }
        doubted
    }

    /// A `%`: a modulo, or the start of a `%` literal.
    fn percent(&mut self, cx: &Context) -> Flow {
        if let Some(flow) = self.doubted_slash_or_percent(cx) {
            return flow;
        }
        // A `%` and a literal's kind and delimiter right after a name, with
        // no space: a modulo of the name by a call, or the argument of a
        // call the grammar reads, and the scan cannot tell which.
        if cx.before.command
            && self.scan.next == Next::Operator
            && cx.after.is_some_and(|b| PERCENT_KINDS.contains(&b))
            && self
                .text
                .get(self.at + 2)
                .is_some_and(|b| b.is_ascii_punctuation() && *b != b'=')
        {
            self.doubt();
            return Flow::Next;
        }
        if self.doubted_after_colon(cx) {
            return Flow::Next;
        }
        if self.scan.next == Next::Operand || cx.argument_start() {
            return self.percent_literal(cx.after);
        }
        self.scan.next = Next::Operand;
        Flow::Onward
    }

    /// A `%` that starts a literal: `after` is its kind (`%q(…)`) or its
    /// delimiter (`%(…)`).
    fn percent_literal(&mut self, after: Option<u8>) -> Flow {
        let text = self.text;
        let mut kind = after;
        let mut delimiter_at = self.at + 1;
        if kind.is_some_and(|b| PERCENT_KINDS.contains(&b)) {
            delimiter_at += 1;
        } else {
            kind = None;
        }
        let Some(delimiter) = text.get(delimiter_at).copied() else {
            return Flow::Onward;
        };
        if delimiter.is_ascii_whitespace() || delimiter == b'=' {
            self.doubt_to_end();
            return Flow::Next;
        }
        if delimiter.is_ascii_alphanumeric() || delimiter >= 0x80 {
            // No literal: an operator (or an error).
            self.scan.next = Next::Operand;
            return Flow::Onward;
        }
        let (open, close) = match delimiter {
            b'(' => (b'(', b')'),
            b'[' => (b'[', b']'),
            b'{' => (b'{', b'}'),
            b'<' => (b'<', b'>'),
            other => (0, other),
        };
        let interp = !kind.is_some_and(|b| b"qwis".contains(&b));
        let kind = match kind {
            Some(b'w' | b'W' | b'i' | b'I') => Lit::Words,
            Some(b'r') => Lit::Regex,
            _ => Lit::Plain,
        };
        self.scan.push(Rb::Text(Quote {
            open,
            ..Quote::new(close, interp, kind)
        }));
        self.at = delimiter_at + 1;
        Flow::Next
    }

    /// A `?`: a character literal, the `?` of a conditional, or the end of a
    /// method's name the scan could not tell.
    fn question(&mut self, cx: &Context) -> Flow {
        if !(self.scan.next == Next::Operand || cx.argument_start()) {
            self.scan.conditionals.open += 1;
            self.scan.next = Next::Operand;
            return Flow::Onward;
        }
        let after = cx.after;
        if cx.either || after.is_none_or(|b| b.is_ascii_whitespace()) {
            if cx.either {
                self.doubt();
                return Flow::Next;
            }
            self.scan.next = Next::Operand;
            return Flow::Onward;
        }
        // A character literal: `?a`, `?(`, `?\n`.
        let text = self.text;
        let mut end = self.at + 1;
        if after == Some(b'\\') {
            let escaped = text.get(end + 1).copied();
            if escaped.is_none_or(|b| b"uxCMc".contains(&b) || b.is_ascii_digit()) {
                self.doubt();
                return Flow::Next;
            }
            end += 1;
        }
        end += text.get(end).map_or(0, |&b| utf8_len(b));
        if text.get(end).is_some_and(|&b| name_byte(b)) {
            self.doubt();
            return Flow::Next;
        }
        self.at = end;
        self.scan.next = Next::Operator;
        Flow::Next
    }

    /// A `:`: the colon of a conditional or of a key, a `::`, a symbol, or
    /// the start of a string symbol.
    fn colon(&mut self, cx: &Context) -> Flow {
        let after = cx.after;
        // After a value, as a string or a number or a `)`, no symbol starts:
        // the grammar reads the colon of a conditional (`a ? (b) :c`) or of
        // a key that is a string (`{"a":c}`), and what follows is code.
        if self.scan.next == Next::Operator && !cx.was(LastToken::Symbol) && cx.colon_follows() {
            self.close_conditional();
            self.scan.next = Next::Operand;
            return Flow::Onward;
        }
        // After a name and a space (`a ? b :c`), or a symbol with a
        // conditional open (`a ? :b :c`), the colon may be a conditional's
        // or begin a symbol, and the grammar reads the first: what follows
        // is code, or a symbol's name.
        if self.scan.next != Next::Operand && self.scan.conditionals.open > 0 && cx.colon_follows()
        {
            self.scan.conditionals.open = self.scan.conditionals.open.saturating_sub(1);
            self.doubt();
            return Flow::Next;
        }
        if after == Some(b':') {
            self.at += 2;
            self.last = LastToken::Member;
            self.scan.next = Next::Operator;
            return Flow::Next;
        }
        if matches!(after, Some(b'"' | b'\'')) {
            self.scan.push(Rb::Text(Quote::new(
                after.unwrap_or(b'"'),
                after == Some(b'"'),
                Lit::Plain,
            )));
            self.at += 2;
            return Flow::Next;
        }
        if after.is_some_and(name_byte) {
            return self.name_symbol(cx);
        }
        if after.is_some_and(|b| RUBY_OPERATOR_NAME.contains(&b)) {
            return self.operator_symbol(cx);
        }
        self.close_conditional();
        self.scan.next = Next::Operand;
        Flow::Onward
    }

    /// A colon closes a conditional, if one is open.
    fn close_conditional(&mut self) {
        let conditionals = &mut self.scan.conditionals;
        conditionals.colon |= conditionals.open > 0;
        conditionals.open = conditionals.open.saturating_sub(1);
    }

    /// A symbol named by a name (`:name`, `:name?`).
    fn name_symbol(&mut self, cx: &Context) -> Flow {
        let text = self.text;
        let at = self.at;
        // A symbol right after a symbol (`:s:é!`), or after a name in a
        // hash's braces (`{x.y :é!`), where the grammar reads what follows
        // the colon as a name, whose end the scanner asks of the host.
        if (cx.was(LastToken::Symbol) && at > 0 && !text[at - 1].is_ascii_whitespace())
            || (self.scan.next != Next::Operand
                && self.scan.top() == Some(Rb::Bracket(b'{'))
                && name_ends_past_ascii(text, at + 1))
        {
            self.doubt();
            return Flow::Next;
        }
        self.at = ruby_name_end(text, at + 1);
        if matches!(text.get(self.at), Some(b'?' | b'!' | b'=')) {
            self.at += 1;
        }
        self.scan.next = Next::Operator;
        self.last = LastToken::Symbol;
        Flow::Next
    }

    /// A symbol named by an operator (`:/`, `:<=>`, `:[]=`). After a symbol
    /// (`alias :a :<<`) it is another, and after a name and a space
    /// (`wont_be :<, 1`) the grammar reads it as a call's argument.
    fn operator_symbol(&mut self, cx: &Context) -> Flow {
        let text = self.text;
        let at = self.at;
        let run = text[at + 1..]
            .iter()
            .take_while(|b| RUBY_OPERATOR_NAME.contains(b))
            .count();
        // A symbol's operator ends at a space or a closer; after a name and
        // a space, anything else after it may be the colon of a conditional
        // and a literal or an operator the grammar reads.
        let ends = text
            .get(at + 1 + run)
            .is_none_or(|b| b.is_ascii_whitespace() || b",)]};.".contains(b));
        // Not a name the grammar knows (`:<</`, `:%x`) it may read as the
        // operator's name and more, wherever the symbol stands.
        let name = &text[at + 1..at + 1 + run];
        let valid = RUBY_OPERATOR_SYMBOLS.iter().any(|op| op.as_bytes() == name);
        // Whether the rest of the line holds a literal's opener, found once
        // for the line and its symbols, so a line of many is read in linear
        // time.
        let from = at + 1 + run;
        if self.next_mark < from {
            self.next_mark = text[from..]
                .iter()
                .position(|&b| b == b'\n' || b"\"'`%/\\?:<".contains(&b))
                .map_or(text.len(), |found| from + found);
        }
        let literal = text.get(self.next_mark).is_some_and(|&b| b != b'\n');
        if !ends
            && (!valid
                || literal
                || (self.scan.next != Next::Operand && !cx.was(LastToken::Symbol)))
        {
            self.doubt();
            return Flow::Next;
        }
        // The symbol of an operator: `:/`, `:<=>`, `:[]=`.
        self.at += 1;
        while self.at < text.len() && RUBY_OPERATOR_NAME.contains(&text[self.at]) {
            self.scan.classed += host_ruby::in_code(self.code, self.at);
            self.at += 1;
        }
        self.scan.next = Next::Operator;
        self.last = LastToken::Symbol;
        Flow::Next
    }

    /// A `}`: the end of a `#{…}` field, or of a block or a hash.
    fn close_brace(&mut self) -> Flow {
        match self.scan.top() {
            Some(Rb::Field) => {
                self.scan.pop();
                self.at += 1;
                if let Some(Rb::Heredoc(..)) = self.scan.top() {
                    // The grammar reads the heredoc's end again where the
                    // field ends.
                    restart_heredoc(&mut self.scan, self.text, &mut self.at);
                }
                return Flow::Next;
            }
            Some(Rb::Bracket(b'{')) => self.scan.pop(),
            _ => {}
        }
        self.scan.next = Next::Operator;
        self.scan.command = true;
        Flow::Onward
    }

    /// A `.`: a member call, or a range (`..`, `...`).
    fn dot(&mut self, cx: &Context) -> Flow {
        if cx.after == Some(b'.') {
            self.range = Range::Dots;
            self.at += 2;
            if self.text.get(self.at) == Some(&b'.') {
                self.at += 1;
            }
            self.scan.next = Next::Operand;
            return Flow::Next;
        }
        self.last = LastToken::Member;
        self.scan.next = Next::Operator;
        Flow::Onward
    }
}
