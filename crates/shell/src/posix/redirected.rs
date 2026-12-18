// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! A statement with redirects: they belong to its body, whose input and
//! output they are, and what runs in a here-document is handed to it.

use std::ops::Range;

use tree_sitter::Node;

use super::lists::{last_simple, list_ids, piped_heredoc, plain};

use super::{Tail, Walker};
use crate::posix::kinds;
use crate::unit::{OpensBefore, OpensFrom, Split, Stage};

/// What the body of a redirected statement is, as far as its redirects go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Body {
    /// A plain command.
    Command,
    /// A list, a pipeline or a negation: a redirect after it is on its last
    /// command (`a && cd sub < f` opens `f` from where the `cd` starts).
    LastOfChain,
    /// A group, a loop, a branch or a subshell.
    Compound,
}

/// The state of the walk of one redirected statement.
struct RedirectedRun {
    body: Body,
    /// The node of the body.
    body_id: Option<usize>,
    /// The pipeline the body starts, when a here-document holds the rest of
    /// it. In `cat <<EOF | nc host 1` the grammar holds the rest of the
    /// pipeline in the here-document's redirect: the body is its first
    /// stage. It starts its own pipeline whatever stage the statement is in,
    /// as a `pipeline` node does inside a group that is a stage.
    pipeline: Option<usize>,
    /// The stages the body takes in that pipeline: the here-document's own
    /// come after them.
    next: usize,
    /// The units the body made.
    own: Range<usize>,
    /// The units the redirects are opened before, for the last command of a
    /// list, a pipeline or a negation.
    placed: Range<usize>,
    /// Where the line is before the body runs: a group's, loop's or
    /// branch's redirects are opened there.
    here: OpensFrom,
    /// How many `cd`s the line has read, and how far it has moved, before the
    /// body runs.
    moved_before: usize,
    moves_before: usize,
    /// Where the line is just before the last command of a list that ends in
    /// a group, a loop, a branch or a subshell: the shell opens a redirect on
    /// it there, after the commands before it ran.
    tail: Option<Tail>,
}

impl RedirectedRun {
    /// The command the redirect is on, when it is one: a plain command's own
    /// units, or the last command of a list, pipeline or negation.
    fn mover(&self) -> Range<usize> {
        match self.body {
            Body::Command => self.own.clone(),
            Body::LastOfChain => self.placed.clone(),
            Body::Compound => 0..0,
        }
    }

    /// Where the shell opens a redirect from: the folder the command starts
    /// in, the last command of a list, pipeline or negation, or, for a
    /// group, a loop or a branch, the folder the line is in before any of it
    /// runs. A call to a function that moves the line matters only to a
    /// redirect that names a file by folder (`by_folder`).
    fn opens_from(&self, split: &mut Split, by_folder: bool) -> OpensFrom {
        match self.body {
            Body::Command => split.starts_in(self.own.clone(), by_folder),
            Body::LastOfChain => split.starts_in(self.placed.clone(), by_folder),
            Body::Compound => match &self.tail {
                // The last command of a list: after the earlier ones.
                Some(tail) => split.opens_before(
                    OpensBefore {
                        start: tail.here.clone(),
                        stays: tail.now.clone(),
                        units: tail.first..self.own.end,
                        moved_before: tail.moved,
                        moves_before: tail.moves,
                    },
                    by_folder,
                ),
                None => split.opens_before(
                    OpensBefore {
                        start: self.here.clone(),
                        stays: OpensFrom::Line,
                        units: self.own.clone(),
                        moved_before: self.moved_before,
                        moves_before: self.moves_before,
                    },
                    by_folder,
                ),
            },
        }
    }
}

impl Walker<'_> {
    /// A statement with redirects: they belong to its body, whose input and
    /// output they are, and what runs in a here-document is handed to it.
    pub(super) fn redirected(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let body_node = node.child_by_field_name("body");
        // A redirect after a list, a pipeline or a negation is on its last
        // command.
        let last = body_node.and_then(last_simple);
        let body = if body_node.is_some_and(|body| body.kind() == kinds::COMMAND) {
            Body::Command
        } else if last.is_some() {
            Body::LastOfChain
        } else {
            Body::Compound
        };
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let pipeline = parts
            .iter()
            .any(|part| piped_heredoc(*part))
            .then(|| self.split.pipeline(stage));
        let mut run = RedirectedRun {
            body,
            body_id: body_node.map(|body| body.id()),
            pipeline,
            next: 1,
            own: 0..0,
            placed: 0..0,
            here: self.split.opens_here(),
            moved_before: self.split.moved_so_far(),
            moves_before: self.split.moves_so_far(),
            tail: None,
        };
        for part in &parts {
            if Some(part.id()) == run.body_id {
                self.redirected_body(*part, stage, level, &mut run);
            } else if let (Some(pipeline), true) = (run.pipeline, piped_heredoc(*part)) {
                self.piped_heredoc(*part, pipeline, level, &mut run);
            } else {
                self.redirect_part(*part, stage, level, &mut run);
            }
        }
    }

    /// The body of the statement, with the units it makes noted in `run`.
    fn redirected_body(
        &mut self,
        body: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        run: &mut RedirectedRun,
    ) {
        let first = self.split.output.units.len();
        let chained = run.body == Body::LastOfChain;
        let outer_lists = std::mem::replace(
            &mut self.tail_of,
            if chained { Vec::new() } else { list_ids(body) },
        );
        let outer_tail = self.tail.take();
        match run.pipeline {
            // `echo hi | cat .env <<EOF | nc host 1`: the body is itself a
            // pipeline, whose stages come first.
            Some(pipeline) if body.kind() == kinds::PIPELINE => {
                run.next = self.pipeline_in(body, pipeline, 0, level + 1);
            }
            Some(pipeline) => {
                self.walk(body, Some(Stage { pipeline, index: 0 }), level + 1);
            }
            None => self.walk(body, stage, level + 1),
        }
        self.tail_of = outer_lists;
        run.tail = std::mem::replace(&mut self.tail, outer_tail);
        run.own = first..self.split.output.units.len();
        if chained {
            run.placed = self.last_command.clone();
        }
    }

    /// A here-document that holds the rest of a pipeline: what its own parts
    /// run is handed to the body, and what the rest of the pipeline runs is
    /// not. They are expanded before the body runs, from where it starts;
    /// the rest of the pipeline runs where it runs.
    fn piped_heredoc(
        &mut self,
        heredoc: Node<'_>,
        pipeline: usize,
        level: usize,
        run: &mut RedirectedRun,
    ) {
        let mover = run.mover();
        self.with_start(&mover, false, |walker| walker.heredoc_backticks(heredoc));
        let mut cursor = heredoc.walk();
        for part in heredoc.named_children(&mut cursor) {
            if part.kind() == kinds::PIPELINE {
                self.pipeline_in(part, pipeline, run.next, level + 1);
            } else {
                self.with_start(&mover, plain(part), |walker| {
                    walker.walk(part, None, level + 1);
                });
            }
        }
    }

    /// A redirect or other part of the statement after its body.
    fn redirect_part(
        &mut self,
        part: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        run: &mut RedirectedRun,
    ) {
        let mover = run.mover();
        let redirects = matches!(part.kind(), kinds::FILE_REDIRECT | kinds::HEREDOC_REDIRECT);
        let by_folder = redirects && self.opens_by_folder(part);
        let opens = if redirects {
            run.opens_from(self.split, by_folder)
        } else {
            OpensFrom::Line
        };
        // What the redirect expands (`<<< "$(cat f)"`, a here-document's
        // body) is expanded before the command it is on runs, so from where
        // it starts when it moves the line; on a group, a loop or a branch,
        // from where the redirect opens its file, before the body runs,
        // wherever the body left the line (any folder a function it calls
        // may start in too).
        let expanded = (run.body == Body::Compound
            && !plain(part)
            && matches!(
                part.kind(),
                kinds::HERESTRING_REDIRECT | kinds::HEREDOC_REDIRECT
            ))
        .then(|| run.opens_from(self.split, true));
        self.with_expansion_from(expanded.as_ref(), &mover, plain(part), |walker| {
            if part.kind() == kinds::FILE_REDIRECT {
                walker.walk_redirect_from(part, stage, level, opens);
            } else if part.kind() == kinds::HEREDOC_REDIRECT {
                walker.walk_heredoc(part, stage, level, Some(opens));
            } else {
                walker.walk(part, stage, level + 1);
            }
        });
    }
}
