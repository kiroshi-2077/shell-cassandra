// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The wrappers that run another program or script: `env`, `xargs`,
//! `rsync -e`, `tmux`, `cmd /c`, `powershell -Command`, `Start-Process`,
//! cmd's `start` and the package runners (`npx`, `uvx`, `bunx`, ...).

use super::interpreters::{reads_input, BUN_VALUES, DENO_VALUES};
use super::npm::{call_script, npm_word, npx_start, prefix_folder, NPM_VALUES};
use super::packages::{self, MISE_VALUES, PIXI_EXEC_VALUES};
use super::{
    after_options, after_options_by, is_assignment_word, is_stdin, join, Launch, Word, MAX_FORKS,
};

mod env;
mod gems;
mod getopts;
mod locate;
mod projects;
mod runner_values;
mod runners;
mod spawners;
mod windows;

use env::npm_call_readings;
pub(super) use env::{env, env_unset, node_options, python_path, rsh, tf_cli_args, zip_env};
use gems::{bundle_console, bundle_word, gemfile_folder, RVM_COMMANDS};
pub(super) use gems::{bundle_note, bundle_opens, gem_opens, rvm_shell};
use getopts::ENV_OPTIONS;
pub(super) use getopts::{folder_option, getopt, in_folder, Getopt};
use locate::{list_values, located, npm_explore, programs, uv_run, uv_script};
pub(super) use projects::{running, running_package};
pub(crate) use runner_values::DELETERS;
use runner_values::{
    Opts, BUN_X_VALUES, DENO_X_VALUES, GEM_EXEC_VALUES, PIPX_VALUES, PNPM_COMMANDS, PNPM_RECURSIVE,
    PNPM_VALUES, UV_VALUES, YARN_VALUES,
};
pub(super) use runners::{listed_subcommand, runner, runner_in};
use runners::{locate, pnpm_word};
pub(super) use spawners::{arg_file, tmux, xargs};
pub(super) use windows::{cmd, powershell, start, start_process};
