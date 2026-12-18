//! The walk over names, keywords, globals and numbers.

use super::{Before, LastToken, Range, RubyLexer};
use crate::scan::ruby::names::{ruby_name_end, utf8_len, RUBY_OPERATOR_NAME};
use crate::scan::ruby::state::Rb;
use crate::scan::ruby::{RUBY_BLOCKS, RUBY_HEADED, RUBY_OPERAND_KEYWORDS};
use crate::scan::{host_ruby, name_byte, Next};

impl RubyLexer<'_> {
    /// The name of a method after `def`, which is an operator (`def <=>`,
    /// `` def ` ``).
    pub(super) fn def_operator(&mut self) {
        let first = self.at;
        while self.at < self.text.len() && RUBY_OPERATOR_NAME.contains(&self.text[self.at]) {
            if self.at > first {
                self.scan.classed += host_ruby::in_code(self.code, self.at);
            }
            self.at += 1;
        }
        self.scan.next = Next::Operand;
    }

    /// A name, a variable (`@x`, `$x`) or a number, which starts with `byte`.
    pub(super) fn name(&mut self, byte: u8, before: Before) {
        self.range = if before.range {
            Range::Named
        } else {
            Range::None
        };
        let text = self.text;
        let start = self.at;
        if byte == b'$' {
            self.global(start);
            return;
        }
        while self.at < text.len() && text[self.at] == b'@' {
            self.at += 1;
        }
        self.at = ruby_name_end(text, self.at);
        self.scan.classed += host_ruby::word(text, start, self.at);
        let word = &text[start..self.at];
        if byte.is_ascii_digit() {
            self.number();
            return;
        }
        if !self.name_suffix() {
            return;
        }
        // A label (`key: value`) is no keyword.
        let label = text.get(self.at) == Some(&b':') && text.get(self.at + 1) != Some(&b':');
        let keyword =
            matches!(self.last, LastToken::Other | LastToken::Class) && !label && byte != b'@';
        let was_def = self.last == LastToken::Def;
        self.last = LastToken::Other;
        if label {
            self.at += 1;
            self.scan.next = Next::Operand;
            return;
        }
        if !keyword {
            // A method's name after `def` may be `self.name`.
            if was_def && text.get(self.at) == Some(&b'.') {
                self.at += 1;
                self.last = LastToken::Def;
                return;
            }
            self.scan.next = Next::Operator;
            self.scan.command = true;
            return;
        }
        self.keyword(word, before.last == LastToken::Return);
    }

    /// A global (`$x`, `$-x`, `$"`) starting at `start`.
    fn global(&mut self, start: usize) {
        let text = self.text;
        // A global, `$"` and `$'` among them.
        self.at += 1;
        if text.get(self.at) == Some(&b'-') {
            self.at += 1;
        }
        if text.get(self.at).is_some_and(|&b| name_byte(b)) {
            self.at = ruby_name_end(text, self.at);
            self.scan.classed += host_ruby::word(text, start, self.at);
        } else {
            self.at += text.get(self.at).map_or(0, |&b| utf8_len(b));
        }
        self.scan.next = Next::Operator;
        self.scan.command = true;
        self.after_value();
    }

    /// A number, its fraction and exponent with it.
    fn number(&mut self) {
        let text = self.text;
        while self.at + 1 < text.len()
            && text[self.at] == b'.'
            && text[self.at + 1].is_ascii_digit()
        {
            self.at = ruby_name_end(text, self.at + 1);
        }
        self.scan.next = Next::Operator;
        self.after_value();
    }

    /// A value is read where a member's name or a method's name could be: it
    /// ends them, but not what a `class` waits for.
    fn after_value(&mut self) {
        if self.last != LastToken::Class {
            self.last = LastToken::Other;
        }
    }

    /// The `!` or `?` that ends a method's name (`empty?`, `save!`), but not
    /// in `x != y`; a `?` before what may start a literal is a name's or a
    /// conditional's. Whether the scan is sure of the name.
    fn name_suffix(&mut self) -> bool {
        let text = self.text;
        match text.get(self.at) {
            Some(b'!') if !matches!(text.get(self.at + 1), Some(b'=' | b'~')) => self.at += 1,
            Some(b'?') => match text.get(self.at + 1) {
                None => self.at += 1,
                Some(&b)
                    if b.is_ascii_whitespace() || name_byte(b) || b")]},;.(:{".contains(&b) =>
                {
                    self.at += 1;
                }
                Some(_) => {
                    self.doubt();
                    return false;
                }
            },
            _ => {}
        }
        true
    }

    /// The keyword `word`, which opens or closes a block, waits for names,
    /// and tells what comes next.
    fn keyword(&mut self, word: &[u8], was_return: bool) {
        if word == b"end" {
            if let Some(Rb::Block { .. }) = self.scan.top() {
                self.scan.pop();
            }
            self.scan.next = Next::Operator;
            return;
        }
        if word == b"do" {
            match self.scan.top() {
                Some(Rb::Block { head: true }) => self.scan.set_top(Rb::Block { head: false }),
                _ => self.scan.push(Rb::Block { head: false }),
            }
        } else if RUBY_BLOCKS.contains(&word) {
            self.scan.push(Rb::Block { head: false });
        } else if RUBY_HEADED.contains(&word) && self.scan.next == Next::Operand && !was_return {
            let head = matches!(word, b"while" | b"until" | b"for");
            self.scan.push(Rb::Block { head });
        }
        match word {
            b"alias" => self.names = 2,
            b"undef" => self.names = 1,
            _ => {}
        }
        self.defined_wait = word == b"defined" && self.at > 0 && self.text[self.at - 1] == b'?';
        self.last = match word {
            b"def" => LastToken::Def,
            b"class" => LastToken::Class,
            b"return" => LastToken::Return,
            _ => LastToken::Other,
        };
        if RUBY_OPERAND_KEYWORDS.contains(&word) {
            self.scan.next = Next::Operand;
        } else if matches!(
            word,
            b"self" | b"nil" | b"true" | b"false" | b"__FILE__" | b"__LINE__" | b"__dir__"
        ) {
            self.scan.next = Next::Operator;
        } else {
            self.scan.next = Next::Operator;
            self.scan.command = true;
        }
    }
}
