// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Adding a unit to a split: the wrappers in front of a program come off
//! (`sudo rm` is `rm`, run as root), and a program started with a script
//! (`bash -c`, `cmd /c`, `powershell -Command`, `eval`, `trap`,
//! `Invoke-Expression`) has that script split in its own grammar. A package
//! runner (`npx`, `uvx`, `bunx`) is a wrapper for the program it names.

use crate::inline::{self, Code, Language};
use crate::unit::{self, after_getopt, Arg, Reads, Split, Unit};
use crate::{Problem, Shell};

mod adding;
mod alias;
mod commands;
mod dispatch;
mod find;
mod fish_files;
mod git;
mod interpreters;
mod launchers;
mod named;
pub(crate) use named::{ssh_invocation, SshInvocation};
mod nix;
mod npm;
mod packages;
mod parallel;
mod pieces;
mod programs;
mod readers;
mod scripts;
mod simple;
mod sudo;
mod tools;
mod wrappers;

use adding::{add_launched, unread_script};
use alias::{add_aliased, aliases, define_aliases, unread_alias};
use commands::{
    assignment_at, command_after, coproc_groups, coproc_opens_only, fed, note_stepped_assignments,
    repeat_opens_only, starts_command, BODY, COMPOUND,
};
pub(super) use commands::{coproc, is_stdin, sourced};
pub(crate) use commands::{coproc_name, is_assignment, is_assignment_word, opens_group, Operands};
use dispatch::{inner, launch, started_in, Hands, Launched};
use pieces::split_filter;
pub(crate) use pieces::{pieces_names, split_input};
pub(crate) use programs::expression_script;
use programs::{
    archiver, aria2c, bwrap, emulated, faketime, fzf, man_commands, mapfile, mapped, proot,
    strip_program, zip_options,
};
use readers::{after_assignments, applet, runs_users_shell, MULTI_CALL};
pub(super) use readers::{
    after_options, after_options_by, each_script, getopt_script, getopt_subcommand, getopt_word,
    join, runs, shell_word, shell_words, Word,
};
use scripts::{
    add_plain, add_script, both_readings, enter_shell, fish_aliases, fish_launch, Launching,
};
use simple::SimpleWrapper;
pub(crate) use sudo::sudo_edits;
use sudo::{sudo, RUN0_VALUES};

use find::find_exec;
pub(crate) use find::{find_outputs, find_targets, find_unread_primary};
pub(crate) use git::is_long as git_long;
use interpreters::{bun, deno, interpreter, shell, trap, trap_inherited, Input};
pub(crate) use interpreters::{
    fish_codes, is_gem, is_interpreter, is_node, is_python, is_ruby, is_shell, options, own_args,
    perl_edits, py_picks_three, ruby_tail, ShellFamily,
};
use wrappers::{
    cmd, env, folder_option, getopt, in_folder, powershell, rsh, runner, start, start_process,
    tmux, xargs, Getopt,
};

/// How many wrappers may stand in front of a program before the line is
/// too wrapped to read.
const MAX_WRAPPERS: usize = 16;

/// How many times one line may fork into two readings (see
/// [`Launch::Either`]): each fork is one more reading to judge, so this
/// bounds the work whatever the line does. A plain line has none or a few.
const MAX_FORKS: usize = 32;

/// The most commands a line may give fish in all, nested ones too, when each
/// unit gives it more than one: each is read alone and with the others.
const MAX_FISH_CODES: usize = 16;

/// What a program does with the rest of its arguments.
#[derive(Clone, PartialEq)]
pub(super) enum Launch {
    /// It is the program the rules judge.
    Itself,
    /// It runs the program at `start` with the arguments after it.
    Runs(usize),
    /// `xargs`: it runs the program at `start` with what its input gives,
    /// put where `replace` stands or after the arguments.
    Input {
        start: usize,
        replace: Option<String>,
    },
    /// It runs another unit, built from its own parameters.
    Replace(Box<Unit>),
    /// It runs a script in the given shell.
    Script(Shell, Arg),
    /// It runs `script` in `shell`, in a folder of its own choosing that
    /// the line does not say (`git submodule foreach`).
    Elsewhere(Shell, Arg),
    /// It runs a script given encoded.
    Encoded,
    /// It reads its commands from its input.
    Reads(Reads),
    /// It is the program the rules judge, and it runs each of these
    /// commands through `shell` besides (`tar --to-command`, `zip -TT`),
    /// from a folder only known when it runs when `moves` (`tar -C`).
    Commands {
        shell: Shell,
        commands: Vec<Arg>,
        moves: bool,
    },
    /// It runs `code`, given inline, in `language`.
    Inline(Language, Code),
    /// It runs a script it downloads.
    Downloaded,
    /// It runs a script only known when it runs: a variable, a substitution,
    /// a process substitution, which is a download when what it runs
    /// downloads (`python3 <(curl …)`).
    Unread(Arg),
    /// It runs commands the grammar cannot read, said in the reason.
    Opaque(&'static str),
    /// It is read as the inner launch says, as far as it can be, and the
    /// line is unknown for the reason: what is read is not all it says
    /// (fish syntax the guard cannot spell as POSIX).
    Unsure(&'static str, Box<Launch>),
    /// The line reads two ways and each is judged, so the riskier one
    /// counts.
    Either(Box<Launch>, Box<Launch>),
    /// It does what the inner launch says, with the `time` of the script it
    /// runs the program and not the shell's word: the second reading of a
    /// script handed to a `sh`, which may be dash (see [`both_readings`]).
    Plain(Box<Launch>),
    /// It does what the inner launch says, started in the folder its own
    /// option names (`env -C DIR`, `pnpm --dir DIR`, `start /d DIR`): what
    /// it runs has its relative paths judged from there, and the rest of
    /// the line from where it was. The folder is read as a path of the
    /// shell given, or of the line's own shell when none is (`wsl --cd`
    /// names a folder of its Linux shell).
    In(Arg, Option<Shell>, Box<Launch>),
}

pub(crate) fn add(split: &mut Split, unit: Unit, depth: usize) {
    let outer = split.scope_hidden(false);
    // What a wrapper in front of the program sets is the program's only,
    // and so is the folder it starts the program in.
    let options = split.program_env.node_options.len();
    let paths = split.program_env.python_path.len();
    let zip = split.program_env.zip_env.clone();
    let variables = split.program_env.argument_variables.len();
    let environment = split.program_env.own_environments;
    let folders = split.folders_mark();
    add_unit(split, unit, depth);
    split.leave_folders(folders);
    split.program_env.node_options.truncate(options);
    split.program_env.python_path.truncate(paths);
    split.program_env.zip_env = zip;
    split.truncate_argument_variables(variables);
    split.restore_carried();
    split.program_env.own_environments = environment;
    split.unscope_hidden(outer);
}

/// Whether the program the `Start-Process` unit `unit` starts may start node,
/// so that a `NODE_OPTIONS` among the variables it is given reaches a node:
/// node itself, a runner of its packages, a shell (`cmd`, `powershell`,
/// `pwsh`, `bash`, `sh` and the rest, by name or path, with or without
/// `.exe`), a wrapper that runs the program after it (`env`, `sudo`, `wsl`,
/// `timeout`, `xargs` and the others [`launch`] reads) and a program only
/// known when it runs. Any other program is the program the rules judge, and
/// starts nothing the guard reads.
pub(crate) fn starts_node(unit: &Unit) -> bool {
    let Launch::Replace(started) = start_process(unit) else {
        return true;
    };
    let Some(key) = started.key() else {
        return true;
    };
    is_node(&key)
        || matches!(
            key.as_str(),
            "npm" | "npx" | "pnpm" | "pnpx" | "pnx" | "yarn" | "bunx" | "corepack"
        )
        || is_shell(&key)
        || matches!(key.as_str(), "cmd" | "powershell" | "pwsh")
        || !matches!(
            launch(
                &key,
                &started,
                Launched {
                    input: false,
                    fish: false,
                },
            ),
            Launch::Itself | Launch::Reads(_) | Launch::Inline(..)
        )
}

/// Whether `script`, which the runner `key` of `unit` runs, is the value of
/// a variable the line sets (`npm_config_call`), not text of its own.
fn runs_variable(key: &str, unit: &Unit, script: &Arg) -> bool {
    matches!(key, "npx" | "npm")
        && unit
            .argument_variables
            .iter()
            .any(|(name, value)| unit::npm_call(name) && value == script)
}

/// Add `units`, the readings of one command (cmd's `echo\x.exe` may run
/// `echo` or the file): each is judged, so the riskier one counts. Each of
/// two or more may be the one that does not run, so each is read as a
/// branch: a `cd` among them may not have moved the line (`cd.\a\b.bat`
/// moves it or runs the file).
pub(crate) fn add_readings(split: &mut Split, units: Vec<Unit>, depth: usize) {
    let mut units = units.into_iter();
    let Some(mut first) = units.next() else {
        return;
    };
    let rest: Vec<Unit> = units.collect();
    if rest.is_empty() {
        add(split, first, depth);
        return;
    }
    if !rest.iter().all(|_| split.fork(MAX_FORKS)) {
        first.depth = depth;
        split.problem(Problem::Opaque);
        split.push(first);
        return;
    }
    split.depth.branches += 1;
    add(split, first, depth);
    for unit in rest {
        add(split, unit, depth);
    }
    split.depth.branches -= 1;
}

/// Whether the wrapper `key` may hand the program it runs an environment of
/// its own (`env FOO=1`, `sudo FOO=1`, `xargs`): every wrapper but the few
/// that only change how the program runs (`nice`, `timeout`). The words
/// that start a command of their own (`time`, `!`, `{`, zsh's `repeat`)
/// hand it the assignments among `own`, the words before it (`time FOO=1
/// cmd`).
fn sets_environment(key: &str, unit: &Unit, start: usize, dialect: Option<ShellFamily>) -> bool {
    if starts_command(key, dialect) {
        return (0..start).any(|at| assignment_at(unit, at, dialect == Some(ShellFamily::Fish)));
    }
    !matches!(
        key,
        "nice"
            | "ionice"
            | "nohup"
            | "builtin"
            | "timeout"
            | "gtimeout"
            | "gtime"
            | "command"
            | "exec"
            | "setsid"
            | "unbuffer"
            | "winpty"
            | "stdbuf"
            | "caffeinate"
            | "and"
            | "or"
            | "not"
            | "noglob"
            | "-"
    )
}

/// Whether node, given code inline or from its input, is told to run code
/// from a `data:` URL that is not read: by its own options, or by the
/// `NODE_OPTIONS` it is given. Python is the same when `PYTHONPATH` puts a
/// folder outside the workspace where its imports look.
fn loads_foreign(key: &str, unit: &Unit, split: &Split) -> bool {
    match inline::language(key) {
        Some(Language::JavaScript) if is_node(key) => {
            inline::loads_foreign_code(&unit.args)
                || inline::options_load_foreign_code(split.program_env.node_options.values())
        }
        Some(Language::Python) => inline::path_loads_foreign_code(&split.program_env.python_path),
        // `ruby -r lib`, `-I dir`, `-x`: code it loads first, or reads
        // otherwise, which the guard does not read.
        Some(Language::Ruby) => !inline::ruby_reads_input(key, &unit.args),
        // `perl -M Mod`, `-I dir`, `-x`, `-d`: code it loads first, or finds
        // elsewhere.
        Some(Language::Perl) => !inline::perl_reads_input(&unit.args),
        _ => false,
    }
}

/// Add `unit`, and each of `others` as another reading of it: the same
/// command with its words read as zsh reads them with `extendedglob` on.
/// Each is judged, so the riskier counts; each is a fork, as
/// [`Launch::Either`] makes, so a line past [`MAX_FORKS`] of them is
/// unreadable.
pub(crate) fn add_either(split: &mut Split, unit: Unit, others: Vec<Unit>, depth: usize) {
    add(split, unit, depth);
    for other in others {
        if !split.fork(MAX_FORKS) {
            split.problem(Problem::Opaque);
            return;
        }
        add(split, other, depth);
    }
}

/// Whether `key`, the program a command runs once its wrappers are off, is
/// one the words of a brace list are not read for: it changes how the shell
/// reads the rest of the line (an option, a variable, a name, the folder), or
/// reads its words again as code (`eval`). Its second reading would make the
/// change twice, or undo what the first made.
fn keeps_its_words(key: &str, unit: &Unit) -> bool {
    match key {
        "shopt" | "setopt" | "unsetopt" | "emulate" | "export" | "declare" | "typeset"
        | "local" | "readonly" | "read" | "mapfile" | "readarray" | "alias" | "unalias"
        | "hash" | "enable" | "unset" | "let" | "eval" | "cd" | "chdir" | "pushd" | "popd" => true,
        // The words after `set --` are only the positional parameters.
        "set" => unit.args.first().and_then(Arg::known) != Some("--"),
        "printf" => unit
            .args
            .iter()
            .filter_map(Arg::known)
            .any(|arg| arg.starts_with("-v")),
        _ => false,
    }
}

fn add_unit(split: &mut Split, unit: Unit, depth: usize) {
    add_launched(split, unit, depth, MAX_WRAPPERS, None);
}
