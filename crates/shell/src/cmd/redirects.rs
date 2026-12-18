// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The redirects and assignments of a cmd command.

use tree_sitter::Node;

use super::{unquoted_any, Scan, Walker};
use crate::cmd::kinds;
use crate::unit::Arg;
use crate::{path, unit, Problem, Shell};

impl Walker<'_> {
    /// Whether the redirects of `node` hand the command an input: a file
    /// (`<`, `0<`) or another handle (`0<&3`, `<&3`, `0>&3`), whose content
    /// the line does not show. The null device holds nothing to read
    /// (`python < NUL`), and handle 0 made a copy of itself (`0<&0`) is the
    /// input the command had, so neither is one. Every redirect counts, not
    /// only the first: `python < NUL < x.py` reads `x.py`.
    pub(super) fn reads_input(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let mut reads = false;
        let mut input = false;
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                kinds::REDIRECT_OP => {
                    reads = unit::text(&child, self.source)
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .starts_with('<');
                }
                kinds::REDIRECT_TARGET if reads => {
                    let target = self.quoted_value(child);
                    input |= !target
                        .known()
                        .is_some_and(|target| path::null_device(target, Shell::Cmd));
                    reads = false;
                }
                kinds::FD_REDIRECT => input |= self.duplicates_input(child),
                _ => {}
            }
        }
        input
    }

    /// Whether the handle duplication `node` (`N<&M`, `N>&M`) makes the
    /// input, handle 0, a copy of another handle. cmd reads both operators
    /// as a copy of handle `M` into handle `N`; `N` is 0 for `<&` and 1 for
    /// `>&` when it is not written. `M` may be a variable (`0<&%h%`), read
    /// as cmd expands it; one only known when it runs may be any handle.
    pub(super) fn duplicates_input(&self, node: Node<'_>) -> bool {
        let text = unit::text(&node, self.source);
        let Some((handle, rest)) = text.split_once('&') else {
            return true;
        };
        let into = match handle.strip_suffix(['<', '>']) {
            Some("") if handle.ends_with('<') => "0",
            Some("") => "1",
            Some(digit) => digit,
            None => return true,
        };
        if into != "0" {
            return false;
        }
        let mut cursor = node.walk();
        let source = match node
            .named_children(&mut cursor)
            .find(|child| child.kind() == kinds::VARIABLE_REFERENCE)
        {
            Some(variable) => self.value(&[variable]),
            None => Arg::Known(rest.to_string()),
        };
        source.known().is_none_or(|source| source.trim() != "0")
    }

    /// Record file reads and writes, excluding descriptor duplication.
    pub(super) fn redirect(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let mut operator = None;
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                kinds::REDIRECT_OP => operator = Some(unit::text(&child, self.source)),
                kinds::REDIRECT_TARGET => {
                    let target_text = unit::text(&child, self.source);
                    let duplicates = operator.is_some_and(|op| op.ends_with('&'));
                    let writes = operator.is_some_and(|op| op.contains('>') && !duplicates);
                    if writes && !target_text.starts_with('&') {
                        // A quoted target (`> "a b.txt"`) is one word, with its
                        // quotes taken off before cmd opens it, as for `<`.
                        let file = self.quoted_value(child);
                        self.split.write(Shell::Cmd, file);
                    }
                    // `<` and `0<`.
                    if operator.is_some_and(|op| {
                        op.trim_start_matches(|c: char| c.is_ascii_digit()) == "<"
                    }) {
                        let file = self.quoted_value(child);
                        self.split.read(Shell::Cmd, file);
                    }
                }
                _ => {}
            }
        }
    }

    /// The grammar reads `set X=1 && del y` as one assignment whose value
    /// is everything after `=`; cmd ends the value at an unquoted `&` or
    /// `|`, and at a redirect, which it makes: `set x=1 > f` creates `f`.
    /// What follows is split again, so nothing hides in a value.
    pub(super) fn assignment(&mut self, node: Node<'_>) {
        let text = unit::text(&node, self.source);
        let scan = unquoted_any(text, &['&', '|', '<', '>']);
        // A `set` before a `|` is a stage of a pipeline, which runs in a cmd
        // of its own: what it sets is not the line's.
        let piped = matches!(
            scan,
            Scan::Found(at) | Scan::Opaque(Some(at))
                if text[at..].starts_with('|') && !text[at..].starts_with("||")
        );
        self.split.depth.subshell += usize::from(piped);
        self.tf_cli_args(node);
        self.split.depth.subshell -= usize::from(piped);
        let at = match scan {
            Scan::Found(at) => Some(at),
            Scan::Missing => None,
            // The value holds a `%…%` that may change the quotes and the
            // operators after it: the line is unknown, and what follows the
            // first operator outside them is read as written.
            Scan::Opaque(at) => {
                if !self.uncertain {
                    self.split.problem(Problem::Unknown);
                }
                at
            }
        };
        if let Some(at) = at {
            if text[at..].starts_with(['<', '>']) {
                // The redirect, judged as `echo` given it is.
                unit::script(
                    self.split,
                    &format!("echo {}", &text[at..]),
                    Shell::Cmd,
                    self.depth + 1,
                );
                return;
            }
            let rest = text[at..].trim_start_matches(['&', '|', ' ', '\t']);
            if !rest.is_empty() {
                // `&` and `&&` run what follows in this cmd, after the `set`
                // (which always succeeds), as the grammar's own statements
                // do for the quoted form; `||` only when it failed, and a
                // pipe's stages are cmds of their own.
                let or = text[at..].starts_with("||");
                let piped = !or && text[at..].starts_with('|');
                self.split.depth.branches += usize::from(or);
                unit::script_in(self.split, rest, Shell::Cmd, self.depth + 1, !piped);
                self.split.depth.branches -= usize::from(or);
            }
        }
    }
}
