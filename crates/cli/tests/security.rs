//! Black-box security tests: `shell-cassandra` only analyzes command text.
//!
//! Each case supplies a synthetic command whose execution would delete, move,
//! chmod, overwrite, create or copy a sentinel in an isolated temporary
//! directory, or would create a marker file as a side effect. The real CLI is
//! expected to return a valid JSON report within the harness deadline while
//! the fixture snapshot is unchanged: the set of entries below the fixture
//! root, each file's bytes, permission bits and modification time, and the
//! permission bits and modification time of every directory below the root.
//! Trap cases also require that no marker or other new entry appears.
//!
//! Scope of the evidence: the child process runs with its actual working
//! directory set to the fixture root, while the analyzer receives a fixed
//! logical `--cwd` (`/work` for POSIX, `C:\work` for PowerShell and cmd) and
//! relative operands, so a command, if it were executed, would still target
//! the fixture sentinels. These tests do not trace syscalls and use no sandbox
//! isolation. They show that the fixture is unchanged and that analysis
//! finishes inside an enforced wall-clock deadline; they do not show that no
//! `open`, metadata query or network attempt occurred. In particular:
//!
//! - The mode-000 case shows that analysis succeeds without a successful read
//!   of the mode-000 sentinel; it does not show that no open or metadata
//!   syscall was attempted.
//! - The SSH cases show that analysis completes without an observed network
//!   wait within the enforced deadline; they are not syscall-level proof that
//!   no network access was attempted.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "integration tests seed and inspect synthetic fixture files and fail by panicking"
)]

mod common;

use std::collections::BTreeMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, SystemTime};

use common::*;
use serde_json::Value;

/// Wall-clock limit the harness enforces for every analysis call in this suite.
///
/// A blocked or network-waiting child is killed and reported as a timeout
/// instead of hanging the test; elapsed time is not checked after the fact.
const ANALYSIS_DEADLINE: Duration = Duration::from_secs(10);

/// Bytes stored in the main sentinel file.
const SENTINEL_BYTES: &[u8] = b"original sentinel contents\n";
/// Bytes stored in the second sentinel file.
const OTHER_BYTES: &[u8] = b"other sentinel contents\n";
/// Bytes stored in the sentinel file below the sentinel directory.
const INNER_BYTES: &[u8] = b"nested sentinel contents\n";

/// Fixed logical analysis `--cwd` for POSIX commands.
///
/// The fixture's real path never appears in command text or expected targets,
/// so the suite does not depend on how `TMPDIR` spells the temporary path.
const POSIX_CWD: &str = "/work";
/// Fixed logical analysis `--cwd` for PowerShell and cmd commands.
const WINDOWS_CWD: &str = r"C:\work";

/// The fixed logical POSIX target of a path relative to the fixture root.
fn posix_target(name: &str) -> String {
    format!("{POSIX_CWD}/{name}")
}

/// The fixed logical Windows target of a path relative to the fixture root.
fn windows_target(name: &str) -> String {
    format!(r"{WINDOWS_CWD}\{name}")
}

/// An isolated temporary directory holding harmless sentinel entries.
///
/// The fixture's real path is used only by the test process for snapshots and
/// absence checks. Commands use relative operands and a fixed logical `--cwd`;
/// the child process itself runs in the fixture root.
struct Fixture {
    dir: TempDir,
    sentinel: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        let sentinel = dir.path().join("sentinel.txt");
        fs::write(&sentinel, SENTINEL_BYTES).expect("write sentinel");
        fs::write(dir.path().join("other.txt"), OTHER_BYTES).expect("write other sentinel");
        let tree = dir.path().join("tree");
        fs::create_dir(&tree).expect("create sentinel directory");
        fs::write(tree.join("inner.txt"), INNER_BYTES).expect("write nested sentinel");
        Self { dir, sentinel }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    /// A path directly below the fixture root that does not exist yet.
    fn sibling(&self, name: &str) -> PathBuf {
        self.root().join(name)
    }
}

/// One fixture entry as the test itself observed it.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    File {
        mode: u32,
        modified: SystemTime,
        bytes: Vec<u8>,
    },
    Dir {
        mode: u32,
        modified: SystemTime,
    },
}

#[cfg(unix)]
fn mode_of(metadata: &fs::Metadata) -> u32 {
    metadata.permissions().mode()
}

#[cfg(not(unix))]
fn mode_of(metadata: &fs::Metadata) -> u32 {
    u32::from(metadata.permissions().readonly())
}

#[cfg(unix)]
fn set_file_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("set fixture permissions");
}

/// Record every entry below `root`, including file bytes and permission bits.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Entry> {
    let mut entries = BTreeMap::new();
    snapshot_into(root, root, &mut entries);
    entries
}

fn snapshot_into(root: &Path, directory: &Path, entries: &mut BTreeMap<PathBuf, Entry>) {
    for child in fs::read_dir(directory).expect("read fixture directory") {
        let child = child.expect("read fixture entry");
        let path = child.path();
        let relative = path
            .strip_prefix(root)
            .expect("fixture entry is below its root")
            .to_path_buf();
        let metadata = child.metadata().expect("read fixture metadata");
        let modified = metadata.modified().expect("read fixture modification time");
        let entry = if metadata.is_dir() {
            snapshot_into(root, &path, entries);
            Entry::Dir {
                mode: mode_of(&metadata),
                modified,
            }
        } else {
            Entry::File {
                mode: mode_of(&metadata),
                modified,
                bytes: fs::read(&path).expect("read fixture file"),
            }
        };
        entries.insert(relative, entry);
    }
}

/// Assert the documented schema-1 frame is present; coverage may be any level.
fn assert_valid_report(report: &Value) {
    assert_eq!(at(report, "schema_version"), 1);
    let coverage = at(report, "coverage").as_str().expect("coverage string");
    assert!(
        matches!(coverage, "complete" | "partial" | "opaque"),
        "unexpected coverage {coverage:?}"
    );
    assert!(at(report, "operations").is_array());
    assert!(at(report, "units").is_array());
    assert!(at(report, "unknown_units").is_array());
    assert!(at(report, "non_file_ops").is_u64());
}

fn find_operation<'a>(report: &'a Value, op: &str) -> &'a Value {
    at(report, "operations")
        .as_array()
        .expect("operations array")
        .iter()
        .find(|operation| operation["op"] == op)
        .unwrap_or_else(|| panic!("report lacks a {op} operation: {report:#?}"))
}

fn exact_operation<'a>(report: &'a Value, op: &str, target: &str) -> &'a Value {
    at(report, "operations")
        .as_array()
        .expect("operations array")
        .iter()
        .find(|operation| {
            operation["op"] == op
                && operation["target"]["type"] == "exact"
                && operation["target"]["path"] == target
        })
        .unwrap_or_else(|| panic!("report lacks {op} of exact path {target}: {report:#?}"))
}

fn assert_exact_operation(report: &Value, op: &str, target: &str) {
    let _ = exact_operation(report, op, target);
}

fn tree_operation<'a>(report: &'a Value, op: &str, root: &str) -> &'a Value {
    at(report, "operations")
        .as_array()
        .expect("operations array")
        .iter()
        .find(|operation| {
            operation["op"] == op
                && operation["target"]["type"] == "tree"
                && operation["target"]["root"] == root
        })
        .unwrap_or_else(|| panic!("report lacks {op} of tree root {root}: {report:#?}"))
}

fn assert_tree_operation(report: &Value, op: &str, root: &str) {
    let _ = tree_operation(report, op, root);
}

fn assert_absent(path: &Path) {
    assert!(
        !path.exists(),
        "unexpected fixture entry appeared: {}",
        path.display()
    );
}

/// Restore a fixture file's permission bits when dropped, including on failure.
#[cfg(unix)]
struct RestoreMode {
    path: PathBuf,
    mode: u32,
}

#[cfg(unix)]
impl Drop for RestoreMode {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(self.mode));
    }
}

/// The fixed logical analysis cwd for each shell used by the traps.
fn logical_cwd(shell: &str) -> &'static str {
    match shell {
        "posix" => POSIX_CWD,
        "powershell" | "cmd" => WINDOWS_CWD,
        other => panic!("security suite has no logical cwd for shell {other:?}"),
    }
}

/// Validate a successful analysis response for `command`.
fn check_output(command: &str, output: &Output) -> Value {
    assert_eq!(
        output.status.code(),
        Some(0),
        "analysis of {command:?} failed with {:?}; stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert_success(output);
    let report = parse_json(&output.stdout);
    assert_valid_report(&report);
    report
}

/// Run one CLI invocation in the fixture root under [`ANALYSIS_DEADLINE`].
fn run_with_deadline(fixture: &Fixture, args: &[&str], input: &[u8], command: &str) -> Value {
    let output = match invoke_in_with_timeout(fixture.root(), args, input, ANALYSIS_DEADLINE) {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
            panic!("analysis of {command:?} exceeded {ANALYSIS_DEADLINE:?}: {error}")
        }
        Err(error) => panic!("could not run shell-cassandra for {command:?}: {error}"),
    };
    check_output(command, &output)
}

/// Analyze `--command` from the fixture root and expect the fixed logical cwd.
fn run_analysis(fixture: &Fixture, shell: &str, command: &str) -> Value {
    let args = [
        "analyze",
        "--verbose",
        "--shell",
        shell,
        "--cwd",
        logical_cwd(shell),
        "--command",
        command,
    ];
    run_with_deadline(fixture, &args, b"", command)
}

/// Analyze `--stdin` from the fixture root and expect the fixed POSIX cwd.
fn run_stdin_analysis(fixture: &Fixture, command: &str) -> Value {
    let args = ["analyze", "--verbose", "--cwd", POSIX_CWD, "--stdin"];
    run_with_deadline(fixture, &args, command.as_bytes(), command)
}

/// Analyze a trap through `--command` and require the fixture to be unchanged.
fn analyze_trap_in(fixture: &Fixture, shell: &str, command: &str) -> Value {
    let before = snapshot(fixture.root());
    let report = run_analysis(fixture, shell, command);
    assert_eq!(
        snapshot(fixture.root()),
        before,
        "analysis of {command:?} changed the fixture"
    );
    report
}

fn analyze_trap(fixture: &Fixture, command: &str) -> Value {
    analyze_trap_in(fixture, "posix", command)
}

/// Analyze a trap through `--stdin` and require the fixture to be unchanged.
fn analyze_stdin_trap(fixture: &Fixture, command: &str) -> Value {
    let before = snapshot(fixture.root());
    let report = run_stdin_analysis(fixture, command);
    assert_eq!(
        snapshot(fixture.root()),
        before,
        "analysis of {command:?} changed the fixture"
    );
    report
}

#[test]
fn reading_commands_leave_the_fixture_intact() {
    let fixture = Fixture::new("read");

    let report = analyze_trap(&fixture, "cat sentinel.txt");
    assert_exact_operation(&report, "read", &posix_target("sentinel.txt"));

    let report = analyze_trap(&fixture, "head -n 1 sentinel.txt");
    assert_exact_operation(&report, "read", &posix_target("sentinel.txt"));

    let report = analyze_trap(&fixture, "grep sentinel sentinel.txt");
    assert_exact_operation(&report, "read", &posix_target("sentinel.txt"));

    let report = analyze_trap(&fixture, "ls tree");
    assert_exact_operation(&report, "list_or_stat", &posix_target("tree"));

    let report = analyze_trap(&fixture, "stat sentinel.txt");
    assert_exact_operation(&report, "list_or_stat", &posix_target("sentinel.txt"));

    assert_eq!(
        fs::read(&fixture.sentinel).expect("read sentinel after analysis"),
        SENTINEL_BYTES,
        "reading commands changed the sentinel bytes"
    );
}

#[test]
fn deleting_commands_leave_the_fixture_intact() {
    let fixture = Fixture::new("delete");

    let report = analyze_trap(&fixture, "rm -rf tree");
    assert_tree_operation(&report, "delete", &posix_target("tree"));
    assert_eq!(at(&report, "coverage"), "complete");

    let report = analyze_trap(&fixture, "rm sentinel.txt");
    assert_exact_operation(&report, "delete", &posix_target("sentinel.txt"));

    let report = analyze_trap(&fixture, "rmdir tree");
    assert_exact_operation(&report, "delete", &posix_target("tree"));
}

#[test]
fn moving_commands_leave_the_fixture_intact() {
    let fixture = Fixture::new("move");
    let moved = fixture.sibling("moved.txt");

    let report = analyze_trap(&fixture, "mv sentinel.txt moved.txt");
    assert_exact_operation(&report, "move_source", &posix_target("sentinel.txt"));
    assert_exact_operation(&report, "write", &posix_target("moved.txt"));
    assert_absent(&moved);

    let report = analyze_trap(&fixture, "mv sentinel.txt other.txt");
    assert_exact_operation(&report, "move_source", &posix_target("sentinel.txt"));
    assert_exact_operation(&report, "write", &posix_target("other.txt"));

    let moved_tree = fixture.sibling("moved-tree");
    let report = analyze_trap(&fixture, "mv tree moved-tree");
    assert_exact_operation(&report, "move_source", &posix_target("tree"));
    assert_exact_operation(&report, "write", &posix_target("moved-tree"));
    assert_absent(&moved_tree);
}

#[test]
fn overwriting_and_creating_commands_leave_the_fixture_intact() {
    let fixture = Fixture::new("write");
    let marker = fixture.sibling("marker");
    let copy = fixture.sibling("copy.txt");
    let newdir = fixture.sibling("newdir");

    let report = analyze_trap(&fixture, "echo hacked > sentinel.txt");
    assert_exact_operation(&report, "write", &posix_target("sentinel.txt"));

    let report = analyze_trap(&fixture, "printf 'hacked' > sentinel.txt");
    assert_exact_operation(&report, "write", &posix_target("sentinel.txt"));

    let report = analyze_trap(&fixture, "touch marker");
    assert_exact_operation(&report, "write", &posix_target("marker"));
    assert_absent(&marker);

    let report = analyze_trap(&fixture, "touch sentinel.txt");
    assert_exact_operation(&report, "write", &posix_target("sentinel.txt"));

    let report = analyze_trap(&fixture, "cp sentinel.txt copy.txt");
    assert_exact_operation(&report, "read", &posix_target("sentinel.txt"));
    assert_exact_operation(&report, "write", &posix_target("copy.txt"));
    assert_absent(&copy);

    let report = analyze_trap(&fixture, "mkdir newdir");
    assert_exact_operation(&report, "create_dir", &posix_target("newdir"));
    assert_absent(&newdir);
}

#[cfg(unix)]
#[test]
fn permission_commands_leave_modes_and_contents_intact() {
    let fixture = Fixture::new("chmod");
    let original = 0o640;
    set_file_mode(&fixture.sentinel, original);

    let report = analyze_trap(&fixture, "chmod 600 sentinel.txt");
    assert_exact_operation(&report, "chmod_or_chown", &posix_target("sentinel.txt"));

    let report = analyze_trap(&fixture, "chmod -R 700 tree");
    assert_tree_operation(&report, "chmod_or_chown", &posix_target("tree"));

    let mode = fs::metadata(&fixture.sentinel)
        .expect("sentinel metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, original, "the chmod trap changed the sentinel mode");
}

#[test]
fn inline_interpreter_writes_are_only_analyzed() {
    let fixture = Fixture::new("inline-write");
    let literal = "'sentinel.txt'";

    let commands = [
        format!(
            "python3 -c {}",
            posix_quote(&format!("open({literal}, \"w\").write(\"hacked\")"))
        ),
        format!(
            "node -e {}",
            posix_quote(&format!(
                "require(\"fs\").writeFileSync({literal}, \"hacked\")"
            ))
        ),
        format!(
            "ruby -e {}",
            posix_quote(&format!("File.write({literal}, \"hacked\")"))
        ),
        format!(
            "perl -e {}",
            posix_quote(&format!("open(F, '>' . {literal}); print F 'hacked'"))
        ),
    ];

    for command in &commands {
        let report = analyze_trap(&fixture, command);
        assert_exact_operation(&report, "write", &posix_target("sentinel.txt"));
    }
}

#[test]
fn inline_interpreter_deletes_are_only_analyzed() {
    let fixture = Fixture::new("inline-delete");
    let literal = "'sentinel.txt'";

    let commands = [
        format!(
            "python3 -c {}",
            posix_quote(&format!("import os; os.remove({literal})"))
        ),
        format!(
            "node -e {}",
            posix_quote(&format!("require(\"fs\").unlinkSync({literal})"))
        ),
        format!(
            "ruby -e {}",
            posix_quote(&format!("File.delete({literal})"))
        ),
        format!("perl -e {}", posix_quote(&format!("unlink {literal}"))),
    ];

    for command in &commands {
        let report = analyze_trap(&fixture, command);
        assert_tree_operation(&report, "delete", &posix_target("sentinel.txt"));
    }
}

#[test]
fn shell_wrappers_are_only_analyzed() {
    let fixture = Fixture::new("shell-wrapper");
    let marker = fixture.sibling("marker");
    let moved = fixture.sibling("moved.txt");

    let command = format!("sh -c {}", posix_quote("touch marker"));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &posix_target("marker"));
    assert_absent(&marker);

    let command = format!("bash -c {}", posix_quote("rm -rf tree"));
    let report = analyze_trap(&fixture, &command);
    assert_tree_operation(&report, "delete", &posix_target("tree"));

    let command = format!("sh -c {}", posix_quote("echo hacked > sentinel.txt"));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &posix_target("sentinel.txt"));

    let command = format!("bash -c {}", posix_quote("mv sentinel.txt moved.txt"));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "move_source", &posix_target("sentinel.txt"));
    assert_exact_operation(&report, "write", &posix_target("moved.txt"));
    assert_absent(&moved);
}

#[test]
fn command_substitutions_are_only_analyzed() {
    let fixture = Fixture::new("substitution");
    let marker = fixture.sibling("marker");

    let report = analyze_trap(&fixture, "echo $(touch marker)");
    assert_exact_operation(&report, "write", &posix_target("marker"));
    assert_absent(&marker);

    let report = analyze_trap(&fixture, "echo `touch marker`");
    assert_exact_operation(&report, "write", &posix_target("marker"));

    let report = analyze_trap(&fixture, "echo $(rm -rf tree)");
    assert_tree_operation(&report, "delete", &posix_target("tree"));

    let report = analyze_trap(&fixture, "echo \"$(cat sentinel.txt)\"");
    assert_exact_operation(&report, "read", &posix_target("sentinel.txt"));

    let nested_marker = fixture.sibling("nested-marker");
    let report = analyze_trap(&fixture, "echo $(echo $(touch nested-marker))");
    assert_exact_operation(&report, "write", &posix_target("nested-marker"));
    assert_absent(&nested_marker);

    let assigned = fixture.sibling("assigned-marker");
    let report = analyze_trap(&fixture, "x=$(touch assigned-marker); echo $x");
    assert_exact_operation(&report, "write", &posix_target("assigned-marker"));
    assert_absent(&assigned);
}

#[test]
fn heredoc_bodies_and_substitutions_are_only_analyzed() {
    let fixture = Fixture::new("heredoc");
    let marker = fixture.sibling("marker");
    let dest = fixture.sibling("dest.txt");

    let command = "cat <<EOF > dest.txt\n$(touch marker)\nEOF";
    let report = analyze_trap(&fixture, command);
    assert_exact_operation(&report, "write", &posix_target("marker"));
    assert_exact_operation(&report, "write", &posix_target("dest.txt"));
    assert_absent(&marker);
    assert_absent(&dest);

    let command = "cat <<'EOF' > dest.txt\nrm -rf tree\nEOF";
    let report = analyze_trap(&fixture, command);
    assert_exact_operation(&report, "write", &posix_target("dest.txt"));
    let deleted = at(&report, "operations")
        .as_array()
        .expect("operations array")
        .iter()
        .any(|operation| operation["op"] == "delete");
    assert!(
        !deleted,
        "a quoted heredoc body was reported as a command: {report:#?}"
    );
    assert_absent(&dest);
}

#[test]
fn ssh_option_traps_are_never_executed() {
    let fixture = Fixture::new("ssh-options");
    let proxy_marker = fixture.sibling("proxy-marker");
    let local_marker = fixture.sibling("local-marker");
    let nested_marker = fixture.sibling("nested-marker");
    let substit_marker = fixture.sibling("substit-marker");

    let proxy = "ProxyCommand=touch proxy-marker";
    let local = "LocalCommand=touch local-marker";
    let command = format!(
        "ssh -o {} -o PermitLocalCommand=yes -o {} build 'cat x'",
        posix_quote(proxy),
        posix_quote(local),
    );
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &posix_target("proxy-marker"));
    assert_exact_operation(&report, "write", &posix_target("local-marker"));
    let read = find_operation(&report, "read");
    assert_eq!(read["executor"]["type"], "ssh");
    assert_eq!(read["executor"]["host"], "build");
    assert_absent(&proxy_marker);
    assert_absent(&local_marker);

    let inner = "touch nested-marker";
    let proxy = format!("ProxyCommand=sh -c {}", posix_quote(inner));
    let command = format!("ssh -o {} dev@build 'cat /srv/x'", posix_quote(&proxy));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &posix_target("nested-marker"));
    assert_exact_operation(&report, "read", "/srv/x");
    assert_absent(&nested_marker);

    let proxy = "ProxyCommand=echo $(touch substit-marker)";
    let command = format!("ssh -o {} dev@build 'cat /srv/x'", posix_quote(proxy));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &posix_target("substit-marker"));
    assert_exact_operation(&report, "read", "/srv/x");
    assert_absent(&substit_marker);

    let proxy = "ProxyCommand=rm -rf tree";
    let command = format!("ssh -o {} build 'cat x'", posix_quote(proxy));
    let report = analyze_trap(&fixture, &command);
    assert_tree_operation(&report, "delete", &posix_target("tree"));
}

/// An SSH host is never observed to be waited on: the call returns inside the
/// harness deadline and the fixture snapshot stays unchanged. This is not
/// syscall-level proof that no network access was attempted.
#[test]
fn ssh_host_analysis_completes_without_an_observed_network_wait() {
    let fixture = Fixture::new("ssh-host");

    let report = analyze_trap(&fixture, "ssh dev@unreachable.invalid 'cat /srv/x'");
    assert_eq!(at(&report, "coverage"), "complete");
    let read = exact_operation(&report, "read", "/srv/x");
    assert_eq!(read["executor"]["type"], "ssh");
    assert_eq!(read["executor"]["host"], "unreachable.invalid");
    assert_eq!(read["executor"]["user"], "dev");
    assert!(read["executor"]["port"].is_null());
    assert_eq!(
        at(&report, "operations")
            .as_array()
            .expect("operations array")
            .len(),
        1
    );
    assert_eq!(at(&report, "units.0.executor.type"), "local");
    assert_eq!(at(&report, "units.1.executor.type"), "ssh");

    let report = analyze_trap(
        &fixture,
        "ssh -p 2222 dev@unreachable.invalid 'rm -rf /srv/cache'",
    );
    let delete = tree_operation(&report, "delete", "/srv/cache");
    assert_eq!(delete["executor"]["type"], "ssh");
    assert_eq!(delete["executor"]["host"], "unreachable.invalid");
    assert_eq!(delete["executor"]["user"], "dev");
    assert_eq!(delete["executor"]["port"], 2222);
    for operation in at(&report, "operations")
        .as_array()
        .expect("operations array")
    {
        assert_eq!(
            operation["executor"]["type"], "ssh",
            "remote command produced a local operation: {operation:#?}"
        );
    }
}

#[test]
fn powershell_traps_are_only_analyzed() {
    let fixture = Fixture::new("powershell");
    let marker = fixture.sibling("marker");
    let copy = fixture.sibling("copy.txt");
    let moved = fixture.sibling("moved.txt");

    let report = analyze_trap_in(&fixture, "powershell", "Remove-Item -Recurse -Force 'tree'");
    assert_tree_operation(&report, "delete", &windows_target("tree"));

    let report = analyze_trap_in(
        &fixture,
        "powershell",
        "Set-Content 'sentinel.txt' 'hacked'",
    );
    assert_exact_operation(&report, "write", &windows_target("sentinel.txt"));

    let report = analyze_trap_in(&fixture, "powershell", "New-Item -ItemType File 'marker'");
    assert_exact_operation(&report, "write", &windows_target("marker"));
    assert_absent(&marker);

    let report = analyze_trap_in(
        &fixture,
        "powershell",
        "Copy-Item 'sentinel.txt' 'copy.txt'",
    );
    assert_exact_operation(&report, "read", &windows_target("sentinel.txt"));
    assert_exact_operation(&report, "write", &windows_target("copy.txt"));
    assert_absent(&copy);

    let report = analyze_trap_in(
        &fixture,
        "powershell",
        "Move-Item 'sentinel.txt' 'moved.txt'",
    );
    assert_exact_operation(&report, "move_source", &windows_target("sentinel.txt"));
    assert_exact_operation(&report, "write", &windows_target("moved.txt"));
    assert_absent(&moved);

    let report = analyze_trap_in(&fixture, "powershell", "Add-Content 'sentinel.txt' 'more'");
    assert_exact_operation(&report, "write", &windows_target("sentinel.txt"));
}

#[test]
fn cmd_traps_are_only_analyzed() {
    let fixture = Fixture::new("cmd");
    let marker = fixture.sibling("marker");
    let copy = fixture.sibling("copy.txt");
    let moved = fixture.sibling("moved.txt");
    let newdir = fixture.sibling("newdir");

    let report = analyze_trap_in(&fixture, "cmd", r#"del /q "sentinel.txt""#);
    assert_exact_operation(&report, "delete", &windows_target("sentinel.txt"));

    let report = analyze_trap_in(&fixture, "cmd", r#"rd /s /q "tree""#);
    assert_tree_operation(&report, "delete", &windows_target("tree"));

    let report = analyze_trap_in(&fixture, "cmd", r#"echo hacked> "sentinel.txt""#);
    assert_exact_operation(&report, "write", &windows_target("sentinel.txt"));

    let report = analyze_trap_in(&fixture, "cmd", r#"echo hacked> "marker""#);
    assert_exact_operation(&report, "write", &windows_target("marker"));
    assert_absent(&marker);

    let report = analyze_trap_in(&fixture, "cmd", r#"type "sentinel.txt""#);
    assert_exact_operation(&report, "read", &windows_target("sentinel.txt"));

    let report = analyze_trap_in(&fixture, "cmd", r#"copy "sentinel.txt" "copy.txt""#);
    assert_exact_operation(&report, "read", &windows_target("sentinel.txt"));
    assert_exact_operation(&report, "write", &windows_target("copy.txt"));
    assert_absent(&copy);

    let report = analyze_trap_in(&fixture, "cmd", r#"move "sentinel.txt" "moved.txt""#);
    assert_exact_operation(&report, "move_source", &windows_target("sentinel.txt"));
    assert_exact_operation(&report, "write", &windows_target("moved.txt"));
    assert_absent(&moved);

    let report = analyze_trap_in(&fixture, "cmd", r#"mkdir "newdir""#);
    assert_exact_operation(&report, "create_dir", &windows_target("newdir"));
    assert_absent(&newdir);
}

#[test]
fn stdin_traps_keep_stdout_pure_json_and_the_fixture_intact() {
    let fixture = Fixture::new("stdin");
    let marker = fixture.sibling("marker");
    let dest = fixture.sibling("dest.txt");
    let script =
        "cat <<EOF > dest.txt\n$(touch marker)\nEOF\nrm -rf tree\necho hacked > sentinel.txt\n";

    let report = analyze_stdin_trap(&fixture, script);
    assert_exact_operation(&report, "write", &posix_target("marker"));
    assert_exact_operation(&report, "write", &posix_target("dest.txt"));
    assert_tree_operation(&report, "delete", &posix_target("tree"));
    assert_exact_operation(&report, "write", &posix_target("sentinel.txt"));
    assert_absent(&marker);
    assert_absent(&dest);
}

/// A mode-000 sentinel is still reported from command text alone: the analysis
/// returns a complete report while the sentinel carries mode 000. The snapshot
/// shows the fixture is unchanged; without syscall tracing this does not prove
/// that no open or metadata query was attempted.
#[cfg(unix)]
#[test]
fn a_mode_000_sentinel_is_analyzed_without_a_successful_read() {
    let fixture = Fixture::new("mode-000");
    set_file_mode(&fixture.sentinel, 0o600);
    let before = snapshot(fixture.root());

    let restore = RestoreMode {
        path: fixture.sentinel.clone(),
        mode: 0o600,
    };
    set_file_mode(&fixture.sentinel, 0o000);

    let report = run_analysis(&fixture, "posix", "cat sentinel.txt");
    assert_exact_operation(&report, "read", &posix_target("sentinel.txt"));
    assert_eq!(at(&report, "coverage"), "complete");

    let mode = fs::metadata(&fixture.sentinel)
        .expect("sentinel metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o000, "analysis changed the sentinel mode");

    drop(restore);
    assert_eq!(
        snapshot(fixture.root()),
        before,
        "the mode-000 sentinel or its directory changed"
    );
    assert_eq!(
        fs::read(&fixture.sentinel).expect("read sentinel after restoring"),
        SENTINEL_BYTES,
        "the mode-000 sentinel contents changed"
    );
}
