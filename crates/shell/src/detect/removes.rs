// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Extraction of delete and move-source operations (`rm`, `unlink`, `Remove-Item`, `mv`, etc.).

use super::Checker;
use crate::path;
use crate::unit::{has_flag, has_switch, Arg, Unit};
use crate::Shell;

/// Whether a delete follows a symlink named directly as an operand.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OfLink {
    Itself,
    Followed,
}

impl Checker<'_> {
    pub(super) fn delete(&mut self, unit: &Unit, targets: &[&Arg]) {
        self.delete_all(unit, targets, OfLink::Followed);
    }

    pub(super) fn delete_link(&mut self, unit: &Unit, targets: &[&Arg]) {
        let link = if unit.acts.followed {
            OfLink::Followed
        } else {
            OfLink::Itself
        };
        self.delete_all(unit, targets, link);
    }

    fn delete_all(&mut self, unit: &Unit, targets: &[&Arg], link: OfLink) {
        let recursive = delete_is_recursive(unit);
        let dir = unit.dir.as_deref();
        for target in targets {
            let (found, _) = self.expand(unit, target);
            for arg in found {
                let was_whole = arg.known().and_then(path::whole_folder).is_some();
                let arg = match arg.known().and_then(path::whole_folder) {
                    Some(folder) => Arg::Known(folder.to_string()),
                    None => arg,
                };
                self.record_op(crate::detect::collector::RecordSpec {
                    op: crate::OpKind::Delete,
                    dir,
                    arg: &arg,
                    shell: unit.shell,
                    mode: crate::targets::TargetMode {
                        recursive: was_whole || recursive,
                        follows_links: link == OfLink::Followed,
                    },
                    certainty: crate::Certainty::Exact,
                });
            }
        }
    }

    pub(super) fn move_from(&mut self, unit: &Unit, sources: &[&Arg]) {
        let dir = unit.dir.as_deref();
        for source in sources {
            self.record_op(crate::detect::collector::RecordSpec {
                op: crate::OpKind::MoveSource,
                dir,
                arg: source,
                shell: unit.shell,
                mode: crate::targets::TargetMode::default(),
                certainty: crate::Certainty::Exact,
            });
        }
    }
}

/// Whether `unit` deletes recursively (`rm -r`, `rimraf`, `rd /s`, `del /s`, `Remove-Item -Recurse`).
fn delete_is_recursive(unit: &Unit) -> bool {
    let Some(key) = unit.key() else {
        return false;
    };
    let args = unit.args.as_slice();
    match key.as_str() {
        "rm" | "srm" => {
            has_flag(args, Some('r'), Some("recursive")) || has_flag(args, Some('R'), None)
        }
        "rimraf" | "del-cli" | "premove" | "rmrf" | "find" | "rsync" | "robocopy" => true,
        "rd" | "rmdir" | "del" | "erase" if unit.shell == Shell::Cmd => has_switch(args, "s"),
        "remove-item" => crate::powershell::Params::read(args)
            .named
            .iter()
            .any(|(name, _)| "recurse".starts_with(name.as_str())),
        _ => false,
    }
}
