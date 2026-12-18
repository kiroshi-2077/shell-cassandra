// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Where a unit opens from: the folder it runs in, once the walk has seen what
//! moved before it.

use std::ops::Range;
use std::rc::Rc;

use super::{Moved, Split};
use crate::unit::limits::MAX_CALL_STARTS;
use crate::unit::locations::{moves_to, others, Dir};
use crate::unit::walk::{OpensFrom, Start, Went};
use crate::unit::Arg;
use crate::{Problem, Shell};

/// What [`Split::opens_before`] places a redirect from: the folder the body
/// starts in, where the line stays, the body's units, and how many `cd`s had
/// been read and how many this shell had run when the statement began.
pub(crate) struct OpensBefore {
    pub(crate) start: OpensFrom,
    pub(crate) stays: OpensFrom,
    pub(crate) units: Range<usize>,
    pub(crate) moved_before: usize,
    pub(crate) moves_before: usize,
}

impl Split {
    /// The folders the functions called in `units` that move the line were
    /// defined in: a call opens its redirects before the body runs, from
    /// where the line is then, which the walk takes to be one of these. The
    /// walk applies the body's `cd` once, where the function is defined, so
    /// that is the folder the call starts in only when nothing has moved the
    /// line since (`moved_at` is how many `cd`s had been read when the
    /// redirected statement began), the function has not been called before,
    /// and the line was surely there when it was defined. When it is not
    /// certain, the call starts in a folder only known when it runs.
    fn function_starts(&mut self, units: Range<usize>, moved_at: usize) -> Vec<Dir> {
        if self.definitions.moving_definitions == 0 {
            return Vec::new();
        }
        // As for [`Self::starts_in`], a range is read once however many
        // redirects ask for it.
        let key = (units.start, units.end);
        if let Some(starts) = self.cds.called_cache.get(&key) {
            return starts.clone();
        }
        let mut starts = Vec::new();
        let mut unsure = false;
        let mut over = false;
        'units: for unit in self.output.units.get(units.clone()).into_iter().flatten() {
            for index in self.definitions.names.calling(unit) {
                let Some(function) = self
                    .definitions
                    .reaching
                    .get(index)
                    .filter(|function| function.moves)
                else {
                    continue;
                };
                if !starts.contains(&function.dir) {
                    if starts.len() >= MAX_CALL_STARTS {
                        over = true;
                        break 'units;
                    }
                    starts.push(function.dir.clone());
                }
                let before = self
                    .definitions
                    .names
                    .first_call(&function.name)
                    .is_some_and(|first| first < units.start);
                if function.unsure || before || function.moved != moved_at || self.depth.repeats > 0
                {
                    // The line may have been where it began when the
                    // definition was read.
                    if function.unsure && !starts.contains(&None) {
                        starts.push(None);
                    }
                    unsure = true;
                }
            }
        }
        if over || unsure {
            self.problem(Problem::Unknown);
        }
        self.cds.called_cache.insert(key, starts.clone());
        starts
    }

    /// Where the redirects on a group, a loop or a branch whose body is
    /// `units` open their files from, before any of it runs: `start` (see
    /// [`Self::opens_here`]) when the body moves the line, `stays` when it
    /// does not (where the line is when the redirect is read, or, for the
    /// last command of a list, [`Self::opens_now`] before it), and the
    /// folder a function it calls was defined in when that moves the line.
    /// `moved_before` is how many `cd`s had been read when the statement
    /// began, and `moves_before` how many this shell had run: the body moves
    /// the line only if it ran one that a subshell did not give back.
    /// `by_folder` is as for [`Self::starts_in`]. When the body holds a `cd`
    /// that may not have run, the redirect still opens from where it started;
    /// a later run of a file it wrote is also judged from where the line
    /// began (see [`Locations::elsewhere`]).
    pub(crate) fn opens_before(&mut self, before: OpensBefore, by_folder: bool) -> OpensFrom {
        let OpensBefore {
            start,
            stays,
            units,
            moved_before,
            moves_before,
        } = before;
        let moved = self.cds.in_shell != moves_before;
        let mut dirs = if by_folder {
            self.function_starts(units, moved_before)
        } else {
            Vec::new()
        };
        if dirs.is_empty() {
            return if moved { start } else { stays };
        }
        if moved {
            match start {
                OpensFrom::Start(start) | OpensFrom::Both(start) => {
                    let Start { dir, others, .. } = *start;
                    dirs.push(dir);
                    dirs.extend(others);
                }
                OpensFrom::Among(more) => dirs.extend(more),
                OpensFrom::Line => {}
            }
        }
        OpensFrom::Among(dirs)
    }

    /// Where the redirects on `units` open their files from: the folder the
    /// first of them that moves the line (`cd`, `pushd`, `Set-Location`)
    /// starts in, as the shell opens them before it runs; where the line is
    /// when none of them moves it. `by_folder` says the redirect names a file
    /// by the folder it is opened from; one that does not (`2>&1`,
    /// `> /dev/null`) is not placed from the folder of a call to a function
    /// that moves the line.
    pub(crate) fn starts_in(&mut self, units: Range<usize>, by_folder: bool) -> OpensFrom {
        let key = (units.start, units.end);
        let mover = self.mover(units);
        let Some((index, unit)) =
            mover.and_then(|index| self.output.units.get(index).map(|unit| (index, unit)))
        else {
            let starts = if by_folder {
                self.function_starts(key.0..key.1, self.cds.all)
            } else {
                Vec::new()
            };
            if !starts.is_empty() {
                return OpensFrom::Among(starts);
            }
            // Where the first of them started, with the other folders the
            // line may have been in then: the last command of a list after
            // `&&` runs only when a plain `cd` before it did not fail, which
            // the line, once the list has ended, no longer says.
            return self
                .output
                .units
                .get(key.0)
                .filter(|_| key.0 < key.1)
                .map_or(OpensFrom::Line, |unit| {
                    OpensFrom::start(unit.dir.clone(), unit.others())
                });
        };
        if self.cds.unsure_starts.contains(&index) {
            // While what the command expands is read from where it started
            // (see [`Self::enter_start`]), where it went is set aside.
            let went = self
                .cds
                .entered_starts
                .iter()
                .rev()
                .flatten()
                .find(|moved| moved.mover == index)
                .map_or(Went::Here, |moved| Went::To(moved.dir.clone()));
            OpensFrom::both(unit.dir.clone(), unit.others(), went)
        } else {
            OpensFrom::start(unit.dir.clone(), unit.others())
        }
    }

    /// The first of `units` that moves the line (`cd`, `pushd`,
    /// `Set-Location`), by its place in [`Output::units`]. The units are only
    /// added to, so a range holds the same units each time it is asked for:
    /// each range is read once, however often it is asked for.
    fn mover(&mut self, units: Range<usize>) -> Option<usize> {
        let key = (units.start, units.end);
        if let Some(mover) = self.cds.starts_cache.get(&key) {
            return *mover;
        }
        let start = units.start;
        let mover = self
            .output
            .units
            .get(units)
            .into_iter()
            .flatten()
            .position(|unit| moves_to(unit).is_some())
            .map(|index| start + index);
        self.cds.starts_cache.insert(key, mover);
        mover
    }

    /// Read what comes next from where the line was before the first of
    /// `units` that moves it, until [`Self::leave_start`]: the shell
    /// expands a command's words, redirects, here-documents and here-strings
    /// before the command runs, so what a substitution in them runs (`cd sub
    /// <<< "$(cat ../x)"`) starts where the `cd` does, not where it goes.
    /// When the `cd` starts from a folder that is not certain (a loop or a
    /// function body runs again from where its last pass went, see
    /// [`Cds::unsure_starts`]), the line may also be where it went. When
    /// none of `units` moves the line, or `plain` says what is read holds
    /// nothing that runs (`cd sub`), nothing changes. Kept in the split, not
    /// in the walk's frame, which recurses once for each level of the parse
    /// tree.
    pub(crate) fn enter_start(&mut self, units: &Range<usize>, plain: bool) {
        if plain {
            self.cds.entered_starts.push(None);
            return;
        }
        let moved = self.mover(units.clone()).and_then(|mover| {
            let unit = self.output.units.get(mover)?;
            let (dir, mut elsewhere, stayed, adrift) = (
                unit.dir.clone(),
                unit.elsewhere.clone(),
                unit.stayed.clone(),
                unit.standing.adrift,
            );
            if self.cds.unsure_starts.contains(&mover) {
                elsewhere.extend(self.places());
            }
            // `$PWD` is plain text only when it is so in both folders.
            let code = self.locations.dir_holds_code || self.cds.code_starts.contains(&mover);
            let moved = Moved {
                mover,
                moves: self.cds.in_shell,
                dir: std::mem::replace(&mut self.locations.dir, dir),
                dir_code: std::mem::replace(&mut self.locations.dir_holds_code, code),
                elsewhere: std::mem::take(&mut self.locations.elsewhere),
                stayed: std::mem::replace(&mut self.locations.stayed, stayed),
                adrift: std::mem::replace(&mut self.locations.adrift, adrift),
                last_stayed: std::mem::take(&mut self.locations.last_cd_stayed),
            };
            self.set_elsewhere(elsewhere);
            Some(moved)
        });
        self.cds.entered_starts.push(moved);
    }

    /// Whether what was read since the last [`Self::enter_start`] moved the
    /// line itself, when that one read from where a command started: a
    /// PowerShell `$()` argument runs in the session (`cd $(cd ..; 'x')`). A
    /// `cd` in a subshell or a POSIX substitution has not moved it.
    pub(crate) fn moved_since_start(&self) -> bool {
        self.cds
            .entered_starts
            .last()
            .and_then(Option::as_ref)
            .is_some_and(|moved| moved.moves != self.cds.in_shell)
    }

    /// Put the line back where the command the last [`Self::enter_start`]
    /// read from moved it to. When what was read in between moved the line
    /// itself (see [`Self::moved_since_start`]), the command moves it on from
    /// there, and may not have moved it at all.
    pub(crate) fn leave_start(&mut self) {
        if let Some(mover) = self.step_out() {
            self.move_on(mover);
        }
    }

    /// Read what comes next from the folders `from` names, as a redirect
    /// read now opens its file from them (see [`Self::redirect_dirs`]),
    /// until [`Self::leave_from`]: the shell expands a here-string or a
    /// here-document on a group, a loop or a branch before the body runs,
    /// so what a substitution in it runs (`if true; then cd sub || exit; fi
    /// <<< "$(rm -rf ../x)"`) starts where the statement begins, not where
    /// the body left the line. `$PWD` there is plain text only when it is so
    /// wherever the line has been.
    pub(crate) fn enter_from(&mut self, from: &OpensFrom) {
        let (dir, elsewhere) = match from {
            OpensFrom::Line => {
                self.cds.entered_starts.push(None);
                return;
            }
            OpensFrom::Start(start) => (start.dir.clone(), start.others.clone()),
            OpensFrom::Both(start) => {
                let mut others = start.others.clone();
                others.push(match &start.went {
                    Went::Here => self.locations.dir.clone(),
                    Went::To(dir) => dir.clone(),
                });
                (start.dir.clone(), others)
            }
            OpensFrom::Among(dirs) => {
                let mut others: Vec<Dir> = dirs.iter().skip(1).cloned().collect();
                others.push(self.locations.dir.clone());
                (
                    dirs.first()
                        .cloned()
                        .unwrap_or_else(|| self.locations.dir.clone()),
                    others,
                )
            }
        };
        let code = self.locations.dir_holds_code || self.locations.pwd.unplain;
        let moved = Moved {
            mover: usize::MAX,
            moves: self.cds.in_shell,
            dir: std::mem::replace(&mut self.locations.dir, dir),
            dir_code: std::mem::replace(&mut self.locations.dir_holds_code, code),
            elsewhere: std::mem::take(&mut self.locations.elsewhere),
            stayed: std::mem::take(&mut self.locations.stayed),
            adrift: std::mem::replace(&mut self.locations.adrift, false),
            last_stayed: std::mem::take(&mut self.locations.last_cd_stayed),
        };
        self.set_elsewhere(elsewhere);
        self.cds.entered_starts.push(Some(moved));
    }

    /// Put the line back where it was before the last [`Self::enter_from`].
    /// What was read in between is a POSIX substitution, which runs in a
    /// subshell of its own and moves no later command.
    pub(crate) fn leave_from(&mut self) {
        if let Some(moved) = self.cds.entered_starts.pop().flatten() {
            self.locations.dir = moved.dir;
            self.locations.dir_holds_code = moved.dir_code;
            self.locations.elsewhere = moved.elsewhere;
            self.locations.stayed = moved.stayed;
            self.locations.adrift = moved.adrift;
            self.locations.last_cd_stayed = moved.last_stayed;
        }
    }

    /// End the last [`Self::enter_start`] as [`Self::leave_start`] does,
    /// but when what was read in between moved the line itself, leave the
    /// line where that left it and give back the command that moves it on,
    /// for [`Self::move_on`] once the rest of what the command expands is
    /// read: a PowerShell command's later arguments run where an earlier
    /// `$()` left the session, before the command does.
    pub(crate) fn step_out(&mut self) -> Option<usize> {
        let moved_inside = self.moved_since_start();
        let moved = self.cds.entered_starts.pop().flatten()?;
        if moved_inside {
            return Some(moved.mover);
        }
        self.locations.dir = moved.dir;
        self.locations.dir_holds_code = moved.dir_code;
        self.locations.elsewhere = moved.elsewhere;
        self.locations.stayed = moved.stayed;
        self.locations.adrift = moved.adrift;
        self.locations.last_cd_stayed = moved.last_stayed;
        None
    }

    /// Where `mover`, a unit that moves the line, moves it to from where
    /// the line is now, as a path of its shell.
    fn moved_on_to(&self, mover: usize) -> Option<(Arg, Shell)> {
        let unit = self.output.units.get(mover)?;
        let target = moves_to(unit)?;
        // Where a `Pop-Location` goes back to was taken from its stack
        // where it was first read.
        let popped = unit.key().as_deref() == Some("pop-location");
        Some((
            if popped {
                Arg::Unknown(unit.program.text().to_string())
            } else {
                target
            },
            unit.shell,
        ))
    }

    /// Move the line on from where it is by `mover`, which
    /// [`Self::step_out`] gave back; it may fail and leave the line there.
    pub(crate) fn move_on(&mut self, mover: usize) {
        if let Some((target, shell)) = self.moved_on_to(mover) {
            self.move_line(&target, shell, true);
        }
    }

    /// Where a redirect read before [`Self::move_on`] opens its file from:
    /// where the line is, and where `mover` will move it on to from there.
    pub(crate) fn opens_moved_on(&self, mover: usize) -> OpensFrom {
        let Some((target, shell)) = self.moved_on_to(mover) else {
            return OpensFrom::Line;
        };
        let went = self.moved_to(self.locations.dir.as_deref(), &target, shell);
        let mut others: Vec<Dir> = self
            .locations
            .elsewhere
            .iter()
            .chain(&self.locations.stayed)
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), &target, shell))))
            .collect();
        others.extend(self.others());
        OpensFrom::both(Some(Rc::new(went)), others, Went::Here)
    }

    /// The other folders the line may be in now, besides where the walk has
    /// it, as [`Unit::others`] says them for a unit added now.
    fn others(&self) -> Vec<Dir> {
        others(
            self.locations.dir.as_deref(),
            &self.locations.elsewhere,
            &self.locations.stayed,
            self.locations.adrift,
        )
    }

    /// Every folder the line may be in now: where the walk has it, then the
    /// others (see [`Locations::elsewhere`]).
    pub(super) fn places(&self) -> Vec<Dir> {
        std::iter::once(self.locations.dir.clone())
            .chain(self.locations.elsewhere.iter().cloned())
            .collect()
    }

    /// Make the redirects read from now on open their files from `from`, and
    /// give back what it was, to put back.
    pub(crate) fn open_from(&mut self, from: OpensFrom) -> OpensFrom {
        std::mem::replace(&mut self.opens_from, from)
    }

    /// The folders a redirect read now opens its file from: one, or two when
    /// it is not certain where the unit it is on starts, each with whether
    /// it is one of the other folders the line may be in then (see
    /// [`Unit::others`]), after those.
    pub(super) fn redirect_dirs(&self) -> Vec<(Dir, bool)> {
        let (dirs, also) = match &self.opens_from {
            OpensFrom::Line => (vec![self.locations.dir.clone()], self.others()),
            OpensFrom::Start(start) => (vec![start.dir.clone()], start.others.clone()),
            OpensFrom::Both(start) => (
                vec![
                    start.dir.clone(),
                    match &start.went {
                        Went::Here => self.locations.dir.clone(),
                        Went::To(dir) => dir.clone(),
                    },
                ],
                start.others.clone(),
            ),
            OpensFrom::Among(dirs) => (
                dirs.iter()
                    .cloned()
                    .chain(std::iter::once(self.locations.dir.clone()))
                    .collect(),
                Vec::new(),
            ),
        };
        let mut placed: Vec<(Dir, bool)> = dirs.into_iter().map(|dir| (dir, false)).collect();
        for dir in also {
            if !placed.iter().any(|(known, _)| *known == dir) {
                placed.push((dir, true));
            }
        }
        placed
    }

    /// Where the line is now, with the other folders it may be in (see
    /// [`Unit::others`]): where a redirect on the last command of a list
    /// opens when that command does not move the line. The list itself may
    /// have stopped elsewhere, or a plain `cd` before `&&` failed, but then
    /// its last command does not run.
    pub(crate) fn opens_now(&self) -> OpensFrom {
        OpensFrom::start(self.locations.dir.clone(), self.others())
    }

    /// Where a redirect on a group, a loop or a branch that begins now opens
    /// its file from: the folder the line is in now. When the body then runs
    /// again from where its last pass left the line, or an earlier `cd` may
    /// not have moved the line, either may be the one, and the redirect is
    /// also placed from where the line is when it is read.
    pub(crate) fn opens_here(&self) -> OpensFrom {
        if self.locations.maybe_moved {
            // The `cd` that may not have run could have left the line where
            // it began.
            OpensFrom::Among(vec![self.locations.dir.clone(), None])
        } else if self.depth.repeats > 0 {
            OpensFrom::both(self.locations.dir.clone(), self.others(), Went::Here)
        } else {
            OpensFrom::start(self.locations.dir.clone(), self.others())
        }
    }
}
