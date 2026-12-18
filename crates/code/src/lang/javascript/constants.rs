// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The strings and names the JavaScript code binds, found before the walk.

use std::collections::HashMap;

use tree_sitter::Node;

use crate::analysis::TrackedReader;
use crate::parse::{chain_end, chain_ends, for_each_node, Parsed, MAX_DEPTH};

use super::args::{is_function, record, Args};
use super::kinds::{kind, Kind, GLOBAL, THIS};
use super::{end_hashbang, parse, Reader};

/// The names one node binds, for [`Reader::bindings`].
#[derive(Default)]
struct Bound {
    names: Vec<String>,
    /// Whether the name is read by `note_round` when it is one identifier.
    read: bool,
    /// Whether the name is set to a function.
    callable: bool,
}

impl Reader<'_> {
    /// Note each string a name is set to anywhere in the code, for the reads
    /// of files ([`Self::read_target`]): by an assignment, or by a loop over
    /// strings written out. Every string is noted, up to a number of bytes in
    /// all and a length for each ([`Constants`]): a name set to more, or to a
    /// string built from one of those, is dropped, and a read of it is code
    /// the reader does not follow. A name grown in place (`k += …`) is
    /// dropped too. Whatever else the name is set to adds none.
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
            "variable_declarator"
            | "assignment_expression"
            | "augmented_assignment_expression"
            | "for_in_statement" => {
                found.push(node);
            }
            _ => {}
        });
        let ends = chain_ends(&found, "assignment_expression");
        self.run_constant_rounds(|reader| reader.note_round(&found, &ends));
    }

    /// One round of noting the strings the names are set to
    /// ([`Self::collect_constants`]).
    pub(super) fn note_round<'t>(&mut self, found: &[Node<'t>], ends: &HashMap<usize, Node<'t>>) {
        self.cache.constants_on = true;
        for &node in found {
            let looped = node.kind() == "for_in_statement";
            let (name, value) = if node.kind() == "variable_declarator" {
                (
                    node.child_by_field_name("name"),
                    node.child_by_field_name("value"),
                )
            } else {
                (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                )
            };
            let (Some(mut name), Some(mut value)) = (name, value) else {
                continue;
            };
            // `(x) = …`
            while name.kind() == "parenthesized_expression" {
                let Some(inner) = name.named_child(0) else {
                    break;
                };
                name = inner;
            }
            if name.kind() != "identifier" {
                continue;
            }
            let name = self.text(name);
            if node.kind() == "augmented_assignment_expression" {
                // `k += '/id_rsa'`: a string the reader does not work out.
                self.constants.mark(name);
                self.constants.drop_name(name);
                continue;
            }
            // `a = b = 'x'` sets `a` to the string too.
            value = chain_end(value, "assignment_expression", ends);
            self.constants.lost = false;
            let mut values = Vec::new();
            // Whether every value the name is set to is a string the reader
            // gives whole.
            let mut whole = true;
            if !looped {
                for parts in self.all_parts(&[value]) {
                    whole &= parts.whole;
                    values.extend(parts.value());
                }
            } else if value.kind() == "array" {
                // `for (const f of ['a', 'b'])`: each in turn.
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
                whole = false;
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
        }
        self.cache.constants_on = false;
    }

    /// The names a binding pattern sets: `x`, `[x, ...y]`, `{ a: x, ...r }`,
    /// `{ x = 1 }`, the parameters of a function. What is assigned to a
    /// property or an element binds no name.
    pub(super) fn pattern_names(&self, node: Node<'_>, out: &mut Vec<String>) {
        match node.kind() {
            "identifier" | "shorthand_property_identifier_pattern" => {
                out.push(self.text(node).to_string());
            }
            "pair_pattern" => {
                if let Some(value) = node.child_by_field_name("value") {
                    self.pattern_names(value, out);
                }
            }
            "assignment_pattern" | "object_assignment_pattern" => {
                if let Some(left) = node.child_by_field_name("left") {
                    self.pattern_names(left, out);
                }
            }
            "object_pattern"
            | "array_pattern"
            | "rest_pattern"
            | "parenthesized_expression"
            | "formal_parameters" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.pattern_names(child, out);
                }
            }
            _ => {}
        }
    }

    /// Every name `root` binds, and, of those, the ones that are not set to
    /// a string the reader can work out whole (`loose`): an unpacking, a
    /// parameter, a `catch`, a function or a class, an increment, a property
    /// of the global object, and everything the literal code that `eval` runs
    /// binds, at any depth, since it runs in this code's scope. A name set by
    /// a plain declaration, assignment, `for` or augmented assignment is left
    /// to [`Self::note_round`], which reads what it is set to. `nested` is
    /// set for code inside `eval`: there every name is loose. Whether the
    /// code nests too deeply to list them.
    pub(super) fn bindings(
        &mut self,
        root: Node<'_>,
        nested: bool,
        all: &mut Vec<String>,
        loose: &mut Vec<String>,
    ) -> bool {
        let mut found = Vec::new();
        for_each_node(self.budget, root, |node| match node.kind() {
            "variable_declarator"
            | "assignment_expression"
            | "augmented_assignment_expression"
            | "for_in_statement"
            | "update_expression"
            | "formal_parameters"
            | "arrow_function"
            | "catch_clause"
            | "function_declaration"
            | "generator_function_declaration"
            | "function_expression"
            | "generator_function"
            | "class_declaration"
            | "class"
            | "method_definition"
            | "pair"
            | "call_expression" => {
                found.push(node);
            }
            _ => {}
        });
        let mut deep = false;
        for node in found {
            let Some(mut bound) = self.bound_by(node, all, loose, &mut deep) else {
                continue;
            };
            if bound.callable {
                self.callables.extend(bound.names.iter().cloned());
            }
            record(&mut bound.names, all, loose, nested, bound.read);
        }
        deep
    }

    /// What one node of [`Self::bindings`] binds, or nothing when it binds
    /// no name a read can see (the methods and calls it notes on the way).
    /// `deep` is set when a name set on the global object may be any name.
    fn bound_by(
        &mut self,
        node: Node<'_>,
        all: &mut Vec<String>,
        loose: &mut Vec<String>,
        deep: &mut bool,
    ) -> Option<Bound> {
        let mut bound = Bound::default();
        match node.kind() {
            "variable_declarator" => self.declarator_bound(node, &mut bound)?,
            "assignment_expression" | "augmented_assignment_expression" => {
                self.assignment_bound(node, &mut bound, deep);
            }
            "for_in_statement" => {
                if let Some(left) = node.child_by_field_name("left") {
                    self.pattern_names(left, &mut bound.names);
                    bound.read = left.kind() == "identifier";
                }
            }
            "update_expression" => {
                if let Some(argument) = node.child_by_field_name("argument") {
                    self.pattern_names(argument, &mut bound.names);
                }
            }
            "formal_parameters" => self.pattern_names(node, &mut bound.names),
            "arrow_function" | "catch_clause" => {
                if let Some(parameter) = node.child_by_field_name("parameter") {
                    self.pattern_names(parameter, &mut bound.names);
                }
            }
            "function_declaration"
            | "generator_function_declaration"
            | "function_expression"
            | "generator_function"
            | "class_declaration"
            | "class" => self.declared_bound(node, &mut bound),
            "method_definition" | "pair" => {
                self.note_method(node);
                return None;
            }
            "call_expression" => {
                *deep |= self.call_bindings(node, all, loose);
                return None;
            }
            _ => {}
        }
        Some(bound)
    }

    /// The names a declarator binds, or nothing for `let x;`, which binds
    /// nothing a read can see.
    fn declarator_bound(&mut self, node: Node<'_>, bound: &mut Bound) -> Option<()> {
        node.child_by_field_name("value")?;
        if let Some(name) = node.child_by_field_name("name") {
            self.pattern_names(name, &mut bound.names);
            bound.read = name.kind() == "identifier";
        }
        bound.callable = node
            .child_by_field_name("value")
            .is_some_and(|value| is_function(value.kind()));
        Some(())
    }

    /// The names an assignment sets, `deep` set when it sets any global name.
    fn assignment_bound(&mut self, node: Node<'_>, bound: &mut Bound, deep: &mut bool) {
        if let Some(left) = node.child_by_field_name("left") {
            let mut plain = left;
            while plain.kind() == "parenthesized_expression" {
                let Some(inner) = plain.named_child(0) else {
                    break;
                };
                plain = inner;
            }
            self.pattern_names(left, &mut bound.names);
            bound.read = plain.kind() == "identifier";
            // `globalThis.x = …`, `this.x = …`: the global `x`;
            // `globalThis[k] = …` is any name.
            if let (Some(object), true) = (
                left.child_by_field_name("object"),
                matches!(left.kind(), "member_expression" | "subscript_expression"),
            ) {
                let global = self
                    .qualified(object, 0)
                    .is_some_and(|name| name == GLOBAL || name == THIS);
                if global && left.kind() == "subscript_expression" {
                    *deep = true;
                } else if let (true, Some(property)) =
                    (global, left.child_by_field_name("property"))
                {
                    bound.names.push(self.text(property).to_string());
                }
            }
        }
        bound.callable = node
            .child_by_field_name("right")
            .is_some_and(|value| is_function(value.kind()));
    }

    /// The name a function or class declares, noted as callable (and as a
    /// method, for a function).
    fn declared_bound(&mut self, node: Node<'_>, bound: &mut Bound) {
        if let Some(name) = node.child_by_field_name("name") {
            self.pattern_names(name, &mut bound.names);
            self.callables.extend(bound.names.iter().cloned());
            if node.kind().contains("function") {
                self.methods.extend(bound.names.iter().cloned());
            }
        }
    }

    /// Note the name of `{ run() {} }`, a class's method, or `{ run: () => 1 }`.
    fn note_method(&mut self, node: Node<'_>) {
        let function = node.kind() == "method_definition"
            || node
                .child_by_field_name("value")
                .is_some_and(|value| is_function(value.kind()));
        if let (true, Some(key)) = (
            function,
            node.child_by_field_name("name")
                .or_else(|| node.child_by_field_name("key")),
        ) {
            self.methods.insert(self.text(key).to_string());
        }
    }

    /// What a call binds, and whether it hands the global object over.
    fn call_bindings(
        &mut self,
        node: Node<'_>,
        all: &mut Vec<String>,
        loose: &mut Vec<String>,
    ) -> bool {
        let mut deep = self.nested_bindings(node, all, loose);
        // The global object handed to a call (`Object.assign(
        // globalThis, {…})`) may have any name set on it.
        let args = Args::read(node);
        for argument in args.positional {
            deep |= self
                .qualified(argument, 0)
                .is_some_and(|name| name == GLOBAL);
        }
        deep
    }

    /// The names bound by literal code that the call `node` runs in this
    /// code's scope (`eval('x = 1')`), at any depth. Whether the nesting is
    /// too deep to list them.
    pub(super) fn nested_bindings(
        &mut self,
        node: Node<'_>,
        all: &mut Vec<String>,
        loose: &mut Vec<String>,
    ) -> bool {
        let Some(function) = node.child_by_field_name("function") else {
            return false;
        };
        let name = self.qualified(function, 0);
        if name.as_deref().and_then(kind) != Some(Kind::Eval) {
            return false;
        }
        let args = Args::read(node);
        let Some(piece) = args.get(0).filter(|piece| piece.kind() == "string") else {
            return false;
        };
        let Some(text) = self.value(piece, 0) else {
            return false;
        };
        if self.nesting + 1 >= MAX_DEPTH {
            return true;
        }
        let ended = end_hashbang(&text);
        let tree = match parse(self.budget, &ended) {
            Parsed::Tree(tree) => tree,
            // Code not read may bind any name.
            Parsed::Stopped => return true,
            // Code that does not parse raises before it runs a thing.
            Parsed::Error | Parsed::Failed => return false,
        };
        let inner_root = tree.root_node();
        let mut inner = Reader::new(
            &ended,
            self.budget,
            self.cache.aliases.clone(),
            self.modules.clone(),
            self.nesting + 1,
        );
        let mut inner_all = Vec::new();
        let mut inner_loose = Vec::new();
        let deep = inner.bindings(inner_root, true, &mut inner_all, &mut inner_loose);
        self.callables.extend(inner.callables);
        self.methods.extend(inner.methods);
        // Every name the nested code binds is one of this code's.
        all.extend(inner_all);
        loose.extend(inner_loose);
        deep
    }
}
