// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The path and text values of JavaScript expressions, as far as they are known.

use tree_sitter::Node;

use crate::analysis::{environment, join, path, ActSink, Holds, Parts, TrackedReader, MAX_STRING};
use crate::parse::{Arg, MAX_TREE_DEPTH};
use crate::Act;

use super::args::{require_source, Args};
use super::kinds::{kind, member, module, Kind, GLOBAL, THIS};
use super::Reader;

/// A JavaScript escape sequence's character: `\n`, `\x41`, `é`,
/// `\u{1F600}`, a legacy octal escape (`\57`, `\176`, `\0`: sloppy mode,
/// which `node -e` is, reads them); a backslash before anything else is that
/// character. `None` when it is not decoded (a surrogate, a number that is no
/// character): the string is then only known when it runs.
pub(super) fn unescape(escape: &str) -> Option<String> {
    let Some(rest) = escape.strip_prefix('\\') else {
        return Some(escape.to_string());
    };
    let mut chars = rest.chars();
    let first = chars.next()?;
    let hex = |digits: &str| {
        u32::from_str_radix(digits, 16)
            .ok()
            .and_then(char::from_u32)
            .map(String::from)
    };
    match first {
        'n' => Some("\n".to_string()),
        't' => Some("\t".to_string()),
        'r' => Some("\r".to_string()),
        'b' => Some("\u{8}".to_string()),
        'f' => Some("\u{c}".to_string()),
        'v' => Some("\u{b}".to_string()),
        // One to three octal digits: up to `\377`, so a third digit that
        // would go past it is the character after the escape (`\400` is `\40`
        // and `0`).
        '0'..='7' => {
            let digits = rest;
            let (octal, after) = match digits.len() {
                3 if first > '3' => digits.split_at(2),
                _ => (digits, ""),
            };
            let value = u32::from_str_radix(octal, 8).ok()?;
            let mut text = char::from_u32(value)?.to_string();
            text.push_str(after);
            Some(text)
        }
        'x' | 'u' => {
            let digits = chars.as_str();
            let digits = digits
                .strip_prefix('{')
                .and_then(|inner| inner.strip_suffix('}'))
                .unwrap_or(digits);
            hex(digits)
        }
        '\n' | '\r' => Some(String::new()),
        other => Some(other.to_string()),
    }
}

impl Reader<'_> {
    /// The file the first argument names, written or read.
    pub(super) fn open_file(&mut self, args: &Args<'_>, writes_file: bool) {
        if writes_file {
            let target = self.target(args, 0);
            self.act(target.map(Act::Write));
        } else {
            for source in self.read_target(args, 0) {
                self.reading.acts.push(Act::Read(source));
            }
        }
    }

    /// The paths the argument at `at` of a call that reads a file may name:
    /// a name the code sets to a string is read as each string it is set
    /// to.
    pub(super) fn read_target(&mut self, args: &Args<'_>, at: usize) -> Vec<Arg> {
        let Some(node) = args.get(at) else {
            return self.target(args, at).into_iter().collect();
        };
        self.read_nodes(&[node])
    }

    pub(super) fn name(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        match node.kind() {
            "identifier" | "shorthand_property_identifier" => {
                let name = self.text(node);
                Some(self.cache.aliases.get(name).cloned().unwrap_or_else(|| {
                    if matches!(name, "global" | "window") {
                        GLOBAL.to_string()
                    } else {
                        name.to_string()
                    }
                }))
            }
            // `this` is the global object in `node -e`.
            "this" => Some(THIS.to_string()),
            // Bun's `import.meta.require`.
            "meta_property" => Some("import.meta".to_string()),
            "member_expression" => {
                let object = node.child_by_field_name("object")?;
                let property = node.child_by_field_name("property")?;
                let property = self.text(property).to_string();
                let object = self.qualified(object, level + 1)?;
                Some(member(&object, &property))
            }
            "subscript_expression" => {
                let object = node.child_by_field_name("object")?;
                let index = node.child_by_field_name("index")?;
                let index = self.literal(index)?;
                let object = self.qualified(object, level + 1)?;
                Some(member(&object, &index))
            }
            "parenthesized_expression" | "await_expression" => {
                let inner = node.named_child(0)?;
                self.qualified(inner, level + 1)
            }
            // `a = b = require('fs')`: `a` is the module too.
            "assignment_expression" => self.qualified_chain(node, level),
            "call_expression" => {
                let function = node.child_by_field_name("function")?;
                let called = self.qualified(function, level + 1);
                // `require.bind(null)` is `require` again.
                if let Some(bound) = called
                    .as_deref()
                    .and_then(|name| name.strip_suffix(".bind"))
                {
                    return (kind(bound) == Some(Kind::Require)).then(|| bound.to_string());
                }
                // `require('fs')`, `require.call(null, 'fs')`, `import('fs')`,
                // `process.getBuiltinModule('fs')` are the module.
                let args = Args::read(node);
                let source = if self.text(function) == "import" {
                    args.get(0)
                } else {
                    require_source(called.as_deref(), &args)?.0
                };
                let source = self.literal(source?)?;
                let module = module(&source);
                self.modules.insert(module.clone());
                Some(module)
            }
            _ => None,
        }
    }

    /// A string literal, or a template without substitutions.
    pub(super) fn literal(&mut self, node: Node<'_>) -> Option<String> {
        match node.kind() {
            "string" | "template_string" => self.value(node, 0),
            _ => None,
        }
    }

    /// The text of a string, a path, or a join of them, when the code gives
    /// it; `None` when it is only known when it runs.
    pub(super) fn value(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        self.parts(node, level).value()
    }

    /// The text of a string, a path, or a join of them, as far as the code
    /// gives it: all of it, or the start it is known to have (see
    /// [`Parts`]). Where names are put back as their strings, one longer than
    /// [`MAX_STRING`] is not known.
    pub(super) fn parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        let parts = self.parts_of(node, level);
        if self.cache.constants_on && parts.text.len() > MAX_STRING {
            self.constants.lost = true;
            return Parts::unknown();
        }
        parts
    }

    pub(super) fn parts_of(&mut self, node: Node<'_>, level: usize) -> Parts {
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return Parts::unknown();
        }
        match node.kind() {
            "string" => {
                let mut text = String::new();
                let mut cursor = node.walk();
                for part in node.named_children(&mut cursor) {
                    match part.kind() {
                        "string_fragment" => text.push_str(self.text(part)),
                        "escape_sequence" => match unescape(self.text(part)) {
                            Some(decoded) => text.push_str(&decoded),
                            None => return Parts::partial(text),
                        },
                        _ => {}
                    }
                }
                Parts::whole(text)
            }
            "template_string" => {
                let mut text = String::new();
                let mut cursor = node.walk();
                let parts: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                for part in parts {
                    match part.kind() {
                        "string_fragment" => text.push_str(self.text(part)),
                        "escape_sequence" => match unescape(self.text(part)) {
                            Some(decoded) => text.push_str(&decoded),
                            None => return Parts::partial(text),
                        },
                        "template_substitution" => {
                            let Some(expression) = part.named_child(0) else {
                                return Parts::partial(text);
                            };
                            let value = self.parts(expression, level + 1);
                            text.push_str(&value.text);
                            if self.constants.over(self.cache.constants_on, &text) {
                                return Parts::unknown();
                            }
                            if !value.whole {
                                return Parts::partial(text);
                            }
                        }
                        _ => {}
                    }
                }
                Parts::whole(text)
            }
            "parenthesized_expression" | "await_expression" => match node.named_child(0) {
                Some(inner) => self.parts(inner, level + 1),
                None => Parts::unknown(),
            },
            "binary_expression" => {
                let (Some(operator), Some(left), Some(right)) = (
                    node.child_by_field_name("operator"),
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ) else {
                    return Parts::unknown();
                };
                if self.text(operator) != "+" {
                    return Parts::unknown();
                }
                let left = self.parts(left, level + 1);
                if !left.whole {
                    return left;
                }
                let right = self.parts(right, level + 1);
                Parts {
                    text: format!("{}{}", left.text, right.text),
                    whole: right.whole,
                }
            }
            "member_expression" | "identifier" | "subscript_expression" => {
                if self.cache.constants_on && node.kind() == "identifier" {
                    match self.constants.holds(self.text(node)) {
                        Holds::One(text) => return Parts::whole(text),
                        Holds::Below(folder) => return Parts::partial(folder),
                        Holds::Lost => return Parts::unknown(),
                        Holds::Nothing => {}
                    }
                }
                let Some(name) = self.qualified(node, level + 1) else {
                    return Parts::unknown();
                };
                name.strip_prefix("process.env.")
                    .or_else(|| name.strip_prefix("Bun.env."))
                    .and_then(environment)
                    .map_or_else(Parts::unknown, Parts::whole)
            }
            "call_expression" => self.parts_of_call(node, level),
            _ => Parts::unknown(),
        }
    }

    /// The positional arguments of a call joined as `path.join` does, up to a
    /// spread (`...args`), which may add any parts.
    pub(super) fn joined_args(&mut self, args: &Args<'_>, level: usize) -> Parts {
        let known = args.splat_at.unwrap_or(args.positional.len());
        let parts = self.joined(
            String::new(),
            args.positional.get(..known).unwrap_or(&[]),
            level,
        );
        if args.splat_at.is_some() && parts.whole {
            return Parts::partial(join(&parts.text, ""));
        }
        parts
    }

    /// Each of `nodes` joined to `text` as `path.join` does: the start known
    /// when one of them is only known when the code runs.
    pub(super) fn joined(&mut self, mut text: String, nodes: &[Node<'_>], level: usize) -> Parts {
        for node in nodes {
            let part = self.parts(*node, level + 1);
            text = join(&text, &part.text);
            if self.constants.over(self.cache.constants_on, &text) {
                return Parts::unknown();
            }
            if !part.whole {
                return Parts::partial(text);
            }
        }
        Parts::whole(text)
    }

    pub(super) fn parts_of_call(&mut self, call: Node<'_>, level: usize) -> Parts {
        let Some(function) = call.child_by_field_name("function") else {
            return Parts::unknown();
        };
        let args = Args::read(call);
        let name = self.qualified(function, level + 1);
        let first = |reader: &mut Self| match args.positional.first().copied() {
            Some(node) => reader.parts(node, level + 1),
            None => Parts::unknown(),
        };
        let whole = |text: &str| Parts::whole(text.to_string());
        match name.as_deref() {
            Some("path.join" | "path.resolve") => {
                let parts = self.joined_args(&args, level);
                if parts.whole && parts.text.is_empty() {
                    whole(".")
                } else {
                    parts
                }
            }
            Some("path.normalize" | "String") => first(self),
            Some("path.dirname") => first(self)
                .value()
                .map_or_else(Parts::unknown, |text| Parts::whole(join(&text, ".."))),
            Some("os.homedir") => whole("~"),
            Some("os.tmpdir") => whole("/tmp"),
            Some("process.cwd" | "Deno.cwd") => whole("."),
            Some("Deno.env.get") => first(self)
                .value()
                .and_then(|name| environment(&name))
                .map_or_else(Parts::unknown, Parts::whole),
            _ => {
                let Some(property) = function.child_by_field_name("property") else {
                    return Parts::unknown();
                };
                let Some(receiver) = function.child_by_field_name("object") else {
                    return Parts::unknown();
                };
                match self.text(property) {
                    "toString" if args.positional.is_empty() => self.parts(receiver, level + 1),
                    // `'/home/me/.ssh/'.concat(name)`.
                    "concat" if matches!(receiver.kind(), "string" | "template_string") => {
                        let mut parts = self.parts(receiver, level + 1);
                        let known = args.splat_at.unwrap_or(args.positional.len());
                        for node in args.positional.iter().take(known) {
                            if !parts.whole {
                                break;
                            }
                            let part = self.parts(*node, level + 1);
                            parts = Parts {
                                text: format!("{}{}", parts.text, part.text),
                                whole: part.whole,
                            };
                            if self.constants.over(self.cache.constants_on, &parts.text) {
                                return Parts::unknown();
                            }
                        }
                        // A spread may add any parts: the path is known up to it.
                        if args.splat_at.is_some() && parts.whole {
                            parts.whole = false;
                        }
                        parts
                    }
                    // `['/home/me/.ssh', name].join('/')`.
                    "join" if receiver.kind() == "array" => {
                        let separator = match args.positional.first().copied() {
                            Some(node) => self.parts(node, level + 1).value(),
                            None => Some(",".to_string()),
                        };
                        let Some(separator) = separator else {
                            return Parts::unknown();
                        };
                        let mut cursor = receiver.walk();
                        let items: Vec<Node<'_>> = receiver
                            .named_children(&mut cursor)
                            .filter(|item| item.kind() != "comment")
                            .collect();
                        let mut text = String::new();
                        for (at, item) in items.into_iter().enumerate() {
                            if at > 0 {
                                text.push_str(&separator);
                            }
                            let part = self.parts(item, level + 1);
                            text.push_str(&part.text);
                            if self.constants.over(self.cache.constants_on, &text) {
                                return Parts::unknown();
                            }
                            if !part.whole {
                                return Parts::partial(text);
                            }
                        }
                        Parts::whole(text)
                    }
                    _ => Parts::unknown(),
                }
            }
        }
    }

    /// An argument as the rules take a path: its text, or what it is made of
    /// when only known when it runs.
    pub(super) fn arg(&mut self, node: Node<'_>) -> Arg {
        let value = self.value(node, 0);
        path(value, self.text(node))
    }

    /// The path argument at `at`; unknown when a spread may hold it, and
    /// `None` when the call has none.
    pub(super) fn target(&mut self, args: &Args<'_>, at: usize) -> Option<Arg> {
        match args.get(at) {
            Some(node) => Some(self.arg(node)),
            None if args.splat => Some(Arg::Unknown("...args".to_string())),
            None => None,
        }
    }

    /// The operand of a call to `new Deno.Command(…)`/`Bun.file(…)`: what
    /// `node` is when it is such a call, with its first argument.
    pub(super) fn constructed<'t>(&mut self, node: Node<'t>, name: &str) -> Option<Args<'t>> {
        let node = if node.kind() == "parenthesized_expression" {
            node.named_child(0)?
        } else {
            node
        };
        let function = match node.kind() {
            "call_expression" => node.child_by_field_name("function")?,
            "new_expression" => node.child_by_field_name("constructor")?,
            _ => return None,
        };
        (self.qualified(function, 0).as_deref() == Some(name)).then(|| Args::read(node))
    }
}
