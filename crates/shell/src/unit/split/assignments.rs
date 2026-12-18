//! What the walk notes of variables: assigning, appending, locking and
//! forgetting them, and carrying them out of a branch.

use super::Split;
use crate::startup;
use crate::unit::variables::{
    argument_variable, holds_command_line, is_ruby_name, literal_settings_tilde, matters_to_ruby,
    names_one_path, read_as_arguments, ruby_parts, unread, Attributes, Carried, VariablesMark,
    MOST_JOINED, MOST_OTHER_BYTES, MOST_OTHER_VALUES, MOST_RUBY_BYTES, MOST_RUBY_PARTS,
    MOST_RUBY_PARTS_IN_ALL, MOST_RUBY_PROJECTS, MOST_RUBY_VALUES, OVERFLOW_MAIN, OVERFLOW_OTHER,
    SCANNED_PER_VALUE,
};
use crate::unit::Arg;
use crate::zipopt::Names;

impl Split {
    /// Note a value of a variable Ruby's tools read for every program, when
    /// the list can still hold it for them to judge one by one: `false`.
    /// A value the list holds already adds nothing. Past what it holds (more
    /// values, more bytes, a value of more parts or words than are judged,
    /// more values of a project's file) the list is marked, and no more is
    /// noted: every reader of them answers `unknown`. The names in another
    /// case than they are read in on every machine (`location`: a shell
    /// variable of that name is not Ruby's, but a Windows machine reads it so)
    /// have limits of their own, so a plain variable cannot make the others
    /// unknown.
    fn note_ruby_value(&mut self, name: &str, value: &Arg) -> bool {
        let main = is_ruby_name(name);
        let (main_over, other_over) = self.program_env.argument_variables.ruby_overflow();
        if main_over || (!main && other_over) {
            return true;
        }
        let held = self.program_env.argument_variables.ruby_values();
        if held
            .iter()
            .any(|(noted, last)| *noted == name && *last == value)
        {
            return true;
        }
        let class: Vec<(&String, &Arg)> = held
            .iter()
            .copied()
            .filter(|(noted, _)| is_ruby_name(noted) == main)
            .collect();
        let bytes: usize = class.iter().map(|(_, noted)| noted.text().len()).sum();
        let projects = class
            .iter()
            .filter(|(noted, _)| {
                ["BUNDLE_GEMFILE", "RUBYGEMS_GEMDEPS", "LOCATION"]
                    .iter()
                    .any(|project| noted.eq_ignore_ascii_case(project))
            })
            .count();
        let text = value.known().unwrap_or_default();
        let parts = ruby_parts(name, text);
        // The parts all the held values come to, for each is judged for every
        // command.
        let held_parts: usize = class
            .iter()
            .map(|(noted, last)| ruby_parts(noted, last.known().unwrap_or_default()))
            .sum();
        let (values, bytes_most) = if main {
            (MOST_RUBY_VALUES, MOST_RUBY_BYTES)
        } else {
            (MOST_OTHER_VALUES, MOST_OTHER_BYTES)
        };
        let over = class.len() >= values
            || bytes + text.len() > bytes_most
            || parts > MOST_RUBY_PARTS
            || held_parts + parts > MOST_RUBY_PARTS_IN_ALL
            || (main && projects >= MOST_RUBY_PROJECTS);
        if over {
            self.program_env
                .argument_variables
                .mark_ruby_overflow(if main { OVERFLOW_MAIN } else { OVERFLOW_OTHER });
        }
        over
    }

    /// Note the value `value` the line gives the variable `name`, one of
    /// [`read_as_arguments`]'s. The list is shared with every unit that
    /// holds it, and noting one more shares the rest (see [`Noted`]). The
    /// same value given again right after (`export PAGER=cat` repeated) adds
    /// nothing; nor does a value only known when it runs after the last one
    /// of the name was too: the readers count every value, so another adds
    /// nothing (`Set-Item Env:$n x` repeated).
    pub(crate) fn note_argument_variable(&mut self, name: String, value: Arg) {
        let sure = self.sure();
        self.note_argument_variable_as(name, value, sure);
    }

    /// [`Self::note_argument_variable`], with whether the line `sure`ly gives
    /// the value (see [`Self::sure`]): a value a command is handed for itself
    /// is not, for it is not what the variable holds after the command.
    pub(crate) fn note_argument_variable_as(&mut self, name: String, value: Arg, sure: bool) {
        // The variables Ruby loads code through, and the project's file, are
        // read for every unit that follows: past a count of them set on one
        // line, the next ones are a value only known when it runs, which is
        // `unknown` for them and adds nothing after itself.
        if matters_to_ruby(&name) && self.note_ruby_value(&name, &value) {
            return;
        }
        // The same value again adds nothing, unless it is the first time the
        // line surely gives it.
        if self
            .program_env
            .argument_variables
            .newest_sure_first()
            .next()
            .is_some_and(|(noted, last, was)| *noted == name && *last == value && (was || !sure))
        {
            return;
        }
        if unread(&value)
            && self
                .program_env
                .argument_variables
                .newest_sure_first()
                .find(|(noted, _, _)| **noted == name)
                .is_some_and(|(_, last, was)| unread(last) && (was || !sure))
        {
            return;
        }
        self.program_env.argument_variables.push(name, value, sure);
        self.work.scan_credit = self.work.scan_credit.saturating_add(SCANNED_PER_VALUE);
    }

    /// Note the value `value` the line gives the variable `name`, wherever
    /// the guard keeps it for the programs after: the file a shell runs
    /// first, `NODE_OPTIONS`, `PYTHONPATH`, `ZIPOPT` and `ZIP`, and the
    /// variables of [`read_as_arguments`]. The name is read in any case when
    /// `fold` (a Windows shell reads the names of variables so).
    pub(crate) fn note_variable(&mut self, name: &str, value: Arg, fold: bool, depth: usize) {
        let is = |full: &str| {
            if fold {
                name.eq_ignore_ascii_case(full)
            } else {
                name == full
            }
        };
        if is("BASH_ENV") || is(startup::SH_ENV) {
            startup::environment(self, Some(name), value, depth);
        } else if startup::function_variable(name, fold) {
            startup::function(self, name, &value, depth, fold);
        } else if is("NODE_OPTIONS") {
            self.program_env.node_options.push(value);
        } else if is("PYTHONPATH") {
            self.program_env.python_path.push(value);
        } else {
            let sure = self.sure_named(name);
            let argument = if fold {
                argument_variable(name)
            } else {
                read_as_arguments(name).then(|| name.to_string())
            };
            let source = value.text().to_string();
            // A `~` the walk cannot say the shell expanded is a folder of
            // that name (see [`literal_settings_tilde`]).
            let value = match (&value, &argument) {
                (Arg::Known(text), Some(name)) => literal_settings_tilde(name, text),
                _ => value,
            };
            for value in self.attributed(name, value, &source) {
                if self.program_env.zip_env.set(
                    name,
                    &value,
                    if fold { Names::Folded } else { Names::Exact },
                    sure,
                ) {
                    continue;
                }
                if let Some(name) = &argument {
                    self.note_ruby_pwd(name, value.text());
                    self.note_argument_variable_as(name.clone(), value, sure);
                }
            }
        }
    }

    /// Whether what the line does here is surely done, and for the rest of
    /// the line: not on the right side of `&&` or `||`, in a branch, a
    /// loop, a function body, a subshell or a command of its own. A value it
    /// sets here takes the place of the ones before it; any other is one
    /// more the variable may hold. A declaration that may fail and a
    /// statement whose redirect may fail (see [`Depth::failing`]) are not
    /// sure either: the variable then holds what it did.
    pub(crate) fn sure(&self) -> bool {
        self.depth.branches == 0
            && self.depth.subshell == 0
            && self.depth.bodies == 0
            && self.depth.repeats == 0
            && self.depth.failing == 0
    }

    /// [`Self::sure`] for a value the line gives the variable `name`: not
    /// sure either when the line made `name` read-only or gave it an
    /// attribute (see [`Self::lock`]), whose assignments may fail or give
    /// another value.
    pub(crate) fn sure_named(&self, name: &str) -> bool {
        self.sure() && !self.is_locked(name)
    }

    /// Whether an assignment to `name` may not set what it is given.
    pub(crate) fn is_locked(&self, name: &str) -> bool {
        self.variables.locked_unknown
            || self.variables.locked.contains(name)
            || self.attributes_of(name).is_some()
    }

    /// Whether the line made `name` a nameref (`declare -n`, `typeset -n`,
    /// `local -n`), or a variable only known when it runs, which may be it.
    pub(crate) fn is_reference(&self, name: &str) -> bool {
        self.attributes_of(name)
            .is_some_and(|attributes| attributes.reference)
    }

    /// The attributes the line gave `name`, and the ones it gave a variable
    /// only known when it runs, which may be it.
    fn attributes_of(&self, name: &str) -> Option<Attributes> {
        match (
            self.variables.attributes.get(name),
            self.variables.attributes.get(""),
        ) {
            (Some(one), Some(any)) => Some(one.with(*any)),
            (one, any) => one.or(any).copied(),
        }
    }

    /// The values an assignment of `value`, written `source`, may give
    /// `name`: the value as written, which stays one it may hold, and what
    /// the attributes of the variable may make of it (`declare -l` lowers
    /// it, `-u` raises it, the others give a value only known when it runs).
    pub(crate) fn attributed(&self, name: &str, value: Arg, source: &str) -> Vec<Arg> {
        let Some(attributes) = self.attributes_of(name) else {
            return vec![value];
        };
        let mut values = Vec::new();
        if let Arg::Known(text) = &value {
            if attributes.lower {
                values.push(Arg::Known(text.to_lowercase()));
            }
            if attributes.upper {
                values.push(Arg::Known(text.to_uppercase()));
            }
        }
        if attributes.other {
            values.push(Arg::Unknown(source.to_string()));
        }
        values.retain(|made| *made != value);
        values.insert(0, value);
        values.dedup();
        values
    }

    /// The variable `name` is no longer what the line set it to, or no longer
    /// given to programs (`unset`, `export -n`, `env -u`): `zip` reads `ZIP`
    /// instead of an unset `ZIPOPT`, so what either holds is only known when
    /// it runs, and a name only known when it runs (`None`) may be one. `sure`
    /// when the line surely does it, for the program only.
    pub(crate) fn forget(&mut self, name: Option<&str>, sure: bool) {
        for zip in ["ZIPOPT", "ZIP"] {
            if name.is_none_or(|name| name == zip) {
                let value = Arg::Unknown(format!("unset {zip}"));
                self.program_env
                    .zip_env
                    .set(zip, &value, Names::Exact, sure);
            }
        }
    }

    /// The most variables a line makes read-only or gives an attribute one by
    /// one: past it a variable may be any of them.
    const MOST_LOCKED: usize = 256;

    /// From here on an assignment to `name` may not set what it is given:
    /// `readonly NAME` and `declare -r` make it fail, and with `attributes`
    /// the ones of `declare` (`-l`, `-u`, `-i`, `-A`, `-n`) make it another
    /// value too (see [`Self::attributed`]). A `name` only known when it
    /// runs is any variable.
    pub(crate) fn lock(&mut self, name: Option<&str>, attributes: Option<Attributes>) {
        let held = if attributes.is_some() {
            self.variables.attributes.len()
        } else {
            self.variables.locked.len()
        };
        let Some(name) = name.filter(|_| held < Self::MOST_LOCKED) else {
            self.variables.locked_unknown = true;
            if let Some(attributes) = attributes {
                self.add_attributes(String::new(), attributes);
            }
            return;
        };
        match attributes {
            Some(attributes) => self.add_attributes(name.to_string(), attributes),
            None => {
                self.variables.locked.insert(name.to_string());
            }
        }
    }

    fn add_attributes(&mut self, name: String, attributes: Attributes) {
        let held = self.variables.attributes.entry(name).or_default();
        *held = held.with(attributes);
    }

    /// How many values each of the lists above holds now, to tell the ones a
    /// script sets (see [`Self::carry_since`]).
    pub(crate) fn variables_mark(&self) -> VariablesMark {
        VariablesMark {
            variables: self.program_env.argument_variables.len(),
            overflow: self.program_env.argument_variables.ruby_overflow(),
            node_options: self.program_env.node_options.len(),
            python_path: self.program_env.python_path.len(),
            zip: self.program_env.zip_env.clone(),
        }
    }

    /// Keep what the script that runs in this shell set since `mark`: its
    /// values stay for the rest of the line, past the wrappers of the
    /// command that ran it (see [`Self::restore_carried`]).
    pub(crate) fn carry_since(&mut self, mark: &VariablesMark) {
        let set = self
            .program_env
            .argument_variables
            .len()
            .saturating_sub(mark.variables);
        let mut variables: Vec<(String, Arg, bool)> = self
            .program_env
            .argument_variables
            .newest_sure_first()
            .take(set)
            .map(|(name, value, sure)| (name.clone(), value.clone(), sure))
            .collect();
        variables.reverse();
        let node_options = self
            .program_env
            .node_options
            .values()
            .get(mark.node_options..)
            .unwrap_or_default()
            .to_vec();
        let python_path = self
            .program_env
            .python_path
            .get(mark.python_path..)
            .unwrap_or_default()
            .to_vec();
        let zip = (self.program_env.zip_env != mark.zip).then(|| self.program_env.zip_env.clone());
        let (main, other) = self.program_env.argument_variables.ruby_overflow();
        let (was_main, was_other) = mark.overflow;
        let kept = self
            .program_env
            .carried
            .get_or_insert_with(Carried::default);
        kept.variables.extend(variables);
        kept.overflow = (
            kept.overflow.0 || (main && !was_main),
            kept.overflow.1 || (other && !was_other),
        );
        kept.node_options.extend(node_options);
        kept.python_path.extend(python_path);
        if let Some(zip) = zip {
            match &mut kept.zip {
                Some(held) => held.merge(&zip),
                none => *none = Some(zip),
            }
        }
        if kept.is_empty() {
            self.program_env.carried = None;
        }
    }

    /// Take off the values noted since `mark`: those a command was handed
    /// for itself.
    pub(crate) fn leave_variables(&mut self, mark: &VariablesMark) {
        self.truncate_argument_variables(mark.variables);
        self.program_env.node_options.truncate(mark.node_options);
        self.program_env.python_path.truncate(mark.python_path);
        self.program_env.zip_env = mark.zip.clone();
    }

    /// Note again what a script that ran in this shell set, once the
    /// wrappers of the command that ran it have taken their own values off.
    pub(crate) fn restore_carried(&mut self) {
        let Some(carried) = self.program_env.carried.take() else {
            return;
        };
        for (name, value, sure) in carried.variables {
            self.note_argument_variable_as(name, value, sure);
        }
        let (main, other) = carried.overflow;
        if main || other {
            self.program_env.argument_variables.mark_ruby_overflow(
                if main { OVERFLOW_MAIN } else { 0 } | if other { OVERFLOW_OTHER } else { 0 },
            );
        }
        self.program_env.node_options.extend(carried.node_options);
        self.program_env.python_path.extend(carried.python_path);
        if let Some(zip) = &carried.zip {
            self.program_env.zip_env.merge(zip);
        }
    }

    /// Note `NAME+=appended`, written as `source`, for the variable `name`
    /// of [`read_as_arguments`]: the text joins the end of each value the
    /// line gave the variable (so what the two make is read, not the text
    /// alone), and the value the line did not give is not known: an append
    /// to the one path a variable holds is only known when it runs. An `added`
    /// of `Added::Word` (fish's `set -a`) adds a word: the two are joined by
    /// a space.
    ///
    /// When the line does not surely give the variable a value before it (the
    /// ones it gave are in a branch, a subshell, a function body, after `||`,
    /// or are a command's own), the variable may hold none of them when the
    /// append runs: the text alone is one more value, and what a command line
    /// holds before it is a command line the guard cannot read.
    ///
    /// `sure` is whether the line surely gives the values it makes (see
    /// [`Self::note_argument_variable_as`]).
    pub(crate) fn note_append(
        &mut self,
        name: &str,
        appended: Arg,
        source: &str,
        added: Added,
        sure: bool,
    ) {
        let list = added == Added::Word;
        if names_one_path(name) {
            self.note_argument_variable_as(
                name.to_string(),
                Arg::Unknown(source.to_string()),
                sure,
            );
            return;
        }
        let mut held: Vec<&Arg> = Vec::new();
        let mut more = false;
        let mut given = false;
        let mut credit = self.work.scan_credit;
        // Back to the newest value the line surely gave the variable: the
        // ones before it are not what the variable holds. Only its own
        // values count against the most joined; the credit is what is spent
        // looking through the other variables' (see [`SCANNED_PER_VALUE`]).
        for (noted, value, sure) in self.program_env.argument_variables.newest_sure_first() {
            // The newest values may be the same few over and over (a joined
            // value past the bytes is the same one each time), so the ninth
            // distinct value may be as far back as the line is long: past
            // the values read, there are more.
            if credit == 0 {
                more = true;
                break;
            }
            credit -= 1;
            if noted == name {
                given |= sure;
                if !held.contains(&value) {
                    if held.len() == MOST_JOINED {
                        more = true;
                        break;
                    }
                    held.push(value);
                }
                if sure {
                    break;
                }
            }
        }
        self.work.scan_credit = credit;
        let mut values: Vec<Arg> = Vec::new();
        // What the variable holds when none of the values the line gave it
        // is the one it has: the append is to what the environment gave it,
        // which the guard cannot read for a command line.
        if !given && holds_command_line(name) {
            values.push(Arg::Unknown(source.to_string()));
        }
        values.extend(held.into_iter().map(|before| {
            match (before.known(), appended.known()) {
                // A fish list is joined by a space when it is exported.
                (Some(before), Some(after))
                    if before.len() + after.len() + usize::from(list) <= MOST_OTHER_BYTES =>
                {
                    let space = if list { " " } else { "" };
                    Arg::Known(format!("{before}{space}{after}"))
                }
                // A value joined past the bytes a line may hold in one is
                // only known when it runs, as the values the line gave: each
                // append of a line of them joins the ones before it, so the
                // work would grow with the square of the line.
                _ => Arg::Unknown(source.to_string()),
            }
        }));
        if more {
            values.push(Arg::Unknown(source.to_string()));
        }
        if !given {
            values.push(appended);
        }
        // What an append that surely runs makes replaces the values before
        // it, so the first of them is the one the line surely gives and the
        // others are one more the variable may hold: the next append looks
        // back to the first and no further.
        for (at, value) in values.into_iter().enumerate() {
            self.note_argument_variable_as(name.to_string(), value, sure && at == 0);
        }
    }

    /// Keep the first `len` of [`ProgramEnv::argument_variables`]: those noted
    /// after are the program's that was added.
    pub(crate) fn truncate_argument_variables(&mut self, len: usize) {
        self.program_env.argument_variables.truncate(len);
    }
}

/// What an append to a variable adds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Added {
    /// Text on the end of the value.
    Text,
    /// A word of a fish list (`set -a`), joined by a space when exported.
    Word,
}
