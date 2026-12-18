// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The package runners: which word of the line is the program a runner runs.

use super::{
    after_options, bundle_console, bundle_word, call_script, folder_option, gemfile_folder,
    in_folder, join, list_values, located, npm_call_readings, npm_explore, packages, prefix_folder,
    programs, reads_input, running_package, uv_run, uv_script, Launch, Opts, Word, BUN_VALUES,
    GEM_EXEC_VALUES, MAX_FORKS, NPM_VALUES, PNPM_RECURSIVE, PNPM_VALUES, UV_VALUES, YARN_VALUES,
};
use crate::unit::{has_flag, Arg, Reads, Unit};
use crate::Shell;

/// How `pnpm` reads one word that starts with a dash: the options it lists,
/// and npm's settings, take the next word.
pub(super) fn pnpm_word(text: &str) -> Word {
    // `-w` is `--workspace-root` for pnpm, not npm's `--workspace`.
    let npm = text
        .strip_prefix("--")
        .is_some_and(|key| key != "workspace" && NPM_VALUES.contains(&key));
    if npm || PNPM_VALUES.contains(&text) {
        Word::Value
    } else {
        Word::Flag
    }
}

/// `launch`, which the runner `key` runs from its arguments `args`, with
/// the program (or the script) at `end`, started in the folder the runner's
/// own options before it name: pnpm's `--dir` (`-C`), yarn's and bun's
/// `--cwd`, uv's `--directory`. `uv run --project DIR` finds its project in
/// `DIR` and, by the uv in use, may run the command there or where the line
/// is, so both are judged. So are npm's and npx's `--prefix` (`-C`): it
/// names the project, and whether `npm exec` runs the command there or
/// where the line is has changed between versions of npm (npm 11 runs it
/// where the line is).
pub(crate) fn runner_in(key: &str, args: &[Arg], end: usize, launch: Launch) -> Launch {
    let own = args.get(..end).unwrap_or_default();
    let listed = |names: &[&str], values: &[&str]| {
        folder_option(own, names, false, |text, _| {
            if values.contains(&text) {
                Word::Value
            } else {
                Word::Flag
            }
        })
    };
    let either = match key {
        "uv" => listed(&["--project"], UV_VALUES),
        // `bundle exec --gemfile DIR/Gemfile` sets up the bundle there,
        // which may run the command there too, as `uv run --project` may.
        "bundle" | "bundler" => {
            let values = packages::run_values(key).unwrap_or_default();
            listed(&["--gemfile"], values).map(|gemfile| gemfile_folder(&gemfile))
        }
        "npx" | "npm" => prefix_folder(own, key == "npx"),
        _ => None,
    };
    let launch = match either {
        Some(project) => Launch::Either(
            Box::new(Launch::In(project, None, Box::new(launch.clone()))),
            Box::new(launch),
        ),
        None => launch,
    };
    let folder = match key {
        "pnpm" | "pnpx" | "pnx" => {
            folder_option(own, &["-C", "--dir"], false, |text, _| pnpm_word(text))
        }
        "yarn" => listed(&["--cwd"], YARN_VALUES),
        // `rvm in DIR do CMD` runs CMD in DIR, and reads the `.rvmrc` of DIR
        // itself: the line is judged as `rvm` alone too.
        "rvm" => {
            let folder = rvm_in(own);
            if folder.is_some() {
                return Launch::Either(
                    Box::new(in_folder(folder, launch)),
                    Box::new(Launch::Itself),
                );
            }
            None
        }
        "bun" => listed(&["--cwd"], &BUN_VALUES),
        "uv" | "uvx" => listed(&["--directory"], UV_VALUES),
        _ => None,
    };
    in_folder(folder, launch)
}

/// The folder `rvm in DIR do CMD` runs CMD in.
pub(crate) fn rvm_in(args: &[Arg]) -> Option<Arg> {
    let end = args
        .iter()
        .position(|arg| matches!(arg.known(), Some("do" | "exec")))
        .unwrap_or(args.len());
    let at = args[..end]
        .iter()
        .position(|arg| arg.known() == Some("in"))?;
    args.get(at + 1).filter(|_| at + 1 < end).cloned()
}

/// Where the program of a package runner starts: the words that lead to it
/// (each with the options that may stand before it), then the options of
/// the runner. The first index is where the runner's own options start,
/// the second the program, when there is one.
pub(super) fn locate(
    args: &[Arg],
    steps: &[(Opts, &[&str])],
    own: Opts,
) -> Option<(usize, Option<usize>)> {
    let mut from = 0;
    for (opts, words) in steps {
        let rest = args.get(from..)?;
        // A listed runner's options may also take a word its table misses
        // (see [`subcommand`]); npm's and pnpm's are read by their parsers.
        let at = if let Opts::List(values) = opts {
            listed_subcommand(rest, values, words)?
        } else {
            let at = opts.after(rest)?;
            if !rest[at].known().is_some_and(|text| words.contains(&text)) {
                return None;
            }
            at
        };
        from += at + 1;
    }
    let program = args
        .get(from..)
        .and_then(|rest| own.after(rest))
        .map(|at| from + at);
    Some((from, program))
}

/// The index of the subcommand among `words` in `args`, past the options
/// `values` lists as taking the next word. An option the table does not
/// list may take the word after it or not, so when the word after the
/// options is no subcommand but one is where such an option takes a word
/// (`micromamba --log-level info run`), that one is: the reading that runs
/// a command is the one judged. `None` when neither reading finds one.
pub(crate) fn listed_subcommand(args: &[Arg], values: &[&str], words: &[&str]) -> Option<usize> {
    let names = |at: &usize| args[*at].known().is_some_and(|text| words.contains(&text));
    let at = after_options(args, values)?;
    if names(&at) {
        return Some(at);
    }
    programs(args, 0, values).into_iter().find(names)
}

/// A package runner: `npx`, `npm exec`, `pnpm dlx`, `pnpm exec`,
/// `yarn dlx`, `yarn exec`, `bunx`, `bun x`, `deno x`, `dx`, `uvx`,
/// `uv tool run`, `uv run`, `pipx run`. It runs the program it names, so
/// that program is judged, with a version after the package taken off
/// (`rimraf@5`). Where the runner names the package apart from the program
/// (`npx -p pkg prog`, `uvx --from pkg prog`) the program is the one after
/// the options. `npx -c`, `pnpm -c exec` and `yarn exec` run a shell command
/// instead. `pnpm` and `yarn` also start a delete tool of the project by its
/// name (`pnpm rimraf dist`).
pub(crate) fn runner(key: &str, unit: &Unit) -> Launch {
    // `yarn workspace NAME CMD` and `yarn workspaces foreach … CMD` run
    // `yarn CMD`.
    if key == "yarn" {
        if let Some(args) = packages::yarn_workspace(&unit.args, YARN_VALUES) {
            let mut inner = unit.clone();
            inner.args = args;
            return package_runner(key, &inner);
        }
    }
    package_runner(key, unit)
}

/// [`runner`], once yarn's workspace words are off.
pub(super) fn package_runner(key: &str, unit: &Unit) -> Launch {
    let args = unit.args.as_slice();
    let unread = match key {
        "npm" => npm_explore_script(unit).or_else(|| unread_command(key, args)),
        "rvm" => unread_before_do(args).or_else(|| unread_subcommand(key, args)),
        "bundle" | "bundler" => unread_subcommand(key, args).or_else(|| {
            // `bundle console` reads its input as irb does.
            bundle_console(args).then_some(Launch::Reads(Reads::Interpreter))
        }),
        "rbenv" | "gem" | "asdf" => unread_subcommand(key, args),
        "rvm-exec" => return rvm_exec(key, unit),
        "chruby-exec" => return chruby_exec(key, unit),
        "pnpm" | "yarn" | "uv" | "pipx" | "poetry" | "pdm" | "hatch" | "conda" | "mamba"
        | "micromamba" | "pixi" | "rye" | "pipenv" | "volta" => unread_command(key, args),
        _ => None,
    };
    unread.unwrap_or_else(|| runs_located_program(key, unit))
}

/// The shell a script handed to npm or pnpm runs in: the system shell, which
/// is cmd on Windows, whichever shell the line is for.
fn system_shell(unit: &Unit) -> Shell {
    if unit.shell == Shell::Posix {
        Shell::Posix
    } else {
        Shell::Cmd
    }
}

/// `npm explore PKG -- CMD` runs CMD in the system shell, in the package's
/// folder.
fn npm_explore_script(unit: &Unit) -> Option<Launch> {
    let line = npm_explore(&unit.args)?;
    Some(Launch::Script(system_shell(unit), line))
}

/// A word of rvm only known when it runs, before its `do` or `exec`, may be a
/// command.
fn unread_before_do(args: &[Arg]) -> Option<Launch> {
    for arg in args {
        match arg.known() {
            Some("do" | "exec") => break,
            None => return Some(Launch::Unread(arg.clone())),
            Some(_) => {}
        }
    }
    None
}

/// A runner's command is the first word past its own options: one only known
/// when it runs may be `exec`, `dlx` or `run`. An option the list of a runner
/// does not name may take the word after it, so that word is read as the
/// command, which only makes the line riskier.
fn unread_command(key: &str, args: &[Arg]) -> Option<Launch> {
    let options = match key {
        "npm" => Opts::Npm,
        "pnpm" => Opts::Pnpm,
        "yarn" => Opts::List(YARN_VALUES),
        "uv" => Opts::List(UV_VALUES),
        "pipx" => Opts::List(&[]),
        _ => Opts::List(packages::run_values(key)?),
    };
    let mut at = options.after(args);
    // pnpm's `recursive` is a spelling of `-r`: its command follows.
    if key == "pnpm" {
        if let Some(word) = at.and_then(|at| args.get(at)) {
            if word
                .known()
                .is_some_and(|text| PNPM_RECURSIVE.contains(&text))
            {
                at = at
                    .zip(options.after(&args[at.unwrap_or_default() + 1..]))
                    .map(|(at, next)| at + 1 + next);
            }
        }
    }
    let word = at.and_then(|at| args.get(at))?;
    word.known().is_none().then(|| Launch::Unread(word.clone()))
}

/// A subcommand only known when it runs may be `exec`.
fn unread_subcommand(key: &str, args: &[Arg]) -> Option<Launch> {
    let values = packages::run_values(key).unwrap_or(match key {
        "gem" => GEM_EXEC_VALUES,
        _ => &[],
    });
    let (_, word) = bundle_word(args, values);
    word.filter(|word| word.known().is_none())
        .map(|word| Launch::Unread(word.clone()))
}

/// `rvm-exec [VERSION] CMD`: the Ruby to use is optional, so the first word
/// may be the version and the command the one after it, or be the command
/// itself; each is judged.
fn rvm_exec(key: &str, unit: &Unit) -> Launch {
    let args = unit.args.as_slice();
    let Some(first) = after_options(args, &[]) else {
        return Launch::Itself;
    };
    let bare = Launch::Replace(Box::new(running_package(unit, key, first)));
    if first + 1 < args.len() {
        Launch::Either(
            Box::new(Launch::Replace(Box::new(running_package(
                unit,
                key,
                first + 1,
            )))),
            Box::new(bare),
        )
    } else {
        bare
    }
}

/// `chruby-exec VERSION -- CMD` hands the words after the `--` to a shell,
/// joined by spaces, after `chruby VERSION &&`: `-- echo 'x; rm -rf ~'` runs
/// both commands.
fn chruby_exec(key: &str, unit: &Unit) -> Launch {
    let args = unit.args.as_slice();
    let at = args.iter().position(|arg| arg.known() == Some("--"));
    // The words before the `--` are in the same line (`chruby VERSION &&
    // CMD`), which a shell splits and expands: only a version's own
    // characters are read, and any other word is a script the line does not
    // show.
    if let Some(word) = args[..at.unwrap_or(args.len())].iter().find(|word| {
        word.known().is_none_or(|text| {
            !text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_+:".contains(c))
        })
    }) {
        return Launch::Unread(word.clone());
    }
    let Some(at) = at else {
        return Launch::Itself;
    };
    let rest = &args[at + 1..];
    if rest.is_empty() {
        return Launch::Itself;
    }
    // The program the words name, and the shell line they make.
    Launch::Either(
        Box::new(Launch::Replace(Box::new(running_package(
            unit,
            key,
            at + 1,
        )))),
        Box::new(Launch::Script(Shell::Posix, join(rest))),
    )
}

/// What a runner runs, once its words are read: a script it hands to a shell,
/// or the program its arguments name.
fn runs_located_program(key: &str, unit: &Unit) -> Launch {
    let Some((from, program)) = located(key, &unit.args) else {
        return Launch::Itself;
    };
    let found = Found {
        key,
        unit,
        from,
        program,
    };
    let script = match key {
        "bundle" | "bundler" => found.bundle_script(),
        "npx" | "npm" => found.npm_script(),
        // `mise exec -c 'cmd'` runs a shell line.
        "mise" => {
            packages::mise_command(found.own()).map(|script| Launch::Script(found.shell(), script))
        }
        "pnpm" | "pnpx" | "pnx" => found.pnpm_script(),
        "yarn" => found.yarn_script(),
        "uv" => found.uv_launch(),
        _ => None,
    };
    script.unwrap_or_else(|| found.program_launch())
}

/// Where the program of a package runner stands among the arguments of the
/// line, as [`located`] finds it.
struct Found<'a> {
    key: &'a str,
    unit: &'a Unit,
    /// Where the runner's own options start.
    from: usize,
    /// The program the runner runs, when it has one.
    program: Option<usize>,
}

impl Found<'_> {
    fn args(&self) -> &[Arg] {
        &self.unit.args
    }

    /// Where the runner's own arguments end: at its program, or at the end.
    fn end(&self) -> usize {
        self.program.unwrap_or(self.args().len())
    }

    /// The runner's own options and words, before its program.
    fn own(&self) -> &[Arg] {
        self.args().get(self.from..self.end()).unwrap_or_default()
    }

    fn shell(&self) -> Shell {
        system_shell(self.unit)
    }

    /// `launch`, started in the folder the runner's own options name (see
    /// [`runner_in`]).
    fn in_project(&self, launch: Launch) -> Launch {
        runner_in(self.key, self.args(), self.end(), launch)
    }

    /// The script `shell` runs, made of the arguments from `program` on.
    fn joined_script(&self, program: usize) -> Launch {
        let words = &self.args()[program..];
        self.in_project(Launch::Script(self.shell(), join(words)))
    }

    /// `bundle exec 'rm -rf ~'`: a word that holds white space or a shell's
    /// characters is no program bundler finds, and it hands the word to the
    /// system's shell.
    fn bundle_script(&self) -> Option<Launch> {
        let program = self.program.filter(|at| at + 1 == self.args().len())?;
        let word = &self.args()[program];
        word.known()
            .is_some_and(|text| {
                text.contains(char::is_whitespace)
                    || text.contains([
                        ';', '&', '|', '<', '>', '(', ')', '$', '`', '\\', '"', '\'', '*', '?',
                        '[', ']', '{', '}', '~', '!', '#', '%', '^',
                    ])
            })
            .then(|| self.in_project(Launch::Script(self.shell(), word.clone())))
    }

    /// `-c` (`--call`) runs a script in place of a program, wherever the
    /// option stands among npm's: in a bundle (`-yc`), spelt `--c`, with its
    /// value after `=`, and for npm also before `exec`.
    fn npm_script(&self) -> Option<Launch> {
        let options = if self.key == "npm" {
            &self.args()[..self.end()]
        } else {
            self.own()
        };
        if let Some(script) = call_script(options, self.key == "npx") {
            return Some(self.in_project(Launch::Script(self.shell(), script)));
        }
        // The `npm_config_call` the line sets is the same setting: each value
        // it may hold is a command that runs, so each is judged.
        npm_call_readings(self.shell(), self.unit).map(|launch| self.in_project(launch))
    }

    /// pnpm reads its options wherever they stand: `pnpm -c exec 'cmd'` is
    /// shell mode as much as `pnpm exec -c 'cmd'`.
    fn pnpm_script(&self) -> Option<Launch> {
        let before = &self.args()[..self.program.unwrap_or(self.from)];
        if !has_flag(before, Some('c'), Some("shell-mode")) {
            return None;
        }
        Some(self.joined_script(self.program?))
    }

    /// `yarn exec` runs its arguments as a script, in yarn's own shell.
    fn yarn_script(&self) -> Option<Launch> {
        if self.from == 0 || self.args()[self.from - 1].known() != Some("exec") {
            return None;
        }
        Some(self.joined_script(self.program?))
    }

    /// `uv run file.py` and `uv run --script file` run Python on the file,
    /// and `uv run -` on its input: read like `python file`.
    fn uv_launch(&self) -> Option<Launch> {
        let program = self.program?;
        let args = self.args();
        if uv_script(args, self.unit.shell).is_some() {
            return Some(Launch::Itself);
        }
        (reads_input(&args[program]) && uv_run(args).is_some())
            .then(|| self.in_project(Launch::Reads(Reads::Interpreter)))
    }

    /// The program the runner names, run in its place; and each of the words
    /// that may be the program too, where an option the runner's table does
    /// not list may take the word after it or not.
    fn program_launch(&self) -> Launch {
        let Some(program) = self.program else {
            return Launch::Itself;
        };
        let (key, unit) = (self.key, self.unit);
        let mut run = running_package(unit, key, program);
        // `npm exec` takes the first `--` for itself, before the program or
        // after it (`npm exec sh -- -c 'cmd'` runs `sh -c 'cmd'`); `npx`
        // hands it on.
        if key == "npm" && self.args()[program - 1].known() != Some("--") {
            if let Some(at) = run.args.iter().position(|arg| arg.known() == Some("--")) {
                run.args.remove(at);
            }
        }
        let others = self.other_programs(program);
        // Past the forks a line may make it is unreadable whatever the
        // readings hold, so they are not built.
        if others.len() > MAX_FORKS {
            return Launch::Opaque("reads in too many ways to judge each");
        }
        let launch = others
            .into_iter()
            .rev()
            .fold(Launch::Replace(Box::new(run)), |rest, at| {
                Launch::Either(
                    Box::new(rest),
                    Box::new(Launch::Replace(Box::new(running_package(unit, key, at)))),
                )
            });
        self.in_project(launch)
    }

    /// The words, besides the `program` the table finds, that may be the
    /// program, each judged too.
    fn other_programs(&self, program: usize) -> Vec<usize> {
        let (key, args) = (self.key, self.args());
        list_values(key, args, self.from)
            .map(|values| programs(args, self.from, values))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|at| {
                if key == "hatch" {
                    packages::past_selectors(args, at)
                } else {
                    Some(at)
                }
            })
            .filter(|at| *at != program)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::rvm_in;
    use crate::unit::Arg;

    fn folder(words: &[&str]) -> Option<String> {
        let args: Vec<Arg> = words
            .iter()
            .map(|word| Arg::Known((*word).to_string()))
            .collect();
        rvm_in(&args).and_then(|dir| dir.known().map(str::to_string))
    }

    #[test]
    fn the_folder_of_rvm_in_is_the_word_after_in_and_before_the_command() {
        assert_eq!(
            folder(&["in", "/opt/x", "do", "ls"]).as_deref(),
            Some("/opt/x")
        );
        assert_eq!(
            folder(&["in", "/opt/x", "exec", "ls"]).as_deref(),
            Some("/opt/x")
        );
        assert_eq!(folder(&["in", "/opt/x"]).as_deref(), Some("/opt/x"));
        // No folder: the word after `in` is the command's start, or none.
        assert_eq!(folder(&["in", "do", "ls"]), None);
        assert_eq!(folder(&["in", "exec", "ls"]), None);
        assert_eq!(folder(&["in"]), None);
        // An `in` that is after the command is its argument.
        assert_eq!(folder(&["do", "in", "/opt/x"]), None);
        assert_eq!(folder(&["3.3", "ls"]), None);
    }
}
