// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The shape of a Perl call: its name, its qualifier and its arguments.

use tree_sitter::Node;

use crate::lang::scripting::ScriptReader;

use super::tables::MAX_ITEMS;
use super::Reader;

/// What a call is, as the grammar gives it.
pub(super) struct Shape<'t> {
    /// The name as written, with its `&` and a leading `CORE::` dropped.
    pub(super) name: String,
    /// The node of the call.
    pub(super) node: Node<'t>,
    /// The arguments, a list flattened.
    pub(super) args: Vec<Node<'t>>,
    /// The block a program is named in (`system { $p } @args`).
    pub(super) indirect: Option<Node<'t>>,
    /// Whether what is called is a value, not a name (`&$f`, `&{"x"}`).
    pub(super) dynamic: bool,
}

impl Shape<'_> {
    /// The part of the name after its last `::`.
    pub(super) fn base(&self) -> &str {
        self.name.rsplit("::").next().unwrap_or_default()
    }

    /// The part of the name before its last `::`, if it has one.
    pub(super) fn qualified(&self) -> Option<&str> {
        self.name.rsplit_once("::").map(|(module, _)| module)
    }
}

impl Reader<'_, '_> {
    /// The arguments of a call node: a list or a parenthesized list
    /// flattened, comments left out.
    pub(super) fn items<'t>(&self, node: Node<'t>) -> Vec<Node<'t>> {
        let mut found = Vec::new();
        let mut stack = vec![node];
        while let Some(next) = stack.pop() {
            if !self.budget.walk(1) || found.len() > MAX_ITEMS {
                break;
            }
            match next.kind() {
                "list_expression" | "parenthesized_expression" => {
                    let mut cursor = next.walk();
                    let children: Vec<Node<'t>> = next.named_children(&mut cursor).collect();
                    stack.extend(children.into_iter().rev());
                }
                "comment" => {}
                _ => found.push(next),
            }
        }
        found
    }

    /// What `node` is as a call, if it is one.
    pub(super) fn shape<'t>(&self, node: Node<'t>) -> Option<Shape<'t>> {
        let (function, args, indirect) = match node.kind() {
            "function_call_expression" | "ambiguous_function_call_expression" => {
                let function = node.child_by_field_name("function")?;
                let args = node
                    .child_by_field_name("arguments")
                    .map(|arguments| self.items(arguments))
                    .unwrap_or_default();
                let mut cursor = node.walk();
                let indirect = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "indirect_object");
                (function, args, indirect)
            }
            "func1op_call_expression" | "func0op_call_expression" => {
                let function = node.child_by_field_name("function")?;
                let mut cursor = node.walk();
                let children: Vec<Node<'t>> = node.named_children(&mut cursor).collect();
                let args = children
                    .into_iter()
                    .flat_map(|child| self.items(child))
                    .collect();
                (function, args, None)
            }
            _ => return None,
        };
        Some(self.shape_of(node, function, args, indirect))
    }

    pub(super) fn shape_of<'t>(
        &self,
        node: Node<'t>,
        function: Node<'t>,
        args: Vec<Node<'t>>,
        indirect: Option<Node<'t>>,
    ) -> Shape<'t> {
        let written = self.text(function).trim();
        let name = written.trim_start_matches('&');
        let name = name.strip_prefix("::").unwrap_or(name);
        let name = name.strip_prefix("main::").unwrap_or(name);
        let name = name
            .strip_prefix("CORE::")
            .filter(|rest| !rest.starts_with("GLOBAL::"))
            .unwrap_or(name);
        // `&foo` names a sub; `&$f` and `&{"x"}` hold what they call.
        let dynamic = function
            .named_child(0)
            .is_some_and(|inner| inner.kind() != "varname" || inner.named_child_count() > 0);
        Shape {
            name: name.to_string(),
            node,
            args,
            indirect,
            dynamic,
        }
    }
}
