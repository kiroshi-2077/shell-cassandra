//! Mutation scopes and copy destination handling.

use crate::targets::TargetMode;
use crate::unit::{Arg, Flagged};
use crate::{Certainty, OpKind, Shell};

use super::collector::RecordSpec;
use super::{Checker, CONTENTS};

/// Parameters passed from `copy_into` when recording copy/move/link write targets.
pub(super) struct CopyOp<'a> {
    pub(super) shell: Shell,
    pub(super) dir: Option<&'a Arg>,
    pub(super) leaves: &'a [&'a str],
    pub(super) destination: &'a Arg,
    pub(super) folder_for_sure: bool,
    pub(super) recursive: bool,
}

impl Checker<'_> {
    /// An unread flag can only make the enclosed mutations possible.
    pub(super) fn flagged(&mut self, flagged: Flagged, act: impl FnOnce(&mut Self)) {
        match flagged {
            Flagged::Absent => {}
            Flagged::Written => act(self),
            Flagged::Unread => self.with_ops_possible(act),
        }
    }

    /// Run `act` with recursive target marking forced when `on` is true.
    pub(super) fn with_ops_recursive<R>(
        &mut self,
        on: bool,
        act: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if on {
            self.ops.push_recursive();
        }
        let result = act(self);
        if on {
            self.ops.pop_recursive();
        }
        result
    }

    /// Run `act` with all recorded ops clamped to [`Certainty::Possible`].
    pub(super) fn with_ops_possible<R>(&mut self, act: impl FnOnce(&mut Self) -> R) -> R {
        let prev = self.ops.swap_certainty_limit(Certainty::Possible);
        let result = act(self);
        self.ops.restore_certainty_limit(prev);
        result
    }

    pub(super) fn record_op(&mut self, spec: RecordSpec<'_>) {
        self.ops.record_resolved(self.resolver, spec);
    }

    pub(super) fn record_unbounded(&mut self, op: OpKind, reason: &str) {
        self.ops.record_unbounded(op, reason);
    }

    /// Record either definite directory landings or both possible copy destinations.
    pub(super) fn record_copy_ops(&mut self, copy: CopyOp<'_>) {
        let mode = TargetMode {
            recursive: copy.recursive,
            follows_links: false,
        };
        let Some(text) = copy.destination.known() else {
            self.record_op(RecordSpec {
                op: OpKind::Write,
                dir: copy.dir,
                arg: copy.destination,
                shell: copy.shell,
                mode,
                certainty: Certainty::Exact,
            });
            return;
        };

        let separators: &[char] = if copy.shell == Shell::Posix {
            &['/']
        } else {
            &['/', '\\']
        };
        let folder = text.trim_end_matches(separators);
        let named: Vec<&str> = copy
            .leaves
            .iter()
            .copied()
            .filter(|leaf| *leaf != CONTENTS)
            .collect();

        if copy.folder_for_sure {
            if named.is_empty() {
                self.record_op(RecordSpec {
                    op: OpKind::Write,
                    dir: copy.dir,
                    arg: copy.destination,
                    shell: copy.shell,
                    mode: TargetMode {
                        recursive: true,
                        follows_links: false,
                    },
                    certainty: Certainty::Exact,
                });
            } else {
                for leaf in named {
                    let landing = Arg::Known(join_landing(folder, text, leaf));
                    self.record_op(RecordSpec {
                        op: OpKind::Write,
                        dir: copy.dir,
                        arg: &landing,
                        shell: copy.shell,
                        mode,
                        certainty: Certainty::Exact,
                    });
                }
            }
        } else {
            // Destination could be a file (Exact) or an existing directory holding `leaf` (Possible).
            self.record_op(RecordSpec {
                op: OpKind::Write,
                dir: copy.dir,
                arg: copy.destination,
                shell: copy.shell,
                mode,
                certainty: Certainty::Exact,
            });
            for leaf in named {
                let landing = Arg::Known(join_landing(folder, text, leaf));
                self.record_op(RecordSpec {
                    op: OpKind::Write,
                    dir: copy.dir,
                    arg: &landing,
                    shell: copy.shell,
                    mode,
                    certainty: Certainty::Possible,
                });
            }
        }
    }
}

/// Whether `destination` is unambiguously a directory (multiple sources, trailing separator, `.` or `..`).
pub(super) fn is_definite_folder(destination: &Arg, several: bool, separators: &[char]) -> bool {
    destination.known().is_some_and(|text| {
        several
            || text.ends_with(separators)
            || matches!(text.rsplit(separators).next(), Some("." | ".."))
    })
}

/// Join destination folder and copied leaf name cleanly (preserving root `/`).
fn join_landing(folder: &str, original: &str, leaf: &str) -> String {
    if folder.is_empty() {
        let root = original.get(..1).unwrap_or("/");
        format!("{root}{leaf}")
    } else {
        format!("{folder}/{leaf}")
    }
}
