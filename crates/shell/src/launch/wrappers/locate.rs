//! Where the program a package runner runs stands among its arguments.

use super::{
    after_options, join, locate, packages, Opts, BUN_VALUES, BUN_X_VALUES, DELETERS, DENO_VALUES,
    DENO_X_VALUES, GEM_EXEC_VALUES, MISE_VALUES, PIPX_VALUES, PIXI_EXEC_VALUES, PNPM_COMMANDS,
    PNPM_RECURSIVE, RVM_COMMANDS, UV_VALUES, YARN_VALUES,
};
use crate::unit::Arg;
use crate::Shell;

/// Where the program a runner `key` starts is among `args`: the first word
/// past the runner's own options and subcommand, and that program, when
/// the runner names one.
pub(super) fn located(key: &str, args: &[Arg]) -> Option<(usize, Option<usize>)> {
    match key {
        "npx" => Some((0, Opts::Npx.after(args))),
        "bunx" => Some((0, Opts::List(&BUN_X_VALUES).after(args))),
        "uvx" => Some((0, Opts::List(UV_VALUES).after(args))),
        "dx" => Some((0, Opts::List(&DENO_X_VALUES).after(args))),
        // npm reads an abbreviation of a command (`npm exe`) too.
        "npm" => locate(args, &[(Opts::Npm, &["exec", "exe", "x"])], Opts::Npm),
        // `pnpx` and `pnx` are `pnpm dlx`.
        "pnpx" | "pnx" => Some((0, Opts::Pnpm.after(args))),
        "pnpm" => pnpm_located(args),
        "yarn" => yarn_located(args),
        "bun" => bun_located(args),
        "deno" => locate(
            args,
            &[(Opts::List(&DENO_VALUES), &["x"])],
            Opts::List(&DENO_X_VALUES),
        ),
        "uv" => uv_located(args),
        "pipx" => locate(
            args,
            &[(Opts::List(&[]), &["run"])],
            Opts::List(PIPX_VALUES),
        ),
        "hatch" => hatch_located(args),
        "pixi" => pixi_located(args),
        "bundle" | "bundler" => bundle_located(key, args),
        // `rbenv exec CMD` runs CMD with the Ruby it picks on `PATH`.
        "rbenv" => locate(args, &[(Opts::List(&[]), &["exec"])], Opts::List(&[])),
        "asdf" => asdf_located(args),
        // `rvm-exec 3.3 CMD`.
        "rvm-exec" => Some(starts_at(args, after_options(args, &[])? + 1)),
        "rvm" => rvm_located(args),
        "chruby-exec" => args
            .iter()
            .position(|arg| arg.known() == Some("--"))
            .map(|at| starts_at(args, at + 1)),
        // `gem exec PROGRAM`, which installs the gem first when it is not, as
        // `npx` does.
        "gem" => locate(
            args,
            &[(Opts::List(GEM_EXEC_VALUES), &["exec", "exe", "ex"])],
            Opts::List(GEM_EXEC_VALUES),
        ),
        "mise" => mise_located(args),
        key => packages::run_values(key)
            .and_then(|values| locate(args, &[(Opts::List(values), &["run"])], Opts::List(values))),
    }
}

/// The program of a runner whose command starts at `at` in `args`: none
/// when `at` is past the last argument.
fn starts_at(args: &[Arg], at: usize) -> (usize, Option<usize>) {
    (at, Some(at).filter(|at| *at < args.len()))
}

/// Where the program of `pnpm` is. `recursive`, `multi` and `m` are pnpm's
/// own spellings of `-r`, so `pnpm recursive exec` is `pnpm -r exec`.
fn pnpm_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    locate(
        args,
        &[
            (Opts::Pnpm, &PNPM_RECURSIVE),
            (Opts::Pnpm, &["dlx", "exec"]),
        ],
        Opts::Pnpm,
    )
    .or_else(|| locate(args, &[(Opts::Pnpm, &["dlx", "exec"])], Opts::Pnpm))
    .or_else(|| pnpm_direct(args))
}

/// Where the program of `yarn` is: after `dlx` or `exec`, direct, or after
/// `run`.
fn yarn_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    locate(
        args,
        &[(Opts::List(YARN_VALUES), &["dlx", "exec"])],
        Opts::List(YARN_VALUES),
    )
    .or_else(|| direct(args, Opts::List(YARN_VALUES)))
    // `yarn cdk` is short for `yarn run cdk`, which runs the script or the
    // program of the project by that name.
    .or_else(|| {
        locate(
            args,
            &[(Opts::List(YARN_VALUES), &["run"])],
            Opts::List(YARN_VALUES),
        )
        .filter(|(_, program)| program.is_some_and(|at| yarn_program(args, at)))
    })
}

/// Where the program of `bun x` is: `x` after bun's options, which may take
/// a value (`bun --cwd DIR x`), or as the first word with no dash, as bun
/// finds its subcommand (`bun -F x echo` runs `bunx echo`).
fn bun_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    locate(
        args,
        &[(Opts::List(&BUN_VALUES), &["x"])],
        Opts::List(&BUN_X_VALUES),
    )
    .or_else(|| {
        locate(
            args,
            &[(Opts::List(&[]), &["x"])],
            Opts::List(&BUN_X_VALUES),
        )
    })
}

/// Where the program of `uv tool run` and `uv run` is.
fn uv_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    locate(
        args,
        &[
            (Opts::List(UV_VALUES), &["tool"]),
            (Opts::List(&[]), &["run"]),
        ],
        Opts::List(UV_VALUES),
    )
    .or_else(|| uv_run(args))
}

/// Where the program of `hatch run CMD` and `hatch env run [--] CMD` is,
/// past the matrix variables in front of the command (`+py=3.12`).
fn hatch_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    let values = packages::run_values("hatch").unwrap_or_default();
    locate(args, &[(Opts::List(values), &["run"])], Opts::List(values))
        .or_else(|| {
            locate(
                args,
                &[(Opts::List(values), &["env"]), (Opts::List(&[]), &["run"])],
                Opts::List(values),
            )
        })
        .map(|(from, program)| {
            (
                from,
                program.and_then(|at| packages::past_selectors(args, at)),
            )
        })
}

/// Where the program of `pixi run CMD` and `pixi exec CMD` is. The second
/// installs the packages its `-s` names (or the command's) and runs the
/// command, as `uvx` does.
fn pixi_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    let values = packages::run_values("pixi").unwrap_or_default();
    locate(args, &[(Opts::List(values), &["run"])], Opts::List(values)).or_else(|| {
        locate(
            args,
            &[(Opts::List(values), &["exec"])],
            Opts::List(PIXI_EXEC_VALUES),
        )
    })
}

/// Where the program of `bundle exec CMD` (`bundler` too) is. It runs CMD
/// with the gems of the bundle set up (its `RUBYOPT`, its `PATH`), past the
/// version `RubyGems` lets a gem's program be started at (`bundle _2.4.0_
/// exec`).
fn bundle_located(key: &str, args: &[Arg]) -> Option<(usize, Option<usize>)> {
    let values = packages::run_values(key).unwrap_or_default();
    let skip = usize::from(
        args.first()
            .and_then(Arg::known)
            .is_some_and(|word| word.len() > 2 && word.starts_with('_') && word.ends_with('_')),
    );
    locate(
        &args[skip..],
        &[(Opts::List(values), &["exec", "exe", "ex", "e"])],
        Opts::List(values),
    )
    .map(|(from, program)| (from + skip, program.map(|at| at + skip)))
}

/// Where the program of `asdf exec CMD`, and of `asdf env PLUGIN CMD`, is.
/// The second runs CMD with the plugin's environment.
fn asdf_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    locate(args, &[(Opts::List(&[]), &["exec"])], Opts::List(&[])).or_else(|| {
        let at = args.iter().position(|arg| arg.known() == Some("env"))? + 2;
        Some(starts_at(args, at))
    })
}

/// Where the program of `rvm 3.3 do CMD` and `rvm all exec CMD` is: they run
/// CMD with the Ruby they pick, and `chruby-exec 3.3 -- CMD` does the same.
/// `rvm 3.3 ruby ARGS` runs the ruby of the version, as itself.
fn rvm_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    let at = args.iter().position(|arg| match arg.known() {
        Some("do" | "exec") => true,
        // Not the word of an rvm command (`rvm install ruby`): `rvm 3.3 ruby
        // x.rb`, `rvm 3.3 rake test`, `rvm 3.3 gem install x` run the
        // program with the Ruby of the version.
        Some("ruby" | "rake" | "gem" | "irb" | "rails" | "bundle" | "bundler") => !args
            .first()
            .and_then(Arg::known)
            .is_some_and(|first| RVM_COMMANDS.contains(&first)),
        _ => false,
    })?;
    let start = if matches!(args[at].known(), Some("do" | "exec")) {
        at + 1
    } else {
        at
    };
    Some(starts_at(args, start))
}

/// Where the program of `mise exec TOOLS -- CMD` is: the command is the one
/// after `--`.
fn mise_located(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    let (from, _) = locate(
        args,
        &[(Opts::List(MISE_VALUES), &["exec", "x"])],
        Opts::List(&[]),
    )?;
    let program = args[from..]
        .iter()
        .position(|arg| arg.known() == Some("--"))
        .map(|at| from + at + 1)
        .filter(|at| *at < args.len());
    Some((from, program))
}

/// The table of options a runner whose own options are listed reads in
/// front of its program, which starts at `from` in `args`: `None` for npm
/// and pnpm, whose option parsers are read as they are, and for `mise
/// exec`, whose command follows `--`.
pub(super) fn list_values(key: &str, args: &[Arg], from: usize) -> Option<&'static [&'static str]> {
    let subcommand = from
        .checked_sub(1)
        .and_then(|at| args.get(at))
        .and_then(Arg::known);
    match key {
        "pixi" if subcommand == Some("exec") => Some(PIXI_EXEC_VALUES),
        "bunx" | "bun" => Some(&BUN_X_VALUES),
        "uvx" | "uv" => Some(UV_VALUES),
        "dx" | "deno" => Some(&DENO_X_VALUES),
        "yarn" => Some(YARN_VALUES),
        "pipx" => Some(PIPX_VALUES),
        "gem" => Some(GEM_EXEC_VALUES),
        "rbenv" | "asdf" | "rvm" | "rvm-exec" | "chruby-exec" => Some(&[]),
        key => packages::run_values(key),
    }
}

/// Every word from `from` on that may be the program after the options:
/// an option `values` lists takes the next word, and one it does not may
/// take it or not (a word that looks like an option is never taken).
pub(super) fn programs(args: &[Arg], from: usize, values: &[&str]) -> Vec<usize> {
    let mut found = Vec::new();
    // Where the reading may go on: each word is reached once.
    let mut reached = vec![false; args.len() + 1];
    let mut stack = vec![from];
    while let Some(at) = stack.pop() {
        if at >= args.len() || std::mem::replace(&mut reached[at], true) {
            continue;
        }
        match args[at].known() {
            Some("--") => found.push(at + 1),
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                if values.contains(&text) {
                    stack.push(at + 2);
                } else {
                    stack.push(at + 1);
                    let taken = args
                        .get(at + 1)
                        .is_some_and(|next| !next.text().starts_with('-'));
                    if !text.contains('=') && taken {
                        stack.push(at + 2);
                    }
                }
            }
            _ => found.push(at),
        }
    }
    found.retain(|at| *at < args.len());
    found.sort_unstable();
    found.dedup();
    found
}

/// `npm explore PKG [--] CMD`: the shell line it runs in the package's
/// folder (npm's own abbreviations of `explore` too). `None` without one.
pub(super) fn npm_explore(args: &[Arg]) -> Option<Arg> {
    let (_, package) = locate(
        args,
        &[(Opts::Npm, &["explore", "explo", "explor"])],
        Opts::Npm,
    )?;
    let mut rest = args.get(package? + 1..)?;
    if rest.first().and_then(Arg::known) == Some("--") {
        rest = &rest[1..];
    }
    (!rest.is_empty()).then(|| join(rest))
}

/// `uv run`: its options, then the command (also after `uv`'s own options).
pub(super) fn uv_run(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    locate(
        args,
        &[(Opts::List(UV_VALUES), &["run"])],
        Opts::List(UV_VALUES),
    )
}

/// The file `uv run` hands to Python: the command when it is a `.py` or
/// `.pyw` file, or whatever follows `--script`, `-s` or `--gui-script`.
/// `None` for anything else, and for a module (`-m`).
pub(crate) fn uv_script(args: &[Arg], shell: Shell) -> Option<&Arg> {
    let (from, at) = uv_run(args)?;
    let at = at?;
    let program = &args[at];
    let own = &args[from..at];
    let is_flag = |text: &str| {
        text == "--script"
            || text == "--gui-script"
            || text
                .strip_prefix('-')
                .is_some_and(|bundle| !bundle.starts_with('-') && bundle.contains('s'))
    };
    if own
        .iter()
        .filter_map(Arg::known)
        .any(|text| text == "-m" || text == "--module")
    {
        return None;
    }
    let file = program.known().is_some_and(|text| {
        // Read as the shell's system reads it and as a POSIX one does, so a
        // word whose last name is only the extension on Windows (`C:.py` is
        // the name `.py` there) is still the Python file the line wrote.
        [shell, Shell::Posix].into_iter().any(|shell| {
            crate::path::extension(text, shell).is_some_and(|ext| {
                ext.eq_ignore_ascii_case("py") || ext.eq_ignore_ascii_case("pyw")
            })
        })
    });
    (file || own.iter().filter_map(Arg::known).any(is_flag)).then_some(program)
}

/// `pnpm NAME args` where NAME is no command of pnpm: it runs the script
/// NAME of the project and, with none by that name, the program (pnpm's
/// own words: "pnpm will execute the command as a shell script"), so it is
/// read as `pnpm exec NAME args`. A command of pnpm is its own business.
pub(super) fn pnpm_direct(args: &[Arg]) -> Option<(usize, Option<usize>)> {
    let mut at = Opts::Pnpm.after(args)?;
    // `pnpm recursive NAME` is `pnpm -r NAME`.
    if args
        .get(at)?
        .known()
        .is_some_and(|name| PNPM_RECURSIVE.contains(&name))
    {
        at += 1 + Opts::Pnpm.after(args.get(at + 1..)?)?;
    }
    let name = args.get(at)?.known()?;
    (!PNPM_COMMANDS.contains(&name)).then_some((at, Some(at)))
}

/// `yarn NAME args` where NAME is no command of yarn: it runs the script
/// NAME of the project or the program of that name the project has (`yarn
/// rimraf dist`, `yarn cdk destroy`), read as that program.
pub(super) fn direct(args: &[Arg], opts: Opts) -> Option<(usize, Option<usize>)> {
    let at = opts.after(args)?;
    yarn_program(args, at).then_some((at, Some(at)))
}

/// Whether the word at `at`, after `yarn` or `yarn run`, is read as a
/// program: it is no command of yarn, and words follow it (`yarn cdk
/// destroy`) or it is a delete tool (`yarn rimraf`). A name alone (`yarn
/// format`, `yarn shutdown`) runs the project's script by that name first,
/// which is the project's own business.
pub(super) fn yarn_program(args: &[Arg], at: usize) -> bool {
    args.get(at).and_then(Arg::known).is_some_and(|name| {
        !packages::yarn_command(name) && (at + 1 < args.len() || DELETERS.contains(&name))
    })
}
