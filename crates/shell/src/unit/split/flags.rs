// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The flags the walk latches as it goes: hidden commands, extended globbing,
//! `autocd` and renamed builtins.

use super::Split;
use crate::unit::locations::ZSH_BUILTINS;
use crate::unit::walk::{Flag, Hidden};
use crate::unit::Unit;
use crate::Shell;

impl Split {
    /// Whether a wildcard in what comes next may match a leading dot.
    pub(crate) fn hidden(&self) -> bool {
        self.options.hidden.any() || self.options.dotglob.qualified
    }

    /// Say the command being added has a word with a `(D)` glob qualifier,
    /// and say what it was, for the caller to put back after the command.
    ///
    /// A command that is read while another is being added (the words of
    /// `eval`, `watch` or `trap` turned into a script) keeps the outer one's
    /// qualifier: the shell expands the pattern, with the qualifier, before
    /// it hands what it matched on, so a script that is made of those names
    /// reads them as hidden ones too.
    pub(crate) fn qualify(&mut self, on: bool) -> bool {
        let before = self.options.dotglob.qualified;
        self.options.dotglob.qualified = on || before;
        before
    }

    /// Put back what [`Self::qualify`] said, once the command is added.
    pub(crate) fn restore_qualified(&mut self, before: bool) {
        self.options.dotglob.qualified = before;
    }

    /// Whether the command being added hands the option to a shell it
    /// starts.
    pub(crate) fn scoped_hidden(&self) -> bool {
        self.options.dotglob.scoped
    }

    /// The options as the shell has them, to put back after a subshell or a
    /// script in a process of its own, whose change must not reach the rest
    /// of the line.
    pub(crate) fn hidden_snapshot(&self) -> Hidden {
        self.options.hidden
    }

    pub(crate) fn restore_hidden(&mut self, hidden: Hidden) {
        self.options.hidden = hidden;
    }

    pub(super) fn set_flag(&mut self, flag: Flag, on: bool) {
        match flag {
            Flag::Bash => self.options.hidden.bash = on,
            Flag::Zsh => self.options.hidden.zsh = on,
        }
        self.options.dotglob.ever |= on;
    }

    /// Turn bash's option on for the rest of the shell: `GLOBIGNORE`,
    /// `BASHOPTS`.
    pub(crate) fn hide(&mut self) {
        self.set_flag(Flag::Bash, true);
    }

    /// Turn the option on for a script started with it, which is not this
    /// shell's own. The shell is not known, and a function body the line
    /// exports may run in it, so both flags go on.
    pub(crate) fn hide_for_script(&mut self) {
        self.options.hidden = self.options.hidden.or(Hidden::ON);
        self.options.dotglob.ever = true;
    }

    /// Turn zsh's `extendedglob` on for the rest of the shell, or for a
    /// script started with it (`zsh -o extendedglob -c '…'`).
    pub(crate) fn extend_glob(&mut self) {
        self.options.hidden.extended = true;
        self.options.extended.ever = true;
    }

    /// Whether the words of what comes next are read as zsh reads them
    /// with `extendedglob` on: it is on, or the line turns it on somewhere
    /// and this is a function body or a loop, which may run after.
    pub(crate) fn extended_glob(&self) -> bool {
        self.options.extended_glob(self.depth.bodies > 0)
    }

    /// Note that the line defines the function `name`.
    pub(crate) fn define_function(&mut self, name: &str) {
        self.definitions.functions.push(name.to_string());
    }

    /// Turn `autocd` on for the rest of the shell (see [`Autocd::on`]).
    pub(crate) fn turn_autocd_on(&mut self) {
        self.options.autocd.turn_on();
    }

    /// Whether a command of one word that names a folder runs as a `cd` to
    /// it here: `autocd` is on, or the line turns it on somewhere and this
    /// is a function body, a loop, an alias or a trap, which may run after.
    pub(super) fn autocd_on(&self) -> bool {
        self.options.autocd.applies(self.depth.bodies > 0)
    }

    /// Whether zsh, with `autocd` on, may run `unit` as a `cd` to its
    /// program: a POSIX command of one word, written out, with nothing in
    /// front of it but zsh's precommand modifiers that still look the word
    /// up as a command (`noglob`, `nocorrect`, `-`, `time`; `!` is not a
    /// wrapper), that is not a builtin or a reserved word, and not a
    /// function or an alias the line defines, which run as themselves.
    pub(super) fn runs_as_cd(&self, unit: &Unit) -> bool {
        unit.shell == Shell::Posix
            && unit.args.is_empty()
            && unit
                .wrappers
                .iter()
                .all(|wrapper| matches!(wrapper.as_str(), "noglob" | "nocorrect" | "-" | "time"))
            && unit.program.known().is_some_and(|program| {
                !program.is_empty()
                    && !ZSH_BUILTINS.contains(&program)
                    && !self.defines_function(program)
                    && !self.is_alias(program)
            })
    }

    /// Whether the line defines the function `name`.
    pub(crate) fn defines_function(&self, name: &str) -> bool {
        self.definitions.functions.iter().any(|known| known == name)
    }

    /// Whether a command read so far may change what a builtin's name
    /// stands for: an alias (`alias true=false`), or `enable` and `disable`
    /// (`enable -n true` turns the builtin off, so a program of that name
    /// from `PATH` runs).
    ///
    /// It is noted as each unit is added, not read from the units: asked at
    /// every `||` whose right side is `exit`, a read of every unit so far
    /// made `cd a || exit; ` repeated to the length limit take half a second.
    /// A unit's program only turns unknown after it is added, never known,
    /// so what was noted still holds or says more than the units do.
    pub(crate) fn renames_builtins(&self) -> bool {
        self.definitions.renaming
    }

    /// Say a function the line defines runs with the option on, as a
    /// `GLOBIGNORE=x f` in front of its call does.
    pub(crate) fn hide_functions(&mut self) {
        self.options.dotglob.ever = true;
    }

    /// Turn one option off, when the line is `certain` to run that in this
    /// shell: a pipeline stage runs in a subshell and a branch may not run,
    /// so neither can be counted on to. The other shell's option stays.
    pub(crate) fn show(&mut self, flag: Flag, certain: bool) {
        if certain && self.depth.branches == 0 {
            match flag {
                Flag::Bash => self.options.hidden.bash = false,
                Flag::Zsh => self.options.hidden.zsh = false,
            }
        }
    }

    /// Say the command being added hands the option on when `on`, and say
    /// what it was, for [`Split::unscope_hidden`] to put back.
    pub(crate) fn scope_hidden(&mut self, on: bool) -> bool {
        let outer = self.options.dotglob.scoped;
        self.options.dotglob.scoped |= on;
        outer
    }

    pub(crate) fn unscope_hidden(&mut self, outer: bool) {
        self.options.dotglob.scoped = outer;
    }

    /// After the walk: a function body or a loop may run after the line has
    /// turned the option on, so when it ever did, what they hold is judged
    /// with it on.
    pub(crate) fn hide_bodies(&mut self) {
        if !self.options.dotglob.ever {
            return;
        }
        for &at in &self.bodies.write_in_body {
            if let Some(write) = self.output.writes.get_mut(at) {
                write.hidden = true;
            }
        }
        for &at in &self.bodies.read_in_body {
            if let Some(read) = self.output.reads.get_mut(at) {
                read.hidden = true;
            }
        }
    }
}
