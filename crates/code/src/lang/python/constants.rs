// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The strings, objects and names the Python code binds, found before the walk.

use std::collections::HashMap;

use tree_sitter::Node;

use crate::analysis::TrackedReader;
use crate::parse::{chain_end, chain_ends, for_each_node, Parsed, MAX_DEPTH};

use super::args::Args;
use super::kinds::{kind, Kind};
use super::tables::{CONFIG, PATH, TAR, ZIP};
use super::{parse, translate_newlines, Reader};

impl Reader<'_> {
    /// Note each string a name is set to anywhere in the code, for the reads
    /// of files ([`Self::read_target`]): by an assignment, or by a loop over
    /// strings written out, or a folder it is somewhere under (`for p in
    /// Path(d).glob('*')`). Every string is noted, up to a number of bytes in
    /// all and a length for each ([`Constants`]): a name set to more, or to
    /// a string built from one of those, is dropped, and a read of it is
    /// code the reader does not follow. A name grown in place (`k += …`) is
    /// dropped too. Whatever else the name is set to adds none. The names
    /// the code sets to an archive or a config parser are noted here as well.
    pub(super) fn collect_constants(&mut self, root: Node<'_>) {
        // Every way a name is bound other than the ones read below as a
        // string it is set to: those names are not worked out whole.
        let mut all = Vec::new();
        let mut loose = Vec::new();
        if self.bindings(root, false, &mut all, &mut loose) {
            self.constants.everything();
        }
        self.bound.extend(all);
        for name in loose {
            self.constants.mark(&name);
        }
        let mut found = Vec::new();
        for_each_node(self.budget, root, |node| match node.kind() {
            "assignment"
            | "named_expression"
            | "for_statement"
            | "for_in_clause"
            | "augmented_assignment"
            | "as_pattern" => {
                found.push(node);
            }
            _ => {}
        });
        let ends = chain_ends(&found, "assignment");
        self.run_constant_rounds(|reader| reader.note_round(&found, &ends));
    }

    /// One round of noting the strings the names are set to ([`Self::collect_constants`]).
    pub(super) fn note_round<'t>(&mut self, found: &[Node<'t>], ends: &HashMap<usize, Node<'t>>) {
        self.cache.constants_on = true;
        for &node in found {
            if node.kind() == "as_pattern" {
                // `with tarfile.open(…) as t`.
                let alias = node
                    .child_by_field_name("alias")
                    .and_then(|alias| alias.named_child(0));
                if let (Some(value), Some(alias)) = (node.named_child(0), alias) {
                    self.note_object(value, alias);
                }
                continue;
            }
            let looped = matches!(node.kind(), "for_statement" | "for_in_clause");
            let (name, value) = match node.kind() {
                "named_expression" => (
                    node.child_by_field_name("name"),
                    node.child_by_field_name("value"),
                ),
                _ => (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ),
            };
            let (Some(name), Some(mut value)) = (name, value) else {
                continue;
            };
            if name.kind() != "identifier" {
                continue;
            }
            let target = name;
            let name = self.text(name);
            if node.kind() == "augmented_assignment" {
                // `k += '/id_rsa'`: a string the reader does not work out.
                self.constants.mark(name);
                self.constants.drop_name(name);
                continue;
            }
            // `a = b = 'x'` sets `a` to the string too.
            value = chain_end(value, "assignment", ends);
            if !looped {
                self.note_object(value, target);
            }
            self.constants.lost = false;
            let mut values = Vec::new();
            let mut folder = None;
            // Whether every value the name is set to is a string the reader
            // gives whole (or a folder it stands for a path below).
            let mut whole = true;
            if !looped {
                for parts in self.all_parts(&[value]) {
                    whole &= parts.whole;
                    values.extend(parts.value());
                }
            } else if matches!(value.kind(), "list" | "tuple" | "set") {
                // `for f in ['a', 'b']`: each in turn.
                let mut cursor = value.walk();
                let items: Vec<Node<'_>> = value.named_children(&mut cursor).collect();
                for item in items {
                    if item.kind() == "comment" {
                        continue;
                    }
                    for parts in self.all_parts(&[item]) {
                        whole &= parts.whole;
                        values.extend(parts.value());
                    }
                }
            } else {
                self.constants.begin();
                folder = self.listed_under(value, 0);
                // A folder that is one of several is not one.
                self.constants.lost |= self.constants.pending();
                self.constants.begin();
                whole = folder.is_some();
            }
            if std::mem::take(&mut self.constants.lost) {
                self.constants.mark(name);
                self.constants.drop_name(name);
                continue;
            }
            if !whole {
                self.constants.mark(name);
            }
            for value in values {
                self.constants.note(name, value);
            }
            if let Some(folder) = folder {
                self.constants.note_folder(name, folder);
            }
        }
        self.cache.constants_on = false;
    }

    /// The names a binding pattern sets: `x`, `x, y`, `(x, y)`, `[x, *y]`,
    /// `**kw`, an `as` target. What is assigned to an attribute or an item
    /// binds no name.
    pub(super) fn pattern_names(&self, node: Node<'_>, out: &mut Vec<String>) {
        match node.kind() {
            "identifier" => out.push(self.text(node).to_string()),
            "typed_parameter" => {
                if let Some(first) = node.named_child(0) {
                    self.pattern_names(first, out);
                }
            }
            "default_parameter" | "typed_default_parameter" => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.pattern_names(name, out);
                }
            }
            "pattern_list"
            | "tuple_pattern"
            | "list_pattern"
            | "list_splat_pattern"
            | "dictionary_splat_pattern"
            | "parenthesized_expression"
            | "as_pattern_target"
            | "tuple"
            | "list"
            | "expression_list"
            | "parameters"
            | "delete_statement"
            | "lambda_parameters" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.pattern_names(child, out);
                }
            }
            _ => {}
        }
    }

    /// Every name `root` binds, and, of those, the ones that are not set to
    /// a string the reader can work out whole (`loose`): an unpacking, an
    /// `as`, a parameter, a `def`, a `class`, a `del`, a `case` pattern, and
    /// everything the literal code that `exec` and `eval` run binds, at any
    /// depth, since it runs in this code's names. A name set by plain
    /// assignment, a walrus, a `for` or an augmented assignment is left to
    /// [`Self::note_round`], which reads what it is set to. `nested` is set
    /// for code inside `exec`: there every name is loose. Whether the code
    /// nests too deeply to list them.
    pub(super) fn bindings(
        &mut self,
        root: Node<'_>,
        nested: bool,
        all: &mut Vec<String>,
        loose: &mut Vec<String>,
    ) -> bool {
        let mut found = Vec::new();
        for_each_node(self.budget, root, |node| match node.kind() {
            "assignment"
            | "named_expression"
            | "for_statement"
            | "for_in_clause"
            | "augmented_assignment"
            | "as_pattern"
            | "parameters"
            | "lambda_parameters"
            | "function_definition"
            | "class_definition"
            | "delete_statement"
            | "case_pattern"
            | "call"
            | "exec_statement" => {
                found.push(node);
            }
            _ => {}
        });
        let mut deep = false;
        for node in found {
            let mut names = Vec::new();
            // Whether the names are read by `note_round` when they are one
            // identifier.
            let mut read = false;
            match node.kind() {
                "assignment" => {
                    // `x: int` binds nothing.
                    if node.child_by_field_name("right").is_none() {
                        continue;
                    }
                    if let Some(left) = node.child_by_field_name("left") {
                        self.pattern_names(left, &mut names);
                        read = left.kind() == "identifier";
                    }
                    if node
                        .child_by_field_name("right")
                        .is_some_and(|right| right.kind() == "lambda")
                    {
                        self.callables.extend(names.iter().cloned());
                    }
                }
                "named_expression" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        self.pattern_names(name, &mut names);
                        read = true;
                    }
                }
                "for_statement" | "for_in_clause" => {
                    if let Some(left) = node.child_by_field_name("left") {
                        self.pattern_names(left, &mut names);
                        read = left.kind() == "identifier";
                    }
                }
                "augmented_assignment" => {
                    if let Some(left) = node.child_by_field_name("left") {
                        self.pattern_names(left, &mut names);
                        read = true;
                    }
                }
                "as_pattern" => {
                    if let Some(alias) = node.child_by_field_name("alias") {
                        self.pattern_names(alias, &mut names);
                    }
                }
                "parameters" | "lambda_parameters" | "delete_statement" => {
                    self.pattern_names(node, &mut names);
                }
                "function_definition" | "class_definition" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        self.pattern_names(name, &mut names);
                        self.callables.extend(names.iter().cloned());
                        if node.kind() == "function_definition" {
                            self.methods.extend(names.iter().cloned());
                        }
                    }
                }
                "case_pattern" => {
                    // A capture pattern, and a name of a class in one.
                    for_each_node(self.budget, node, |inner| {
                        if inner.kind() == "identifier" {
                            names.push(self.text(inner).to_string());
                        }
                    });
                }
                "call" | "exec_statement" => {
                    deep |= self.nested_bindings(node, all, loose);
                    continue;
                }
                _ => {}
            }
            all.extend(names.iter().cloned());
            if nested || !read {
                loose.extend(names);
            }
        }
        deep
    }

    /// The names bound by literal code that the call (or Python 2's `exec`
    /// statement) `node` runs in this code's names, at any depth. Whether the
    /// nesting is too deep to list them.
    pub(super) fn nested_bindings(
        &mut self,
        node: Node<'_>,
        all: &mut Vec<String>,
        loose: &mut Vec<String>,
    ) -> bool {
        let mut code = Vec::new();
        if node.kind() == "exec_statement" {
            code.extend(node.child_by_field_name("code"));
        } else {
            let Some(function) = node.child_by_field_name("function") else {
                return false;
            };
            let args = Args::read(node, self.src);
            let name = self.qualified(function, 0);
            match name.as_deref().and_then(kind) {
                Some(Kind::Eval) => code.extend(args.get(0, &["source", "object"])),
                Some(Kind::Code) => {
                    code.extend(args.get(0, &["stmt", "statement", "command", "expression"]));
                    code.extend(args.get(1, &["setup"]));
                }
                _ => return false,
            }
        }
        let mut deep = false;
        for piece in code {
            if !matches!(piece.kind(), "string" | "concatenated_string") {
                continue;
            }
            let Some(text) = self.value(piece, 0) else {
                continue;
            };
            if self.nesting + 1 >= MAX_DEPTH {
                deep = true;
                continue;
            }
            let translated = translate_newlines(&text);
            let tree = match parse(self.budget, &translated) {
                Parsed::Tree(tree) => tree,
                // Code not read may bind any name.
                Parsed::Stopped => {
                    deep = true;
                    continue;
                }
                // Code that does not parse raises before it runs a thing.
                Parsed::Error | Parsed::Failed => continue,
            };
            let inner_root = tree.root_node();
            let mut inner = Reader::new(
                &translated,
                self.budget,
                self.cache.aliases.clone(),
                self.modules.clone(),
                self.nesting + 1,
            );
            let mut inner_all = Vec::new();
            let mut inner_loose = Vec::new();
            deep |= inner.bindings(inner_root, true, &mut inner_all, &mut inner_loose);
            self.callables.extend(inner.callables);
            self.methods.extend(inner.methods);
            // Every name the nested code binds is one of this code's.
            all.extend(inner_all);
            loose.extend(inner_loose);
        }
        deep
    }

    /// `name = tarfile.open(…)`, `with zipfile.ZipFile(…) as name`: `name`
    /// stands for an archive or a config parser, whose methods read files.
    pub(super) fn note_object(&mut self, value: Node<'_>, name: Node<'_>) {
        if name.kind() != "identifier" {
            return;
        }
        let mut class = 0;
        if self.path_like(value, 0) {
            class |= PATH;
        }
        if value.kind() == "call" {
            if let Some(function) = value.child_by_field_name("function") {
                class |= self.class_of(function);
            }
        }
        if class != 0 {
            *self.objects.entry(self.text(name).to_string()).or_default() |= class;
        }
    }

    /// Whether `node` is a `pathlib` path: `Path(…)`, `Path.home()`, a name
    /// the code set to one, and what a path's own methods and `/` make of it.
    /// A method such as `open` of any other object is not known to open a
    /// file.
    pub(super) fn path_like(&mut self, node: Node<'_>, level: usize) -> bool {
        if level > 8 {
            return false;
        }
        match node.kind() {
            "parenthesized_expression" => node
                .named_child(0)
                .is_some_and(|inner| self.path_like(inner, level + 1)),
            "identifier" => self
                .objects
                .get(self.text(node))
                .is_some_and(|classes| classes & PATH != 0),
            "call" => {
                let Some(function) = node.child_by_field_name("function") else {
                    return false;
                };
                if self.class_of(function) & PATH != 0 {
                    return true;
                }
                let method = function
                    .child_by_field_name("attribute")
                    .map(|attribute| self.text(attribute));
                let object = function.child_by_field_name("object");
                match (method, object) {
                    (
                        Some(
                            "joinpath" | "with_name" | "with_suffix" | "with_stem" | "resolve"
                            | "absolute" | "expanduser",
                        ),
                        Some(object),
                    ) => self.path_like(object, level + 1),
                    _ => false,
                }
            }
            "binary_operator" => {
                let slash = node
                    .child_by_field_name("operator")
                    .is_some_and(|operator| self.text(operator) == "/");
                slash
                    && node
                        .child_by_field_name("left")
                        .is_some_and(|left| self.path_like(left, level + 1))
            }
            "attribute" => {
                node.child_by_field_name("attribute")
                    .is_some_and(|attribute| self.text(attribute) == "parent")
                    && node
                        .child_by_field_name("object")
                        .is_some_and(|object| self.path_like(object, level + 1))
            }
            _ => false,
        }
    }

    /// What the call of `function` makes: `TAR`, `ZIP`, `CONFIG`, `PATH`, or
    /// none.
    pub(super) fn class_of(&mut self, function: Node<'_>) -> u8 {
        match self.qualified(function, 0).as_deref() {
            Some(
                "pathlib.Path"
                | "pathlib.PurePath"
                | "pathlib.PosixPath"
                | "pathlib.PurePosixPath"
                | "pathlib.Path.home"
                | "pathlib.Path.cwd",
            ) => PATH,
            Some("tarfile.open") => TAR,
            Some(name) if name.starts_with("tarfile.TarFile") => TAR,
            Some("zipfile.ZipFile" | "zipfile.PyZipFile") => ZIP,
            Some(
                "configparser.ConfigParser"
                | "configparser.RawConfigParser"
                | "configparser.SafeConfigParser"
                | "ConfigParser.ConfigParser"
                | "ConfigParser.RawConfigParser"
                | "ConfigParser.SafeConfigParser",
            ) => CONFIG,
            _ => 0,
        }
    }

    /// Whether `receiver` is an archive or a config parser of the `class`.
    pub(super) fn is_object(&mut self, receiver: Node<'_>, class: u8) -> bool {
        match receiver.kind() {
            "identifier" => self
                .objects
                .get(self.text(receiver))
                .is_some_and(|classes| classes & class != 0),
            "call" => receiver
                .child_by_field_name("function")
                .is_some_and(|function| self.class_of(function) & class != 0),
            _ => false,
        }
    }

    /// The folder that what `node` lists is under, when the code gives it:
    /// `Path(d).glob(…)`, `.rglob(…)`, `.iterdir()` and `glob.glob(d + '/*')`
    /// list paths that start with it, so a name a loop sets to each is a path
    /// somewhere below the folder. `sorted(…)`, `list(…)` and the like are
    /// looked through.
    pub(super) fn listed_under(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        if level > 8 || node.kind() != "call" {
            return None;
        }
        let function = node.child_by_field_name("function")?;
        let args = Args::read(node, self.src);
        let name = self.qualified(function, 0);
        match name.as_deref() {
            Some("sorted" | "list" | "tuple" | "set" | "reversed" | "iter" | "enumerate") => {
                let inner = args.positional.first().copied()?;
                return self.listed_under(inner, level + 1);
            }
            Some("glob.glob" | "glob.iglob") => {
                let pattern = args.get(0, &["pathname"])?;
                let parts = self.parts(pattern, 0);
                let end = parts.text.rfind('/')? + 1;
                return Some(parts.text[..end].to_string());
            }
            _ => {}
        }
        let method = function.child_by_field_name("attribute")?;
        if !matches!(self.text(method), "glob" | "rglob" | "iterdir") {
            return None;
        }
        let receiver = function.child_by_field_name("object")?;
        let parts = self.parts(receiver, 0);
        let end = parts.text.rfind('/').map_or(0, |at| at + 1);
        match parts.whole {
            // The folder itself.
            true if parts.text.ends_with('/') => Some(parts.text),
            true => Some(format!("{}/", parts.text)),
            false if end > 0 => Some(parts.text[..end].to_string()),
            false => None,
        }
    }
}
