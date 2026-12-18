// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! One command of the walk: its program and arguments, the readings, writes
//! and values it adds, and the nodes that stand for a command.

use std::rc::Rc;

use tree_sitter::Node;

use super::arguments::{Arguments, LostWords, ZshReading};
use super::assignments::bare_word;
use super::cuts::{cut_before, cut_chain, names_by_pattern};
use super::exports::Assigned;
use super::lists::{dashes_before_heredoc, plain};
use super::scope::CommandScope;
use super::words::{quoted_time, spelled_arguments};
use super::{msys_drive, msys_switch, Walker};
use crate::dotglob;
use crate::extended::{self, Reading};
use crate::launch;
use crate::posix::kinds;
use crate::source_text;
use crate::startup::{self, Startup};
use crate::unit::{self, Arg, Stage, Unit};
use crate::{Problem, Shell};

/// How many words of a command, from its program on, a prefix assignment
/// looks at to tell whether it is in front of a call to a function the line
/// defines.
const PREFIXED_WORDS: usize = 32;

/// The program of a command as the walk reads it.
struct Called<'t> {
    /// The node that names it.
    name: Node<'t>,
    /// The program.
    program: Arg,
}

/// What a command is made of once its words are read.
struct CommandParts {
    program: Arg,
    /// Whether the name of the program reads as a time written with quotes.
    plain_time: bool,
    stage: Option<Stage>,
    arguments: Arguments,
    lost: LostWords,
    /// The text a here-document or here-string feeds the program.
    stdin: Option<Arg>,
    /// The files the assignments in front of it make a shell read at start.
    startup: Rc<Vec<Startup>>,
}

/// The slashes a Windows program is handed by Git Bash and MSYS2.
///
/// A word that is `//` and a name goes to a Windows program with one `/`
/// off (`cmd //c` is `cmd /c`), read as the switch it is for every program,
/// in the words a brace list makes as in the line as written. A word
/// written with one `/` is kept, for a Windows program to be read both as
/// the option it is to Cygwin and as the path Git Bash hands it (see
/// [`crate::gitbash`]).
struct MsysWords {
    on_windows: bool,
    slashed: Vec<String>,
}

impl MsysWords {
    fn fix(&mut self, args: &mut [Arg]) {
        for arg in args.iter() {
            if let Some(text) = arg.known().filter(|text| crate::gitbash::slashed(text)) {
                self.slashed.push(text.to_string());
            }
        }
        if self.on_windows {
            for arg in args {
                if let Some(switch) = arg.known().and_then(msys_switch) {
                    *arg = Arg::Known(switch);
                } else if let Some(path) = arg.known().and_then(msys_drive) {
                    *arg = Arg::Known(path);
                }
            }
        }
    }
}

/// The nodes of `command` that are its arguments.
fn argument_nodes(command: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = command.walk();
    command
        .children_by_field_name("argument", &mut cursor)
        .collect()
}

/// The assignments in front of `command`.
fn variable_assignments(command: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = command.walk();
    command
        .children(&mut cursor)
        .filter(|child| child.kind() == kinds::VARIABLE_ASSIGNMENT)
        .collect()
}

/// Whether `program` with `args` sets `GLOBIGNORE` by a command whose value
/// the line does not show or reads as an assignment: `read GLOBIGNORE`,
/// `printf -v GLOBIGNORE`, `printf -vGLOBIGNORE`, `let GLOBIGNORE=1`.
fn sets_globignore(program: &Arg, args: &[Arg]) -> bool {
    let names = |at: usize| args.get(at).and_then(Arg::known) == Some(dotglob::GLOBIGNORE);
    match program.known() {
        Some("read" | "mapfile" | "readarray") => (0..args.len()).any(names),
        Some("printf") => {
            args.iter().any(|arg| {
                arg.known().and_then(|word| word.strip_prefix("-v")) == Some(dotglob::GLOBIGNORE)
            }) || args
                .iter()
                .enumerate()
                .any(|(at, arg)| arg.known() == Some("-v") && names(at + 1))
        }
        Some("let") => args
            .iter()
            .any(|arg| dotglob::assigns_hiding(arg) || dotglob::arithmetic_hides(arg)),
        _ => false,
    }
}

impl Walker<'_> {
    /// Read the command at `node` into the units it runs and add them.
    pub(super) fn command(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        // The words its brace lists are spelled out into are counted for it
        // alone: an earlier command cannot use up what it may spell.
        self.split.work.spelled_words = 0;
        // `rm -rf ${GLOBIGNORE:=x}*git`: set while the words are expanded,
        // before the wildcard is.
        if self.holds_ignore_assignment(node) {
            self.split.hide();
        }
        let assignments = variable_assignments(node);
        let mut nodes = argument_nodes(node);
        let called = self.called_program(node, name, &mut nodes);
        self.drop_redirect_words(node, &mut nodes);
        if self.ends_group(called.name, &nodes) {
            return;
        }
        let mut arguments = self.read_arguments(nodes);
        let lost = self.add_lost_words(node, &called.program, &mut arguments);
        let stdin = self.heredoc_input(node, &mut arguments.args);
        self.note_environment_writes(&called.program, &arguments.args);
        // In front of a special builtin the assignment outlives it: it stays
        // set, and exported, for the rest of the line (POSIX mode, and an
        // `EXIT` or `RETURN` trap that runs with it still set). It is read
        // as the line-level statement it then is.
        let outlives = called
            .program
            .known()
            .is_some_and(|name| startup::SPECIAL.contains(&name));
        let startup = self.startup_files(&assignments, outlives);
        let program = called.program.known();
        self.declared(program, &arguments.args);
        self.set_by_builtin(program, &arguments.args);
        self.foreign_export(program, &arguments.args);
        // `GLOBIGNORE=x bash -c '…'`: the shell it starts has the option.
        let prefixed = assignments
            .iter()
            .any(|assignment| self.sets_hiding(*assignment));
        // In front of a call to a function the line defines, it is set while
        // the body runs.
        if prefixed && program.is_some_and(|name| self.split.defines_function(name)) {
            self.split.hide_functions();
        }
        let mut scope = CommandScope::open(self.split, prefixed, assignments.len());
        self.enter_assignments(&assignments, &called.program, &arguments.args);
        scope.enter_words(self.split, arguments.qualified);
        let plain_time = quoted_time(&called.program, unit::text(&called.name, self.source));
        self.add_command(CommandParts {
            program: called.program,
            plain_time,
            stage,
            arguments,
            lost,
            stdin,
            startup,
        });
        scope.close(self.split);
        if outlives {
            self.add_outliving_values(&assignments);
        }
    }

    /// The program of the command at `node` and where its name is, when
    /// `name` is its first word. `nodes` are its arguments, from which the
    /// words the grammar cut at a `$` are taken off.
    fn called_program<'t>(
        &mut self,
        node: Node<'_>,
        name: Node<'t>,
        nodes: &mut Vec<Node<'t>>,
    ) -> Called<'t> {
        // A word the grammar cut at a `$` is read whole: the nodes after the
        // name that are its rest are no arguments. When the name is itself the
        // rest of a prefix assignment's value or of a redirect's file, the
        // program is the first argument after it.
        let mut name = name;
        let mut named_nothing = false;
        nodes.drain(..cut_chain(name, self.source).joined.min(nodes.len()));
        if cut_before(node, name, self.source) {
            self.skip_assignments_after_cut(nodes);
            if nodes.is_empty() {
                named_nothing = true;
            } else {
                name = nodes.remove(0);
                let joined = cut_chain(name, self.source).joined;
                nodes.drain(..joined.min(nodes.len()));
            }
        }
        // `./* -rf /`: the shell expands an unquoted wildcard in the
        // program's name, and the first name it matches is the program.
        let program = if named_nothing {
            // The words the grammar took for more files of a redirect after
            // the cut word are the program and its arguments (see [`Lost`]).
            self.lost_program(node).unwrap_or_else(|| {
                // A prefix assignment or a redirect and no command after it.
                Arg::Known(":".to_string())
            })
        } else if names_by_pattern(name, self.source) {
            Arg::Unknown(unit::text(&name, self.source).to_string())
        } else {
            self.arg(name)
        };
        Called { name, program }
    }

    /// Take off `nodes` the words after a word the grammar cut that are
    /// assignments too, which are not read as such: the line is unknown.
    fn skip_assignments_after_cut(&mut self, nodes: &mut Vec<Node<'_>>) {
        let mut skipped = 0;
        while let Some(first) = nodes.get(skipped).copied().filter(|first| {
            launch::is_assignment(unit::text(first, self.source))
                && first.kind() != kinds::COMMAND_NAME
        }) {
            self.split.problem(Problem::Unknown);
            let joined = cut_chain(first, self.source).joined;
            skipped = (skipped + 1 + joined).min(nodes.len());
        }
        nodes.drain(..skipped);
    }

    /// Take off `nodes` the words that are redirects, not arguments, and
    /// note the downloads among what is left.
    fn drop_redirect_words(&mut self, node: Node<'_>, nodes: &mut Vec<Node<'_>>) {
        // The grammar reads the `0` of `cmd 0< f` as an argument and the `<`
        // as a redirect of its own: the `0` is the redirect's descriptor.
        if nodes
            .last()
            .is_some_and(|last| self.descriptor_of_redirect(node, *last))
        {
            nodes.pop();
        }
        self.drop_descriptors(node, nodes);
        // `bash <(curl -s https://x)`: a process substitution whose commands
        // download, run as a script, is a download.
        for arg in nodes.iter() {
            if arg.kind() == kinds::PROCESS_SUBSTITUTION && self.downloads(*arg) {
                self.split
                    .output
                    .downloads
                    .insert(unit::text(arg, self.source).to_string());
            }
        }
    }

    /// Whether the command named `name` with `nodes` for arguments is the
    /// end of a group, which runs nothing: the `}` that closes a group a
    /// `coproc` opened, or the `done` that closes the list of a `repeat N
    /// do`.
    fn ends_group(&mut self, name: Node<'_>, nodes: &[Node<'_>]) -> bool {
        if self.split.zsh_repeat.open_groups > 0
            && nodes.is_empty()
            && bare_word(name, self.source, "}")
        {
            self.split.zsh_repeat.open_groups -= 1;
            return true;
        }
        if self.split.zsh_repeat.open_dos > 0
            && nodes.is_empty()
            && bare_word(name, self.source, "done")
        {
            self.split.close_do();
            return true;
        }
        false
    }

    /// Add the arguments the grammar leaves out of the tree before a
    /// here-document to `args`, and return the text the here-document or
    /// here-string of the command at `node` feeds.
    fn heredoc_input(&self, node: Node<'_>, args: &mut Vec<Arg>) -> Option<Arg> {
        // The grammar leaves a `-` that is the last word before a
        // here-document out of the tree (`cat a - <<EOF` has the argument
        // `a` only): it is an argument all the same.
        let lost = dashes_before_heredoc(source_text::slice(self.source, node.end_byte()..));
        args.extend(std::iter::repeat_n(Arg::Known("-".to_string()), lost));
        // A here-document or here-string is the program's input. tree-sitter
        // drops a lone `-` before the redirect (`python3 - <<'PY'`), which
        // names that input, so it is put back when the lines above did not.
        let (input, from) = self.input(node)?;
        let gap = source_text::slice(self.source, node.start_byte()..from);
        if lost == 0
            && gap.split_whitespace().any(|word| word == "-")
            && !args.iter().any(|arg| arg.known() == Some("-"))
        {
            args.push(Arg::Known("-".to_string()));
        }
        Some(input)
    }

    /// Note what `program` with `args` writes to the environment of the
    /// shells the line starts later.
    fn note_environment_writes(&mut self, program: &Arg, args: &[Arg]) {
        if sets_globignore(program, args) {
            self.split.hide();
        }
        if program
            .known()
            .is_some_and(|name| startup::read_into(name, args))
        {
            self.split.problem(Problem::Unknown);
        }
    }

    /// The files `BASH_ENV=f bash -c '…'` and the like make the shell the
    /// command starts run first. Where the command is a special builtin
    /// (`outlives`), the assignment stays set, so they are the line's.
    fn startup_files(&mut self, assignments: &[Node<'_>], outlives: bool) -> Rc<Vec<Startup>> {
        let mut files = Rc::default();
        for assignment in assignments {
            if let Some(file) = self.startup(*assignment) {
                if outlives {
                    self.split.add_startup(file);
                } else if !startup::push(&mut files, file) {
                    self.split.startup_overflow();
                }
            }
        }
        files
    }

    /// Note what the `assignments` in front of `program`, a command with
    /// `args`, set for the command.
    fn enter_assignments(&mut self, assignments: &[Node<'_>], program: &Arg, args: &[Arg]) {
        if assignments.is_empty() {
            return;
        }
        // `NODE_OPTIONS=… node -e …`: node reads the value as its options.
        // The same for `PYTHONPATH=… python3 -c …` and `ZIPOPT=… zip`.
        //
        // In front of a call to a function the line defines (now or further
        // on), a variable is set while its body runs, which may hold inline
        // code: a variable the line sets, whatever its name.
        let words: Vec<&str> = program
            .known()
            .into_iter()
            .chain(args.iter().filter_map(Arg::known))
            .take(PREFIXED_WORDS)
            .collect();
        self.split.note_prefixed(&words);
        // In front of git itself, a value written `$PWD` is expanded by the
        // shell that starts it; a function of the name may be run instead.
        let before_git = program.known().is_some_and(|name| {
            (name == "git" || name.starts_with("git-")) && !self.split.defines_function(name)
        });
        let assigned = if before_git {
            Assigned::InFrontOfGit
        } else {
            Assigned::InFront
        };
        for assignment in assignments {
            self.node_options(*assignment, assigned);
        }
    }

    /// In front of a special builtin the assignment outlives the command in
    /// a POSIX shell, as one more value the variable may hold.
    fn add_outliving_values(&mut self, assignments: &[Node<'_>]) {
        self.with_failing(1, |walker| {
            for assignment in assignments {
                walker.node_options(*assignment, Assigned::Alone);
            }
        });
    }

    /// Add the unit `parts` make, with the readings of it that zsh and the
    /// brace lists give.
    fn add_command(&mut self, parts: CommandParts) {
        let CommandParts {
            program,
            plain_time,
            stage,
            arguments,
            lost,
            stdin,
            startup,
        } = parts;
        let Arguments {
            mut args,
            readings,
            alts,
            lookalikes,
            ..
        } = arguments;
        let mut msys = MsysWords {
            on_windows: self.split.on_windows(),
            slashed: Vec::new(),
        };
        msys.fix(&mut args);
        // The command read with the words the shell makes of its brace lists
        // in place of them, kept apart from the command as written.
        let mut looks = vec![false; args.len()];
        for at in &lookalikes {
            if let Some(look) = looks.get_mut(*at) {
                *look = true;
            }
        }
        let spelled_args = (!alts.is_empty() || lost.alts.iter().any(Option::is_some))
            .then(|| spelled_arguments(&args, &looks, lost.before, &alts, &lost.alts))
            .map(|mut spelled| {
                msys.fix(&mut spelled.args);
                spelled
            });
        self.split.platform.slashed.extend(msys.slashed);
        let mut unit = Unit::new(Shell::Posix, program, args, stage);
        unit.lookalikes = looks;
        unit.form.plain_time = plain_time;
        unit.stdin = stdin;
        unit.startup = startup;
        let spelled = spelled_args
            .filter(|spelled| spelled.args != unit.args)
            .map(|spelled| {
                let mut other = unit.clone();
                other.args = spelled.args;
                other.lookalikes = spelled.looks;
                other
            });
        let valued = self.split.valued_units(&unit);
        // Kept out of `add_readings` when there are none: its frame is not
        // added to the deepest walk of a nested line.
        if readings.is_empty() {
            self.add_written(unit);
            self.add_spelled(spelled);
        } else {
            self.add_readings(unit, readings, spelled);
        }
        for copy in valued {
            self.add_valued(copy);
        }
    }

    /// Add `unit`, and, when zsh reads some of its words another way with
    /// `extendedglob` on (`readings`), the unit with those words as a second
    /// reading, and a third when a word reads as two patterns: a line run by
    /// bash, where `setopt` fails, reads them as written, so each is judged. A `cd` is not read twice, since the
    /// second would start where the first went: its words are only known
    /// when it runs.
    fn add_readings(&mut self, mut unit: Unit, readings: Vec<ZshReading>, spelled: Option<Unit>) {
        let moves = std::iter::once(&unit.program)
            .chain(&unit.args)
            .filter_map(Arg::known)
            .any(|word| {
                matches!(
                    unit::key(word, Shell::Posix).as_str(),
                    "cd" | "chdir" | "pushd" | "popd"
                )
            });
        if moves {
            for reading in readings {
                if let Some(arg) = unit.args.get_mut(reading.at) {
                    *arg = Arg::Unknown(arg.text().to_string());
                }
            }
            self.add_written(unit);
            self.add_spelled(spelled);
            return;
        }
        // One unit with the first reading of each word, and one more with the
        // second where a word has two (`x#.git`).
        let mut others = vec![unit.clone()];
        for reading in readings {
            let at = reading.at;
            for (one, arg) in reading.words.into_iter().enumerate() {
                if one == others.len() {
                    others.push(others[0].clone());
                }
                if let Some(slot) = others.get_mut(one).and_then(|other| other.args.get_mut(at)) {
                    *slot = arg;
                }
            }
        }
        self.with_spelled(false, |walker| {
            launch::add_either(walker.split, unit, others, walker.depth);
        });
        self.add_spelled(spelled);
    }

    /// Add `unit`, a command as the line writes it: not a reading of the
    /// words a brace list makes, whatever it is added inside.
    fn add_written(&mut self, unit: Unit) {
        self.with_spelled(false, |walker| {
            launch::add(walker.split, unit, walker.depth);
        });
    }

    /// Add `unit`, a command read with the values of its variables (see
    /// [`Split::valued_units`]): read as a reading with the words of its brace
    /// lists is, and what it would change twice is left out.
    fn add_valued(&mut self, unit: Unit) {
        let valued = std::mem::replace(&mut self.split.readings.valued, true);
        self.with_spelled(true, |walker| {
            launch::add(walker.split, unit, walker.depth);
        });
        self.split.readings.valued = valued;
    }

    /// Add `unit`, a command read with the words its brace lists make, if
    /// there is one: a program that changes how the shell reads the rest of
    /// the line is not read so (see [`launch::keeps_its_words`]).
    fn add_spelled(&mut self, unit: Option<Unit>) {
        let Some(unit) = unit else {
            return;
        };
        self.with_spelled(true, |walker| {
            launch::add(walker.split, unit, walker.depth);
        });
    }

    /// What the word at `node` reads as when zsh reads it with
    /// `extendedglob` on and that differs from the word as written (see
    /// [`extended::reading`]): a plain pattern, two that take its names
    /// between them, or a place only known when it runs. `None` while the
    /// option is off, and for a word with nothing the option changes.
    pub(super) fn zsh_reading(&self, node: Node<'_>) -> Option<Vec<Arg>> {
        if !self.split.extended_glob() {
            return None;
        }
        let mut chars = Vec::new();
        let mut unknown_value = false;
        self.word_chars(node, &mut chars, &mut unknown_value)?;
        let reading = extended::reading(&chars)?;
        let unknown = || vec![Arg::Unknown(unit::text(&node, self.source).to_string())];
        if unknown_value {
            return Some(unknown());
        }
        let known = |text: &String| !(text.starts_with('~') && self.split.reassigned("HOME"));
        Some(match reading {
            Reading::Pattern(text) if known(&text) => vec![Arg::Known(text)],
            Reading::Either(hidden, rest) if known(&hidden) && known(&rest) => {
                vec![Arg::Known(hidden), Arg::Known(rest)]
            }
            _ => unknown(),
        })
    }

    /// A command and what it holds. What its substitutions run is handed to
    /// it, and a redirect in front of it (`< f cat`) feeds it. The shell
    /// expands its words and redirects before it runs: when it moves the line
    /// (`cd "$(cat ../x)"`), what they run starts where it does.
    pub(super) fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A redirect before the name (`< f export X=y`) may fail, and then
        // the shell does not run the command (see [`Self::redirects_may_fail`]).
        let fails = self.redirects_may_fail(node);
        self.with_failing(usize::from(fails), |walker| {
            walker.command_read(node, stage, level);
        });
    }

    /// [`Self::command_node`]'s reading of the command.
    fn command_read(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.output.units.len();
        let repeats = self.split.repeats_open();
        self.command(node, stage);
        // `repeat 3` alone: the statement after it is its body. A `do` the
        // walk read as the list of one runs what comes after it only here.
        let alone = std::mem::take(&mut self.split.zsh_repeat.bare_count);
        self.split.zsh_repeat.do_next = false;
        let own = first..self.split.output.units.len();
        self.with_start(&own, plain(node), |walker| {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == kinds::VARIABLE_ASSIGNMENT {
                    walker.children(child, None, level + 1);
                } else if child.kind() == kinds::FILE_REDIRECT {
                    walker.walk_redirect(child, None, level, own.clone());
                } else {
                    walker.walk(child, None, level + 1);
                }
            }
        });
        self.last_command = own;
        self.split.end_repeats(repeats, self.chain);
        self.awaiting |= alone;
    }

    /// `export -p` and `declare -x` print the environment: they are programs
    /// the line runs like any other.
    pub(super) fn declaration(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return;
        };
        let mut cursor = node.walk();
        let args = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                kinds::VARIABLE_ASSIGNMENT => {
                    Arg::Unknown(unit::text(&child, self.source).to_string())
                }
                _ => self.arg(child),
            })
            .collect();
        let program = Arg::Known(unit::text(&keyword, self.source).to_string());
        self.split
            .push(Unit::new(Shell::Posix, program, args, stage));
    }

    /// `$(<file)` prints the file, as `cat file` does.
    #[inline(never)]
    pub(super) fn substituted(&mut self, node: Node<'_>) {
        if node.kind() != kinds::COMMAND_SUBSTITUTION {
            return;
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some((target, true)) = self.file_redirect(child) {
                let cat = Arg::Known("cat".to_string());
                let unit = Unit::new(Shell::Posix, cat, vec![target], None);
                self.split.push(unit);
            }
        }
    }

    /// Whether `substitution`, a process substitution, runs a program that
    /// downloads (`<(curl -s https://x)`, also as a stage of a pipeline or
    /// in a list: `<(curl -s https://x | gunzip)`). Only its own commands
    /// are read, a few levels down, so each node is read a bounded number of
    /// times however the line nests.
    pub(super) fn downloads(&self, substitution: Node<'_>) -> bool {
        let mut pending = vec![(substitution, 0)];
        while let Some((node, level)) = pending.pop() {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    kinds::COMMAND => {
                        let downloader = child
                            .child_by_field_name("name")
                            .and_then(|name| self.arg(name).known().map(str::to_string))
                            .is_some_and(|name| {
                                crate::program::DOWNLOADERS
                                    .contains(&unit::key(&name, Shell::Posix).as_str())
                            });
                        if downloader {
                            return true;
                        }
                    }
                    kinds::PIPELINE | kinds::LIST | kinds::REDIRECTED_STATEMENT if level < 4 => {
                        pending.push((child, level + 1));
                    }
                    _ => {}
                }
            }
        }
        false
    }
}
