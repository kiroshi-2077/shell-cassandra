// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Environment, coverage, templates and pipelines.

use super::Split;
use crate::unit::{Arg, Stage};

impl Split {
    /// Note an operation that cannot be represented as a unit.
    pub(crate) fn opaque(&mut self) {
        self.output.opaque = true;
    }

    /// Record that the line sets the variable `name`.
    pub(crate) fn reassign(&mut self, name: &str) {
        let name = name.to_ascii_lowercase();
        if !self.variables.reassigned.contains(&name) {
            self.variables.reassigned.push(name);
        }
    }

    /// Record that a loop or a `read` sets the variable `name`.
    pub(crate) fn loop_variable(&mut self, name: &str) {
        let name = name.to_ascii_lowercase();
        if !self.variables.loop_variables.contains(&name) {
            self.variables.loop_variables.push(name);
        }
    }

    /// Whether the line sets the variable `name` anywhere.
    pub(crate) fn reassigned(&self, name: &str) -> bool {
        self.variables
            .reassigned
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    }

    /// Note the characters a backtick `u{…}` made in a PowerShell string that
    /// PowerShell reads as more than a character when the text runs as code.
    pub(crate) fn note_splitting(&self, made: &[char]) {
        let mut splitting = self.powershell.splitting.borrow_mut();
        for c in made {
            if !splitting.contains(c) {
                splitting.push(*c);
            }
        }
    }

    /// Note the text the PowerShell double-quoted string `source` holds, its
    /// expansions standing as `${}`, and whether one of them runs a command
    /// (`$(…)`), or `None` when it cannot be read so.
    pub(crate) fn note_template(&self, source: &str, text: Option<(String, bool)>) {
        self.powershell
            .templates
            .borrow_mut()
            .entry(source.to_string())
            .or_insert(text);
    }

    /// The PowerShell double-quoted string `source`, whose expansions are only
    /// known when it runs, as a template: the text it holds with each
    /// expansion standing as `${}`, which a reader of a database statement
    /// reads as it reads a POSIX shell's (an expansion is a value, and where
    /// a statement starts, a statement only known when it runs). `None` when
    /// `source` is no such string.
    pub(crate) fn template(&self, source: &str) -> Option<Arg> {
        let (text, runs) = self
            .powershell
            .templates
            .borrow()
            .get(source)
            .cloned()
            .flatten()?;
        Some(Arg::Template {
            text,
            source: source.into(),
            runs,
        })
    }

    /// Whether `script` holds a character noted by [`Split::note_splitting`]:
    /// run as code, its words are not the ones the guard's reading of the
    /// text finds. The script need not be a whole noted string: one reached
    /// through `cmd /c` or `bash -c` is only part of the string that holds it.
    pub(crate) fn splits_script(&self, script: &str) -> bool {
        let splitting = self.powershell.splitting.borrow();
        !splitting.is_empty() && script.chars().any(|c| splitting.contains(&c))
    }

    /// A new pipeline's number; `parent` is the stage of another pipeline it
    /// runs in.
    pub(crate) fn pipeline(&mut self, parent: Option<Stage>) -> usize {
        self.output.pipeline_count += 1;
        if let Some(parent) = parent {
            self.output
                .pipeline_parents
                .insert(self.output.pipeline_count, parent);
        }
        self.output.pipeline_count
    }

    /// Whether the environment of a program started now may differ from the
    /// one the line shows: an assignment or a wrapper hands it one, or an
    /// earlier unit exported a variable, turned them all on (`set -a`) or
    /// read a file that may set them.
    #[cfg(feature = "inline")]
    pub(crate) fn environment_set(&self) -> bool {
        self.program_env.own_environments > 0
            || self.program_env.assigned_earlier
            || self.program_env.sets_environment
    }

    /// Whether `$'…'` in the commands being read is an ANSI-C word, whose
    /// escapes make its text (see [`crate::brace::ansi_word`]): in bash and
    /// zsh, and not in dash or ash, nor in csh, tcsh or fish, which read a
    /// `$'` otherwise.
    pub(crate) fn ansi_c_words(&self) -> bool {
        self.reading_shell.family.is_none() && !self.reading_shell.plain
    }

    /// Note that a part of the line assigns, reads into or unsets a variable
    /// (`assigned`), for what comes after it and for code that runs later.
    pub(crate) fn note_assigned(&mut self, assigned: bool) {
        self.program_env.assigned_earlier |= assigned;
        self.program_env.assigned_anywhere |= assigned;
    }

    /// Note a command with an assignment in front of it, of `words`: the
    /// program and the words after it. It sets a variable for a function the
    /// line has defined, or defines further on, when one of the first words
    /// names it (a wrapper, `noglob`, `time`, runs the word after it).
    pub(crate) fn note_prefixed(&mut self, words: &[&str]) {
        // Words that run the word after them, which the shell takes off
        // before the command (`noglob`, `nocorrect`, `-`, `time`), are not
        // counted among the first.
        const MODIFIERS: [&str; 12] = [
            "noglob",
            "nocorrect",
            "-",
            "command",
            "builtin",
            "exec",
            "nohup",
            "nice",
            "time",
            "!",
            "{",
            "--",
        ];
        for word in words
            .iter()
            .filter(|word| !MODIFIERS.contains(word))
            .take(4)
        {
            // `eval` runs a function by the name it is given, one word on.
            if self.defines_function(word)
                || (*word == "eval" && !self.definitions.functions.is_empty())
            {
                self.note_assigned(true);
            }
            self.definitions.prefix_words.push((*word).to_string());
        }
    }
}
