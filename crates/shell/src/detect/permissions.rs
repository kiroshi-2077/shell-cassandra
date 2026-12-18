//! Permission, ownership, and ACL mutations (`chmod`, `chown`, `chgrp`, `icacls`, `takeown`, `Set-Acl`).

use crate::detect::files::item_paths;
use crate::detect::Checker;
use crate::powershell::{Params, SET_ACL};
use crate::unit::{has_flag, has_switch, operands, plain, Arg, Unit};
use crate::Shell;

impl Checker<'_> {
    /// Extract permission/ownership/ACL operations for `key`.
    pub(super) fn permissions_cmd(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        match key {
            "chmod" | "chown" | "chgrp" => {
                let (_, targets) = mode_and_targets(args);
                self.permissions(unit, &targets);
            }
            "icacls" | "cacls" => {
                if let Some(target) = plain(args).first() {
                    self.permissions(unit, &[target]);
                }
            }
            "takeown" => {
                if let Some(target) = takeown_target(args) {
                    self.permissions(unit, &[&target]);
                }
            }
            "set-acl" => {
                let params = Params::cmdlet(args, &SET_ACL);
                let targets = item_paths(unit, &params, &["path", "literalpath", "inputobject"]);
                let targets = self.listed_paths(unit, targets);
                let refs: Vec<&Arg> = targets.iter().collect();
                self.permissions(unit, &refs);
            }
            _ => {}
        }
    }

    /// Record permission, ownership, or ACL changes (`chmod`, `chown`, `icacls`, `Set-Acl`).
    fn permissions(&mut self, unit: &Unit, targets: &[&Arg]) {
        let follows = unit.shell == Shell::Posix
            && crate::effect::flagged(&unit.args, 'L', &["dereference"])
            && crate::effect::flagged(&unit.args, 'R', &["recursive"]);
        let recursive = perm_is_recursive(unit);
        for target in targets {
            self.record_op(crate::detect::collector::RecordSpec {
                op: crate::OpKind::ChmodOrChown,
                dir: unit.dir.as_deref(),
                arg: target,
                shell: unit.shell,
                mode: crate::targets::TargetMode {
                    recursive,
                    follows_links: follows,
                },
                certainty: crate::Certainty::Exact,
            });
        }
    }
}

/// First operand (mode or owner) and remaining path targets for `chmod`/`chown`/`chgrp`.
fn mode_and_targets(args: &[Arg]) -> (Option<&Arg>, Vec<&Arg>) {
    let reference = args
        .iter()
        .take_while(|arg| arg.known() != Some("--"))
        .any(|arg| {
            arg.known()
                .is_some_and(|text| text == "--reference" || text.starts_with("--reference="))
        });
    let ops = operands(args, &["--reference", "--from"]);
    if reference {
        return (None, ops);
    }
    match ops.split_first() {
        Some((&first, rest)) => (Some(first), rest.to_vec()),
        None => (None, Vec::new()),
    }
}

/// The path `takeown /F <path>` targets.
fn takeown_target(args: &[Arg]) -> Option<Arg> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        let lower = text.to_ascii_lowercase();
        if lower == "/f" || lower == "-f" {
            return iter.next().cloned();
        }
        if let Some(rest) = lower
            .strip_prefix("/f:")
            .or_else(|| lower.strip_prefix("-f:"))
        {
            let original = &text[text.len() - rest.len()..];
            return Some(Arg::Known(original.to_string()));
        }
    }
    None
}

/// Whether `unit` changes permissions/ownership recursively (`chmod -R`, `chown -R`, `icacls /T`).
fn perm_is_recursive(unit: &Unit) -> bool {
    let args = unit.args.as_slice();
    match unit.shell {
        Shell::Posix => has_flag(args, Some('R'), Some("recursive")),
        Shell::Cmd | Shell::PowerShell => {
            has_switch(args, "t") || has_switch(args, "r") || has_flag(args, Some('R'), None)
        }
    }
}
