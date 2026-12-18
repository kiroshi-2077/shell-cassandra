// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The names `require` and `import` bind, and how the reader follows them.

use tree_sitter::Node;

use crate::analysis::{is_data_url, loads, TrackedReader};
use crate::parse::{for_each_node, text as node_text, walk, Parsed, MAX_DEPTH, MAX_TREE_DEPTH};

use super::kinds::{fresh, kind, member, module, ROOTS};
use super::{end_hashbang, parse, Reader};

impl<'s> Reader<'s> {
    pub(super) fn text(&self, node: Node<'_>) -> &'s str {
        node_text(&node, self.src)
    }

    /// What a name stands for in this code: what `require`, `import` or a
    /// destructuring bound it to, or itself.
    pub(super) fn resolve(&self, name: &str) -> String {
        self.cache
            .aliases
            .get(name)
            .cloned()
            .unwrap_or_else(|| fresh(name))
    }

    /// Whether `name`, a dotted name the reader found, is one it reads calls
    /// by: a call it knows, or a module or an object that holds them.
    pub(super) fn followed(&self, name: &str) -> bool {
        kind(name).is_some() || self.holds_calls(name)
    }

    /// Whether literal code `eval` runs shares names with this code, in a
    /// way the reader would not see: the code runs in this code's scope, so a
    /// name it binds is a name here (`eval("var m = require('fs')")`, then
    /// `m.rm(…)`), and a name this code bound is one there (`const f =
    /// require('fs')`, then `eval("f.rm(…)")`). The nested code is read
    /// apart, from a table of its own. So when it binds a name to what the
    /// reader follows other than the name stands for here, or uses a name
    /// bound here to such a thing, the line is not read. The same is asked of
    /// the code inside the nested code, at any depth; past the depth that can
    /// be read, it is yes.
    pub(super) fn shares_names(&mut self, text: &str) -> bool {
        if self.nesting >= MAX_DEPTH {
            return true;
        }
        let ended = end_hashbang(text);
        let tree = match parse(self.budget, &ended) {
            Parsed::Tree(tree) => tree,
            // Code not read may share any name.
            Parsed::Stopped => return true,
            // Code that does not parse raises before it runs a thing.
            Parsed::Error | Parsed::Failed => return false,
        };
        let root = tree.root_node();
        let mut inner = Reader::new(
            &ended,
            self.budget,
            self.cache.aliases.clone(),
            self.modules.clone(),
            self.nesting + 1,
        );
        inner.collect_aliases(root);
        let mut shares = inner.reading.deep
            || inner
                .cache
                .aliases
                .iter()
                .any(|(name, value)| *value != self.resolve(name) && inner.followed(value));
        walk(self.budget, root, |node, _, _| {
            if matches!(node.kind(), "identifier" | "shorthand_property_identifier") {
                let name = node_text(&node, &ended);
                if let Some(value) = self.cache.aliases.get(name) {
                    shares |= *value != fresh(name) && self.followed(value);
                }
            }
            !shares
        });
        if !shares {
            inner.walk_all(root);
            shares = inner.shared;
        }
        shares
    }

    pub(super) fn collect_aliases(&mut self, root: Node<'_>) {
        let mut found = Vec::new();
        for_each_node(self.budget, root, |node| match node.kind() {
            "variable_declarator" | "assignment_expression" | "import_statement" => {
                found.push(node);
            }
            _ => {}
        });
        // A name can be bound from one bound before it (`const p = fs.promises`),
        // in the order the code gives them.
        for node in found {
            match node.kind() {
                "import_statement" => self.import(node),
                "variable_declarator" => {
                    if let (Some(name), Some(value)) = (
                        node.child_by_field_name("name"),
                        node.child_by_field_name("value"),
                    ) {
                        self.bind(name, value);
                    }
                }
                _ => {
                    if let (Some(name), Some(value)) = (
                        node.child_by_field_name("left"),
                        node.child_by_field_name("right"),
                    ) {
                        self.bind(name, value);
                    }
                }
            }
        }
    }

    /// `import fs from 'fs'`, `import * as fs from 'fs'`,
    /// `import { rmSync as rm } from 'node:fs'`.
    pub(super) fn import(&mut self, node: Node<'_>) {
        let Some(source) = node.child_by_field_name("source") else {
            return;
        };
        let Some(source) = self.literal(source) else {
            return;
        };
        let module = module(&source);
        let mut cursor = node.walk();
        let clauses: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for clause in clauses {
            if clause.kind() != "import_clause" {
                continue;
            }
            let mut inner = clause.walk();
            for part in clause.named_children(&mut inner) {
                match part.kind() {
                    "identifier" => {
                        self.cache
                            .alias(self.text(part).to_string(), module.clone());
                        self.modules.insert(module.clone());
                    }
                    "namespace_import" => {
                        if let Some(name) = part.named_child(0) {
                            self.cache
                                .alias(self.text(name).to_string(), module.clone());
                            self.modules.insert(module.clone());
                        }
                    }
                    "named_imports" => {
                        let mut names = part.walk();
                        let specifiers: Vec<Node<'_>> = part.named_children(&mut names).collect();
                        for specifier in specifiers {
                            let real = specifier.child_by_field_name("name");
                            let alias = specifier.child_by_field_name("alias").or(real);
                            if let (Some(real), Some(alias)) = (real, alias) {
                                // `{ "rmSync" as r }` names the member the
                                // string spells; one the reader cannot
                                // decode is a member it cannot follow.
                                let Some(property) = self.key_name(real) else {
                                    self.reading.unread(self.text(specifier));
                                    continue;
                                };
                                let member = member(&module, &property);
                                self.cache.alias(self.text(alias).to_string(), member);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Bind what `name` (an identifier or a destructuring pattern) takes
    /// from `value`.
    pub(super) fn bind(&mut self, name: Node<'_>, value: Node<'_>) {
        let Some(from) = self.qualified(value, 0) else {
            return;
        };
        self.bind_pattern(name, &from, 0);
    }

    pub(super) fn bind_pattern(&mut self, name: Node<'_>, from: &str, level: usize) {
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return;
        }
        match name.kind() {
            "identifier" => {
                self.cache
                    .alias(self.text(name).to_string(), from.to_string());
            }
            // `{ rmSync: r = null }`: the name takes the member.
            "assignment_pattern" => {
                if let Some(left) = name.child_by_field_name("left") {
                    self.bind_pattern(left, from, level + 1);
                }
            }
            "object_pattern" => {
                let mut cursor = name.walk();
                for part in name.named_children(&mut cursor) {
                    match part.kind() {
                        "shorthand_property_identifier_pattern" => {
                            let property = self.text(part);
                            let member = member(from, property);
                            self.cache.alias(property.to_string(), member);
                        }
                        // `{ rmSync = null }`: the member, with a default for
                        // when it is not there.
                        "object_assignment_pattern" => {
                            if let Some(left) = part.child_by_field_name("left") {
                                let property = self.text(left);
                                let member = member(from, property);
                                self.cache.alias(property.to_string(), member);
                            }
                        }
                        "pair_pattern" => {
                            if let (Some(key), Some(value)) = (
                                part.child_by_field_name("key"),
                                part.child_by_field_name("value"),
                            ) {
                                match self.key_name(key) {
                                    Some(property) => {
                                        let inner = member(from, &property);
                                        self.bind_pattern(value, &inner, level + 1);
                                    }
                                    // A key only known when it runs, taken
                                    // from a module, is a member under a
                                    // name the reader cannot follow.
                                    None if self.holds_calls(from) => {
                                        self.reading.unread(self.text(part));
                                    }
                                    None => {}
                                }
                            }
                        }
                        // `{ ...rest }` of a module holds all of its members
                        // under a name that is not theirs.
                        "rest_pattern" if self.is_module(from) => {
                            self.reading.unread(self.text(name));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// The member a key of a destructuring pattern or an import names:
    /// `rmSync`, `"rmSync"`, `["rmSync"]`, ``[`rm${"Sync"}`]``, a number. A
    /// key only known when it runs (`[k]`) or a string whose escapes the
    /// reader does not decode names none.
    pub(super) fn key_name(&mut self, key: Node<'_>) -> Option<String> {
        match key.kind() {
            "string" | "template_string" => self.literal(key),
            "computed_property_name" => {
                let inner = key.named_child(0)?;
                match inner.kind() {
                    "number" => Some(self.text(inner).to_string()),
                    _ => self.value(inner, 0),
                }
            }
            // A name, a number, or a word that is one only here (`default`).
            _ => Some(self.text(key).to_string()),
        }
    }

    /// Whether `name` is a module, or a member of one that is a namespace of
    /// its own (`fs.promises`): an object a key looked up on is a call the
    /// reader looks for.
    pub(super) fn holds_calls(&self, name: &str) -> bool {
        self.is_module(name)
            || ROOTS.iter().any(|root| {
                name.strip_prefix(root)
                    .is_some_and(|rest| rest.starts_with('.'))
            })
    }

    /// `import 'data:…'`, `export * from 'data:…'`: the code in a `data:` URL
    /// runs where it is written, and is not read.
    pub(super) fn module_source(&mut self, node: Node<'_>) {
        let Some(source) = node.child_by_field_name("source") else {
            return;
        };
        let specifier = self.literal(source);
        if specifier.as_deref().is_none_or(is_data_url) {
            self.reading.unread(self.text(node));
        }
        // Code from the network, or from a file outside the workspace.
        if let Some(act) = specifier
            .as_deref()
            .and_then(|specifier| loads(specifier, self.text(node)))
        {
            self.reading.acts.push(act);
        }
    }

    /// Whether `name` is an object that holds calls the reader looks for.
    pub(super) fn is_module(&self, name: &str) -> bool {
        ROOTS.contains(&name)
            || matches!(
                name,
                "require" | "process.getBuiltinModule" | "import.meta.require"
            )
            || self.modules.contains(name)
    }
}
