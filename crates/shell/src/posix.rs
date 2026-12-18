// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Splitting a POSIX shell line (`sh`, `bash`, `zsh`) with tree-sitter-bash.

use std::ops::Range;

use tree_sitter::Node;

use crate::unit::{self, Arg, Defining, OpensFrom, RepeatBody, Split, Stage};
use crate::Problem;

use self::assignments::{
    assigned_names, bare_word, printf_value, printf_variable, reassigns, CHAINS, STATEMENTS,
};
use self::cuts::dropped_dashes;
use self::join::{join_continuations, Joined};
use self::lists::redirected_list;
use self::redirects::{Lost, Redirected};

mod arguments;
mod assignments;
mod chains;
mod command;
mod compound;
mod cuts;
mod declarations;
mod exports;
mod failing_redirects;
mod fork_bomb;
mod join;
mod kinds;
mod lists;
mod redirected;
mod redirects;
mod scope;
mod values;
mod words;

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    let joined = join_continuations(text);
    read(split, &joined, depth);
}

/// Read `joined`, a line with its backslash-newlines joined, into `split`.
fn read(split: &mut Split, joined: &Joined, depth: usize) {
    let Joined {
        text,
        marks,
        near,
        open,
        ..
    } = joined;
    let (text, near, open) = (text.as_str(), *near, *open);
    // The grammar ends such a here-document at the near line, where the shell
    // does not: what the program reads is not what the guard reads.
    if near {
        split.problem(Problem::Opaque);
    }
    let language = tree_sitter_bash::LANGUAGE.into();
    let Some(tree) = unit::parse(split, text, &language, unit::Recovery::Counted) else {
        return;
    };
    // The grammar may read quotes that never close, and then says so; if it
    // does not, the scan above has misread the text, and what follows its
    // stopping place was not joined.
    if open && !tree.root_node().has_error() {
        split.problem(Problem::Opaque);
    }
    let mut walker = Walker {
        source: text,
        marks,
        depth,
        split,
        redirected: None,
        lost: None,
        last_command: 0..0,
        tail_of: Vec::new(),
        tail: None,
        unstaged: None,
        sets: std::collections::HashMap::new(),
        functions: std::collections::HashSet::new(),
        chained: std::collections::HashMap::new(),
        negations: std::collections::HashMap::new(),
        arithmetic: std::collections::HashMap::new(),
        chain: None,
        contexts: Vec::new(),
        awaiting: false,
        gaps: std::collections::HashMap::new(),
        statement_redirects: None,
        counters: std::cell::OnceCell::new(),
    };
    // One walk of the tree finds the variables the line sets and the values
    // it gives them.
    let assigned = assigned_names(tree.root_node(), text, |node| walker.note_value(node));
    walker.noted();
    walker.split.variables.declares_unread |= assigned.unread;
    for name in assigned.names {
        walker.split.reassign(&name);
    }
    for name in assigned.looped {
        walker.split.loop_variable(&name);
    }
    // A comment right after an escaped blank is the grammar's: to the shell
    // the `#` is inside a word, and what follows it runs.
    if comment_after_escaped_blank(tree.root_node(), text) {
        walker.split.read_as_two(None);
    }
    // A redirect is a redirect only where a `<` or a `>` is.
    if text.contains(['<', '>']) {
        walker.gaps = dropped_dashes(tree.root_node(), text);
    }
    walker.walk(tree.root_node(), None, 0);
    // `repeat 3` with no statement after it: zsh refuses the line.
    if walker.awaiting {
        walker.split.problem(Problem::Opaque);
    }
    walker.fork_bombs(tree.root_node());
    walker.split.definitions.last_read = walker.last_command.clone();
}

/// What stands for an expansion in a template: a variable the guard cannot
/// name, so a script read from the template finds a value known only when it
/// runs where the expansion was.
pub(crate) const OPAQUE: &str = "$__v";

/// What stands for a program's input when it is a process substitution
/// that downloads (`python3 < <(curl -s https://x)`): an interpreter that
/// reads it as code runs what it downloads.
pub(crate) const DOWNLOADED_INPUT: &str = "<downloaded input>";

struct Walker<'a> {
    source: &'a str,
    /// Where `source` had a `(D)` glob qualifier taken out (see
    /// [`join_continuations`]).
    marks: &'a [usize],
    depth: usize,
    split: &'a mut Split,
    /// The redirects of the statement being walked, for its body command.
    redirected: Option<Redirected>,
    /// The words the grammar took for more files of the redirects of the
    /// statement being walked, for the command they are arguments of.
    lost: Option<Lost>,
    /// The units of the command walked last (not what its arguments run):
    /// read right after a statement's body, it is the body's last command.
    last_command: Range<usize>,
    /// The lists a redirect on a statement is opened before the last command
    /// of (the node ids of the lists along the last command of its body):
    /// the walk notes where the line is just before that last command.
    tail_of: Vec<usize>,
    /// Where the line is, and how many `cd`s were read, just before the last
    /// command of the list in `tail_of` that was walked last.
    tail: Option<Tail>,
    /// The list the grammar holds as the first stage of a pipeline when a
    /// redirect is on its last command (`a && b 2>&1 | c` is `(a && b 2>&1)
    /// | c`; the shell reads `a && (b 2>&1 | c)`), by its node id, with the
    /// stage the pipeline itself is in: only its last command is in the
    /// pipeline, and the ones before it run where the pipeline does.
    unstaged: Option<(usize, Option<Stage>)>,
    /// The values each node of the tree gives variables, by node id, for the
    /// walk to read where the node runs (see [`values`]).
    sets: std::collections::HashMap<usize, Vec<(String, crate::values::Value)>>,
    /// The functions the line defines, as the tree is read before the walk.
    functions: std::collections::HashSet<String>,
    /// The assignments in `(( ))` of each chain read whole, by node id, with
    /// whether the chain gives `GLOBIGNORE` a value (see
    /// [`Walker::assigns_in_chain`]).
    chained: std::collections::HashMap<usize, bool>,
    /// Whether each list read down the left side of a chain holds a negated
    /// command, by node id (see [`Walker::negates`]).
    negations: std::collections::HashMap<usize, bool>,
    /// Whether each expression passed on the way up from an operand is in
    /// arithmetic, by node id (see [`Walker::in_arithmetic`]).
    arithmetic: std::collections::HashMap<usize, bool>,
    /// The chain of `&&`, `||` and `|` being walked, by the node id of its
    /// outermost list, pipeline, negation or redirected statement: where a
    /// short zsh `repeat` in it ends (see [`unit::Split::end_repeats`]).
    chain: Option<usize>,
    /// The chains a node that holds statements of its own (a group, a
    /// loop, a substitution, a word) set aside while the walk reads it, by
    /// that node's id: what it holds is in no chain of the line's.
    contexts: Vec<(usize, Option<usize>)>,
    /// Whether a zsh `repeat N` with nothing after its count was read last:
    /// the next statement is its body (see [`Walker::repeat_body`]).
    awaiting: bool,
    /// The lone `-` words the grammar dropped before each redirect, by node
    /// id, and `None` for the one with other text in front of it (see
    /// [`dropped_dashes`]): found once, before the walk.
    gaps: std::collections::HashMap<usize, Option<Vec<Range<usize>>>>,
    /// The body of the redirected statement last entered, by node id, and the
    /// ranges of its redirects.
    statement_redirects: Option<(usize, Vec<Range<usize>>)>,
    /// Which of the counters (`$RANDOM` and the like) the line names only
    /// where it reads them, worked out once, when the first is asked about
    /// (see [`Walker::only_read`]).
    counters: std::cell::OnceCell<[bool; values::COUNTERS.len()]>,
}

/// The state just before the last command of a list: a redirect on a list
/// that ends in a group, a loop, a branch or a subshell is opened by the
/// shell after the commands before it ran, so from where they left the line.
struct Tail {
    here: OpensFrom,
    /// Where the line is then, for a last command that does not move it.
    now: OpensFrom,
    moved: usize,
    moves: usize,
    first: usize,
}

/// Whether a comment of the tree of `text` starts right after `\` and a blank
/// (a space, tab, vertical tab or form feed) whose backslash is not itself
/// escaped, which never ends a word of the shell: the grammar takes it for
/// whitespace, and the `#` for a comment, wherever the word is. One pass over
/// the nodes, whatever they are.
fn comment_after_escaped_blank(root: Node<'_>, text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if node.kind() == kinds::COMMENT {
            let at = node.start_byte();
            if at >= 2 && matches!(bytes[at - 1], b' ' | b'\t' | 0x0b | 0x0c) {
                // The run of backslashes before the blank is odd.
                let run = bytes[..at - 1]
                    .iter()
                    .rev()
                    .take_while(|&&byte| byte == b'\\')
                    .count();
                if run % 2 == 1 {
                    return true;
                }
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return false;
            }
        }
    }
}

/// How many bare `{` of `text` are not closed by a bare `}` (negative: more
/// `}` than `{`), the quotes and escapes read as the shell reads them.
fn bare_balance(text: &str) -> i64 {
    if !text.contains(['{', '}']) {
        return 0;
    }
    let mut depth = 0_i64;
    let mut quote: Option<u8> = None;
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        match (quote, byte) {
            (Some(shut), byte) if byte == shut => quote = None,
            (Some(b'"'), b'\\') => {
                bytes.next();
            }
            (Some(_), _) => {}
            (None, b'\'' | b'"') => quote = Some(byte),
            (None, b'\\') => {
                bytes.next();
            }
            (None, b'{') => depth += 1,
            (None, b'}') => depth -= 1,
            (None, _) => {}
        }
    }
    depth
}

/// Whether what is between two nodes of a command, which the grammar leaves
/// out, holds an escaped blank (`\` and a space, tab, vertical tab or form
/// feed): it drops one from the middle of a word, so that the one word the line
/// writes is two nodes. A line continuation (`\` and a newline) is no blank.
fn gap_has_escaped_blank(gap: &str) -> bool {
    gap.as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'\\' && matches!(pair[1], b' ' | b'\t' | 0x0b | 0x0c))
}

impl Walker<'_> {
    /// Whether `node` is, or ends with, a word that had a `(D)` glob
    /// qualifier: its wildcards can match a leading dot.
    fn qualified(&self, node: Node<'_>) -> bool {
        self.marks
            .iter()
            .any(|mark| (node.start_byte()..=node.end_byte()).contains(mark))
    }

    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.walk_in(node, stage, level, false);
    }

    /// Walk `node`; `background` says it is followed by `&`, so it runs in a
    /// subshell and a change it makes is not certain to reach the rest of the
    /// line.
    fn walk_in(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize, background: bool) {
        if !self.enter(node, level, background) {
            return;
        }
        // A command followed by `&` runs in a subshell of its own: a `cd`
        // in it does not move the line, and neither does a change it makes
        // to the hidden-name state. Put both back after it, as a `( … )`
        // does.
        let apart = background.then(|| self.save_apart());
        if node.kind() == kinds::REDIRECTED_STATEMENT {
            self.statement_redirects = node
                .child_by_field_name("body")
                .map(|body| (body.id(), Self::redirect_ranges(node)));
        }
        if matches!(
            node.kind(),
            kinds::REDIRECTED_STATEMENT
                | kinds::VARIABLE_ASSIGNMENT
                | kinds::ARRAY
                | kinds::UNSET_COMMAND
                | kinds::CASE_ITEM
                | kinds::TEST_COMMAND
                | kinds::EXPANSION
        ) && self.cut_named(node)
        {
            self.split.read_as_two(Some(node.kind()));
        }
        let above = std::mem::replace(&mut self.split.depth.tree_level, level);
        self.node(node, stage, level);
        self.split.depth.tree_level = above;
        self.leave(node, background);
        if let Some(apart) = apart {
            self.restore_apart(apart);
        }
    }

    /// Before the walk reads `node`, at `level`: `false` when it is not to
    /// read it, being too deep, or read here whole. Kept out of `node`, which
    /// the walk recurses through, and whose frame is the deepest nesting's.
    #[inline(never)]
    fn enter(&mut self, node: Node<'_>, level: usize, background: bool) -> bool {
        if level + self.split.depth.tree_base > unit::MAX_TREE_DEPTH {
            self.split.problem(Problem::Opaque);
            return false;
        }
        if self.reads_again(node) {
            return false;
        }
        self.split.depth.branches += usize::from(background);
        if STATEMENTS.contains(&node.kind()) {
            self.split.statement();
            if std::mem::take(&mut self.awaiting) {
                self.repeat_body(node);
            }
        }
        if CHAINS.contains(&node.kind()) {
            self.chain.get_or_insert(node.id());
        } else if node.kind() != kinds::COMMAND && self.chain.is_some() {
            self.contexts.push((node.id(), self.chain.take()));
        }
        true
    }

    /// Begin the body of a zsh `repeat N` that stood alone at `node`, the
    /// statement after it, which zsh reads past the separators (`repeat 3;
    /// do …; done`, `repeat 3` and a group or a command on the next line):
    /// a group that starts it is the body, a `do` that starts it opens the
    /// list up to a `done`, and anything else is the body whole, as zsh's
    /// `repeat N` and a sublist.
    fn repeat_body(&mut self, node: Node<'_>) {
        let mut first = node;
        while CHAINS.contains(&first.kind()) {
            let Some(child) = first
                .child_by_field_name("body")
                .or_else(|| first.named_child(0))
            else {
                break;
            };
            first = child;
        }
        if first.kind() == kinds::COMPOUND_STATEMENT {
            let at = self.split.begin_repeat(RepeatBody::Group);
            self.split.repeat_until(at, Some(first.id()));
        } else if first.kind() == kinds::COMMAND
            && first
                .child_by_field_name("name")
                .is_some_and(|name| bare_word(name, self.source, "do"))
        {
            let at = self.split.begin_repeat(RepeatBody::Do);
            self.split.repeat_until(at, None);
            self.split.zsh_repeat.do_next = true;
        } else {
            let at = self.split.begin_repeat(RepeatBody::Short);
            self.split.repeat_until(at, Some(node.id()));
        }
    }

    /// After the walk read `node`, which [`Walker::enter`] let it read.
    #[inline(never)]
    fn leave(&mut self, node: Node<'_>, background: bool) {
        if self.contexts.last().is_some_and(|(id, _)| *id == node.id()) {
            if let Some((_, chain)) = self.contexts.pop() {
                self.chain = chain;
            }
        } else if self.chain == Some(node.id()) {
            self.chain = None;
        }
        self.split.left(node.id(), self.chain);
        // `! cd s && rm -rf ../x` runs `rm` when the `cd` failed.
        if node.kind() == kinds::NEGATED_COMMAND {
            self.split.statement();
        }
        self.split.depth.branches -= usize::from(background);
    }

    fn node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        match node.kind() {
            // The assignments in front of a command are that command's, which
            // `command` reads; what they hold is still walked.
            kinds::COMMAND => self.command_node(node, stage, level),
            // `cmd < f`, `cmd > f`, `cmd <<EOF`.
            // The redirects of a command are for its input too: a
            // here-document it reads its code from.
            kinds::REDIRECTED_STATEMENT => self.statement(node, stage, level),
            // `GLOBIGNORE=x` on a line of its own, or after `export`: the
            // shell has it from here on.
            kinds::VARIABLE_ASSIGNMENT => {
                self.split.note_assigned(true);
                self.assignment(node);
                self.children(node, None, level);
            }
            // The right side of `&&` and `||` may not run.
            kinds::LIST => self.list(node, stage, level),
            // `unset GLOBIGNORE` turns bash's option off as `shopt -u` does;
            // `unset -f GLOBIGNORE` removes a function, not the variable.
            kinds::UNSET_COMMAND => self.unset_node(node, stage, level),
            // `export "GLOBIGNORE=x"`, `declare 'GLOBIGNORE=x'`: a quoted
            // assignment is a string, not an assignment node.
            kinds::DECLARATION_COMMAND => self.declaration_node(node, stage, level),
            // `(( GLOBIGNORE=1 ))`
            kinds::BINARY_EXPRESSION => self.binary_node(node, stage, level),
            // `: ${GLOBIGNORE:=x}`: the expansion sets it.
            kinds::EXPANSION => self.expansion_node(node, stage, level),
            // `(( GLOBIGNORE++ ))`, `(( --GLOBIGNORE ))`: an empty variable
            // becomes 1 or -1.
            kinds::POSTFIX_EXPRESSION | kinds::UNARY_EXPRESSION => {
                self.counted_node(node, stage, level);
            }
            // What may not run, may run more than once, or runs when the
            // line calls it. A function body or a loop may run after the
            // line has turned the option on, which the walk's end settles.
            kinds::IF_STATEMENT
            | kinds::CASE_STATEMENT
            | kinds::WHILE_STATEMENT
            | kinds::FOR_STATEMENT
            | kinds::C_STYLE_FOR_STATEMENT
            | kinds::FUNCTION_DEFINITION => self.compound_node(node, stage, level),
            kinds::PIPELINE => {
                let pipeline = self.split.pipeline(stage);
                self.pipeline_in(node, pipeline, 0, level);
            }
            kinds::FILE_REDIRECT => {
                self.lost_unread(node);
                self.redirect(node);
                self.children(node, None, level);
            }
            kinds::HERESTRING_REDIRECT => {
                self.lost_unread(node);
                self.children(node, stage, level);
            }
            // The grammar reads `$(…)` in a here-document's body but not a
            // backtick substitution, which the shell runs when the delimiter
            // is not quoted: `heredoc_backticks` reads those as code.
            kinds::HEREDOC_REDIRECT => self.walk_heredoc(node, stage, level, None),
            // `[[ 'a[$(cmd)]' -eq 0 ]]`: the shell evaluates an arithmetic
            // operand, subscript and all, so a quoted `$(…)` runs.
            kinds::TEST_COMMAND => self.test_node(node, stage, level),
            // A subshell's `cd` does not move the rest of the line.
            kinds::SUBSHELL | kinds::COMMAND_SUBSTITUTION | kinds::PROCESS_SUBSTITUTION => {
                self.apart_node(node, stage, level);
            }
            _ => self.children(node, stage, level),
        }
    }

    /// A redirected statement, with its redirects and the words they took
    /// at hand for its body (kept out of `node`, which the walk recurses
    /// through).
    fn statement(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let outer = self.redirected.take();
        let outer_lost = self.lost.take();
        self.redirected = self.redirects(node);
        self.lost = self.lost_words(node);
        // When a redirect may fail the shell does not run the body, so what
        // it gives a variable is not surely what the variable holds.
        let fails = self.redirects_may_fail(node);
        self.with_failing(usize::from(fails), |walker| {
            walker.redirected(node, stage, level);
        });
        self.redirected = outer;
        self.lost = outer_lost;
    }

    /// Note a function definition before its body is read: its name, where
    /// the line is, and how many `cd`s were read (kept out of `node`, which
    /// the walk recurses through).
    fn function_start(&mut self, node: Node<'_>) -> Option<Box<Defining>> {
        let name = node
            .child_by_field_name("name")
            .filter(|_| node.kind() == kinds::FUNCTION_DEFINITION)?;
        let name = unit::text(&name, self.source);
        self.split.define_function(name);
        let opens = node
            .child_by_field_name("redirect")
            .is_some_and(|redirect| self.opens_by_folder(redirect));
        Some(Box::new(self.split.defining(name, opens)))
    }

    /// A call to a function whose body moves the line, or whose definition
    /// is redirected, opens its redirects from the folder the call is made
    /// in, which the walk works out from where the definition began.
    fn function_end(&mut self, start: Option<Box<Defining>>) {
        if let Some(start) = start {
            self.split.defined(*start);
        }
    }

    /// The parts of a function definition: the redirect on it is opened at
    /// each call, from the folder the call is made in, which the walk takes
    /// to be the one the line is in where it is defined (`from`).
    fn function_children(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: &OpensFrom,
    ) {
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if !child.is_named() {
                continue;
            }
            if matches!(child.kind(), kinds::FILE_REDIRECT | kinds::HEREDOC_REDIRECT) {
                self.split.definition_redirects();
            }
            match child.kind() {
                kinds::FILE_REDIRECT => self.walk_redirect_from(*child, stage, level, from.clone()),
                kinds::HEREDOC_REDIRECT => {
                    self.walk_heredoc(*child, stage, level, Some(from.clone()));
                }
                _ => {
                    let background = all
                        .get(at + 1)
                        .is_some_and(|next| next.kind() == kinds::AMPERSAND);
                    self.walk_in(*child, stage, level + 1, background);
                }
            }
        }
    }

    /// The stages of `node`, numbered from `first` in `pipeline`, and the
    /// number after the last. A child that is itself a pipeline (the grammar
    /// nests the rest of a pipeline that follows a here-document) is part of
    /// the same pipeline, its stages numbered on from the ones before it.
    fn pipeline_in(
        &mut self,
        node: Node<'_>,
        pipeline: usize,
        first: usize,
        level: usize,
    ) -> usize {
        if level + self.split.depth.tree_base > unit::MAX_TREE_DEPTH {
            self.split.problem(Problem::Opaque);
            return first;
        }
        let mut next = first;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == kinds::PIPELINE {
                next = self.pipeline_in(child, pipeline, next, level + 1);
            } else {
                let stage = Stage {
                    pipeline,
                    index: next,
                };
                // `a && b 2>&1 | c`: only `b` is in the pipeline.
                if next == 0 {
                    if let Some(list) = redirected_list(child) {
                        let outer = self.split.output.pipeline_parents.get(&pipeline).copied();
                        self.unstaged = Some((list.id(), outer));
                    }
                }
                // A stage runs in a subshell of its own.
                self.split.depth.subshell += 1;
                self.walk(child, Some(stage), level + 1);
                self.split.depth.subshell -= 1;
                self.unstaged = None;
                next += 1;
            }
        }
        next
    }

    /// A `for` over words written out (no expansion in the list), whose body
    /// does not set the variable and defines no function: `effect` and the
    /// rule about reading a key read each body unit and each `<` redirect in
    /// it with every word in place of the variable.
    fn bind_loop(&mut self, node: Node<'_>, start: (usize, usize)) {
        let (Some(variable), Some(body)) = (
            node.child_by_field_name("variable"),
            node.child_by_field_name("body"),
        ) else {
            return;
        };
        let mut cursor = node.walk();
        let words: Vec<Arg> = node
            .children_by_field_name("value", &mut cursor)
            .map(|word| self.arg(word))
            .collect();
        if words.is_empty() || words.iter().any(|word| word.known().is_none()) {
            return;
        }
        let name = unit::text(&variable, self.source);
        if reassigns(body, name, self.source) {
            return;
        }
        let words = words
            .iter()
            .filter_map(Arg::known)
            .map(str::to_string)
            .collect();
        self.split.bind(name, words, start);
    }

    fn children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if child.is_named() {
                let background = all
                    .get(at + 1)
                    .is_some_and(|next| next.kind() == kinds::AMPERSAND);
                self.walk_in(*child, stage, level + 1, background);
            }
        }
    }
}

/// The switch a word `//name` (no other separator) is to a Windows program
/// that Git Bash or MSYS2 starts: `/name`. `None` for any other word, a
/// share (`//server/share`) among them.
pub(crate) fn msys_switch(text: &str) -> Option<String> {
    let name = text.strip_prefix("//")?;
    if name.contains(['/', '\\']) {
        return None;
    }
    let switch = name.split(':').next().unwrap_or(name);
    (!switch.is_empty()
        && switch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '?' | '-' | '+')))
    .then(|| format!("/{name}"))
}

/// The path a word `//C:/x` or `//./C:/x` is, on a Windows machine: Git Bash
/// and MSYS2 open and hand it on as the drive's `C:/x`. `None` for any other
/// word.
fn msys_drive(text: &str) -> Option<String> {
    let path = text
        .strip_prefix("//")
        .or_else(|| text.strip_prefix("\\\\"))?;
    let path = path
        .strip_prefix("./")
        .or_else(|| path.strip_prefix(".\\"))
        .unwrap_or(path);
    let mut chars = path.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':') && path[2..].starts_with(['/', '\\']))
        .then(|| format!("{letter}:{}", &path[2..]))
}

#[cfg(test)]
mod tests {
    use super::msys_switch;

    #[test]
    fn a_word_is_a_switch_only_when_a_name_follows_the_slashes() {
        assert_eq!(msys_switch("//F").as_deref(), Some("/F"));
        assert_eq!(msys_switch("//out:name").as_deref(), Some("/out:name"));
        // A share, and a drive path, are paths.
        assert_eq!(msys_switch("//server/share"), None);
        assert_eq!(msys_switch("//C:/Users/me"), None);
        assert_eq!(msys_switch("//C:\\Users\\me"), None);
        assert_eq!(msys_switch("/F"), None);
        assert_eq!(msys_switch("//"), None);
    }

    #[test]
    fn a_word_with_a_drive_after_the_slashes_is_the_drive_path() {
        use super::msys_drive;
        assert_eq!(msys_drive("//C:/Users/me").as_deref(), Some("C:/Users/me"));
        assert_eq!(
            msys_drive("//./C:/Users/me").as_deref(),
            Some("C:/Users/me")
        );
        assert_eq!(msys_drive("//./C:"), None);
        assert_eq!(
            msys_drive("\\\\.\\C:\\Users\\me").as_deref(),
            Some("C:\\Users\\me")
        );
        assert_eq!(msys_drive("//?/C:/x"), None);
        assert_eq!(msys_drive("//d:\\x").as_deref(), Some("d:\\x"));
        assert_eq!(msys_drive("//C:"), None);
        assert_eq!(msys_drive("//server/share"), None);
        assert_eq!(msys_drive("//1:/x"), None);
        assert_eq!(msys_drive("/C:/x"), None);
    }
}
