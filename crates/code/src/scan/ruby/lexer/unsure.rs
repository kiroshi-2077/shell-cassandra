//! The walk over text the scan is unsure of: it only counts more.

use super::RubyLexer;
use crate::scan::ruby::heredoc::ruby_heredoc;
use crate::scan::ruby::names::ruby_name_end;
use crate::scan::ruby::state::Rb;
use crate::scan::ruby::{
    MAX_HEREDOCS, MAX_RUBY_LITERALS, MAX_RUBY_NESTING, RUBY_BLOCKS, RUBY_HEADED,
};
use crate::scan::{name_byte, Next};

impl RubyLexer<'_> {
    /// Read `byte` where the scan is unsure what the text is: to the end of
    /// the line, or to the end of the code. Every opener counts and no
    /// closer closes.
    pub(super) fn in_unsure(&mut self, byte: u8) {
        // Where the scan is unsure what the text is, every character past
        // ASCII may be one the scanner asks of.
        self.scan.classed += usize::from(byte >= 0xc0 || matches!(byte, 0x1c..=0x1f));
        if byte == b'\n' {
            self.doubtful.heredocs = 0;
        }
        if byte == b'\n' && !self.scan.unsure_to_end {
            self.line.continues = true;
            self.scan.unsure = false;
            self.scan.next = Next::Operand;
            self.scan.command = false;
            self.line.start = true;
            self.at += 1;
            return;
        }
        match byte {
            b'(' | b'[' | b'{' | b'<' => self.unsure_opener(byte),
            b'#' if self.text.get(self.at + 1) == Some(&b'{') => {
                self.scan.push(Rb::Field);
                self.scan.literals += 1;
                if self.scan.literals > MAX_RUBY_LITERALS {
                    self.scan.marks += 1;
                }
                self.at += 1;
            }
            byte if name_byte(byte) => {
                let end = ruby_name_end(self.text, self.at);
                let word = &self.text[self.at..end];
                self.scan.classed += word.iter().skip(1).filter(|&&b| b >= 0xc0).count();
                if RUBY_BLOCKS.contains(&word) || RUBY_HEADED.contains(&word) {
                    self.scan.push(Rb::Block { head: false });
                }
                self.at = end;
                return;
            }
            _ => {}
        }
        self.at += 1;
    }

    /// An opener, or a `<`, in text the scan is unsure of: it may be the
    /// delimiter of a `%` literal, or start a heredoc.
    fn unsure_opener(&mut self, byte: u8) {
        if byte != b'<' {
            self.scan.push(Rb::Bracket(byte));
        } else if self.text.get(self.at + 1) == Some(&b'<') {
            // A heredoc's word the scanner cannot hold is refused here too.
            match ruby_heredoc(self.text, self.at) {
                Some(Err(())) => self.scan.marks += 1,
                Some(Ok(_)) => {
                    // The heredocs a line starts are open at once.
                    self.doubtful.heredocs += 1;
                    if self.doubtful.heredocs > MAX_HEREDOCS {
                        self.scan.marks += 1;
                    }
                }
                None => {}
            }
        }
        self.doubtful.openers += 1;
        if self.doubtful.openers > MAX_RUBY_NESTING {
            self.scan.marks += 1;
        }
    }
}
