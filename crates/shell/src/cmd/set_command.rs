//! What `call set` and the Terraform command line a cmd line holds assign.

use tree_sitter::Node;

use super::{
    expand, unescape, unquoted_any, unquoted_operator, without_substitutions, Scan, Walker,
};
use crate::cmd::kinds;
use crate::unit::Arg;
use crate::zipopt::Names;
use crate::{startup, unit};

impl Walker<'_> {
    /// `call set NAME=value`: `call` runs the line it is given in this
    /// cmd, so the variable is set as `set` sets it (`call call set` is two
    /// of them, and the carets are taken off as for `set`). The text `raw` is
    /// the statement: a switch (`/a`, `/p`) or a value with a variable cmd
    /// expands (`%X%`, `!X!`) is only known when it runs, and so is a name
    /// written with one.
    #[inline(never)]
    pub(super) fn called_set(&mut self, raw: &str) {
        let decoded = unescape(raw);
        let mut rest = decoded.as_str();
        let mut calls = 0;
        // Each `call` in front of the line runs what follows it.
        while let Some(after) = rest
            .get(..4)
            .filter(|word| word.eq_ignore_ascii_case("call"))
            .and_then(|_| rest.get(4..))
            .filter(|after| after.is_empty() || after.starts_with([' ', '\t']))
        {
            rest = after.trim_start();
            calls += 1;
        }
        let Some(rest) = (calls > 0)
            .then_some(rest)
            .filter(|rest| {
                rest.get(..3)
                    .is_some_and(|word| word.eq_ignore_ascii_case("set"))
            })
            .and_then(|rest| rest.get(3..))
            .filter(|rest| rest.starts_with([' ', '\t']))
        else {
            return;
        };
        let rest = rest.trim();
        let switched = rest.starts_with('/');
        let rest = if switched {
            rest.trim_start_matches(|c: char| !c.is_whitespace())
        } else {
            rest
        };
        let text = rest.replace('"', "");
        let unknown = Arg::Unknown(raw.to_string());
        let Some((name, value)) = text.trim().split_once('=') else {
            // `call set /p NAME` and the like: the name may be any.
            self.split
                .note_variable("TF_CLI_ARGS", unknown.clone(), true, self.depth);
            startup::environment(self.split, None, unknown, self.depth);
            return;
        };
        let (name, value) = (name.trim(), value.trim());
        if name.contains(['%', '!']) {
            self.split
                .note_variable("TF_CLI_ARGS", unknown.clone(), true, self.depth);
            startup::environment(self.split, None, unknown, self.depth);
            return;
        }
        let value = if switched || value.contains(['%', '!', '&', '|', '<', '>']) {
            unknown
        } else {
            Arg::Known(value.to_string())
        };
        self.split.note_variable(name, value, true, self.depth);
    }

    /// `set TF_CLI_ARGS=-destroy`, `set "TF_CLI_ARGS_apply=-destroy"`:
    /// terraform reads the value as arguments of its command, in any later
    /// command that runs it, as `zip` reads `ZIPOPT` (and `ZIP`) as options. cmd reads the names of variables in any case.
    /// The value ends at an unquoted `&` or `|`; one with a switch (`set /p`
    /// reads it from the input) or a variable cmd expands later (`!X!`) is
    /// only known when it runs. `set /a` gives a number, which holds no
    /// flag.
    pub(super) fn tf_cli_args(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let mut children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // `set /p NAME=prompt`: the grammar holds the name a level down.
        if let Some(prompt) = children
            .iter()
            .find(|child| child.kind() == kinds::PROMPT_ASSIGNMENT)
            .copied()
        {
            let mut cursor = prompt.walk();
            children.extend(prompt.named_children(&mut cursor));
        }
        let source = unit::text(&node, self.source);
        if self.sets_arithmetic(&children, source) {
            return;
        }
        // `set %n%=x.sh`: a name only known when it runs may be `BASH_ENV`.
        if children
            .iter()
            .any(|child| child.kind() == kinds::VARIABLE_REFERENCE)
        {
            startup::environment(
                self.split,
                None,
                Arg::Unknown(source.to_string()),
                self.depth,
            );
        }
        let Some(written_name) = children
            .iter()
            .find(|child| child.kind() == kinds::VARIABLE_NAME)
            .map(|name| unit::text(name, self.source).trim())
        else {
            return;
        };
        let Some(target) = Target::of(written_name) else {
            return;
        };
        let value = self.written_value(&children, source, target.terraform.as_deref());
        if let Some(name) = &target.terraform {
            self.split.note_ruby_pwd(name, source);
        }
        self.store(&target, written_name, source, value);
    }

    /// `set /a BASH_ENV=1`: a number, which still names a file a bash the
    /// line starts runs first. Whether `children` hold an arithmetic
    /// assignment, which is all there is to read.
    fn sets_arithmetic(&mut self, children: &[Node<'_>], source: &str) -> bool {
        let Some(sum) = children
            .iter()
            .find(|child| child.kind() == kinds::ARITHMETIC_ASSIGNMENT)
        else {
            return false;
        };
        let text = unit::text(sum, self.source);
        for name in arithmetic_names(text) {
            if startup::named_file(name) {
                startup::environment(
                    self.split,
                    Some(name),
                    Arg::Unknown(source.to_string()),
                    self.depth,
                );
            }
        }
        true
    }

    /// The value a `set` of a variable cmd or a program it starts reads
    /// gives it, as an argument.
    fn written_value(&self, children: &[Node<'_>], source: &str, terraform: Option<&str>) -> Arg {
        let plain = children.iter().all(|child| {
            matches!(
                child.kind(),
                kinds::SET_KEYWORD
                    | kinds::VARIABLE_NAME
                    | kinds::ASSIGNMENT_VALUE
                    | kinds::QUOTED_ASSIGNMENT_VALUE
            )
        });
        let written = children
            .iter()
            .find(|child| {
                matches!(
                    child.kind(),
                    kinds::ASSIGNMENT_VALUE | kinds::QUOTED_ASSIGNMENT_VALUE
                )
            })
            .map_or("", |value| {
                let text = unit::text(value, self.source);
                if value.kind() == kinds::QUOTED_ASSIGNMENT_VALUE {
                    text
                } else {
                    unquoted_operator(text).map_or(text, |at| &text[..at])
                }
            });
        // A `%…%` that holds a quote or an operator is only known when it
        // runs: what is written around it still is the value, and a flag
        // there (`-destroy`) is read as written.
        let value = if let Scan::Opaque(end) = unquoted_any(source, &['&', '|']) {
            let after = source.split_once('=').map_or("", |(_, value)| value);
            let end = end
                .and_then(|at| at.checked_sub(source.len() - after.len()))
                .unwrap_or(after.len());
            let written = without_substitutions(after.get(..end).unwrap_or(after));
            Some(written.replace('"', "").trim().to_string())
        } else if plain && !written.contains('!') {
            expand(written.trim_matches('"').trim(), self.split)
        } else {
            None
        };
        // A `~` the value starts with is a folder of that name, not the home
        // directory, which cmd does not expand (`set HOME=~`).
        let literal_tilde = terraform.is_some_and(|name| unit::SETTINGS_VARIABLES.contains(&name))
            && source
                .split_once('=')
                .is_some_and(|(_, after)| after.trim_start_matches(['"', ' ']).starts_with('~'));
        let value = value.map(|text| {
            if literal_tilde && text.starts_with('~') {
                format!(".\\{text}")
            } else {
                text
            }
        });
        value.map_or_else(|| Arg::Unknown(source.to_string()), Arg::Known)
    }

    /// Give the variable `target` names its value, where the line's state
    /// keeps it.
    fn store(&mut self, target: &Target, written_name: &str, source: &str, value: Arg) {
        // `set BASH_ENV=x.sh`: a bash the line starts runs the file first.
        if target.startup || target.function {
            // The grammar reads a name up to a `%`: the `%%` that ends the
            // name of a function is part of it as written.
            let name = source
                .trim_start()
                .get(3..)
                .map(|rest| rest.trim_start().trim_start_matches('"'))
                .and_then(|rest| rest.split_once('='))
                .map(|(spelled, _)| spelled.trim())
                .filter(|spelled| target.function && spelled.starts_with(written_name))
                .unwrap_or(written_name);
            startup::environment(self.split, Some(name), value, self.depth);
            return;
        }
        match &target.terraform {
            Some(name) => self.split.note_argument_variable(name.clone(), value),
            // `set NODE_OPTIONS=--require ./x.js`: every node a later
            // command starts loads it first.
            None if target.node_options => self.split.program_env.node_options.push(value),
            None => {
                let sure = self.split.sure();
                self.split
                    .program_env
                    .zip_env
                    .set(written_name, &value, Names::Folded, sure);
            }
        }
    }
}

/// What a variable a `set` writes is read for.
struct Target {
    node_options: bool,
    /// The name of a variable terraform reads as arguments.
    terraform: Option<String>,
    /// A file a bash the line starts runs first.
    startup: bool,
    /// `set "BASH_FUNC_f%%=() { … }"`: a function a bash the line starts
    /// defines.
    function: bool,
}

impl Target {
    /// What the variable `name` is read for, or `None` when the guard does
    /// not read it at all.
    fn of(name: &str) -> Option<Self> {
        // `ZIPOPT` and `ZIP`, which `zip` reads as options.
        let zip = name.eq_ignore_ascii_case("ZIPOPT") || name.eq_ignore_ascii_case("ZIP");
        let target = Self {
            node_options: name.eq_ignore_ascii_case("NODE_OPTIONS"),
            terraform: unit::argument_variable(name),
            startup: startup::named_file(name),
            function: startup::function_variable(name, true),
        };
        let read = zip
            || target.node_options
            || target.terraform.is_some()
            || target.startup
            || target.function;
        read.then_some(target)
    }
}

/// The names `set /a` gives a value to (`set /a a=1, BASH_ENV+=2`): before
/// each `=` of an assignment, or of an operator and `=`, in each part
/// between commas, without the quotes and the switch it is written with. A
/// name with `%` or `!` in it is only known when it runs, and may be any.
pub(super) fn arithmetic_names(text: &str) -> Vec<&str> {
    let text = text.trim_start();
    let text = text
        .get(..2)
        .filter(|head| head.eq_ignore_ascii_case("/a"))
        .map_or(text, |_| &text[2..]);
    text.split(',')
        .filter_map(|part| {
            let (name, _) = part.split_once('=')?;
            let name = name
                .trim_end_matches(['+', '-', '*', '/', '%', '&', '|', '^', '<', '>'])
                .trim()
                .trim_matches(['"', '(', ' ']);
            Some(if name.contains(['%', '!']) {
                "BASH_ENV"
            } else {
                name
            })
        })
        .collect()
}
