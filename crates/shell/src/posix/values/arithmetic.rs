// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the walk reads from arithmetic: the names in `$((…))`, `let`, `((…))` and subscripts.

use tree_sitter::Node;

use super::ARITHMETIC_TESTS;
use crate::posix::kinds;
use crate::posix::Walker;
use crate::{unit, values, Problem};

impl Walker<'_> {
    /// `$((x))` in the body of a here-document, which the grammar reads as a
    /// command substitution of a subshell: it is arithmetic, and is read as
    /// arithmetic as well as the command the grammar found.
    pub(super) fn misread_arithmetic(&mut self, node: Node<'_>) {
        let text = unit::text(&node, self.source);
        let Some(inner) = text
            .strip_prefix("$((")
            .and_then(|inner| inner.strip_suffix("))"))
        else {
            return;
        };
        self.written_expression(inner);
    }

    /// The variables an arithmetic expression at `node` reads, and whether
    /// it reads the output of a command (`$(( $(cat f) ))`), which is only
    /// known when it runs. A subscript reads its array, and its index is
    /// read where the walk reaches it; a nested `$((…))` is read where the
    /// walk reaches it; `${#x}` is a length and reads no value as code;
    /// `${!x}` reads the variables the values of `x` name; `$@` and `$*`
    /// read every positional parameter.
    pub(crate) fn arithmetic_names(&self, node: Node<'_>) -> (Vec<String>, bool) {
        let mut found = Vec::new();
        let mut output = false;
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            let text = unit::text(&at, self.source);
            match at.kind() {
                kinds::COMMAND_SUBSTITUTION => {
                    output = true;
                    continue;
                }
                kinds::PROCESS_SUBSTITUTION => continue,
                kinds::ARITHMETIC_EXPANSION if at.id() != node.id() => continue,
                kinds::EXPANSION if text.starts_with("${#") => continue,
                kinds::EXPANSION if text.starts_with("${!") => {
                    if let Some((name, rest)) = Self::parts(text) {
                        if !Self::listing(&name, rest) {
                            let (named, _) = self.split.variables.values.named_by(name.name);
                            found.push(name.name.to_string());
                            found.extend(named);
                        }
                    }
                    continue;
                }
                kinds::SPECIAL_VARIABLE_NAME => {
                    if matches!(text, "@" | "*") {
                        found.push(values::POSITIONAL.to_string());
                    }
                    continue;
                }
                kinds::SUBSCRIPT => {
                    if let Some(name) = at.child_by_field_name("name") {
                        found.push(unit::text(&name, self.source).to_string());
                    }
                    continue;
                }
                kinds::VARIABLE_NAME => {
                    found.push(text.to_string());
                    continue;
                }
                kinds::WORD | kinds::NUMBER | kinds::STRING_CONTENT | kinds::RAW_STRING => {
                    found.extend(values::names(text));
                    continue;
                }
                // `x = 1` and `i=0` (in a `for ((…))`) set `x`, not read it.
                kinds::VARIABLE_ASSIGNMENT => {
                    stack.extend(at.child_by_field_name("value"));
                    continue;
                }
                kinds::BINARY_EXPRESSION => {
                    let mut cursor = at.walk();
                    let plain = at
                        .children(&mut cursor)
                        .any(|child| !child.is_named() && unit::text(&child, self.source) == "=");
                    if plain {
                        stack.extend(at.child_by_field_name("right"));
                        continue;
                    }
                }
                _ => {}
            }
            let mut cursor = at.walk();
            stack.extend(at.named_children(&mut cursor));
        }
        (found, output)
    }

    /// Read the variables arithmetic at `node` names: the code their values
    /// hold runs here.
    pub(crate) fn arithmetic(&mut self, node: Node<'_>) {
        let (names, output) = self.arithmetic_names(node);
        if output {
            self.split.problem(Problem::Unknown);
        }
        if !names.is_empty() {
            values::arithmetic(self.split, &names, self.depth);
        }
    }

    /// `(( … ))`, which the grammar holds as a compound statement as it does
    /// `{ …; }`.
    pub(crate) fn is_arithmetic_command(&self, node: Node<'_>) -> bool {
        node.child(0)
            .is_some_and(|open| !open.is_named() && unit::text(&open, self.source) == "((")
    }

    /// `for ((init; test; step))`: the three expressions, not the body.
    pub(crate) fn arithmetic_for(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node
            .named_children(&mut cursor)
            .filter(|child| {
                child.kind() != kinds::DO_GROUP && child.kind() != kinds::COMPOUND_STATEMENT
            })
            .collect();
        for part in parts {
            self.arithmetic(part);
        }
    }

    /// An array's subscript, outside arithmetic or in it: the index is an
    /// expression (`${a[i]}`, `a[i]=1`), unless it is `@` or `*`.
    pub(crate) fn subscript(&mut self, node: Node<'_>) {
        let Some(index) = node.child_by_field_name("index") else {
            return;
        };
        if !matches!(unit::text(&index, self.source), "@" | "*") {
            self.arithmetic(index);
        }
    }

    /// `[[ a -eq b ]]` and the other arithmetic tests read both sides as
    /// expressions. `[ … ]` and `test` read numbers only.
    pub(crate) fn arithmetic_tests(&mut self, node: Node<'_>) {
        if !unit::text(&node, self.source).starts_with("[[") {
            return;
        }
        let mut sides = Vec::new();
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if matches!(
                at.kind(),
                kinds::COMMAND_SUBSTITUTION | kinds::PROCESS_SUBSTITUTION
            ) {
                continue;
            }
            let mut cursor = at.walk();
            let arithmetic = at.kind() == kinds::BINARY_EXPRESSION
                && at.children(&mut cursor).any(|child| {
                    child.kind() == kinds::TEST_OPERATOR
                        && ARITHMETIC_TESTS.contains(&unit::text(&child, self.source))
                });
            if arithmetic {
                sides.extend(at.child_by_field_name("left"));
                sides.extend(at.child_by_field_name("right"));
            } else {
                let mut cursor = at.walk();
                stack.extend(at.named_children(&mut cursor));
            }
        }
        for side in sides {
            self.arithmetic(side);
        }
    }
}
