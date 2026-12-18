// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The walk of the declaration builtins and of `unset`: what they define, forget or leave unread.

use tree_sitter::Node;

use super::assignments::{
    declaration_fails, declared_name, effects_of_declaration, plain_name, Declared,
};
use super::Walker;
use crate::brace::Spelled;
use crate::posix::kinds;
use crate::unit::{Arg, Flag, Stage};
use crate::{brace, dotglob, startup, unit};

impl Walker<'_> {
    /// `unset`, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    pub(super) fn unset_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.note_assigned(true);
        let mut cursor = node.walk();
        let names: Vec<&str> = node
            .named_children(&mut cursor)
            .map(|name| unit::text(&name, self.source))
            .collect();
        let function = names
            .iter()
            .any(|name| name.starts_with('-') && !name.starts_with("--") && name.contains('f'));
        if !function && names.contains(&dotglob::GLOBIGNORE) {
            self.split.show(Flag::Bash, stage.is_none());
        }
        if !function {
            self.forget_unset(node);
        }
        self.children(node, stage, level);
    }

    /// The variables `unset` takes out (see [`Self::forget`]).
    pub(super) fn forget_unset(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let names: Vec<Arg> = node
            .named_children(&mut cursor)
            .filter(|word| !unit::text(word, self.source).starts_with('-'))
            .map(|word| self.arg(word))
            .collect();
        for name in names.iter().filter_map(declared_name) {
            self.forget(name.0.as_deref());
        }
    }

    /// `export`, `declare` and their kind, kept out of `node`, which the walk
    /// recurses through.
    #[inline(never)]
    pub(super) fn declaration_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // What it gives a variable is not surely what the variable holds
        // when the declaration may fail (see [`declaration_fails`]).
        let fails = self.declaration_may_fail(node);
        let effects = self.declaration_effects(node);
        // What an attribute does to a value counts for the assignments of
        // the declaration that gives it, and what comes after.
        self.declares(&effects, true);
        self.with_failing(usize::from(fails), |walker| {
            walker.declaration_read(node, stage, level);
        });
        self.declares(&effects, false);
    }

    /// What the declaration `node` does to the variables it names (see
    /// [`effects_of_declaration`]).
    pub(super) fn declaration_effects(&self, node: Node<'_>) -> Declared {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return Declared::default();
        };
        let mut cursor = node.walk();
        let words: Vec<Arg> = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                kinds::VARIABLE_ASSIGNMENT => {
                    Arg::Unknown(unit::text(&child, self.source).to_string())
                }
                _ => self.arg(child),
            })
            .collect();
        effects_of_declaration(unit::text(&keyword, self.source), &words)
    }

    /// Note what a declaration does to the variables it names: `before` it
    /// is read, the attributes that change the values it gives; after, what
    /// makes the assignments after it fail or take the variable out of what
    /// programs are given (`export -n` of `ZIPOPT` leaves `ZIP` to read).
    pub(super) fn declares(&mut self, effects: &Declared, before: bool) {
        if before {
            if effects.attributes.is_some() {
                for name in &effects.names {
                    self.split.lock(name.as_deref(), effects.attributes);
                }
            }
            return;
        }
        for target in &effects.references {
            self.refer(target.as_deref());
        }
        if effects.locks || effects.unexports {
            for name in &effects.names {
                self.split.lock(name.as_deref(), None);
            }
        }
        if effects.unexports {
            for name in &effects.names {
                self.forget(name.as_deref());
            }
        }
    }

    /// The value `value` an assignment gives `name`, when `name` is a
    /// nameref: a plain name makes it another name for that variable, as
    /// `declare -n NAME=target` does (see [`Self::refer`]).
    pub(super) fn reference_assigned(&mut self, name: &str, value: &Arg) {
        let name = name.split('[').next().unwrap_or(name);
        if !self.split.is_reference(name) {
            return;
        }
        // A value that is no name (`R=-m`) is assigned to what `R` stands
        // for, which is known; one only known when it runs may be a name.
        match value.known() {
            Some(text) => {
                if let Some(target) = plain_name(text) {
                    self.refer(Some(&target));
                }
            }
            None => self.refer(None),
        }
    }

    /// A variable `declare -n` makes another name stand for is assigned
    /// through it, which the guard does not follow: what it holds is one
    /// more value only known when it runs. `None` for a variable only known
    /// when it runs.
    pub(super) fn refer(&mut self, target: Option<&str>) {
        match target {
            None => self.forget(None),
            Some(name) if !startup::named_file(name) => {
                let value = Arg::Unknown(format!("{name} through a reference"));
                self.with_branches(1, |walker| {
                    walker.split.note_variable(name, value, false, walker.depth);
                });
            }
            Some(_) => {}
        }
    }

    /// `unset` and `export -n` take the variable out (see [`Split::forget`]).
    pub(super) fn forget(&mut self, name: Option<&str>) {
        self.split.forget(name, false);
    }

    /// Whether the declaration `node` may fail (see [`declaration_fails`]).
    pub(super) fn declaration_may_fail(&self, node: Node<'_>) -> bool {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return false;
        };
        let mut cursor = node.walk();
        let words = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                kinds::VARIABLE_ASSIGNMENT => {
                    Arg::Unknown(unit::text(&child, self.source).to_string())
                }
                _ => self.arg(child),
            });
        // Only the words up to the first name are read.
        let mut options = Vec::new();
        for word in words {
            let name = word
                .known()
                .is_none_or(|text| !text.starts_with(['-', '+']))
                || matches!(word.known(), Some("--"));
            options.push(word);
            if name {
                break;
            }
        }
        declaration_fails(unit::text(&keyword, self.source), &options)
    }

    /// [`Self::declaration_node`]'s reading of the declaration.
    pub(super) fn declaration_read(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.cut_children(node) {
            self.split.read_as_two(Some(node.kind()));
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() != kinds::VARIABLE_ASSIGNMENT && self.arg_hides(child) {
                self.split.hide();
            }
            if child.kind() != kinds::VARIABLE_ASSIGNMENT {
                self.exported_options(child);
                let text = unit::text(&child, self.source);
                // What the declaration is given is read as written: a brace
                // list in it makes words the guard does not read for what it
                // sets.
                if brace::spell(text, self.split) != Spelled::Plain {
                    self.split.unspelled(Some(text));
                }
                let written = startup::Written {
                    expanded: text.contains(['$', '`']),
                    pwd: text.contains("PWD"),
                };
                self.startup_words(&[self.arg(child)], written);
            }
        }
        self.declaration(node, stage);
        self.children(node, stage, level);
    }
}

impl Walker<'_> {
    /// The variable `operand`, the left side of an arithmetic assignment
    /// or the operand of one that counts, is set to a value only known when
    /// it runs. One spelled with an expansion may be any variable.
    pub(super) fn set_by_operand(&mut self, operand: Node<'_>) {
        let text = unit::text(&operand, self.source).trim();
        let name = if text.contains(['$', '`']) {
            Arg::Unknown(text.to_string())
        } else {
            Arg::Known(text.to_string())
        };
        self.set_by_reading(&name, Arg::Unknown(text.to_string()));
    }
}
