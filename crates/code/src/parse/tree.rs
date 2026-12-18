//! Non-recursive AST traversal, assignment-chain lookup, and source slicing.

use std::collections::HashMap;

use tree_sitter::Node;

use super::Budget;

/// A node above the one a [`walk`] is at, and the field it fills in its own
/// parent.
#[derive(Clone, Copy)]
pub(crate) struct Ancestor<'t> {
    pub(crate) node: Node<'t>,
    pub(crate) field: Option<&'static str>,
}

/// Visit every node under `root`, in the order the code reads, without
/// recursion so a deep tree cannot overflow the stack. `visit` is given the
/// node, the field it fills in its parent, and the nodes above it (the root
/// first), so no reader asks the tree for a node's parent, which walks it from
/// the top; it returns whether to go on. The walk stops where `budget` is
/// spent.
pub(crate) fn walk<'t>(
    budget: &Budget,
    root: Node<'t>,
    mut visit: impl FnMut(Node<'t>, Option<&'static str>, &[Ancestor<'t>]) -> bool,
) {
    let mut cursor = root.walk();
    let mut above: Vec<Ancestor<'t>> = Vec::new();
    loop {
        // Each node visited is a unit of the reader's own work.
        if !budget.walk(1) {
            return;
        }
        let node = cursor.node();
        let field = cursor.field_name();
        if !visit(node, field, &above) {
            return;
        }
        if cursor.goto_first_child() {
            above.push(Ancestor { node, field });
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
            above.pop();
        }
    }
}

/// Visit every node under `root`, without recursion, so a deep tree cannot
/// overflow the stack, within what is left of `budget`.
pub(crate) fn for_each_node<'tree>(
    budget: &Budget,
    root: Node<'tree>,
    mut visit: impl FnMut(Node<'tree>),
) {
    let mut cursor = root.walk();
    loop {
        // Each node visited is a unit of the reader's own work.
        if !budget.walk(1) {
            return;
        }
        visit(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// Where each chain of assignments among `found` ends (`a = b = 'x'` sets
/// `a` to `'x'` too), by the id of each assignment of the kind `kind`: the
/// value after the last assignment of the chain, or that assignment when it
/// has no value. Found once for each chain, from its end, so a chain of
/// thousands (`x = a = a = …`) is not walked again from each assignment in
/// it, which took seconds at the length limit. `found` is in the order the
/// tree is walked, each node before the ones inside it.
pub(crate) fn chain_ends<'t>(found: &[Node<'t>], kind: &str) -> HashMap<usize, Node<'t>> {
    let mut ends = HashMap::new();
    for node in found.iter().rev().filter(|node| node.kind() == kind) {
        let end = node
            .child_by_field_name("right")
            .map_or(*node, |right| chain_end(right, kind, &ends));
        ends.insert(node.id(), end);
    }
    ends
}

/// The end of the chain of assignments of the kind `kind` that starts at
/// `value` (see [`chain_ends`]); `value` itself when it is no assignment.
pub(crate) fn chain_end<'t>(
    mut value: Node<'t>,
    kind: &str,
    ends: &HashMap<usize, Node<'t>>,
) -> Node<'t> {
    while value.kind() == kind {
        if let Some(end) = ends.get(&value.id()) {
            return *end;
        }
        let Some(next) = value.child_by_field_name("right") else {
            break;
        };
        value = next;
    }
    value
}

/// The source text of `node`.
pub(crate) fn text<'s>(node: &Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or_default()
}
