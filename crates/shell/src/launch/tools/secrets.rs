//! The programs that run a command with secrets in its environment:
//! `aws-vault`, `doppler`, `infisical`, `op`, `direnv` and `dotenv`.

use super::{
    after_getopt, after_known, cobra_option, getopt_script, getopt_subcommand, runs,
    unknown_before, unknown_subcommand, Launch, UNKNOWN_OPTION,
};
use crate::unit::{Arg, Unit};
use crate::Shell;

/// The options of `aws-vault` and its `exec` that take a value.
pub(super) const AWS_VAULT_SHORT: &str = "dt";

pub(super) const AWS_VAULT_LONG: &[&str] = &[
    "duration",
    "mfa-token",
    "region",
    "backend",
    "prompt",
    "keychain",
    "secret-service-collection",
    "pass-dir",
    "pass-cmd",
    "pass-prefix",
    "file-dir",
];

/// `aws-vault exec PROFILE [--] cmd…` runs the command with the profile's
/// credentials; with no command it starts a shell.
pub(crate) fn aws_vault(args: &[Arg]) -> Launch {
    let Some(from) = getopt_subcommand(args, "exec", AWS_VAULT_SHORT, AWS_VAULT_LONG) else {
        return Launch::Itself;
    };
    let Some(profile) =
        after_getopt(&args[from..], AWS_VAULT_SHORT, AWS_VAULT_LONG).map(|at| from + at)
    else {
        return Launch::Itself;
    };
    let mut start = profile + 1;
    if args.get(start).and_then(Arg::known) == Some("--") {
        start += 1;
    }
    runs(args, Some(start))
}

/// The options of `doppler` and `doppler run` that take a value: short,
/// then long.
pub(super) const DOPPLER_SHORT: &str = "pc";

pub(super) const DOPPLER_LONG: &[&str] = &[
    "project",
    "config",
    "token",
    "api-host",
    "dashboard-host",
    "configuration",
    "scope",
    "fallback",
    "passphrase",
    "name-transformer",
    "mount",
    "mount-format",
    "mount-template",
    "mount-max-reads",
    "only-secrets",
    "command",
    "timeout",
    "attempts",
    "dns-resolver-address",
    "dns-resolver-proto",
];

/// The options of `doppler` and `doppler run` that take none.
pub(super) const DOPPLER_FLAGS: &[&str] = &[
    "debug",
    "json",
    "silent",
    "print-config",
    "no-check-version",
    "no-verify-tls",
    "no-timeout",
    "no-read-env",
    "fallback-readonly",
    "fallback-only",
    "no-fallback",
    "no-cache",
    "forward-signals",
    "preserve-env",
    "watch",
    "no-exit-on-write-failure",
    "enable-dns-resolver",
    "help",
    "version",
];

/// How many words an option of `doppler` takes (see [`cobra_option`]).
pub(super) fn doppler_option(text: &str) -> Option<usize> {
    cobra_option(text, DOPPLER_SHORT, "h", DOPPLER_LONG, DOPPLER_FLAGS)
}

/// The options of `infisical` and `infisical run` that take a value.
pub(super) const INFISICAL_SHORT: &str = "t";

pub(super) const INFISICAL_LONG: &[&str] = &[
    "env",
    "path",
    "projectId",
    "token",
    "domain",
    "tags",
    "command",
    "log-level",
    "watch-interval",
];

/// The options of `op` and `op run` that take a value.
pub(super) const OP_LONG: &[&str] = &[
    "account",
    "config",
    "encoding",
    "format",
    "session",
    "env-file",
    "environment",
];

/// `doppler run`, `infisical run` and `op run` run the command after their
/// options (or after `--`) with secrets in its environment, from any shell.
/// `doppler run --command` and `infisical run --command` run a shell line
/// instead: in the system shell, `cmd` on Windows. `doppler`'s options are
/// all known to the guard, and one it does not know leaves its command
/// unread.
pub(crate) fn secrets_run(key: &str, unit: &Unit) -> Launch {
    let args = &unit.args;
    let system = if unit.shell == Shell::Posix {
        Shell::Posix
    } else {
        Shell::Cmd
    };
    if key == "doppler" {
        let sub = match after_known(args, 0, doppler_option) {
            Ok(sub) => sub,
            Err(at) => return unknown_before(args, at + 1, &["run"]),
        };
        match args.get(sub) {
            Some(arg) if arg.known() == Some("run") => {}
            Some(arg) if arg.known().is_none() => {
                return unknown_subcommand(args, sub + 1, &["run", "--"])
            }
            _ => return Launch::Itself,
        }
        let Ok(start) = after_known(args, sub + 1, doppler_option) else {
            return Launch::Opaque(UNKNOWN_OPTION);
        };
        let own = &args[sub + 1..];
        if let Some(launch) =
            getopt_script(own, None, "command", DOPPLER_SHORT, DOPPLER_LONG, system)
        {
            return launch;
        }
        return runs(args, Some(start));
    }
    let (short, long, command) = match key {
        "infisical" => (INFISICAL_SHORT, INFISICAL_LONG, true),
        _ => ("", OP_LONG, false),
    };
    let Some(from) = getopt_subcommand(args, "run", short, long) else {
        return Launch::Itself;
    };
    let own = &args[from..];
    if command {
        if let Some(launch) = getopt_script(own, None, "command", short, long, system) {
            return launch;
        }
    }
    runs(args, after_getopt(own, short, long).map(|at| from + at))
}

/// `direnv exec DIR cmd…` runs the command with the environment `DIR`'s
/// `.envrc` sets.
pub(crate) fn direnv(args: &[Arg]) -> Launch {
    match args.first().and_then(Arg::known) {
        Some("exec") => runs(args, Some(2)),
        _ => Launch::Itself,
    }
}

/// `dotenv` (dotenv-cli) runs the command after its options (`-e FILE`,
/// `-v NAME=value`, `-p NAME`, `-c ENV`), or after `--`, with the variables
/// of its files.
pub(crate) fn dotenv(args: &[Arg]) -> Launch {
    runs(args, after_getopt(args, "evpc", &[]))
}
