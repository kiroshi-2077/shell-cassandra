//! Program names and environment variable tables shared by parsing, wrapper
//! expansion and operation extraction. All lookups work on strings alone.

pub(crate) mod variables;

/// Programs that download, whose output piped into a shell marks the command opaque.
pub(crate) const DOWNLOADERS: [&str; 10] = [
    "curl",
    "wget",
    "fetch",
    "http",
    "https",
    "xh",
    "aria2c",
    "invoke-webrequest",
    "invoke-restmethod",
    "start-bitstransfer",
];

/// The package runners, by the name they stand under in a unit's wrappers.
/// What a runner starts is a program, never a builtin of the shell.
pub(crate) const RUNNERS: [&str; 35] = [
    "npx",
    "npm",
    "pnpm",
    "pnpx",
    "pnx",
    "yarn",
    "bunx",
    "bun",
    "uvx",
    "uv",
    "pipx",
    "deno",
    "dx",
    "poetry",
    "pdm",
    "hatch",
    "conda",
    "mamba",
    "micromamba",
    "pixi",
    "rye",
    "volta",
    "mise",
    "pipenv",
    "bundle",
    "bundler",
    "rbenv",
    "asdf",
    "rvm",
    "rvm-exec",
    "chruby-exec",
    "gem",
    "corepack",
    "shx",
    "cross-env",
];

/// The shells the guard tells apart: each reads its options and its script
/// as it does, and a name that stands for another shell's (`rbash`, `posh`)
/// is read as that shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellFamily {
    Sh,
    Bash,
    Zsh,
    Dash,
    Ksh,
    Mksh,
    Ash,
    Yash,
    Hush,
    Fish,
    Csh,
    Tcsh,
}

/// The POSIX shells, which run a script with `-c` or read one from their
/// input, and the shell each other name is read as: a version of one (`bash5`,
/// `zsh-5.9`, `ksh93`) is that shell, and so are `rbash`, `lksh`, `oksh`,
/// `pdksh` and `posh` of the one they are made of.
const SHELLS: [(&str, ShellFamily); 17] = [
    ("sh", ShellFamily::Sh),
    ("bash", ShellFamily::Bash),
    ("rbash", ShellFamily::Bash),
    ("zsh", ShellFamily::Zsh),
    ("dash", ShellFamily::Dash),
    ("posh", ShellFamily::Dash),
    ("ksh", ShellFamily::Ksh),
    ("oksh", ShellFamily::Ksh),
    ("pdksh", ShellFamily::Ksh),
    ("mksh", ShellFamily::Mksh),
    ("lksh", ShellFamily::Mksh),
    ("ash", ShellFamily::Ash),
    ("yash", ShellFamily::Yash),
    ("hush", ShellFamily::Hush),
    ("fish", ShellFamily::Fish),
    ("csh", ShellFamily::Csh),
    ("tcsh", ShellFamily::Tcsh),
];

impl ShellFamily {
    /// The shell `key` is read as, by its name or a version or a build of
    /// it: `None` for a program that is no shell (`bashtop`, `zshdb`,
    /// `fishnet`).
    pub(crate) fn of(key: &str) -> Option<Self> {
        SHELLS.iter().find_map(|(name, family)| {
            let rest = key.strip_prefix(name)?;
            named_build(rest).then_some(*family)
        })
    }
}

/// The words a build of a shell is named by after its name (`bash-static`).
const BUILDS: [&str; 9] = [
    "static", "release", "debug", "minimal", "portable", "dynamic", "musl", "glibc", "git",
];

/// Whether `rest`, what follows a shell's name, is nothing, or a version
/// (`5`, `-5.2`, `93u+m`) and builds (`-static`, `-5.2-release`), and no
/// other word.
fn named_build(rest: &str) -> bool {
    if rest.is_empty() {
        return true;
    }
    let attached = !rest.starts_with('-');
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    rest.split('-')
        .enumerate()
        .all(|(at, piece)| version(piece) || (!(attached && at == 0) && BUILDS.contains(&piece)))
}

/// Whether `piece` is a version: digits and dots, and at most three letters or
/// a `+` after them (`93u+m`).
fn version(piece: &str) -> bool {
    let end = piece
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(piece.len());
    let (number, tail) = piece.split_at(end);
    number.starts_with(|c: char| c.is_ascii_digit())
        && tail.len() <= 3
        && tail.chars().all(|c| c.is_ascii_lowercase() || c == '+')
        && tail.matches('+').count() <= 1
}

/// Whether `key` is a POSIX shell (see [`ShellFamily::of`]).
pub(crate) fn is_shell(key: &str) -> bool {
    ShellFamily::of(key).is_some()
}

/// Language interpreters that read code from their input when given no
/// script: besides python (and the other names of a Python, by
/// [`is_interpreter`]) and node, the Python launcher `py`, `pypy`, `ipython`,
/// the TypeScript runners `tsx` and `ts-node`, which take node's options,
/// and `xonsh`, a shell whose language is Python and its own, so that what
/// it runs is code the guard does not read, as another interpreter's is;
/// and Ruby's REPL `irb` and `erb`, which runs the Ruby of the template it
/// reads; and `mruby` and `mirb`, the embedded Ruby, whose code is not read
/// as Ruby (it is not `CRuby`: another standard library); and `pry`, a REPL
/// that runs the Ruby it is given (`-e`) or reads, with a `.pryrc` first.
pub(crate) const INTERPRETERS: [&str; 26] = [
    "python", "python2", "python3", "py", "pyw", "pythonw", "pypy", "pypy3", "ipython", "perl",
    "ruby", "irb", "erb", "node", "nodejs", "tsx", "ts-node", "php", "lua", "bun", "deno", "xonsh",
    "mruby", "mirb", "jirb", "pry",
];

/// Whether `key` is the interpreter named in [`INTERPRETERS`] or one of its
/// other names: a Python of a version (`python3.12`, `pypy3.10`,
/// `ipython3`), one for Windows that has no console (`pythonw`,
/// `python3.12w`, `pythonw3`, `pyw`) or a build of another kind
/// (`python3.13t`, `python3.12d`, `python_d`, `python3-dbg`), `graalpy` and
/// `micropython`, and the other programs of ts-node (`ts-node-esm`,
/// `ts-node-script`).
pub(crate) fn is_interpreter(key: &str) -> bool {
    INTERPRETERS.contains(&key)
        || is_ruby(key)
        || versioned_build(key, "python")
        || is_pypy(key)
        || ["ipython", "graalpy", "micropython"]
            .iter()
            .any(|name| versioned(key, name))
        || is_ts_node(key)
}

/// Whether `key` is `name` and a version, and the letters of the kind of
/// build a Python has: `w` for the one of Windows with no console, `t` for
/// the one without the global lock, `d` for a debug build and `m` for one
/// with `pymalloc` (`python3.12w`, `python3.13t`, `pypy3w`); the `w` may be
/// before the version (the framework build of macOS, `pythonw3.12`), and a
/// debug build may be named by its suffix (`python_d` of Windows,
/// `python3-dbg` of Debian), and so may the Intel-only program of the
/// universal2 Python of macOS (`python3-intel64`, `python3.12-intel64`).
fn versioned_build(key: &str, name: &str) -> bool {
    let key = key
        .strip_suffix("-dbg")
        .or_else(|| key.strip_suffix("_d"))
        .or_else(|| key.strip_suffix("-intel64"))
        .unwrap_or(key)
        .trim_end_matches(['w', 't', 'd', 'm']);
    let Some(rest) = key.strip_prefix(name) else {
        return false;
    };
    let version = rest.strip_prefix('w').unwrap_or(rest);
    version.is_empty()
        || (version.starts_with(|c: char| c.is_ascii_digit())
            && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// Whether `key` is `PyPy`, by any of its names: `pypy` of a version and build
/// (`versioned_build`), and `pypy-c`, its old program.
fn is_pypy(key: &str) -> bool {
    key == "pypy-c" || versioned_build(key, "pypy")
}

/// Whether `key` is `name`, or `name` and a version (`python3.12`,
/// `pypy3.10`, `ipython3`).
fn versioned(key: &str, name: &str) -> bool {
    key.strip_prefix(name).is_some_and(|version| {
        version.is_empty()
            || (version.starts_with(|c: char| c.is_ascii_digit())
                && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
    })
}

/// Whether `key` is the `gem` of `RubyGems`, or one of a version (`gem3.3`,
/// `gem-3.3`), or `jgem`, `JRuby`'s.
pub(crate) fn is_gem(key: &str) -> bool {
    key == "jgem" || versioned(key, "gem") || versioned(key, "gem-")
}

/// Whether `key` is `JRuby` or `TruffleRuby`, or one of a version
/// (`jruby9.4`, `jruby-9.4`, `truffleruby24`, `truffleruby-24.0`), which read
/// `-X` as an option of their own and not as a folder to move to.
pub(crate) fn is_jruby(key: &str) -> bool {
    ["jruby", "truffleruby"].iter().any(|name| {
        versioned(key, name)
            || key
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('-'))
                .is_some_and(|version| versioned(version, ""))
    })
}

/// Whether the interpreter `key` is `CRuby` or one that reads its options and
/// runs its code: `ruby` and a `ruby` of a version (`ruby3.3`, `ruby-3.3`),
/// `rubyw` (Windows' without a console), `jruby`, `truffleruby` and theirs of a
/// version.
pub(crate) fn is_ruby(key: &str) -> bool {
    is_jruby(key)
        || matches!(key, "rubyw" | "rvm-auto-ruby")
        || versioned(key, "ruby")
        || versioned(key, "ruby-")
}

/// Whether `key` loads Ruby libraries by `-r` and `-I`: ruby and its REPLs and
/// templates.
pub(crate) fn loads_ruby_libraries(key: &str) -> bool {
    is_ruby(key) || is_irb(key) || matches!(key, "erb" | "pry")
}

/// Whether `key` is Ruby's REPL: `irb`, and `jirb`, `JRuby`'s.
pub(crate) fn is_irb(key: &str) -> bool {
    matches!(key, "irb" | "jirb")
}

/// Whether the interpreter `key` runs Python, and reads python's options.
pub(crate) fn is_python(key: &str) -> bool {
    key.starts_with("python")
        || is_py_launcher(key)
        || is_pypy(key)
        || ["ipython", "graalpy", "micropython"]
            .iter()
            .any(|name| versioned(key, name))
}

/// Whether `key` is the Python launcher of Windows, `py`, or `pyw`, the one
/// that opens no console.
pub(crate) fn is_py_launcher(key: &str) -> bool {
    matches!(key, "py" | "pyw")
}

/// Whether the interpreter `key` is `ipython` (also `ipython3`), whose
/// own options are not python's.
pub(crate) fn is_ipython(key: &str) -> bool {
    versioned(key, "ipython")
}

/// Whether `key` is ts-node, by any of the names of its programs.
pub(crate) fn is_ts_node(key: &str) -> bool {
    matches!(
        key,
        "ts-node"
            | "ts-node-esm"
            | "ts-node-script"
            | "ts-node-cwd"
            | "ts-node-transpile-only"
            | "ts-script"
    )
}

/// Whether the interpreter `key` is node, or a runner of TypeScript built on
/// it that reads node's options (`tsx`, `ts-node`).
pub(crate) fn is_node(key: &str) -> bool {
    matches!(key, "node" | "nodejs" | "tsx") || is_ts_node(key)
}
