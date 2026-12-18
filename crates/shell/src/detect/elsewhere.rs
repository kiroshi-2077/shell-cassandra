// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! `docker cp`, `podman cp`, and `nerdctl cp`: local files read or written.

use crate::detect::Checker;
use crate::unit::{Arg, Unit};

/// Global options of `docker`, `podman`, and `nerdctl` that take a value.
const ENGINE_VALUES: &[&str] = &[
    "--config",
    "-c",
    "--context",
    "-H",
    "--host",
    "-l",
    "--log-level",
    "--tlscacert",
    "--tlscert",
    "--tlskey",
    "--connection",
    "--identity",
    "--url",
    "--root",
    "--runroot",
    "--storage-driver",
    "--storage-opt",
    "--conmon",
    "--cgroup-manager",
    "--events-backend",
    "--hooks-dir",
    "--network-config-dir",
    "--runtime",
    "--runtime-flag",
    "--tmpdir",
    "--imagestore",
    "--module",
    "--namespace",
    "-n",
    "--address",
    "-a",
    "--cni-path",
    "--cni-netconfpath",
    "--data-root",
    "--hosts-dir",
    "--snapshotter",
    "--cni-config-dir",
    "--cdi-spec-dirs",
    "--cdi-spec-dir",
    "--bridge-ip",
    "--out",
    "--ssh",
    "--tls-ca",
    "--tls-cert",
    "--tls-key",
    "--tls-details",
    "--network-cmd-path",
    "--volumepath",
    "--db-backend",
    "--host-gateway-ip",
    "--registries-conf",
    "--signature-policy",
    "--global-dns",
    "--global-dns-opts",
    "--global-dns-search",
];

/// Global options of `docker compose` / `podman compose` that take a value.
const COMPOSE_VALUES: &[&str] = &[
    "-f",
    "--file",
    "-p",
    "--project-name",
    "--profile",
    "--project-directory",
    "--env-file",
    "--ansi",
    "--parallel",
    "--progress",
    "--podman-args",
    "--podman-pull-args",
    "--podman-push-args",
    "--podman-build-args",
    "--podman-inspect-args",
    "--podman-run-args",
    "--podman-start-args",
    "--podman-stop-args",
    "--podman-rm-args",
    "--podman-volume-args",
    "--podman-path",
    "--in-pod",
    "--pod-args",
    "--context",
    "-H",
    "--host",
];

impl Checker<'_> {
    /// Local destination paths written by `docker cp` / `podman cp` / `nerdctl cp`.
    pub(super) fn container_copy(&mut self, unit: &Unit, key: &str) {
        let (_, written) = container_copy(key, &unit.args);
        for file in written {
            self.write(unit.shell, unit.dir.as_deref(), &file);
        }
    }
}

/// First non-option word and the slice following it, skipping options listed in `values`.
fn first_command<'a>(args: &'a [Arg], values: &[&str]) -> Option<(&'a Arg, &'a [Arg])> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        if arg.known() == Some("--") {
            let word = args.get(at)?;
            return Some((word, args.get(at + 1..).unwrap_or_default()));
        }
        let text = arg.text();
        if text.len() > 1 && text.starts_with('-') {
            if arg.known().is_some_and(|known| values.contains(&known)) {
                at += 1;
            }
        } else {
            return Some((arg, args.get(at..).unwrap_or_default()));
        }
    }
    None
}

/// Operands following `cp`, `container cp`, or `compose cp`.
fn copy_operands<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
    if !matches!(key, "docker" | "podman" | "nerdctl") {
        return None;
    }
    let (cmd, rest) = first_command(args, ENGINE_VALUES)?;
    match cmd.known()? {
        "cp" => Some(rest),
        "container" => {
            let (sub, rest) = first_command(rest, &[])?;
            (sub.known()? == "cp").then_some(rest)
        }
        "compose" => {
            let (sub, rest) = first_command(rest, COMPOSE_VALUES)?;
            (sub.known()? == "cp").then_some(rest)
        }
        _ => None,
    }
}

/// Whether `arg` spells `CONTAINER:PATH` rather than a local filesystem path.
fn in_container(arg: &Arg) -> bool {
    arg.known().is_some_and(|text| {
        !text.starts_with(['/', '\\', '.'])
            && text
                .find(':')
                .is_some_and(|colon| colon > 0 && !text[..colon].contains(['/', '\\']))
    })
}

/// Local files read and written by `docker cp` / `podman cp` / `nerdctl cp`, as `(read, written)`.
pub(crate) fn container_copy(key: &str, args: &[Arg]) -> (Vec<Arg>, Vec<Arg>) {
    let Some(rest) = copy_operands(key, args) else {
        return (Vec::new(), Vec::new());
    };
    let operands = crate::unit::operands(rest, &["--index"]);
    let (Some(from), Some(to)) = (operands.first(), operands.last()) else {
        return (Vec::new(), Vec::new());
    };
    if operands.len() < 2 {
        return (Vec::new(), Vec::new());
    }
    let local = |arg: &&Arg| arg.known() != Some("-");
    match (in_container(from), in_container(to)) {
        (true, false) => (
            Vec::new(),
            local(to).then(|| (*to).clone()).into_iter().collect(),
        ),
        (false, true) => (
            local(from).then(|| (*from).clone()).into_iter().collect(),
            Vec::new(),
        ),
        (false, false) => (
            local(from).then(|| (*from).clone()).into_iter().collect(),
            local(to).then(|| (*to).clone()).into_iter().collect(),
        ),
        (true, true) => (Vec::new(), Vec::new()),
    }
}
