//! What the programs the line starts are given in their environment, which the
//! code they run does not show.

use std::rc::Rc;

use crate::startup::Startup;
use crate::unit::variables::{Carried, NodeOptions, Noted};
use crate::unit::Arg;

/// What the programs the line starts are given in their environment, which the
/// code they run does not show.
#[derive(Debug, Default)]
pub(crate) struct ProgramEnv {
    /// The values `NODE_OPTIONS` is given for the program being added: a
    /// prefix assignment, `env NODE_OPTIONS=…`, an `export` earlier in the
    /// line. Node reads them as its own options, and a script it starts gets
    /// them too.
    pub(crate) node_options: NodeOptions,
    /// The values `PYTHONPATH` is given for the program being added, noted
    /// as `node_options` is. Python puts each folder in it where an import
    /// looks, and runs its `sitecustomize` before any code it is given.
    pub(crate) python_path: Vec<Arg>,
    /// What `ZIPOPT` and `ZIP` hold for the program being added: `zip`
    /// reads them as options before its own. Each value the line may give
    /// either (see [`crate::zipopt::ZipEnv`]).
    pub(crate) zip_env: crate::zipopt::ZipEnv,
    /// What a script that runs in this shell (`eval`) set of the variables
    /// above, for the unit that ran it to hand on: its own wrappers' values
    /// are put back off after it, and these stay for the rest of the line.
    pub(in crate::unit) carried: Option<Carried>,
    /// The values the variables of [`read_as_arguments`] are given for the
    /// program being added, by name, noted as `node_options` is: terraform
    /// reads `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>` as arguments of its
    /// command, npm reads `npm_config_call` as the command `npx` and `npm
    /// exec` run, and `psql` runs `PAGER`, `EDITOR` and the like as command
    /// lines. Each unit shares the list (see
    /// [`Split::note_argument_variable`]).
    pub(crate) argument_variables: Noted,
    /// How many assignments and wrappers hand the program being added an
    /// environment of its own (`FOO=1 python3 -c …`, `env`, `sudo`): the
    /// interpreter loads what that environment tells it to, which the code
    /// does not show.
    pub(crate) own_environments: usize,
    /// Whether an earlier part of the line assigned, read into or unset a
    /// variable on a line of its own (`NODE_OPTIONS=x; node -e …`): if the
    /// variable is already exported, which `PATH` and `HOME` always are, the
    /// assignment changes what the interpreter is given.
    pub(crate) assigned_earlier: bool,
    /// Whether any part of the line assigned, read into or unset a variable
    /// on a line of its own, set a loop's variable (`for` and `select`,
    /// whatever its name: zsh ties `path` to `PATH`) or put an assignment in
    /// front of a call to a function it defines, wherever it stands:
    /// [`ProgramEnv::assigned_earlier`] without the definition of a function,
    /// for
    /// code that runs later than where it stands (a loop's body, a trap, a
    /// function).
    pub(in crate::unit) assigned_anywhere: bool,
    /// Whether a unit pushed so far sets the environment (see
    /// [`sets_environment`]): asked once for every unit that reads inline
    /// code, so noted as each is pushed, not found by a scan of them all.
    pub(crate) sets_environment: bool,
    /// The files `BASH_ENV` has been set to anywhere in the line, as a
    /// statement or after `export`, for each shell the line starts: wherever
    /// the shell sits, since a trap action, the next pass of a loop or a
    /// function body may run after the assignment.
    pub(crate) startup: Rc<Vec<Startup>>,
    /// The first value of a variable Ruby's tools read that holds the folder
    /// the line is in (see [`Self::note_ruby_pwd`]), and how many programs
    /// the line starts in a folder of their own.
    pub(in crate::unit) ruby_pwd: Option<String>,
    pub(in crate::unit) elsewhere_starts: usize,
}
