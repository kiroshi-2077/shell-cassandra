// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Ruby calls that run a program or code.

use tree_sitter::Node;

use crate::analysis::shorten;
use crate::lang::scripting::ScriptReader;
use crate::parse::Arg;
use crate::{Act, Language};

use super::strings::key_name;
use super::Reader;

impl Reader<'_, '_> {
    /// `IO.read("|cmd")` and the other class methods of `IO` (`piped`) run a
    /// command when the path starts with `|`; one only known when it runs
    /// may. Whether `call` was such a run.
    pub(super) fn piped(&mut self, call: Node<'_>, args: &[Node<'_>], piped: bool) -> bool {
        if !piped {
            return false;
        }
        let Some(first) = args.first() else {
            return false;
        };
        let parts = self.parts(*first, 1);
        if let Some(command) = parts.text.strip_prefix('|') {
            let command = if parts.whole {
                Arg::Known(command.to_string())
            } else {
                Arg::Unknown(shorten(self.text(call)))
            };
            self.act(Act::Script(command));
            return true;
        }
        if parts.text.is_empty() && !parts.whole {
            self.act(Act::Script(Arg::Unknown(shorten(self.text(call)))));
            return true;
        }
        false
    }

    /// A path of `File`'s class methods that starts with `|`, which Ruby 2.5
    /// and before, and `JRuby`, run as a command: whether `call` was such a run.
    pub(super) fn command_path(&mut self, call: Node<'_>, args: &[Node<'_>]) -> bool {
        let Some(first) = args.first() else {
            return false;
        };
        let parts = self.parts(*first, 1);
        let Some(command) = parts.text.strip_prefix('|') else {
            return false;
        };
        let command = if parts.whole {
            Arg::Known(command.to_string())
        } else {
            Arg::Unknown(shorten(self.text(call)))
        };
        self.act(Act::Script(command));
        true
    }

    /// `eval(code)` and the methods that evaluate a string: code of a
    /// literal is a `Code` act, read again; code fetched from the network
    /// is downloaded and run; any other is not read.
    pub(super) fn eval(&mut self, call: Node<'_>, args: &[Node<'_>]) {
        let Some(first) = args.first() else {
            // `x.instance_eval { … }`: the block is read where it is.
            return;
        };
        if first.kind() == "string" {
            let parts = self.literal(*first, 1);
            if parts.whole {
                self.act(Act::Code(Language::Ruby, parts.text));
                return;
            }
        }
        if self.fetches(*first) {
            let shown = shorten(self.text(call));
            self.act(Act::Downloaded(shown));
            return;
        }
        self.unread(call);
    }

    /// `system`, `exec`, `spawn` and the calls that take their arguments.
    pub(super) fn spawn(&mut self, call: Node<'_>, args: &[Node<'_>]) {
        let mut given = args;
        // An environment the program is given.
        let environed = given.first().is_some_and(|first| first.kind() == "hash");
        if environed {
            given = &given[1..];
        }
        let words: Vec<Node<'_>> = given
            .iter()
            .copied()
            .filter(|arg| !matches!(arg.kind(), "pair" | "hash" | "block_argument"))
            .collect();
        let before = self.reading.acts.len();
        self.command(&words, call);
        self.options(given, before, environed);
    }

    /// What a command a call starts is: one string is a line a shell reads,
    /// more are a program and its arguments, the first of them an array
    /// `[program, argv0]`.
    pub(super) fn command(&mut self, words: &[Node<'_>], call: Node<'_>) {
        let shown = shorten(self.text(call));
        if words.iter().any(|word| word.kind() == "splat_argument") {
            self.act(Act::Script(Arg::Unknown(shown)));
            return;
        }
        match words {
            [] => {}
            [single] if single.kind() != "array" => {
                let script = self.arg(*single);
                self.act(Act::Script(script));
            }
            [first, rest @ ..] => {
                let program = if first.kind() == "array" {
                    let mut cursor = first.walk();
                    let elements: Vec<Node<'_>> = first.named_children(&mut cursor).collect();
                    match elements.first() {
                        Some(program) => self.arg(*program),
                        None => Arg::Unknown(shown),
                    }
                } else {
                    self.arg(*first)
                };
                let mut program_words = vec![program];
                for word in rest {
                    let word = self.arg(*word);
                    program_words.push(word);
                }
                self.act(Act::Program(program_words));
            }
        }
    }

    /// The options of a call that starts a program, for the acts it added
    /// from `before` on: `chdir:` runs them from that directory, a file the
    /// program's output or input is redirected to is written or read, and
    /// an environment given makes them a program started with one.
    pub(super) fn options(&mut self, given: &[Node<'_>], before: usize, environed: bool) {
        let mut pairs: Vec<Node<'_>> = Vec::new();
        for arg in given {
            match arg.kind() {
                "pair" => pairs.push(*arg),
                "hash" => {
                    let mut cursor = arg.walk();
                    pairs.extend(
                        arg.named_children(&mut cursor)
                            .filter(|n| n.kind() == "pair"),
                    );
                }
                _ => {}
            }
        }
        let mut dir = None;
        let mut redirects = Vec::new();
        for pair in pairs {
            let (Some(key), Some(value)) = (
                pair.child_by_field_name("key"),
                pair.child_by_field_name("value"),
            ) else {
                continue;
            };
            let key = key_name(key, self.src).to_string();
            match key.as_str() {
                "chdir" => dir = Some(self.arg(value)),
                "unsetenv_others" | "pgroup" | "new_pgroup" | "umask" | "close_others"
                | "exception" | "binmode" | "external_encoding" | "internal_encoding"
                | "encoding" | "stdin_data" | "textmode" => {}
                key if key.starts_with("rlimit_") => {}
                _ => {
                    // A redirect: `out: "f"`, `[:out, :err] => "f"`, `2 => "f"`,
                    // `out: ["f", "w"]`; `in:` is read.
                    let target = match value.kind() {
                        "string" => Some(value),
                        "array" => value
                            .named_child(0)
                            .filter(|first| first.kind() == "string"),
                        _ => None,
                    };
                    if let Some(target) = target {
                        let input = key == "in" || key == "0" || key == "STDIN";
                        let path = if input {
                            Act::Read(self.read_arg(target))
                        } else {
                            Act::Write(self.arg(target))
                        };
                        redirects.push(path);
                    }
                }
            }
        }
        let mut acts: Vec<Act> = self.reading.acts.drain(before..).collect();
        acts.extend(redirects);
        if environed {
            acts = vec![Act::Started(acts)];
        }
        if let Some(dir) = dir {
            acts = vec![Act::In(dir, acts)];
        }
        self.reading.acts.extend(acts);
    }

    /// `IO.popen([env,] command, mode, options)`: a string is a line a shell
    /// reads (`"-"` forks the interpreter itself), an array a program and its
    /// arguments, an environment first and options last among them.
    pub(super) fn popen(&mut self, call: Node<'_>, args: &[Node<'_>]) {
        let mut given = args;
        let environed = given.first().is_some_and(|first| first.kind() == "hash");
        if environed {
            given = &given[1..];
        }
        let before = self.reading.acts.len();
        let mut options: Vec<Node<'_>> = given.get(1..).unwrap_or_default().to_vec();
        let mut environed = environed;
        match given.first() {
            Some(command) if command.kind() == "array" => {
                let mut cursor = command.walk();
                let mut elements: Vec<Node<'_>> = command.named_children(&mut cursor).collect();
                if elements.first().is_some_and(|first| first.kind() == "hash") {
                    elements.remove(0);
                    environed = true;
                }
                let (inner, words): (Vec<Node<'_>>, Vec<Node<'_>>) = elements
                    .into_iter()
                    .partition(|element| matches!(element.kind(), "pair" | "hash"));
                options.extend(inner);
                if let [program] = words.as_slice() {
                    // `IO.popen(["ls"])` runs `ls` without a shell.
                    let program = self.arg(*program);
                    self.act(Act::Program(vec![program]));
                } else {
                    self.command(&words, call);
                }
            }
            // `IO.popen("-")` forks the interpreter itself.
            Some(command) if self.parts(*command, 1).value().as_deref() == Some("-") => {}
            Some(command) => self.command(&[*command], call),
            None => {}
        }
        self.options(&options, before, environed);
    }
}
