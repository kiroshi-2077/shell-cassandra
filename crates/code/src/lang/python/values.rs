// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The path and text values of Python expressions, as far as they are known.

use tree_sitter::Node;

use crate::analysis::{environment, join, path, shorten, Holds, Parts, TrackedReader, MAX_STRING};
use crate::parse::{Arg, MAX_TREE_DEPTH};

use super::args::Args;
use super::kinds::{extend, kind, rebase, Kind, PATHS};
use super::walk::unescape;
use super::Reader;

impl Reader<'_> {
    /// The paths the argument at `at` of a call that reads a file may name:
    /// a name the code sets to a string is read as each string it is set
    /// to.
    pub(super) fn read_target(&mut self, args: &Args<'_>, at: usize, names: &[&str]) -> Vec<Arg> {
        match args.get(at, names) {
            Some(node) if !args.dir_fd => self.read_arg(node),
            _ => self.target(args, at, names).into_iter().collect(),
        }
    }

    /// `node`, the argument or the object a file method is called on, as the
    /// paths to read (see [`Self::read_target`]).
    pub(super) fn read_arg(&mut self, node: Node<'_>) -> Vec<Arg> {
        self.read_nodes(&[node])
    }

    /// The files a call reads, given as one path or a list of them
    /// (`ConfigParser.read`, `fileinput.input`).
    pub(super) fn read_files(&mut self, node: Node<'_>) -> Vec<Arg> {
        if !matches!(node.kind(), "list" | "tuple") {
            return self.read_arg(node);
        }
        let mut cursor = node.walk();
        let items: Vec<Node<'_>> = node
            .named_children(&mut cursor)
            .filter(|item| !matches!(item.kind(), "comment" | "list_splat"))
            .collect();
        items
            .into_iter()
            .flat_map(|item| self.read_arg(item))
            .collect()
    }

    pub(super) fn name(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        match node.kind() {
            "identifier" => {
                let name = self.text(node);
                Some(rebase(
                    &self.cache.aliases.get(name).cloned().unwrap_or_else(|| {
                        if PATHS.contains(&name) {
                            format!("pathlib.{name}")
                        } else {
                            name.to_string()
                        }
                    }),
                ))
            }
            "attribute" => {
                let object = node.child_by_field_name("object")?;
                let attribute = node.child_by_field_name("attribute")?;
                let object = self.qualified(object, level + 1)?;
                Some(extend(&object, self.text(attribute)))
            }
            "parenthesized_expression" => {
                let inner = node.named_child(0)?;
                self.qualified(inner, level + 1)
            }
            // `a = b = os`: `a` is `os` too.
            "assignment" => self.qualified_chain(node, level),
            "call" => self.qualified_call(node, level),
            _ => None,
        }
    }

    /// `__import__('os')` is `os`, `getattr(os, 'remove')` is `os.remove`:
    /// with a literal name they are the name.
    pub(super) fn qualified_call(&mut self, call: Node<'_>, level: usize) -> Option<String> {
        let function = call.child_by_field_name("function")?;
        let name = self.qualified(function, level + 1)?;
        let args = Args::read(call, self.src);
        match kind(&name)? {
            Kind::Import => {
                let module = args.get(0, &["name"])?;
                let mut module = self.value(module, level + 1)?;
                // `__import__('os.path')` is `os`, the top package, unless a
                // `fromlist` is given and is not empty; `import_module` gives
                // the module it names.
                if !name.ends_with("import_module") && module.contains('.') {
                    if args.splat {
                        return None;
                    }
                    let whole = match args.get(3, &["fromlist"]) {
                        None => false,
                        Some(list) => match list.kind() {
                            "none" => false,
                            "list" | "tuple" => {
                                let mut cursor = list.walk();
                                let items = list
                                    .named_children(&mut cursor)
                                    .filter(|item| item.kind() != "comment")
                                    .count();
                                items > 0
                            }
                            _ => return None,
                        },
                    };
                    if !whole {
                        module.truncate(module.find('.').unwrap_or(module.len()));
                    }
                }
                self.modules.insert(module.clone());
                Some(module)
            }
            Kind::Getattr => {
                let object = args.positional.first().copied()?;
                let attribute = args.get(1, &["name"])?;
                let object = self.qualified(object, level + 1)?;
                Some(rebase(&format!(
                    "{object}.{}",
                    self.value(attribute, level + 1)?
                )))
            }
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
            "string" => self.string(node, level),
            "concatenated_string" => {
                let mut cursor = node.walk();
                let items: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                let mut text = String::new();
                for item in items {
                    let part = self.parts(item, level + 1);
                    text.push_str(&part.text);
                    if !part.whole {
                        return Parts::partial(text);
                    }
                }
                Parts::whole(text)
            }
            "parenthesized_expression" => match node.named_child(0) {
                Some(inner) => self.parts(inner, level + 1),
                None => Parts::unknown(),
            },
            "binary_operator" => {
                let (Some(left), Some(right), Some(operator)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                    node.child_by_field_name("operator"),
                ) else {
                    return Parts::unknown();
                };
                let operator = self.text(operator);
                let left = self.parts(left, level + 1);
                if !left.whole {
                    return if matches!(operator, "+" | "/") {
                        left
                    } else {
                        Parts::unknown()
                    };
                }
                let right = self.parts(right, level + 1);
                match operator {
                    "+" => Parts {
                        text: format!("{}{}", left.text, right.text),
                        whole: right.whole,
                    },
                    "/" => Parts {
                        text: join(&left.text, &right.text),
                        whole: right.whole,
                    },
                    // `'/home/me/.ssh/%s' % name`: the text before the first
                    // conversion.
                    "%" => match left.text.find('%') {
                        Some(at) => Parts::partial(left.text[..at].to_string()),
                        None => Parts::unknown(),
                    },
                    _ => Parts::unknown(),
                }
            }
            "call" => self.parts_of_call(node, level),
            "identifier" if self.cache.constants_on => {
                match self.constants.holds(self.text(node)) {
                    Holds::One(text) => Parts::whole(text),
                    Holds::Below(folder) => Parts::partial(folder),
                    Holds::Nothing | Holds::Lost => Parts::unknown(),
                }
            }
            "attribute" => {
                let (Some(object), Some(attribute)) = (
                    node.child_by_field_name("object"),
                    node.child_by_field_name("attribute"),
                ) else {
                    return Parts::unknown();
                };
                if self.text(attribute) == "parent" {
                    match self.value(object, level + 1) {
                        Some(object) => Parts::whole(join(&object, "..")),
                        None => Parts::unknown(),
                    }
                } else {
                    Parts::unknown()
                }
            }
            "subscript" => {
                let (Some(object), Some(index)) = (
                    node.child_by_field_name("value"),
                    node.child_by_field_name("subscript"),
                ) else {
                    return Parts::unknown();
                };
                if self.qualified(object, level + 1).as_deref() == Some("os.environ") {
                    self.value(index, level + 1)
                        .and_then(|name| environment(&name))
                        .map_or_else(Parts::unknown, Parts::whole)
                } else {
                    Parts::unknown()
                }
            }
            _ => Parts::unknown(),
        }
    }

    /// `first`, then each of `nodes`, joined as `os.path.join` does: the
    /// start known when one of them is only known when the code runs.
    pub(super) fn joined(&mut self, first: String, nodes: &[Node<'_>], level: usize) -> Parts {
        let mut text = first;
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

    /// `first`, then the positional arguments of a call, joined as
    /// `os.path.join` does. A `*args` or `**kwargs` among them may add any
    /// parts, so the path is known only up to it.
    pub(super) fn joined_args(&mut self, first: String, args: &Args<'_>, level: usize) -> Parts {
        let known = args.splat_at.unwrap_or(args.positional.len());
        let parts = self.joined(first, args.positional.get(..known).unwrap_or(&[]), level);
        if args.splat_at.is_some() && parts.whole {
            return Parts::partial(join(&parts.text, ""));
        }
        parts
    }

    /// A string literal: escapes read, an f-string's plain `{…}` parts put
    /// in.
    pub(super) fn string(&mut self, node: Node<'_>, level: usize) -> Parts {
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.children(&mut cursor).collect();
        let prefix = parts
            .iter()
            .find(|part| part.kind() == "string_start")
            .map(|start| self.text(*start).to_ascii_lowercase())
            .unwrap_or_default();
        let raw = prefix.contains('r');
        let format = prefix.contains('f');
        let mut text = String::new();
        for part in parts {
            match part.kind() {
                "string_content" => {
                    let content = self.text(part);
                    // An escape the reader does not decode makes the string
                    // one only known when it runs, never a guess.
                    let Some(content) = (if raw {
                        Some(content.to_string())
                    } else {
                        unescape(content)
                    }) else {
                        return Parts::partial(text);
                    };
                    text.push_str(&if format {
                        content.replace("{{", "{").replace("}}", "}")
                    } else {
                        content
                    });
                }
                "interpolation" => {
                    let mut inner = part.walk();
                    if part.children(&mut inner).any(|child| {
                        matches!(child.kind(), "type_conversion" | "format_specifier" | "=")
                    }) {
                        return Parts::partial(text);
                    }
                    let Some(expression) = part.child_by_field_name("expression") else {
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

    pub(super) fn parts_of_call(&mut self, call: Node<'_>, level: usize) -> Parts {
        let Some(function) = call.child_by_field_name("function") else {
            return Parts::unknown();
        };
        let args = Args::read(call, self.src);
        let name = self.qualified(function, level + 1);
        let first = |reader: &mut Self| match args.positional.first().copied() {
            Some(node) => reader.parts(node, level + 1),
            None => Parts::unknown(),
        };
        let whole = |text: &str| Parts::whole(text.to_string());
        match name.as_deref() {
            Some(
                "pathlib.Path" | "pathlib.PurePath" | "pathlib.PosixPath" | "pathlib.PurePosixPath",
            ) => {
                let parts = self.joined_args(String::new(), &args, level);
                if parts.whole && parts.text.is_empty() {
                    whole(".")
                } else {
                    parts
                }
            }
            Some("pathlib.Path.home" | "pathlib.PurePath.home") => whole("~"),
            Some("pathlib.Path.cwd" | "os.getcwd" | "os.curdir") => whole("."),
            Some(
                "os.path.expanduser" | "os.path.abspath" | "os.path.normpath" | "os.path.realpath"
                | "os.fspath" | "os.fsdecode" | "str",
            ) => first(self),
            Some("os.path.expandvars") => first(self)
                .value()
                .and_then(|text| expand_vars(&text))
                .map_or_else(Parts::unknown, Parts::whole),
            Some("os.path.join") => self.joined_args(String::new(), &args, level),
            Some("os.path.dirname") => first(self)
                .value()
                .map_or_else(Parts::unknown, |text| Parts::whole(join(&text, ".."))),
            Some("os.environ.get" | "os.getenv") => first(self)
                .value()
                .and_then(|name| environment(&name))
                .map_or_else(Parts::unknown, Parts::whole),
            Some("tempfile.gettempdir") => whole("/tmp"),
            Some("tempfile.mkdtemp") => whole("/tmp/x"),
            _ => self.parts_of_method(function, &args, level),
        }
    }

    /// The text of a call of a method of a value (`base.joinpath(x)`).
    fn parts_of_method(&mut self, function: Node<'_>, args: &Args<'_>, level: usize) -> Parts {
        let (Some(attribute), Some(receiver)) = (
            function.child_by_field_name("attribute"),
            function.child_by_field_name("object"),
        ) else {
            return Parts::unknown();
        };
        let literal = matches!(receiver.kind(), "string" | "concatenated_string");
        match self.text(attribute) {
            "expanduser" | "resolve" | "absolute" => self.parts(receiver, level + 1),
            "joinpath" => {
                let start = self.parts(receiver, level + 1);
                if !start.whole {
                    return start;
                }
                self.joined_args(start.text, args, level)
            }
            "with_name" => self.parts_of_with_name(receiver, args, level),
            // `'/home/me/.ssh/{}'.format(name)`: the text before the
            // first field.
            "format" if literal => {
                let template = self.parts(receiver, level + 1);
                match (template.whole, template.text.find('{')) {
                    (true, Some(at)) => Parts::partial(template.text[..at].to_string()),
                    (true, None) => template,
                    (false, _) => Parts::unknown(),
                }
            }
            // `'/'.join(['/home/me/.ssh', name])`.
            "join" if literal => self.parts_of_join(receiver, args, level),
            _ => Parts::unknown(),
        }
    }

    /// `path.with_name(name)`: the parent of `receiver`, then the name.
    fn parts_of_with_name(&mut self, receiver: Node<'_>, args: &Args<'_>, level: usize) -> Parts {
        let Some(parent) = self.value(receiver, level + 1) else {
            return Parts::unknown();
        };
        let parent = join(&parent, "..");
        match args.positional.first().copied() {
            Some(node) => {
                let name = self.parts(node, level + 1);
                Parts {
                    text: join(&parent, &name.text),
                    whole: name.whole,
                }
            }
            None => Parts::unknown(),
        }
    }

    /// `separator.join([a, b])` over a list or tuple written out.
    fn parts_of_join(&mut self, receiver: Node<'_>, args: &Args<'_>, level: usize) -> Parts {
        let separator = self.parts(receiver, level + 1);
        let list = args
            .positional
            .first()
            .copied()
            .filter(|list| matches!(list.kind(), "list" | "tuple"));
        let (true, Some(list)) = (separator.whole, list) else {
            return Parts::unknown();
        };
        let mut cursor = list.walk();
        let items: Vec<Node<'_>> = list
            .named_children(&mut cursor)
            .filter(|item| item.kind() != "comment")
            .collect();
        let mut text = String::new();
        for (at, item) in items.into_iter().enumerate() {
            if at > 0 {
                text.push_str(&separator.text);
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

    /// An argument as the rules take a path: its text, or what it is made of
    /// when only known when it runs.
    pub(super) fn arg(&mut self, node: Node<'_>) -> Arg {
        let value = self.value(node, 0);
        path(value, self.text(node))
    }

    /// The path argument at `at` or named `names`; unknown when `*args`
    /// may hold it, and `None` when the call has none.
    pub(super) fn target(&mut self, args: &Args<'_>, at: usize, names: &[&str]) -> Option<Arg> {
        match args.get(at, names) {
            // A path counted from a directory handle is only known when it
            // runs.
            Some(node) if args.dir_fd => Some(Arg::Unknown(shorten(self.text(node)))),
            Some(node) => Some(self.arg(node)),
            None if args.splat => Some(Arg::Unknown("*args".to_string())),
            None => None,
        }
    }
}

/// `os.path.expandvars` over a text: `$HOME` becomes `~`, and a text with any
/// other variable is not worked out.
fn expand_vars(text: &str) -> Option<String> {
    if let Some(rest) = text
        .strip_prefix("$HOME")
        .or_else(|| text.strip_prefix("${HOME}"))
    {
        (!rest.contains('$')).then(|| format!("~{rest}"))
    } else {
        (!text.contains(['$', '%'])).then(|| text.to_string())
    }
}
