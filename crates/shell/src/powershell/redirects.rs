// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Redirects: a redirect to a file, a word that may be one, and the tokens
//! that glue a target to its operator.

use std::ops::Range;

use tree_sitter::Node;

use super::words::unescape;
use super::{is_script_block, Walker};
use crate::powershell::kinds;
use crate::unit::{self, Arg, OpensFrom};
use crate::{Problem, Shell};

/// Where the redirects of one command are opened from (see
/// [`Walker::command_children`]).
pub(super) struct Redirects {
    /// The command's own units.
    pub(super) own: Range<usize>,
    /// The units of the command before this index have been read for a move.
    pub(super) seen: usize,
    /// Whether an argument that came before has moved the line.
    pub(super) moved: bool,
    /// Whether the last word was a redirect operator alone (`1>`), so that
    /// the next argument is the file it writes.
    pub(super) pending: bool,
    /// For `Start-Job`, the script blocks it is given, read after the rest of
    /// the command in the job's own process (see [`Walker::job`]); `None`
    /// for any other command.
    pub(super) job: Option<Vec<usize>>,
    /// Whether the arguments are still read from where the command starts
    /// (see [`Split::enter_start`]): not once one of them has moved the line.
    pub(super) at_start: bool,
    /// Once one of them has, the command's unit that moves the line on from
    /// there when it runs, after the rest are read (see [`Split::step_out`]).
    pub(super) then: Option<usize>,
}

/// What a bare word (a generic token) holds of a redirect. The grammar reads
/// only `>`, `>>`, `2>` to `6>`, `*>` and their doubled forms as operators;
/// a `1>`, a `7>` or a `>` glued to its word (`x>f`) is lexed as part of a
/// word, which PowerShell reads as a redirect.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Bare<'t> {
    /// No `>` in it.
    Plain,
    /// A redirect: `word` is what comes before the operator and stays an
    /// argument (`x` in `x>f`, nothing for `1>f` or `*>f`), `target` the
    /// file glued to it, or empty when the next argument is the file.
    Redirect { word: &'t str, target: &'t str },
    /// A `>` the guard cannot place: in a quote or after an escape, or more
    /// than one in the word (`a>b>c`).
    Unclear,
}

/// Where the first `>` of a word is, read outside its quotes.
enum Arrow {
    /// At this byte, outside every quote.
    At(usize),
    /// Every `>` is text, in a closed quote (`--format="%an <%ae>"`).
    Quoted,
    /// A `>` the guard cannot place: in a quote that is not closed or that
    /// holds `$(` or a backtick, or after an escape.
    Unclear,
}

/// Find the first `>` of a word that is outside its quotes. PowerShell reads
/// one inside a closed `'...'` or `"..."` as text.
fn first_arrow(text: &str) -> Arrow {
    let mut quote: Option<(char, usize)> = None;
    for (index, c) in text.char_indices() {
        match quote {
            Some((open, start)) if c == open => {
                let inside = &text[start..index];
                if open == '"' && (inside.contains("$(") || inside.contains('`')) {
                    return Arrow::Unclear;
                }
                quote = None;
            }
            Some(_) => {}
            None => match c {
                '>' => return Arrow::At(index),
                '\'' | '"' => quote = Some((c, index + 1)),
                '`' => return Arrow::Unclear,
                _ => {}
            },
        }
    }
    if quote.is_some() {
        Arrow::Unclear
    } else {
        Arrow::Quoted
    }
}

/// Read the redirect in the text of a bare word.
pub(super) fn bare_redirect(text: &str) -> Bare<'_> {
    if !text.contains('>') {
        return Bare::Plain;
    }
    let at = match first_arrow(text) {
        Arrow::At(at) => at,
        Arrow::Quoted => return Bare::Plain,
        Arrow::Unclear => return Bare::Unclear,
    };
    let (head, rest) = text.split_at(at);
    let target = rest
        .strip_prefix(">>")
        .or_else(|| rest.strip_prefix('>'))
        .unwrap_or_default();
    if head.contains(['`', '"', '\'', '$']) || target.contains(['>', '`', '"', '\'']) {
        return Bare::Unclear;
    }
    // A stream number or `*` before the operator is part of it.
    let word = if matches!(head, "1" | "2" | "3" | "4" | "5" | "6" | "*") {
        ""
    } else {
        head
    };
    Bare::Redirect { word, target }
}

impl Walker<'_> {
    /// A redirect. An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    pub(super) fn redirection_node(&mut self, node: Node<'_>, level: usize) {
        self.redirect(node);
        self.children(node, None, level);
    }

    /// A word that may be a redirect, which the guard cannot place.
    pub(super) fn unclear_redirect(&mut self) {
        self.split.problem(Problem::Unknown);
    }

    /// One part of a command (see [`Self::command_children`]).
    pub(super) fn command_child(&mut self, child: Node<'_>, level: usize, state: &mut Redirects) {
        let kind = child.kind();
        let text = unit::text(&child, self.source);
        // A parameter after a `1>` (`1> --hard`) may or may not be the file
        // it writes: the guard keeps it an argument and cannot place the
        // redirect.
        if state.pending && kind == kinds::COMMAND_PARAMETER {
            state.pending = false;
            self.unclear_redirect();
        }
        // The file a `1>` is followed by.
        let target = state.pending && !matches!(kind, kinds::COMMAND_ARGUMENT_SEP | kinds::COMMENT);
        let bare = match kind {
            kinds::GENERIC_TOKEN | kinds::COMMAND_PARAMETER if !target => bare_redirect(text),
            // A name or a list that holds a `>` (`echo>f`, `x>a,b`).
            // Also after `&` or `.`, where the name is wrapped in a
            // `command_name_expr`.
            kinds::COMMAND_NAME | kinds::COMMAND_NAME_EXPR if !target && text.contains('>') => {
                Bare::Unclear
            }
            kinds::ARRAY_LITERAL_EXPRESSION if !target => {
                let mut arrow = false;
                unit::for_each_node(child, |inner| {
                    arrow |= inner.kind() == kinds::GENERIC_TOKEN
                        && unit::text(&inner, self.source).contains('>');
                });
                if arrow {
                    Bare::Unclear
                } else {
                    Bare::Plain
                }
            }
            _ => Bare::Plain,
        };
        if bare == Bare::Unclear {
            self.unclear_redirect();
        }
        if kind != kinds::REDIRECTION && !target && !matches!(bare, Bare::Redirect { .. }) {
            // A job's block is read once the rest of the command is.
            if let Some(blocks) = state.job.as_mut().filter(|_| is_script_block(child)) {
                blocks.push(child.id());
                return;
            }
            self.walk(child, None, level);
            self.moved_on(state);
            return;
        }
        // The units of the arguments walked since the last redirect: each
        // is read once, however many redirects there are.
        let len = self.split.output.units.len();
        state.moved |= self.split.moves_in(state.seen..len);
        state.seen = len;
        let from = if let Some(mover) = state.then {
            self.split.opens_moved_on(mover)
        } else if state.moved {
            OpensFrom::Line
        } else {
            self.split.starts_in(state.own.clone(), true)
        };
        let outer = self.split.open_from(from);
        match bare {
            Bare::Redirect { target: "", .. } => state.pending = true,
            Bare::Redirect { target, .. } => {
                let file = self.glued_target(target);
                self.split.write(Shell::PowerShell, file);
            }
            _ if target => {
                state.pending = false;
                let file = self.expr(child);
                self.split.write(Shell::PowerShell, file);
                self.walk(child, None, level);
            }
            _ => self.walk(child, None, level),
        }
        self.split.open_from(outer);
        self.moved_on(state);
    }

    /// Once what the command's parts run has moved the line, the rest is
    /// read from where it went, and the command moves it on from there once
    /// all is read (see [`Split::step_out`]).
    fn moved_on(&mut self, state: &mut Redirects) {
        if state.at_start && self.split.moved_since_start() {
            state.at_start = false;
            state.then = self.split.step_out();
        }
    }

    /// The file glued to a redirect operator (`..\x.txt` in `1>..\x.txt`):
    /// a variable by itself is read as one, and anything else with a `$` in
    /// it is only known when it runs.
    fn glued_target(&self, text: &str) -> Arg {
        if !text.contains('$') {
            Arg::Known(unescape(text))
        } else if text
            .strip_prefix('$')
            .is_some_and(|name| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        {
            self.variable(text)
        } else {
            Arg::Unknown(text.to_string())
        }
    }

    /// A redirect to a file: `>`, `>>`, `2>`, `*>`. A merge (`2>&1`) writes
    /// nothing, and neither does the `<` the grammar reads as one, which
    /// makes the line unreadable (see [`refused_input`]).
    fn redirect(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let writes = children.iter().any(|child| {
            child.kind() == kinds::FILE_REDIRECTION_OPERATOR
                && unit::text(child, self.source) != "<"
        });
        let Some(file) = children
            .iter()
            .find(|child| child.kind() == kinds::REDIRECTED_FILE_NAME)
        else {
            return;
        };
        if !writes {
            return;
        }
        let mut cursor = file.walk();
        let target = file
            .named_children(&mut cursor)
            .find(|child| child.kind() != kinds::COMMAND_ARGUMENT_SEP)
            .map_or_else(
                || Arg::Unknown(unit::text(file, self.source).to_string()),
                |value| self.expr(value),
            );
        self.split.write(Shell::PowerShell, target);
    }
}
