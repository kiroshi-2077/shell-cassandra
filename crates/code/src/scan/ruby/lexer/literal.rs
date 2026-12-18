//! The walk inside a literal and inside a heredoc's body.

use super::{Flow, RubyLexer};
use crate::scan::ruby::heredoc::{
    heredoc_end, heredoc_ended, heredoc_word_line, restart_heredoc, End,
};
use crate::scan::ruby::names::{ruby_escape, utf8_len};
use crate::scan::ruby::state::{Lit, Quote, Rb};
use crate::scan::ruby::MAX_RUBY_NESTING;
use crate::scan::{host_ruby, Next};

impl RubyLexer<'_> {
    /// Read `byte` inside the literal `quote`. The scanner looks for the
    /// delimiters first, so a literal whose delimiter is a backslash or a `#`
    /// ends at it (`%q\a\`, `%#a#{`), and no escape or field starts there.
    pub(super) fn in_literal(&mut self, byte: u8, quote: Quote) {
        let Quote {
            close,
            open,
            interp,
            nest,
            kind,
        } = quote;
        let text = self.text;
        let delimiter = byte == close;
        if byte == b'\\' && !delimiter {
            self.at += 1 + text.get(self.at + 1).map_or(0, |&b| utf8_len(b));
            return;
        }
        if interp && byte == b'#' && !delimiter && text.get(self.at + 1) == Some(&b'{') {
            self.scan.push(Rb::Field);
            self.scan.next = Next::Operand;
            self.scan.command = false;
            self.at += 2;
            return;
        }
        if interp && byte == b'#' && !delimiter {
            self.scan.classed += host_ruby::interpolated(text, self.at);
        }
        if kind == Lit::Words && (byte >= 0xc0 || matches!(byte, 0x1c..=0x1f)) {
            self.scan.classed += usize::from(host_ruby::blank_at(self.code, self.at));
        }
        if open != 0 && byte == open {
            if nest + 1 > MAX_RUBY_NESTING {
                self.scan.marks += 1;
            }
            self.scan.set_top(Rb::Text(Quote {
                nest: nest + 1,
                ..quote
            }));
        } else if byte == close {
            if nest > 0 {
                self.scan.set_top(Rb::Text(Quote {
                    nest: nest - 1,
                    ..quote
                }));
            } else {
                self.end_literal(quote);
                return;
            }
        } else if byte == b'\n' && !self.scan.pending.is_empty() {
            // A heredoc's body starts at the end of a line that holds it
            // inside a literal.
            self.doubt_to_end();
            return;
        }
        self.at += 1;
    }

    /// The literal `quote` ends at the byte the cursor is at.
    fn end_literal(&mut self, quote: Quote) {
        let text = self.text;
        self.scan.pop();
        self.at += 1;
        if quote.kind == Lit::Regex {
            self.scan.classed += host_ruby::after_regex(text, self.at);
        }
        if quote.close == b'/' {
            // A regular expression's flags.
            while self.at < text.len() && text[self.at].is_ascii_lowercase() {
                self.at += 1;
            }
        }
        self.scan.next = Next::Operator;
        self.scan.command = false;
    }

    /// Read `byte` in the body of the heredoc at `index`, at the start of a
    /// line of it or not.
    pub(super) fn in_heredoc(&mut self, byte: u8, index: usize, start: bool) -> Flow {
        let Some(heredoc) = self.scan.heredocs.get(index) else {
            return Flow::End;
        };
        if start {
            self.heredoc_line_start(index);
            return Flow::Next;
        }
        let interp = heredoc.interp;
        let word = heredoc.word.clone();
        let text = self.text;
        match byte {
            b'\n' => {
                self.scan.set_top(Rb::Heredoc(index, true));
                self.at += 1;
            }
            // The grammar reads the heredoc's end after a carriage return
            // as after a line feed; Ruby, only after the line feed.
            b'\r' if text.get(self.at + 1) != Some(&b'\n') => self.doubt_to_end(),
            b'\\' if interp => {
                // An escape, as the grammar reads it; it reads the heredoc's
                // end again after it.
                if let Some(len) = ruby_escape(text, self.at) {
                    self.at += len;
                    restart_heredoc(&mut self.scan, text, &mut self.at);
                } else {
                    self.doubt_to_end();
                }
            }
            b'#' if interp && text.get(self.at + 1) == Some(&b'{') => {
                self.scan.push(Rb::Field);
                self.scan.next = Next::Operand;
                self.scan.command = false;
                self.at += 2;
            }
            b'#' if interp && matches!(text.get(self.at + 1), Some(b'@' | b'$')) => {
                self.scan.classed += host_ruby::interpolated(text, self.at);
                // The grammar reads the heredoc's end again after the
                // variable: it may end it only where the rest of the line is
                // its word.
                if heredoc_word_line(&mut self.scan, text, self.at, &word) {
                    self.doubt_to_end();
                } else {
                    self.at += 1;
                }
            }
            _ => self.at += 1,
        }
        Flow::Next
    }

    /// A line of a heredoc's body starts: its end is read here, past spaces
    /// and tabs for `<<-` and `<<~`.
    fn heredoc_line_start(&mut self, index: usize) {
        let text = self.text;
        let at = self.at;
        let mut from = at;
        while from < text.len() && matches!(text[from], b' ' | b'\t') {
            from += 1;
        }
        let Some(heredoc) = self.scan.heredocs.get(index) else {
            return;
        };
        let ends = if from > at && !heredoc.indent {
            End::Not
        } else {
            heredoc_end(text, from, &heredoc.word)
        };
        match ends {
            End::Ends(end) => {
                self.scan.pop();
                self.at = end;
                heredoc_ended(&mut self.scan);
            }
            End::Unsure => self.doubt_to_end(),
            End::Not => self.scan.set_top(Rb::Heredoc(index, false)),
        }
    }
}
