// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Built-in file operation extraction. The read and mutation passes share an
//! operation log, a unit coverage bitmap and the pipeline producer index.

use std::collections::HashMap;

use crate::path::ShellResolver;
use crate::program::DOWNLOADERS;
use crate::unit::{Arg, Reads, Split, Unit};
use crate::Shell;

mod archives;
mod awk;
mod collector;
mod compressors;
mod downloads;
mod editors;
mod elsewhere;
mod files;
mod judge;
mod listings;
mod ops;
mod patches;
mod permissions;
mod reads;
mod removes;
mod saves;
mod secrets;
mod send;
mod transfers;
mod writes;

pub(crate) use archives::commands as archive_commands;
use downloads::{certutil_writes, downloads_to, remote_name};
pub(crate) use editors::{reads_input as editor_reads_input, EDITORS};
pub(crate) use judge::{extract, ExtractFlags};
use listings::{hidden_matches, listed, passes_on, Pattern};
pub(crate) use transfers::{aria2c_hooks, curl_long_names};
use transfers::{expanded, formats_from_files, logged_to};
use writes::{dd_outputs, or_here, sources_and_destination, CONTENTS, COPY_VALUED};

/// Stateful file-mutation extractor over one [`Split`] and [`ShellResolver`].
struct Checker<'a> {
    split: &'a Split,
    resolver: &'a ShellResolver,
    /// First unit at each `(pipeline, stage_index)` for pipeline `Arg::Input` resolution.
    producers: HashMap<(usize, usize), usize>,
    /// All unit indices at each `(pipeline, stage_index)`.
    stages: HashMap<(usize, usize), Vec<usize>>,
    /// Source stage feeding `(pipeline, stage_index)` across filtering stages (`Where-Object`, `sort`).
    sources: HashMap<(usize, usize), usize>,
    /// Earliest downloader stage in each pipeline (for `curl | sh` opacity detection).
    downloaders: HashMap<usize, usize>,
    /// Active file-operation collector.
    ops: collector::OpsCollector,
    flags: ExtractFlags,
}

impl<'a> Checker<'a> {
    fn new(split: &'a Split, resolver: &'a ShellResolver) -> Self {
        let mut checker = Self {
            split,
            resolver,
            producers: HashMap::new(),
            stages: HashMap::new(),
            sources: HashMap::new(),
            downloaders: HashMap::new(),
            ops: collector::OpsCollector::new(split.output.units.len()),
            flags: ExtractFlags::default(),
        };
        let mut lengths: HashMap<usize, usize> = HashMap::new();
        for (at, unit) in split.output.units.iter().enumerate() {
            let Some(stage) = unit.stage else { continue };
            checker
                .producers
                .entry((stage.pipeline, stage.index))
                .or_insert(at);
            checker
                .stages
                .entry((stage.pipeline, stage.index))
                .or_default()
                .push(at);
            let length = lengths.entry(stage.pipeline).or_insert(0);
            *length = (*length).max(stage.index + 1);
            if unit
                .key()
                .is_some_and(|key| DOWNLOADERS.contains(&key.as_str()))
            {
                checker
                    .downloaders
                    .entry(stage.pipeline)
                    .and_modify(|first| *first = (*first).min(stage.index))
                    .or_insert(stage.index);
            }
        }
        for (&pipeline, &length) in &lengths {
            for index in 1..length {
                let before = index - 1;
                let source = if before > 0 && passes_on(split, &checker.stages, pipeline, before) {
                    checker
                        .sources
                        .get(&(pipeline, before))
                        .copied()
                        .unwrap_or(before)
                } else {
                    before
                };
                checker.sources.insert((pipeline, index), source);
            }
        }
        checker
    }

    /// Extract file mutations for one unit (handling Windows/Git Bash views).
    fn unit(&mut self, unit: &Unit) {
        if self.split.on_windows() || self.split.mounted() {
            let views = crate::gitbash::views(unit, &self.split.platform.slashed, self.resolver);
            if !views.is_empty() {
                for view in &views {
                    self.dispatch_unit(view);
                }
                return;
            }
        }
        if let Some(read) = crate::gitbash::dashes(unit) {
            self.dispatch_unit(&read);
            return;
        }
        if self.split.mounted() {
            if let Some(read) = crate::gitbash::switches(unit) {
                self.dispatch_unit(&read);
                return;
            }
        }
        self.dispatch_unit(unit);
    }

    fn dispatch_unit(&mut self, unit: &Unit) {
        let Some(key) = unit.key() else {
            return;
        };
        self.reads_opacity(unit, unit.reads);
        self.files(unit, &key);
        self.permissions_cmd(unit, &key);
        self.container_copy(unit, &key);
        if matches!(key.as_str(), "awk" | "gawk" | "mawk" | "nawk") {
            self.awk(unit);
        }
    }

    /// Track shell/interpreter stdin execution for [`crate::Coverage`].
    fn reads_opacity(&mut self, unit: &Unit, reads: Reads) {
        let downloaded = unit.stage.is_some_and(|stage| {
            self.downloaders
                .get(&stage.pipeline)
                .is_some_and(|&first| first < stage.index)
        });
        match (reads, downloaded) {
            (Reads::Shell | Reads::Interpreter, true) | (Reads::Shell, false) => {
                self.flags.opaque = true;
            }
            (Reads::Interpreter, false) => {
                self.flags.unknown = true;
            }
            (Reads::Nothing, _) => {}
        }
    }

    /// Resolve `Arg::Input` from the preceding pipeline stage's listing.
    fn expand(&self, unit: &Unit, arg: &Arg) -> (Vec<Arg>, bool) {
        if *arg != Arg::Input {
            return (vec![arg.clone()], false);
        }
        let stage = self.source_stage(unit);
        let producer = stage
            .and_then(|stage| self.producers.get(&stage))
            .and_then(|&at| self.split.output.units.get(at));
        let Some(mut found) = producer.and_then(listed) else {
            return (vec![Arg::Unknown("<input>".to_string())], false);
        };
        let others = stage
            .and_then(|stage| self.stages.get(&stage))
            .into_iter()
            .flatten()
            .skip(1)
            .filter_map(|&at| self.split.output.units.get(at));
        for other in others {
            if let Some(more) = listed(other) {
                found.extend(more);
            }
        }
        (found, false)
    }

    /// Preceding pipeline stage feeding `unit`, skipping pass-through filters.
    fn source_stage(&self, unit: &Unit) -> Option<(usize, usize)> {
        let stage = unit.stage.filter(|stage| stage.index > 0)?;
        let index = self
            .sources
            .get(&(stage.pipeline, stage.index))
            .copied()
            .unwrap_or(stage.index - 1);
        Some((stage.pipeline, index))
    }

    /// Record directory creation (`mkdir`, `md`, `New-Item -ItemType Directory`).
    fn make_folder(&mut self, shell: Shell, dir: Option<&'_ Arg>, target: &Arg) {
        self.record_op(collector::RecordSpec {
            op: crate::OpKind::CreateDir,
            dir,
            arg: target,
            shell,
            mode: crate::targets::TargetMode::default(),
            certainty: crate::Certainty::Exact,
        });
    }
}
