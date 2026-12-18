// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Reading a command: its name, what it downloads, the variables it sets
//! and the files it reads.

use super::blocks;
use tree_sitter::Node;

use super::{is_script_block, is_splat, variables, Walker};
use crate::powershell::kinds;
use crate::program::DOWNLOADERS;
use crate::unit::{Arg, Stage};
use crate::{unit, Shell};

impl Walker<'_> {
    /// The units `node` runs: the program it names, and each command an
    /// alias the line sets may make that name run instead (see
    /// [`Self::readings`]). Their keys, for the walk to know a
    /// `ForEach-Object` block or an event's.
    pub(super) fn command(&mut self, node: Node<'_>, stage: Option<Stage>) -> Vec<String> {
        let Some(name) = node.child_by_field_name("command_name") else {
            return Vec::new();
        };
        let program = self.name(name);
        let mut keys = Vec::new();
        for (at, program) in self.readings(&program).into_iter().enumerate() {
            // What an alias may run instead may not run at all: the name
            // may still be its own program (the alias set in a branch, or
            // refused, as a read-only built-in one is).
            let instead = usize::from(at > 0);
            keys.extend(self.with_branches(instead, |walker| {
                walker.reading(node, stage, program, at == 0)
            }));
        }
        keys
    }

    /// Whether the code under `node` downloads: a download cmdlet or a .NET
    /// call such as `(New-Object Net.WebClient).DownloadString(…)`.
    pub(super) fn downloads(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node(node, |inner| match inner.kind() {
            kinds::COMMAND => {
                if let Some(Arg::Known(name)) = inner
                    .child_by_field_name("command_name")
                    .map(|name| self.name(name))
                {
                    found |= DOWNLOADERS.contains(&unit::key(&name, Shell::PowerShell).as_str());
                }
            }
            // `(…).DownloadString('url')`, which the grammar reads as a member
            // and its call, or a member alone when it is an argument.
            kinds::INVOKATION_EXPRESSION | kinds::MEMBER_ACCESS => {
                let mut cursor = inner.walk();
                let member = inner
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == kinds::MEMBER_NAME)
                    .map(|member| unit::text(&member, self.source).to_ascii_lowercase());
                // `GetString` decodes bytes (`Encoding.GetString`) and
                // downloads nothing; `HttpClient.GetStringAsync` does.
                found |= member.is_some_and(|member| {
                    member.starts_with("download") || member == "getstringasync"
                });
            }
            _ => {}
        });
        found
    }

    /// Whether the action of a `Register-*Event` command is not a script
    /// block written out, which the walk reads where it stands. The action is
    /// the `-Action` parameter or, by position, the last of the parameters
    /// the command's names leave to be given by position (the docs' order:
    /// `Register-EngineEvent` takes its source then its action;
    /// `Register-ObjectEvent` the object, its event, the source, then the
    /// action; the others a class or query, the source, then the action). A
    /// splat (`@p`) may hold any of them.
    pub(super) fn action_unread(&self, node: Node<'_>, key: &str) -> bool {
        let Some(elements) = node.child_by_field_name("command_elements") else {
            return false;
        };
        let slots: &[&[&str]] = match key {
            "register-engineevent" => &[&["sourceidentifier"], &["action"]],
            "register-objectevent" => &[
                &["inputobject"],
                &["eventname"],
                &["sourceidentifier"],
                &["action"],
            ],
            "register-wmievent" => &[&["class", "query"], &["sourceidentifier"], &["action"]],
            _ => &[&["classname", "query"], &["sourceidentifier"], &["action"]],
        };
        let mut bound = vec![false; slots.len()];
        // Parameters that take a value but are not given by position.
        let named = [
            "messagedata",
            "maxtriggercount",
            "namespace",
            "computername",
            "credential",
            "timeout",
            "operationtimeoutsec",
            "cimsession",
            "querydialect",
        ];
        let mut named_action = None;
        let mut positional = Vec::new();
        // What the next value belongs to: `Some(true)` the action,
        // `Some(false)` another parameter.
        let mut takes: Option<bool> = None;
        let mut cursor = elements.walk();
        for element in elements.named_children(&mut cursor) {
            match element.kind() {
                kinds::COMMAND_ARGUMENT_SEP | kinds::COMMENT | kinds::REDIRECTION => continue,
                kinds::COMMAND_PARAMETER => {
                    let name = unit::text(&element, self.source)
                        .trim_start_matches('-')
                        .to_ascii_lowercase();
                    let slot = slots
                        .iter()
                        .position(|names| names.iter().any(|full| full.starts_with(&name)));
                    takes = match slot {
                        _ if name.is_empty() => None,
                        Some(slot) if slot + 1 == slots.len() => Some(true),
                        Some(slot) => {
                            bound[slot] = true;
                            Some(false)
                        }
                        None if named.iter().any(|full| full.starts_with(&name)) => Some(false),
                        None => None,
                    };
                    continue;
                }
                _ => {}
            }
            if is_splat(element, self.source) {
                return true;
            }
            match takes.take() {
                Some(true) => named_action = Some(self.block(element)),
                Some(false) => {}
                None => positional.push(self.block(element)),
            }
        }
        if let Some(block) = named_action {
            return !block;
        }
        let place = bound.iter().filter(|bound| !**bound).count() - 1;
        positional.get(place).is_some_and(|block| !block)
    }

    /// What the grammar says of an argument: a block written out, a splat,
    /// and whether it follows a comma.
    pub(super) fn shape(&self, node: Node<'_>, joined: bool) -> blocks::Shape {
        blocks::Shape {
            block: self.block(node),
            splat: is_splat(node, self.source),
            joined,
            listing: self.holds.contains(&node.id()),
            plain: self.variables.inert(node, self.source),
        }
    }

    /// Whether `node` is a script block written out, or a variable the line
    /// sets to one before it (`$sb = { … }; Invoke-Command $sb`): the block is
    /// read where it is written.
    pub(super) fn block(&self, node: Node<'_>) -> bool {
        is_script_block(node)
            || self.variables.held(node, self.source) == Some(variables::Held::Block)
    }

    /// `switch -File f`: the lines of `f`, read as a `Get-Content` of it. The
    /// grammar keeps the file as text, so the command is read again from it
    /// (`"$HOME\.ssh\id_rsa"` is a string the reader resolves), as a script
    /// one level deeper, which counts against the budget of what is read
    /// again.
    pub(super) fn switch_file(&mut self, condition: Node<'_>) {
        let Some(file) = condition
            .named_child(0)
            .filter(|child| child.kind() == kinds::SWITCH_FILENAME)
        else {
            return;
        };
        let text = unit::text(&file, self.source).trim();
        if text.is_empty() {
            return;
        }
        let command = format!("Get-Content {text}");
        unit::script_in(
            self.split,
            &command,
            Shell::PowerShell,
            self.depth + 1,
            true,
        );
    }
}
