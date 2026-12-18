// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The aliases and functions a line defines for itself, and the variables an
//! assignment sets that they depend on.

use tree_sitter::Node;

use super::aliases::{Set, Setting, Stands};
use super::blocks;
use super::params::{by_position, SET_ALIAS, SET_ITEM};
use super::{is_splat, Walker};
use crate::powershell::kinds;
use crate::unit::{self, Arg};
use crate::{Problem, Shell};

/// The left side of an assignment inside the nodes the grammar wraps it in,
/// parentheses among them: a variable, a cast of one, or a list of targets.
fn assigned_list(node: Node<'_>) -> Node<'_> {
    let mut node = node;
    loop {
        node = blocks::unwrap(node);
        if !matches!(
            node.kind(),
            kinds::LEFT_ASSIGNMENT_EXPRESSION | kinds::PARENTHESIZED_EXPRESSION
        ) || node.named_child_count() != 1
        {
            return node;
        }
        match node.named_child(0) {
            Some(only) => node = only,
            None => return node,
        }
    }
}

/// The variable a target of an assignment sets (`$x`, `[string]$x`, `($x)`),
/// when it is one: not an item or a member of one (`$a[0]`, `$a.b`).
fn assigned_variable(node: Node<'_>) -> Option<Node<'_>> {
    let mut node = node;
    loop {
        node = blocks::unwrap(node);
        node = match node.kind() {
            kinds::VARIABLE => return Some(node),
            kinds::CAST_EXPRESSION => {
                let last = node.named_child_count().checked_sub(1)?;
                node.named_child(u32::try_from(last).ok()?)?
            }
            kinds::EXPRESSION_WITH_UNARY_OPERATOR | kinds::PARENTHESIZED_EXPRESSION
                if node.named_child_count() == 1 =>
            {
                node.named_child(0)?
            }
            _ => return None,
        };
    }
}

/// The variables on the left side of an assignment, past any assignment in
/// it, which is read on its own; walked without recursion, so a deep tree
/// cannot overflow the stack.
fn left_variables(left: Node<'_>) -> Vec<Node<'_>> {
    let mut found = Vec::new();
    let mut cursor = left.walk();
    loop {
        let node = cursor.node();
        if node.kind() == kinds::VARIABLE {
            found.push(node);
        }
        if node.kind() != kinds::ASSIGNMENT_EXPRESSION && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

/// A variable's name, in lower case, without its `$` or braces but with
/// its scope or drive (`${function:x}` is `function:x`); [`variable_name`]
/// drops them.
fn scoped_variable_name(node: Node<'_>, source: &str) -> Option<String> {
    let name = unit::text(&node, source).trim().to_ascii_lowercase();
    name.strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| name.strip_prefix('$'))
        .map(str::to_string)
}

/// The alias a path of the `Alias:` drive names (`Alias:x`, `alias:\x`), when
/// it names one alias: not a wildcard, which may match any number of them.
fn alias_item(path: &str) -> Option<String> {
    let (drive, rest) = path.split_once(':')?;
    if !drive.eq_ignore_ascii_case("alias") {
        return None;
    }
    let name = rest.strip_prefix(['\\', '/']).unwrap_or(rest);
    (!name.is_empty() && !name.contains(['*', '?', '[', '\\', '/'])).then(|| name.to_string())
}

/// A name without the scope in front of it (`global:f` is `f`).
fn unscoped(name: &str) -> &str {
    ["global:", "script:", "local:", "private:"]
        .iter()
        .find_map(|scope| name.strip_prefix(scope))
        .unwrap_or(name)
}

impl Walker<'_> {
    /// Read the aliases and functions the line sets, before any of its
    /// commands is judged (see [`Aliases`]): `Set-Alias`, `New-Alias`, `Set-Item
    /// Alias:NAME`, `$alias:NAME = …`, and `$function:NAME = …` with a body
    /// that is not a block written out. A name only known when it runs, and
    /// a name the line may already have run as a command (a script this line
    /// runs sets it), make the line unknown.
    pub(super) fn define(&mut self, root: Node<'_>) {
        let mut found = Vec::new();
        unit::for_each_node(root, |node| match node.kind() {
            kinds::COMMAND => found.extend(self.alias_command(node)),
            kinds::ASSIGNMENT_EXPRESSION => found.extend(self.assigned_name(node)),
            _ => {}
        });
        for Setting { name, stands } in found {
            let Some(name) = name else {
                self.split.problem(Problem::Unknown);
                continue;
            };
            match self.split.powershell.aliases.set(&name, stands) {
                Set::Noted => {
                    // Only a script the line runs can set a name after a
                    // command of that name was judged: that command may run
                    // after it (in a function body, a loop, a trap).
                    let judged = self.split.output.units.iter().any(|unit| {
                        unit.shell == Shell::PowerShell
                            && unit
                                .program
                                .known()
                                .is_some_and(|program| program.eq_ignore_ascii_case(&name))
                    });
                    if judged {
                        self.split.problem(Problem::Unknown);
                    }
                }
                Set::Over { first: true } => self.split.problem(Problem::Unknown),
                Set::Again | Set::Over { first: false } => {}
            }
        }
    }

    /// The aliases a command sets: `Set-Alias` and `New-Alias` (`sal`,
    /// `nal`), `Set-Item` (`si`) on paths of the `Alias:` drive, and
    /// `Import-Alias` (`ipal`), whose names are in a file. A name
    /// is `None` when it is only known when it runs: given by a variable or a
    /// splat, or not given at all, as both cmdlets also take their name from
    /// the properties of what the pipeline hands them. The text is the
    /// command's.
    fn alias_command(&self, node: Node<'_>) -> Vec<Setting> {
        let Some(key) = self.command_key(node) else {
            return Vec::new();
        };
        if !matches!(
            key.as_str(),
            "set-alias" | "new-alias" | "set-item" | "import-alias"
        ) {
            return Vec::new();
        }
        // `Import-Alias` sets every alias in a file, which the line may have
        // written itself: their names are only known when it runs.
        if key == "import-alias" {
            return vec![Setting::new(None, Stands::Unknown)];
        }
        let bound = self.bound_args(node);
        let splat = node
            .child_by_field_name("command_elements")
            .is_some_and(|elements| {
                let mut cursor = elements.walk();
                let any = elements
                    .named_children(&mut cursor)
                    .any(|element| is_splat(element, self.source));
                any
            });
        let target = |value: Option<&Arg>| match value {
            Some(Arg::Known(command)) => Stands::Command(command.clone()),
            _ => Stands::Unknown,
        };
        let unknown = || vec![Setting::new(None, Stands::Unknown)];
        if key == "set-item" {
            let params = bound.params(&SET_ITEM);
            let (path, value) = by_position(&params, &["path", "literalpath"], &["value"]);
            // No path: it may come from what the pipeline hands it.
            let Some(path) = path else {
                return unknown();
            };
            let stands = target(value);
            // A list of paths sets each one.
            return bound
                .items(path)
                .iter()
                .filter_map(|path| alias_item(path.known()?))
                .map(|name| Setting::new(Some(name), stands.clone()))
                .collect();
        }
        let params = bound.params(&SET_ALIAS);
        let (name, value) = by_position(&params, &["name"], &["value"]);
        // A splat may hold the name, or the value, or both.
        if splat && !(params.has(&["name"]) && params.has(&["value"])) {
            return unknown();
        }
        match name {
            Some(name) => vec![Setting::new(
                name.known().map(str::to_string),
                target(value),
            )],
            None => unknown(),
        }
    }

    /// The names an assignment sets: `$alias:x = 'Remove-Item'` an alias,
    /// `$function:f = $b` a function whose body is only known when it runs
    /// (a block written out is read where it stands, as the body it is).
    /// With several targets (`$alias:x, $y = 'Remove-Item', 1`) each takes
    /// the value in its place, and the last one what is left, so a target
    /// whose value cannot be paired so is only known when it runs. A target
    /// may be in parentheses (`($alias:x) = …`). Any other variable of the
    /// `Alias:` or `Function:` drive on the left side, which the guard does
    /// not read as a target, is taken to set its name to what is only known
    /// when it runs.
    fn assigned_name(&self, node: Node<'_>) -> Vec<Setting> {
        let (Some(whole), Some(value)) = (node.named_child(0), node.child_by_field_name("value"))
        else {
            return Vec::new();
        };
        let left = assigned_list(whole);
        let targets: Vec<Option<Node<'_>>> = match left.kind() {
            kinds::ARRAY_LITERAL_EXPRESSION if left.named_child_count() > 1 => {
                let mut cursor = left.walk();
                let targets = left
                    .named_children(&mut cursor)
                    .map(assigned_variable)
                    .collect();
                targets
            }
            _ => vec![assigned_variable(left)],
        };
        let value = blocks::unwrap(value);
        // The value each target takes, when it is written out.
        let values: Vec<Node<'_>> = if targets.len() == 1 {
            vec![value]
        } else if value.kind() == kinds::ARRAY_LITERAL_EXPRESSION {
            let mut cursor = value.walk();
            let values: Vec<Node<'_>> = value.named_children(&mut cursor).collect();
            if values.len() == targets.len() {
                values
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let mut found = Vec::new();
        for (at, target) in targets.iter().enumerate() {
            let Some(name) = target.and_then(|target| scoped_variable_name(target, self.source))
            else {
                continue;
            };
            let value = values.get(at).copied();
            if let Some(alias) = name.strip_prefix("alias:") {
                let stands = match value.map(|value| self.expr(blocks::unwrap(value))) {
                    Some(Arg::Known(command)) => Stands::Command(command),
                    _ => Stands::Unknown,
                };
                found.push(Setting::new(Some(unscoped(alias).to_string()), stands));
            } else if let Some(function) = name.strip_prefix("function:") {
                if !value.is_some_and(blocks::written) {
                    found.push(Setting::new(
                        Some(unscoped(function).to_string()),
                        Stands::Function,
                    ));
                }
            }
        }
        // Fail closed on a target the guard does not read as one.
        for variable in left_variables(whole) {
            if targets.contains(&Some(variable)) {
                continue;
            }
            let Some(name) = scoped_variable_name(variable, self.source) else {
                continue;
            };
            if let Some(alias) = name.strip_prefix("alias:") {
                found.push(Setting::new(
                    Some(unscoped(alias).to_string()),
                    Stands::Unknown,
                ));
            } else if let Some(function) = name.strip_prefix("function:") {
                found.push(Setting::new(
                    Some(unscoped(function).to_string()),
                    Stands::Function,
                ));
            }
        }
        found
    }
}
