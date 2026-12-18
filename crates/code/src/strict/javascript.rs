// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! JavaScript code read whole.

use std::collections::HashSet;

use tree_sitter::Node;

use crate::parse::{walk, Ancestor, Budget, Parsed};

use super::{has_statement, plain_name, shallow, text};

/// The calls of a name alone that only compute.
pub(super) const JAVASCRIPT_CALLS: [&str; 7] = [
    "parseInt",
    "parseFloat",
    "String",
    "Number",
    "Boolean",
    "isNaN",
    "isFinite",
];

/// The objects whose members the code may use, and the names it may not set.
pub(super) const JAVASCRIPT_MODULES: [&str; 3] = ["console", "JSON", "Math"];

/// The methods of a string, a list or a regular expression the code may call.
pub(super) const JAVASCRIPT_METHODS: [&str; 33] = [
    "toString",
    "toUpperCase",
    "toLowerCase",
    "trim",
    "trimStart",
    "trimEnd",
    "split",
    "join",
    "slice",
    "substring",
    "indexOf",
    "lastIndexOf",
    "includes",
    "startsWith",
    "endsWith",
    "replace",
    "replaceAll",
    "repeat",
    "padStart",
    "padEnd",
    "concat",
    "charAt",
    "charCodeAt",
    "push",
    "pop",
    "shift",
    "unshift",
    "reverse",
    "sort",
    "at",
    "toFixed",
    "test",
    "match",
];

/// Whether `object.name` is a member of `console`, `JSON` or `Math` the code
/// may use.
pub(super) fn javascript_member(object: &str, name: &str, call: bool) -> bool {
    match object {
        "console" => call && matches!(name, "log" | "error" | "warn" | "info" | "debug"),
        "JSON" => call && matches!(name, "stringify" | "parse"),
        "Math" => matches!(
            name,
            "abs"
                | "ceil"
                | "floor"
                | "round"
                | "max"
                | "min"
                | "pow"
                | "sqrt"
                | "trunc"
                | "sign"
                | "cbrt"
                | "hypot"
                | "log"
                | "log2"
                | "log10"
                | "exp"
                | "sin"
                | "cos"
                | "tan"
                | "atan"
                | "atan2"
                | "random"
                | "PI"
                | "E"
        ),
        _ => false,
    }
}

pub(super) fn javascript(code: &str, budget: &Budget) -> bool {
    let Parsed::Tree(tree) = crate::lang::javascript::parse(budget, code) else {
        return false;
    };
    let root = tree.root_node();
    if !has_statement(root) {
        return false;
    }
    let mut assigned = HashSet::new();
    let mut clean = true;
    walk(budget, root, |node, _, _| {
        let name = match node.kind() {
            "variable_declarator" => node.child_by_field_name("name"),
            "assignment_expression" | "augmented_assignment_expression" => {
                node.child_by_field_name("left")
            }
            "update_expression" => node.child_by_field_name("argument"),
            _ => None,
        };
        if let Some(name) = name.filter(|name| name.kind() == "identifier") {
            let name = text(name, code);
            clean &= plain_name(name)
                && !name.starts_with('_')
                && !JAVASCRIPT_CALLS.contains(&name)
                && !JAVASCRIPT_MODULES.contains(&name);
            assigned.insert(name.to_string());
        }
        clean
    });
    if !clean {
        return false;
    }
    let mut whole = true;
    walk(budget, root, |node, field, above| {
        whole = shallow(above) && javascript_node(node, field, above, code, &assigned);
        whole
    });
    whole
}

pub(super) fn javascript_node(
    node: Node<'_>,
    field: Option<&str>,
    above: &[Ancestor<'_>],
    code: &str,
    assigned: &HashSet<String>,
) -> bool {
    // A token (`(`, `,`, an operator) is the business of the node it is in.
    if !node.is_named() {
        return true;
    }
    let parent = above.last().map(|ancestor| ancestor.node.kind());
    match node.kind() {
        "program"
        | "comment"
        | "expression_statement"
        | "lexical_declaration"
        | "variable_declaration"
        | "if_statement"
        | "else_clause"
        | "parenthesized_expression"
        | "sequence_expression"
        | "ternary_expression"
        | "binary_expression"
        | "number"
        | "string"
        | "string_fragment"
        | "escape_sequence"
        | "template_string"
        | "template_substitution"
        | "regex"
        | "regex_pattern"
        | "regex_flags"
        | "true"
        | "false"
        | "null"
        | "undefined"
        | "array"
        | "object"
        | "pair"
        | "arguments"
        | "optional_chain" => true,
        "statement_block" => {
            let mut cursor = node.walk();
            let filled = node
                .named_children(&mut cursor)
                .any(|child| child.kind() != "comment");
            filled && matches!(parent, Some("if_statement" | "else_clause"))
        }
        "variable_declarator" => node
            .child_by_field_name("name")
            .is_some_and(|name| name.kind() == "identifier"),
        "assignment_expression" | "augmented_assignment_expression" => node
            .child_by_field_name("left")
            .is_some_and(|left| left.kind() == "identifier"),
        "update_expression" => node
            .child_by_field_name("argument")
            .is_some_and(|argument| argument.kind() == "identifier"),
        "unary_expression" => node
            .child_by_field_name("operator")
            .is_some_and(|operator| {
                matches!(text(operator, code), "!" | "-" | "+" | "~" | "typeof")
            }),
        "property_identifier" => javascript_property(node, field, parent, code),
        "shorthand_property_identifier" => {
            let name = text(node, code);
            plain_name(name) && assigned.contains(name)
        }
        "identifier" => javascript_identifier(node, field, parent, code, assigned),
        "member_expression" => javascript_member_node(node, field, parent, code),
        "subscript_expression" => node
            .child_by_field_name("index")
            .is_some_and(|index| index.kind() == "number"),
        "call_expression" => node
            .child_by_field_name("function")
            .is_some_and(|function| matches!(function.kind(), "identifier" | "member_expression")),
        _ => false,
    }
}

/// Whether a property name is one the reading allows, after a dot or as a key.
fn javascript_property(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    code: &str,
) -> bool {
    let name = text(node, code);
    plain_name(name)
        && match (parent, field) {
            (Some("member_expression"), Some("property")) => true,
            (Some("pair"), Some("key")) => {
                !name.starts_with('_') && !matches!(name, "constructor" | "prototype")
            }
            _ => false,
        }
}

/// Whether a name is one the reading allows: a known call or module, or a
/// name the code assigned.
fn javascript_identifier(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    code: &str,
    assigned: &HashSet<String>,
) -> bool {
    let name = text(node, code);
    plain_name(name)
        && match (parent, field) {
            (Some("call_expression"), Some("function")) => {
                JAVASCRIPT_CALLS.contains(&name) && !assigned.contains(name)
            }
            (Some("member_expression"), Some("object")) => {
                JAVASCRIPT_MODULES.contains(&name) || assigned.contains(name)
            }
            (Some("variable_declarator"), Some("name")) => true,
            _ => assigned.contains(name),
        }
}

/// Whether a member expression is a known module's member, a known method
/// called, or `length`.
fn javascript_member_node(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    code: &str,
) -> bool {
    let (Some(object), Some(property)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("property"),
    ) else {
        return false;
    };
    let name = text(property, code);
    let call = parent == Some("call_expression") && field == Some("function");
    if property.kind() != "property_identifier" || name.starts_with('_') {
        return false;
    }
    if object.kind() == "identifier" && JAVASCRIPT_MODULES.contains(&text(object, code)) {
        return javascript_member(text(object, code), name, call);
    }
    if call {
        JAVASCRIPT_METHODS.contains(&name)
    } else {
        name == "length"
    }
}
