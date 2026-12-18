// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What a method call on a value does.

use tree_sitter::Node;

use crate::analysis::{named_path, ActSink};
use crate::Act;

use super::args::Args;
use super::kinds::DISTINCT;
use super::tables::{GLOBAL_FUNCTIONS, METHODS_OF_TEXT, NAMES_ONLY};
use super::Reader;

impl Reader<'_> {
    /// A call the reader does not know. A method with a name only the file
    /// system, `child_process` and the like have (`rmSync`, `execSync`), on
    /// an object the reader cannot name, is a delete, a write or a command
    /// it cannot follow: `unknown`. Else a method called on a file made by
    /// `Bun.file(path)`.
    pub(super) fn method(&mut self, function: Node<'_>, name: Option<&str>, call: Node<'_>) {
        let property = match function.kind() {
            "member_expression" => function
                .child_by_field_name("property")
                .map(|property| self.text(property).to_string()),
            "subscript_expression" => function
                .child_by_field_name("index")
                .and_then(|index| self.literal(index)),
            _ => None,
        };
        // The name an alias stands for counts too (`const r = x.rmSync`).
        let last = name.and_then(|name| name.rsplit('.').next());
        if property
            .as_deref()
            .into_iter()
            .chain(last)
            .any(|name| DISTINCT.contains(&name))
        {
            self.reading.unread(self.text(call));
            return;
        }
        if function.kind() != "member_expression" {
            return;
        }
        let (Some(receiver), Some(property)) = (
            function.child_by_field_name("object"),
            function.child_by_field_name("property"),
        ) else {
            return;
        };
        let method = self.text(property);
        if !matches!(method, "delete" | "unlink" | "write" | "writer") {
            return;
        }
        let Some(file) = self.constructed(receiver, "Bun.file") else {
            return;
        };
        let target = self.target(&file, 0);
        self.act(target.map(|target| {
            if matches!(method, "delete" | "unlink") {
                Act::Remove(target)
            } else {
                Act::Write(target)
            }
        }));
    }

    /// A call the reader has no row for (not a delete, a write, a read or a
    /// command it follows), also a `new`: it may read, write or delete a
    /// file, or run anything, so the line is `unknown`, unless the call is one
    /// of an explicit list of calls that touch nothing
    /// ([`Self::touches_nothing`]). When it is given a path, as a string or
    /// built from the home directory, the path is what is judged: `unknown`,
    /// or `read_secret` when it is a key.
    pub(super) fn unmodeled(
        &mut self,
        function: Node<'_>,
        name: Option<&str>,
        args: &Args<'_>,
        call: Node<'_>,
    ) {
        if self.touches_nothing(function, name) {
            return;
        }
        let mut given = Vec::new();
        for node in &args.positional {
            let mut cursor = node.walk();
            match node.kind() {
                "array" => given.extend(node.named_children(&mut cursor)),
                "object" => given.extend(
                    node.named_children(&mut cursor)
                        .filter_map(|pair| pair.child_by_field_name("value")),
                ),
                _ => given.push(*node),
            }
        }
        let before = self.reading.acts.len();
        for node in given {
            if let Some(path) = self.value(node, 0).as_deref().and_then(named_path) {
                self.reading.acts.push(Act::Opaque(path));
            }
        }
        if self.reading.acts.len() == before {
            self.reading.unread(self.text(call));
        }
    }

    /// Whether a call the reader has no row for touches nothing: a global
    /// function or class that only computes (`String`, `parseInt`, `Map`), a
    /// function or class the code defines (its own calls are read where they
    /// are written), a function of a module that only looks at names or
    /// computes (`path`, `JSON`, `Object`, `console`), or a method of a
    /// string, an array, a map, a promise or a stream on a value of the
    /// code's own. Anything else (a function of any other module, one a name
    /// bound from a module stands for, a method it has no row for, a call of a
    /// call) is not.
    pub(super) fn touches_nothing(&mut self, function: Node<'_>, name: Option<&str>) -> bool {
        let mut function = function;
        // `(function () {…})()`, `(x => …)()`.
        while function.kind() == "parenthesized_expression" {
            let Some(inner) = function.named_child(0) else {
                return false;
            };
            function = inner;
        }
        match function.kind() {
            // A function written where it is called: its body is read there.
            // `super(…)` and `import(…)` are read where they are.
            "arrow_function"
            | "function_expression"
            | "generator_function"
            | "class"
            | "super"
            | "import" => true,
            "identifier" => {
                let text = self.text(function);
                match self.cache.aliases.get(text) {
                    Some(resolved) => Self::names_only(resolved),
                    None => GLOBAL_FUNCTIONS.contains(&text) || self.callables.contains(text),
                }
            }
            "member_expression" => {
                let Some(property) = function.child_by_field_name("property") else {
                    return false;
                };
                let method = self.text(property);
                if let Some(name) = name {
                    // A chain of names: of a module, an import or a name
                    // nothing here bound, or of a value of the code's own.
                    let mut root = function;
                    while let Some(object) = root
                        .child_by_field_name("object")
                        .filter(|_| root.kind() == "member_expression")
                    {
                        root = object;
                    }
                    let module = match root.kind() {
                        "identifier" => {
                            let root = self.text(root);
                            self.cache.aliases.contains_key(root) || !self.bound.contains(root)
                        }
                        "this" => false,
                        _ => true,
                    };
                    if module {
                        return Self::names_only(name);
                    }
                }
                METHODS_OF_TEXT.contains(&method) || self.methods.contains(method)
            }
            _ => false,
        }
    }

    /// Whether the call of the dotted name `name` is one of the functions of
    /// a module that only look at names or compute.
    pub(super) fn names_only(name: &str) -> bool {
        NAMES_ONLY.iter().any(|start| name.starts_with(start))
    }
}
