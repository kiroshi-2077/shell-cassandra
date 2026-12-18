// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Perl calls that open a file or run a program.

use tree_sitter::Node;

use crate::analysis::{path, read_path, shorten, Parts};
use crate::lang::scripting::ScriptReader;
use crate::parse::Arg;
use crate::Act;

use super::shape::Shape;
use super::Reader;

impl Reader<'_, '_> {
    /// What an `open` does, by its mode.
    pub(super) fn open(&mut self, call: &Shape<'_>) {
        let args = call.args.as_slice();
        match args.len() {
            // `open(FH)` opens the file a variable of the same name holds.
            0 | 1 => self.unread(call.node),
            2 => self.open_two(call, args[1]),
            _ => self.open_three(call, args),
        }
    }

    /// The three-argument `open(FH, MODE, PATH, …)`.
    pub(super) fn open_three(&mut self, call: &Shape<'_>, args: &[Node<'_>]) {
        let mode = self.parts(args[1], 1).value();
        // Layers after the mode (`<:encoding(UTF-8)`) are dropped.
        let base = mode.as_deref().map(|mode| {
            mode.split(':')
                .next()
                .unwrap_or_default()
                .trim()
                .to_string()
        });
        let target = args[2];
        // A reference to a name is an in-memory file.
        let memory = target.kind() == "refgen_expression";
        match base.as_deref() {
            Some("<") => {
                if !memory {
                    let source = self.read_arg(target);
                    self.act(Act::Read(source));
                }
            }
            Some(">" | ">>" | "+<" | "+>" | "+>>") => {
                if !memory {
                    let written = self.arg(target);
                    self.act(Act::Write(written));
                }
            }
            Some("-|" | "|-") => {
                let words: Vec<Node<'_>> = args[2..].to_vec();
                self.command(&words, call.node);
            }
            // A duplicate of a handle.
            Some(dup) if dup.ends_with('&') || dup.ends_with("&=") => {}
            // A mode only known when it runs, or one Perl does not have.
            _ => {
                if !memory {
                    let written = self.arg(target);
                    self.act(Act::Write(written));
                }
                self.unread(call.node);
            }
        }
    }

    /// The two-argument `open(FH, EXPR)`, whose mode is the start of its
    /// path: leading spaces are dropped, `>`, `>>`, `+<`, `+>` write, `<` or
    /// none reads, a leading or a trailing `|` runs a command.
    pub(super) fn open_two(&mut self, call: &Shape<'_>, expression: Node<'_>) {
        let parts = self.parts(expression, 1);
        let text = parts.text.trim_start();
        let whole = parts.whole;
        // Only the start of the text is known, and it is no mode.
        let prefix = ["+>>", "+<", "+>", ">>", ">", "<"]
            .into_iter()
            .find(|prefix| text.starts_with(prefix));
        if !whole && prefix.is_none() {
            let written = path(None, self.text(expression));
            self.act(Act::Write(written));
            self.unread(call.node);
            return;
        }
        if whole && matches!(text.trim_end(), "-" | ">-" | "<-" | "-|" | "|-") {
            // Standard input or output, or a fork of the interpreter.
            return;
        }
        if let Some(command) = text.strip_prefix('|') {
            let script = if whole {
                Arg::Known(command.trim().to_string())
            } else {
                Arg::Unknown(shorten(self.text(call.node)))
            };
            self.act(Act::Script(script));
            return;
        }
        let Some(prefix) = prefix else {
            let trimmed = text.trim_end();
            if let Some(command) = trimmed.strip_suffix('|') {
                self.act(Act::Script(Arg::Known(command.trim().to_string())));
            } else {
                self.act(Act::Read(Arg::Known(trimmed.to_string())));
            }
            return;
        };
        let rest = text[prefix.len()..].trim_start();
        if rest.starts_with('&') {
            // A duplicate of a handle.
            return;
        }
        let target = Parts {
            text: if whole { rest.trim_end() } else { rest }.to_string(),
            whole,
        };
        let source = self.text(expression);
        if prefix == "<" {
            self.act(Act::Read(read_path(target, source)));
        } else {
            self.act(Act::Write(path(target.value(), source)));
        }
    }

    /// `sysopen(FH, PATH, FLAGS)`: a read when the flags are `O_RDONLY`
    /// alone, a write otherwise.
    pub(super) fn sysopen(&mut self, call: &Shape<'_>) {
        let args = call.args.as_slice();
        let (Some(target), Some(flags)) = (args.get(1), args.get(2)) else {
            self.unread(call.node);
            return;
        };
        let flags = self.text(*flags).trim().trim_start_matches("Fcntl::");
        if matches!(flags, "O_RDONLY" | "0") {
            let source = self.read_arg(*target);
            self.act(Act::Read(source));
        } else {
            let written = self.arg(*target);
            self.act(Act::Write(written));
        }
    }

    /// `system` and `exec`: one string is a line a shell reads, more are a
    /// program and its arguments; a program in a block (`system { $p } @a`)
    /// is a program only known when it runs.
    pub(super) fn spawn(&mut self, call: &Shape<'_>) {
        if let Some(block) = call.indirect {
            let program = block
                .named_child(0)
                .and_then(|inner| inner.named_child(0))
                .and_then(|inner| inner.named_child(0))
                .filter(|expression| {
                    matches!(
                        expression.kind(),
                        "string_literal" | "interpolated_string_literal"
                    )
                });
            let program = match program {
                Some(expression) => self.arg(expression),
                None => Arg::Unknown(shorten(self.text(block))),
            };
            let mut words = vec![program];
            // The first word of the list is the name the program is given.
            let rest = match call.args.split_first() {
                Some((first, rest)) if first.kind() != "array" => rest,
                _ => call.args.as_slice(),
            };
            for word in rest {
                let word = self.arg(*word);
                words.push(word);
            }
            self.act(Act::Program(words));
            return;
        }
        self.command(&call.args.clone(), call.node);
    }

    /// What a command a call starts is: one string is a line a shell reads,
    /// more are a program and its arguments.
    pub(super) fn command(&mut self, words: &[Node<'_>], call: Node<'_>) {
        let shown = shorten(self.text(call));
        match words {
            [] => {}
            [single] if !matches!(single.kind(), "array" | "anonymous_array_expression") => {
                let script = self.arg(*single);
                self.act(Act::Script(script));
            }
            // An array holds one word or many.
            [_] => self.act(Act::Script(Arg::Unknown(shown))),
            [first, rest @ ..] => {
                let mut program_words = vec![self.arg(*first)];
                for word in rest {
                    let word = self.arg(*word);
                    program_words.push(word);
                }
                self.act(Act::Program(program_words));
            }
        }
    }
}
