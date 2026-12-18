// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The bodies of functions, loops and code that runs later: beginning one,
//! ending it and settling where its calls run.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use super::{
    Began, Body, BodyStart, FunctionRun, Later, Read, RepeatBody, Repeating, Repeats, Split,
};
use crate::unit::limits::MAX_ELSEWHERE;
use crate::unit::locations::{add_folder, folder_key, same_folder, spread, Dir, AGAIN};
use crate::unit::variables::RubyValue;
use crate::unit::{key, Arg, Write};
use crate::{Problem, Shell};

impl Split {
    /// Note where an action that runs later begins, which the walk is about
    /// to read in place.
    pub(crate) fn begin_later(&self) -> Began {
        Began {
            units: self.output.units.len(),
            writes: self.output.writes.len(),
            reads: self.output.reads.len(),
            moved: self.cds.all,
            location_steps: self.powershell.stack_steps,
            variables: self.program_env.argument_variables.len(),
        }
    }

    /// Note where a loop or a function body begins, which the walk is about
    /// to read in place (see [`Self::end_body`]). Kept off the frame of the
    /// walk, which the deepest nesting recurses through.
    #[inline(never)]
    pub(crate) fn begin_body(&mut self) {
        let places = std::iter::once(&self.locations.dir)
            .chain(&self.locations.elsewhere)
            .chain(&self.locations.stayed)
            .cloned()
            .collect();
        self.bodies.began.push(BodyStart {
            units: self.output.units.len(),
            writes: self.output.writes.len(),
            reads: self.output.reads.len(),
            moves: self.cds.in_shell,
            moved: self.cds.all,
            redirects: None,
            places,
            adrift: self.locations.adrift,
            relative_moves: self.cds.relative,
            variables: self.program_env.argument_variables.len(),
        });
    }

    /// Note that a zsh `repeat` starts here, whose body runs again and
    /// again: the command after its count, the group that command opens
    /// (`repeat 3 { … }`, `repeat 3 time { … }`) or the list after `do`
    /// (`repeat 3 do …; done`, when `body` is [`RepeatBody::Do`]). The grammar has no
    /// `repeat`, so it reads the `{` or `do` and the first command of the
    /// body as words of the one command, and the rest of the body as the
    /// commands after it, up to a `}` or `done` of their own. The body is
    /// read as a loop's (see [`Self::end_body`]) from here to where the walk
    /// takes that `}` or `done` off. A [`RepeatBody::Short`] body, a command that opens
    /// neither (`repeat 3 rm -rf build && cd /`, `repeat 3 time { … } &&
    /// …`), is zsh's `repeat N` and a sublist: it ends with the chain of
    /// `&&`, `||` and `|` where the groups it opens close (see
    /// [`Self::end_repeats`]). Called before the groups the command opens
    /// are counted; gives where the body is among those open.
    pub(crate) fn begin_repeat(&mut self, body: RepeatBody) -> usize {
        self.depth.branches += 1;
        self.depth.bodies += 1;
        self.depth.repeats += 1;
        self.zsh_repeat.repeating.push(Repeating {
            groups: self.zsh_repeat.open_groups,
            dos: self.zsh_repeat.open_dos,
            body: self.bodies.began.len(),
            read: false,
            short: body == RepeatBody::Short,
        });
        self.begin_body();
        self.zsh_repeat.open_dos += usize::from(body == RepeatBody::Do);
        self.zsh_repeat.repeating.len() - 1
    }

    /// Note that the `repeat` body at `at` (see [`Self::begin_repeat`])
    /// ends with the statement whose node id is `node`, when the walk
    /// leaves it (see [`Self::left`]), or that it may close as soon as its
    /// groups and lists do, when `node` is `None`.
    pub(crate) fn repeat_until(&mut self, at: usize, node: Option<usize>) {
        match node {
            Some(node) => self.zsh_repeat.waits.push((node, at)),
            None => {
                if let Some(repeating) = self.zsh_repeat.repeating.get_mut(at) {
                    repeating.read = true;
                }
            }
        }
    }

    /// How many `repeat` bodies are open, for [`Self::end_repeats`].
    pub(crate) fn repeats_open(&self) -> usize {
        self.zsh_repeat.repeating.len()
    }

    /// Note that the command whose walk began with `open` `repeat` bodies
    /// open has been read, in the chain of `&&`, `||` and `|` whose node id
    /// is `chain`, if it is in one: a `repeat` it started whose body is
    /// that command alone (`repeat 3 eval '…'`) ends here, and a short one
    /// in a chain (`repeat 3 rm -rf build && cd /`) where the walk leaves
    /// the chain.
    pub(crate) fn end_repeats(&mut self, open: usize, chain: Option<usize>) {
        for repeating in self.zsh_repeat.repeating.iter_mut().skip(open) {
            repeating.read = true;
        }
        self.close_repeats(chain);
    }

    /// Note that the walk left the statement whose node id is `node`, in
    /// the chain `chain`, if it is in one: each `repeat` body that waited
    /// for it may close.
    pub(crate) fn left(&mut self, node: usize, chain: Option<usize>) {
        let mut any = false;
        while self
            .zsh_repeat
            .waits
            .last()
            .is_some_and(|(id, _)| *id == node)
        {
            if let Some((_, at)) = self.zsh_repeat.waits.pop() {
                if let Some(repeating) = self.zsh_repeat.repeating.get_mut(at) {
                    repeating.read = true;
                }
                any = true;
            }
        }
        if any {
            self.close_repeats(chain);
        }
    }

    /// Note that the walk took off a `done` that closes a list a `repeat`
    /// opened; the body closes once its command is read.
    pub(crate) fn close_do(&mut self) {
        self.zsh_repeat.open_dos = self.zsh_repeat.open_dos.saturating_sub(1);
    }

    /// End each `repeat` body that closes now, the innermost first: its
    /// command is read, and the groups and lists open are those that were
    /// open before it. A short body in the chain `chain` waits for the walk
    /// to leave the chain instead.
    fn close_repeats(&mut self, chain: Option<usize>) {
        while let Some(repeating) = self.zsh_repeat.repeating.last_mut() {
            if !(repeating.read
                && repeating.groups == self.zsh_repeat.open_groups
                && repeating.dos == self.zsh_repeat.open_dos)
            {
                break;
            }
            if let (true, Some(chain)) = (repeating.short, chain) {
                repeating.read = false;
                let at = self.zsh_repeat.repeating.len() - 1;
                self.zsh_repeat.waits.push((chain, at));
                break;
            }
            if let Some(repeating) = self.zsh_repeat.repeating.pop() {
                self.end_repeat(&repeating, true);
            }
        }
    }

    /// End the body of `repeating`, as a loop's when it `closes` where it
    /// began: with no loop or function body the grammar read begun since
    /// and still open, nor one that ended since that began before it
    /// (`while …; do repeat 3 do …; done; …; done`, where the grammar's
    /// `done` closes the `while`). A body that does not cannot be read.
    fn end_repeat(&mut self, repeating: &Repeating, closes: bool) {
        if closes && self.bodies.began.len() == repeating.body + 1 {
            self.end_body(None);
        } else {
            if repeating.body < self.bodies.began.len() {
                self.bodies.began.remove(repeating.body);
            }
            self.problem(Problem::Opaque);
        }
        self.depth.repeats -= 1;
        self.depth.bodies -= 1;
        self.depth.branches -= 1;
    }

    /// Set aside the `repeat` bodies and `do` lists open, for a script read
    /// in the middle of them: a body closes in the script it opens in.
    pub(crate) fn take_repeats(&mut self) -> Repeats {
        Repeats {
            repeating: std::mem::take(&mut self.zsh_repeat.repeating),
            dos: std::mem::take(&mut self.zsh_repeat.open_dos),
            waits: std::mem::take(&mut self.zsh_repeat.waits),
        }
    }

    /// Put back what [`Self::take_repeats`] set aside, once the script is
    /// read: a body or a `do` list it left open is a script the shell does
    /// not run as written.
    pub(crate) fn restore_repeats(
        &mut self,
        Repeats {
            repeating,
            dos,
            waits,
        }: Repeats,
    ) {
        // The node ids a body waited for are the script's own.
        self.zsh_repeat.waits = waits;
        if std::mem::replace(&mut self.zsh_repeat.open_dos, dos) > 0 {
            self.problem(Problem::Opaque);
        }
        let left = std::mem::replace(&mut self.zsh_repeat.repeating, repeating);
        for repeating in left.iter().rev() {
            self.end_repeat(repeating, false);
        }
    }

    /// Note that the redirects written on the definition of the function
    /// whose body was read last come next: each is opened where a call is
    /// made, which [`Self::defined`] works out, so they are not the body's.
    pub(crate) fn definition_redirects(&mut self) {
        let (writes, reads) = (self.output.writes.len(), self.output.reads.len());
        if let Some(start) = self.bodies.began.last_mut() {
            start.redirects.get_or_insert((writes, reads));
        }
    }

    /// Note that the loop or the function body begun last has been read in
    /// place; `function` is the function's name as a call names it, `None`
    /// for a loop. Each pass of a loop after the first starts where the last
    /// left the line, so when a `cd` this shell runs in the loop may leave
    /// the line in a folder it may not have been in when the loop began
    /// (one that comes back where it began, `cd sub; …; cd ..`, does not),
    /// each path of the loop is judged from there, and from a folder only
    /// known when it runs, as well. A function body runs where it is
    /// called, after its definition, so the same holds for its paths when a
    /// `cd` is read anywhere from the start of the body on: in the body
    /// itself, which a second call starts from, or later in the line, a
    /// subshell's too, which may call it; they are judged from where each
    /// call is made too. It is the rule of an action that runs later, but
    /// each path is judged from where the walk has it too (see
    /// [`Self::settle_bodies`]).
    #[inline(never)]
    pub(crate) fn end_body(&mut self, function: Option<&str>) {
        let Some(start) = self.bodies.began.pop() else {
            return;
        };
        let (writes, reads) = start
            .redirects
            .unwrap_or((self.output.writes.len(), self.output.reads.len()));
        let mut body = Body {
            units: start.units..self.output.units.len(),
            writes: start.writes..writes,
            reads: start.reads..reads,
            from: Vec::new(),
            again: true,
        };
        if let Some(name) = function {
            self.bodies.function_runs.push(FunctionRun {
                body,
                moved: start.moved,
                name: name.to_string(),
            });
            return;
        }
        // A later pass runs the commands before a variable is set with the
        // value the pass before gave it.
        let values = self.ruby_values_since(start.variables);
        if !values.is_empty() {
            self.bodies
                .loop_values
                .push((start.units..self.output.units.len(), values));
        }
        if self.cds.in_shell != start.moves {
            let (new, from, lost) = self.ends_elsewhere(&start);
            if new {
                // A pass that starts in a folder the first may end in ends
                // in one of them again, when every `cd` goes to a whole path
                // and none of them is lost: otherwise each pass may go on
                // further (`cd sub` goes to `sub/sub`).
                body.again = lost
                    || from.len() >= MAX_ELSEWHERE
                    || self.cds.relative != start.relative_moves;
                body.from = from;
                self.bodies.reruns.push(body);
            }
        }
    }

    /// Whether a loop that began at `start` may leave the line, once its
    /// body has run, in a folder it may not have been in when it began, and
    /// each such folder the walk knows: where the next pass starts; and
    /// whether one of them is only known when it runs.
    fn ends_elsewhere(&self, start: &BodyStart) -> (bool, Vec<Dir>, bool) {
        let folds = self.folds();
        let began: Vec<_> = start
            .places
            .iter()
            .map(|place| folder_key(place.as_deref(), folds))
            .collect();
        let lost = self.locations.adrift && !start.adrift;
        let (mut new, mut unknown) = (lost, lost);
        let mut from = Vec::new();
        for place in std::iter::once(&self.locations.dir)
            .chain(&self.locations.elsewhere)
            .chain(&self.locations.stayed)
        {
            if !began.contains(&folder_key(place.as_deref(), folds)) {
                new = true;
                unknown |= place
                    .as_deref()
                    .is_some_and(|place| place.known().is_none());
                add_folder(&mut from, place);
            }
        }
        (new, from, unknown)
    }

    /// After the whole line is read, and the bodies' hidden names settled:
    /// each unit of a loop or a function body that may run again from a
    /// folder only known when it runs (see [`Self::end_body`]) is judged
    /// from there too (see [`Unit::rerun`]), and each of its redirects is
    /// made from there as well, once for each file. The bodies nest, so
    /// their ranges are joined first and each unit and redirect is read once.
    pub(crate) fn settle_bodies(&mut self) {
        self.place_calls();
        let reruns = std::mem::take(&mut self.bodies.reruns);
        if reruns.is_empty() {
            return;
        }
        let again = Some(Rc::new(Arg::Unknown(AGAIN.to_string())));
        let folders = |body: &Body| {
            let mut folders = Vec::new();
            if body.again {
                folders.push(again.clone());
            }
            for folder in &body.from {
                add_folder(&mut folders, folder);
            }
            folders
        };
        let ranges = |range: fn(&Body) -> Range<usize>| {
            spread(reruns.iter().map(|body| (range(body), folders(body))))
        };
        for (range, folders) in ranges(|body| body.units.clone()) {
            for unit in self.output.units.get_mut(range).unwrap_or_default() {
                unit.rerun = Rc::clone(&folders);
            }
        }
        let mut seen = HashSet::new();
        let mut writes = Vec::new();
        for (range, folders) in ranges(|body| body.writes.clone()) {
            for write in self.output.writes.get(range).unwrap_or_default() {
                for folder in folders.iter() {
                    if !same_folder(write.dir.as_deref(), folder.as_deref())
                        && seen.insert((
                            write.shell,
                            write.target.clone(),
                            write.hidden,
                            folder.clone(),
                        ))
                    {
                        writes.push(Write {
                            dir: folder.clone(),
                            possible: false,
                            ..write.clone()
                        });
                    }
                }
            }
        }
        self.output.writes.extend(writes);
        seen.clear();
        let mut reads = Vec::new();
        for (range, folders) in ranges(|body| body.reads.clone()) {
            for read in self.output.reads.get(range).unwrap_or_default() {
                for folder in folders.iter() {
                    if !same_folder(read.dir.as_deref(), folder.as_deref())
                        && seen.insert((
                            read.shell,
                            read.target.clone(),
                            read.hidden,
                            folder.clone(),
                        ))
                    {
                        reads.push(Read {
                            dir: folder.clone(),
                            ..read.clone()
                        });
                    }
                }
            }
        }
        self.output.reads.extend(reads);
    }

    /// The function bodies a `cd` came after (see [`Self::end_body`]) may
    /// run again, from where each call of their name is made, and a zsh
    /// `TRAP…` function, which zsh calls itself when the signal comes,
    /// from where the line ends too: each joins [`Bodies::reruns`] with those
    /// folders. The folders are kept by name, at most [`MAX_ELSEWHERE`] of
    /// them, so a line of many calls is read once.
    fn place_calls(&mut self) {
        // (A trap function's folders are where the line ends: see
        // [`Self::note_end`].)
        let moved = self.cds.all;
        let calls_end = self
            .bodies
            .function_runs
            .iter()
            .any(|run| run.moved != moved)
            .then(|| self.calls_end())
            .flatten();
        let runs: Vec<FunctionRun> = std::mem::take(&mut self.bodies.function_runs)
            .into_iter()
            .filter(|run| run.moved != moved && !self.uncalled_since(run, calls_end))
            .collect();
        if runs.is_empty() {
            return;
        }
        let mut called: HashMap<&str, Vec<Dir>> = runs
            .iter()
            .map(|run| (run.name.as_str(), Vec::new()))
            .collect();
        for unit in &self.output.units {
            let Some(program) = unit.program.known() else {
                continue;
            };
            let name = if unit.shell == Shell::Posix {
                Cow::Borrowed(program)
            } else {
                Cow::Owned(program.to_ascii_lowercase())
            };
            let Some(folders) = called.get_mut(name.as_ref()) else {
                continue;
            };
            if folders.len() < MAX_ELSEWHERE {
                add_folder(folders, &unit.dir);
                for folder in unit.moved_off() {
                    add_folder(folders, &folder);
                }
            }
        }
        let end = std::mem::take(&mut self.locations.at_end);
        let mut bodies = Vec::with_capacity(runs.len());
        for run in &runs {
            let mut from = called.get(run.name.as_str()).cloned().unwrap_or_default();
            if run
                .name
                .strip_prefix("TRAP")
                .is_some_and(|signal| !signal.is_empty())
            {
                for folder in &end {
                    add_folder(&mut from, folder);
                }
            }
            bodies.push(from);
        }
        for (run, from) in runs.into_iter().zip(bodies) {
            self.bodies.reruns.push(Body { from, ..run.body });
        }
    }

    /// Note where the `cd` read now is among the units (see
    /// [`Cds::places`]).
    pub(super) fn note_moved(&mut self) {
        let at = if self.depth.repeats > 0 {
            self.bodies.began.first().map_or(0, |body| body.units)
        } else {
            self.output.units.len()
        };
        self.cds.unit_places.push(at);
    }

    /// Whether the body of `run` cannot run after any `cd` read since it
    /// began: the first of them comes after the body, and after every unit
    /// that may call a function (`calls_end`, see [`Self::calls_end`]), and
    /// the shell calls no function of that name by itself (zsh's `TRAP…`
    /// and hook functions, which `chpwd` is on every `cd`; bash's
    /// `command_not_found_handle`). Then each call is made before the `cd`,
    /// from where the walk has it: `f() { rm -rf build; }; f; (cd sub &&
    /// make)`.
    fn uncalled_since(&self, run: &FunctionRun, calls_end: Option<usize>) -> bool {
        const HOOKS: [&str; 9] = [
            "chpwd",
            "precmd",
            "preexec",
            "periodic",
            "zshexit",
            "zshaddhistory",
            "zsh_directory_name",
            "command_not_found_handle",
            "command_not_found_handler",
        ];
        let Some(calls_end) = calls_end else {
            return false;
        };
        let Some(&cd) = self.cds.unit_places.get(run.moved) else {
            return false;
        };
        cd >= run.body.units.end
            && calls_end <= cd
            && !run.name.starts_with("TRAP")
            && !HOOKS.contains(&run.name.as_str())
    }

    /// One past the last unit that may call a function the line defines:
    /// one named as a function the line defines (any, since one may call
    /// another), one known only when it runs, a builtin that runs code it is
    /// given (`eval`, `command`), or one given a word that names such a
    /// function or is only known when it runs, since a builtin may call a
    /// function by a name it is given (`mapfile -C f`, `compgen -F f`,
    /// `complete -F f`, `bind -x '"\C-x": f'`). `None` when the line may
    /// call a function in a way no unit shows: a line that is not all POSIX,
    /// an action that runs later (a `trap`'s, which may run after any `cd`),
    /// an alias, a variable that names hooks or holds a prompt the shell
    /// runs (`chpwd_functions`, `PROMPT_COMMAND`, `PS1`, zsh's `PROMPT`), a
    /// function exported to the programs the line starts (`export -f`,
    /// `set -a`), a file it sources (which may set a trap or a hook), zsh's
    /// `functions` with an option (`functions -c f g` copies one to a name
    /// the line does not define, `functions -M f` lets arithmetic call it),
    /// or zsh's `repeat`, which runs what comes before a `cd` in it again
    /// after it, and whose body the grammar does not read as one: the walk
    /// reads it as a loop from the words around it (see
    /// [`Self::begin_repeat`]).
    fn calls_end(&self) -> Option<usize> {
        const RUNS: [&str; 11] = [
            "eval",
            "trap",
            "alias",
            "command",
            "builtin",
            "exec",
            "fc",
            "sched",
            "autoload",
            "add-zsh-hook",
            "zle",
        ];
        const UNSEEN: [&str; 3] = ["source", ".", "repeat"];
        let unseen = |name: &str| UNSEEN.contains(&key(name, Shell::Posix).as_str());
        const DECLARES: [&str; 5] = ["export", "declare", "typeset", "local", "readonly"];
        let hooks = self.variables.reassigned.iter().any(|name| {
            name.ends_with("_functions")
                || name == "prompt_command"
                || name == "functions"
                || name.starts_with("ps")
                || matches!(name.as_str(), "prompt" | "rprompt" | "sprompt")
                || name.starts_with("rps")
        });
        if self.bodies.ever_later || hooks || self.renames_builtins() {
            return None;
        }
        let flag = |arg: &Arg, letter: char| {
            arg.known()
                .is_none_or(|text| text.starts_with(['-', '+']) && text.contains(letter))
        };
        let defined: HashSet<&str> = self
            .definitions
            .functions
            .iter()
            .map(String::as_str)
            .collect();
        let mut end = 0;
        for (at, unit) in self.output.units.iter().enumerate() {
            if unit.shell != Shell::Posix {
                return None;
            }
            let Some(program) = unit.program.known() else {
                end = at + 1;
                continue;
            };
            let key = unit.key().unwrap_or_default();
            let exports = (DECLARES.contains(&key.as_str())
                && unit.args.iter().any(|arg| flag(arg, 'f')))
                || (key == "set"
                    && unit
                        .args
                        .iter()
                        .any(|arg| flag(arg, 'a') || arg.known() == Some("allexport")));
            let options = key == "functions"
                && unit
                    .args
                    .iter()
                    .any(|arg| arg.known().is_none_or(|text| text.starts_with(['-', '+'])));
            if exports || options || unseen(program) || unit.wrappers.iter().any(|w| unseen(w)) {
                return None;
            }
            let names_one = unit.args.iter().any(|arg| {
                arg.known().is_none_or(|text| {
                    text.split(|c: char| c.is_whitespace() || "\"';:|&(){}<>=`$,".contains(c))
                        .any(|word| defined.contains(word))
                })
            });
            if self.defines_function(program) || RUNS.contains(&key.as_str()) || names_one {
                end = at + 1;
            }
        }
        Some(end)
    }

    /// Note where the line ends, once the line itself is read and before
    /// the walk puts it back where it began: every folder it may be in then
    /// (see [`Locations::at_end`]).
    pub(crate) fn note_end(&mut self) {
        self.locations.at_end = std::iter::once(&self.locations.dir)
            .chain(&self.locations.elsewhere)
            .chain(&self.locations.stayed)
            .cloned()
            .collect();
    }

    /// Note that the action which began at `began` has been read. It runs
    /// after the rest of the line, or between its commands, in this shell: if
    /// the line moves with a `cd` after it, where its relative paths land is
    /// not known, which [`Split::settle_later`] says once the line is read.
    /// A `cd` in the action itself may run before any of the line, so the
    /// rest of the line is read from somewhere unknown.
    pub(crate) fn end_later(&mut self, began: Began, inherited: bool) {
        self.bodies.ever_later = true;
        if self.cds.all != began.moved {
            self.locations.dir = Some(Rc::new(Arg::Unknown(
                "where the action moves to".to_string(),
            )));
            self.locations.dir_holds_code = true;
        }
        // A location stack the action saves on or takes from is changed
        // whenever it runs.
        if self.powershell.stack_steps != began.location_steps {
            self.powershell.stacks.lost = true;
        }
        self.bodies.later.push(Later {
            units: began.units..self.output.units.len(),
            writes: began.writes..self.output.writes.len(),
            reads: began.reads..self.output.reads.len(),
            moves: self.cds.in_shell,
            moved: self.cds.all,
            inherited,
            own: self.ruby_values_since(began.variables),
            after: self.program_env.argument_variables.len(),
        });
    }

    /// After the whole line is read: an action that runs later is read from
    /// where the line ends up, so when a `cd` came after it, its relative
    /// paths are known only when it runs.
    pub(crate) fn settle_later(&mut self) {
        // The values of the variables Ruby loads code through that the line
        // gives after an action are in its environment when it runs, those a
        // `DEBUG`, `ERR` or `RETURN` trap gives are in the environment of
        // each command after it, and those of a loop body are in each
        // command of it: each as a range of units with its values.
        let mut grants: Vec<(Range<usize>, Vec<RubyValue>)> = Vec::new();
        for later in std::mem::take(&mut self.bodies.later) {
            let after = self.ruby_values_since(later.after);
            if !after.is_empty() {
                grants.push((later.units.clone(), after));
            }
            if later.inherited && !later.own.is_empty() {
                grants.push((later.units.end..self.output.units.len(), later.own.clone()));
            }
            if later.moved_since(self.cds.in_shell, self.cds.all) {
                self.move_later(&later);
            }
        }
        grants.extend(std::mem::take(&mut self.bodies.loop_values));
        self.give_granted(&grants);
    }

    /// An action read from text with its expansions replaced by a
    /// placeholder shows `source`, as written, wherever the placeholder
    /// would be the name of what a finding is about.
    pub(crate) fn show_source(&mut self, began: Began, source: &str) {
        let shown = |arg: &mut Arg| {
            if arg.text().contains(crate::posix::OPAQUE) {
                *arg = Arg::Unknown(source.to_string());
            }
        };
        for unit in self.output.units.get_mut(began.units..).unwrap_or_default() {
            shown(&mut unit.program);
            unit.args.iter_mut().for_each(shown);
        }
        for write in self
            .output
            .writes
            .get_mut(began.writes..)
            .unwrap_or_default()
        {
            shown(&mut write.target);
        }
        for read in self.output.reads.get_mut(began.reads..).unwrap_or_default() {
            shown(&mut read.target);
        }
    }

    /// Read everything added since `began` from somewhere only known when it
    /// runs.
    pub(crate) fn unplace(&mut self, began: Began) {
        self.move_later(&Later {
            units: began.units..self.output.units.len(),
            writes: began.writes..self.output.writes.len(),
            reads: began.reads..self.output.reads.len(),
            moves: self.cds.in_shell,
            moved: self.cds.all,
            inherited: false,
            own: Vec::new(),
            after: self.program_env.argument_variables.len(),
        });
    }
}
