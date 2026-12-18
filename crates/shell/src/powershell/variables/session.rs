//! Reading the session state a line reaches: the members it calls and the
//! names it chains.

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::{normal, SESSION_MEMBERS};
use crate::powershell::blocks;
use crate::powershell::kinds;
use crate::unit;

/// What an assigned value says of the session: whether it may reach it for
/// certain (it names `$ExecutionContext`, a member that leads to the session
/// or `Get-Variable`), and the other variables it names, which may hold
/// what does. An assignment nested in it (`$a = $b = …`) is read on its own,
/// and gives the variable it sets: the walk does not go into one, so a line
/// is read once whatever its assignments.
pub(super) fn session_parts(value: Node<'_>, source: &str) -> (bool, Vec<String>) {
    let mut direct = false;
    let mut names = Vec::new();
    unit::for_each_node_until(value, |node| match node.kind() {
        kinds::ASSIGNMENT_EXPRESSION => {
            let mut cursor = node.walk();
            let left = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == kinds::LEFT_ASSIGNMENT_EXPRESSION);
            if let Some(left) = left {
                unit::for_each_node(left, |inner| {
                    if inner.kind() == kinds::VARIABLE {
                        names.push(normal(unit::text(&inner, source)));
                    }
                });
            }
            false
        }
        kinds::VARIABLE => {
            let text = unit::text(&node, source);
            let name = normal(text);
            if name == "executioncontext" {
                direct = true;
            } else if !text.contains(':') {
                names.push(name);
            }
            false
        }
        kinds::MEMBER_NAME => {
            direct |= blocks::called(node, source)
                .is_some_and(|name| SESSION_MEMBERS.contains(&name.as_str()));
            true
        }
        kinds::COMMAND => {
            direct |= reads_session(node, source);
            true
        }
        _ => true,
    });
    (direct, names)
}

/// The variables that may reach the session: `seeds`, and each the line
/// sets from one of them (`from` maps a variable to the ones set from it).
pub(super) fn closure(seeds: Vec<String>, from: &HashMap<String, Vec<String>>) -> HashSet<String> {
    let mut session: HashSet<String> = HashSet::new();
    let mut queue = seeds;
    while let Some(name) = queue.pop() {
        if !session.insert(name.clone()) {
            continue;
        }
        if let Some(next) = from.get(&name) {
            queue.extend(next.iter().filter(|next| !session.contains(*next)).cloned());
        }
    }
    session
}

/// Whether a command is `Get-Variable`, which may give the session's
/// `$ExecutionContext` by name (`Get-Variable ExecutionContext -ValueOnly`,
/// `gv Exec*`).
pub(super) fn reads_session(command: Node<'_>, source: &str) -> bool {
    matches!(
        command_name(command, source).as_deref(),
        Some("get-variable" | "gv")
    )
}

/// Whether a command is `ForEach-Object` given no script block, which calls a
/// member of each item by its name (`$h | % Add e $b`) or runs a block only
/// known when it runs.
pub(super) fn calls_members(command: Node<'_>, source: &str) -> bool {
    if command_name(command, source)
        .as_deref()
        .map(super::super::canonical)
        != Some("foreach-object")
    {
        return false;
    }
    let Some(elements) = command.child_by_field_name("command_elements") else {
        return true;
    };
    let mut cursor = elements.walk();
    let block = elements
        .named_children(&mut cursor)
        .any(|element| blocks::written(element));
    !block
}

/// The name a command is run by, as PowerShell finds it: in lower case,
/// without its quotes and escapes (`& 'Set-Variable'`), and without the
/// module it is taken from (`Microsoft.PowerShell.Utility\Set-Variable`).
/// `None` for a name only known when it runs (`& $c`, `& ('Set-' + 'Variable')`)
/// and a block (`& { … }`).
pub(super) fn command_name(command: Node<'_>, source: &str) -> Option<String> {
    let name = command.child_by_field_name("command_name")?;
    let text = unit::text(&name, source)
        .to_ascii_lowercase()
        .replace(['`', '\'', '"'], "");
    if text.contains(['$', '(', '{', '@']) {
        return None;
    }
    Some(
        text.rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_string(),
    )
}

/// The name of the member a member access or call ends in.
pub(super) fn member_name(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let name = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == kinds::MEMBER_NAME)
        .last();
    name
}

/// What an expression holds inside the brackets around it (`($h)`).
pub(super) fn unwrap_parens(node: Node<'_>) -> Node<'_> {
    let mut node = blocks::unwrap(node);
    for _ in 0..unit::MAX_TREE_DEPTH {
        if node.kind() != kinds::PARENTHESIZED_EXPRESSION {
            break;
        }
        match node.named_child(0) {
            Some(inner) => node = blocks::unwrap(inner),
            None => break,
        }
    }
    node
}
