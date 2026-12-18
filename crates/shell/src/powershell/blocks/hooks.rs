// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Reading the event hooks a line sets: a member assigned a script block,
//! or a method called with one.

use tree_sitter::Node;

use super::{bare, unwrap, written, HOOKS};
use crate::powershell::kinds;
use crate::unit::Split;
use crate::{unit, Problem};

/// The method a call names, in lower case, when the name is written out: a
/// plain name, or a string with nothing in it that is only known when it runs
/// (a quoted name, or one with a backtick escape in double quotes). `None`
/// for a variable, an expression, a block or an expandable string with a `$`
/// part in it.
pub(crate) fn called(member: Node<'_>, source: &str) -> Option<String> {
    let name = member.named_child(0)?;
    match name.kind() {
        kinds::SIMPLE_NAME => Some(bare(unit::text(&name, source))),
        _ => plain_text(name, source),
    }
}

/// The text a string literal holds, in lower case, when nothing in it is only
/// known when it runs: single-quoted, or double-quoted with no `$` part.
pub(crate) fn plain_text(node: Node<'_>, source: &str) -> Option<String> {
    if node.kind() != kinds::STRING_LITERAL {
        return None;
    }
    let text = unit::text(&node, source);
    let quote = text.chars().next()?;
    let inner = text.get(1..text.len().checked_sub(1)?)?;
    let plain = match node.named_child(0) {
        Some(part) if part.kind() == kinds::VERBATIM_STRING_CHARACTERS => quote == '\'',
        Some(part) if part.kind() == kinds::EXPANDABLE_STRING_LITERAL => {
            quote == '"' && part.named_child_count() == 0
        }
        _ => false,
    };
    plain.then(|| {
        let inner = if quote == '"' {
            super::super::unescape(inner)
        } else {
            inner.to_string()
        };
        inner.to_ascii_lowercase()
    })
}

/// The name of the property or method a member access or call ends in, as
/// written (`CommandNotFoundAction`, `"CommandNotFoundAction"`), in lower
/// case.
pub(super) fn member(node: Node<'_>, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    let name = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == kinds::MEMBER_NAME)
        .last()?;
    Some(bare(unit::text(&name, source)))
}

/// `$ExecutionContext.InvokeCommand.CommandNotFoundAction = $b`: a hook that
/// runs for every command, a block the guard reads only when it is written
/// out.
pub(crate) fn hook(split: &mut Split, node: Node<'_>, source: &str) {
    let Some(right) = node.child_by_field_name("value") else {
        return;
    };
    if assigned_member(node, source).is_some_and(|name| HOOKS.contains(&name.as_str()))
        && !written(right)
    {
        split.problem(Problem::Unknown);
    }
}

/// The property an assignment sets (`$x.CommandNotFoundAction = …`,
/// `[Environment]::CurrentDirectory = …`), in lower case; `None` when it sets
/// a variable.
pub(crate) fn assigned_member(node: Node<'_>, source: &str) -> Option<String> {
    let mut left = node.named_child(0)?;
    // The grammar wraps the target in a chain of one-child nodes.
    while left.kind() != kinds::MEMBER_ACCESS && left.named_child_count() == 1 {
        left = left.named_child(0)?;
    }
    if left.kind() != kinds::MEMBER_ACCESS {
        return None;
    }
    member(left, source)
}

/// Whether a method call sets a hook (`$ExecutionContext.InvokeCommand
/// .set_PreCommandLookupAction({ … })`), whose block runs later.
pub(crate) fn sets_hook(node: Node<'_>, source: &str) -> bool {
    let mut cursor = node.walk();
    let member = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == kinds::MEMBER_NAME);
    member
        .and_then(|member| called(member, source))
        .and_then(|method| {
            method
                .strip_prefix("set_")
                .map(|property| HOOKS.contains(&property))
        })
        .unwrap_or(false)
}

/// `$ExecutionContext.InvokeCommand.set_CommandNotFoundAction($b)`: the same
/// hook set by its method; `method` is the name called and `children` the
/// parts of the call.
pub(crate) fn hook_call(split: &mut Split, method: &str, children: &[Node<'_>]) {
    let Some(property) = method.strip_prefix("set_") else {
        return;
    };
    if !HOOKS.contains(&property) {
        return;
    }
    if !first_argument(children).is_some_and(written) {
        split.problem(Problem::Unknown);
    }
}

/// The first argument a method call is given; `children` are the call's
/// parts.
pub(crate) fn first_argument<'tree>(children: &[Node<'tree>]) -> Option<Node<'tree>> {
    let list = children
        .iter()
        .find(|child| child.kind() == kinds::ARGUMENT_LIST)?;
    list.named_child(0)?.named_child(0)
}

/// The string a method call is given first, when it is written out as one
/// (`Create('…')`); `children` are the call's parts.
pub(crate) fn first_string<'tree>(children: &[Node<'tree>]) -> Option<Node<'tree>> {
    let mut node = first_argument(children)?;
    loop {
        if node.kind() == kinds::STRING_LITERAL {
            return Some(node);
        }
        if node.named_child_count() != 1 {
            return None;
        }
        node = node.named_child(0)?;
    }
}

/// One link of a chain of members, items and calls, `node`, unwrapped:
/// whether it names a hook as text itself (see `Walker::names_hook` in
/// `powershell.rs`), and the object it is reached from, the next link, when
/// the chain goes on.
pub(crate) fn hook_link<'tree>(node: Node<'tree>, source: &str) -> (bool, Option<Node<'tree>>) {
    match node.kind() {
        kinds::ELEMENT_ACCESS | kinds::INVOKATION_EXPRESSION => {
            let mut cursor = node.walk();
            let named = node.named_children(&mut cursor).skip(1).any(|part| {
                let parts = if part.kind() == kinds::ARGUMENT_LIST {
                    part.named_child(0).map_or(Vec::new(), |list| {
                        let mut cursor = list.walk();
                        list.named_children(&mut cursor).collect()
                    })
                } else {
                    vec![part]
                };
                parts.into_iter().any(|part| hook_text(part, source))
            });
            if named {
                return (true, None);
            }
        }
        kinds::MEMBER_ACCESS | kinds::PARENTHESIZED_EXPRESSION => {}
        _ => return (false, None),
    }
    (false, node.named_child(0).map(unwrap))
}

/// Whether an expression is text that names a hook (`'CommandNotFoundAction'`).
pub(super) fn hook_text(node: Node<'_>, source: &str) -> bool {
    let node = unwrap(node);
    node.kind() == kinds::STRING_LITERAL
        && HOOKS.contains(&bare(unit::text(&node, source)).as_str())
}

/// Whether any argument a method call is given is `test`; `children` are the
/// call's parts.
pub(crate) fn any_argument(children: &[Node<'_>], test: impl Fn(Node<'_>) -> bool) -> bool {
    let Some(list) = children
        .iter()
        .find(|child| child.kind() == kinds::ARGUMENT_LIST)
        .and_then(|list| list.named_child(0))
    else {
        return false;
    };
    let mut cursor = list.walk();
    let any = list.named_children(&mut cursor).any(test);
    any
}

/// The member an assignment sets (`$x.y = …`, `$x[0] = …`), however the
/// grammar wraps it; `None` when it sets a variable.
pub(crate) fn assigned_target(node: Node<'_>) -> Option<Node<'_>> {
    let mut left = node.named_child(0)?;
    if left.kind() == kinds::LEFT_ASSIGNMENT_EXPRESSION {
        left = left.named_child(0)?;
    }
    let left = unwrap(left);
    matches!(left.kind(), kinds::MEMBER_ACCESS | kinds::ELEMENT_ACCESS).then_some(left)
}
