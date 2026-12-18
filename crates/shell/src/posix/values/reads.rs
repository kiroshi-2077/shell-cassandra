// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What a command line reads: the names it tests, unsets and reads again.

use tree_sitter::Node;

use super::{DECLARERS, SETTERS};
use crate::posix::kinds;
use crate::posix::Walker;
use crate::unit::Arg;
use crate::values::Value;
use crate::{unit, values, Problem};

impl Walker<'_> {
    /// Before the walk reads `node`: the places it reads a value again as
    /// code. `true` when `node` was read here whole, and the walk is to skip
    /// it. Kept out of the walk's own frame, which recurses for each level of
    /// the tree, so that a line nested near the limit still fits the stack.
    #[inline(never)]
    pub(crate) fn reads_again(&mut self, node: Node<'_>) -> bool {
        self.set_here(node);
        match node.kind() {
            kinds::VARIABLE_ASSIGNMENT => self.array_keys(node),
            kinds::COMMAND => {
                // The assignments in front of a command are not walked as
                // nodes of their own.
                let mut cursor = node.walk();
                let prefixes: Vec<Node<'_>> = node
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() == kinds::VARIABLE_ASSIGNMENT)
                    .collect();
                for prefix in prefixes {
                    self.set_here(prefix);
                    self.array_keys(prefix);
                }
                self.command_reads(node);
            }
            kinds::DECLARATION_COMMAND => {
                let mut cursor = node.walk();
                let words: Vec<Node<'_>> = node
                    .named_children(&mut cursor)
                    .filter(|child| {
                        !matches!(child.kind(), kinds::VARIABLE_ASSIGNMENT | kinds::WORD)
                    })
                    .collect();
                for word in words {
                    let arg = self.arg(word);
                    if let Some((name, _)) = arg.known().and_then(|text| text.split_once('=')) {
                        self.name_index(&Arg::Known(name.to_string()));
                    }
                }
            }
            kinds::EXPANSION => self.expansion(node),
            kinds::ARITHMETIC_EXPANSION => self.arithmetic(node),
            kinds::COMPOUND_STATEMENT if self.is_arithmetic_command(node) => self.arithmetic(node),
            kinds::SUBSCRIPT => self.subscript(node),
            kinds::C_STYLE_FOR_STATEMENT => self.arithmetic_for(node),
            kinds::TEST_COMMAND => {
                self.arithmetic_tests(node);
                self.tested_names(node);
            }
            kinds::UNSET_COMMAND => self.unset_names(node),
            kinds::COMMAND_SUBSTITUTION => {
                self.misread_arithmetic(node);
                return self.escaped_backticks(node);
            }
            _ => {}
        }
        false
    }

    /// The values `node` gives variables, read where it runs: a value given
    /// to a variable with the integer attribute is read as arithmetic, and
    /// one given to a reference names the variable a read of it reads.
    pub(super) fn set_here(&mut self, node: Node<'_>) {
        let Some(sets) = self.sets.remove(&node.id()) else {
            return;
        };
        for (name, value) in sets {
            if self.split.variables.values.is_integer(&name) {
                match &value {
                    Value::Text(text) => values::expression(self.split, text, self.depth),
                    Value::Unknown(_) => self.split.problem(Problem::Unknown),
                }
            }
            if self.split.variables.values.is_reference(&name) {
                values::referenced(self.split, &value, self.depth);
            }
        }
    }

    /// `a=([k]=v)`, `declare -a a=([k]=v)`: the key of each element of an
    /// indexed array is arithmetic. An associative array's keys are text.
    pub(super) fn array_keys(&mut self, assignment: Node<'_>) {
        let (Some(name), Some(array)) = (
            assignment.child_by_field_name("name"),
            assignment.child_by_field_name("value"),
        ) else {
            return;
        };
        if array.kind() != kinds::ARRAY
            || self
                .split
                .variables
                .values
                .is_associative(&self.assigned_name(name))
        {
            return;
        }
        let mut cursor = array.walk();
        let keys: Vec<&str> = array
            .named_children(&mut cursor)
            .filter_map(|element| {
                unit::text(&element, self.source)
                    .strip_prefix('[')
                    .and_then(|keyed| keyed.split_once("]="))
                    .map(|(key, _)| key)
            })
            .collect();
        for key in keys {
            self.written_expression(key);
        }
    }

    /// `text`, an expression as the line writes it (quotes and expansions
    /// and all), read as arithmetic: plain text is read as the code it holds
    /// and the variables it names; one that expands reads the variables it
    /// names, and the output of a substitution in it is only known when it
    /// runs.
    pub(super) fn written_expression(&mut self, text: &str) {
        if text.contains(['$', '`', '\'', '"', '\\']) {
            if text.contains("$(") || text.contains('`') {
                self.split.problem(Problem::Unknown);
            }
            values::arithmetic(self.split, &values::names(text), self.depth);
        } else {
            values::expression(self.split, text, self.depth);
        }
    }

    /// `name`, a variable named by a word a builtin reads it from (`read
    /// 'a[i]'`, `unset 'a[i]'`, `[[ -v a[i] ]]`): its subscript is
    /// arithmetic.
    pub(super) fn name_index(&mut self, name: &Arg) {
        let (text, known) = match name {
            Arg::Known(text) => (text.as_str(), true),
            other => (other.text(), false),
        };
        let Some(index) = text
            .split_once('[')
            .and_then(|(_, rest)| rest.strip_suffix(']'))
        else {
            return;
        };
        if matches!(index, "@" | "*") {
            return;
        }
        if known {
            values::expression(self.split, index, self.depth);
        } else {
            self.written_expression(index);
        }
    }

    /// What a command reads again: each word of `let` is an expression, and
    /// a subscript in a name that `read`, `printf -v`, `getopts`, `declare`
    /// behind a wrapper, or `test -v` reads is arithmetic.
    pub(super) fn command_reads(&mut self, command: Node<'_>) {
        let Some((program, args)) = self.program(command) else {
            return;
        };
        if program == "let" {
            for word in args {
                match self.arg(word) {
                    Arg::Known(text) => values::expression(self.split, &text, self.depth),
                    _ => self.arithmetic(word),
                }
            }
        } else if SETTERS.contains(&program.as_str()) {
            for name in self.set_names(&program, &args) {
                self.name_index(&Arg::Known(name));
            }
        } else if DECLARERS.contains(&program.as_str()) {
            for word in args {
                if let Some((name, _)) =
                    self.arg(word).known().and_then(|text| text.split_once('='))
                {
                    self.name_index(&Arg::Known(name.to_string()));
                }
            }
        } else if matches!(program.as_str(), "test" | "[") {
            let mut words = args.iter();
            while let Some(word) = words.next() {
                if self.arg(*word).known() == Some("-v") {
                    if let Some(name) = words.next() {
                        let name = self.arg(*name);
                        self.name_index(&name);
                    }
                }
            }
        }
    }

    /// `[[ -v a[i] ]]`: the subscript of the name tested is arithmetic.
    pub(super) fn tested_names(&mut self, test: Node<'_>) {
        let mut names = Vec::new();
        unit::for_each_node(test, |node| {
            if node.kind() != kinds::UNARY_EXPRESSION {
                return;
            }
            let mut cursor = node.walk();
            let mut children = node.named_children(&mut cursor);
            let tests_set = children.next().is_some_and(|operator| {
                operator.kind() == kinds::TEST_OPERATOR
                    && unit::text(&operator, self.source) == "-v"
            });
            if tests_set {
                names.extend(children.next());
            }
        });
        for name in names {
            let arg = self.arg(name);
            self.name_index(&arg);
        }
    }

    /// `unset 'a[i]'`: the subscript of an element unset is arithmetic.
    /// `unset -f` removes functions.
    pub(super) fn unset_names(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let words: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let functions = words.iter().any(|word| {
            let text = unit::text(word, self.source);
            text.starts_with('-') && !text.starts_with("--") && text.contains('f')
        });
        if functions {
            return;
        }
        for word in words {
            let arg = self.arg(word);
            self.name_index(&arg);
        }
    }
}
