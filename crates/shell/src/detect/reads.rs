//! Read operands, directory listings, and supported Git reads over unmodified split units.

use std::borrow::Cow;
use std::collections::HashMap;

use super::collector::{OpsCollector, RecordSpec};
use super::{archives, secrets, send};
use crate::effect::{self, operands as table};
use crate::path::ShellResolver;
use crate::targets::TargetMode;
use crate::unit::{has_flag, moves_to, operands, Arg, Binding, Split, Unit};
use crate::{Certainty, OpKind, Shell};

/// Builtins and display/control utilities that inspect no filesystem paths.
const NO_PATH_BUILTINS: [&str; 26] = [
    "echo", "printf", "true", "false", ":", "export", "unset", "set", "declare", "typeset",
    "local", "readonly", "shift", "exit", "return", "wait", "pwd", "sleep", "date", "whoami", "id",
    "uname", "seq", "hostname", "clear", "read",
];

/// Metadata and directory listing programs handled by [`table::path_places`].
const POSIX_META_READERS: [&str; 10] = [
    "ls", "stat", "du", "df", "find", "fd", "file", "realpath", "readlink", "which",
];

/// PowerShell metadata/listing cmdlets handled by [`table::path_places`].
const POWERSHELL_META_READERS: [&str; 4] =
    ["get-childitem", "get-item", "test-path", "resolve-path"];

/// Programs that implicitly list or walk `.` when invoked with no path operands.
const IMPLICIT_CWD_LISTERS: [&str; 8] =
    ["ls", "find", "fd", "du", "df", "dir", "get-childitem", "rg"];

/// Shared read-only context for pure read extraction.
struct ReadCtx<'a> {
    split: &'a Split,
    resolver: &'a ShellResolver,
    producers: &'a HashMap<(usize, usize), usize>,
}

/// Record input redirects and units using the same producer index as mutations.
pub(super) fn collect_reads(
    split: &Split,
    resolver: &ShellResolver,
    producers: &HashMap<(usize, usize), usize>,
    collector: &mut OpsCollector,
) {
    let ctx = ReadCtx {
        split,
        resolver,
        producers,
    };
    collect_redirect_reads(&ctx, collector);

    for (at, unit) in split.output.units.iter().enumerate() {
        let enclosing: Vec<&Binding> = split
            .output
            .bindings
            .iter()
            .filter(|binding| binding.units.contains(&at))
            .collect();

        collector.set_unit(Some(at));
        collect_unit_reads(&ctx, unit, &enclosing, Certainty::Exact, collector);

        for dir in unit.others() {
            let moved = unit.in_folder(dir);
            collect_unit_reads(&ctx, &moved, &enclosing, Certainty::Possible, collector);
        }
    }
    collector.set_unit(None);
}

/// Extract all `<` input redirects from `split.output.reads`.
fn collect_redirect_reads(ctx: &ReadCtx<'_>, collector: &mut OpsCollector) {
    collector.set_unit(None);
    for (at, read) in ctx.split.output.reads.iter().enumerate() {
        let enclosing: Vec<&Binding> = ctx
            .split
            .output
            .bindings
            .iter()
            .filter(|binding| binding.reads.contains(&at))
            .collect();
        let dummy = Unit::new(
            read.shell,
            Arg::Known(String::new()),
            vec![read.target.clone()],
            None,
        );
        let expanded = table::substituted(&dummy, &enclosing);
        let targets: Vec<&Arg> = match &expanded {
            Some(copies) => copies.iter().filter_map(|copy| copy.args.first()).collect(),
            None => vec![&read.target],
        };
        for target in targets {
            collector.record_resolved(
                ctx.resolver,
                RecordSpec {
                    op: OpKind::Read,
                    dir: read.dir.as_deref(),
                    arg: target,
                    shell: read.shell,
                    mode: TargetMode::default(),
                    certainty: Certainty::Exact,
                },
            );
        }
    }
}

/// Collect reads for one unit instance (primary folder or fallback folder).
fn collect_unit_reads(
    ctx: &ReadCtx<'_>,
    unit: &Unit,
    enclosing: &[&Binding],
    certainty: Certainty,
    collector: &mut OpsCollector,
) {
    match table::substituted(unit, enclosing) {
        Some(copies) => {
            for copy in &copies {
                collect_single_unit(ctx, copy, certainty, collector);
            }
        }
        None => collect_single_unit(ctx, unit, certainty, collector),
    }
}

/// Inspect one concrete unit for `cd`, no-path builtins, content reads, or metadata reads.
fn collect_single_unit(
    ctx: &ReadCtx<'_>,
    unit: &Unit,
    certainty: Certainty,
    collector: &mut OpsCollector,
) {
    if let Some(target) = moves_to(unit) {
        collector.record_resolved(
            ctx.resolver,
            RecordSpec {
                op: OpKind::ListOrStat,
                dir: unit.dir.as_deref(),
                arg: &target,
                shell: unit.shell,
                mode: TargetMode::default(),
                certainty,
            },
        );
        collector.mark_current_handled();
        return;
    }

    let Some(key) = unit.key() else {
        return;
    };

    if is_no_path_builtin(unit.shell, &key)
        || (unit.shell == Shell::Posix && key == "exec" && unit.args.is_empty())
    {
        collector.mark_current_handled();
        return;
    }

    // POSIX `rmdir` removes empty directories (the mutation pass handles cmd `rd`/`rmdir`).
    if unit.shell == Shell::Posix && key == "rmdir" {
        for target in operands(&unit.args, &[]) {
            collector.record_resolved(
                ctx.resolver,
                RecordSpec {
                    op: OpKind::Delete,
                    dir: unit.dir.as_deref(),
                    arg: target,
                    shell: unit.shell,
                    mode: TargetMode::default(),
                    certainty,
                },
            );
        }
        collector.mark_current_handled();
        return;
    }

    let recv = effect::received(unit);
    let norm: Cow<'_, Unit> =
        match secrets::spelled_args(&recv, ctx.split, ctx.resolver.wild_links()) {
            Some(args) => Cow::Owned(Unit {
                args,
                ..recv.into_owned()
            }),
            None => recv,
        };

    let effective_key = send::native_web(&norm, &key).unwrap_or(key.as_str());
    if effective_key == "git" {
        collect_git_reads(ctx, &norm, certainty, collector);
        return;
    }
    let mut emitted_content = false;

    if let Some((files, members)) = archives::archive_reads(&norm, effective_key) {
        record_archive_reads(
            ctx.resolver,
            &norm,
            (effective_key, certainty),
            (&files, &members),
            collector,
        );
        return;
    }

    if secrets::opens(norm.shell, effective_key) {
        emitted_content = collect_content_reads(ctx, &norm, effective_key, certainty, collector);
    }

    if !emitted_content {
        collect_metadata_reads(ctx.resolver, &norm, &key, certainty, collector);
    }
}

/// Record the files a supported read-only `git` subcommand opens, in the
/// folder its leading `-C` options leave it in.
///
/// A subcommand outside [`effect::git::read`] stays unhandled, so it enters
/// `unknown_units` instead of being reported as a covered unit.
fn collect_git_reads(
    ctx: &ReadCtx<'_>,
    unit: &Unit,
    certainty: Certainty,
    collector: &mut OpsCollector,
) {
    let invocation = effect::git::invocation(unit);
    let Some(subcommand) = invocation.subcommand else {
        return;
    };
    let Some(places) = effect::git::read(subcommand, invocation.rest) else {
        return;
    };
    let from_find = unit.wrappers.iter().any(|wrapper| wrapper == "find");
    let mode = TargetMode {
        recursive: from_find,
        follows_links: true,
    };
    for place in &places {
        record_content_place(
            ctx,
            unit,
            RecordSpec {
                op: OpKind::Read,
                dir: invocation.dir.as_ref(),
                arg: place.as_ref(),
                shell: unit.shell,
                mode,
                certainty,
            },
            collector,
        );
    }
    collector.mark_current_handled();
}

/// Extract content reads for a program in [`secrets::opens`].
///
/// Returns `true` when the unit was fully handled as a content reader
/// (returning `false` allows `rg --files` to fall through to
/// metadata/directory handling).
fn collect_content_reads(
    ctx: &ReadCtx<'_>,
    unit: &Unit,
    key: &str,
    certainty: Certainty,
    collector: &mut OpsCollector,
) -> bool {
    let places = secrets::opened(unit, key);
    if key == "rg" && places.is_empty() && has_flag(&unit.args, None, Some("files")) {
        return false;
    }

    let from_find = unit.wrappers.iter().any(|wrapper| wrapper == "find");
    let mode = TargetMode {
        recursive: from_find || secrets::recursive(unit, key),
        follows_links: effect::follows_links(unit, key),
    };

    for place in &places {
        if place.known() == Some("-") && !matches!(key, "source" | ".") {
            continue;
        }
        record_content_place(
            ctx,
            unit,
            RecordSpec {
                op: OpKind::Read,
                dir: unit.dir.as_deref(),
                arg: place.as_ref(),
                shell: unit.shell,
                mode,
                certainty,
            },
            collector,
        );
    }

    // Container runtimes (`docker run`) are only claimed when `docker cp` produced paths.
    let container_cli = matches!(key, "docker" | "podman" | "nerdctl");
    if !container_cli || !places.is_empty() {
        collector.mark_current_handled();
    }
    true
}

/// Record one content-read operand, resolving pipeline input when needed.
fn record_content_place(
    ctx: &ReadCtx<'_>,
    unit: &Unit,
    spec: RecordSpec<'_>,
    collector: &mut OpsCollector,
) {
    if matches!(spec.arg, Arg::Input) {
        let (handed, down) = handed_by_pipeline(unit, ctx.producers, &ctx.split.output.units);
        let piped_mode = TargetMode {
            recursive: spec.mode.recursive || down.is_some(),
            follows_links: spec.mode.follows_links,
        };
        for each in &handed {
            collector.record_resolved(
                ctx.resolver,
                RecordSpec {
                    op: spec.op,
                    dir: spec.dir,
                    arg: each,
                    shell: spec.shell,
                    mode: piped_mode,
                    certainty: spec.certainty,
                },
            );
        }
    } else {
        collector.record_resolved(ctx.resolver, spec);
    }
}

/// Record separated single-archive and recursive-member reads for `tar`, `zip`, and `unzip`.
fn record_archive_reads(
    resolver: &ShellResolver,
    unit: &Unit,
    (key, certainty): (&str, Certainty),
    (files, members): (&[Arg], &[Arg]),
    collector: &mut OpsCollector,
) {
    for file in files {
        collector.record_resolved(
            resolver,
            RecordSpec {
                op: OpKind::Read,
                dir: unit.dir.as_deref(),
                arg: file,
                shell: unit.shell,
                mode: TargetMode::default(),
                certainty,
            },
        );
    }
    let rec = key != "zip" || secrets::recursive(unit, key);
    let follows = effect::follows_links(unit, key);
    let member_mode = TargetMode {
        recursive: rec,
        follows_links: follows,
    };
    for member in members {
        collector.record_resolved(
            resolver,
            RecordSpec {
                op: OpKind::Read,
                dir: unit.dir.as_deref(),
                arg: member,
                shell: unit.shell,
                mode: member_mode,
                certainty,
            },
        );
    }
    collector.mark_current_handled();
}

/// Extract directory listing and metadata reads for programs outside [`secrets::opens`].
fn collect_metadata_reads(
    resolver: &ShellResolver,
    unit: &Unit,
    key: &str,
    certainty: Certainty,
    collector: &mut OpsCollector,
) {
    let is_meta = match unit.shell {
        Shell::Posix => POSIX_META_READERS.contains(&key) || key == "rg",
        Shell::PowerShell => POWERSHELL_META_READERS.contains(&key),
        Shell::Cmd => key == "dir",
    };
    if !is_meta {
        return;
    }

    if key == "readlink" {
        for target in operands(&unit.args, &[]) {
            collector.record_resolved(
                resolver,
                RecordSpec {
                    op: OpKind::ListOrStat,
                    dir: unit.dir.as_deref(),
                    arg: target,
                    shell: unit.shell,
                    mode: TargetMode::default(),
                    certainty,
                },
            );
        }
        collector.mark_current_handled();
        return;
    }

    let places = table::path_places(unit, key);
    let rec = secrets::lists_down(unit).is_some() || matches!(key, "du" | "find" | "fd" | "rg");
    let follows = effect::follows_links(unit, key);
    let mode = TargetMode {
        recursive: rec,
        follows_links: follows,
    };

    if places.is_empty() && IMPLICIT_CWD_LISTERS.contains(&key) {
        let dot = Arg::Known(".".to_string());
        collector.record_resolved(
            resolver,
            RecordSpec {
                op: OpKind::ListOrStat,
                dir: unit.dir.as_deref(),
                arg: &dot,
                shell: unit.shell,
                mode,
                certainty,
            },
        );
    } else {
        for place in &places {
            collector.record_resolved(
                resolver,
                RecordSpec {
                    op: OpKind::ListOrStat,
                    dir: unit.dir.as_deref(),
                    arg: place.as_ref(),
                    shell: unit.shell,
                    mode,
                    certainty,
                },
            );
        }
    }
    collector.mark_current_handled();
}

/// Whether `key` in `shell` is a known builtin/utility that accesses no filesystem paths.
fn is_no_path_builtin(shell: Shell, key: &str) -> bool {
    table::takes_no_paths(shell, key) || (shell == Shell::Posix && NO_PATH_BUILTINS.contains(&key))
}

/// Trace an earlier pipeline stage that lists paths handed to `unit` via `Arg::Input`.
fn handed_by_pipeline(
    unit: &Unit,
    producers: &HashMap<(usize, usize), usize>,
    units: &[Unit],
) -> (Vec<Arg>, Option<bool>) {
    let mut at = unit.stage;
    while let Some(stage) = at.filter(|stage| stage.index > 0) {
        let Some(producer) = producers
            .get(&(stage.pipeline, stage.index - 1))
            .and_then(|&index| units.get(index))
        else {
            return (Vec::new(), None);
        };
        if let Some(found) = secrets::lister(producer) {
            return (found, secrets::lists_down(producer));
        }
        if !table::passes(producer) {
            return (Vec::new(), None);
        }
        at = producer.stage;
    }
    (Vec::new(), None)
}
