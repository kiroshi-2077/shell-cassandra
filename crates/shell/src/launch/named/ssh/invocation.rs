//! Separate SSH client options from the command the server will receive.
use super::{setting_parts, ssh_valued};
use crate::unit::{may_split, Arg, Unit, MAX_LEN};
use crate::Executor;

/// Outcome of extracting the remote command for a single local `ssh` invocation.
pub(crate) enum SshInvocation {
    /// Destination or remote command is absent, dynamic, or unsupported.
    Unavailable,
    /// Remote command text exceeds the remaining aggregate byte budget.
    OverBudget,
    /// Static destination and POSIX remote command text ready for analysis.
    Ready(Executor, String),
}

/// Decode a single SSH configuration token. Rejects extra arguments or
/// unmatched quotes as OpenSSH's `argv_split` does.
fn scalar(value: &str) -> Option<&str> {
    let value = value.trim_end();
    for quote in ['"', '\''] {
        if let Some(rest) = value.strip_prefix(quote) {
            let inner = rest.strip_suffix(quote)?;
            return (!inner.contains(quote)).then_some(inner);
        }
    }
    (!value.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\''))).then_some(value)
}

/// Expand OpenSSH `HostName` tokens (`%%` and `%h`) against the destination host.
fn expand_hostname(pattern: &str, original: &str) -> Option<String> {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.next()? {
                '%' => out.push('%'),
                'h' => out.push_str(original),
                _ => return None,
            }
        } else {
            out.push(c);
        }
        if out.len() > MAX_LEN {
            return None;
        }
    }
    (!out.is_empty() && !out.starts_with('-') && !out.contains(['/', ' ', '\n', '\t']))
        .then_some(out)
}

#[derive(Clone, Copy)]
enum Setting<'a> {
    Literal(&'a str),
    Dynamic,
}

impl<'a> Setting<'a> {
    fn new(value: &'a str, dynamic: bool) -> Self {
        if dynamic {
            Self::Dynamic
        } else {
            Self::Literal(value)
        }
    }
}

fn option_loads_library(setting: Option<Setting<'_>>) -> bool {
    match setting {
        None => false,
        Some(Setting::Dynamic) => true,
        Some(Setting::Literal(value)) => match scalar(value) {
            Some(v) => !v.is_empty() && !v.eq_ignore_ascii_case("none"),
            None => true,
        },
    }
}

/// Resolve first-value precedence before expanding any commands or checking
/// native library providers. An explicit "none" still occupies the slot.
#[derive(Default)]
struct Helpers<'a> {
    proxy: Option<Setting<'a>>,
    jump: Option<Setting<'a>>,
    known_hosts: Option<Setting<'a>>,
    local: Option<Setting<'a>>,
    permit_local: Option<Setting<'a>>,
    pkcs11_flag: Option<Setting<'a>>,
    pkcs11_option: Option<Setting<'a>>,
    security_key: Option<Setting<'a>>,
    unknown_setting: bool,
}

impl<'a> Helpers<'a> {
    fn set(&mut self, key: &str, value: Setting<'a>) {
        let slot = if key.eq_ignore_ascii_case("ProxyCommand") {
            &mut self.proxy
        } else if key.eq_ignore_ascii_case("ProxyJump") {
            if self.proxy.is_none() {
                self.jump.get_or_insert(value);
            }
            return;
        } else if key.eq_ignore_ascii_case("KnownHostsCommand") {
            &mut self.known_hosts
        } else if key.eq_ignore_ascii_case("LocalCommand") {
            &mut self.local
        } else if key.eq_ignore_ascii_case("PermitLocalCommand") {
            &mut self.permit_local
        } else if key.eq_ignore_ascii_case("PKCS11Provider") {
            &mut self.pkcs11_option
        } else if key.eq_ignore_ascii_case("SecurityKeyProvider") {
            &mut self.security_key
        } else {
            return;
        };
        slot.get_or_insert(value);
    }

    /// OpenSSH's `-I` overwrites earlier `-I` flags and takes precedence over
    /// `-o PKCS11Provider`.
    fn set_pkcs11_flag(&mut self, value: Setting<'a>) {
        self.pkcs11_flag = Some(value);
    }

    fn commands(self) -> (Vec<Arg>, bool) {
        let mut unknown = self.unknown_setting;
        let local = match self.permit_local {
            Some(Setting::Literal(value)) => match scalar(value) {
                Some(v) if v.eq_ignore_ascii_case("yes") || v.eq_ignore_ascii_case("true") => {
                    self.local
                }
                Some(v) if v.eq_ignore_ascii_case("no") || v.eq_ignore_ascii_case("false") => None,
                _ => {
                    unknown |= self.local.is_some();
                    None
                }
            },
            None => None,
            Some(Setting::Dynamic) => {
                unknown |= self.local.is_some();
                None
            }
        };
        // An active jump preempts a later ProxyCommand. Unlike
        // ProxyCommand=none, ProxyJump=none leaves that command available.
        let proxy = match self.jump {
            None => self.proxy,
            Some(Setting::Literal(value)) => match scalar(value) {
                Some(v) if v.eq_ignore_ascii_case("none") => self.proxy,
                Some(_) => None,
                None => {
                    unknown |= self.proxy.is_some();
                    None
                }
            },
            Some(Setting::Dynamic) => {
                unknown |= self.proxy.is_some();
                None
            }
        };
        let pkcs11_loads = match self.pkcs11_flag {
            Some(Setting::Dynamic) => true,
            Some(Setting::Literal(value)) => !value.eq_ignore_ascii_case("none"),
            None => option_loads_library(self.pkcs11_option),
        };
        unknown |= pkcs11_loads || option_loads_library(self.security_key);

        let mut commands = Vec::new();
        for setting in [proxy, self.known_hosts, local].into_iter().flatten() {
            match setting {
                Setting::Dynamic => unknown = true,
                Setting::Literal(text) => {
                    let command = text.trim_end();
                    if !command.is_empty() && !command.eq_ignore_ascii_case("none") {
                        commands.push(Arg::Known(command.to_owned()));
                    }
                }
            }
        }
        (commands, unknown)
    }
}

#[derive(Default)]
struct Client<'a> {
    host: Option<&'a str>,
    host_seen: bool,
    hostname: Option<Setting<'a>>,
    user: Option<&'a str>,
    port: Option<&'a str>,
    no_command: bool,
    skip_helpers: bool,
    session_default: Option<bool>,
    remote_command_none: Option<bool>,
    helpers: Helpers<'a>,
}

impl<'a> Client<'a> {
    // The first explicit user and port win, including a login in user@host.
    fn destination(&mut self, word: &'a str) -> Option<()> {
        if word.contains(['/', ' ', '\n', '\t']) {
            return None;
        }
        let host = if let Some((user, host)) = word.rsplit_once('@') {
            if user.is_empty() {
                return None;
            }
            self.user.get_or_insert(user);
            host
        } else {
            word
        };
        self.host = Some(host);
        Some(())
    }

    fn option(&mut self, letter: char, value: &'a str, dynamic: bool) {
        match letter {
            'G' | 'V' | 'Q' | 'Z' => self.skip_helpers = true,
            'O' => {
                self.no_command = true;
                self.skip_helpers = true;
            }
            'N' | 's' | 'W' => self.no_command = true,
            'I' => self.helpers.set_pkcs11_flag(Setting::new(value, dynamic)),
            'J' => self.helpers.set("ProxyJump", Setting::new(value, dynamic)),
            'l' | 'p' => self.identity(letter, value, dynamic),
            'o' => self.config(value, dynamic),
            _ => {}
        }
    }

    fn identity(&mut self, letter: char, value: &'a str, dynamic: bool) {
        let slot = if letter == 'l' {
            &mut self.user
        } else {
            &mut self.port
        };
        if dynamic {
            self.no_command |= slot.is_none();
        } else {
            slot.get_or_insert(value);
        }
    }

    fn identity_option(&mut self, letter: char, field: &'a str, dynamic: bool) {
        if dynamic {
            self.identity(letter, field, true);
        } else if let Some(value) = scalar(field) {
            self.identity(letter, value, false);
        } else {
            self.no_command = true;
        }
    }

    fn config(&mut self, value: &'a str, dynamic: bool) {
        let (key, field) = setting_parts(value);
        self.helpers.set(key, Setting::new(field, dynamic));
        if key.eq_ignore_ascii_case("SessionType") {
            let parsed = (!dynamic).then(|| scalar(field)).flatten();
            if !dynamic && parsed.is_none() {
                self.no_command = true;
            }
            self.session_default
                .get_or_insert(parsed.is_some_and(|v| v.eq_ignore_ascii_case("default")));
        } else if key.eq_ignore_ascii_case("User") {
            self.identity_option('l', field, dynamic);
        } else if key.eq_ignore_ascii_case("Port") {
            self.identity_option('p', field, dynamic);
        } else if key.eq_ignore_ascii_case("HostName") {
            if !dynamic && scalar(field).is_none() {
                self.no_command = true;
            } else {
                self.hostname.get_or_insert(Setting::new(field, dynamic));
            }
        } else if key.eq_ignore_ascii_case("RemoteCommand") {
            self.remote_command_none
                .get_or_insert(!dynamic && field.trim_end().eq_ignore_ascii_case("none"));
        } else if dynamic {
            // A known option name such as IdentityFile leaves the destination
            // intact even when the value is expanded by the shell.
            let unknown_key = field.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric());
            if unknown_key {
                self.no_command = true;
                self.helpers.unknown_setting = true;
            }
        }
    }

    /// Consume an option cluster and any separate value. Only a known
    /// boundary is safe to use when reconstructing a remote command.
    fn flags(
        &mut self,
        flags: &'a str,
        unit: &'a Unit,
        at: &mut usize,
        dynamic: bool,
    ) -> Option<()> {
        for (index, letter) in flags.char_indices() {
            if ssh_valued("ssh").contains(letter) {
                let rest = &flags[index + letter.len_utf8()..];
                if rest.is_empty() {
                    let arg = unit.args.get(*at)?;
                    let splits = may_split(arg, unit.shell);
                    *at += 1;
                    if splits {
                        // A splittable value makes the remote command boundary
                        // uncertain, but we still record option-level effects
                        // and keep scanning later client options.
                        self.no_command = true;
                        self.option(letter, arg.text(), true);
                    } else {
                        let text = match arg {
                            Arg::Template { text, .. } => text.as_str(),
                            _ => arg.text(),
                        };
                        self.option(letter, text, arg.known().is_none());
                    }
                } else {
                    self.option(letter, rest, dynamic);
                }
                return Some(());
            }
            match letter {
                'N' | 's' | 'G' | 'V' | 'Z' => self.option(letter, "", false),
                c if "46AaCfgKkMnqTtvXxYy".contains(c) => {}
                _ => {
                    self.no_command = true;
                    return None;
                }
            }
        }
        Some(())
    }

    fn scan(&mut self, unit: &'a Unit, at: &mut usize) -> Option<()> {
        let mut options = true;
        while let Some(arg) = unit.args.get(*at) {
            let word = match arg {
                Arg::Known(word) => word,
                // A literal option prefix with an attached, single-word value.
                Arg::Template { text, .. }
                    if options && text.starts_with('-') && !may_split(arg, unit.shell) =>
                {
                    text
                }
                _ if !self.host_seen => {
                    // Unknown destination or flag: the remote command cannot be
                    // unpacked, but options immediately after the destination
                    // still belong to the client.
                    self.no_command = true;
                    self.host_seen = true;
                    *at += 1;
                    continue;
                }
                _ => break,
            };
            if options && word == "--" {
                options = false;
                *at += 1;
            } else if options && word.starts_with('-') && word.len() > 1 {
                *at += 1;
                self.flags(word.strip_prefix('-')?, unit, at, arg.is_unknown())?;
            } else if !self.host_seen {
                self.host_seen = true;
                if self.destination(word).is_none() {
                    self.no_command = true;
                }
                *at += 1;
            } else {
                break;
            }
        }
        Some(())
    }

    fn executor(self) -> Option<Executor> {
        let host = self.host?;
        if self.skip_helpers
            || self.no_command
            || self.session_default == Some(false)
            || self.remote_command_none == Some(false)
            || host.is_empty()
            || host.starts_with('-')
            || self.user == Some("")
        {
            return None;
        }
        let resolved_host = match self.hostname {
            None => host.to_owned(),
            Some(Setting::Dynamic) => return None,
            Some(Setting::Literal(raw)) => expand_hostname(scalar(raw)?, host)?,
        };
        let port = match self.port {
            Some(value) => Some(value.parse::<u16>().ok().filter(|&p| p != 0)?),
            None => None,
        };
        Some(Executor::Ssh {
            host: resolved_host.into(),
            user: self.user.map(Into::into),
            port,
        })
    }
}

/// Return enabled helper commands and whether any effects remain unknown.
/// Print-only (`-G`, `-V`, `-Q`, `-Z`) and multiplex control (`-O`) requests
/// do not start connection helpers.
pub(crate) fn client_helpers(unit: &Unit) -> Option<(Vec<Arg>, bool)> {
    let mut at = 0;
    let mut client = Client::default();
    let complete = client.scan(unit, &mut at).is_some();
    if client.skip_helpers {
        return None;
    }
    let (commands, unknown) = client.helpers.commands();
    Some((commands, unknown || !complete))
}

/// SSH joins the expanded arguments with spaces, without shell-quoting them again.
pub(crate) fn ssh_invocation(unit: &Unit, budget: usize) -> SshInvocation {
    let mut client = Client::default();
    let mut at = 0;
    if client.scan(unit, &mut at).is_none() {
        return SshInvocation::Unavailable;
    }
    let Some(executor) = client.executor() else {
        return SshInvocation::Unavailable;
    };
    let mut command = String::new();
    for (index, arg) in unit.args[at..].iter().enumerate() {
        let Some(word) = arg.known() else {
            return SshInvocation::Unavailable;
        };
        let added = word.len().saturating_add(usize::from(index > 0));
        if command.len().saturating_add(added) > budget {
            return SshInvocation::OverBudget;
        }
        if index > 0 {
            command.push(' ');
        }
        command.push_str(word);
    }
    if command.trim().is_empty() {
        SshInvocation::Unavailable
    } else {
        SshInvocation::Ready(executor, command)
    }
}
