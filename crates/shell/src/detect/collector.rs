//! Shared recording state for the built-in passes. Reads are recorded first,
//! so mutation hedges can only lower the certainty of later operations.

use crate::path::ShellResolver;
use crate::targets::{resolve_target, sentinel_folder, ResolvedTarget, TargetMode};
use crate::unit::Arg;
use crate::{Certainty, FileOp, OpKind, Shell, TargetPath};

/// Parameters for recording one resolved operation into [`OpsCollector`].
pub(super) struct RecordSpec<'a> {
    pub(super) op: OpKind,
    pub(super) dir: Option<&'a Arg>,
    pub(super) arg: &'a Arg,
    pub(super) shell: Shell,
    pub(super) mode: TargetMode,
    pub(super) certainty: Certainty,
}

/// Internal collector carried by `Checker` during `analyze_ops`.
#[derive(Debug)]
pub(super) struct OpsCollector {
    ops: Vec<FileOp>,
    non_file_ops: usize,
    handled_units: Vec<bool>,
    current_unit: Option<usize>,
    certainty_limit: Certainty,
    force_recursive_depth: u32,
}

/// Built-in results in report order, before merging extension operations.
#[derive(Debug)]
pub(crate) struct OpsSnapshot {
    pub(crate) ops: Vec<FileOp>,
    pub(crate) non_file_ops: usize,
    pub(crate) handled_units: Vec<bool>,
}

impl OpsCollector {
    /// Create a collector sized for `unit_count` units.
    pub(super) fn new(unit_count: usize) -> Self {
        Self {
            ops: Vec::new(),
            non_file_ops: 0,
            handled_units: vec![false; unit_count],
            current_unit: None,
            certainty_limit: Certainty::Exact,
            force_recursive_depth: 0,
        }
    }

    /// Current number of recorded operations (for `hedge` transaction marks).
    pub(super) fn len(&self) -> usize {
        self.ops.len()
    }

    /// Downgrade every operation recorded from `before` onward to [`Certainty::Possible`].
    pub(super) fn hedge(&mut self, before: usize) {
        for op in self.ops.iter_mut().skip(before) {
            op.certainty = Certainty::Possible;
        }
    }

    /// Set the active unit index (`None` for shell redirects).
    pub(super) fn set_unit(&mut self, unit: Option<usize>) {
        self.current_unit = unit;
    }

    /// Mark the active unit as recognized by built-in rules.
    pub(super) fn mark_current_handled(&mut self) {
        if let Some(slot) = self
            .current_unit
            .and_then(|at| self.handled_units.get_mut(at))
        {
            *slot = true;
        }
    }

    /// Temporarily force `recursive = true` on recorded targets.
    pub(super) fn push_recursive(&mut self) {
        self.force_recursive_depth = self.force_recursive_depth.saturating_add(1);
    }

    /// End a [`Self::push_recursive`] scope.
    pub(super) fn pop_recursive(&mut self) {
        self.force_recursive_depth = self.force_recursive_depth.saturating_sub(1);
    }

    /// Swap the certainty limit and return the previous value.
    pub(super) fn swap_certainty_limit(&mut self, floor: Certainty) -> Certainty {
        let prev = self.certainty_limit;
        self.certainty_limit = prev.min(floor);
        prev
    }

    /// Restore a previously swapped certainty limit.
    pub(super) fn restore_certainty_limit(&mut self, prev: Certainty) {
        self.certainty_limit = prev;
    }

    /// Record an unbounded operation (`tar -xP`, `cpio -i`).
    pub(super) fn record_unbounded(&mut self, op: OpKind, reason: impl Into<String>) {
        let reason = reason.into();
        self.ops.push(FileOp {
            executor: crate::Executor::Local,
            op,
            target: TargetPath::Unbounded {
                reason: reason.clone(),
            },
            certainty: self.certainty_limit,
            source_unit: self.current_unit,
            raw_arg: reason,
        });
        self.mark_current_handled();
    }

    /// Resolve `spec.arg` against `resolver` and record it.
    pub(super) fn record_resolved(&mut self, resolver: &ShellResolver, mut spec: RecordSpec<'_>) {
        if self.force_recursive_depth > 0 {
            spec.mode.recursive = true;
        }
        let effective_certainty = spec.certainty.min(self.certainty_limit);
        match resolve_target(resolver, spec.dir, spec.arg, spec.shell, spec.mode) {
            ResolvedTarget::NonFile => {
                self.non_file_ops += 1;
            }
            ResolvedTarget::File(target) => {
                let raw = spec.arg.text();
                let raw_arg = sentinel_folder(raw)
                    .map_or_else(
                        || crate::path::without_literal(raw),
                        crate::path::without_literal,
                    )
                    .to_string();
                self.ops.push(FileOp {
                    executor: crate::Executor::Local,
                    op: spec.op,
                    target,
                    certainty: effective_certainty,
                    source_unit: self.current_unit,
                    raw_arg,
                });
            }
        }
        self.mark_current_handled();
    }

    /// Consume this collector into an [`OpsSnapshot`].
    pub(super) fn finish(self) -> OpsSnapshot {
        OpsSnapshot {
            ops: self.ops,
            non_file_ops: self.non_file_ops,
            handled_units: self.handled_units,
        }
    }
}
