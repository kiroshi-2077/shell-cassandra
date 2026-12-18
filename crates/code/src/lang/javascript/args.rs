// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The arguments of a JavaScript call, and the small helpers that read them.

use tree_sitter::Node;

use crate::parse::Ancestor;

use super::kinds::{kind, Kind};

/// Whether a node of this kind is a function or a class, which a name set to
/// it is something to call.
pub(super) fn is_function(kind: &str) -> bool {
    matches!(
        kind,
        "arrow_function" | "function_expression" | "generator_function" | "class"
    )
}

/// Note the names one binding sets: all of them are bound, and they are not
/// worked out as strings (`loose`) unless one plain identifier is set by a
/// declaration or assignment the reader reads (`read`).
pub(super) fn record(
    names: &mut Vec<String>,
    all: &mut Vec<String>,
    loose: &mut Vec<String>,
    nested: bool,
    read: bool,
) {
    all.extend(names.iter().cloned());
    if nested || !read {
        loose.append(names);
    }
}

/// The argument a `require` call names its module in, when there is one.
pub(super) struct Source<'t>(pub(super) Option<Node<'t>>);

/// The argument that names the module when a call to `name` is a `require`
/// (also `process.getBuiltinModule`, Bun's `import.meta.require`, and
/// `require.call(this, 'fs')`, `require.apply(this, ['fs'])`): `None` when it
/// is not one, and a [`Source`] with no node when the module is not an
/// argument the reader can find.
pub(super) fn require_source<'t>(name: Option<&str>, args: &Args<'t>) -> Option<Source<'t>> {
    let name = name?;
    if kind(name) == Some(Kind::Require) {
        return Some(Source(args.get(0)));
    }
    if let Some(base) = name.strip_suffix(".call") {
        if kind(base) == Some(Kind::Require) {
            return Some(Source(args.get(1)));
        }
    }
    if let Some(base) = name.strip_suffix(".apply") {
        if kind(base) == Some(Kind::Require) {
            return Some(Source(
                args.get(1)
                    .filter(|list| list.kind() == "array")
                    .and_then(|list| list.named_child(0)),
            ));
        }
    }
    None
}

/// Whether the value of an expression is used: it is anything but a
/// statement of its own.
pub(super) fn value_used(above: &[Ancestor<'_>]) -> bool {
    above
        .iter()
        .rev()
        .find(|parent| parent.node.kind() != "parenthesized_expression")
        .is_some_and(|parent| parent.node.kind() != "expression_statement")
}

/// The arguments of a call.
pub(super) struct Args<'t> {
    pub(super) positional: Vec<Node<'t>>,
    /// Whether a spread (`...args`) may stand for any argument.
    pub(super) splat: bool,
    /// How many arguments come before the first spread: a path joined from
    /// them is only known up to there.
    pub(super) splat_at: Option<usize>,
}

impl<'t> Args<'t> {
    pub(super) fn read(call: Node<'t>) -> Self {
        let mut args = Self {
            positional: Vec::new(),
            splat: false,
            splat_at: None,
        };
        let Some(list) = call.child_by_field_name("arguments") else {
            return args;
        };
        if list.kind() == "template_string" {
            args.positional.push(list);
            return args;
        }
        let mut cursor = list.walk();
        for child in list.named_children(&mut cursor) {
            match child.kind() {
                "spread_element" => {
                    args.splat = true;
                    args.splat_at.get_or_insert(args.positional.len());
                }
                "comment" => {}
                _ => args.positional.push(child),
            }
        }
        args
    }

    pub(super) fn get(&self, at: usize) -> Option<Node<'t>> {
        self.positional.get(at).copied()
    }
}
