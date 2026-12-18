// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The walk of a line: `Split` holds everything it learns of the line, unit by
//! unit, and the state it keeps of folders, bodies and repeats.

use super::locations::Dir;
use crate::startup::Startup;
use crate::{startup, Problem};

mod adding;
mod assignments;
pub(crate) use assignments::Added;
mod bodies;
mod cds;
mod chain;
mod cmd_state;
mod code;
mod definitions;
mod depth;
mod flags;
mod flow;
mod folders;
mod functions;
mod locations;
mod notes;
mod notices;
mod opens;
pub(crate) use opens::OpensBefore;
mod options;
mod output;
mod places;
mod platform;
mod powershell;
mod problems;
mod program_env;
mod reading_shell;
mod readings;
mod redirects;
mod rerun;
mod stacks;
mod variables;
mod work;
mod zsh_repeat;

pub(crate) use cds::Cds;
pub(crate) use chain::{Link, List, Lists};
pub(crate) use cmd_state::CmdState;
pub(crate) use definitions::Definitions;
pub(crate) use depth::Depth;
pub(crate) use locations::Locations;
pub(crate) use notices::{Notice, Notices};
pub(crate) use options::{Autocd, ExtendedGlob, ShellOptions};
pub(crate) use output::{Binding, Output, Read};
pub(crate) use places::{Exit, Moved, Place, Pwd};
pub(crate) use platform::Platform;
pub(crate) use powershell::PowerShellState;
pub(crate) use program_env::ProgramEnv;
pub(crate) use reading_shell::ReadingShell;
pub(crate) use readings::Readings;
pub(crate) use rerun::{Began, Bodies, Body, BodyStart, FunctionRun, Later};
pub(crate) use stacks::{LocationStacks, Saved, Stack};
pub(crate) use variables::Variables;
pub(crate) use work::Work;
pub(crate) use zsh_repeat::{RepeatBody, Repeating, Repeats, ZshRepeat};

/// Everything the walk learns of a line, unit by unit, and the state it keeps
/// of folders, bodies and repeats, in groups of what belongs together.
#[derive(Debug, Default)]
pub(crate) struct Split {
    /// How much work the walk has done for the line, which its limits are
    /// counted against.
    pub(crate) work: Work,
    /// What the caller and the line say of the machine the line runs on.
    pub(crate) platform: Platform,
    /// What the walk collects of the line: its units, the files they write and
    /// read, and what it found.
    pub(crate) output: Output,
    /// Where the shell opens files for the current redirection.
    pub(crate) opens_from: crate::unit::walk::OpensFrom,
    /// Where the line is: the folder the `cd`s read so far moved it to, and the
    /// others it may be in.
    pub(crate) locations: Locations,
    /// What the walk knows of a PowerShell line: its location stacks, aliases,
    /// default parameter values and drives.
    pub(crate) powershell: PowerShellState,
    /// What the walk knows of cmd: the drive it is on and whether command
    /// extensions are on.
    pub(crate) cmd: CmdState,
    /// What the line does to shell variables: which it sets, reads into, makes
    /// read-only or gives attributes.
    pub(crate) variables: Variables,
    /// The options of the shell reading the line that change what a word
    /// reaches.
    pub(crate) options: ShellOptions,
    /// What the programs the line starts are given in their environment, which
    /// the code they run does not show.
    pub(crate) program_env: ProgramEnv,
    /// Which reading of a command the units being added belong to: as written,
    /// with its brace lists spelled out or with the values of variables.
    pub(crate) readings: Readings,
    /// What the walk knows of the shell whose commands it reads: saved while
    /// the commands of a script of another shell are read.
    pub(crate) reading_shell: ReadingShell,
    /// The findings about the line's own limits that were said, each once.
    pub(crate) notices: Notices,
    /// How deep the walk is inside what may not run, runs again or runs apart,
    /// and the levels of the tree it reads.
    pub(crate) depth: Depth,
    /// The list of commands joined by `&&` or `||` being read.
    pub(crate) lists: Lists,
    /// The functions and aliases the line defines, and the calls of them.
    pub(crate) definitions: Definitions,
    /// The loops, function bodies and actions that run later that the walk has
    /// read, and what each added.
    pub(crate) bodies: Bodies,
    /// The `cd`s the walk has read, and where each is among the units.
    pub(crate) cds: Cds,
    /// What the walk keeps of zsh's `repeat` bodies and the groups and lists
    /// the grammar did not see.
    pub(crate) zsh_repeat: ZshRepeat,
}

impl Split {
    /// Count one more fork of the line into two readings; `false` once
    /// `most` forks have been made, when the line is not read any further.
    pub(crate) fn fork(&mut self, most: usize) -> bool {
        self.work.forks += 1;
        self.work.forks <= most
    }

    /// Count `count` more commands given to a fish; `false` once `most` have
    /// been, when the line is not read any further.
    pub(crate) fn count_fish_codes(&mut self, count: usize, most: usize) -> bool {
        self.work.fish_codes = self.work.fish_codes.saturating_add(count);
        self.work.fish_codes <= most
    }

    /// The folder the `cd`s read so far moved the line to.
    pub(crate) fn directory(&self) -> Dir {
        self.locations.dir.clone()
    }

    /// Whether the line runs on Windows (see [`Platform::windows`]).
    pub(crate) fn on_windows(&self) -> bool {
        self.platform.windows
    }

    /// Whether the caller names a root of Git Bash or Cygwin as a mount of
    /// the drives (see [`Platform::mounted`]).
    pub(crate) fn mounted(&self) -> bool {
        self.platform.mounted
    }

    /// Note that the line has a `start` read as cmd's only because of the
    /// mount (see [`Platform::mounted_start`]).
    pub(crate) fn note_mounted_start(&mut self) {
        self.platform.mounted_start = true;
    }

    /// Note a `BASH_ENV` file the line sets, for each shell it starts after.
    pub(crate) fn add_startup(&mut self, entry: Startup) {
        if !startup::push(&mut self.program_env.startup, entry) {
            self.startup_overflow();
        }
    }

    /// The line sets more `BASH_ENV` files than are read: any shell it
    /// starts may run one of those left out.
    pub(crate) fn startup_overflow(&mut self) {
        if self.notices.first(Notice::StartupFiles) {
            self.problem(Problem::Unknown);
        }
    }
}
