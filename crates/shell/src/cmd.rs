// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Splitting a Windows command prompt line (`cmd.exe`) with
//! tree-sitter-batch.

use std::ops::Range;

use tree_sitter::Node;

use crate::source_text;
use crate::unit::{self, Arg, OpensFrom, Split, Stage};
use crate::Problem;

mod commands;
mod kinds;
mod lines;
mod percent;
mod programs;
mod reading;
mod redirects;
mod set_command;
mod statements;
use statements::Reread;
mod text;

pub(crate) use percent::extensions_off;

use self::lines::{
    after_label, blank_after_join, first_line, holds_more, is_rem, joined_rest, joined_split,
    one_line, touches, DELIMITERS, MORE_THAN_SKIPPED, REM_ENDS,
};
pub(crate) use self::programs::{is_built_in, names_program, place};
use self::programs::{is_drive, span};
use self::text::{
    expand, expand_variables, find_unquoted, uncaret, unescape, unquoted_any, unquoted_operator,
    vbs_read, without_substitutions, Placed, Scan,
};

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    // The grammar ends every statement at a line break.
    let ended = if text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    };
    read(split, &ended, depth);
}

/// Read `text`, a cmd line that ends with a line break, into `split`.
fn read(split: &mut Split, text: &str, depth: usize) {
    let language = tree_sitter_batch::LANGUAGE.into();
    // cmd reads `^"` outside quotes as a quote character that opens no
    // quoted text, and the grammar as a quote that does: `echo ^" & echo
    // x & echo ^"` is three commands to cmd and one `echo` to the grammar.
    // So the grammar is handed the text with each such quote written as a
    // letter, the same length, and the words are read from the text as
    // written, where the program gets its `"`.
    let dynamic = !split.cmd.extensions_off;
    let phase = percent::read(text, &[], dynamic);
    let itself = match (dynamic, phase.extensions) {
        (false, _) => Itself::Undefined,
        (true, false) => Itself::Defined,
        (true, true) => Itself::BothWays,
    };
    let parsed = escaped_quotes_as_letters(text, &phase, true);
    let Some(tree) = unit::parse(split, &parsed, &language, unit::Recovery::Cheap) else {
        return;
    };
    assigned(split, tree.root_node(), text);
    phase_problems(split, &phase);
    let mut walker = Walker {
        source: text,
        depth,
        uncertain: phase.uncertain,
        itself,
        input: false,
        tail: false,
        blocks: 0,
        block_head: None,
        loops: Vec::new(),
        split,
    };
    walker.walk(tree.root_node(), None, 0);
    walker.close_loops();
    walker.read_other_ways(
        tree.root_node(),
        text,
        &phase,
        tree.root_node().has_error(),
        0,
    );
}

/// Say what a first phase read of the text leaves open: a `%…%` whose value
/// is only known when the line runs may bring a quote or an operator in, or
/// start the next pair elsewhere, so the quotes and operators the line reads
/// are not the ones it shows; and a caret and a line break before another
/// line break escape the second, which cmd may read as part of a word.
fn phase_problems(split: &mut Split, phase: &percent::Phase) {
    if phase.uncertain {
        split.problem(Problem::Unknown);
    }
    if phase.escaped_break {
        split.problem(Problem::Unknown);
    }
}

/// `text` with each `"` that a `^` escapes outside double quotes (`phase`,
/// as [`percent::read`] read them) written as `x`: cmd takes that quote
/// for a character and opens no quoted text with it, so the `&`, `|` and
/// redirects after it still split the line. A `^^` is a caret, so the quote
/// after it is a quote. A caret before a line break joins the next line and
/// escapes its first character, so a quote there is a character too, and one
/// before a variable that is nothing escapes the character after it. The
/// line break a caret joins is written as a space, which the grammar reads
/// as a statement that goes on (it ends one at a line break, and a word
/// that ends in the caret before it); the words are read from the text as
/// written, where cmd joins them (see [`touches`]), unless `join` is false,
/// when the line breaks stay. Every byte stays where it was.
fn escaped_quotes_as_letters(text: &str, phase: &percent::Phase, join: bool) -> String {
    let mut changed: Vec<(usize, char)> = phase
        .escaped
        .iter()
        .map(|at| (*at, 'x'))
        .chain(phase.joined.iter().filter(|_| join).map(|at| (*at, ' ')))
        .collect();
    changed.sort_unstable();
    let mut parsed = String::with_capacity(text.len());
    let mut from = 0;
    for (at, letter) in changed {
        parsed.push_str(&text[from..at]);
        parsed.push(letter);
        from = at + 1;
    }
    parsed.push_str(&text[from..]);
    parsed
}

/// `set TEMP=…`: a variable the line sets no longer names its usual place.
fn assigned(split: &mut Split, root: Node<'_>, text: &str) {
    let mut names = Vec::new();
    unit::for_each_node(root, |node| {
        if node.kind() == kinds::VARIABLE_NAME
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == kinds::VARIABLE_ASSIGNMENT)
        {
            names.push(unit::text(&node, text).to_string());
        }
    });
    for name in names {
        split.reassign(&name);
    }
}

/// Whether the variables cmd defines itself (`CD`, `DATE`) are defined, as
/// they are with command extensions on. The line does not say, so a line that
/// reads another way where they are not (see [`Walker::read_other_ways`]) is
/// read both ways, once each, from its top: the texts read again inside it
/// are read as the line is read, and not both ways again each.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Itself {
    /// Defined, and no other reading of the line is made.
    Defined,
    /// Defined, and the line is also read, from its top, with them not.
    BothWays,
    /// Not defined: where the line says so (`/e:off`), or the reading of a
    /// line that is read both ways with them not.
    Undefined,
}

impl Itself {
    /// Whether the variables are defined.
    fn defined(self) -> bool {
        self != Self::Undefined
    }
}

struct Walker<'a> {
    source: &'a str,
    depth: usize,
    /// Whether the text was found to hold a `%…%` whose value may bring a
    /// quote or an operator in, which is already said.
    uncertain: bool,
    /// How the variables cmd defines itself are read in the line this walk
    /// belongs to, and so in every text read again inside it.
    itself: Itself,
    /// Whether the commands being walked have a file redirected onto their
    /// input (`python < x.py`, `(python) < x.py`).
    input: bool,
    /// The `for` loops whose command goes on past where the grammar ends
    /// it, each with the node it ends with (see [`Walker::open_loop`]):
    /// `None` for one that ends with the statement this text was split
    /// from.
    loops: Vec<Option<usize>>,
    /// Whether the text is the rest of a longer statement, split again on
    /// its own (see [`Self::statement`]).
    tail: bool,
    /// How many `( … )` blocks the node being walked is in.
    blocks: usize,
    /// The first statement of the block being walked, when it is in one
    /// block only: the one statement in a block that no line of the block
    /// comes before (see [`Walker::label`]).
    block_head: Option<usize>,
    split: &'a mut Split,
}

impl Walker<'_> {
    /// Run `body` with `count` more branches the line may not take.
    fn with_branches<R>(&mut self, count: usize, body: impl FnOnce(&mut Self) -> R) -> R {
        self.split.depth.branches += count;
        let result = body(self);
        self.split.depth.branches -= count;
        result
    }

    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if level + self.split.depth.tree_base > unit::MAX_TREE_DEPTH {
            self.split.problem(Problem::Opaque);
            return;
        }
        let above = std::mem::replace(&mut self.split.depth.tree_level, level);
        self.walk_kind(node, stage, level);
        self.split.depth.tree_level = above;
    }

    fn walk_kind(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // The right side of an `&&` after a statement runs when it
        // succeeded, whatever a `cd` before it did (see
        // [`Split::statement`]).
        if matches!(
            node.kind(),
            kinds::PIPE_STMT
                | kinds::COND_EXEC
                | kinds::REDIRECT_STMT
                | kinds::VARIABLE_ASSIGNMENT
                | kinds::FOR_STMT
                | kinds::IF_STMT
        ) {
            self.split.statement();
        }
        match node.kind() {
            kinds::CMD | kinds::CALL_STMT => self.command_node(node, stage, level),
            kinds::PIPE_STMT => {
                let pipeline = self.split.pipeline(stage);
                self.pipe_in(node, pipeline, 0, level);
            }
            // The right side of `&&` and `||` may not run, and the right
            // side of `||` runs only when the left failed: a `cd` on the
            // left may not have moved the line.
            kinds::COND_EXEC => self.cond_node(node, stage, level),
            // `cmd < f`, `cmd > f`, `< f cmd`: a file redirected onto the
            // command's input feeds the units it runs.
            kinds::REDIRECT_STMT => self.redirected_node(node, stage, level),
            kinds::REDIRECTION => {
                self.redirect(node);
            }
            kinds::VARIABLE_ASSIGNMENT => {
                self.assignment(node);
                self.children(node, stage, level);
            }
            kinds::COMMENT => {
                self.joined_line(node, level);
                self.comment(node, level);
            }
            kinds::LABEL => {
                self.joined_line(node, level);
                self.label(node);
            }
            kinds::PARENTHESIZED => self.block(node, stage, level),
            // `for %%i in (…) do …`: what it does runs once for each item.
            kinds::FOR_STMT => self.for_node(node, stage, level),
            // What a condition guards may not run.
            kinds::IF_STMT => {
                self.with_branches(1, |walker| walker.children(node, stage, level));
            }
            _ => self.children(node, stage, level),
        }
        while self.loops.last() == Some(&Some(node.id())) {
            self.loops.pop();
            self.end_loop();
        }
    }

    /// A command, or a `call`. An arm of [`Self::walk`], kept out of its frame,
    /// which nests as deep as the tree.
    #[inline(never)]
    fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if node.kind() == kinds::CALL_STMT {
            self.called_set(unit::text(&node, self.source));
        }
        if !self.statement(node, stage, level) {
            self.command(node, stage, level);
            self.children(node, None, level);
        }
    }

    /// Commands joined by `&&` and `||`. An arm of [`Self::walk`], kept out of
    /// its frame, which nests as deep as the tree.
    #[inline(never)]
    fn cond_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let list = self.split.list_start();
        let mut at = 0;
        let mut exit = None;
        for child in node.children(&mut cursor) {
            // When the right side of `||` ends cmd (`cd s || exit`),
            // the rest of the line runs only where the left side
            // took it.
            if child.kind() == kinds::DOUBLE_PIPE {
                if stage.is_none()
                    && child
                        .next_named_sibling()
                        .is_some_and(|right| self.exits(right))
                {
                    exit = Some(self.split.exits_after());
                }
                self.split.list_or(&list);
            }
            if !child.is_named() {
                continue;
            }
            // A `cd` on the right side runs only when the left let
            // it: when it did not, the line may still be where that
            // side began, or where the list did.
            if at > 0 {
                let link = self.split.link_start();
                self.walk(child, stage, level + 1);
                self.split.link_end(&list, link);
                if let Some(exit) = exit.take() {
                    self.split.exited(exit);
                }
            } else {
                self.split.list_head(child.kind() == kinds::COND_EXEC);
                self.walk(child, stage, level + 1);
                self.split.list_head(false);
            }
            at += 1;
        }
        self.split.list_end(list);
    }

    /// A redirected statement. An arm of [`Self::walk`], kept out of its frame,
    /// which nests as deep as the tree.
    #[inline(never)]
    fn redirected_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let mut own: Option<Range<usize>> = None;
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // What the commands read from their input is the file: an
        // interpreter runs it (`python < x.py`).
        let outer = self.input;
        self.input |= children
            .iter()
            .any(|child| child.kind() == kinds::REDIRECTION && self.reads_input(*child));
        for child in children
            .iter()
            .filter(|child| child.kind() != kinds::REDIRECTION)
        {
            let first = self.split.output.units.len();
            self.walk(*child, stage, level + 1);
            let range = first..self.split.output.units.len();
            own = Some(own.map_or(range.clone(), |own| own.start..range.end));
        }
        self.input = outer;
        // The shell opens a redirect before the command runs, so a
        // command that moves the line (`cd sub > f`) is redirected
        // from the folder it starts in.
        let from = own.map_or(OpensFrom::Line, |own| self.split.starts_in(own, true));
        let before = self.split.open_from(from);
        for child in children
            .iter()
            .filter(|child| child.kind() == kinds::REDIRECTION)
        {
            self.redirect(*child);
        }
        self.split.open_from(before);
    }

    /// A `for` loop. An arm of [`Self::walk`], kept out of its frame, which
    /// nests as deep as the tree.
    #[inline(never)]
    fn for_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.depth.repeats += 1;
        self.split.begin_body();
        self.children(node, stage, level);
        self.open_loop(node);
    }

    /// Note that the `for` loop `node` has been read as far as the grammar
    /// takes it. cmd reads the whole rest of the statement after `do` as
    /// its command, past `&`, `&&` and `||` (`for %%i in (1 2) do rd /s /q
    /// build & cd ..` runs the `cd` on each pass), where the grammar ends it
    /// at the first: the loop ends with the list it is the start of, or,
    /// when the text is the rest of a longer statement (see
    /// [`Self::tail`]), with that statement.
    fn open_loop(&mut self, node: Node<'_>) {
        let mut end = None;
        let mut at = node;
        while let Some(parent) = at
            .parent()
            .filter(|parent| matches!(parent.kind(), kinds::COMMAND_SEP | kinds::COND_EXEC))
        {
            end = Some(parent.id());
            at = parent;
        }
        match end {
            Some(end) => self.loops.push(Some(end)),
            None if self.tail && at.end_byte() + 1 >= self.source.len() => {
                self.loops.push(None);
            }
            None => self.end_loop(),
        }
    }

    /// Note that a `for` loop's command has been read to its end.
    fn end_loop(&mut self) {
        self.split.end_body(None);
        self.split.depth.repeats -= 1;
    }

    /// End every loop still open once the line is read.
    fn close_loops(&mut self) {
        while self.loops.pop().is_some() {
            self.end_loop();
        }
    }

    /// The stages of `node`, numbered from `first` in `pipeline`, and the
    /// number after the last. The grammar nests `a | b | c` as
    /// `(a | b) | c`: the inner pipe is part of the same pipeline.
    fn pipe_in(&mut self, node: Node<'_>, pipeline: usize, first: usize, level: usize) -> usize {
        if level + self.split.depth.tree_base > unit::MAX_TREE_DEPTH {
            self.split.problem(Problem::Opaque);
            return first;
        }
        let mut next = first;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == kinds::PIPE_STMT {
                next = self.pipe_in(child, pipeline, next, level + 1);
            } else {
                let stage = Stage {
                    pipeline,
                    index: next,
                };
                self.walk(child, Some(stage), level + 1);
                next += 1;
            }
        }
        next
    }

    fn children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.walk(child, stage, level + 1);
        }
    }

    /// A `( … )` block. An arm of [`Self::walk`], kept out of its frame,
    /// which nests as deep as the tree.
    #[inline(never)]
    fn block(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let outer = self.block_head;
        self.blocks += 1;
        self.block_head = node.named_child(0).map(|head| head.id());
        self.children(node, stage, level);
        self.blocks -= 1;
        self.block_head = outer;
    }

    /// A label, `:name`, or a `::` comment, which the grammar reads to the
    /// end of the line. cmd skips it, but not always in a `( … )` block:
    /// there it runs a line as a command when the line above ended with a
    /// label it skipped (at the end of an `&` chain, in an `if`, `else` or
    /// `for` body, or joined to that line by a `^`), and with it every
    /// command joined to it. Any statement of a block but its first may be
    /// such a line, so one that holds an `&`, `|`, `<` or `>` outside
    /// quotes, a `%` (a variable may hold any of them), or ends in a `^`
    /// that joins the next line to it, cannot be read. Elsewhere a label
    /// judges nothing.
    fn label(&mut self, node: Node<'_>) {
        if self.may_run(node) {
            self.split.problem(Problem::Opaque);
        }
    }

    /// A label or a comment whose text a `^` and a line break join to the
    /// next line (the grammar reads the break as a space, and the text to the
    /// end of the next line): cmd skips it as one line when it joins them,
    /// where it may run the next as a command when it does not, or when the
    /// line is run in a block (see [`Self::label`]). How cmd reads it is not
    /// known, so it is `unknown`, and the text after the break is read as
    /// the command it may be.
    fn joined_line(&mut self, node: Node<'_>, level: usize) {
        self.joined_after(node, unit::text(&node, self.source), level);
    }

    /// [`Self::joined_line`] for `text`, the part of `node` that cmd skips: a
    /// label, a comment, or what follows the name of a `rem` command (its
    /// name may be spelled as a word: `rem.`, `r^em`). The text after the
    /// break is read as cmd's first phase reads it (the quotes a caret
    /// escapes are characters), and as the grammar reads it, with the lines
    /// a caret joins as one.
    fn joined_after(&mut self, node: Node<'_>, text: &str, level: usize) {
        let Some(mut rest) = joined_rest(text) else {
            return;
        };
        self.split.problem(Problem::Unknown);
        // A line that only a label, a comment or a `rem` holds finds nothing
        // when it is read again, and the line after its own caret and line
        // break is read from there: so, in a rest that is one line to cmd
        // (see [`one_line`]), it is passed over, where reading the whole rest
        // would read each line of a chain of them once for each line before
        // it.
        if one_line(rest) {
            let plain = !rest.contains(MORE_THAN_SKIPPED);
            while let Some((line, next)) = joined_split(rest) {
                if !self.skipped(line, plain) || next.is_empty() {
                    break;
                }
                rest = next;
            }
        }
        let rest = format!("{rest}\n");
        let phase = percent::read(&rest, &[], self.itself.defined());
        let reread = Reread {
            text: &rest,
            phase: Some(&phase),
        };
        self.read_again(node, &reread, None, level);
    }

    /// Whether `line`, the text between a line break a caret joins and the
    /// caret that joins the next, is a line cmd skips whole, and that finds
    /// nothing when it is read again as a command: a label, a `::` comment, or
    /// `rem` and a space, a tab or the end, with no quote, `%`, `^`, operator,
    /// parenthesis or `'VBS` marker in it, outside a `( … )` block (where cmd
    /// may run the line after a label, see [`Self::label`]). A `rem.` is a
    /// command to the grammar, which ends it at an operator, so it is one only
    /// where no text after it holds one (`plain`).
    fn skipped(&self, line: &str, plain: bool) -> bool {
        // The caret and the line break join the word the line ends with to
        // the next line's first word, unless it ends with white space.
        if self.blocks > 0
            || !line.ends_with([' ', '\t'])
            || line.contains(MORE_THAN_SKIPPED)
            || line.contains(['^', '\r', '\n'])
        {
            return false;
        }
        let line = line.trim_start_matches([' ', '\t']);
        let label = line.strip_prefix(':').is_some_and(|name| {
            name.starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
        });
        let rem = line.strip_prefix('@').unwrap_or(line);
        let rem = rem
            .get(..3)
            .is_some_and(|head| head.eq_ignore_ascii_case("rem"))
            && match rem.as_bytes().get(3..) {
                Some([] | [b' ' | b'\t', ..]) => true,
                Some([b'.'] | [b'.', b' ' | b'\t', ..]) => plain,
                _ => false,
            };
        label || rem
    }

    /// Whether `node`, a label or a `::` comment, may be a line cmd runs in
    /// a `( … )` block and holds more than a label (see [`Self::label`]).
    fn may_run(&self, node: Node<'_>) -> bool {
        let first = self.blocks == 1 && self.block_head == Some(node.id());
        self.blocks > 0 && !first && holds_more(unit::text(&node, self.source))
    }

    /// A comment the grammar reads. The guard trusts only two kinds, both
    /// of which cmd skips: the `rem` command spelled `rem` or `@rem`, in any
    /// case, then a space, a tab or the end of the line, which skips the rest
    /// of the line, `&` and `|` and all; and `::` at the start of a
    /// statement, a label that never runs (but see [`Self::label`] for one
    /// in a `( … )` block). cmd takes `rem` before other delimiters too; the
    /// guard judges those as text cmd runs. The grammar reads more as a comment running to the end of the line, all
    /// text cmd runs: `<#` and `%#…#%` (a redirect and a variable to cmd),
    /// a `:` that `::` does not start, a `::` after a label in a `( … )`
    /// block (cmd runs the line after a label there as a command), and any
    /// line with `'VBS` after a space or a tab (a marker for files that are
    /// also Visual Basic scripts; to cmd, one more argument). A line with
    /// `'VBS` is read again with a caret before each `'VBS` outside quotes,
    /// which cmd takes off, so the grammar reads the command it is (see
    /// [`vbs_read`]); any other is unreadable. After `goto`'s label the
    /// comment is words `goto` ignores, but cmd still ends the statement at
    /// a `&`, `|` or redirect in them: such words cannot be read.
    fn comment(&mut self, node: Node<'_>, level: usize) {
        let text = unit::text(&node, self.source);
        if node
            .parent()
            .is_some_and(|parent| parent.kind() == kinds::GOTO_STMT)
        {
            if text.contains(['&', '|', '<', '>']) {
                self.split.problem(Problem::Opaque);
            }
            return;
        }
        if is_rem(text) {
            // The grammar ends the comment where cmd's name for the command
            // does not (`rem.x`, `rem/x`, `rem,x`, `@rem=x`): what follows,
            // to the end of the line, is skipped too, with the line a caret
            // and a line break join to it.
            let after = source_text::slice(self.source, node.end_byte()..);
            if after.starts_with(REM_ENDS) {
                self.joined_after(node, first_line(after), level);
            }
            return;
        }
        if text.starts_with("::") && !after_label(node, self.source) {
            self.label(node);
            return;
        }
        match vbs_read(text) {
            Some(again) => {
                let again = format!("{again}\n");
                let phase = percent::read(&again, &[], self.itself.defined());
                let reread = Reread {
                    text: &again,
                    phase: Some(&phase),
                };
                self.read_again(node, &reread, None, level);
            }
            None => self.split.problem(Problem::Opaque),
        }
    }

    /// Whether `node`, the right side of an `||`, ends cmd: `exit` (with
    /// `/b` too, which outside a batch file ends cmd), alone or last in a
    /// `( … )` block, which runs in cmd itself. Not `exit /?`, which only
    /// prints its help, nor any argument with `/?` in it (`exit /b/?`).
    fn exits(&self, node: Node<'_>) -> bool {
        let mut node = node;
        loop {
            let mut cursor = node.walk();
            let children = node.named_children(&mut cursor);
            match node.kind() {
                kinds::EXIT_STMT => return true,
                kinds::CMD => {
                    let mut name = false;
                    let mut help = false;
                    for child in children {
                        match child.kind() {
                            kinds::COMMAND_NAME => {
                                name = unit::text(&child, self.source).eq_ignore_ascii_case("exit");
                            }
                            kinds::ARGUMENT_LIST => {
                                let mut cursor = child.walk();
                                help = child.named_children(&mut cursor).any(|argument| {
                                    unit::text(&argument, self.source).contains("/?")
                                });
                            }
                            _ => {}
                        }
                    }
                    return name && !help;
                }
                kinds::PARENTHESIZED | kinds::COMMAND_SEP => match children.last() {
                    Some(last) => node = last,
                    None => return false,
                },
                _ => return false,
            }
        }
    }
}

/// The pieces of a command's first word and the pieces after it. The
/// grammar ends a command's name where cmd does not
/// (`C:\Windows\System32\cmd.exe` is `C` given `:\Windows…`, `r^d` is `r`
/// given `^d`): the name and the pieces that touch it are the word.
fn parts<'t>(node: Node<'t>, source: &str) -> Option<(Vec<Node<'t>>, Vec<Node<'t>>)> {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    // `call %X%` names its program with a variable: the first piece is
    // the program whatever its kind, so no command goes unread.
    let name = children
        .iter()
        .find(|child| child.kind() == kinds::COMMAND_NAME)
        .or_else(|| {
            children
                .iter()
                .find(|child| child.kind() != kinds::ARGUMENT_LIST)
        })?;
    let pieces: Vec<Node<'_>> = children
        .iter()
        .find(|child| child.kind() == kinds::ARGUMENT_LIST)
        .map(|list| {
            let mut cursor = list.walk();
            list.named_children(&mut cursor).collect()
        })
        .unwrap_or_default();
    let mut word = vec![*name];
    for piece in &pieces {
        if word
            .last()
            .is_some_and(|last| touches(source, last.end_byte(), piece.start_byte()))
        {
            word.push(*piece);
        } else {
            break;
        }
    }
    let after = pieces.get(word.len() - 1..).unwrap_or_default().to_vec();
    Some((word, after))
}

/// One way cmd may read a command's first word.
struct Reading {
    /// The program it names.
    program: Arg,
    /// What is left of the word, the program's first arguments, and where
    /// each is in the source.
    first: Vec<Placed>,
    /// Whether the program is a built-in found before a `.`, `\` or `:` of
    /// the word (`call.bat`, `for.exe`), which cmd may read as the file the
    /// word names instead.
    before_dot: bool,
}

impl Reading {
    fn program(program: Arg) -> Self {
        Self {
            program,
            first: Vec::new(),
            before_dot: false,
        }
    }
}

/// Where the arguments after a command's name are in the source, as one
/// stretch: what is left of the first word, then the `after` pieces.
fn raw_arguments(reading: &Reading, after: &[Node<'_>]) -> Option<Range<usize>> {
    let start = reading
        .first
        .first()
        .map(|(_, range)| range.start)
        .or_else(|| after.first().map(Node::start_byte))?;
    let end = after
        .last()
        .map(Node::end_byte)
        .or_else(|| reading.first.last().map(|(_, range)| range.end))?;
    (start <= end).then_some(start..end)
}

#[cfg(test)]
mod tests {
    use super::{first_line, joined_rest, touches};

    #[test]
    fn the_text_after_the_first_caret_and_line_break_is_what_a_joined_line_holds() {
        assert_eq!(joined_rest(":a ^\nrd x"), Some("rd x"));
        assert_eq!(joined_rest(":a ^\r\nrd x"), Some("rd x"));
        assert_eq!(joined_rest(":a x ^\ny ^\nz"), Some("y ^\nz"));
        // A caret that is escaped does not join the line, a third does.
        assert_eq!(joined_rest(":a ^^\nrd x"), None);
        assert_eq!(joined_rest(":a ^^^\nrd x"), Some("rd x"));
        assert_eq!(joined_rest(":a x\nrd x"), None);
        assert_eq!(joined_rest(":a ^"), None);
    }

    #[test]
    fn a_line_goes_on_past_a_line_break_a_caret_joins() {
        assert_eq!(first_line(".x\nrd y"), ".x");
        assert_eq!(first_line(".x ^\nrd y\nz"), ".x ^\nrd y");
        assert_eq!(first_line(".x ^\r\nrd y\r\nz"), ".x ^\r\nrd y\r");
        assert_eq!(first_line(".x ^^\nrd y"), ".x ^^");
        assert_eq!(first_line(".x ^^^\nrd y"), ".x ^^^\nrd y");
        assert_eq!(first_line(".x ^"), ".x ^");
        assert_eq!(first_line(""), "");
    }

    #[test]
    fn pieces_touch_when_nothing_or_a_caret_and_a_line_break_is_between_them() {
        assert!(touches("rd", 1, 1));
        // `r^<LF>d`: the caret between the pieces.
        assert!(touches("r^\nd", 1, 3));
        assert!(touches("r^\r\nd", 1, 4));
        // The grammar took the caret into the piece before.
        assert!(touches("r^\nd", 2, 3));
        // An escaped caret does not escape the line break; a space or a
        // line break alone does not join.
        assert!(!touches("r^^\nd", 3, 4));
        assert!(!touches("r ^\nd", 1, 4));
        assert!(!touches("r\nd", 1, 2));
        assert!(!touches("r^ d", 1, 3));
    }
}
