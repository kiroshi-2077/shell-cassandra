// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Python code read whole.

use std::collections::HashSet;

use tree_sitter::Node;

use crate::parse::{walk, Ancestor, Budget, Parsed};

use super::{has_statement, plain_name, shallow, text};

/// The calls of a name alone that compute and touch nothing, and `open`,
/// whose path and mode the reader judges.
pub(super) const PYTHON_CALLS: [&str; 40] = [
    "print",
    "len",
    "str",
    "int",
    "float",
    "bool",
    "repr",
    "abs",
    "min",
    "max",
    "sum",
    "round",
    "sorted",
    "reversed",
    "list",
    "tuple",
    "dict",
    "set",
    "frozenset",
    "range",
    "enumerate",
    "zip",
    "any",
    "all",
    "ord",
    "chr",
    "hex",
    "bin",
    "oct",
    "divmod",
    "pow",
    "bytes",
    "bytearray",
    "format",
    "ascii",
    "iter",
    "next",
    "open",
    "complex",
    "slice",
];

/// The modules an import may name in Python 3, and the names the code may not
/// set: the ones the `Modules/Setup.bootstrap` of `CPython` compiles into the
/// interpreter binary (`errno`, `itertools`, `time`) and `sys`, which is the
/// interpreter itself. The import system tries the built-in finder before it
/// looks at the import path, so no file in the folder the code runs in can
/// stand in for one of them, and importing one reads nothing from disk. Every
/// other module (`json`, `re`, `math`, which is a file on many builds, and the
/// modules each of them loads in turn) is looked up in that folder first, and
/// an import of one makes the code not read whole. `builtins` is not on the
/// list: it is `__builtin__` in Python 2, so a planted `./builtins.py` would
/// run there, and code may use none of its members anyway.
pub(super) const PYTHON_MODULES: [&str; 4] = ["errno", "itertools", "sys", "time"];

/// The modules an import may name in Python 2, where only `sys` and `errno`
/// are built into the binary: `time` and `itertools` are shared files of
/// `lib-dynload`, which the import path reaches after the folder the code
/// runs in.
pub(super) const PYTHON2_MODULES: [&str; 2] = ["errno", "sys"];

/// The modules an import may name, for Python 2 or Python 3.
pub(super) fn python_modules(python2: bool) -> &'static [&'static str] {
    if python2 {
        &PYTHON2_MODULES
    } else {
        &PYTHON_MODULES
    }
}

/// Whether `module.name` is a member the code may use, as a call or not.
pub(super) fn python_member(module: &str, name: &str, call: bool) -> bool {
    match module {
        "errno" => !call,
        "sys" => !call && matches!(name, "stdin" | "argv" | "version"),
        "time" => {
            call && matches!(
                name,
                "time" | "time_ns" | "monotonic" | "monotonic_ns" | "perf_counter"
            )
        }
        // `itertools` builds lazy iterators: importing it is read whole and
        // using it is not.
        _ => false,
    }
}

/// Python code that is read whole, and whether it imports a module.
pub(super) fn python(code: &str, python2: bool, budget: &Budget) -> Option<bool> {
    let Parsed::Tree(tree) = crate::lang::python::parse(budget, code) else {
        return None;
    };
    let root = tree.root_node();
    if !has_statement(root) {
        return None;
    }
    // The names the code sets, none of which may be a name the reader gives a
    // meaning to, and the modules it imports: a member of a module is only
    // read once the code has named the module.
    let mut assigned = HashSet::new();
    let mut imported = HashSet::new();
    let mut clean = true;
    walk(budget, root, |node, _, _| {
        if node.kind() == "import_statement" {
            let mut cursor = node.walk();
            for name in node.named_children(&mut cursor) {
                imported.insert(text(name, code).to_string());
            }
        }
        let left = match node.kind() {
            "assignment" | "augmented_assignment" => node.child_by_field_name("left"),
            _ => None,
        };
        if let Some(left) = left {
            walk(budget, left, |name, _, _| {
                if name.kind() == "identifier" {
                    let name = text(name, code);
                    clean &= plain_name(name)
                        && !name.starts_with('_')
                        && !PYTHON_CALLS.contains(&name)
                        && !PYTHON_MODULES.contains(&name)
                        // Names of modules that were once importable.
                        && !matches!(name, "json" | "math" | "re");
                    assigned.insert(name.to_string());
                }
                true
            });
        }
        clean
    });
    if !clean {
        return None;
    }
    let known = KnownNames {
        code,
        assigned: &assigned,
        imported: &imported,
        python2,
    };
    let mut whole = true;
    walk(budget, root, |node, field, above| {
        whole = shallow(above) && python_node(node, field, above, &known);
        whole
    });
    // Python loads modules from the folder it runs in without an import
    // statement: an uncaught exception imports `traceback`, the `idna` codec
    // imports `stringprep` and `unicodedata`. So any Python code read whole
    // counts as importing.
    whole.then_some(true)
}

/// What Python code names, for [`python_node`].
pub(super) struct KnownNames<'a> {
    /// The code.
    code: &'a str,
    /// The names the code sets.
    assigned: &'a HashSet<String>,
    /// The modules the code imports.
    imported: &'a HashSet<String>,
    /// Whether the code is Python 2.
    python2: bool,
}

pub(super) fn python_node(
    node: Node<'_>,
    field: Option<&str>,
    above: &[Ancestor<'_>],
    known: &KnownNames<'_>,
) -> bool {
    let code = known.code;
    // A token (`(`, `,`, an operator) is the business of the node it is in.
    if !node.is_named() {
        return true;
    }
    let modules = python_modules(known.python2);
    let parent = above.last().map(|ancestor| ancestor.node.kind());
    match node.kind() {
        "module"
        | "comment"
        | "expression_statement"
        | "if_statement"
        | "elif_clause"
        | "else_clause"
        | "integer"
        | "float"
        | "true"
        | "false"
        | "none"
        | "string"
        | "string_start"
        | "string_content"
        | "string_end"
        | "escape_sequence"
        | "escape_interpolation"
        | "interpolation"
        | "type_conversion"
        | "format_specifier"
        | "format_expression"
        | "concatenated_string"
        | "list"
        | "tuple"
        | "dictionary"
        | "set"
        | "pair"
        | "binary_operator"
        | "unary_operator"
        | "boolean_operator"
        | "comparison_operator"
        | "not_operator"
        | "parenthesized_expression"
        | "subscript"
        | "slice"
        | "conditional_expression"
        | "argument_list"
        | "keyword_argument"
        | "expression_list"
        | "pattern_list"
        | "tuple_pattern"
        | "list_pattern" => true,
        // A block holds a statement: the grammar lets `if 1:` end the code.
        "block" => {
            let mut cursor = node.walk();
            let filled = node
                .named_children(&mut cursor)
                .any(|child| child.kind() != "comment");
            filled
        }
        "assignment" => {
            node.child_by_field_name("type").is_none()
                && node.child_by_field_name("right").is_some()
                && node.child_by_field_name("left").is_some_and(|left| {
                    matches!(
                        left.kind(),
                        "identifier" | "pattern_list" | "tuple_pattern" | "list_pattern"
                    )
                })
        }
        "augmented_assignment" => node
            .child_by_field_name("left")
            .is_some_and(|left| left.kind() == "identifier"),
        "import_statement" => {
            let mut cursor = node.walk();
            let all = node
                .named_children(&mut cursor)
                .all(|name| name.kind() == "dotted_name" && modules.contains(&text(name, code)));
            all
        }
        "dotted_name" => parent == Some("import_statement"),
        "identifier" => python_identifier(node, field, parent, known),
        "attribute" => python_attribute(node, field, parent, known),
        "call" => node
            .child_by_field_name("function")
            .is_some_and(|function| matches!(function.kind(), "identifier" | "attribute")),
        _ => false,
    }
}

/// Whether a name is one the reading allows: a known call, an imported
/// module, or a name the code assigned.
fn python_identifier(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    known: &KnownNames<'_>,
) -> bool {
    let name = text(node, known.code);
    plain_name(name)
        && match (parent, field) {
            (Some("dotted_name"), _) => true,
            (Some("call"), Some("function")) => {
                PYTHON_CALLS.contains(&name) && !known.assigned.contains(name)
            }
            // A module is a name once the code imports it.
            (Some("attribute"), Some("object")) => {
                known.imported.contains(name) || known.assigned.contains(name)
            }
            (Some("attribute"), Some("attribute")) => !name.starts_with('_'),
            (Some("keyword_argument"), Some("name")) => true,
            _ => known.assigned.contains(name),
        }
}

/// Whether an attribute is a member the reading allows.
fn python_attribute(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    known: &KnownNames<'_>,
) -> bool {
    let code = known.code;
    let (Some(object), Some(attribute)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("attribute"),
    ) else {
        return false;
    };
    let name = text(attribute, code);
    let call = parent == Some("call") && field == Some("function");
    if name.starts_with('_') {
        return false;
    }
    if object.kind() == "identifier" && python_modules(known.python2).contains(&text(object, code))
    {
        return python_member(text(object, code), name, call);
    }
    true
}
