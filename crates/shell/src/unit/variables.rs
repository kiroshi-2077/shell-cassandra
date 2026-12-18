// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The variables the walk of a line knows: what a name holds, which names
//! matter to Ruby, the settings variables and Git's own, and the attributes
//! `declare` gives a variable.

use std::rc::Rc;

use super::Arg;
use crate::inline;
use crate::program::variables::{command_variable, is_command_variable, LIBRARIES};

/// Whether the line giving the variable `name` the value `value` makes the
/// programs it starts load a library first: `name` is one of [`LIBRARIES`],
/// and the value is not empty, or `Arg::Null`.
fn loads_library(name: &str, value: &Arg) -> bool {
    LIBRARIES.contains(&name)
        && !matches!(value, Arg::Null)
        && value.known().is_none_or(|text| !text.trim().is_empty())
}

/// Whether terraform reads the variable `name` as arguments of its command:
/// `TF_CLI_ARGS`, and `TF_CLI_ARGS_<command>` for one command.
pub(crate) fn tf_cli_args(name: &str) -> bool {
    name == "TF_CLI_ARGS" || name.starts_with("TF_CLI_ARGS_")
}

/// Whether npm reads the variable `name` as its `call` setting, the command
/// `npx` and `npm exec` run in place of a program. npm reads the names of
/// its `npm_config_` variables in any case (`NPM_CONFIG_CALL`).
pub(crate) fn npm_call(name: &str) -> bool {
    name.eq_ignore_ascii_case("npm_config_call")
}

/// The variables whose value `psql` runs as a command line: the editor of
/// `\e`, the pager of a long result, and the shell of a bare `\!`.
pub(crate) const PSQL_PROGRAMS: [&str; 7] = [
    "EDITOR",
    "PSQL_EDITOR",
    "VISUAL",
    "PAGER",
    "PSQL_PAGER",
    "PSQL_WATCH_PAGER",
    "SHELL",
];

/// The variable git hands the `-c` settings it was given to a git it starts.
pub(crate) const GIT_CONFIG_PARAMETERS: &str = "GIT_CONFIG_PARAMETERS";

/// The variable that names the folder `git clone` and `git init` copy into
/// the new repository (its hooks with it), unless `--template` does.
pub(crate) const GIT_TEMPLATE_DIR: &str = "GIT_TEMPLATE_DIR";

/// The variable that says how many `GIT_CONFIG_KEY_<n>` and
/// `GIT_CONFIG_VALUE_<n>` pairs git reads.
pub(crate) const GIT_CONFIG_COUNT: &str = "GIT_CONFIG_COUNT";

/// Whether git reads the variable `name` as config given on its command
/// line: `GIT_CONFIG_PARAMETERS`, which is how git hands `-c` to the git it
/// starts, and `GIT_CONFIG_COUNT` with each `GIT_CONFIG_KEY_<n>` and
/// `GIT_CONFIG_VALUE_<n>` below it, `<n>` written as git writes it, in
/// decimal with no leading zero.
pub(crate) fn git_config_variable(name: &str) -> bool {
    let index = |prefix: &str| {
        name.strip_prefix(prefix).is_some_and(|n| {
            !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && (n == "0" || !n.starts_with('0'))
        })
    };
    matches!(name, GIT_CONFIG_PARAMETERS | GIT_CONFIG_COUNT)
        || index("GIT_CONFIG_KEY_")
        || index("GIT_CONFIG_VALUE_")
}

/// What the lists of the variables a program reads held at a point of the
/// walk (see [`Split::variables_mark`]).
pub(crate) struct VariablesMark {
    pub(super) variables: usize,
    pub(super) overflow: (bool, bool),
    pub(super) node_options: usize,
    pub(super) python_path: usize,
    pub(super) zip: crate::zipopt::ZipEnv,
}

/// What a script that runs in this shell set (see [`Split::carry_since`]).
#[derive(Debug, Default)]
pub(super) struct Carried {
    /// Each value with whether the line surely gave it.
    pub(super) variables: Vec<(String, Arg, bool)>,
    /// Whether the script set more of the values Ruby's tools read than are
    /// noted ([`Noted::ruby_overflow`]).
    pub(super) overflow: (bool, bool),
    pub(super) node_options: Vec<Arg>,
    pub(super) python_path: Vec<Arg>,
    pub(super) zip: Option<crate::zipopt::ZipEnv>,
}

impl Carried {
    pub(super) fn is_empty(&self) -> bool {
        self.variables.is_empty()
            && self.node_options.is_empty()
            && self.python_path.is_empty()
            && self.zip.is_none()
            && self.overflow == (false, false)
    }
}

/// The values the line gives the variables a program reads (see
/// [`read_as_arguments`]), as a list each unit keeps as it was where the
/// unit runs. It is persistent: a unit holds the list by a pointer, and
/// noting one more value shares what is there, so a line that sets a
/// variable at every command (`PAGER=a1; git log; PAGER=a2; git log; …`)
/// copies nothing, where a copy at each value made the work grow with the
/// square of the line.
#[derive(Debug, Clone, Default)]
pub(crate) struct Noted(Option<Rc<NotedValue>>);

/// One value of [`Noted`], with the ones noted before it.
#[derive(Debug)]
struct NotedValue {
    name: String,
    value: Arg,
    /// Whether the line surely gave the variable the value: not in a branch,
    /// a subshell, a function body, a loop or after `&&` or `||`, and not as
    /// a command's own (see [`Split::sure`]). An append joins what a variable
    /// holds only when the line surely gave it something to hold.
    sure: bool,
    /// How many values the list holds up to this one.
    len: usize,
    before: Option<Rc<NotedValue>>,
    /// Whether the value is one Ruby's tools read for every program (see
    /// [`matters_to_ruby`]).
    ruby: bool,
    /// The nearest value before this one that is (so a reader of those only
    /// follows them, and is no read of every value).
    ruby_before: Option<Rc<NotedValue>>,
    /// Whether the value makes every program load a library first (see
    /// [`loads_library`]).
    library: bool,
    /// The nearest value before this one that does, so asking for the library
    /// a program loads follows those only, and is no read of every value: a
    /// line of assignments with a command after each asked once for each of
    /// them, and read all that came before.
    library_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one that is, so asking for the config a
    /// program reads follows those only, and is no read of every value: a line
    /// of assignments with a `git` after each asked once for each of them, and
    /// read all that came before.
    settings_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one of a variable that names a command
    /// a program runs (see [`is_command_variable`]), so asking
    /// for those follows them only.
    command_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one of a variable git reads config
    /// from (see [`git_config_variable`]), so asking for those follows them
    /// only.
    git_config_before: Option<Rc<NotedValue>>,
    /// Whether the line set more of those than are noted one by one, up to
    /// this value ([`OVERFLOW_MAIN`], [`OVERFLOW_OTHER`]).
    overflow: u8,
}

/// The line set more values of the variables Ruby's tools read, in the case
/// their names are read in on every machine, than are noted one by one.
pub(super) const OVERFLOW_MAIN: u8 = 1;

/// The same for the names in another case, which a Windows machine reads.
pub(super) const OVERFLOW_OTHER: u8 = 2;

impl NotedValue {
    /// Whether the value is one of [`SETTINGS_VARIABLES`].
    fn is_settings(&self) -> bool {
        SETTINGS_VARIABLES.contains(&self.name.as_str())
    }

    /// Whether the value is of a variable that names a command a program
    /// runs.
    fn is_command(&self) -> bool {
        is_command_variable(&self.name)
    }

    /// Whether the value is of a variable git reads config from.
    fn is_git_config(&self) -> bool {
        git_config_variable(&self.name)
    }
}

impl Drop for NotedValue {
    /// Drop the values before this one in a loop, never by recursion: the
    /// list may be as long as a line has assignments.
    fn drop(&mut self) {
        // Every chain is followed with a stack: a value is in each of them,
        // and a chain dropped by recursion is as deep as it is long.
        let mut stack: Vec<Rc<NotedValue>> = Vec::new();
        let take = |value: &mut NotedValue, stack: &mut Vec<Rc<NotedValue>>| {
            stack.extend(
                [
                    value.before.take(),
                    value.ruby_before.take(),
                    value.library_before.take(),
                    value.settings_before.take(),
                    value.command_before.take(),
                    value.git_config_before.take(),
                ]
                .into_iter()
                .flatten(),
            );
        };
        take(self, &mut stack);
        while let Some(value) = stack.pop() {
            if let Ok(mut value) = Rc::try_unwrap(value) {
                take(&mut value, &mut stack);
            }
        }
    }
}

impl PartialEq for Noted {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.newest_first().eq(other.newest_first())
    }
}

impl Noted {
    /// How many values the list holds.
    pub(crate) fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |value| value.len)
    }

    /// Note one more value, after the others; whether the line `sure`ly
    /// gives it.
    pub(super) fn push(&mut self, name: String, value: Arg, sure: bool) {
        let before = self.0.take();
        let len = before.as_ref().map_or(0, |value| value.len) + 1;
        let ruby_before = match &before {
            Some(last) if last.ruby => Some(Rc::clone(last)),
            Some(last) => last.ruby_before.clone(),
            None => None,
        };
        let library_before = match &before {
            Some(last) if last.library => Some(Rc::clone(last)),
            Some(last) => last.library_before.clone(),
            None => None,
        };
        let settings_before = match &before {
            Some(last) if last.is_settings() => Some(Rc::clone(last)),
            Some(last) => last.settings_before.clone(),
            None => None,
        };
        let command_before = match &before {
            Some(last) if last.is_command() => Some(Rc::clone(last)),
            Some(last) => last.command_before.clone(),
            None => None,
        };
        let git_config_before = match &before {
            Some(last) if last.is_git_config() => Some(Rc::clone(last)),
            Some(last) => last.git_config_before.clone(),
            None => None,
        };
        let overflow = before.as_ref().map_or(0, |value| value.overflow);
        self.0 = Some(Rc::new(NotedValue {
            ruby: matters_to_ruby(&name),
            library: loads_library(&name, &value),
            name,
            value,
            sure,
            len,
            before,
            ruby_before,
            library_before,
            settings_before,
            command_before,
            git_config_before,
            overflow,
        }));
    }

    /// Mark that the line set more of the values Ruby's tools read than are
    /// noted ([`OVERFLOW_MAIN`], [`OVERFLOW_OTHER`]), from here on.
    pub(super) fn mark_ruby_overflow(&mut self, bits: u8) {
        self.push(String::new(), Arg::Known(String::new()), false);
        if let Some(last) = self.0.as_mut().and_then(Rc::get_mut) {
            last.overflow |= bits;
        }
    }

    /// Whether the line set more of the values Ruby's tools read than are
    /// noted, in the names read on every machine, and in the other cases.
    pub(crate) fn ruby_overflow(&self) -> (bool, bool) {
        let bits = self.0.as_ref().map_or(0, |value| value.overflow);
        (bits & OVERFLOW_MAIN != 0, bits & OVERFLOW_OTHER != 0)
    }

    /// Keep the first `len` values.
    pub(super) fn truncate(&mut self, len: usize) {
        while self.len() > len {
            self.0 = self.0.as_ref().and_then(|value| value.before.clone());
        }
    }

    /// Each value with its name, the last noted first.
    pub(crate) fn newest_first(&self) -> impl Iterator<Item = (&String, &Arg)> {
        self.newest_sure_first()
            .map(|(name, value, _)| (name, value))
    }

    /// Each value with its name and whether the line surely gave it, the
    /// last noted first.
    pub(crate) fn newest_sure_first(&self) -> impl Iterator<Item = (&String, &Arg, bool)> {
        std::iter::successors(self.0.as_deref(), |value| value.before.as_deref())
            .map(|value| (&value.name, &value.value, value.sure))
    }

    /// Each value as [`Self::newest_sure_first`] gives it, with the classes of
    /// names the line set more of than are noted up to it ([`OVERFLOW_MAIN`],
    /// [`OVERFLOW_OTHER`]): what a mark with no name stands for.
    pub(super) fn newest_marked_first(&self) -> impl Iterator<Item = (&String, &Arg, u8)> {
        std::iter::successors(self.0.as_deref(), |value| value.before.as_deref())
            .map(|value| (&value.name, &value.value, value.overflow))
    }

    /// The value the line last gave one of the variables that make a program
    /// load a library first, and that loads one (see
    /// [`loads_library`]): found by following those values
    /// only, so the cost of asking is not the length of the list.
    pub(crate) fn loaded_library(&self) -> Option<&Arg> {
        let last = self.0.as_deref()?;
        let found = if last.library {
            last
        } else {
            last.library_before.as_deref()?
        };
        Some(&found.value)
    }

    /// The values of the variables Ruby's tools read for every program (the
    /// loaders, `BUNDLE_GEMFILE`, `LOCATION`), in the order the line gave
    /// them: at most as many as a line may note one by one
    /// ([`MOST_RUBY_VALUES`]), so the cost of asking is that, not the length
    /// of the list.
    pub(crate) fn ruby_values(&self) -> Vec<(&String, &Arg)> {
        let first = self.0.as_deref().and_then(|last| {
            if last.ruby {
                Some(last)
            } else {
                last.ruby_before.as_deref()
            }
        });
        let mut values: Vec<(&String, &Arg)> =
            std::iter::successors(first, |value| value.ruby_before.as_deref())
                .map(|value| (&value.name, &value.value))
                .collect();
        values.reverse();
        values
    }

    /// The values of the variables that name a command a program runs (see
    /// [`is_command_variable`]), with their names, the last
    /// noted first: found by following those values only, so the cost of
    /// asking is the values read, not the length of the list.
    pub(crate) fn commands_newest_first(&self) -> impl Iterator<Item = (&String, &Arg)> {
        let first = self.0.as_deref().and_then(|last| {
            if last.is_command() {
                Some(last)
            } else {
                last.command_before.as_deref()
            }
        });
        std::iter::successors(first, |value| value.command_before.as_deref())
            .map(|value| (&value.name, &value.value))
    }

    /// Each value with its name, in the order the line gave them.
    pub(crate) fn iter(&self) -> std::vec::IntoIter<(&String, &Arg)> {
        let mut values: Vec<(&String, &Arg)> = self.newest_first().collect();
        values.reverse();
        values.into_iter()
    }
}

/// Whether the variable `name` is one Ruby's tools read for every program,
/// whatever it is: a loader, `BUNDLE_GEMFILE` or `LOCATION`.
pub(crate) fn matters_to_ruby(name: &str) -> bool {
    ruby_loader(name, true).is_some()
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
}

/// Whether a program reads the variable `name` as arguments or a command
/// line of its own: terraform's [`tf_cli_args`], npm's [`npm_call`], the
/// editor, pager and shell `psql` runs ([`PSQL_PROGRAMS`]), the config git
/// reads from its environment ([`git_config_variable`]), the folder it copies
/// into a repository it makes (`GIT_TEMPLATE_DIR`), and the commands
/// other programs run that a variable names (`GIT_SSH_COMMAND`,
/// `LESSOPEN`; see [`is_command_variable`]). The line's
/// values of these are noted where it sets them (see
/// [`ProgramEnv::argument_variables`]).
pub(crate) fn read_as_arguments(name: &str) -> bool {
    SETTINGS_VARIABLES.contains(&name)
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
        || ruby_loader(name, true).is_some()
        || tf_cli_args(name)
        || npm_call(name)
        || PSQL_PROGRAMS.contains(&name)
        || git_config_variable(name)
        || name == GIT_TEMPLATE_DIR
        || is_command_variable(name)
}

/// Whether the variable `name` holds one path (a file, or a folder) that a
/// program reads, and not a list of options or a command: a value appended
/// to it (`NAME+=x`) that the line did not set before joins what the
/// variable already holds, which the guard cannot see, so what the path is
/// is only known when it runs. The variables Ruby's tools read for a path,
/// `BUNDLE_GEMFILE` and `LOCATION` among them, those that name a file a
/// download tool reads, the files a shell runs first (`BASH_ENV`, `ENV`), and
/// the template folder git copies into a repository it makes.
pub(crate) fn names_one_path(name: &str) -> bool {
    SETTINGS_VARIABLES.contains(&name)
        || matches!(name, "BASH_ENV" | "ENV" | GIT_TEMPLATE_DIR)
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
        || ruby_loader(name, true).is_some_and(|loader| !is_option_loader(loader))
}

/// Whether the variable `name` holds a command line (or the program of one)
/// that a program runs: npm's [`npm_call`], the editor, pager and shell
/// `psql` runs ([`PSQL_PROGRAMS`]), and the commands other programs run that
/// a variable names (`GIT_SSH_COMMAND`, `LESSOPEN`), but not the libraries a
/// loader loads.
pub(crate) fn holds_command_line(name: &str) -> bool {
    npm_call(name)
        || PSQL_PROGRAMS.contains(&name)
        || (is_command_variable(name)
            && !matches!(name, "LD_PRELOAD" | "LD_AUDIT" | "DYLD_INSERT_LIBRARIES"))
}

/// The variables that name a file of options a download tool reads, or the
/// folder it looks for one in: wget's `WGETRC` and `SYSTEM_WGETRC` (and
/// wget2's `WGET2RC` and `SYSTEM_WGET2RC`), cargo's `CARGO_HOME`, the
/// folders of curl's `.curlrc` and `curlrc` (`CURL_HOME`, `XDG_CONFIG_HOME`,
/// and on Windows `USERPROFILE` and `APPDATA`), and the home directory both
/// look in (`HOME`), and the files of config git reads (`GIT_CONFIG_GLOBAL`,
/// `GIT_CONFIG_SYSTEM` and the older `GIT_CONFIG`), which it looks for in
/// those two folders as well; and the places git works at, whose config it
/// reads and whose programs it runs (`GIT_DIR`, `GIT_WORK_TREE`,
/// `GIT_EXEC_PATH`).
pub(crate) const SETTINGS_VARIABLES: [&str; 16] = [
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_EXEC_PATH",
    "WGETRC",
    "SYSTEM_WGETRC",
    "WGET2RC",
    "SYSTEM_WGET2RC",
    "CARGO_HOME",
    "CURL_HOME",
    "XDG_CONFIG_HOME",
    "HOME",
    "USERPROFILE",
    "APPDATA",
];

/// The value `value` of `name` as a word the shell may have left as it was
/// gives it: a `~` it starts with is a folder of that name where the program
/// runs (`./~/x`) when `name` is one of [`SETTINGS_VARIABLES`], so that a
/// value spelled from the home directory (`~/x`) is only one the walk saw the
/// shell expand (an unquoted `~`, `$HOME`, `$env:USERPROFILE`,
/// `%USERPROFILE%`).
pub(crate) fn literal_settings_tilde(name: &str, value: &str) -> Arg {
    if value.starts_with('~') && SETTINGS_VARIABLES.contains(&name) {
        Arg::Known(format!("./{value}"))
    } else {
        Arg::Known(value.to_string())
    }
}

/// A value of one of [`SETTINGS_VARIABLES`] that a command's own assignment
/// in front of git writes from the folder the line is in (`HOME=$PWD git`,
/// `GIT_CONFIG_GLOBAL=${PWD}/gitconfig git`, `~+`, `$(pwd)`), `value` as the
/// walk read it (`.`, `./gitconfig`) and `written` as the assignment
/// `NAME=value` was written. The shell that starts git expands it to the
/// folder the command runs in, an absolute path, wherever git moves to; a
/// relative `.` is not that, so the value is kept as a template whose text is
/// the path and whose source is the `$PWD` it was written from
/// ([`written_from_pwd`] tells one). Any other way a value comes to git
/// (`export`, `env`, `sudo`, an inline shell, cmd's `%CD%`) is a relative
/// value, only known when it runs, as any relative path is.
pub(crate) fn from_pwd(name: &str, value: Arg, written: &str) -> Arg {
    let source = written.split_once('=').map_or(written, |(_, value)| value);
    let unquoted = source.trim_matches('"');
    let text = match &value {
        Arg::Known(text) => text.as_str(),
        // The folder as `$(pwd)` prints it. A function or an alias of the
        // name may print any folder, and one the line defines after this
        // (a function called later, a loop, a trap) is one too: that is told
        // where the value is judged, after the whole line.
        other if matches!(other.text().trim_matches('"'), "$(pwd)" | "`pwd`") => ".",
        _ => return value,
    };
    if SETTINGS_VARIABLES.contains(&name)
        && ["$PWD", "${PWD}", "~+", "$(pwd)", "`pwd`"]
            .iter()
            .any(|folder| unquoted.starts_with(folder))
        && !text.contains(['$', '`'])
        && (text == "." || text.starts_with("./"))
    {
        return Arg::Template {
            text: text.to_string(),
            source: source.into(),
            runs: false,
        };
    }
    value
}

/// Whether a template of the text `text` and the source `source` is a value
/// [`from_pwd`] kept: a path from the folder the command runs in, with no
/// expansion left in it.
pub(crate) fn written_from_pwd(text: &str, source: &str) -> bool {
    let unquoted = source.trim_matches('"');
    (text == "." || text.starts_with("./"))
        && !text.contains(['$', '`'])
        && ["$PWD", "${PWD}", "~+", "$(pwd)", "`pwd`"]
            .iter()
            .any(|folder| unquoted.starts_with(folder))
}

/// Whether `value` is one the readers of a variable's values count whole: it
/// is only known when it runs, and so is any other of its name. A value
/// written from the command's folder is a place the readers judge, so one that
/// follows it is another value, not one more of the same.
pub(super) fn unread(value: &Arg) -> bool {
    value.known().is_none()
        && !matches!(value, Arg::Template { text, source, runs: false }
            if written_from_pwd(text, source))
}

/// The variables Ruby and its tools, and Perl, load code through: `RUBYOPT`
/// and `RAKEOPT` hold options (`-r` loads a file first), `RUBYLIB`,
/// `GEM_HOME`, `GEM_PATH`, `BUNDLE_PATH`, `BUNDLE_APP_CONFIG` and
/// `BUNDLE_SETTINGS` say where the code it requires is; Perl's `PERL5OPT` is
/// options (`-M` loads a module first), `PERL5DB` the code the debugger runs,
/// `PERL5LIB` and `PERLLIB` the folders it looks for modules in. The name is matched in any case where
/// `any_case` (a Windows shell, or a Windows machine, reads the names of
/// variables so), and as written otherwise.
pub(crate) fn ruby_loader(name: &str, any_case: bool) -> Option<&'static str> {
    RUBY_LOADERS
        .into_iter()
        .find(|loader| {
            if any_case {
                loader.eq_ignore_ascii_case(name)
            } else {
                *loader == name
            }
        })
        .or_else(|| version_manager(name, any_case).then_some(VERSION_MANAGER))
}

/// What [`ruby_loader`] says of a variable a version manager reads.
pub(crate) const VERSION_MANAGER: &str = "VERSION_MANAGER";

/// Whether `name` is a variable a version manager reads to pick the
/// interpreter its shims run, the folders it looks in and the hooks it runs:
/// those of `rbenv`, `pyenv`, `nodenv`, `goenv`, `asdf` and `mise`, each
/// with the prefix its variables share, and `SDKMAN_DIR` and `NVM_DIR`. A
/// program on the `PATH` may be one of their shims, which runs what the
/// variables name, so they are read as the variables Ruby loads code through
/// are: for every program.
fn version_manager(name: &str, any_case: bool) -> bool {
    const PREFIXES: [&str; 6] = ["RBENV_", "PYENV_", "NODENV_", "GOENV_", "ASDF_", "MISE_"];
    const NAMES: [&str; 3] = ["SDKMAN_DIR", "SDKMAN_CANDIDATES_DIR", "NVM_DIR"];
    let starts = |prefix: &str| {
        name.get(..prefix.len()).is_some_and(|head| {
            if any_case {
                head.eq_ignore_ascii_case(prefix)
            } else {
                head == prefix
            }
        })
    };
    PREFIXES.iter().any(|prefix| starts(prefix))
        || NAMES.iter().any(|full| {
            if any_case {
                full.eq_ignore_ascii_case(name)
            } else {
                *full == name
            }
        })
}

/// The most values of the variables Ruby loads code through (and of
/// `BUNDLE_GEMFILE` and `LOCATION`) a line notes one by one, the most bytes
/// they hold together, the most parts (of a list of paths, or words and list
/// parts of options) one holds and all of them hold, and the most of those
/// that are a project's file
/// (`BUNDLE_GEMFILE`, `RUBYGEMS_GEMDEPS`, `LOCATION`), which a unit judges
/// once each: each is read for every command after it. The names in another
/// case have fewer.
pub(super) const MOST_RUBY_VALUES: usize = 12;

pub(super) const MOST_RUBY_BYTES: usize = 512;

pub(super) const MOST_RUBY_PARTS: usize = 16;

pub(super) const MOST_RUBY_PARTS_IN_ALL: usize = 32;

pub(super) const MOST_RUBY_PROJECTS: usize = 8;

pub(super) const MOST_OTHER_VALUES: usize = 4;

pub(super) const MOST_OTHER_BYTES: usize = 256;

/// The most values of one variable an append (`NAME+=x`) is joined to: the
/// newest ones; a variable the line gave more is joined to those and the
/// append is also only known when it runs.
pub(super) const MOST_JOINED: usize = 8;

/// A value of a variable Ruby loads code through, with its name.
pub(super) type RubyValue = (String, Arg);

/// How many of the values a line gave in a loop or a trap are looked through
/// for those Ruby loads code through; past it, one is only known when it runs.
pub(super) const MOST_LOOKED_AT: usize = 256;

/// How many distinct values the grants of a line (those of its loops, traps
/// and actions that run later) are looked through for; past it, a grant is
/// given a value only known when it runs.
pub(super) const MOST_GRANTED: usize = 32;

/// How many values of any variable an append may look through, for each value
/// the line noted before it, to find the ones its variable holds: a line of
/// appends does not look back through every value of the line at each, so the
/// work is linear in the line. An append looks back to the newest value its
/// variable surely holds, so only a line that gave it none (or the same few
/// values over and over, past the credit) goes back further; past the credit,
/// there may be more than it joins.
pub(super) const SCANNED_PER_VALUE: usize = 64;

/// The parts the readers judge of the value `text` of the variable `name`:
/// the words of the options of `RUBYOPT` and the like, and the parts of each
/// list they hold (`-Ia:b`), and the parts of a list of paths. A list is
/// split at `;` or at `:`, so the larger count is taken: a drive's colon
/// makes more parts than there are, which only errs to count.
pub(super) fn ruby_parts(name: &str, text: &str) -> usize {
    let lists = text.matches(';').count().max(text.matches(':').count());
    match ruby_loader(name, true) {
        Some(loader) if is_option_loader(loader) => {
            // The places a pattern of rspec's expands to (`-P 'a{b,c}'`) are
            // each judged for every command, as the words are.
            let places = if reads_patterns(loader) {
                pattern_places(text)
            } else {
                0
            };
            text.split_whitespace()
                .count()
                .saturating_add(lists)
                .saturating_add(places)
        }
        Some(_) => lists + 1,
        None => 0,
    }
}

/// Whether the options of the loader `loader` hold patterns of files (rspec's
/// and rubocop's, and rake's test task's, which hands them to rspec's
/// reader), whose brace groups are expanded to paths.
fn reads_patterns(loader: &str) -> bool {
    matches!(
        loader,
        "SPEC_OPTS" | "RUBOCOP_OPTS" | "TESTOPTS" | "TESTOPT" | "TEST_OPTS" | "TEST_OPT"
    )
}

/// Whether `source` writes the folder the line is in: `$PWD`, `${PWD}`, `~+`,
/// `$(pwd)`, cmd's `%CD%` (with the carets cmd takes off among it).
pub(super) fn writes_folder(source: &str) -> bool {
    let lower = source.to_ascii_lowercase().replace('^', "");
    ["$pwd", "${pwd}", "~+", "$(pwd)", "`pwd`", "%cd%"]
        .iter()
        .any(|folder| lower.contains(folder))
}

/// Whether `name` is one Ruby's tools read, as it is spelled on every machine.
pub(super) fn is_ruby_name(name: &str) -> bool {
    ruby_loader(name, false).is_some() || name == "BUNDLE_GEMFILE" || name == "LOCATION"
}

/// Whether the loader `loader` of [`ruby_loader`] holds a list of options
/// (a word of them may load code) and not one path or a list of folders.
pub(crate) fn is_option_loader(loader: &str) -> bool {
    OPTION_LOADERS.contains(&loader)
}

/// The loaders of [`RUBY_LOADERS`] that hold options (or, for `PERL5DB`, code):
/// Perl's, Ruby's, `JRuby`'s and
/// `TruffleRuby`'s, rake's, the ones rspec and rake's test task hand a test
/// run (`SPEC_OPTS`, `TESTOPTS`), the ones rubocop reads as more arguments
/// (`RUBOCOP_OPTS`), and the JVM's (`JAVA_TOOL_OPTIONS` of every
/// JVM, `JDK_JAVA_OPTIONS` of `java`, `JAVA_OPTS` of the scripts that start
/// one, `JRuby`'s among them).
const OPTION_LOADERS: [&str; 16] = [
    "PERL5OPT",
    "PERL5DB",
    "RUBYOPT",
    "JRUBY_OPTS",
    "TRUFFLERUBYOPT",
    "RAKEOPT",
    "SPEC_OPTS",
    "RUBOCOP_OPTS",
    "TESTOPTS",
    "TESTOPT",
    "TEST_OPTS",
    "TEST_OPT",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "JAVA_OPTS",
];

/// The names of [`ruby_loader`].
const RUBY_LOADERS: [&str; 37] = [
    "PERL5OPT",
    "PERL5DB",
    "PERL5LIB",
    "PERLLIB",
    "RUBYOPT",
    "JRUBY_OPTS",
    "TRUFFLERUBYOPT",
    "RAKEOPT",
    "SPEC_OPTS",
    "RUBOCOP_OPTS",
    "TESTOPTS",
    "TESTOPT",
    "TEST_OPTS",
    "TEST_OPT",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "JAVA_OPTS",
    "JAVACMD",
    "IRBRC",
    "PRYRC",
    "BUNDLE_USER_PLUGIN",
    "RAKE_SYSTEM",
    "RUBY_BUILD_DEFINITIONS",
    "TEST",
    "SPEC",
    "RUBYLIB",
    "GEM_HOME",
    "GEM_PATH",
    "BUNDLE_PATH",
    "BUNDLE_APP_CONFIG",
    "BUNDLE_SETTINGS",
    "RUBYPATH",
    "BUNDLE_USER_CONFIG",
    "BUNDLE_USER_HOME",
    "RUBYGEMS_GEMDEPS",
    "GEMRC",
];

/// The name a program reads, when `name` is one of [`read_as_arguments`]'s
/// written in any case, as Windows reads the names of variables
/// (`$env:tf_cli_args_APPLY` is `TF_CLI_ARGS_apply`, `$env:NPM_CONFIG_CALL`
/// is `npm_config_call`, `$env:git_config_count` is `GIT_CONFIG_COUNT`,
/// `$env:git_ssh_command` is `GIT_SSH_COMMAND`, `set pager=…` is `PAGER`).
pub(crate) fn argument_variable(name: &str) -> Option<String> {
    if name.eq_ignore_ascii_case("BUNDLE_GEMFILE") {
        return Some("BUNDLE_GEMFILE".to_string());
    }
    if name.eq_ignore_ascii_case("LOCATION") {
        return Some("LOCATION".to_string());
    }
    if let Some(loader) = ruby_loader(name, true) {
        // A version manager's variables are many: the name is the one read.
        return Some(if loader == VERSION_MANAGER {
            name.to_ascii_uppercase()
        } else {
            loader.to_string()
        });
    }
    if npm_call(name) {
        return Some("npm_config_call".to_string());
    }
    if let Some(program) = PSQL_PROGRAMS
        .iter()
        .copied()
        .find(|program| program.eq_ignore_ascii_case(name))
        .or_else(|| command_variable(name))
    {
        return Some(program.to_string());
    }
    let upper = name.to_ascii_uppercase();
    if upper == "TF_CLI_ARGS"
        || git_config_variable(&upper)
        || upper == GIT_TEMPLATE_DIR
        || SETTINGS_VARIABLES.contains(&upper.as_str())
    {
        return Some(upper);
    }
    let command = upper.strip_prefix("TF_CLI_ARGS_")?;
    Some(format!("TF_CLI_ARGS_{}", command.to_ascii_lowercase()))
}

/// Everything a line was split into.
/// The values `NODE_OPTIONS` is given for the program being added, in the
/// order the line gives them, with where the first that loads a module is
/// (see [`inline::preloads`]) as each was added: asked for every program the
/// line starts, that is a lookup, not a read of every value.
#[derive(Debug, Default)]
pub(crate) struct NodeOptions {
    values: Vec<Arg>,
    /// For each value, the first of the values up to it that loads a module.
    preloads: Vec<Option<usize>>,
}

impl NodeOptions {
    /// Note one more value. One only known when it runs right after
    /// another is not noted again: what reads them asks whether any is,
    /// and noting each would grow the list for every unit that sets one.
    pub(crate) fn push(&mut self, value: Arg) {
        if value.known().is_none()
            && self
                .values
                .last()
                .is_some_and(|last| last.known().is_none())
        {
            return;
        }
        let first = self
            .preloads
            .last()
            .copied()
            .flatten()
            .or_else(|| inline::preloads(&value).then_some(self.values.len()));
        self.values.push(value);
        self.preloads.push(first);
    }

    pub(crate) fn extend(&mut self, values: impl IntoIterator<Item = Arg>) {
        for value in values {
            self.push(value);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        self.values.truncate(len);
        self.preloads.truncate(len);
    }

    pub(crate) fn values(&self) -> &[Arg] {
        &self.values
    }

    /// The first value that loads a module before any script node runs.
    pub(crate) fn preload(&self) -> Option<&Arg> {
        self.preloads
            .last()
            .copied()
            .flatten()
            .and_then(|at| self.values.get(at))
    }
}

/// What the attributes of `declare` may make of the values a variable is
/// given.
#[derive(Debug, Clone, Copy, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each attribute is a separate fact `declare` gives a variable"
)]
pub(crate) struct Attributes {
    /// `-l`: the value is lowered.
    pub(crate) lower: bool,
    /// `-u`: the value is raised.
    pub(crate) upper: bool,
    /// `-i`, `-A`, `-c` and `-n`, or an option only known when it runs:
    /// the value is another one, only known when it runs.
    pub(crate) other: bool,
    /// `-n`: the variable is another name for the one it is given, and an
    /// assignment to it names that one.
    pub(crate) reference: bool,
}

impl Attributes {
    /// Both of the attributes.
    pub(super) fn with(self, other: Self) -> Self {
        Self {
            lower: self.lower || other.lower,
            upper: self.upper || other.upper,
            other: self.other || other.other,
            reference: self.reference || other.reference,
        }
    }
}

/// Count the upper bound of paths a comma/brace pattern expands to in one pass
/// without expanding anything.
fn pattern_places(text: &str) -> usize {
    let mut frames = vec![(0usize, 1usize, false)];
    let fold = |frames: &mut Vec<(usize, usize, bool)>| {
        let (sum, product, _) = frames.pop().unwrap_or_default();
        if let Some((_, outer, grouped)) = frames.last_mut() {
            *outer = outer.saturating_mul(sum.saturating_add(product));
            *grouped = true;
        }
    };
    for c in text.chars() {
        match c {
            '{' => frames.push((0, 1, false)),
            '}' if frames.len() > 1 => fold(&mut frames),
            ',' | ' ' | '\t' | '\n' | '\r' => {
                let inside = frames.len() > 1;
                if let Some((sum, product, grouped)) = frames.last_mut() {
                    if c == ',' {
                        *sum = sum.saturating_add(*product);
                        (*product, *grouped) = (1, !inside);
                    } else if !inside {
                        if *grouped {
                            *sum = sum.saturating_add(*product);
                        }
                        (*product, *grouped) = (1, false);
                    }
                }
            }
            _ => {}
        }
    }
    while frames.len() > 1 {
        fold(&mut frames);
    }
    frames.first().map_or(0, |(sum, product, grouped)| {
        sum.saturating_add(if *grouped { *product } else { 0 })
    })
}

#[cfg(test)]
mod tests {
    use super::pattern_places;

    #[test]
    fn pattern_places_counts_brace_and_comma_combinations() {
        for (word, places) in [
            ("a,b,c", 3),
            ("a{b,c},d", 3),
            ("a{b,c},d{e,f},g", 5),
            ("{a,b}{c,d,e},f", 7),
            ("{a,{b,c}}x,", 4),
            (",,", 3),
            ("a,b{c}", 2),
            ("{a,b}{c,d}", 4),
            ("spec/a,spec/b", 2),
        ] {
            assert_eq!(pattern_places(word), places, "{word}");
        }
    }
}
