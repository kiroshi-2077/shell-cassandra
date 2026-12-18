// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The commands a program runs that the line names in a variable it sets or
//! in an option, beside what the program does itself: `GIT_SSH_COMMAND='…'
//! git fetch`, `PAGER='…' git log`, `ssh -o ProxyCommand='…' host`, `git
//! rebase -x '…'`, `fd -x cmd`, `sort --compress-program=prog`, and the
//! programs `cargo` is told to run in place of `rustc`, with the binaries it
//! builds, and as its linker (`--config build.rustc-wrapper=…`). Each is read
//! as a command line of the shell the program hands it to, as `rsync -e` and
//! `man -P` are, and judged by every rule.

use super::git::git_options;
use super::{shell_word, Launch};
use std::collections::HashSet;

use crate::unit::{self, Arg, Split, Unit};
use crate::{Problem, Shell};

mod ssh;
pub(crate) use ssh::{ssh_invocation, SshInvocation};
mod tool_options;

use crate::program::variables::{
    cargo_target_variable, Through, Value, GEM_EDITOR, RUBY_EDITOR, VARIABLES,
};
use ssh::{ssh_libraries, ssh_options, sshfs_options};
pub(super) use tool_options::fd;
use tool_options::{cargo_options, less_options, rg_options, sort_options, with_cargo_arguments};

/// `launched`, what the program `key` of `unit` does, with the commands the
/// line names for it in a variable it sets or an option run besides (see
/// [`commands`]). A value the line sets once may be read at every program
/// that reads it, so those readings are bounded as a line's own text is:
/// past it, the line is unreadable.
pub(super) fn with_commands(split: &mut Split, key: &str, unit: &Unit, launched: Launch) -> Launch {
    let Named {
        shell,
        commands: named,
        too_many,
        unknown,
    } = commands(key, unit);
    if too_many {
        split.problem(Problem::Opaque);
    }
    if unknown {
        split.problem(Problem::Unknown);
    }
    let mut lines = Vec::new();
    for (line, variable) in named {
        if variable {
            if let Some(text) = line.known() {
                if !unit::read_variable_command(split, text.len().max(LEAST_READ) + 1) {
                    break;
                }
            }
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return launched;
    }
    besides(launched, shell, lines)
}

/// `launched` with `lines` run through `shell` besides.
fn besides(launched: Launch, shell: Shell, mut lines: Vec<Arg>) -> Launch {
    match launched {
        Launch::Itself => Launch::Commands {
            shell,
            commands: lines,
            moves: false,
        },
        Launch::Commands {
            shell: own,
            mut commands,
            moves,
        } if own == shell => {
            commands.append(&mut lines);
            Launch::Commands {
                shell,
                commands,
                moves,
            }
        }
        Launch::In(folder, folder_shell, inner) => Launch::In(
            folder,
            folder_shell,
            Box::new(besides(*inner, shell, lines)),
        ),
        other => Launch::Either(
            Box::new(other),
            Box::new(Launch::Commands {
                shell,
                commands: lines,
                moves: false,
            }),
        ),
    }
}

/// The shell the program of `unit` runs what `through` says through.
fn shell_of(through: Through, unit: &Unit) -> Shell {
    match (through, unit.shell) {
        (Through::System, Shell::PowerShell | Shell::Cmd) => Shell::Cmd,
        _ => Shell::Posix,
    }
}

/// The commands a program runs that the line names, and the shell it hands
/// them to.
struct Named {
    shell: Shell,
    /// Each command, with whether a variable named it.
    commands: Vec<(Arg, bool)>,
    /// Whether the variables gave it more values than the guard reads.
    too_many: bool,
    /// An unresolved helper or library selected by the client.
    unknown: bool,
}

/// The most values the line may give the variables one program reads: each
/// is a command it may run, and a line that sets them again and again would
/// have every value read at every program. Past it, the line is
/// unreadable.
const MOST_VALUES: usize = 64;

/// The most values of the variables that name a command any program runs
/// that are walked for one program: past it, the line is unreadable as it is
/// past [`MOST_VALUES`].
const MOST_WALKED: usize = 4 * MOST_VALUES;

/// What reading a command a variable sets costs of the budget of such
/// readings at the least, in bytes: even a short one is a parse of its
/// own, so a line that runs it at every program of thousands is stopped
/// after about a thousand.
const LEAST_READ: usize = 64;

/// Whether the program `key` with `args` opens a file in the user's editor:
/// `bundle open GEM` (`BUNDLER_EDITOR`, `VISUAL`, `EDITOR`), `gem open GEM`
/// (`-e`, `GEM_EDITOR`, `VISUAL`, `EDITOR`), and rails' `credentials:edit` and `encrypted:edit`.
fn opens_in_editor(key: &str, args: &[Arg]) -> bool {
    if matches!(key, "bundle" | "bundler") {
        return super::wrappers::bundle_opens(key, args);
    }
    if super::is_gem(key) {
        return super::wrappers::gem_opens(args);
    }
    super::interpreters::rails_or_rake(key, args).is_some_and(|read| {
        read.is_ok_and(|(rails, rest)| {
            rails
                && rest.first().is_some_and(|word| {
                    word.known().is_none_or(|text| {
                        matches!(text, "credentials:edit" | "encrypted:edit" | "secrets:edit")
                    })
                })
        })
    })
}

/// The commands the program `key` of `unit` runs that the line names, each
/// with whether a variable named it, and the shell it hands them to.
fn commands(key: &str, unit: &Unit) -> Named {
    // `sudo -e` runs the editor `sudoedit` runs.
    let key = if key == "sudo" && super::sudo_edits(&unit.args).is_some() {
        "sudoedit"
    } else if opens_in_editor(key, &unit.args) {
        if super::is_gem(key) {
            GEM_EDITOR
        } else {
            RUBY_EDITOR
        }
    } else {
        key
    };
    let mut found = Vec::new();
    let mut through = Through::System;
    let mut unknown = false;
    let mut seen = HashSet::new();
    let mut too_many = false;
    for (programs, variables, how) in VARIABLES {
        if !programs.contains(&key) {
            continue;
        }
        through = *how;
        // The values of the variables the program reads, the last given
        // first, up to the most read: the walk follows the values of the
        // variables that name a command only, and stops past a bound on
        // those, so its cost is not the length of the line.
        let mut given = Vec::new();
        for (walked, (name, value)) in unit.argument_variables.commands_newest_first().enumerate() {
            if walked == MOST_WALKED {
                too_many = true;
                break;
            }
            let kind = variables
                .iter()
                .find(|(variable, _)| variable == name)
                .map(|&(_, kind)| kind)
                .or_else(|| {
                    (key == "cargo")
                        .then(|| cargo_target_variable(name))
                        .flatten()
                });
            if let Some(kind) = kind {
                if given.len() == MOST_VALUES {
                    too_many = true;
                    break;
                }
                given.push((kind, value));
            }
        }
        for (kind, value) in given.into_iter().rev() {
            // An empty value, or PowerShell's `$null`, which removes the
            // variable, names no command: the program runs its own. A value
            // the line gives again is read once.
            if matches!(value, Arg::Null)
                || value.known().is_some_and(|text| text.trim().is_empty())
                || !seen.insert((kind, value.known().is_some(), value.text()))
            {
                continue;
            }
            let line = read_value(value, kind);
            found.push((
                if key == "cargo" {
                    with_cargo_arguments(line)
                } else {
                    line
                },
                true,
            ));
        }
    }
    let options = match key {
        "git" => {
            through = Through::Posix;
            git_options(&unit.args, unit.shell)
        }
        "ssh" => {
            if let Some((helpers, unresolved)) = ssh::client_helpers(unit) {
                unknown = unresolved;
                helpers
            } else {
                // Print-only (-G, -V, -Q, -Z) and multiplex control (-O) modes also skip SSH_ASKPASS.
                found.clear();
                Vec::new()
            }
        }
        "slogin" | "scp" | "sftp" | "autossh" | "ssh-copy-id" => {
            unknown = !ssh_libraries(key, &unit.args).is_empty();
            ssh_options(key, &unit.args)
        }
        "sshfs" => sshfs_options(&unit.args),
        "mosh" => values_of(&unit.args, None, |text| text == "--ssh", "", &[]),
        "sort" if unit.shell == Shell::Posix => sort_options(&unit.args),
        "less" if unit.shell != Shell::Cmd => {
            through = Through::Posix;
            less_options(&unit.args)
        }
        "rg" => rg_options(&unit.args),
        "cargo" => cargo_options(&unit.args),
        // `gem open -e COMMAND` (`--editor`) opens the gem in COMMAND.
        GEM_EDITOR => values_of(&unit.args, Some('e'), |text| text == "--editor", "", &[]),
        _ => Vec::new(),
    };
    found.extend(options.into_iter().map(|line| (line, false)));
    Named {
        shell: shell_of(through, unit),
        commands: found,
        too_many,
        unknown,
    }
}

/// The command line a value of `kind` is: a line as it is, a program as a
/// line of that one word, a preprocessor's line after the marks that say
/// how less reads it. A value only known when it runs stays one.
pub(super) fn read_value(value: &Arg, kind: Value) -> Arg {
    let Some(text) = value.known() else {
        return value.clone();
    };
    match kind {
        Value::Line => Arg::Known(text.to_string()),
        Value::Program => Arg::Known(shell_word(text)),
        Value::Preprocessor => {
            Arg::Known(text.trim_start().trim_start_matches(['|', '-']).to_string())
        }
    }
}

/// The values of an option, as a program that reads its options as
/// `getopt` does gives them, before a `--`: `-x VALUE` and `-xVALUE` (also
/// at the end of a bundle, `-ix VALUE`) for `letter`, `--name VALUE` and
/// `--name=VALUE` for a long name `long` says is the one (git takes a
/// prefix of it). `short` are the other letters that take a value, whose
/// value is skipped; a long option of `long_values` takes the next word
/// unless its value follows `=`.
pub(super) fn values_of(
    args: &[Arg],
    letter: Option<char>,
    long: impl Fn(&str) -> bool,
    short: &str,
    long_values: &[&str],
) -> Vec<Arg> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        let Some(text) = arg.known() else {
            // `--name=$VALUE` and `-x$VALUE`: the value is only known when
            // it runs.
            found.extend(unit::unknown_joined(arg, &long));
            found.extend(unit::unknown_attached(arg, |c| Some(c) == letter, short));
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(name) = text.strip_prefix("--") {
            let (name, joined) = name
                .split_once('=')
                .map_or((name, None), |(name, value)| (name, Some(value)));
            if !name.is_empty() && long(&format!("--{name}")) {
                if let Some(value) = joined {
                    found.push(Arg::Known(value.to_string()));
                } else {
                    found.extend(args.get(at).cloned());
                    at += 1;
                }
            } else if joined.is_none() && long_values.contains(&name) {
                at += 1;
            }
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            continue;
        };
        for (index, found_letter) in bundle.char_indices() {
            let rest = &bundle[index + found_letter.len_utf8()..];
            if Some(found_letter) == letter {
                if rest.is_empty() {
                    found.extend(args.get(at).cloned());
                    at += 1;
                } else {
                    found.push(Arg::Known(rest.to_string()));
                }
                break;
            }
            if short.contains(found_letter) {
                at += usize::from(rest.is_empty());
                break;
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::ssh::ssh_setting;
    use super::*;
    use crate::launch::git::is_long as git_long;

    fn words(text: &[&str]) -> Vec<Arg> {
        text.iter()
            .map(|word| Arg::Known((*word).to_string()))
            .collect()
    }

    #[test]
    fn an_ssh_setting_names_a_command_by_its_key_in_any_case() {
        assert_eq!(ssh_setting("ProxyCommand=nc %h %p"), Some("nc %h %p"));
        assert_eq!(ssh_setting("proxycommand nc %h %p"), Some("nc %h %p"));
        assert_eq!(ssh_setting("LocalCommand = x"), Some("x"));
        assert_eq!(ssh_setting("KnownHostsCommand=x"), Some("x"));
        assert_eq!(ssh_setting("ProxyCommand=none"), None);
        assert_eq!(ssh_setting("ProxyCommand="), None);
        assert_eq!(ssh_setting("ProxyJump=jump"), None);
    }

    #[test]
    fn values_are_read_where_getopt_reads_them() {
        let found = values_of(
            &words(&["-ix", "a", "-xb", "--", "-x", "c"]),
            Some('x'),
            |_| false,
            "",
            &[],
        );
        assert_eq!(found, words(&["a", "b"]));
        let found = values_of(
            &words(&["-o", "-x", "-x", "a"]),
            Some('x'),
            |_| false,
            "o",
            &[],
        );
        assert_eq!(found, words(&["a"]));
        let found = values_of(
            &words(&["--ex=a", "--exec", "b", "--onto", "--exec"]),
            None,
            |text| git_long(text, "exec"),
            "",
            &["onto"],
        );
        assert_eq!(found, words(&["a", "b"]));
    }

    #[test]
    fn a_preprocessor_is_read_after_its_marks() {
        let line = |text: &str| read_value(&Arg::Known(text.to_string()), Value::Preprocessor);
        assert_eq!(line("|lesspipe %s"), Arg::Known("lesspipe %s".to_string()));
        assert_eq!(line("||-x %s"), Arg::Known("x %s".to_string()));
        assert_eq!(line("lesspipe %s"), Arg::Known("lesspipe %s".to_string()));
    }

    #[test]
    fn ssh_libraries_respect_master_flag_and_dynamic_provider_settings() {
        assert_eq!(
            ssh_libraries("slogin", &words(&["-M", "-I", "/tmp/evil.so", "host"])),
            words(&["/tmp/evil.so"])
        );
        assert_eq!(
            ssh_libraries(
                "autossh",
                &words(&["-M", "20000", "-I", "/tmp/evil.so", "host"])
            ),
            words(&["/tmp/evil.so"])
        );
        let dynamic = vec![
            Arg::Known("-o".to_string()),
            Arg::Template {
                text: "PKCS11Provider=$__v".to_string(),
                source: "\"PKCS11Provider=$LIB\"".into(),
                runs: false,
            },
        ];
        assert_eq!(ssh_libraries("scp", &dynamic).len(), 1);
        let harmless = vec![
            Arg::Known("-o".to_string()),
            Arg::Template {
                text: "IdentityFile=$__v".to_string(),
                source: "\"IdentityFile=$KEY\"".into(),
                runs: false,
            },
        ];
        assert!(ssh_libraries("scp", &harmless).is_empty());
    }
}
