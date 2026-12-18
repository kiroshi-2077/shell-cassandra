// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Adding a unit that a wrapper or a script launches: the wrapper comes off and
//! the program it runs is added in its place, or the script it runs is split
//! in its own grammar.

use super::{
    add_aliased, add_plain, add_script, applet, both_readings, command_after, coproc_groups,
    coproc_opens_only, enter_shell, fed, find_exec, fish_codes, fish_files, fish_launch, inner,
    is_assignment_word, is_ruby, keeps_its_words, launch, loads_foreign, named,
    note_stepped_assignments, opens_group, repeat_opens_only, runs_variable, sets_environment,
    start, starts_command, tools, wrappers, zip_options, Hands, Launch, Launched, Launching,
    Operands, ShellFamily, MAX_FISH_CODES, MAX_FORKS, MULTI_CALL,
};
use crate::unit::{Arg, Reads, RepeatBody, Split, Unit};
use crate::zipopt::Names;
use crate::{dotglob, inline, startup, unit, Problem, Shell};

/// Builtins that start no program.
const STARTS_NOTHING: [&str; 21] = [
    "echo", "printf", "true", "false", ":", "cd", "export", "unset", "set", "pwd", "test", "[",
    "read", "declare", "typeset", "local", "readonly", "shift", "exit", "return", "wait",
];

/// [`add_unit`], where at most `wrappers` more may come off and the first
/// launch is `given` when there is one (one reading of a line that
/// [`Launch::Either`] reads two ways). Both readings share the wrappers
/// left, so a line past them is too wrapped however it forks.
pub(super) fn add_launched(
    split: &mut Split,
    mut unit: Unit,
    depth: usize,
    wrappers: usize,
    mut given: Option<Launch>,
) {
    unit.depth = depth;
    for used in 0..wrappers {
        let left = wrappers - used;
        let Some((read, key, launched)) = read_program(split, unit, depth, left, &mut given) else {
            return;
        };
        unit = read;
        let elsewhere = matches!(launched, Launch::Elsewhere(..));
        // A sourced file may `cd` anywhere: its content is not read here.
        let sourced = sources_unread_file(&unit, &key);
        match launched {
            // The wrapper starts what it runs in a folder of its own, and
            // takes no more of the wrappers left for that.
            Launch::In(folder, shell, inner) => {
                split.start_in(&folder, shell.unwrap_or(unit.shell));
                add_launched(split, unit, depth, left, Some(*inner));
                return;
            }
            Launch::Unsure(_, inner) => {
                split.problem(Problem::Unknown);
                add_launched(split, unit, depth, left, Some(*inner));
                return;
            }
            Launch::Plain(inner) => {
                add_plain(split, unit, depth, (wrappers, used), *inner);
                return;
            }
            Launch::Either(first, second) => {
                add_either_readings(split, unit, depth, left, (*first, *second));
                return;
            }
            Launch::Itself => {
                add_itself(split, unit, &key, depth);
                if sourced {
                    source_moves_cwd(split);
                }
                return;
            }
            Launch::Runs(start) => unit = runs_after(split, unit, key, start, depth),
            Launch::Input { start, replace } => {
                unit = runs_from_input(split, unit, key, start, replace);
            }
            Launch::Replace(replacement) => {
                // A package runner starts the replacement in its own environment.
                split.program_env.own_environments += 1;
                unit = *replacement;
            }
            Launch::Script(shell, script) | Launch::Elsewhere(shell, script) => {
                add_script(
                    split,
                    unit,
                    Launching {
                        key: &key,
                        shell,
                        elsewhere,
                        depth,
                    },
                    script,
                );
                if sourced {
                    source_moves_cwd(split);
                }
                return;
            }
            Launch::Commands {
                shell,
                commands,
                moves,
            } => {
                add_commands(split, unit, &key, (shell, commands, moves), depth);
                return;
            }
            Launch::Inline(language, code) => {
                add_inline(split, unit, &key, language, &code, depth);
                return;
            }
            Launch::Encoded => {
                add_problem(split, unit, Problem::Unknown);
                return;
            }
            Launch::Downloaded => {
                add_problem(split, unit, Problem::Opaque);
                return;
            }
            Launch::Unread(script) => {
                unread_script(split, &script);
                split.push(unit);
                return;
            }
            Launch::Reads(reads) => {
                add_reading(split, unit, &key, reads, depth);
                if sourced {
                    source_moves_cwd(split);
                }
                return;
            }
            Launch::Opaque(_) => {
                add_problem(split, unit, Problem::Opaque);
                return;
            }
        }
    }
    add_problem(split, unit, Problem::Opaque);
}

/// What the program of `unit` runs, when `unit` is read one more time:
/// `unit` with the key of its program, and what that program launches. The
/// notes the program calls for are made on the way. `None` when the unit is
/// added here, as it is, or is not read at all.
fn read_program(
    split: &mut Split,
    mut unit: Unit,
    depth: usize,
    left: usize,
    given: &mut Option<Launch>,
) -> Option<(Unit, String, Launch)> {
    // What the unit does besides what it runs is noted once, when it is first
    // read: not again for each way it reads.
    let first_reading = given.is_none();
    if first_reading && expand_alias(split, &mut unit, depth, left) {
        return None;
    }
    // `env GLOBIGNORE=x bash -c '…'` hands the option to what it runs.
    if unit.args.iter().any(dotglob::assigns_hiding) {
        split.scope_hidden(true);
    }
    let (mut unit, key) = named_program(split, unit)?;
    // `ruby -C DIR x.rb` runs the script in another folder.
    if first_reading && is_ruby(&key) && super::options(&key, &unit.args).moves {
        split.starts_elsewhere();
    }
    if skips_spelled_reading(split, &unit, &key) {
        return None;
    }
    settle_program(split, &mut unit, &key);
    let input = fed(&unit) || split.depth.inherits_input > 0;
    if first_reading {
        note_beside_the_program(split, &unit, &key, depth);
    }
    // `repeat 3; do rm -rf build; done`: the `do` the walk read as the list
    // of the `repeat` before it runs the command after it.
    if key == "do" && unit.shell == Shell::Posix && std::mem::take(&mut split.zsh_repeat.do_next) {
        *given = Some(command_after(
            Operands::of(&unit, split.reading_shell.family == Some(ShellFamily::Fish)),
            0,
            true,
        ));
    }
    if first_reading && gives_fish_too_many_commands(split, &unit, &key) {
        split.push(unit);
        return None;
    }
    let launched = next_launch(split, &unit, &key, input, given.take());
    note_launched(split, &unit, &key);
    if reads_unread_variable(split, &unit, &key, &launched) {
        split.push(unit);
        return None;
    }
    Some((unit, key, launched))
}

/// A sourced file may `cd` anywhere: after its unit (and any script it
/// reads) is added, the line is no longer in a folder it knows.
fn source_moves_cwd(split: &mut Split) {
    split.problem(Problem::Unknown);
    split.move_unknown("the file a source reads");
}

/// Whether `unit` is a POSIX `source`/`.` of a file whose contents are not
/// read here. A pipeline stage runs in a subshell and does not move the line.
fn sources_unread_file(unit: &Unit, key: &str) -> bool {
    unit.shell == Shell::Posix
        && matches!(key, "source" | ".")
        && unit.stage.is_none()
        && !unit.args.is_empty()
}

/// Add `unit` with a finding about its program, which cannot be read as it
/// is: nothing more of it is added.
/// Add `unit` with a coverage-affecting problem.
fn add_problem(split: &mut Split, unit: Unit, problem: Problem) {
    split.problem(problem);
    split.push(unit);
}

/// Read `unit`, the use of an alias the line defines, as what the alias runs
/// (`alias g=git; g clean -fdx` runs `git clean -fdx`), and say whether that
/// added the unit: it did when the alias has more than one reading.
fn expand_alias(split: &mut Split, unit: &mut Unit, depth: usize, left: usize) -> bool {
    !unit.read_as.aliased
        && unit.shell == Shell::Posix
        && !unit.args.is_empty()
        && unit
            .program
            .known()
            .is_some_and(|name| split.is_alias(name))
        && add_aliased(split, unit, depth, left)
}

/// The key of the program of `unit` (see [`Unit::key`]), when it is one the
/// guard can read: a program a brace list names, or only known when it runs,
/// is added as it is, and `None` comes back.
fn named_program(split: &mut Split, mut unit: Unit) -> Option<(Unit, String)> {
    if unit.shell == Shell::Posix {
        if let Some(program) = unit.program.known() {
            // `command {rm,-rf,~}`: the shell spells the list out into
            // words, and the first is the program.
            if crate::path::brace_expansion(program) {
                add_problem(split, unit, Problem::Opaque);
                return None;
            }
            // `env ./* -rf /`: the first name a wildcard matches is the
            // program. Where nothing wraps the program, the line's own
            // grammar has said whether its wildcard is quoted.
            if !unit.wrappers.is_empty() && unit::pattern(program) {
                unit.program = Arg::Unknown(program.to_string());
            }
        }
    }
    let Some(key) = unit.key() else {
        add_problem(split, unit, Problem::Unknown);
        return None;
    };
    Some((unit, key))
}

/// Whether `unit` is a reading to leave out: a reading with the words a
/// brace list makes, for a command whose own change to the line they would
/// make again or undo (an option it sets, a variable, a folder, a name it
/// defines). It is read as written, and a list in it is unknown.
fn skips_spelled_reading(split: &mut Split, unit: &Unit, key: &str) -> bool {
    // A move to a folder a variable holds is read with each value, as one
    // the line may make.
    let moves = matches!(key, "cd" | "chdir" | "pushd");
    if !(split.readings.spelled && keeps_its_words(key, unit) && !(split.readings.valued && moves))
    {
        return false;
    }
    // The reading with the values of variables is no list the guard fails
    // to spell out: it only is not made twice.
    if !split.readings.valued {
        split.unspelled(Some(unit.program.text()));
    }
    true
}

/// Settle what the line says about the program `key` of `unit`: the options
/// of `zip` its environment gives, the variables a runner reads, the long
/// options by their whole names, and whether `time` is the program.
fn settle_program(split: &mut Split, unit: &mut Unit, key: &str) {
    // `ZIPOPT=-m zip …`: zip reads its options from there first, on Windows
    // too (`$env:ZIPOPT`, `set ZIPOPT=`).
    if key == "zip" && !split.program_env.zip_env.is_empty() {
        zip_options(split, unit);
    }
    // What the line sets for the program where it runs, which a runner reads
    // (`npm_config_call='…' npx`).
    unit.argument_variables = split.program_env.argument_variables.clone();
    // The long options of the GNU programs the guard reads the options of
    // are read by their whole names (`cp --target=DIR`).
    if let Some(args) = crate::longs::whole(key, &unit.args) {
        unit.args = args;
    }
    // `time` is the shell's word only where it is written bare and the shell
    // has it: a path (`/usr/bin/time`) and a plain `sh`'s `time` are the
    // program, which runs its first word.
    if key == "time" && (split.reading_shell.plain || unit.program.text() != key) {
        unit.form.plain_time = true;
    }
}

/// Note what the program `key` of `unit` does besides what it runs: it loads
/// a library, writes files, or pipes its output to a command. Made once for
/// the unit however many ways it reads.
fn note_beside_the_program(split: &mut Split, unit: &Unit, key: &str, depth: usize) {
    // `LD_PRELOAD=x.so cmd`: the program loads a library the line does not
    // show.
    if !STARTS_NOTHING.contains(&key) && unit.argument_variables.loaded_library().is_some() {
        split.problem(Problem::Unknown);
    }
    if unit.shell == Shell::Cmd {
        return;
    }
    // What a tracer, `script` or `time` writes its own output to.
    for output in tools::outputs(key, &unit.args) {
        output_of(split, unit, output, depth);
    }
    // What fish writes besides: its own output files, and what it keeps for
    // later shells.
    let code = if split.reading_shell.family == Some(ShellFamily::Fish) {
        fish_files::Code::Fish
    } else if split.reading_shell.other {
        fish_files::Code::Other
    } else {
        fish_files::Code::Unknown
    };
    for file in fish_files::written(key, &unit.args, unit.shell == Shell::Posix, code) {
        split.write(unit.shell, file);
    }
}

/// Whether `unit`, a fish, is given more commands than the line may give
/// fish in all (see [`MAX_FISH_CODES`]), which is noted when it is.
fn gives_fish_too_many_commands(split: &mut Split, unit: &Unit, key: &str) -> bool {
    if ShellFamily::of(key) != Some(ShellFamily::Fish) {
        return false;
    }
    let codes = fish_codes(&unit.args).codes.len();
    if codes <= 1 || split.count_fish_codes(codes, MAX_FISH_CODES) {
        return false;
    }
    split.problem(Problem::Unknown);
    true
}

/// What the program `key` of `unit` runs: the launch `given`, when the line
/// is read that way, or else what the program says.
fn next_launch(
    split: &mut Split,
    unit: &Unit,
    key: &str,
    input: bool,
    given: Option<Launch>,
) -> Launch {
    if let Some(given) = given {
        return given;
    }
    if key == "start" && unit.shell == Shell::Posix && (split.on_windows() || split.mounted()) {
        return git_bash_start(split, unit);
    }
    let fish = split.reading_shell.family == Some(ShellFamily::Fish);
    let launched = launch(key, unit, Launched { input, fish });
    let launched = if fish {
        fish_launch(key, unit, launched)
    } else {
        launched
    };
    both_readings(key, named::with_commands(split, key, unit, launched))
}

/// Git Bash's `start`, which runs `cmd //c start`: cmd's `start`, which runs
/// the program after its title and options, a `//d` of them the `/d` the
/// shell hands it where the walk did not read it so (a host that only names
/// the mount, where the line without the mount does not know `start`, so its
/// effect is not known).
fn git_bash_start(split: &mut Split, unit: &Unit) -> Launch {
    if !split.on_windows() {
        split.note_mounted_start();
    }
    let args: Vec<Arg> = unit
        .args
        .iter()
        .map(|arg| {
            arg.known()
                .and_then(crate::posix::msys_switch)
                .map_or_else(|| arg.clone(), Arg::Known)
        })
        .collect();
    start(&args)
}

/// Track assignments before a command and unresolved Bundler options.
fn note_launched(split: &mut Split, unit: &Unit, key: &str) {
    // `time PATH=/tmp/e f`, `repeat 2 PATH=/tmp/e f`: the assignments the
    // word steps over are in front of the command after them.
    if unit.shell == Shell::Posix
        && (key == "coproc" || key == "do" || starts_command(key, split.reading_shell.family))
    {
        note_stepped_assignments(split, unit);
    }
    if wrappers::bundle_note(key, unit).is_some() {
        split.problem(Problem::Unknown);
    }
}

/// Whether `launched`, the script the runner `key` of `unit` runs, is the
/// command `npm_config_call` sets, which runs once for each `npx`: its
/// readings are bounded as a line's own text is.
fn reads_unread_variable(split: &mut Split, unit: &Unit, key: &str, launched: &Launch) -> bool {
    let Launch::Script(_, script) = launched else {
        return false;
    };
    runs_variable(key, unit, script) && !unit::read_from_variable(split, script.text())
}

/// Add `unit`, which reads two ways (`first` and `second`), once for each
/// and with `left` wrappers still to come off, as each may be the one that
/// runs.
fn add_either_readings(
    split: &mut Split,
    unit: Unit,
    depth: usize,
    left: usize,
    (first, second): (Launch, Launch),
) {
    if !split.fork(MAX_FORKS) {
        add_problem(split, unit, Problem::Opaque);
        return;
    }
    // Each reading starts where the line is: a folder the first starts its
    // program in is not the second's.
    let folders = split.folders_mark();
    add_launched(split, unit.clone(), depth, left, Some(first));
    split.leave_folders(folders);
    add_launched(split, unit, depth, left, Some(second));
}

/// Add `unit`, a program that only runs itself, with what it opens or reads
/// besides: the groups a `coproc` or `repeat` opens, the programs `find`
/// runs, and the code `NODE_OPTIONS` preloads.
fn add_itself(split: &mut Split, unit: Unit, key: &str, depth: usize) {
    // `coproc NAME {` with the group's commands on the lines after it runs
    // nothing of its own: what runs is read there, and the `}` that closes
    // the group is taken off by the walk.
    if key == "coproc" && unit.shell == Shell::Posix && unit.wrappers.is_empty() {
        if let Some(groups) = coproc_opens_only(&unit.args) {
            split.zsh_repeat.open_groups += groups;
            return;
        }
    }
    // `repeat 3 {` and `repeat 3 do` with the body on the lines after them,
    // and `repeat 3` with its body the statement after it.
    if key == "repeat" && unit.shell == Shell::Posix {
        if let Some((groups, opens_do)) = repeat_opens_only(&unit.args) {
            split.begin_repeat(if opens_do {
                RepeatBody::Do
            } else {
                RepeatBody::Group
            });
            split.zsh_repeat.open_groups += groups;
            return;
        }
        split.zsh_repeat.bare_count |= unit.args.len() == 1;
    }
    // What `find` picks is handed to the programs its `-exec` runs.
    if key == "find" && unit.shell == Shell::Posix {
        find_exec(split, &unit, depth);
    }
    // `NODE_OPTIONS='--require ./x.js' npm test`: every node the program
    // starts loads the module first, code the line does not show. A builtin
    // that starts nothing starts no node.
    if !STARTS_NOTHING.contains(&key) && split.program_env.node_options.preload().is_some() {
        split.problem(Problem::Unknown);
    }
    split.push(unit);
}

/// Add `unit`, and the `commands` it runs through `shell`
/// besides, from a folder only known when it runs when it `moves`.
fn add_commands(
    split: &mut Split,
    unit: Unit,
    key: &str,
    (shell, commands, moves): (Shell, Vec<Arg>, bool),
    depth: usize,
) {
    // fish's `-c` commands are fish's own.
    let outer_shell = enter_shell(&mut split.reading_shell, key);
    run_commands(split, unit, shell, commands, moves, depth);
    split.reading_shell.restore(outer_shell);
}

/// Add `unit`, the program `key` that runs `code` given inline in
/// `language`.
fn add_inline(
    split: &mut Split,
    mut unit: Unit,
    key: &str,
    language: inline::Language,
    code: &inline::Code,
    depth: usize,
) {
    // The paths in the code are read as POSIX ones, and a command it runs as
    // a POSIX shell line: on Windows they are neither. Code node is told to
    // run from a `data:` URL first is not read either.
    if unit.shell != Shell::Posix || loads_foreign(key, &unit, split) {
        unit.reads = Reads::Interpreter;
        split.push(unit);
        return;
    }
    split.push(unit);
    inline::apply_all(split, language, code, depth + 1);
}

/// Add `unit`, the program `key` that runs the code it reads from its input.
fn add_reading(split: &mut Split, mut unit: Unit, key: &str, reads: Reads, depth: usize) {
    // `python3 < <(curl -s https://x)`: the code it reads is a download, as
    // `python3 <(curl -s https://x)` runs one.
    if unit
        .stdin
        .as_ref()
        .is_some_and(|input| input.text() == crate::posix::DOWNLOADED_INPUT)
    {
        add_problem(split, unit, Problem::Opaque);
        return;
    }
    // An interpreter given a here-document or here-string of plain text
    // reads that as its code, unless node is also told to load code from a
    // `data:` URL first: that code runs and is not read, so the line stays
    // unknown whatever its input holds.
    let data = loads_foreign(key, &unit, split);
    let source = match (reads, inline::language(key), &unit.stdin) {
        (Reads::Interpreter, Some(language), Some(Arg::Known(code))) if !data => {
            Some((language, code.clone()))
        }
        _ => None,
    };
    if let Some((language, code)) = source {
        split.push(unit);
        inline::apply_input(split, language, &code, depth + 1);
        return;
    }
    unit.reads = reads;
    split.push(unit);
}

/// A variable the command is given a value only known when it runs for may
/// be one the shell or the program reads (`time RUBYOPT=$X ruby x.rb`): the
/// line is unknown, as a program only known when it runs was before the word
/// was stepped over. `own` are the words before the command.
pub(super) fn unknown_assignment(split: &mut Split, own: &[Arg]) {
    if own
        .iter()
        .any(|arg| arg.is_unknown() && is_assignment_word(arg))
    {
        split.problem(Problem::Unknown);
    }
}

/// What `unit`, a wrapper `key` that runs the program at `start` with the
/// arguments after it (`sudo rm -rf x`, `env X=1 cmd`), runs, after noting
/// what it hands that program. A function of its own, so that what it holds
/// is not on the stack of [`add_launched`] in the deepest walk of a nested
/// line.
#[inline(never)]
pub(super) fn runs_after(
    split: &mut Split,
    mut unit: Unit,
    key: String,
    start: usize,
    depth: usize,
) -> Unit {
    note_wrapper(split, &key, &unit, start);
    let own = unit.args.get(..start).unwrap_or_default();
    // `coproc { … }`, `time { … }`, `! { … }`, `repeat 3 { … }`: the `}`
    // that closes the group is a command of its own to the grammar, and
    // runs nothing.
    // So is the `done` that closes the list of a `do` the walk read as a
    // `repeat`'s (`repeat 3; do { …; }; done`).
    if unit.shell == Shell::Posix
        && (key == "coproc" || key == "do" || starts_command(&key, split.reading_shell.family))
    {
        // zsh's `repeat N` runs what comes after its count again and again:
        // a loop whose body the grammar does not see. Its body is a group
        // or a list after `do` when one follows the count, or else the
        // chain of `&&`, `||` and `|` the command after it starts.
        if key == "repeat" {
            let after = own.get(1).and_then(Arg::known);
            split.begin_repeat(if after == Some("do") {
                RepeatBody::Do
            } else if after.is_some_and(opens_group) {
                RepeatBody::Group
            } else {
                RepeatBody::Short
            });
        }
        let program = if opens_group(&key) {
            key.matches('{').count()
        } else {
            0
        };
        split.zsh_repeat.open_groups += program + coproc_groups(own);
        unknown_assignment(split, own);
    }
    // `env X=$(f) cmd`, `env PATH=$PATH:/x make`: as `time` does.
    if key == "env" && unit.shell == Shell::Posix {
        unknown_assignment(split, own);
    }
    split.program_env.own_environments += usize::from(sets_environment(
        &key,
        &unit,
        start,
        split.reading_shell.family,
    ));
    split
        .program_env
        .node_options
        .extend(wrappers::node_options(&unit.args, start));
    split
        .program_env
        .python_path
        .extend(wrappers::python_path(&unit.args, start));
    for (name, value) in wrappers::zip_env(&unit.args, start) {
        split
            .program_env
            .zip_env
            .set(name, &value, Names::Exact, true);
    }
    // `env -u ZIPOPT zip`: the variable is out of the program's environment.
    if key == "env" {
        for name in wrappers::env_unset(&unit.args, start) {
            split.forget(name.as_deref(), true);
        }
    }
    for (name, value) in wrappers::tf_cli_args(&unit.args, start) {
        // The wrapper's own, which the program has and the line does not.
        split.note_argument_variable_as(name, value, false);
    }
    // `env BASH_ENV=f bash`: the shell it starts runs `f`.
    let files = if key == "env" && unit.shell == Shell::Posix {
        startup::env(split, &unit.args[..start], depth)
    } else {
        Vec::new()
    };
    let multi_call = MULTI_CALL.contains(&key.as_str());
    unit = inner(unit, key, start, &Hands::Nothing);
    if multi_call {
        applet(&mut unit);
    }
    for file in files {
        if !startup::push(&mut unit.startup, file) {
            split.startup_overflow();
        }
    }
    unit
}

/// What `unit`, a wrapper `key` that runs the program at `start` with what
/// it reads on its input (`xargs rm`), runs, after noting what it hands
/// that program; `replace` is the word it puts each item in place of. A
/// function of its own, as [`runs_after`] is.
#[inline(never)]
pub(super) fn runs_from_input(
    split: &mut Split,
    mut unit: Unit,
    key: String,
    start: usize,
    replace: Option<String>,
) -> Unit {
    note_wrapper(split, &key, &unit, start);
    // `xargs -a FILE cmd`: the program's arguments are what the
    // file holds, as if it were redirected onto its input.
    if key == "xargs" {
        if let Some(file) = wrappers::arg_file(unit.args.get(..start).unwrap_or_default()) {
            split.read(unit.shell, file);
        }
    }
    split.program_env.own_environments += usize::from(sets_environment(
        &key,
        &unit,
        start,
        split.reading_shell.family,
    ));
    split
        .program_env
        .node_options
        .extend(wrappers::node_options(&unit.args, start));
    split
        .program_env
        .python_path
        .extend(wrappers::python_path(&unit.args, start));
    for (name, value) in wrappers::zip_env(&unit.args, start) {
        split
            .program_env
            .zip_env
            .set(name, &value, Names::Exact, true);
    }
    for (name, value) in wrappers::tf_cli_args(&unit.args, start) {
        // The wrapper's own, which the program has and the line does not.
        split.note_argument_variable_as(name, value, false);
    }
    let hands = replace.map_or(Hands::After, Hands::Where);
    unit = inner(unit, key, start, &hands);
    unit
}

/// Add what a wrapper writes its own output to (see [`tools::outputs`]): a
/// file is written as a redirect writes it, from where the wrapper runs, and
/// a command it pipes the output to is a script of its own for a POSIX
/// shell.
pub(super) fn output_of(split: &mut Split, unit: &Unit, output: tools::Output, depth: usize) {
    let shell = unit.shell;
    match output {
        tools::Output::File(file) => split.write(shell, file),
        tools::Output::Command(Arg::Known(command)) => {
            unit::script_in(split, &command, Shell::Posix, depth + 1, false);
        }
        tools::Output::Command(_) => split.problem(Problem::Unknown),
    }
}

/// A script only known when it runs: a download when it is a process
/// substitution that downloads (`bash <(curl …)`), and not read otherwise.
pub(super) fn unread_script(split: &mut Split, script: &Arg) {
    if split.output.downloads.contains(script.text()) {
        split.problem(Problem::Opaque);
    } else {
        split.problem(Problem::Unknown);
    }
}

/// Add `unit`, an archiver, and the `commands` it runs through `shell`
/// besides, each nested under it, from a folder only known when it runs
/// when it `moves`. A function of its own, so that its locals are not on
/// the stack of [`add_launched`] in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn run_commands(
    split: &mut Split,
    unit: Unit,
    shell: Shell,
    commands: Vec<Arg>,
    moves: bool,
    depth: usize,
) {
    split.push(unit);
    for command in commands {
        let Arg::Known(text) = command else {
            split.problem(Problem::Unknown);
            continue;
        };
        // Each runs in a shell of its own, which a `GLOBIGNORE` in front of
        // the program hands the option to.
        let outer = split.hidden_snapshot();
        if split.scoped_hidden() {
            split.hide_for_script();
        }
        // `tar -C dir` runs it from `dir`, or from where the line was:
        // which, only the order of the run shows.
        let outer_dir = moves.then(|| split.dir_snapshot());
        if moves {
            split.move_unknown("the folder it runs in");
        }
        unit::script_in(split, &text, shell, depth + 1, false);
        if let Some(place) = outer_dir {
            split.restore_dir(place);
        }
        split.restore_hidden(outer);
    }
}

/// Say what the options of the wrapper `key`, the arguments before the
/// program at `start`, do: `time -o FILE` writes, an option the guard does
/// not know is not read. Only whether the wrapper is unknown matters to the
/// report.
pub(super) fn note_wrapper(split: &mut Split, key: &str, unit: &Unit, start: usize) {
    let own = unit.args.get(..start).unwrap_or_default();
    if crate::effect::wrapper(key, own) {
        split.opaque();
    }
}
