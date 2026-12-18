// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The functions and aliases a line defines: their bodies, and what a call to
//! one reaches.

use std::ops::Range;

use super::{Notice, Split};
use crate::unit::limits::{MAX_BODIES, MAX_MOVING_FUNCTIONS};
use crate::unit::walk::{AliasCommands, Defining, Reaching};
use crate::unit::Unit;
use crate::Problem;

impl Split {
    /// Note that the definition of the function `name` begins; `opens` says
    /// its redirect names a file by a folder (see [`Self::defined`]).
    pub(crate) fn defining(&self, name: &str, opens: bool) -> Defining {
        Defining {
            name: name.to_string(),
            // Only a definition the line surely runs, in its own shell,
            // takes the place of an earlier one of the same name: not the
            // right side of `&&` or `||`, a branch, a loop, a function body,
            // the background, a subshell, a substitution, a pipeline stage
            // or a script in a process of its own.
            replaces: self.depth.branches == 0
                && self.depth.repeats == 0
                && self.depth.subshell == 0,
            dir: self.locations.dir.clone(),
            moves: self.cds.in_shell,
            first: self.output.units.len(),
            unsure: self.locations.maybe_moved || self.depth.repeats > 0,
            opens,
            here: self.opens_here(),
        }
    }

    /// Note that `units` are the body of the function or alias `name`: a
    /// call may run any body of its name the line defines. Past
    /// [`MAX_BODIES`] for one name, the two first are kept as one range from
    /// the start of the first to the end of the second, which holds both
    /// and whatever the line runs between them.
    pub(crate) fn body(&mut self, name: &str, units: Range<usize>) {
        if units.is_empty() {
            return;
        }
        let bodies = self
            .definitions
            .called_bodies
            .entry(name.to_string())
            .or_default();
        if bodies.len() >= MAX_BODIES {
            let first = bodies.remove(0);
            if let Some(second) = bodies.first_mut() {
                *second = first.start.min(second.start)..first.end.max(second.end);
            }
        }
        bodies.push(units);
    }

    /// Note that `units` are the value of `alias name=…`: a call of `name`
    /// runs it, with the call's words after its last command.
    pub(crate) fn alias_body(&mut self, name: &str, units: Range<usize>) {
        self.body(name, units);
        self.definitions.aliases.insert(name.to_string());
    }

    /// Note that `command` are the units of the last command of a value of
    /// `alias name=…`, a definition that takes the place of every one
    /// before it when `replaces`. Its own unit is the last of the outermost
    /// among them (`sudo rm` is `rm`, `bash -c '…'` is `bash`).
    pub(crate) fn alias_command(&mut self, name: &str, command: Range<usize>, replaces: bool) {
        let at = self.output.units.get(command.clone()).and_then(|units| {
            let depth = units.iter().map(|unit| unit.depth).min()?;
            units
                .iter()
                .rposition(|unit| unit.depth == depth)
                .map(|at| command.start + at)
        });
        let commands = self
            .definitions
            .alias_commands
            .entry(name.to_string())
            .or_insert_with(|| Some(Vec::new()));
        if replaces {
            *commands = Some(Vec::new());
        }
        match (commands.as_mut(), at) {
            (Some(known), Some(_)) if known.len() >= MAX_BODIES => *commands = None,
            (Some(known), Some(at)) => known.push(at),
            _ => {}
        }
    }

    /// The units of the last commands of the values an `alias` gives
    /// `name`, or `None` when no `alias` on the line defines it.
    pub(crate) fn alias_commands(&self, name: &str) -> Option<AliasCommands<'_>> {
        self.definitions
            .alias_commands
            .get(name)
            .map(|commands| match commands {
                Some(known) => AliasCommands::Known(known),
                None => AliasCommands::Unread,
            })
    }

    /// Whether an `alias` on the line defines `name`.
    pub(crate) fn is_alias(&self, name: &str) -> bool {
        self.definitions.aliases.contains(name)
    }

    /// Note that the definition which began at `defining` has been read. A
    /// call to a function whose body moves the line, or that calls one that
    /// does, or whose definition is redirected, starts in a folder the walk
    /// has to work out from where the function was defined.
    pub(crate) fn defined(&mut self, defining: Defining) {
        self.definitions.function_bodies.push((
            defining.name.clone(),
            defining.first..self.output.units.len(),
        ));
        let Defining {
            name,
            dir,
            moves: moves_before,
            first,
            unsure,
            opens,
            replaces,
            ..
        } = defining;
        self.body(&name, first..self.output.units.len());
        // The walk moves its own line for every `cd` it reads, so a body
        // moves it as far as the walk is concerned unless a subshell or a
        // substitution gave the `cd` back. A `cd` in a pipeline stage, the
        // background or behind a wrapper may or may not reach the line; the
        // walk reads it as moving, and the call is placed from the folder
        // of the definition and from where the walk's line is.
        let moves = self.cds.in_shell != moves_before
            || self
                .output
                .units
                .get(first..)
                .into_iter()
                .flatten()
                .any(|unit| {
                    self.definitions
                        .names
                        .calling(unit)
                        .into_iter()
                        .any(|index| {
                            self.definitions
                                .reaching
                                .get(index)
                                .is_some_and(|function| function.moves)
                        })
                });
        if (moves || opens) && self.definitions.reaching.len() >= MAX_MOVING_FUNCTIONS {
            // However the names are kept, a line that defines this many
            // (a name defined again counts again) is not worked out call by
            // call: it is not kept, and the line says so, once.
            if self.notices.first(Notice::MovingFunctions) {
                self.problem(Problem::Unknown);
            }
        } else if moves || opens {
            self.definitions
                .names
                .add(&name, self.definitions.reaching.len(), replaces);
            self.definitions.moving_definitions += usize::from(moves);
            self.definitions.reaching.push(Reaching {
                name,
                dir,
                moved: self.cds.all,
                unsure,
                moves,
                opens,
                calls: 0,
                looped: false,
                flagged: false,
            });
        }
    }

    /// Note a unit that may be a call to a function whose definition is
    /// redirected: the redirect is opened at each call, from the folder the
    /// call is made in, which is where the definition was read only when
    /// nothing has moved the line since, no earlier call moved it, and the
    /// line was surely there when it was defined.
    pub(super) fn note_call(&mut self, unit: &Unit) {
        let (moved, repeats) = (self.cds.all, self.depth.repeats);
        let mut unsure = false;
        let at = self.output.units.len();
        for index in self.definitions.names.note(unit, at) {
            let Some(function) = self.definitions.reaching.get_mut(index) else {
                continue;
            };
            if function.opens && !function.flagged {
                function.looped |= repeats > 0;
                let again = function.moves && (function.calls > 0 || repeats > 0);
                if function.unsure || function.moved != moved || again {
                    function.flagged = true;
                    unsure = true;
                }
            }
            function.calls += 1;
        }
        if unsure {
            self.problem(Problem::Unknown);
        }
    }

    /// After the whole line is read: a function whose redirected definition
    /// is called in a loop or a function body is called again after any `cd`
    /// that comes later in it.
    pub(crate) fn settle_functions(&mut self) {
        let moved = self.cds.all;
        let mut unsure = false;
        for function in &mut self.definitions.reaching {
            if function.opens && function.looped && !function.flagged && function.moved != moved {
                function.flagged = true;
                unsure = true;
            }
        }
        if unsure {
            self.problem(Problem::Unknown);
        }
    }
}
