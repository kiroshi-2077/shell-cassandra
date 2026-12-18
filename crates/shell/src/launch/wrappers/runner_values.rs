// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The package runners (`npx`, `uvx`, `bunx`, ...) and the options of each
//! that take a value.

use super::{after_options, after_options_by, npm_word, npx_start, pnpm_word};
use crate::unit::Arg;

/// The options of `gem exec` that take the next word.
pub(super) const GEM_EXEC_VALUES: &[&str] = &[
    "-g",
    "--gem",
    "-v",
    "--version",
    "--platform",
    "--source",
    "--config-file",
];

/// The commands of `pnpm` and their aliases (`pnpm --help`, pnpm.io/cli),
/// with the npm commands it passes on. `pnpm NAME` for any other name runs
/// NAME as a script of the project or, when there is none, as a program: it
/// is read as `pnpm exec NAME`.
pub(super) const PNPM_COMMANDS: &[&str] = &[
    "add",
    "approve-builds",
    "audit",
    "bin",
    "cat-file",
    "cat-index",
    "completion",
    "config",
    "c",
    "create",
    "dedupe",
    "deploy",
    "dlx",
    "doctor",
    "env",
    "exec",
    "fetch",
    "find-hash",
    "i",
    "ignored-builds",
    "import",
    "init",
    "install",
    "install-test",
    "it",
    "licenses",
    "link",
    "ln",
    "list",
    "ls",
    "la",
    "ll",
    "multi",
    "m",
    "outdated",
    "pack",
    "patch",
    "patch-commit",
    "patch-remove",
    "prune",
    "publish",
    "rb",
    "rebuild",
    "recursive",
    "remove",
    "restart",
    "rm",
    "root",
    "run",
    "run-script",
    "sbom",
    "self-update",
    "server",
    "setup",
    "start",
    "stop",
    "store",
    "t",
    "test",
    "tst",
    "un",
    "uninstall",
    "unlink",
    "up",
    "update",
    "upgrade",
    "why",
    // npm commands pnpm passes on.
    "access",
    "bugs",
    "deprecate",
    "dist-tag",
    "docs",
    "edit",
    "home",
    "info",
    "issues",
    "login",
    "logout",
    "owner",
    "ping",
    "prefix",
    "profile",
    "repo",
    "search",
    "set-script",
    "show",
    "star",
    "stars",
    "team",
    "token",
    "unpublish",
    "v",
    "version",
    "view",
    "whoami",
];

/// The words that stand for pnpm's `-r` (`pnpm recursive exec`,
/// pnpm.io/cli/recursive): they run the command in every project.
pub(super) const PNPM_RECURSIVE: [&str; 3] = ["recursive", "multi", "m"];

/// The delete tools that come as packages: a package runner or a package
/// manager's bin directory starts them.
pub(crate) const DELETERS: [&str; 5] = ["rimraf", "del", "del-cli", "premove", "rmrf"];

/// The options of `pnpm`, before and after `dlx` and `exec`, that take the
/// next argument: its own string and number settings, `exec`'s
/// `--resume-from` and `dlx`'s `--allow-build`. It also reads npm's settings
/// as options (see [`Opts::Pnpm`]).
pub(super) const PNPM_VALUES: &[&str] = &[
    "-C",
    "--dir",
    "-F",
    "--filter",
    "--filter-prod",
    "--reporter",
    "--loglevel",
    "-p",
    "--package",
    "--registry",
    "--config",
    "--store-dir",
    "--virtual-store-dir",
    "--modules-dir",
    "--lockfile-dir",
    "--cache-dir",
    "--global-dir",
    "--state-dir",
    "--workspace-concurrency",
    "--network-concurrency",
    "--child-concurrency",
    "--test-pattern",
    "--changed-files-ignore-pattern",
    "--node-linker",
    "--package-import-method",
    "--resolution-mode",
    "--resume-from",
    "--allow-build",
];

/// The options of `yarn` (version 1), before and after `dlx` and `exec`, that
/// take the next argument: `--cwd`, `-p`, `--package` and the global options
/// of `yarn --help` that name a folder, a host, a number or a type.
pub(super) const YARN_VALUES: &[&str] = &[
    "--cwd",
    "-p",
    "--package",
    "--cache-folder",
    "--modules-folder",
    "--global-folder",
    "--link-folder",
    "--preferred-cache-folder",
    "--mutex",
    "--network-timeout",
    "--network-concurrency",
    "--registry",
    "--proxy",
    "--https-proxy",
    "--otp",
    "--use-yarnrc",
];

/// The options of `bunx` and `bun x` that take the next argument.
pub(super) const BUN_X_VALUES: [&str; 2] = ["-p", "--package"];

/// The options of `deno x` and `dx` that take the next argument.
pub(super) const DENO_X_VALUES: [&str; 2] = ["-p", "--package"];

/// The options of `uv`, `uvx`, `uv run` and `uv tool run` that take the next
/// argument. `--from` names the package, the program follows it.
///
/// Besides the options `uv run --help` lists, the hidden ones that real uv
/// still takes a value for: `--python-preference`, `--python-fetch`,
/// `--max-recursion-depth`, `--preview-feature(s)` and `--trusted-host`.
pub(super) const UV_VALUES: &[&str] = &[
    "--from",
    "--with",
    "-w",
    "--with-requirements",
    "--with-editable",
    "-p",
    "--python",
    "--index",
    "--default-index",
    "-i",
    "--index-url",
    "--extra-index-url",
    "-f",
    "--find-links",
    "-c",
    "--constraints",
    "--overrides",
    "--env-file",
    "--config-file",
    "--directory",
    "--project",
    "--cache-dir",
    "--refresh-package",
    "--reinstall-package",
    "-P",
    "--upgrade-package",
    "--index-strategy",
    "--keyring-provider",
    "--resolution",
    "--prerelease",
    "--exclude-newer",
    "--link-mode",
    "--config-setting",
    "-C",
    "--allow-insecure-host",
    "--build-constraints",
    "--color",
    "--python-platform",
    "--package",
    "--extra",
    "--no-extra",
    "--group",
    "--no-group",
    "--only-group",
    "--no-editable-package",
    "--upgrade-group",
    "--prerelease-package",
    "--fork-strategy",
    "--exclude-newer-package",
    "--no-sources-package",
    "--config-settings-package",
    "--no-build-isolation-package",
    "--no-build-package",
    "--no-binary-package",
    "-b",
    "--torch-backend",
    "--python-preference",
    "--python-fetch",
    "--max-recursion-depth",
    "--preview-feature",
    "--preview-features",
    "--trusted-host",
];

/// The options of `pipx` and `pipx run` that take the next argument.
/// `--fetch-missing-python` is a flag, not among them.
pub(super) const PIPX_VALUES: &[&str] = &[
    "--spec",
    "--python",
    "-i",
    "--index-url",
    "--pip-args",
    "--fetch-python",
    "--backend",
    "--cooldown",
    "--python-args",
    "--with",
    "--preinstall",
];

/// How a runner reads the options in front of its program.
#[derive(Clone, Copy)]
pub(super) enum Opts {
    /// The options listed take the next argument; any other option does not.
    List(&'static [&'static str]),
    /// `npx`: its own pass over the words, then npm's, see [`npx_start`].
    Npx,
    /// npm's option parser, see [`npm_word`].
    Npm,
    /// `pnpm`: the options it lists, and npm's settings, which it reads too.
    Pnpm,
}

impl Opts {
    /// The index of the first argument that is not an option.
    pub(super) fn after(self, args: &[Arg]) -> Option<usize> {
        match self {
            Opts::List(values) => after_options(args, values),
            Opts::Npx => npx_start(args),
            Opts::Npm => after_options_by(args, npm_word),
            Opts::Pnpm => after_options_by(args, |text, _| pnpm_word(text)),
        }
    }
}
