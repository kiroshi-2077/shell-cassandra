// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! How the walk follows the working directory: a `cd` or `pushd`, the folders
//! the line may be in, and the marks it restores.

use std::rc::Rc;

use super::{Later, LocationStacks, Place, Saved, Split, Stack};
use crate::unit::args::is_switch;
use crate::unit::limits::MAX_ELSEWHERE;
use crate::unit::locations::{
    cmd_drive_switch, fold_dots, folder_key, holds_code, names_after_dots, renames_location,
    steps_up, too_long, whole_path, Dir,
};
use crate::unit::{Arg, Unit};
use crate::{Problem, Shell};

impl Split {
    /// Whether `$PWD` is plain text here: the line has not moved, or moved to
    /// a name it wrote out that holds no code (`sub`). After a `cd` to one
    /// that may (`d$(rm -rf ~)`, `d\044(…)`, `"$x"`, a wildcard that matches
    /// a name the line made: `d*`) it is that name. So it is when the line
    /// makes `PWD` the physical path (`cd -P`, `set -P`: a link's target is
    /// the name) or sets `CDPATH` and moves (the folder it finds is the name).
    pub(crate) fn pwd_is_plain(&self) -> bool {
        !(self.locations.pwd.physical || self.moves_by_cdpath() || self.locations.dir_holds_code)
    }

    /// Whether the line sets `CDPATH` and moves: the folder `cd` finds on it
    /// is the name `PWD` takes.
    fn moves_by_cdpath(&self) -> bool {
        self.cds.all > 0 && (self.options.cdable || self.reassigned("CDPATH"))
    }

    /// Note a `PS4` or `BASH_ENV` value written with `$PWD` in it, which the
    /// shell expands again where it runs, not where it is written.
    pub(crate) fn pwd_used(&mut self, value: &str) {
        if self.locations.pwd.used.is_none() {
            self.locations.pwd.used = Some(value.to_string());
        }
    }

    /// After the whole line is read: a value with `$PWD` in it is expanded
    /// where it runs, so it is judged against every `cd` of the line, those
    /// after it and those in loops, functions and trap actions as well, not
    /// only the ones before it.
    pub(crate) fn settle_pwd(&mut self) {
        if (self.locations.pwd.unplain || self.locations.pwd.physical || self.moves_by_cdpath())
            && self.locations.pwd.used.take().is_some()
        {
            self.problem(Problem::Unknown);
        }
    }

    /// Move the line by a `cd` to `target`, read as a `shell` path; `unsure`
    /// says the `cd` may not have run, so the line may still be where it was.
    pub(super) fn move_line(&mut self, target: &Arg, shell: Shell, unsure: bool) {
        self.cds.count();
        self.note_moved();
        self.cds.relative += usize::from(!whole_path(target, shell));
        if shell == Shell::Posix && target.known().is_some_and(names_after_dots) {
            self.locations.pwd.climbed = true;
        }
        let dir = self.moved_to(self.locations.dir.as_deref(), target, shell);
        // Every other folder the line may be in moves too; a `cd` that
        // may not have run also leaves the line where it was.
        let mut elsewhere: Vec<Dir> = self
            .locations
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        if unsure {
            elsewhere.push(self.locations.dir.clone());
            elsewhere.extend(self.locations.elsewhere.iter().cloned());
        }
        // The folders a plain `cd` that failed left the line in move
        // on too; a `cd` that may not have run keeps them as they were,
        // and a plain one that may have failed keeps every folder the
        // line may be in now (see [`Locations::stayed`]).
        let mut stayed: Vec<Dir> = self
            .locations
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let mut added = Vec::new();
        if unsure {
            stayed.extend(self.locations.stayed.iter().cloned());
        } else if !steps_up(target, shell) {
            added = std::iter::once(self.locations.dir.clone())
                .chain(self.locations.elsewhere.iter().cloned())
                .chain(self.locations.stayed.iter().cloned())
                .filter(|folder| !stayed.contains(folder))
                .collect();
            stayed.extend(added.iter().cloned());
        }
        // The folder holds code when the target does (it replaced the
        // folder, or was put after it), or when the folder did and the
        // target was put after it: a join is longer than its target.
        // Only the target is read, never the whole folder again.
        let target_text = target.known();
        self.locations.dir_holds_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.locations.dir_holds_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.locations.pwd.unplain |= self.locations.dir_holds_code;
        self.locations.dir = Some(Rc::new(dir));
        self.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
        added.retain(|folder| self.locations.stayed.contains(folder));
        self.locations.last_cd_stayed = added;
    }

    /// Keep PowerShell's location stacks (see [`LocationStacks`]) for `unit`,
    /// which is about to be added: `Push-Location` saves where the line is,
    /// `Set-Location -StackName` picks the stack, and `Pop-Location` takes
    /// the last folder saved, which is returned when the line goes back to
    /// it. A step the line may or may not take, or take again, leaves every
    /// stack unknown, and so does a block or a script the guard does not read
    /// that may move the line (`moves`: `& $b`, `iex $s`), which may save or
    /// take a folder too.
    pub(super) fn location_step(&mut self, unit: &Unit, moves: bool) -> Option<Saved> {
        if unit.acts.relocates || (moves && unit.key().as_deref() == Some("invoke-expression")) {
            self.powershell.stack_steps += 1;
            self.powershell.stacks.lost = true;
            return None;
        }
        let key = unit.key()?;
        // An alias of a location cmdlet's name (`Set-Alias popd Get-Date`),
        // or of a name only known when it runs, may stand in for it.
        if renames_location(unit, &key) {
            self.lose_locations();
            return None;
        }
        if !matches!(
            key.as_str(),
            "push-location" | "pop-location" | "set-location"
        ) {
            return None;
        }
        let params = crate::powershell::Params::cmdlet(&unit.args, &crate::powershell::LOCATION);
        let named = params.has(&["stackname"]);
        // In a later stage of a pipeline it runs once for each item, which
        // may give it its folder and its stack (`$s | Pop-Location`).
        let piped = unit.stage.is_some_and(|stage| stage.index > 0);
        if key == "set-location" && !named && !piped {
            return None;
        }
        self.powershell.stack_steps += 1;
        let certain = self.depth.branches == self.depth.always_taken
            && self.depth.repeats == 0
            && self.depth.bodies == 0
            && unit.wrappers.is_empty()
            && !piped
            && crate::powershell::location_binds(&unit.args, &key);
        if !certain {
            self.powershell.stacks.lost = true;
            if key == "set-location" {
                self.powershell.stacks.default = Stack::Unknown;
            }
            return None;
        }
        // The stack it names, in lower case; `None` when that is only known
        // when it runs (`-StackName $s`, or no value at all).
        let name = if named {
            match params.values(&["stackname"]).first() {
                Some(Arg::Known(name)) => Some(name.to_ascii_lowercase()),
                _ => None,
            }
        } else {
            match &self.powershell.stacks.default {
                Stack::Session => Some("default".to_string()),
                Stack::Named(name) => Some(name.clone()),
                Stack::Unknown => None,
            }
        };
        match key.as_str() {
            "set-location" => {
                self.powershell.stacks.default = name.map_or(Stack::Unknown, Stack::Named);
                None
            }
            "push-location" => {
                let Some(name) = name else {
                    self.powershell.stacks.lost = true;
                    return None;
                };
                let saved = Saved {
                    dir: self.locations.dir.clone(),
                    dir_code: self.locations.dir_holds_code,
                    elsewhere: self.locations.elsewhere.clone(),
                    stayed: self.locations.stayed.clone(),
                };
                match self
                    .powershell
                    .stacks
                    .stacks
                    .iter_mut()
                    .find(|(n, _)| *n == name)
                {
                    Some((_, stack)) => stack.push(saved),
                    None => self.powershell.stacks.stacks.push((name, vec![saved])),
                }
                None
            }
            _ => {
                let Some(name) = name else {
                    self.powershell.stacks.lost = true;
                    return None;
                };
                if self.powershell.stacks.lost {
                    return None;
                }
                let stack = self
                    .powershell
                    .stacks
                    .stacks
                    .iter_mut()
                    .find(|(n, _)| *n == name)
                    .map(|(_, stack)| stack);
                // A stack the line did not fill holds what the session saved
                // before it: from here on no stack can be read.
                let saved = stack.and_then(Vec::pop);
                if saved.is_none() {
                    self.powershell.stacks.lost = true;
                }
                saved
            }
        }
    }

    /// Note that a step the line may or may not take came before, as a
    /// function or an alias that stands in for a location cmdlet does: no
    /// location stack can be read after it.
    pub(crate) fn lose_locations(&mut self) {
        self.powershell.stack_steps += 1;
        self.powershell.stacks.lost = true;
    }

    /// Start a runspace of its own (a thread job's, a `-Parallel` block's),
    /// whose location stacks are empty, and give back the line's, to put
    /// back with [`Self::restore_locations`] once it is read.
    pub(crate) fn take_locations(&mut self) -> LocationStacks {
        std::mem::take(&mut self.powershell.stacks)
    }

    /// Put back the line's location stacks, from [`Self::take_locations`].
    pub(crate) fn restore_locations(&mut self, locations: LocationStacks) {
        self.powershell.stacks = locations;
    }

    /// Where a `cd` to `target` takes the line from `from`.
    pub(super) fn moved_to(&self, from: Option<&Arg>, target: &Arg, shell: Shell) -> Arg {
        match crate::path::within(from, target, shell) {
            // Once the line makes a drive, a drive letter may name it: the
            // place is only known when it runs.
            Arg::Known(text)
                if self.powershell.psdrive && crate::path::drive_of(&text).is_some() =>
            {
                Arg::Unknown(text)
            }
            // A folder spelt longer, or deeper, than any a system opens:
            // every path read from it would cost its length. A `cd` folds
            // the `..` it applies, so such a spelling is folded (going down
            // and back up is no longer than staying), unless a `cd` may
            // have followed a link physically; still too long, the folder is
            // not followed.
            Arg::Known(text) if too_long(&text) => {
                let folded = (shell != Shell::Posix
                    || !(self.locations.pwd.physical || self.locations.pwd.climbed))
                    .then(|| fold_dots(&text, shell))
                    .flatten()
                    .filter(|folded| !too_long(folded));
                match folded {
                    Some(folded) => Arg::Known(folded),
                    None => Arg::Unknown(target.text().to_string()),
                }
            }
            dir => dir,
        }
    }

    /// Say the line may also be in each of `folders` (see
    /// [`Locations::elsewhere`]), once each and not where the walk has it; more
    /// than [`MAX_ELSEWHERE`] is one folder only known when it runs.
    pub(super) fn set_elsewhere(&mut self, folders: Vec<Dir>) {
        let mut kept = self.distinct(folders);
        if kept.len() > MAX_ELSEWHERE {
            kept = vec![Some(Rc::new(Arg::Unknown(
                "where a cd that may not have run left the line".to_string(),
            )))];
        }
        self.locations.elsewhere = kept;
    }

    /// Each of `folders` once, and not where the walk has the line: two
    /// spellings of a folder whose `..` fold to the same one are one folder,
    /// as a `cd` folds them (`a/..` is where `a` is), unless a `cd` may have
    /// followed a link physically (see [`Self::moved_to`]).
    fn distinct(&self, folders: Vec<Dir>) -> Vec<Dir> {
        let folds = self.folds();
        let here = folder_key(self.locations.dir.as_deref(), folds);
        let keys: Vec<_> = folders
            .iter()
            .map(|folder| folder_key(folder.as_deref(), folds))
            .collect();
        let mut keep = vec![false; keys.len()];
        for (at, folded) in keys.iter().enumerate() {
            let seen = keys
                .iter()
                .zip(&keep)
                .take(at)
                .any(|(earlier, kept)| *kept && earlier == folded);
            keep[at] = *folded != here && !seen;
        }
        folders
            .into_iter()
            .zip(keep)
            .filter_map(|(folder, kept)| kept.then_some(folder))
            .collect()
    }

    /// The shell whose spelling of a folder [`folder_key`] folds, `None`
    /// when a `cd` may have followed a link physically (see
    /// [`Self::moved_to`]).
    pub(super) fn folds(&self) -> Option<Shell> {
        self.locations.last_unit_shell.filter(|shell| {
            *shell != Shell::Posix || !(self.locations.pwd.physical || self.locations.pwd.climbed)
        })
    }

    /// Keep distinct fallback folders for a failed `cd`. Once the set exceeds
    /// the tracking limit, the working directory is no longer known.
    pub(super) fn set_stayed(&mut self, folders: Vec<Dir>) {
        let mut kept = self.distinct(folders);
        if self.locations.adrift || kept.len() > MAX_ELSEWHERE {
            self.locations.adrift = true;
            kept.clear();
        }
        self.locations.stayed = kept;
    }

    /// Where the cmd unit `unit`, which moves to `target`, takes the line,
    /// and `None` when it leaves the line where it was. `cd` and `chdir`
    /// without `/d` set the working directory of the drive they name and do
    /// not change the drive the line is on, so a path on another drive does
    /// not move the line; `/d`, `pushd` and a drive switch (`D:`) change the
    /// drive. A move to another drive may not have run (a branch, a failed
    /// `cd /d`), so the drive the line is then on is only a guess; when it is
    /// not known, or only guessed, and the path names another drive, the
    /// path may or may not have moved the line, so the place is not known
    /// either.
    pub(super) fn cmd_target(&mut self, unit: &Unit, target: Arg) -> Option<Arg> {
        if let Some(letter) = cmd_drive_switch(unit) {
            self.change_drive(Some(letter.to_ascii_uppercase()));
            return Some(target);
        }
        let key = unit.key().unwrap_or_default();
        match key.as_str() {
            "popd" => {
                self.change_drive(None);
                return Some(target);
            }
            "cd" | "chdir" | "pushd" => {}
            // `cd..`, `cd\`: no drive in the name.
            _ => return Some(target),
        }
        let Some(text) = target.known() else {
            // A path only known when it runs may carry `/d`.
            self.change_drive(None);
            return Some(target);
        };
        // `/dD:\x` written together is read by cmd as `/d` and a path.
        let glued = unit.args.iter().filter_map(Arg::known).any(|arg| {
            arg.get(..2)
                .is_some_and(|start| start.eq_ignore_ascii_case("/d"))
                && arg.len() > 2
                && !is_switch(arg)
        });
        if glued {
            self.change_drive(None);
            return Some(Arg::Unknown(text.to_string()));
        }
        let switch = unit
            .args
            .first()
            .and_then(Arg::known)
            .is_some_and(|arg| arg.eq_ignore_ascii_case("/d"));
        // The drive a path names: its own letter, or home's for `~`.
        let named = if let Some(letter) = crate::path::drive_of(text) {
            Some(Some(letter))
        } else if text
            .strip_prefix('~')
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
        {
            Some(self.cmd.home)
        } else {
            None
        };
        if switch || key == "pushd" {
            // A network path is mapped to a drive letter the line does not
            // name.
            if text.starts_with(r"\\") || text.starts_with("//") {
                self.change_drive(None);
            } else if let Some(there) = named {
                self.change_drive(there);
            }
            return Some(target);
        }
        match named {
            // Only the drive's own working directory is shown: nothing moves.
            Some(Some(_)) if text.len() == 2 => None,
            None => Some(target),
            Some(there) if there.is_some() && there == self.cmd.current => Some(target),
            Some(_) if self.cmd.current.is_some() && !self.cmd.guess => None,
            Some(_) => Some(Arg::Unknown(text.to_string())),
        }
    }

    /// The line is now on `to` (`None`: not known). It is surely there only
    /// when it surely was, and the move did not change the drive.
    pub(super) fn change_drive(&mut self, to: Option<char>) {
        self.cmd.guess = !(to.is_some() && to == self.cmd.current && !self.cmd.guess);
        self.cmd.current = to;
    }

    /// Start what is read next in `target`, as a process started there
    /// does (a PowerShell job's `-WorkingDirectory`): it is no `cd` of this
    /// shell, so the caller puts the line back where it was afterwards.
    pub(crate) fn enter(&mut self, target: &Arg, shell: Shell) {
        let dir = self.moved_to(self.locations.dir.as_deref(), target, shell);
        let elsewhere = self
            .locations
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let stayed = self
            .locations
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let target_text = target.known();
        self.locations.dir_holds_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.locations.dir_holds_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.locations.dir = Some(Rc::new(dir));
        self.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
    }

    /// Read an action that runs later from somewhere unknown.
    pub(super) fn move_later(&mut self, later: &Later) {
        let moved = Rc::new(Arg::Unknown("where the line moves to".to_string()));
        for unit in self
            .output
            .units
            .get_mut(later.units.clone())
            .unwrap_or_default()
        {
            unit.dir = Some(moved.clone());
        }
        for write in self
            .output
            .writes
            .get_mut(later.writes.clone())
            .unwrap_or_default()
        {
            write.dir = Some(moved.clone());
        }
        for read in self
            .output
            .reads
            .get_mut(later.reads.clone())
            .unwrap_or_default()
        {
            read.dir = Some(moved.clone());
        }
    }

    /// Start what a wrapper runs in `target`, the folder its own option
    /// names (`env -C DIR`, `pnpm --dir DIR`, `Start-Process
    /// -WorkingDirectory DIR`, `start /d DIR`), read as a `shell` path: every
    /// folder the line may be in moves there, as for a `cd` that ran. The
    /// wrapper fails rather than run its program anywhere else. The move is
    /// that program's alone: [`Self::leave_folders`] puts the line back.
    pub(crate) fn start_in(&mut self, target: &Arg, shell: Shell) {
        self.starts_elsewhere();
        self.locations.wrapped_from.push(self.dir_snapshot());
        if shell == Shell::Cmd {
            // `start /d` names the whole folder: its drive too, and a network
            // path is on a drive the line does not name.
            match target.known() {
                Some(text) if text.starts_with(r"\\") || text.starts_with("//") => {
                    self.change_drive(None);
                }
                Some(text) => {
                    if let Some(letter) = crate::path::drive_of(text) {
                        self.change_drive(Some(letter));
                    }
                }
                None => self.change_drive(None),
            }
        }
        let dir = self.moved_to(self.locations.dir.as_deref(), target, shell);
        let elsewhere: Vec<Dir> = self
            .locations
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let stayed: Vec<Dir> = self
            .locations
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        // As for a `cd`: the folder holds code when the target does, or when
        // the folder did and the target was put after it.
        let target_text = target.known();
        self.locations.dir_holds_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.locations.dir_holds_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.locations.pwd.unplain |= self.locations.dir_holds_code;
        self.locations.dir = Some(Rc::new(dir));
        self.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
    }

    /// How many folders wrappers have started their programs in and the
    /// line is still in, to give to [`Self::leave_folders`].
    pub(crate) fn folders_mark(&self) -> usize {
        self.locations.wrapped_from.len()
    }

    /// Put the line back where it was before the folders wrappers started
    /// their programs in since `mark` (see [`Self::start_in`]).
    pub(crate) fn leave_folders(&mut self, mark: usize) {
        if mark < self.locations.wrapped_from.len() {
            let mut left = self.locations.wrapped_from.split_off(mark);
            let place = left.swap_remove(0);
            self.restore_dir(place);
        }
    }

    /// Run what comes next from a folder only known when it runs, `why`, as
    /// a `cd` there would: the script a program runs in a folder of its own
    /// choosing (`git submodule foreach`). Put back with
    /// [`Self::restore_dir`] from a [`Self::dir_snapshot`] taken before.
    pub(crate) fn move_unknown(&mut self, why: &str) {
        self.cds.count();
        self.note_moved();
        self.locations.dir = Some(Rc::new(Arg::Unknown(why.to_string())));
        self.locations.dir_holds_code = true;
        self.locations.pwd.unplain = true;
        self.locations.elsewhere.clear();
        self.locations.stayed.clear();
        self.locations.last_cd_stayed.clear();
    }

    /// Where the line has moved to, to put back after a subshell or a nested
    /// script whose `cd` must not reach the rest of the line.
    pub(crate) fn dir_snapshot(&self) -> Place {
        Place {
            dir: self.locations.dir.clone(),
            dir_code: self.locations.dir_holds_code,
            drive: self.cmd.current,
            drive_guess: self.cmd.guess,
            moves: self.cds.in_shell,
            later: self.bodies.later.len(),
            maybe_moved: self.locations.maybe_moved,
            elsewhere: self.locations.elsewhere.clone(),
            stayed: self.locations.stayed.clone(),
            locations: self.powershell.stacks.clone(),
        }
    }

    /// Put the line back where it was. An action that runs later, set inside
    /// what ended, is settled by the `cd`s inside it, and the rest of the
    /// line counts against it as it would against one set before.
    pub(crate) fn restore_dir(&mut self, place: Place) {
        let inside = self.bodies.later.split_off(place.later);
        for mut later in inside {
            if later.moved_since(self.cds.in_shell, self.cds.all) {
                self.move_later(&later);
            } else {
                later.moves = place.moves;
                self.bodies.later.push(later);
            }
        }
        self.locations.dir = place.dir;
        self.locations.dir_holds_code = place.dir_code;
        self.cmd.current = place.drive;
        self.cmd.guess = place.drive_guess;
        self.cds.in_shell = place.moves;
        self.locations.maybe_moved = place.maybe_moved;
        self.locations.elsewhere = place.elsewhere;
        self.locations.stayed = place.stayed;
        self.powershell.stacks = place.locations;
        self.locations.last_cd_stayed.clear();
    }
}
