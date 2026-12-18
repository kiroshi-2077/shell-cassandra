// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Reading the argument nodes of a command into the arguments it is given,
//! with the words the shell makes of a brace list and of the words the
//! grammar took for a redirect's files.

use std::ops::Range;

use tree_sitter::Node;

use super::cuts::cut_chain;
use super::lists::Cursor;
use super::words::{
    literal_tilde, literal_user_tilde, only_reads_as_assignment, quoted_time, Alt, WordEnd,
};
use super::{bare_balance, Walker};
use crate::launch;
use crate::posix::kinds;
use crate::source_text;
use crate::unit::{self, Arg};

/// The words zsh reads another way with `extendedglob` on, where they stand
/// in the arguments.
pub(super) struct ZshReading {
    /// Where the word is in the arguments.
    pub(super) at: usize,
    /// What it reads as: one word, or two when it reads as two patterns.
    pub(super) words: Vec<Arg>,
}

/// The arguments of a command as the walk reads them, with what it notes of
/// each on the way.
pub(super) struct Arguments {
    /// The arguments, in the order the line gives them.
    pub(super) args: Vec<Arg>,
    /// The words zsh reads another way with `extendedglob` on.
    pub(super) readings: Vec<ZshReading>,
    /// The brace words among them, spelled out (see [`Walker::spelled`]).
    pub(super) alts: Vec<Alt>,
    /// The arguments that read as an assignment but are not written as one
    /// (`'X'=v`), by where they stand in `args`.
    pub(super) lookalikes: Vec<usize>,
    /// Whether a word has a `(D)` glob qualifier (`rm -rf *git(D)`), which is
    /// for this command's wildcards.
    pub(super) qualified: bool,
    /// Where the last of the brace words spelled out ends.
    alt_until: usize,
}

impl Arguments {
    fn new(capacity: usize, qualified: bool) -> Self {
        Self {
            args: Vec::with_capacity(capacity),
            readings: Vec::new(),
            alts: Vec::new(),
            lookalikes: Vec::new(),
            qualified,
            alt_until: 0,
        }
    }
}

/// The words the grammar took for more files of a redirect after the
/// command (`rm 2>/dev/null -rf ~`), which are its arguments.
pub(super) struct LostWords {
    /// How many arguments the command had before them.
    pub(super) before: usize,
    /// The words the shell makes of a brace list among them, one entry for
    /// each word: `None` for a word that spells nothing out.
    pub(super) alts: Vec<Option<Alt>>,
}

impl Walker<'_> {
    /// The arguments the nodes of a command are. `exec {fd}>out` names a
    /// descriptor, not an argument; `$"text"` and `coproc { {rm,-rf,~}; }`
    /// are words the grammar cuts apart; any other word is read as the
    /// shell reads it.
    pub(super) fn read_arguments(&mut self, nodes: Vec<Node<'_>>) -> Arguments {
        let qualified = nodes.iter().any(|arg| self.qualified(*arg));
        let mut read = Arguments::new(nodes.len(), qualified);
        let mut nodes = Cursor::new(nodes);
        while let Some(arg) = nodes.next() {
            // `exec {fd}>out`: a `{NAME}` stuck to a redirect is where bash
            // puts the descriptor it opens, not an argument.
            if let Some(name) = self.names_descriptor(arg) {
                self.set_by_reading(
                    &Arg::Known(name),
                    Arg::Unknown(unit::text(&arg, self.source).to_string()),
                );
                continue;
            }
            let touching = nodes
                .peek()
                .copied()
                .filter(|next| next.start_byte() == arg.end_byte());
            // `$"text"` is a locale-translated string: its `$` comes apart
            // from the string, and the word is only known when it runs.
            let translated = !arg.is_named() && unit::text(&arg, self.source) == "$";
            // `coproc { {rm,-rf,~}; }`: the grammar reads `{ {` as one word
            // and the rest of the brace list its last `{` opens as the next
            // one. The shell reads a `{` for the first and the list for the
            // rest.
            let opening = arg.kind() == kinds::WORD
                && launch::opens_group(unit::text(&arg, self.source))
                && touching.is_some_and(|next| {
                    crate::path::brace_list(&format!("{{{}", unit::text(&next, self.source)))
                });
            match touching {
                Some(string) if translated => {
                    nodes.next();
                    self.translated_word(arg, string, &mut read);
                }
                Some(next) if opening => {
                    nodes.next();
                    self.opening_group(arg, next, &nodes, &mut read);
                }
                _ => self.plain_word(arg, &mut nodes, &mut read),
            }
        }
        read
    }

    /// `$"text"`: the word is only known when it runs, and a `~` in the
    /// text, which is a locale's translation (the text itself where there is
    /// none), is a plain character there.
    fn translated_word(&mut self, arg: Node<'_>, string: Node<'_>, read: &mut Arguments) {
        let range = arg.start_byte()..string.end_byte();
        let word = source_text::slice(self.source, range);
        if let Arg::Known(inner) = self.arg(string) {
            if inner.starts_with('~') {
                read.readings.push(ZshReading {
                    at: read.args.len(),
                    words: vec![Arg::Known(format!("./{inner}"))],
                });
            }
        }
        let word = Arg::Unknown(word.to_string());
        read.args.push(word);
    }

    /// `coproc { {rm,-rf,~}; }`: the `{` of `arg` is a word of its own, and
    /// `next` is the first word of the list its last `{` opens.
    fn opening_group(
        &mut self,
        arg: Node<'_>,
        next: Node<'_>,
        rest: &Cursor<'_>,
        read: &mut Arguments,
    ) {
        let braces = unit::text(&arg, self.source).matches('{').count();
        let from = read.args.len();
        read.args
            .extend((1..braces).map(|_| Arg::Known("{".to_string())));
        read.args.push(match self.arg(next) {
            Arg::Known(text) => Arg::Known(format!("{{{text}")),
            _ => Arg::Unknown(
                source_text::slice(
                    self.source,
                    arg.end_byte().saturating_sub(1)..next.end_byte(),
                )
                .to_string(),
            ),
        });
        // A list that starts a word with an escape (`{\-c,x}`) is cut so too,
        // after its `{`: it is the one word the line writes.
        if unit::text(&arg, self.source) == "{" && arg.start_byte() >= read.alt_until {
            let WordEnd { end, joined } =
                self.word_end(arg.start_byte(), next.end_byte(), rest.rest());
            let range = arg.start_byte()..end;
            // The nodes joined are not read again one at a time, whether or
            // not the word makes any.
            read.alt_until = read.alt_until.max(end);
            if let Some(made) = self.spelled_words(range, false) {
                read.alts.push(Alt {
                    at: from,
                    count: read.args.len() - from + joined,
                    args: made,
                });
            }
        }
    }

    /// A word that is no special case: read as the shell reads it, with the
    /// nodes the grammar cut off it taken in.
    fn plain_word(&mut self, arg: Node<'_>, nodes: &mut Cursor<'_>, read: &mut Arguments) {
        // A word the grammar cut at a `$` is read whole: the nodes after it
        // that are its rest are no words of their own.
        let chain = cut_chain(arg, self.source);
        // The words the shell makes of a brace list in it are one more way to
        // read the command.
        if arg.start_byte() >= read.alt_until {
            let (end, alt) = self.spelled(arg, nodes.rest(), read.args.len());
            // Where its nodes that were joined end, whether or not it made
            // words: they are not read again one at a time.
            read.alt_until = read.alt_until.max(end);
            read.alts.extend(alt);
        }
        let value = literal_user_tilde(self.arg(arg), arg, self.source);
        let written = unit::text(&arg, self.source);
        if only_reads_as_assignment(&value, written) || quoted_time(&value, written) {
            read.lookalikes.push(read.args.len());
        }
        self.split.note_ruby_pwd_word(&value, written);
        if let Some(reading) = self.zsh_reading(arg) {
            read.readings.push(ZshReading {
                at: read.args.len(),
                words: reading,
            });
        } else if let Some(literal) = literal_tilde(&value, arg, self.source) {
            read.readings.push(ZshReading {
                at: read.args.len(),
                words: vec![literal],
            });
        }
        read.args.push(value);
        for _ in 0..chain.joined {
            nodes.next();
        }
    }

    /// The words the grammar took for more files of a redirect after the
    /// command (`rm 2>/dev/null -rf ~`) are its arguments: add them to
    /// `read`, with the words the shell makes of a brace list in them.
    pub(super) fn add_lost_words(
        &mut self,
        node: Node<'_>,
        program: &Arg,
        read: &mut Arguments,
    ) -> LostWords {
        let before = read.args.len();
        let lost_ranges: Vec<Range<usize>> = self
            .lost
            .as_ref()
            .filter(|lost| lost.command == node.id())
            .map(|lost| lost.ranges.clone())
            .unwrap_or_default();
        // Two nodes of the command with an escaped blank between them are one
        // word the grammar cut apart, where a quote ends before the blank:
        // the guard reads the pieces as two words, and says so.
        if self.cut_apart(node, &lost_ranges) {
            self.split.read_as_two(Some(program.text()));
        }
        let alts = self.lost_alternatives(&lost_ranges, before);
        if let Some(lost) = self.lost.as_ref().filter(|lost| lost.command == node.id()) {
            for (at, (range, word)) in lost.ranges.iter().zip(&lost.words).enumerate() {
                let written = source_text::slice(self.source, range.clone());
                if only_reads_as_assignment(word, written) || quoted_time(word, written) {
                    read.lookalikes.push(before + at);
                }
            }
            read.args.extend(lost.words.iter().cloned());
            read.qualified |= lost.qualified;
        }
        LostWords { before, alts }
    }

    /// The words the shell makes of the brace lists among `ranges`, the
    /// words the grammar took for a redirect's files, with one entry for each
    /// word. The grammar cuts these words as the others: the nodes that
    /// touch, while a `{` is not closed, are one word.
    fn lost_alternatives(&mut self, ranges: &[Range<usize>], before: usize) -> Vec<Option<Alt>> {
        let mut alts: Vec<Option<Alt>> = Vec::new();
        let mut each = 0;
        while let Some(first) = ranges.get(each) {
            let start = first.start;
            let mut end = first.end;
            let mut last = each;
            let mut open = bare_balance(source_text::slice(self.source, start..end));
            while open > 0 {
                let Some(next) = ranges.get(last + 1).filter(|next| next.start == end) else {
                    break;
                };
                open += bare_balance(source_text::slice(self.source, next.start..next.end));
                end = next.end;
                last += 1;
            }
            let at = before + alts.len();
            let range = start..end;
            let args_of = self.spelled_words(range, false);
            alts.push(args_of.map(|args| Alt {
                at,
                count: last + 1 - each,
                args,
            }));
            // The other words of it are in the first's.
            for _ in each..last {
                alts.push(Some(Alt {
                    at,
                    count: 1,
                    args: Vec::new(),
                }));
            }
            each = last + 1;
        }
        alts
    }
}
