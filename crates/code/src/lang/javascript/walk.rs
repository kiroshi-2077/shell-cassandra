// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The walk over the syntax tree and the names each node uses.

use tree_sitter::Node;

use crate::analysis::TrackedReader;
use crate::parse::{walk, Ancestor};

use super::kinds::{kind, readable_member, Kind, ROOTS};
use super::Reader;

impl Reader<'_> {
    /// Read every node under `root`, once the names `require`, `import` and
    /// destructuring bound are known. The walk stops once the code is found
    /// to nest too deeply to read: the line is unreadable whatever else is
    /// in it.
    pub(super) fn walk_all(&mut self, root: Node<'_>) {
        self.collect_constants(root);
        self.cache.forget();
        self.cache.walking = true;
        walk(self.budget, root, |node, field, above| {
            // A name written with an escape (`\u0072mSync`) is the name it
            // spells; the reader does not decode it, so it follows none.
            if node.kind().ends_with("identifier") && self.text(node).contains('\\') {
                self.reading.unread(self.text(node));
            }
            match node.kind() {
                "import_statement" | "export_statement" => self.module_source(node),
                "call_expression" | "new_expression" => {
                    self.member_definition(node);
                    self.call(node, field, above);
                }
                "assignment_expression" | "augmented_assignment_expression" => {
                    self.member_assignment(node);
                    self.environment_assignment(node);
                }
                "member_expression"
                | "identifier"
                | "shorthand_property_identifier"
                | "subscript_expression" => self.reference(node, field, above),
                // `with (require('fs')) rmSync(…)`: every name in the block
                // may be a member of the object.
                "with_statement" => self.reading.unread(self.text(node)),
                _ => {}
            }
            if node.kind() == "subscript_expression" {
                self.subscript(node);
            }
            !self.reading.deep
        });
    }

    /// Whether a module is put where the reader loses it: anywhere but as the
    /// object of a member (`fs.rmSync`), the value of a name it records
    /// (`const fs = require('fs')`, also in a chain or a destructuring), a
    /// name being set, `typeof`, or a statement of its own. Handed to a call,
    /// held in an array or an object, returned or looped over it may come
    /// back under a name the reader does not follow (`(f =>
    /// f.rmSync(…))(require('fs'))`).
    pub(super) fn escapes<'t>(
        &self,
        node: Node<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) -> bool {
        let mut field = field;
        let mut at = above.len();
        while let Some(parent) = at.checked_sub(1).and_then(|index| above.get(index)) {
            let is = |name: &str| field == Some(name);
            let names = |parent: &Ancestor<'t>, side: &str| {
                parent
                    .node
                    .child_by_field_name(side)
                    .is_some_and(|name| matches!(name.kind(), "identifier" | "object_pattern"))
            };
            match parent.node.kind() {
                "parenthesized_expression" | "await_expression" => {
                    field = parent.field;
                    at -= 1;
                }
                "member_expression" | "subscript_expression" => return !is("object"),
                "expression_statement" => return false,
                "variable_declarator" => return !(is("value") && names(parent, "name")),
                "assignment_expression" => {
                    return !(is("left") || (is("right") && names(parent, "left")));
                }
                "unary_expression" => return !self.text(parent.node).starts_with("typeof"),
                _ => return true,
            }
        }
        let _ = node;
        false
    }

    /// The value of the property `key` of an object literal.
    pub(super) fn property<'t>(&mut self, object: Node<'t>, key: &str) -> Option<Node<'t>> {
        let mut cursor = object.walk();
        let pairs: Vec<Node<'t>> = object.named_children(&mut cursor).collect();
        pairs.into_iter().find_map(|pair| {
            let name = pair.child_by_field_name("key")?;
            let name = match name.kind() {
                "property_identifier" => self.text(name).to_string(),
                _ => self.literal(name)?,
            };
            (pair.kind() == "pair" && name == key)
                .then(|| pair.child_by_field_name("value"))
                .flatten()
        })
    }

    /// A name or property used without being called: an alias of a call the
    /// reader cannot follow, or a module put where it is lost.
    pub(super) fn reference<'t>(
        &mut self,
        node: Node<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) {
        let Some(parent) = above.last() else {
            return;
        };
        let is = |name: &str| field == Some(name);
        let skipped = match parent.node.kind() {
            "call_expression" => is("function"),
            "new_expression" => is("constructor"),
            "member_expression" => is("property"),
            "variable_declarator" => is("name"),
            // A name a pattern or a parameter list sets is not a use of it.
            "pair_pattern" | "assignment_pattern" | "catch_clause" => {
                is("value") || is("left") || is("parameter")
            }
            "array_pattern" | "rest_pattern" => true,
            // What an `import` binds.
            "import_clause" | "namespace_import" | "import_specifier" => true,
            "assignment_expression" => is("left") && node.kind() != "member_expression",
            "function_declaration"
            | "function_expression"
            | "class_declaration"
            | "formal_parameters"
            | "pair"
            | "object_pattern"
            | "arrow_function" => {
                is("name") || is("alias") || is("key") || is("left") || is("parameter")
            }
            _ => false,
        };
        if skipped {
            return;
        }
        let Some(name) = self.qualified(node, 0) else {
            return;
        };
        // `$` of execa is called as it is, and `$.sync` is the call the
        // reader looks at: the object it is a member of is not the call.
        // The same for `cross-spawn`, which is itself a call and has `spawn`
        // and `sync` members: `spawn.sync(…)` is read as the call it is. Not
        // so for any other member of a function (`spawn.call(null, 'rm')`,
        // `.apply`, `.bind`): the program it starts is not read.
        if matches!(
            name.as_str(),
            "cross-spawn" | "cross-spawn.default" | "execa.$"
        ) && parent.node.kind() == "member_expression"
            && is("object")
            && parent
                .node
                .child_by_field_name("property")
                .is_some_and(|property| readable_member(&name, self.text(property)))
        {
            return;
        }
        if kind(&name).is_some_and(|kind| kind != Kind::Require)
            || (self.is_module(&name) && self.escapes(node, field, above))
        {
            self.reading.unread(self.text(node));
        }
    }

    /// `fs[name](…)`: a member looked up by a name only known when it runs,
    /// on an object whose members delete, write and run.
    pub(super) fn subscript(&mut self, node: Node<'_>) {
        let (Some(object), Some(index)) = (
            node.child_by_field_name("object"),
            node.child_by_field_name("index"),
        ) else {
            return;
        };
        if self.literal(index).is_some() {
            return;
        }
        let Some(name) = self.qualified(object, 0) else {
            return;
        };
        if ROOTS.contains(&name.as_str()) {
            self.reading.unread(self.text(node));
        }
    }
}
