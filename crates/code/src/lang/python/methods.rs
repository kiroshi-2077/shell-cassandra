// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What a method call on a value does.

use tree_sitter::Node;

use crate::analysis::{foreign_module, named_path, ActSink, TrackedReader};
use crate::Act;

use super::args::Args;
use super::tables::{
    BUILTINS, CONFIG, METHODS_OF_PATHS, METHODS_OF_TEXT, NAMES_ONLY, NAMES_ONLY_MORE, TAR, ZIP,
};
use super::walk::opens_for_writing;
use super::Reader;

impl Reader<'_> {
    /// A call the reader has no row for (not a delete, a write, a read or a
    /// command it follows): it may read, write or delete a file, or run
    /// anything, so the line is `unknown`, unless the call is one of an
    /// explicit list of calls that touch nothing ([`Self::touches_nothing`]).
    /// When it is given a path, as a string or built from the home directory,
    /// the path is what is judged: `unknown`, or `read_secret` when it is a
    /// key.
    pub(super) fn unmodeled(
        &mut self,
        function: Node<'_>,
        name: Option<&str>,
        args: &Args<'_>,
        call: Node<'_>,
    ) {
        if self.touches_nothing(function, name, args) {
            return;
        }
        let mut nodes: Vec<Node<'_>> = args.positional.clone();
        nodes.extend(args.keywords.iter().map(|(_, value)| *value));
        let mut given = Vec::new();
        for node in nodes {
            let mut cursor = node.walk();
            match node.kind() {
                "list" | "tuple" => given.extend(node.named_children(&mut cursor)),
                "dictionary" => given.extend(
                    node.named_children(&mut cursor)
                        .filter_map(|pair| pair.child_by_field_name("value")),
                ),
                _ => given.push(node),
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

    /// Whether a call the reader has no row for touches nothing: a builtin
    /// that only computes (`print`, `len`), a function or class the code
    /// defines (its own calls are read where they are written), a function of
    /// a module that only looks at names or computes (`os.path`, `json`,
    /// `re`, `math`), or a method of a string, a list, a dictionary, a file
    /// object or a regular expression on a value of the code's own. Anything
    /// else (a function of any other module, a method it has no row for, a
    /// name it does not know, a call of a call) is not.
    pub(super) fn touches_nothing(
        &mut self,
        function: Node<'_>,
        name: Option<&str>,
        args: &Args<'_>,
    ) -> bool {
        match function.kind() {
            "identifier" => match name {
                Some(name) if name.contains('.') => self.names_only(name, args),
                Some(name) => BUILTINS.contains(&name) || self.callables.contains(name),
                None => false,
            },
            // `getattr(os, 'getcwd')()`: a call that is a name.
            "call" => match name {
                Some(name) => {
                    let root = name.split('.').next().unwrap_or(name);
                    if self.cache.aliases.contains_key(root) || !self.bound.contains(root) {
                        self.names_only(name, args)
                    } else {
                        let method = name.rsplit('.').next().unwrap_or(name);
                        METHODS_OF_TEXT.contains(&method) || self.methods.contains(method)
                    }
                }
                None => false,
            },
            // `(lambda: …)()`: the body is read where it is written.
            "parenthesized_expression" => function
                .named_child(0)
                .is_some_and(|inner| inner.kind() == "lambda"),
            "attribute" => {
                let Some(method) = function.child_by_field_name("attribute") else {
                    return false;
                };
                let method = self.text(method);
                if let Some(name) = name {
                    // A chain of names: of a module, an import or a name
                    // nothing here bound, or of a value of the code's own.
                    let mut root = function;
                    while let Some(object) = root
                        .child_by_field_name("object")
                        .filter(|_| root.kind() == "attribute")
                    {
                        root = object;
                    }
                    let module = root.kind() != "identifier" || {
                        let root = self.text(root);
                        self.cache.aliases.contains_key(root) || !self.bound.contains(root)
                    };
                    if module {
                        return self.names_only(name, args);
                    }
                }
                let Some(receiver) = function.child_by_field_name("object") else {
                    return false;
                };
                if self.path_like(receiver, 0) {
                    return METHODS_OF_PATHS.contains(&method);
                }
                METHODS_OF_TEXT.contains(&method) || self.methods.contains(method)
            }
            _ => false,
        }
    }

    /// Whether the call of the dotted name `name` is one of the functions of
    /// a module that only look at names or compute. A `sys.path` entry is
    /// where an import looks for code, so one outside the workspace is not.
    pub(super) fn names_only(&mut self, name: &str, args: &Args<'_>) -> bool {
        if matches!(
            name,
            "sys.path.insert" | "sys.path.append" | "sys.path.extend"
        ) {
            return self.path_entries_stay(name, args);
        }
        NAMES_ONLY.iter().any(|start| name.starts_with(start)) || NAMES_ONLY_MORE.contains(&name)
    }

    /// Whether what a call adds to `sys.path` (`insert(0, p)`, `append(p)`,
    /// `extend([p])`) is only workspace folders: a string that is not an
    /// absolute path, `~`, `..` or a `file:` URL. A value only known when it
    /// runs may be any.
    pub(super) fn path_entries_stay(&mut self, name: &str, args: &Args<'_>) -> bool {
        if args.splat {
            return false;
        }
        let at = usize::from(name.ends_with("insert"));
        let Some(node) = args.get(at, &["path", "object", "iterable"]) else {
            return false;
        };
        self.entries_stay(node, name.ends_with("extend"))
    }

    /// [`Self::path_entries_stay`] for the node that holds the entries: one,
    /// or a list of them.
    pub(super) fn entries_stay(&mut self, node: Node<'_>, list: bool) -> bool {
        let items: Vec<Node<'_>> = if list {
            if !matches!(node.kind(), "list" | "tuple") {
                return false;
            }
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .filter(|item| item.kind() != "comment")
                .collect()
        } else {
            vec![node]
        };
        items.into_iter().all(|item| {
            self.value(item, 0)
                .is_some_and(|text| foreign_module(&text).is_none())
        })
    }

    /// Whether `node` is the name of a module the code imported (`copy`,
    /// `np` for `import numpy as np`): a call on it is a function of the
    /// module, not a method of a path.
    pub(super) fn names_module(&mut self, node: Node<'_>) -> bool {
        matches!(node.kind(), "identifier" | "attribute")
            && self
                .qualified(node, 0)
                .is_some_and(|name| self.is_module(&name))
    }

    /// A method call on something the reader cannot name: `Path` methods,
    /// and files' and archives' own.
    pub(super) fn method(&mut self, function: Node<'_>, args: &Args<'_>) {
        if function.kind() != "attribute" {
            return;
        }
        let (Some(receiver), Some(attribute)) = (
            function.child_by_field_name("object"),
            function.child_by_field_name("attribute"),
        ) else {
            return;
        };
        match self.text(attribute) {
            // Loads a module and runs its code, or runs the code of a string
            // handed to a profiler or a debugger.
            "exec_module" | "load_module" | "runctx" | "runeval" | "runcall" => {
                self.reading.unread(self.text(function));
            }
            "unlink" | "rmdir" => {
                let target = self.arg(receiver);
                self.reading.acts.push(Act::Remove(target));
            }
            "write_text" | "write_bytes" | "touch" | "mkdir" => {
                let target = self.arg(receiver);
                self.reading.acts.push(Act::Write(target));
            }
            // `Path.read_text()` and `Path.read_bytes()`.
            "read_text" | "read_bytes" => self.read_receiver(receiver),
            // `Path.rename(target)` and `Path.replace(target=…)`; a string's
            // `replace(old, new)` has two.
            "rename" | "replace"
                if args.positional.len() + args.keywords.len() == 1
                    && args.keywords.iter().all(|(name, _)| name == "target") =>
            {
                let from = self.arg(receiver);
                let to = args.get(0, &["target"]).map(|node| self.arg(node));
                self.act(to.map(|to| Act::Move { from, to }));
            }
            // `Path(…).rename(*args)` may be this, and a string literal's
            // `replace` is not.
            "rename" | "replace" if args.splat && !is_string_literal(receiver) => {
                self.reading.unread(self.text(receiver));
            }
            // Python 3.14's `Path.move(target)` and `Path.move_into(dir)`
            // move as `Path.rename` does, the second into a folder, as `mv`
            // does. A module's own `move` is not a path's.
            "move" | "move_into"
                if args.positional.len() + args.keywords.len() == 1
                    && args
                        .keywords
                        .iter()
                        .all(|(name, _)| name == "target" || name == "target_dir")
                    && !self.names_module(receiver) =>
            {
                let from = self.arg(receiver);
                let to = args
                    .get(0, &["target", "target_dir"])
                    .map(|node| self.arg(node));
                self.act(to.map(|to| Act::Move { from, to }));
            }
            "move" | "move_into"
                if args.splat && !is_string_literal(receiver) && !self.names_module(receiver) =>
            {
                self.reading.unread(self.text(receiver));
            }
            // `Path.copy(target, …)` and `Path.copy_into(dir, …)` (3.14) write
            // the target, as `shutil.copy` does; the options are keywords.
            // A call with no target (`d.copy()`) and a module's own `copy`
            // (`copy.copy(x)`, `numpy.copy(a)`) are not this.
            "copy" | "copy_into"
                if (!args.positional.is_empty()
                    || args
                        .keywords
                        .iter()
                        .any(|(name, _)| name == "target" || name == "target_dir"))
                    && !is_string_literal(receiver)
                    && !self.names_module(receiver) =>
            {
                let target = args.get(0, &["target", "target_dir"]);
                let target = target.map(|node| self.arg(node));
                self.read_receiver(receiver);
                self.act(target.map(Act::Write));
            }
            "copy" | "copy_into"
                if args.splat && !is_string_literal(receiver) && !self.names_module(receiver) =>
            {
                self.reading.unread(self.text(receiver));
            }
            "open" => self.open_method(receiver, args),
            "symlink_to" | "hardlink_to" | "link_to" => {
                let link = self.arg(receiver);
                let target = args.positional.first().map(|node| self.arg(*node));
                self.act(target.map(|target| Act::Link { target, link }));
            }
            "chmod" | "lchmod" if !args.positional.is_empty() => {
                let path = self.arg(receiver);
                let mode = self.mode(args, 0);
                self.reading.acts.push(Act::Chmod { path, mode });
            }
            "extractall" => {
                let target = self.target(args, 0, &["path"]);
                self.act(target.map(Act::Write));
            }
            "add" | "write" | "read" => self.archive_method(receiver, args, self.text(attribute)),
            _ => {}
        }
    }

    /// Add a read of the file `receiver` names.
    fn read_receiver(&mut self, receiver: Node<'_>) {
        for source in self.read_arg(receiver) {
            self.reading.acts.push(Act::Read(source));
        }
    }

    /// `Path.open(mode)`, `archive.open(name, mode)`, `shelve.open(file,
    /// flag)`. Any object has an `open`, and most take a file name or a URL:
    /// a string is a way of opening for writing only when it can be one.
    fn open_method(&mut self, receiver: Node<'_>, args: &Args<'_>) {
        let keywords = args
            .keywords
            .iter()
            .filter(|(name, _)| matches!(name.as_str(), "mode" | "flag"))
            .map(|(_, node)| *node);
        let nodes: Vec<Node<'_>> = args
            .positional
            .iter()
            .take(2)
            .copied()
            .chain(keywords)
            .filter(|node| node.kind() == "string")
            .collect();
        let mut writes_file = false;
        for node in nodes {
            writes_file |= self
                .value(node, 0)
                .is_some_and(|literal| opens_for_writing(&literal));
        }
        // A `pathlib` path is known to be a file, so its `open` is read as
        // the builtin is: the call reads only when its mode is a string
        // literal that reads (or is left out), and may write when the mode is
        // a value only known when it runs, is spread in, or is not a string.
        if !writes_file && self.path_like(receiver, 0) {
            let mode = args.get(0, &["mode"]);
            writes_file = args.splat_at == Some(0)
                || match mode {
                    Some(node) => {
                        node.kind() != "string"
                            || self
                                .value(node, 0)
                                .is_none_or(|literal| opens_for_writing(&literal))
                    }
                    None => args.splat,
                };
        }
        if writes_file {
            let target = self.arg(receiver);
            self.reading.acts.push(Act::Write(target));
        } else {
            // A path opened to read; any other object's `open` is not known
            // to be a file, unless the receiver is a `pathlib` path whose own
            // value is not known.
            let path = self.path_like(receiver, 0);
            for source in self.read_arg(receiver) {
                if path || source.known().is_some() {
                    self.reading.acts.push(Act::Read(source));
                }
            }
        }
    }

    /// `TarFile.add(name)` packs a file, or a folder and all that is in it;
    /// `ZipFile.write(filename)` reads the file; `ConfigParser.read(filenames)`
    /// reads each. Only a name the code set to such an object: any other
    /// object has an `add`, a `write` and a `read`. `method` is which.
    fn archive_method(&mut self, receiver: Node<'_>, args: &Args<'_>, method: &str) {
        match method {
            "add" if self.is_object(receiver, TAR) => {
                for source in self.read_target(args, 0, &["name"]) {
                    self.reading.acts.push(Act::ReadTree(source));
                }
            }
            "write" if self.is_object(receiver, ZIP) => {
                for source in self.read_target(args, 0, &["filename"]) {
                    self.reading.acts.push(Act::Read(source));
                }
            }
            "read" if self.is_object(receiver, CONFIG) => {
                if let Some(files) = args.get(0, &["filenames"]) {
                    for source in self.read_files(files) {
                        self.reading.acts.push(Act::Read(source));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether `node` is a string literal, written in one piece or in several.
fn is_string_literal(node: Node<'_>) -> bool {
    matches!(node.kind(), "string" | "concatenated_string")
}
