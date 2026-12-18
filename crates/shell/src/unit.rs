// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! A command line split into units, one per program it runs, whichever
//! grammar split it; and the helpers that read a unit's arguments.

use std::collections::HashMap;
use std::rc::Rc;

use crate::startup::Startup;
use crate::Shell;

mod args;
mod facts;
mod limits;
mod locations;
mod options;
mod parse;
mod split;
mod variables;
mod walk;

pub(crate) use facts::{Acts, Form, ReadAs, Standing};

pub(crate) use args::{
    could_be, flagged, has_switch, is_switch, long_named, may_be_option, may_split, operands,
    operands_clustered, operands_split, option_start, plain, switch_names, switch_value,
    unknown_attached, unknown_joined, unknown_start, unread_option, written_option, Flagged,
};
#[cfg(feature = "inline")]
pub(crate) use limits::MAX_LEVELS_ABOVE_CODE;
pub(crate) use limits::{Recovery, MAX_ALIAS_WORDS, MAX_DEPTH, MAX_LEN, MAX_TREE_DEPTH};
pub(crate) use locations::{moves_to, Dir};
use locations::{others, same_folder, Folders};
pub(crate) use options::{
    after_getopt, after_options, has_flag, option_values, OptionArgs, OptionSpec,
};
#[cfg(test)]
pub(crate) use parse::split;
#[cfg(feature = "inline")]
pub(crate) use parse::within_limits;
pub(crate) use parse::{
    for_each_node, for_each_node_until, not_read_in_full, parse, parse_unreported, read_again,
    read_from_variable, read_variable_command, script, script_in, split_on, text,
};
pub(crate) use split::{
    Added, Binding, Exit, Link, List, OpensBefore, Place, ReadingShell, RepeatBody, Split,
};
pub(crate) use variables::{
    argument_variable, from_pwd, literal_settings_tilde, names_one_path, npm_call,
    read_as_arguments, Attributes, Noted, VariablesMark, GIT_CONFIG_PARAMETERS, SETTINGS_VARIABLES,
};
pub(crate) use walk::{AliasCommands, Defining, Flag, Hidden, OpensFrom};

/// One argument as the program receives it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Arg {
    /// Its value is in the text: `target`, `~/x`, `"a b"`.
    Known(String),
    /// Only known when it runs (`$VAR`, `$(…)`, `%X%`): its source text.
    Unknown(String),
    /// A string known except for the expansions in it, which stand as they
    /// are written: `"rm -rf $d"` is the text `rm -rf $d` and `"$x"` is
    /// `$x`. Not a value, but its text can be read as a script, whose own
    /// grammar then finds what it expands.
    Template {
        /// The text, with each expansion as written.
        text: String,
        /// The argument as written, quotes and all. A boxed `str`, not a
        /// `String`, so that with `runs` an `Arg` stays the size of two
        /// strings: the walk of a deeply nested line holds many on the
        /// stack, and a bigger one overflows it before the depth limit.
        source: Box<str>,
        /// Whether an expansion in it runs a command (`$(…)`, a backtick):
        /// it prints what it likes, where a variable stands for a value.
        runs: bool,
    },
    /// What the previous stage of its pipeline hands it: `xargs`, a
    /// cmdlet's pipeline input, `$_`.
    Input,
    /// PowerShell's `$null`, the null value: handed to a file parameter it is
    /// the null device, or no value at all. Its own form, since no quoted
    /// literal (`'$null'`, a file named that) is it; in cmd it is a file name,
    /// and in a POSIX shell the variable `null`.
    Null,
}

impl Arg {
    pub(crate) fn known(&self) -> Option<&str> {
        match self {
            Self::Known(text) => Some(text),
            Self::Unknown(_) | Self::Template { .. } | Self::Input | Self::Null => None,
        }
    }

    /// Whether the value is only known when it runs, however much of its
    /// text is readable.
    pub(crate) fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown(_) | Self::Template { .. })
    }

    /// The value, or the source text of what is only known when it runs.
    pub(crate) fn text(&self) -> &str {
        match self {
            Self::Known(text) | Self::Unknown(text) => text,
            Self::Template { source, .. } => source,
            Self::Input => "<input>",
            Self::Null => "$null",
        }
    }
}

/// Where a unit sits in a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stage {
    pub(crate) pipeline: usize,
    pub(crate) index: usize,
}

/// What a unit reads its commands from, when it is a shell or an
/// interpreter that reads them from its input rather than an argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reads {
    Nothing,
    /// A shell reading commands from its input.
    Shell,
    /// A language interpreter reading code from its input.
    Interpreter,
}

/// One program the line runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Unit {
    /// The shell whose syntax its arguments are in.
    pub(crate) shell: Shell,
    pub(crate) program: Arg,
    pub(crate) args: Vec<Arg>,
    /// Which of `args` read as a `NAME=value` assignment but are not written
    /// as one (`'X'=v`, `"X"=v`, `X\=v`, `{X,Y}=v`): the shell takes such a
    /// word for the program, not for an assignment. Set where the words are
    /// read, in step with `args`; empty when none is known to be, or when
    /// `args` was changed since (see [`Unit::lookalike`]). A `time` written
    /// quoted or escaped (`'time'`, `\time`) is marked too: it is the
    /// program, not the shell's word.
    pub(crate) lookalikes: Vec<bool>,
    /// What shape the unit's program word has.
    pub(crate) form: Form,
    /// The wrappers taken off in front of it, by name: `sudo`, `env`.
    pub(crate) wrappers: Vec<String>,
    pub(crate) stage: Option<Stage>,
    pub(crate) reads: Reads,
    /// What a here-document or here-string hands the program as its input:
    /// the text, when it is plain text, and an unknown when the input is
    /// read from a file or the text is only known when it runs. `None` for
    /// a program whose input is not redirected.
    pub(crate) stdin: Option<Arg>,
    /// Where an earlier `cd` in the line moved to, when one did: relative
    /// paths resolve from there.
    pub(crate) dir: Dir,
    /// The other folders the line may be in when it runs, because a `cd`
    /// before it may not have run (see [`Locations::elsewhere`]): a script it
    /// runs may be the file of that name in any of them.
    pub(crate) elsewhere: Vec<Dir>,
    /// The folders the line is still in when a plain `cd` before it failed
    /// (see [`Locations::stayed`]): a script it runs may be the file of that
    /// name in any of them.
    pub(crate) stayed: Vec<Dir>,
    /// The folders a loop or a function body it sits in may run it again
    /// from (see [`Split::end_body`]), empty when none may: a pass of the
    /// loop after the first starts where the last left the line, and a call
    /// where the line is when it is made. A folder only known when it runs
    /// is always among them, with the ones the walk knows: where each call
    /// is made, where the line ends for a zsh `TRAP…` function, and where
    /// the body of a loop ends. Its paths are judged from each of them too
    /// (see [`Unit::again`]).
    pub(crate) rerun: Folders,
    /// What the line was like where the unit stands.
    pub(crate) standing: Standing,
    /// The files `BASH_ENV` names for this unit alone (`BASH_ENV=f cmd`,
    /// `env BASH_ENV=f cmd`): a bash it starts runs each before its own
    /// script. The files the line sets for every shell it starts are in
    /// [`ProgramEnv::startup`] (see [`crate::startup`]).
    pub(crate) startup: Rc<Vec<Startup>>,
    /// What running the unit does beyond what its words say.
    pub(crate) acts: Acts,
    /// The `Get-Process` listings written inside the arguments of a
    /// `Stop-Process` (`-InputObject (Get-Process)`), which it stops.
    pub(crate) listings: Vec<Listing>,
    /// Whether a value given to a `Stop-Process` in a `ForEach-Object` block
    /// is built on `$_` into something other than the item or one of its
    /// own members (`$_.Parent`, `$_ + 1`): not the processes the pipeline
    /// hands it.
    pub(crate) unread_item: bool,
    /// For a `Stop-Process`, whether each argument holds a `Get-Process`
    /// listing, which the listing rules judge (`-Id (Get-Process node).Id`):
    /// in step with `args`, and empty for any other unit, or one that
    /// lost them, in which no argument counts as read this way.
    pub(crate) listed: Vec<bool>,
    /// For a PowerShell unit the walk reads, whether each argument goes on
    /// the comma list of the one before it (`Set-Content a,b x`: `b`), in
    /// step with `args`; empty for any other unit. A cmdlet is handed the
    /// items of a list as one argument, which the words alone cannot show:
    /// see [`Unit::list`].
    pub(crate) joined: Vec<bool>,
    /// The values the line gives the variables a program reads as its own
    /// arguments where it runs, by name (see
    /// [`ProgramEnv::argument_variables`]):
    /// `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>`, which terraform reads as
    /// arguments of its command, `npm_config_call`, the command `npx`
    /// runs, the editor, pager and shell `psql` runs (`PAGER`), the config
    /// git reads from its environment (`GIT_CONFIG_PARAMETERS`), and the
    /// `Gemfile` bundler sets up (`BUNDLE_GEMFILE`).
    /// Shared with the line's, so a long value is not copied for each
    /// program.
    pub(crate) argument_variables: Noted,
    /// How many levels deep the script it came from is nested: `0` for the
    /// line itself, one more for each `bash -c`, `eval` or `cmd /c`, and one
    /// more for a part of the line the grammar reads again (what follows the
    /// `&&` in cmd's `set X=1 && del y`, the stage after PowerShell's `--%`).
    /// It is what the depth limit counts.
    pub(crate) depth: usize,
    /// How the walk came to read the unit.
    pub(crate) read_as: ReadAs,
}

/// A `Get-Process` written inside an argument: its own arguments, and what
/// follows it before the value is used.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Listing {
    pub(crate) args: Vec<Arg>,
    pub(crate) between: Vec<Between>,
}

/// A stage between a `Get-Process` listing and the `Stop-Process` it feeds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Between {
    /// `Where-Object`, with its arguments (a block that is a simple
    /// comparison is read into `Name -eq value`).
    Where(Vec<Arg>),
    /// `Sort-Object`, and a `Select-Object` that only picks (see
    /// [`Between::select`]): some of the same processes.
    Narrows,
    /// Anything else, which may hand on processes the listing did not.
    Other,
}

impl Between {
    /// A `Select-Object` stage given `args`: it keeps some of the same
    /// processes, unless it is given `-ExpandProperty` (any prefix of three
    /// letters or more, written `-exp` or `-exp:Parent`) or a calculated
    /// property (a hashtable or a script block), which hand on other
    /// objects, such as a process's parent.
    pub(crate) fn select(args: &[Arg]) -> Self {
        let hands_on = args.iter().any(|arg| {
            let text = arg.text().trim_start();
            if matches!(arg, Arg::Known(_)) {
                let name = text
                    .strip_prefix('-')
                    .and_then(|name| name.split(':').next());
                name.is_some_and(|name| {
                    name.len() >= 3 && "expandproperty".starts_with(&name.to_ascii_lowercase())
                })
            } else {
                text.starts_with("@{") || text.starts_with('{')
            }
        });
        if hands_on {
            Self::Other
        } else {
            Self::Narrows
        }
    }
}

impl Unit {
    pub(crate) fn new(shell: Shell, program: Arg, args: Vec<Arg>, stage: Option<Stage>) -> Self {
        Self {
            shell,
            standing: Standing::default(),
            read_as: ReadAs::default(),
            form: Form::default(),
            acts: Acts::default(),
            program,
            args,
            lookalikes: Vec::new(),
            wrappers: Vec::new(),
            stage,
            reads: Reads::Nothing,
            stdin: None,
            dir: None,
            elsewhere: Vec::new(),
            stayed: Vec::new(),
            rerun: Rc::default(),
            startup: Rc::default(),
            listings: Vec::new(),
            unread_item: false,
            listed: Vec::new(),
            joined: Vec::new(),
            argument_variables: Noted::default(),
            depth: 0,
        }
    }

    /// Whether the argument at `at` reads as a `NAME=value` assignment but
    /// is not written as one (see [`Unit::lookalikes`]): the program, where
    /// a word that starts a command of its own steps over assignments.
    pub(crate) fn lookalike(&self, at: usize) -> bool {
        self.lookalikes.len() == self.args.len() && self.lookalikes.get(at).copied() == Some(true)
    }

    /// [`Unit::lookalikes`] of what is left of the unit when its first
    /// `start` arguments come off and the one at `start` is the program.
    pub(crate) fn lookalikes_after(&self, start: usize) -> Vec<bool> {
        if self.lookalikes.len() == self.args.len() {
            self.lookalikes
                .get(start + 1..)
                .unwrap_or_default()
                .to_vec()
        } else {
            Vec::new()
        }
    }

    /// The comma list `arg`, one of the unit's arguments, starts: `arg`
    /// and each argument after it that goes on it. `None` when the unit
    /// does not know its lists: it is not one the walk read, or its
    /// arguments changed since.
    pub(crate) fn list<'a>(&'a self, arg: &'a Arg) -> Option<Vec<&'a Arg>> {
        let at = self.at(arg)?;
        let mut items = vec![arg];
        items.extend(
            self.args[at + 1..]
                .iter()
                .zip(&self.joined[at + 1..])
                .take_while(|(_, joined)| **joined)
                .map(|(item, _)| item),
        );
        Some(items)
    }

    /// Whether `arg`, one of the unit's arguments, goes on the list of the
    /// one before it; `None` when the unit does not know its lists (see
    /// [`Unit::list`]).
    pub(crate) fn continues(&self, arg: &Arg) -> Option<bool> {
        self.at(arg).map(|at| self.joined[at])
    }

    /// Where `arg` is among the unit's arguments, when it is one of them
    /// and the unit knows its lists.
    fn at(&self, arg: &Arg) -> Option<usize> {
        if self.joined.len() != self.args.len() {
            return None;
        }
        // Found by where it sits in memory, so a long list costs one step
        // for each argument, not one scan.
        let offset = (std::ptr::from_ref(arg) as usize).checked_sub(self.args.as_ptr() as usize)?;
        let at = offset / size_of::<Arg>();
        self.args
            .get(at)
            .filter(|other| std::ptr::eq(*other, arg))
            .map(|_| at)
    }

    /// Every other folder the line may be in when this unit runs, besides
    /// [`Self::dir`], each once: where a `cd` before it that may not have run
    /// ([`Self::elsewhere`]) or may have failed ([`Self::stayed`]) left the
    /// line, a folder only known when it runs past the most the guard
    /// follows, and the one a loop or a function body may run it again from
    /// ([`Self::again`]). Its paths are judged from each of them too.
    pub(crate) fn others(&self) -> Vec<Dir> {
        let mut folders = self.moved_off();
        let again = self.again_from(&folders);
        folders.extend(again);
        folders
    }

    /// [`Self::others`] but [`Self::again`]: the folders a `cd` before it
    /// that may not have run or may have failed left the line in.
    pub(crate) fn moved_off(&self) -> Vec<Dir> {
        others(
            self.dir.as_deref(),
            &self.elsewhere,
            &self.stayed,
            self.standing.adrift,
        )
    }

    /// [`Self::again_from`] helper for `others`.
    fn again_from(&self, moved_off: &[Dir]) -> Vec<Dir> {
        let mut folders: Vec<Dir> = Vec::new();
        for folder in self.rerun.iter() {
            let judged = same_folder(folder.as_deref(), self.dir.as_deref())
                || moved_off
                    .iter()
                    .chain(&folders)
                    .any(|known| same_folder(known.as_deref(), folder.as_deref()));
            if !judged {
                folders.push(folder.clone());
            }
        }
        folders
    }

    /// This unit as it runs with the line in `dir`, one of
    /// [`Self::others`]: judged from there alone, so a run of a file the
    /// line wrote, which is judged from every folder already, is not read
    /// again.
    pub(crate) fn in_folder(&self, dir: Dir) -> Self {
        Self {
            dir,
            elsewhere: Vec::new(),
            stayed: Vec::new(),
            standing: Standing {
                adrift: false,
                ..self.standing.clone()
            },
            rerun: Rc::default(),
            ..self.clone()
        }
    }

    /// The program's name for the rules, when it is known: the last part of
    /// its path; for Windows, in lower case and without `.exe`; for
    /// PowerShell, its cmdlet's name when it is an alias.
    pub(crate) fn key(&self) -> Option<String> {
        self.program.known().map(|program| key(program, self.shell))
    }
}

/// The functions that [`Definitions::reaching`] keeps, by name, and the first
/// unit
/// that may call each name, so that which functions a unit may call, and
/// whether a name was called before, are lookups and not a read of every
/// function or every earlier unit.
///
/// A unit may call a function when its program is the function's name, or
/// its path ends in it (the key is in lower case, so a function whose name
/// differs only in case counts too).
#[derive(Debug, Default)]
struct Names {
    /// The functions of each name as written. A later definition that surely
    /// runs in the line's own shell replaces the earlier ones, as it does in
    /// the shell, so that a name defined many times is one entry and not as
    /// many as there are definitions; one that may not run (or runs in a
    /// shell of its own) is kept beside them, since the earlier one may be
    /// the function a call reaches.
    exact: HashMap<String, Vec<usize>>,
    /// The functions by their name in lower case.
    lower: HashMap<String, Vec<usize>>,
    /// The first unit whose program is the name as written, and the first
    /// whose key is the name.
    first_exact: HashMap<String, usize>,
    first_key: HashMap<String, usize>,
}

impl Names {
    /// Note that the function `name` is `at` in [`Definitions::reaching`]. When
    /// `replaces`, the definition surely runs in the line's own shell, so it
    /// takes the place of the earlier functions of the same name; otherwise
    /// it is kept beside them.
    fn add(&mut self, name: &str, at: usize, replaces: bool) {
        let earlier = self.exact.entry(name.to_string()).or_default();
        let replaced = if replaces {
            std::mem::take(earlier)
        } else {
            Vec::new()
        };
        earlier.push(at);
        let lower = self.lower.entry(name.to_ascii_lowercase()).or_default();
        lower.retain(|index| !replaced.contains(index));
        lower.push(at);
    }

    /// Note that the unit `unit` is the one at `at`, and give the functions
    /// it may call, each once and in the order they were added.
    fn note(&mut self, unit: &Unit, at: usize) -> Vec<usize> {
        if unit.shell != Shell::Posix {
            return Vec::new();
        }
        let key = unit.key();
        let found = self.find(unit.program.known(), key.as_deref());
        if let Some(program) = unit.program.known() {
            if !self.first_exact.contains_key(program) {
                self.first_exact.insert(program.to_string(), at);
            }
        }
        if let Some(key) = key {
            self.first_key.entry(key).or_insert(at);
        }
        found
    }

    /// The functions a unit that is already noted may call.
    fn calling(&self, unit: &Unit) -> Vec<usize> {
        if unit.shell != Shell::Posix {
            return Vec::new();
        }
        self.find(unit.program.known(), unit.key().as_deref())
    }

    /// The functions named `program`, or whose lower case name is `key`.
    fn find(&self, program: Option<&str>, key: Option<&str>) -> Vec<usize> {
        let mut found: Vec<usize> = program
            .and_then(|program| self.exact.get(program))
            .into_iter()
            .chain(key.and_then(|key| self.lower.get(key)))
            .flatten()
            .copied()
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The first unit that may call the function `name`.
    fn first_call(&self, name: &str) -> Option<usize> {
        let by_name = self.first_exact.get(name).copied();
        let by_key = self.first_key.get(&name.to_ascii_lowercase()).copied();
        match (by_name, by_key) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        }
    }
}

/// The name rules know a program by.
///
/// On Windows a name is read by its last part after a drive's colon too: cmd
/// and PowerShell run `C:shutdown` from that drive's current folder, and an
/// elevated cmd starts in `C:\\Windows\\System32`. Windows drops the dots and
/// spaces that end a file's name, so `shutdown.exe.` is `shutdown`. A name
/// that is no more than a drive (PowerShell's `C:`) or dots (`.`) stays as
/// it is.
pub(crate) fn key(program: &str, shell: Shell) -> String {
    let mut base = program.rsplit(['/', '\\']).next().unwrap_or(program);
    if shell != Shell::Posix {
        if let [letter, b':', _, ..] = base.as_bytes() {
            if letter.is_ascii_alphabetic() {
                base = &base[2..];
            }
        }
        let trimmed = base.trim_end_matches(['.', ' ']);
        if !trimmed.is_empty() {
            base = trimmed;
        }
    }
    let lower = base.to_ascii_lowercase();
    // PowerShell runs a program's `.ps1` shim by its name (`npx.ps1`), as
    // the program: one it finds on the path, or names by a full path
    // (`C:\nodejs\npx.ps1`). A script named by a relative path
    // (`.\scripts\format.ps1`) is the project's own, and stays the script.
    let shim = !program.contains(['/', '\\']) || rooted(program);
    let extensions: &[&str] = if shell == Shell::PowerShell && shim {
        &[".exe", ".com", ".bat", ".cmd", ".ps1"]
    } else {
        &[".exe", ".com", ".bat", ".cmd"]
    };
    let stem = extensions
        .iter()
        .find_map(|extension| lower.strip_suffix(extension));
    let key = match (shell, stem) {
        // Lower case on every shell: macOS's file system is case-insensitive
        // by default, so `/bin/RM` runs `rm`; a program literally named `RM`
        // on Linux is a negligible false positive.
        (Shell::Posix, None) => lower,
        (Shell::PowerShell, None) => crate::powershell::canonical(&lower).to_string(),
        (Shell::Cmd, None) => lower,
        (_, Some(stem)) => stem.to_string(),
    };
    // RubyGems' `gem` of a version (`gem3.3`, `gem-3.3`) and `JRuby`'s `jgem`
    // are `gem`: it is the program the rules know. So is `wget2` the `wget`:
    // it takes wget's options and more, and reads its own settings file.
    if crate::program::is_gem(&key) {
        "gem".to_string()
    } else if key == "wget2" {
        "wget".to_string()
    } else {
        key
    }
}

/// Whether the Windows path `path` starts at the root of a drive (`C:\x`,
/// `\x`, `\\server\share`), not at the folder the line is in.
fn rooted(path: &str) -> bool {
    match path.as_bytes() {
        [b'/' | b'\\', ..] => true,
        [letter, b':', b'/' | b'\\', ..] => letter.is_ascii_alphabetic(),
        _ => false,
    }
}

/// The option and the value of a word that is an option with its value
/// attached (`--post-file=f`, `-x=f`): a `-` or `--` and a plain name, then
/// `=` and the value.
pub(crate) fn attached(word: &str) -> Option<(&str, &str)> {
    let (option, value) = word.split_once('=')?;
    let name = option.strip_prefix('-')?;
    let name = name.strip_prefix('-').unwrap_or(name);
    let plain = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    plain.then_some((option, value))
}

/// Whether `text`, a word as the shell expands it, is a wildcard pattern:
/// it holds a `*` or a `?`, or a `[` with a `]` after it (a `[` alone is a
/// name, as the program `[` is).
pub(crate) fn pattern(text: &str) -> bool {
    text.contains(['*', '?'])
        || text
            .split_once('[')
            .is_some_and(|(_, rest)| rest.contains(']'))
}

/// A write a redirect makes: `> file`, `>> file`.
#[derive(Debug, Clone)]
pub(crate) struct Write {
    pub(crate) shell: Shell,
    pub(crate) target: Arg,
    /// As [`Unit::dir`].
    pub(crate) dir: Dir,
    /// Whether globbing includes dotfiles when this redirect runs.
    pub(crate) hidden: bool,
    /// The redirect may land in this alternate directory if a previous move was skipped.
    pub(crate) possible: bool,
}

#[cfg(test)]
mod tests;
