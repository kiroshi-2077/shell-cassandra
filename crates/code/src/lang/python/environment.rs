// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Python code that changes the environment, `sys.path` or a global member.

use tree_sitter::Node;

use crate::analysis::{judged_variable, TrackedReader};
use crate::parse::MAX_TREE_DEPTH;
use crate::Act;

use super::args::Args;
use super::kinds::{kind, Kind};
use super::tables::BUILTIN_CLASSES;
use super::Reader;

impl Reader<'_> {
    /// A call that starts a program and gives it an `env` the code sets is
    /// `unknown`, unless the environment is written out whole, with every
    /// name and value known and no name the shell side judges.
    pub(super) fn environed(&mut self, args: &Args<'_>, before: usize) {
        let Some(node) = args
            .keywords
            .iter()
            .find(|(name, _)| name == "env")
            .map(|(_, node)| *node)
        else {
            return;
        };
        if self.sets_judged_environment(node) {
            let acts = self.reading.acts.split_off(before);
            self.reading.acts.push(Act::Started(acts));
        }
    }

    /// Whether the value of an `env` option holds a variable the shell side
    /// judges, or is not written out whole.
    pub(super) fn sets_judged_environment(&mut self, node: Node<'_>) -> bool {
        match node.kind() {
            "none" => false,
            "dictionary" => {
                let mut cursor = node.walk();
                let members: Vec<Node<'_>> = node
                    .named_children(&mut cursor)
                    .filter(|member| member.kind() != "comment")
                    .collect();
                members.into_iter().any(|member| {
                    if member.kind() != "pair" {
                        return true;
                    }
                    let name = member
                        .child_by_field_name("key")
                        .and_then(|key| self.value(key, 0));
                    let value = member
                        .child_by_field_name("value")
                        .and_then(|value| self.value(value, 0));
                    match (name, value) {
                        (Some(name), Some(_)) => judged_variable(&name),
                        _ => true,
                    }
                })
            }
            _ => true,
        }
    }

    /// An assignment to a member of `os.environ` (or to it) changes the
    /// environment of every program the code starts after.
    pub(super) fn environment_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let target = if left.kind() == "subscript" {
            left.child_by_field_name("value")
        } else {
            Some(left)
        };
        if target.is_some_and(|target| self.qualified(target, 0).as_deref() == Some("os.environ")) {
            self.reading.acts.push(Act::Environment);
        }
    }

    /// An assignment to `sys.path` (`sys.path = [...]`, `sys.path += [...]`,
    /// `sys.path[:0] = [...]`) that puts a folder outside the workspace where
    /// an import looks, or a value only known when it runs: code the reader
    /// does not follow.
    pub(super) fn sys_path_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let target = if left.kind() == "subscript" {
            left.child_by_field_name("value")
        } else {
            Some(left)
        };
        let is_path = target.is_some_and(|target| {
            target.kind() == "attribute" && self.qualified(target, 0).as_deref() == Some("sys.path")
        });
        if !is_path {
            return;
        }
        let stays = node
            .child_by_field_name("right")
            .is_some_and(|right| self.entries_stay(right, true));
        if !stays {
            self.reading.unread(self.text(node));
        }
    }

    /// An assignment (also augmented, or the target of a `for`, `with ... as`)
    /// to a member of a module, of a name bound to one, or of a builtin class
    /// (`os.path.join = f`, `Path.__truediv__ = f`, `str.join = f`) changes
    /// what the calls the reader models do: code the reader does not follow.
    pub(super) fn member_assignment(&mut self, node: Node<'_>) {
        let target = match node.kind() {
            "as_pattern" => node.child_by_field_name("alias"),
            _ => node.child_by_field_name("left"),
        };
        if target.is_some_and(|target| self.assigns_to_global_member(target, 0)) {
            self.reading.unread(self.text(node));
        }
    }

    /// Whether `target`, or a part of it when it unpacks, is a member of a
    /// module or of a builtin class.
    pub(super) fn assigns_to_global_member(&mut self, target: Node<'_>, level: usize) -> bool {
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return false;
        }
        match target.kind() {
            "attribute" => target
                .child_by_field_name("object")
                .is_some_and(|object| self.is_global_object(object, level + 1)),
            "pattern_list"
            | "tuple_pattern"
            | "list_pattern"
            | "list_splat_pattern"
            | "parenthesized_expression"
            | "as_pattern_target" => {
                let mut cursor = target.walk();
                let parts: Vec<Node<'_>> = target.named_children(&mut cursor).collect();
                parts
                    .into_iter()
                    .any(|part| self.assigns_to_global_member(part, level + 1))
            }
            _ => false,
        }
    }

    /// Whether `object` is a module, a name bound to one, a class of the
    /// language, or a member of one (`os`, `os.path`, `p` after `p = os.path`,
    /// `Path`, `str`, `sys.modules['os']`, `__import__(name)`).
    pub(super) fn is_global_object(&mut self, object: Node<'_>, level: usize) -> bool {
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return false;
        }
        if let Some(name) = self.qualified(object, 0) {
            let root = name.split('.').next().unwrap_or(&name);
            return self.is_module(&name)
                || self.is_module(root)
                || BUILTIN_CLASSES.contains(&root)
                || self.cache.aliases.contains_key(root);
        }
        match object.kind() {
            "subscript" => object
                .child_by_field_name("value")
                .is_some_and(|value| self.is_global_object(value, level + 1)),
            "attribute" | "parenthesized_expression" => {
                let inner = if object.kind() == "attribute" {
                    object.child_by_field_name("object")
                } else {
                    object.named_child(0)
                };
                inner.is_some_and(|inner| self.is_global_object(inner, level + 1))
            }
            // `__import__(name)`, `importlib.import_module(name)`, `getattr`.
            "call" => object
                .child_by_field_name("function")
                .and_then(|function| self.qualified(function, 0))
                .as_deref()
                .and_then(kind)
                .is_some_and(|kind| matches!(kind, Kind::Import | Kind::Getattr)),
            _ => false,
        }
    }
}
