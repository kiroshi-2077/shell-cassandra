// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What a command or an assignment does to the environment and to the
//! shell's own options: exports, hidden variables, `set` and `declare`, and
//! the startup files a shell reads.

use tree_sitter::Node;

use super::assignments::{
    behind_builtins, declaration_fails, declared_name, effects_of_declaration, option_variables,
    printf_option_unknown, printf_value, printf_variable, zparseopts_arrays,
};
use super::words::literal_tilde;
use super::Walker;
use crate::dotglob;
use crate::extended;
use crate::launch;
use crate::posix::kinds;
use crate::program::ShellFamily;
use crate::startup;
use crate::unit::{self, Added, Arg};
use crate::zipopt::Names;
use crate::{Problem, Shell};

impl Walker<'_> {
    /// Whether `assignment` gives a variable a value that turns the option
    /// on: `GLOBIGNORE` not empty, `BASHOPTS` with `dotglob`.
    pub(super) fn sets_hiding(&self, assignment: Node<'_>) -> bool {
        assignment.child_by_field_name("name").is_some_and(|name| {
            dotglob::hides(
                unit::text(&name, self.source),
                assignment
                    .child_by_field_name("value")
                    .map(|value| self.arg(value))
                    .as_ref(),
            )
        })
    }

    /// Whether `assignment` turns the zsh option on through its `options`
    /// table: `options[extendedglob]=on`, `options+=(extendedglob on)`,
    /// `options[autocd]=on` (see [`extended::assigns`]).
    fn sets_option(&self, assignment: Node<'_>, option: extended::ZshOption) -> bool {
        let Some(name) = assignment.child_by_field_name("name") else {
            return false;
        };
        let name = unit::text(&name, self.source);
        if !name.starts_with("options") {
            return false;
        }
        let values: Vec<Arg> = match assignment.child_by_field_name("value") {
            Some(value) if value.kind() == kinds::ARRAY => {
                let mut cursor = value.walk();
                value
                    .named_children(&mut cursor)
                    .map(|word| self.arg(word))
                    .collect()
            }
            Some(value) => vec![self.arg(value)],
            None => Vec::new(),
        };
        extended::assigns(option, name, &values)
    }

    /// `export "NODE_OPTIONS=x"` (a quoted assignment is a string), and
    /// `export NODE_OPTIONS` of a value the line set another way: what node
    /// gets then is not read. `export "TF_CLI_ARGS=x"` is noted too, and so
    /// is `export TF_CLI_ARGS` (also `declare -x`) of a name the line gave
    /// no value it reads: `read`, `mapfile` or `printf -v` may have set it,
    /// so what terraform gets is only known when it runs. The same for
    /// `npm_config_call`, the command `npx` runs.
    pub(super) fn exported_options(&mut self, node: Node<'_>) {
        let word = self.arg(node);
        let source = unit::text(&node, self.source).trim_matches(['"', '\'']);
        self.exported_word(&word, source);
    }

    /// Note the value `value` of the variable `name` that `export` or the
    /// like gives, written `source`; whether it is one of the variables the
    /// guard reads whole, and nothing else is to be read of the word.
    fn exported_value(&mut self, name: &str, appends: bool, value: Arg, source: &str) -> bool {
        if unit::read_as_arguments(name) {
            // A value of a variable Ruby reads, written with the folder
            // the line is in, is judged against every move of the line.
            self.split.note_ruby_pwd(name, source);
            let sure = self.split.sure_named(name);
            if appends {
                let added = if self.split.reading_shell.family == Some(ShellFamily::Fish) {
                    Added::Word
                } else {
                    Added::Text
                };
                self.split.note_append(name, value, source, added, sure);
            } else {
                self.split
                    .note_argument_variable_as(name.to_string(), value, sure);
            }
            return true;
        }
        if name == "NODE_OPTIONS" {
            // An append adds to the value the line gave it, which may
            // make an option of the two.
            let value = if appends {
                match (self.split.program_env.node_options.values().last(), &value) {
                    (Some(Arg::Known(before)), Arg::Known(after)) => {
                        Arg::Known(format!("{before}{after}"))
                    }
                    (None, _) => value,
                    _ => Arg::Unknown(source.to_string()),
                }
            } else {
                value
            };
            self.split.program_env.node_options.push(value);
            return true;
        }
        if name == "PYTHONPATH" {
            self.split.program_env.python_path.push(value);
            return true;
        }
        let sure = self.split.sure_named(name);
        if appends {
            self.split
                .program_env
                .zip_env
                .append(name, &value, Names::Exact, sure);
        } else {
            self.split
                .program_env
                .zip_env
                .set(name, &value, Names::Exact, sure);
        }
        false
    }

    /// The word `word`, written as `source`, that an `export` or the like
    /// is given: see [`Self::exported_options`].
    fn exported_word(&mut self, word: &Arg, source: &str) {
        if self.exported_argument_variable(word, source) {
            return;
        }
        if self.exported_assignment(word, source) {
            return;
        }
        self.exported_environment(word, source);
    }

    /// Whether the word `word`, written as `source`, is a bare name of a
    /// variable a program reads as arguments, which is noted.
    fn exported_argument_variable(&mut self, word: &Arg, source: &str) -> bool {
        // The grammar reads a bare name as a variable, not a word.
        if let Some(name) = Some(word.known().unwrap_or(source))
            .filter(|name| !name.contains('=') && unit::read_as_arguments(name))
        {
            let noted = self
                .split
                .program_env
                .argument_variables
                .iter()
                .any(|(noted, _)| noted == name);
            if !noted {
                self.split
                    .note_argument_variable(name.to_string(), Arg::Unknown(source.to_string()));
            }
            return true;
        }
        false
    }

    /// Note the assignment the word `word`, written as `source`, makes when it
    /// has a `=`, and whether that is all it does.
    fn exported_assignment(&mut self, word: &Arg, source: &str) -> bool {
        // The name is the word the shell makes of it, quotes and escapes
        // off (`"npm_config_call"=x`); one only known when it runs may be
        // any variable.
        let assigned = match word.known() {
            // A `~` in a quoted word is no home (see
            // [`unit::literal_settings_tilde`]).
            Some(text) => text
                .split_once('=')
                .map(|(name, value)| (name.to_string(), unit::literal_settings_tilde(name, value))),
            None => source.split_once('=').map(|(name, _)| {
                (
                    name.replace(['"', '\'', '\\'], ""),
                    Arg::Unknown(source.to_string()),
                )
            }),
        };
        if let Some((name, value)) = assigned {
            // `NAME+=x`, quoted or escaped, appends as it does bare: the
            // name is the part before the `+`.
            let (name, appends) = match name.strip_suffix('+') {
                Some(name) => (name.to_string(), true),
                None => (name, false),
            };
            if name.contains(['$', '`']) {
                self.split.problem(Problem::Unknown);
                return true;
            }
            // What an attribute of the variable may make of the value is one
            // more it may hold, next to the value as written.
            let mut done = false;
            self.reference_assigned(&name, &value);
            for value in self.split.attributed(&name, value, source) {
                done = self.exported_value(&name, appends, value, source);
            }
            return done;
        }
        false
    }

    /// Note what the word `word`, written as `source`, hands the programs the
    /// line starts in their environment, when it is not an assignment of a
    /// variable that is read in full.
    fn exported_environment(&mut self, word: &Arg, source: &str) {
        match word.known() {
            Some(text) => {
                if let Some(value) = text.strip_prefix("NODE_OPTIONS=") {
                    self.split
                        .program_env
                        .node_options
                        .push(Arg::Known(value.to_string()));
                } else if text == "NODE_OPTIONS" {
                    self.split
                        .program_env
                        .node_options
                        .push(Arg::Unknown(text.to_string()));
                } else if let Some(value) = text.strip_prefix("PYTHONPATH=") {
                    self.split
                        .program_env
                        .python_path
                        .push(Arg::Known(value.to_string()));
                } else if text == "PYTHONPATH" {
                    self.split
                        .program_env
                        .python_path
                        .push(Arg::Unknown(text.to_string()));
                } else if !text.contains('=') {
                    self.split.program_env.zip_env.export(text, text);
                }
            }
            None if source.starts_with("NODE_OPTIONS") => {
                self.split
                    .program_env
                    .node_options
                    .push(Arg::Unknown(source.to_string()));
            }
            None if source.starts_with("PYTHONPATH") => {
                self.split
                    .program_env
                    .python_path
                    .push(Arg::Unknown(source.to_string()));
            }
            None => match source.split_once('=') {
                Some((name, _)) => {
                    let sure = self.split.sure_named(name);
                    self.split.program_env.zip_env.set(
                        name,
                        &Arg::Unknown(source.to_string()),
                        Names::Exact,
                        sure,
                    );
                }
                None => {
                    self.split.program_env.zip_env.export(source, source);
                }
            },
        }
    }

    /// `setenv NAME VALUE` in csh and tcsh, and fish's `set`, in the commands
    /// those shells are given: the variable is exported as `export NAME=VALUE`
    /// exports it, with the same rules and notes. A fish `set` that gives a
    /// variable a value is one whether or not it says `--export` (`-x`): it
    /// keeps the export status of a variable the shell inherited, which the
    /// guard cannot see, as `NAME=value; cmd` does in bash. Only `-u`
    /// (`--unexport`) and the forms that erase, query, name, show or list
    /// set nothing. An append or a prepend (`-a`, `-p`) is the append of
    /// `NAME+=VALUE`. A name only known when it runs may be any variable, and
    /// a value of more than one word is only known when it runs. In csh and
    /// tcsh a `set` of one of the four variables they tie to the environment
    /// is the `setenv` of its twin ([`Self::tied_set`]).
    pub(super) fn foreign_export(&mut self, program: Option<&str>, args: &[Arg]) {
        let Some(dialect) = self.split.reading_shell.family else {
            return;
        };
        // fish's `builtin set -x NAME …` is the `set` itself; a word of it
        // that is an option (`builtin -q set`) only asks.
        let (mut program, mut args) = (program, args);
        while dialect == ShellFamily::Fish && program == Some("builtin") {
            match args.split_first() {
                Some((first, rest)) if first.known().is_some_and(|word| !word.starts_with('-')) => {
                    (program, args) = (first.known(), rest);
                }
                _ => return,
            }
        }
        let mut appends = false;
        let at = match (dialect, program) {
            (ShellFamily::Csh | ShellFamily::Tcsh, Some("setenv")) => 0,
            (ShellFamily::Csh | ShellFamily::Tcsh, Some("set")) => {
                self.tied_set(args);
                return;
            }
            (ShellFamily::Fish, Some("set")) => {
                let mut at = 0;
                let (mut exports, mut unexports, mut reads) = (false, false, false);
                while let Some(arg) = args.get(at) {
                    let Some(text) = arg.known() else {
                        // An option only known when it runs may export.
                        self.split.problem(Problem::Unknown);
                        return;
                    };
                    if text == "--" {
                        at += 1;
                        break;
                    }
                    let Some(flags) = text.strip_prefix('-').filter(|flags| !flags.is_empty())
                    else {
                        break;
                    };
                    if let Some(long) = flags.strip_prefix('-') {
                        let is = |name: &str, least: usize| {
                            long.len() >= least && name.starts_with(long)
                        };
                        exports |= is("export", 2);
                        unexports |= is("unexport", 4);
                        appends |= is("append", 1) || is("prepend", 2);
                        reads |= is("erase", 2)
                            || is("query", 1)
                            || is("names", 1)
                            || is("show", 1)
                            || is("help", 1);
                    } else {
                        exports |= flags.contains('x');
                        unexports |= flags.contains('u');
                        appends |= flags.contains(['a', 'p']);
                        reads |= flags.contains(['e', 'q', 'n', 'S', 'h']);
                    }
                    at += 1;
                }
                // Erasing, querying, naming, showing and listing set
                // nothing, and `-u` takes the variable out of the
                // environment.
                if reads || (unexports && !exports) {
                    return;
                }
                at
            }
            _ => return,
        };
        let Some(name) = args.get(at) else {
            return;
        };
        self.exported_pair(name, &args[at + 1..], appends);
    }

    /// `set NAME=VALUE`, `set NAME = VALUE` and several of them in one `set`,
    /// in csh and tcsh: `home`, `path`, `term` and `user` are tied to the
    /// environment variables `HOME`, `PATH`, `TERM` and `USER`, which the
    /// programs after it read, so each is the `setenv` of its twin. Any other
    /// `set` sets a variable of the shell only, and a name only known when
    /// it runs may be one of the four. A list of words (`set path=(a $path)`)
    /// is not read by the grammar, and so is unreadable.
    fn tied_set(&mut self, args: &[Arg]) {
        let mut words = args.iter().peekable();
        while let Some(word) = words.next() {
            let (name, mut value) = match word.text().split_once('=') {
                Some((name, value)) => (name, Some((value, word))),
                None => (word.text(), None),
            };
            // `set name = value` and `set name =value`: the `=` is a word of
            // its own or starts the next one.
            if value.is_none() {
                if let Some(next) = words.next_if(|next| next.text().starts_with('=')) {
                    value = Some((&next.text()[1..], next));
                }
            }
            // `set name= value` and `set name = value`: the value is the
            // word after the `=`.
            if value.is_some_and(|(text, _)| text.is_empty()) {
                value = words.next().map(|next| (next.text(), next));
            }
            let values: Vec<Arg> = value
                .map(|(text, from)| match from.known() {
                    Some(_) => Arg::Known(text.to_string()),
                    None => Arg::Unknown(text.to_string()),
                })
                .into_iter()
                .collect();
            let tied = match name {
                "home" | "path" | "term" | "user" => Arg::Known(name.to_ascii_uppercase()),
                _ if name.contains(['$', '`']) => Arg::Unknown(name.to_string()),
                _ => continue,
            };
            self.exported_pair(&tied, &values, false);
        }
    }

    /// `NAME VALUE…` of a `setenv`, or an assignment of a `set` read as one:
    /// see [`Self::foreign_export`].
    fn exported_pair(&mut self, name: &Arg, values: &[Arg], appends: bool) {
        let Some(name_text) = name.known() else {
            self.split.problem(Problem::Unknown);
            return;
        };
        let operator = if appends { "+=" } else { "=" };
        let source = std::iter::once(name_text)
            .chain(std::iter::once(operator))
            .chain(values.iter().map(Arg::text))
            .collect::<String>();
        let word = match values {
            [] => Arg::Known(name_text.to_string()),
            [Arg::Known(value)] => Arg::Known(format!("{name_text}{operator}{value}")),
            _ => Arg::Unknown(source.clone()),
        };
        let source = if values.is_empty() {
            name_text.to_string()
        } else {
            source
        };
        self.exported_word(&word, &source);
        let written = startup::Written {
            expanded: source.contains(['$', '`']),
            pwd: source.contains("PWD"),
        };
        self.startup_words(&[word], written);
    }

    /// Whether `node`, an argument of `export` or `declare`, is a quoted
    /// assignment that turns the option on.
    pub(super) fn arg_hides(&self, node: Node<'_>) -> bool {
        dotglob::assigns_hiding(&self.arg(node))
    }

    pub(super) fn assignment(&mut self, node: Node<'_>) {
        // `R=ZIPOPT` after `declare -n R` names the variable `R` stands for.
        if let (Some(name), Some(value)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("value"),
        ) {
            let text = unit::text(&name, self.source);
            let value = self.arg(value);
            self.reference_assigned(text, &value);
        }
        if self.sets_hiding(node) {
            self.split.hide();
        }
        if self.sets_option(node, extended::EXTENDED_GLOB) {
            self.split.extend_glob();
        }
        if self.sets_option(node, extended::AUTO_CD) {
            self.split.turn_autocd_on();
        }
        // Set on a line of its own, or after `export`: the programs after it
        // have it, so it stays for the rest of the line.
        self.node_options(node, Assigned::Alone);
        // `BASH_ENV=f` on a line of its own, or after `export`, is the
        // file every shell started from here on runs.
        if let Some(file) = self.startup(node) {
            self.split.add_startup(file);
        }
    }

    /// Note the value `assignment` gives `NODE_OPTIONS`, `PYTHONPATH`,
    /// `ZIPOPT`, `ZIP`, `TF_CLI_ARGS`, `TF_CLI_ARGS_<command>` or
    /// `npm_config_call`, when it is one of those variables'. A `scoped`
    /// one is a command's own, in front of it: it takes the place of the
    /// values before it for that command; one in front of git itself
    /// (`before_git`) that is written from the folder the command runs in is
    /// that folder (see [`unit::from_pwd`]).
    pub(super) fn node_options(&mut self, assignment: Node<'_>, assigned: Assigned) {
        let scoped = assigned != Assigned::Alone;
        let before_git = assigned == Assigned::InFrontOfGit;
        let Some(name) = assignment.child_by_field_name("name") else {
            return;
        };
        let name = unit::text(&name, self.source);
        let terraform = unit::read_as_arguments(name);
        if !matches!(name, "NODE_OPTIONS" | "PYTHONPATH" | "ZIPOPT" | "ZIP") && !terraform {
            return;
        }
        let right = assignment.child_by_field_name("value");
        let value = right.map_or_else(|| Arg::Known(String::new()), |value| self.arg(value));
        // A quoted or escaped `~` in the place a program reads its settings
        // from is a folder of that name where the program runs, not the
        // home directory (`GIT_CONFIG_GLOBAL='~/.gitconfig'`).
        let value = match right {
            Some(right) if unit::SETTINGS_VARIABLES.contains(&name) => {
                literal_tilde(&value, right, self.source).unwrap_or(value)
            }
            _ => value,
        };
        // A variable the line made read-only keeps what it held, and the
        // value it is given is one more it may hold.
        let locked = self.split.is_locked(name);
        // A value of a variable Ruby reads, written with the folder the line
        // is in, is judged against every move of the line, once it is read.
        if terraform {
            let written = unit::text(&assignment, self.source);
            self.split.note_ruby_pwd(name, written);
        }
        // What an attribute of the variable may make of the value is one more
        // it may hold, next to the value as written.
        let written = unit::text(&assignment, self.source);
        for value in self.split.attributed(name, value, written) {
            if terraform {
                let appends = unit::text(&assignment, self.source)
                    .get(name.len()..)
                    .is_some_and(|rest| rest.starts_with("+="));
                // A command's own value is not what the variable holds after it.
                let sure = !scoped && self.split.sure() && !locked;
                if appends {
                    let source = unit::text(&assignment, self.source);
                    let added = if self.split.reading_shell.family == Some(ShellFamily::Fish) {
                        Added::Word
                    } else {
                        Added::Text
                    };
                    self.split.note_append(name, value, source, added, sure);
                } else {
                    // A command's own value in front of git, written from the
                    // folder the command runs in, is that folder as an
                    // absolute path (see [`unit::from_pwd`]).
                    let value = if before_git {
                        unit::from_pwd(name, value, written)
                    } else {
                        value
                    };
                    self.split
                        .note_argument_variable_as(name.to_string(), value, sure);
                }
            } else if name == "PYTHONPATH" {
                self.split.program_env.python_path.push(value);
            } else if name == "NODE_OPTIONS" {
                // `NODE_OPTIONS+=…` adds to the value the line gave it, which
                // may make an option of the two (`--req` and `uire`).
                let appends = unit::text(&assignment, self.source)
                    .get(name.len()..)
                    .is_some_and(|rest| rest.starts_with("+="));
                let value = if appends {
                    match (self.split.program_env.node_options.values().last(), &value) {
                        (Some(Arg::Known(before)), Arg::Known(after)) => {
                            Arg::Known(format!("{before}{after}"))
                        }
                        (None, _) => value,
                        _ => Arg::Unknown(unit::text(&assignment, self.source).to_string()),
                    }
                } else {
                    value
                };
                self.split.program_env.node_options.push(value);
            } else {
                // `ZIPOPT+=…` adds to the value the line gave it.
                let appends = unit::text(&assignment, self.source)
                    .get(name.len()..)
                    .is_some_and(|rest| rest.starts_with("+="));
                let sure = !locked && (scoped || self.split.sure());
                if appends {
                    self.split
                        .program_env
                        .zip_env
                        .append(name, &value, Names::Exact, sure);
                } else {
                    self.split
                        .program_env
                        .zip_env
                        .set(name, &value, Names::Exact, sure);
                }
            }
        }
    }

    /// `builtin export PS4=…`, `command declare PS4=…`, `A=1 export PS4=…`:
    /// the same assignments as `export` itself makes, behind the builtins
    /// that run it and a prefix assignment, where the grammar reads the
    /// statement as a command, not a declaration.
    pub(super) fn declared(&mut self, program: Option<&str>, args: &[Arg]) {
        let Some((name, at)) = behind_builtins(program, args) else {
            return;
        };
        if matches!(
            name,
            Some("export" | "declare" | "typeset" | "local" | "readonly")
        ) {
            // The words are values already, so the line can no longer say
            // whether `$PWD` was one of them: it is taken as if it was.
            let written = startup::Written {
                expanded: true,
                pwd: true,
            };
            self.startup_words(&args[at..], written);
            // What the program the builtins run exports is exported, as
            // the line's own `export` does (a statement the grammar reads
            // as a declaration is read where the walk meets it): a
            // command with a prefix assignment (`A=1 export X=y`) or a
            // builtin in front (`command export X=y`) is not one.
            let fails = name.is_none_or(|name| declaration_fails(name, &args[at..]));
            let effects = effects_of_declaration(name.unwrap_or("local"), &args[at..]);
            self.declares(&effects, true);
            self.with_failing(usize::from(fails), |walker| {
                for word in &args[at..] {
                    walker.exported_word(word, word.text());
                }
            });
            self.declares(&effects, false);
        }
    }

    /// `read NAME`, `mapfile NAME` and `printf -v NAME …`, behind `builtin`
    /// and `command` too: the variable is set to what the line does not show
    /// (what is read in), or to what `printf` prints when the guard can tell.
    /// A name only known when it runs may be any variable.
    pub(super) fn set_by_builtin(&mut self, program: Option<&str>, args: &[Arg]) {
        let Some((name, at)) = behind_builtins(program, args) else {
            return;
        };
        let words = args.get(at..).unwrap_or_default();
        match name {
            Some("read" | "mapfile" | "readarray") => {
                for word in words
                    .iter()
                    .filter(|word| word.known().is_none_or(|text| !text.starts_with('-')))
                {
                    self.set_by_reading(word, Arg::Unknown(word.text().to_string()));
                }
            }
            Some("unset") => {
                for name in words
                    .iter()
                    .filter(|word| word.known().is_none_or(|text| !text.starts_with('-')))
                    .filter_map(declared_name)
                {
                    self.forget(name.0.as_deref());
                }
            }
            Some("printf") => {
                if let Some((variable, from)) = printf_variable(words) {
                    let value = printf_value(words.get(from..).unwrap_or_default());
                    self.set_by_reading(&variable, value);
                }
                // A word that is only known when it runs, before the format,
                // may be `-v`: the variable after it is set to what the line
                // does not show.
                if printf_option_unknown(words).is_some() {
                    self.split.problem(Problem::Unknown);
                }
            }
            // bash 5.1's `wait -p NAME` sets `NAME` to the process id of the
            // job it waited for, and zsh's `print -v NAME` to what it prints.
            Some("wait") => self.set_by_options(words, "p", 'p'),
            Some("print") => self.set_by_options(words, "CufvxX", 'v'),
            // The arrays `zparseopts` puts the options in: the one `-a` and
            // `-A` name, and each `=NAME` of a spec.
            Some("zparseopts") => {
                for (at, from) in zparseopts_arrays(words) {
                    self.set_by_word(words, at, from);
                }
            }
            // `coproc NAME { … }` sets `NAME` to the descriptors it opens.
            Some("coproc") if launch::coproc_name(words) == 1 => self.set_by_word(words, 0, 0),
            // `let` reads each word as `(( … ))` does.
            Some("let") => {
                for word in words {
                    self.set_by_arithmetic(word);
                }
            }
            _ => {}
        }
    }

    /// The variables the options `sets` of a builtin name (see
    /// [`option_variables`]): each is set to a value only known when it runs.
    fn set_by_options(&mut self, words: &[Arg], takes: &str, sets: char) {
        for (at, from) in option_variables(words, takes, sets) {
            self.set_by_word(words, at, from);
        }
    }

    /// The variable the word `at` of `words` names from its byte `from` on,
    /// set to a value only known when it runs.
    fn set_by_word(&mut self, words: &[Arg], at: usize, from: usize) {
        let Some(word) = words.get(at) else {
            return;
        };
        let name = match word.known() {
            Some(text) => Arg::Known(text.get(from..).unwrap_or_default().to_string()),
            None => word.clone(),
        };
        self.set_by_reading(&name, Arg::Unknown(word.text().to_string()));
    }

    /// `let WORD`, which reads `WORD` as `(( WORD ))` does: what it assigns is
    /// read there. A word that is no arithmetic, which `let` refuses, sets
    /// nothing. A word only known when it runs may assign any variable.
    fn set_by_arithmetic(&mut self, word: &Arg) {
        match word {
            Arg::Known(text) | Arg::Template { text, .. } => {
                let script = format!("(( {text} ))");
                let language = tree_sitter_bash::LANGUAGE.into();
                let sound =
                    unit::parse_unreported(self.split, &script, &language, unit::Recovery::Counted)
                        .is_some_and(|tree| !tree.root_node().has_error());
                if sound {
                    unit::script_in(self.split, &script, Shell::Posix, self.depth + 1, true);
                }
            }
            _ => self.split.problem(Problem::Unknown),
        }
    }

    /// Note that the variable `word` names is set to `value` by a builtin.
    pub(super) fn set_by_reading(&mut self, word: &Arg, value: Arg) {
        let Some(text) = word.known() else {
            self.split.problem(Problem::Unknown);
            return;
        };
        // One element of an array (`NAME[1]`) is not the variable itself: the
        // variable holds what it did, or is the array, so it is not surely
        // given the value.
        let (name, element) = text
            .split_once('[')
            .map_or((text, false), |(name, _)| (name, true));
        // The file a shell runs first is read where it is set (see
        // [`startup::read_into`]).
        if !startup::named_file(name) {
            self.with_branches(usize::from(element), |walker| {
                walker.split.note_variable(name, value, false, walker.depth);
            });
        }
    }

    /// The `NAME=value` words of `words`, read as assignments that set a
    /// variable the shell runs later.
    pub(super) fn startup_words(&mut self, words: &[Arg], written: startup::Written) {
        for word in words {
            if let Some((name, mut value)) = startup::word(word) {
                if startup::appends(word) && unit::names_one_path(&name) {
                    value = Arg::Unknown(word.text().to_string());
                }
                if let Some(file) = startup::read(self.split, &name, &value, self.depth, written) {
                    self.split.add_startup(file);
                }
            }
        }
    }

    /// Read the assignment `node` for a variable the shell runs later (see
    /// [`startup`]): the file it names when it is `BASH_ENV`.
    pub(super) fn startup(&mut self, node: Node<'_>) -> Option<startup::Startup> {
        let source = self.source;
        let name = startup::variable(unit::text(&node.child_by_field_name("name")?, source));
        if !startup::read_here(name) {
            return None;
        }
        let written = node.child_by_field_name("value")?;
        let text = unit::text(&written, source);
        let how = startup::Written {
            expanded: text.contains(['$', '`']),
            pwd: text.contains("PWD"),
        };
        let mut value = self.arg(written);
        // `BASH_ENV+=x` joins what the variable already names.
        let appends = unit::text(&node, source)
            .get(unit::text(&node.child_by_field_name("name")?, source).len()..)
            .is_some_and(|rest| rest.starts_with("+="));
        if appends && unit::names_one_path(name) {
            value = Arg::Unknown(text.to_string());
        }
        startup::read(self.split, name, &value, self.depth, how)
    }
}

/// Where an assignment is written, for [`Walker::node_options`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Assigned {
    /// On a line of its own, or one a special builtin makes outlive its command.
    Alone,
    /// In front of a command, as that command's own.
    InFront,
    /// In front of git itself, so a value written from the folder it runs in is that folder.
    InFrontOfGit,
}
