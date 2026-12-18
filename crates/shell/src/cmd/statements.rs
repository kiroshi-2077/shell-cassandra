// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The cmd statements the walk reads again: `if`, `for`, `call` and the
//! text they run.

use tree_sitter::Node;

use super::{
    assigned, escaped_quotes_as_letters, find_unquoted, parts, percent, phase_problems, span,
    unescape, Itself, Walker, DELIMITERS,
};
use crate::cmd::kinds;
use crate::source_text;
use crate::unit;
use crate::unit::Stage;

/// A text of cmd to read again: the text as cmd reads it, and how its first
/// phase reads it, when the text is not already as the grammar is handed it.
#[derive(Clone, Copy)]
pub(super) struct Reread<'a> {
    pub(super) text: &'a str,
    pub(super) phase: Option<&'a percent::Phase>,
}

impl Walker<'_> {
    /// The grammar reads an `if` or a `for` only at the start of a line:
    /// after `&&`, `||` or `|` (`ver && if exist q rd /s /q C:\x`) it is a
    /// command named `if` whose condition and body are its arguments. Nor
    /// does it read a `call`, `if` or `for` spelled with carets (`ca^ll`,
    /// `i^f`), which cmd takes off first, or a `call` that a `call` runs
    /// (`call call rd …`, a `call` of the program `call`). cmd reads each as
    /// the statement it is, so the command's text (from the second `call`,
    /// in the last case) is split again on its own, the carets of its first
    /// word taken off, where the grammar reads it as one; a `,`, `;` or `=`
    /// ends that word as a space does (`ca^ll,rd` is `call rd`). Returns
    /// whether it was. An `if` or a `for` with no carets that already starts the text
    /// it was split from is not split again: the grammar would read it the
    /// same way. The text split again counts against the line's budget of
    /// nested text, so a command that holds another such command, and so
    /// on, cannot make the line be read again and again.
    #[inline(never)]
    pub(super) fn statement(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) -> bool {
        let call = node.kind() == kinds::CALL_STMT;
        let Some((word, _)) = parts(node, self.source) else {
            return false;
        };
        let Some(range) = span(&word) else {
            return false;
        };
        // cmd skips the `,`, `;` and `=` before the name and ends it at the
        // first one after, as at a space (see `Self::word`): `ca^ll,,rd` is
        // `call rd`.
        let whole = source_text::slice(self.source, range.clone());
        let raw = whole.trim_start_matches(DELIMITERS);
        let (raw, rest) = match find_unquoted(raw, |c| DELIMITERS.contains(&c)) {
            Some(end) => (&raw[..end], raw[end..].trim_start_matches(DELIMITERS)),
            None => (raw, ""),
        };
        let bare = unescape(raw);
        let is =
            |text: &str, names: &[&str]| names.iter().any(|name| name.eq_ignore_ascii_case(text));
        let spelled = !raw.contains('"')
            && if call {
                is(&bare, &["call"])
            } else {
                raw.contains('^') && is(&bare, &["call", "if", "for"])
            };
        let name = word
            .first()
            .filter(|name| name.kind() == kinds::COMMAND_NAME)
            .map(|name| unit::text(name, self.source))
            .unwrap_or_default();
        let later = !call && node.start_byte() != 0 && is(name, &["if", "for"]);
        if !spelled && !later {
            return false;
        }
        let from = if call { range.start } else { node.start_byte() };
        let text = if spelled {
            let before = source_text::slice(self.source, from..range.start);
            let after = source_text::slice(self.source, range.end..node.end_byte());
            let rest = if rest.is_empty() {
                String::new()
            } else {
                format!(" {rest}")
            };
            format!("{before}{bare}{rest}{after}\n")
        } else {
            let command = source_text::slice(self.source, from..node.end_byte());
            format!("{command}\n")
        };
        let phase = percent::read(&text, &[], self.itself.defined());
        let reread = Reread {
            text: &text,
            phase: Some(&phase),
        };
        self.read_again(node, &reread, stage, level);
        true
    }

    /// Split `text`, the text of `node` as cmd reads it, again on its own,
    /// as the rest of the statement `node` ends. The text split again
    /// counts against the line's budget of nested text.
    /// `phase` is how cmd's first phase reads `text`, when the text is not
    /// already as the grammar is handed it (see [`Self::read_text`]).
    pub(super) fn read_again(
        &mut self,
        node: Node<'_>,
        reread: &Reread<'_>,
        stage: Option<Stage>,
        level: usize,
    ) {
        let text = reread.text;
        if !unit::read_again(self.split, text) {
            return;
        }
        self.read_text(node, reread, stage, level);
    }

    /// Read `text` (the text of `node`, which `phase` read, and the grammar
    /// was handed with the lines a caret joins as one) once more where cmd
    /// may read it another way, so what that finds is still found:
    ///
    /// - the grammar cannot read every place a caret and a line break join
    ///   (`^<LF>rd` at the start of a statement is not a word it knows):
    ///   `error` says it could not, and the text is read with the lines
    ///   apart, as it was read before they were joined;
    /// - a caret before a part of a variable that is nothing escapes the
    ///   character after it only where cmd defines the variable, which command
    ///   extensions off (set in the registry, no line shows it) make not so:
    ///   the text is read as it is then.
    pub(super) fn read_other_ways(
        &mut self,
        node: Node<'_>,
        text: &str,
        phase: &percent::Phase,
        error: bool,
        level: usize,
    ) {
        if error && !phase.joined.is_empty() {
            let apart = escaped_quotes_as_letters(text, phase, false);
            let reread = Reread {
                text: &apart,
                phase: None,
            };
            self.read_again(node, &reread, None, level);
        }
        // The line is read so once, from its top (`level` 0), and each text
        // inside it with it, not again by each text (`BothWays`): else each
        // text read again doubles the readings of those inside it. The
        // reading with the variables not defined (`Undefined`) reads
        // nothing another way, as it has no part of a variable that is
        // nothing.
        if phase.extensions && (level == 0 || self.itself != Itself::BothWays) {
            let off = percent::read(text, &[], false);
            let on = std::mem::replace(&mut self.itself, Itself::Undefined);
            let reread = Reread {
                text,
                phase: Some(&off),
            };
            self.read_again(node, &reread, None, level);
            self.itself = on;
        }
    }

    /// [`Self::read_again`], once the text is let be read. The grammar is
    /// handed the text as `phase` reads it, with the quotes a caret escapes
    /// written as letters, when there is one; the words are read from `text`.
    pub(super) fn read_text(
        &mut self,
        node: Node<'_>,
        reread: &Reread<'_>,
        stage: Option<Stage>,
        level: usize,
    ) {
        let Reread { text, phase, .. } = *reread;
        let language = tree_sitter_batch::LANGUAGE.into();
        let parsed = phase.map(|phase| escaped_quotes_as_letters(text, phase, true));
        let parsed = parsed.as_deref().unwrap_or(text);
        if let Some(tree) = unit::parse(self.split, parsed, &language, unit::Recovery::Cheap) {
            assigned(self.split, tree.root_node(), text);
            if let Some(phase) = phase {
                phase_problems(self.split, phase);
            }
            let mut walker = Walker {
                source: text,
                depth: self.depth,
                uncertain: phase.is_some_and(|phase| phase.uncertain),
                itself: self.itself,
                input: self.input,
                tail: true,
                blocks: self.blocks,
                block_head: None,
                loops: Vec::new(),
                split: self.split,
            };
            walker.walk(tree.root_node(), stage, level + 1);
            if let Some(phase) = phase {
                let error = tree.root_node().has_error();
                walker.read_other_ways(tree.root_node(), text, phase, error, level + 1);
            }
            // A loop whose command goes on to the end of the text goes on
            // with the statement it was split from.
            let open = walker.loops.len();
            for _ in 0..open {
                self.open_loop(node);
            }
        }
    }
}
