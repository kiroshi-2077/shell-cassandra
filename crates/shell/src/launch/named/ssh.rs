// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! `ssh` and its relatives: the commands and files their options and
//! configuration settings name.

use super::{read_value, values_of, Value};
use crate::unit::Arg;

mod invocation;
pub(super) use invocation::client_helpers;
pub(crate) use invocation::{ssh_invocation, SshInvocation};

/// The short options of each of OpenSSH's programs that take a value.
pub(super) fn ssh_valued(key: &str) -> &'static str {
    match key {
        "scp" => "cDFiJloPSX",
        "sftp" => "BbcDFiJloPRsSX",
        "autossh" => "BbcDEeFIiJLlmMOoPpQRSWw",
        "ssh-copy-id" => "iopFt",
        "sshfs" => "oFp",
        _ => "BbcDEeFIiJLlmOoPpQRSWw",
    }
}

/// The `-o` settings of OpenSSH's programs that name a command it runs
/// here, through the user's shell: `ProxyCommand`, `LocalCommand` and
/// `KnownHostsCommand`, the name in any case and its value after `=` or
/// white space (`none` runs nothing). And the program `scp -S` and `sftp
/// -S` connect with, and the command `sftp -D` runs as its server. Every
/// client option is read, including options after the destination but
/// before the remote command.
pub(super) fn ssh_options(key: &str, args: &[Arg]) -> Vec<Arg> {
    let valued = ssh_valued(key);
    let mut commands: Vec<Arg> = values_of(args, Some('o'), |_| false, valued, &[])
        .iter()
        .filter_map(|setting| {
            if let Some(text) = setting.known() {
                return ssh_setting(text).map(|command| Arg::Known(command.to_string()));
            }
            // A setting only known when it runs is a command only known when
            // it runs, unless its key is written out and is none of them.
            let text = match setting {
                Arg::Template { text, .. } => text.as_str(),
                other => other.text(),
            };
            let text = text.trim_start_matches(['"', '\'']).trim_start();
            let key = text
                .split(|c: char| c == '=' || c.is_whitespace())
                .next()
                .unwrap_or_default();
            let written = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric());
            (!written || ssh_setting(&format!("{key}=x")).is_some()).then(|| setting.clone())
        })
        .collect();
    if matches!(key, "scp" | "sftp") {
        commands.extend(
            values_of(args, Some('S'), |_| false, valued, &[])
                .iter()
                .map(|program| read_value(program, Value::Program)),
        );
    }
    if key == "sftp" {
        commands.extend(values_of(args, Some('D'), |_| false, valued, &[]));
    }
    commands
}

/// The libraries OpenSSH's programs are told to load, native code the guard
/// does not read: `ssh -I LIB` (a PKCS#11 provider), and the
/// `PKCS11Provider` and `SecurityKeyProvider` settings of `-o` (the key in
/// any case; `none` loads none). A setting only known when it runs may be
/// one.
pub(super) fn ssh_libraries(key: &str, args: &[Arg]) -> Vec<Arg> {
    let valued = ssh_valued(key);
    let mut found = Vec::new();
    if key == "ssh" || key == "slogin" || key == "autossh" {
        found.extend(values_of(args, Some('I'), |_| false, valued, &[]));
    }
    for setting in values_of(args, Some('o'), |_| false, valued, &[]) {
        let Some(text) = setting.known() else {
            // A dynamic setting may load a provider unless its key is written
            // out and is neither PKCS11Provider nor SecurityKeyProvider.
            let text = match &setting {
                Arg::Template { text, .. } => text.as_str(),
                other => other.text(),
            };
            let text = text.trim_start_matches(['"', '\'']).trim_start();
            let name = text
                .split(|c: char| c == '=' || c.is_whitespace())
                .next()
                .unwrap_or_default();
            let written = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric());
            let loads = ["PKCS11Provider", "SecurityKeyProvider"]
                .iter()
                .any(|known| known.eq_ignore_ascii_case(name));
            if !written || loads {
                found.push(setting);
            }
            continue;
        };
        let (name, value) = setting_parts(text);
        let loads = ["PKCS11Provider", "SecurityKeyProvider"]
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name));
        let value = value.trim_end();
        let unquoted = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(value);
        if loads && !unquoted.is_empty() && !unquoted.eq_ignore_ascii_case("none") {
            found.push(Arg::Known(unquoted.to_string()));
        }
    }
    found
}

/// The commands `sshfs -o` names in its comma-separated options:
/// `ssh_command=CMD`, which it runs in place of ssh, and the ssh settings
/// it hands on (`ProxyCommand=CMD`).
pub(super) fn sshfs_options(args: &[Arg]) -> Vec<Arg> {
    let mut commands = Vec::new();
    for options in values_of(args, Some('o'), |_| false, "pF", &[]) {
        let Some(text) = options.known() else {
            commands.push(options);
            continue;
        };
        for option in text.split(',') {
            if let Some(command) = option.trim().strip_prefix("ssh_command=") {
                commands.push(Arg::Known(command.to_string()));
            } else if let Some(command) = ssh_setting(option) {
                commands.push(Arg::Known(command.to_string()));
            }
        }
    }
    commands
}

/// The command an ssh setting `KEY=VALUE` (or `KEY VALUE`) runs, when its
/// key is one that names a command.
pub(super) fn ssh_setting(text: &str) -> Option<&str> {
    setting_of(text, &["ProxyCommand", "LocalCommand", "KnownHostsCommand"])
}

/// The value of an ssh setting `KEY=VALUE` (or `KEY VALUE`) whose key is one
/// of `keys`, in any case, unless it is empty or `none`.
pub(super) fn setting_of<'a>(text: &'a str, keys: &[&str]) -> Option<&'a str> {
    let (name, value) = setting_parts(text);
    let named = keys.iter().any(|key| key.eq_ignore_ascii_case(name));
    (named && !value.is_empty() && !value.eq_ignore_ascii_case("none")).then_some(value)
}

/// Split the key from its value before applying field-specific rules for `none`.
fn setting_parts(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let end = text
        .find(|c: char| c == '=' || c.is_whitespace())
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    let value = rest.trim_start();
    let value = value.strip_prefix('=').unwrap_or(value).trim_start();
    (name, value)
}
