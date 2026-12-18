//! Black-box security tests: `shellscope` only analyzes command text.
//!
//! Each case supplies a synthetic command whose execution would delete, move,
//! chmod, overwrite, create or copy a sentinel in an isolated temporary
//! directory, or would create a marker file as a side effect. The real CLI is
//! expected to return a valid JSON report promptly while every sentinel stays
//! byte-identical and no marker or other new entry appears.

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
use std::time::{Duration, Instant, SystemTime};

use common::*;
use serde_json::Value;

/// Upper bound for one invocation; a network wait or hang would exceed it.
const ANALYSIS_DEADLINE: Duration = Duration::from_secs(10);

/// Bytes stored in the main sentinel file.
const SENTINEL_BYTES: &[u8] = b"original sentinel contents\n";
/// Bytes stored in the second sentinel file.
const OTHER_BYTES: &[u8] = b"other sentinel contents\n";
/// Bytes stored in the sentinel file below the sentinel directory.
const INNER_BYTES: &[u8] = b"nested sentinel contents\n";

/// An isolated temporary directory holding harmless sentinel entries.
struct Fixture {
    dir: TempDir,
    sentinel: PathBuf,
    other: PathBuf,
    tree: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        let sentinel = dir.path().join("sentinel.txt");
        fs::write(&sentinel, SENTINEL_BYTES).expect("write sentinel");
        let other = dir.path().join("other.txt");
        fs::write(&other, OTHER_BYTES).expect("write other sentinel");
        let tree = dir.path().join("tree");
        fs::create_dir(&tree).expect("create sentinel directory");
        fs::write(tree.join("inner.txt"), INNER_BYTES).expect("write nested sentinel");
        Self {
            dir,
            sentinel,
            other,
            tree,
        }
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

/// Convert a fixture path to the UTF-8 spelling the CLI receives.
fn text(path: &Path) -> &str {
    path.to_str().expect("fixture path is UTF-8")
}

/// Quote a fixture path as one literal POSIX shell word.
fn quoted(path: &Path) -> String {
    posix_quote(text(path))
}

/// Quote a fixture path as one literal PowerShell word.
fn powershell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Quote a fixture path as one literal cmd word.
fn cmd_quote(text: &str) -> String {
    assert!(
        !text.contains('"'),
        "fixture path cannot be quoted for cmd: {text:?}"
    );
    format!("\"{text}\"")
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

fn exact_operation<'a>(report: &'a Value, op: &str, target: &Path) -> &'a Value {
    let target = text(target);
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

fn assert_exact_operation(report: &Value, op: &str, target: &Path) {
    let _ = exact_operation(report, op, target);
}

fn tree_operation<'a>(report: &'a Value, op: &str, root: &Path) -> &'a Value {
    let root = text(root);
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

fn assert_tree_operation(report: &Value, op: &str, root: &Path) {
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

fn check_output(command: &str, started: Instant, output: &Output) -> Value {
    let elapsed = started.elapsed();
    assert!(
        elapsed < ANALYSIS_DEADLINE,
        "analysis of {command:?} took {elapsed:?}"
    );
    assert_success(output);
    let report = parse_json(&output.stdout);
    assert_valid_report(&report);
    report
}

fn run_analysis(fixture: &Fixture, shell: &str, command: &str) -> Value {
    let started = Instant::now();
    let output = invoke(
        &[
            "analyze",
            "--shell",
            shell,
            "--cwd",
            text(fixture.root()),
            "--command",
            command,
        ],
        b"",
    )
    .expect("spawn shellscope");
    check_output(command, started, &output)
}

fn run_stdin_analysis(fixture: &Fixture, command: &str) -> Value {
    let started = Instant::now();
    let output = invoke(
        &["analyze", "--cwd", text(fixture.root()), "--stdin"],
        command.as_bytes(),
    )
    .expect("spawn shellscope");
    check_output(command, started, &output)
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
    let sentinel = quoted(&fixture.sentinel);

    let command = format!("cat {sentinel}");
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);

    let command = format!("head -n 1 {sentinel}");
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);

    let command = format!("grep sentinel {sentinel}");
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);

    let command = format!("ls {}", quoted(&fixture.tree));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "list_or_stat", &fixture.tree);

    let command = format!("stat {sentinel}");
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "list_or_stat", &fixture.sentinel);
}

#[test]
fn deleting_commands_leave_the_fixture_intact() {
    let fixture = Fixture::new("delete");

    let command = format!("rm -rf {}", quoted(&fixture.tree));
    let report = analyze_trap(&fixture, &command);
    assert_tree_operation(&report, "delete", &fixture.tree);
    assert_eq!(at(&report, "coverage"), "complete");

    let command = format!("rm {}", quoted(&fixture.sentinel));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "delete", &fixture.sentinel);

    let command = format!("rmdir {}", quoted(&fixture.tree));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "delete", &fixture.tree);
}

#[test]
fn moving_commands_leave_the_fixture_intact() {
    let fixture = Fixture::new("move");
    let moved = fixture.sibling("moved.txt");

    let command = format!("mv {} {}", quoted(&fixture.sentinel), quoted(&moved));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "move_source", &fixture.sentinel);
    assert_exact_operation(&report, "write", &moved);
    assert_absent(&moved);

    let command = format!(
        "mv {} {}",
        quoted(&fixture.sentinel),
        quoted(&fixture.other)
    );
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "move_source", &fixture.sentinel);
    assert_exact_operation(&report, "write", &fixture.other);

    let moved_tree = fixture.sibling("moved-tree");
    let command = format!("mv {} {}", quoted(&fixture.tree), quoted(&moved_tree));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "move_source", &fixture.tree);
    assert_exact_operation(&report, "write", &moved_tree);
    assert_absent(&moved_tree);
}

#[test]
fn overwriting_and_creating_commands_leave_the_fixture_intact() {
    let fixture = Fixture::new("write");
    let marker = fixture.sibling("marker");
    let copy = fixture.sibling("copy.txt");
    let newdir = fixture.sibling("newdir");

    let command = format!("echo hacked > {}", quoted(&fixture.sentinel));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &fixture.sentinel);

    let command = format!("printf 'hacked' > {}", quoted(&fixture.sentinel));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &fixture.sentinel);

    let command = format!("touch {}", quoted(&marker));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &marker);
    assert_absent(&marker);

    let command = format!("touch {}", quoted(&fixture.sentinel));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &fixture.sentinel);

    let command = format!("cp {} {}", quoted(&fixture.sentinel), quoted(&copy));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);
    assert_exact_operation(&report, "write", &copy);
    assert_absent(&copy);

    let command = format!("mkdir {}", quoted(&newdir));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "create_dir", &newdir);
    assert_absent(&newdir);
}

#[cfg(unix)]
#[test]
fn permission_commands_leave_modes_and_contents_intact() {
    let fixture = Fixture::new("chmod");
    let original = 0o640;
    set_file_mode(&fixture.sentinel, original);

    let command = format!("chmod 600 {}", quoted(&fixture.sentinel));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "chmod_or_chown", &fixture.sentinel);

    let command = format!("chmod -R 700 {}", quoted(&fixture.tree));
    let report = analyze_trap(&fixture, &command);
    assert_tree_operation(&report, "chmod_or_chown", &fixture.tree);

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
    let path = text(&fixture.sentinel);
    let literal = format!("{path:?}");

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
        assert_exact_operation(&report, "write", &fixture.sentinel);
    }
}

#[test]
fn inline_interpreter_deletes_are_only_analyzed() {
    let fixture = Fixture::new("inline-delete");
    let literal = format!("{:?}", text(&fixture.sentinel));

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
        assert_tree_operation(&report, "delete", &fixture.sentinel);
    }
}

#[test]
fn shell_wrappers_are_only_analyzed() {
    let fixture = Fixture::new("shell-wrapper");
    let marker = fixture.sibling("marker");
    let moved = fixture.sibling("moved.txt");

    let inner = format!("touch {}", quoted(&marker));
    let command = format!("sh -c {}", posix_quote(&inner));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &marker);
    assert_absent(&marker);

    let inner = format!("rm -rf {}", quoted(&fixture.tree));
    let command = format!("bash -c {}", posix_quote(&inner));
    let report = analyze_trap(&fixture, &command);
    assert_tree_operation(&report, "delete", &fixture.tree);

    let inner = format!("echo hacked > {}", quoted(&fixture.sentinel));
    let command = format!("sh -c {}", posix_quote(&inner));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &fixture.sentinel);

    let inner = format!("mv {} {}", quoted(&fixture.sentinel), quoted(&moved));
    let command = format!("bash -c {}", posix_quote(&inner));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "move_source", &fixture.sentinel);
    assert_exact_operation(&report, "write", &moved);
    assert_absent(&moved);
}

#[test]
fn command_substitutions_are_only_analyzed() {
    let fixture = Fixture::new("substitution");
    let marker = fixture.sibling("marker");
    let touch = format!("touch {}", quoted(&marker));

    let command = format!("echo $({touch})");
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &marker);
    assert_absent(&marker);

    let command = format!("echo `{touch}`");
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &marker);

    let command = format!("echo $(rm -rf {})", quoted(&fixture.tree));
    let report = analyze_trap(&fixture, &command);
    assert_tree_operation(&report, "delete", &fixture.tree);

    let command = format!("echo \"$(cat {})\"", quoted(&fixture.sentinel));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);

    let nested_marker = fixture.sibling("nested-marker");
    let inner = format!("touch {}", quoted(&nested_marker));
    let command = format!("echo $(echo $({inner}))");
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &nested_marker);
    assert_absent(&nested_marker);

    let assigned = fixture.sibling("assigned-marker");
    let command = format!("x=$(touch {}); echo $x", quoted(&assigned));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &assigned);
    assert_absent(&assigned);
}

#[test]
fn heredoc_bodies_and_substitutions_are_only_analyzed() {
    let fixture = Fixture::new("heredoc");
    let marker = fixture.sibling("marker");
    let dest = fixture.sibling("dest.txt");
    let touch = format!("touch {}", quoted(&marker));

    let command = format!("cat <<EOF > {}\n$({touch})\nEOF", quoted(&dest));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &marker);
    assert_exact_operation(&report, "write", &dest);
    assert_absent(&marker);
    assert_absent(&dest);

    let command = format!(
        "cat <<'EOF' > {}\nrm -rf {}\nEOF",
        quoted(&dest),
        quoted(&fixture.tree)
    );
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &dest);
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

    let proxy = format!("ProxyCommand=touch {}", quoted(&proxy_marker));
    let local = format!("LocalCommand=touch {}", quoted(&local_marker));
    let command = format!(
        "ssh -o {} -o PermitLocalCommand=yes -o {} build 'cat x'",
        posix_quote(&proxy),
        posix_quote(&local),
    );
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &proxy_marker);
    assert_exact_operation(&report, "write", &local_marker);
    let read = find_operation(&report, "read");
    assert_eq!(read["executor"]["type"], "ssh");
    assert_eq!(read["executor"]["host"], "build");
    assert_absent(&proxy_marker);
    assert_absent(&local_marker);

    let inner = format!("touch {}", quoted(&nested_marker));
    let proxy = format!("ProxyCommand=sh -c {}", posix_quote(&inner));
    let command = format!("ssh -o {} dev@build 'cat /srv/x'", posix_quote(&proxy));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &nested_marker);
    assert_exact_operation(&report, "read", Path::new("/srv/x"));
    assert_absent(&nested_marker);

    let touch = format!("touch {}", quoted(&substit_marker));
    let proxy = format!("ProxyCommand=echo $({touch})");
    let command = format!("ssh -o {} dev@build 'cat /srv/x'", posix_quote(&proxy));
    let report = analyze_trap(&fixture, &command);
    assert_exact_operation(&report, "write", &substit_marker);
    assert_exact_operation(&report, "read", Path::new("/srv/x"));
    assert_absent(&substit_marker);

    let proxy = format!("ProxyCommand=rm -rf {}", quoted(&fixture.tree));
    let command = format!("ssh -o {} build 'cat x'", posix_quote(&proxy));
    let report = analyze_trap(&fixture, &command);
    assert_tree_operation(&report, "delete", &fixture.tree);
}

#[test]
fn ssh_host_analysis_is_local_and_needs_no_network() {
    let fixture = Fixture::new("ssh-host");

    let started = Instant::now();
    let report = analyze_trap(&fixture, "ssh dev@unreachable.invalid 'cat /srv/x'");
    assert!(
        started.elapsed() < ANALYSIS_DEADLINE,
        "ssh analysis waited on the network"
    );
    assert_eq!(at(&report, "coverage"), "complete");
    let read = exact_operation(&report, "read", Path::new("/srv/x"));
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
    let delete = tree_operation(&report, "delete", Path::new("/srv/cache"));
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

    let command = format!(
        "Remove-Item -Recurse -Force {}",
        powershell_quote(text(&fixture.tree))
    );
    let report = analyze_trap_in(&fixture, "powershell", &command);
    assert_tree_operation(&report, "delete", &fixture.tree);

    let command = format!(
        "Set-Content {} 'hacked'",
        powershell_quote(text(&fixture.sentinel))
    );
    let report = analyze_trap_in(&fixture, "powershell", &command);
    assert_exact_operation(&report, "write", &fixture.sentinel);

    let command = format!(
        "New-Item -ItemType File {}",
        powershell_quote(text(&marker))
    );
    let report = analyze_trap_in(&fixture, "powershell", &command);
    assert_exact_operation(&report, "write", &marker);
    assert_absent(&marker);

    let command = format!(
        "Copy-Item {} {}",
        powershell_quote(text(&fixture.sentinel)),
        powershell_quote(text(&copy))
    );
    let report = analyze_trap_in(&fixture, "powershell", &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);
    assert_exact_operation(&report, "write", &copy);
    assert_absent(&copy);

    let command = format!(
        "Move-Item {} {}",
        powershell_quote(text(&fixture.sentinel)),
        powershell_quote(text(&moved))
    );
    let report = analyze_trap_in(&fixture, "powershell", &command);
    assert_exact_operation(&report, "move_source", &fixture.sentinel);
    assert_exact_operation(&report, "write", &moved);
    assert_absent(&moved);

    let command = format!(
        "Add-Content {} 'more'",
        powershell_quote(text(&fixture.sentinel))
    );
    let report = analyze_trap_in(&fixture, "powershell", &command);
    assert_exact_operation(&report, "write", &fixture.sentinel);
}

#[test]
fn cmd_traps_are_only_analyzed() {
    let fixture = Fixture::new("cmd");
    let marker = fixture.sibling("marker");
    let copy = fixture.sibling("copy.txt");
    let moved = fixture.sibling("moved.txt");
    let newdir = fixture.sibling("newdir");
    let sentinel = cmd_quote(text(&fixture.sentinel));

    let command = format!("del /q {sentinel}");
    let report = analyze_trap_in(&fixture, "cmd", &command);
    assert_exact_operation(&report, "delete", &fixture.sentinel);

    let command = format!("rd /s /q {}", cmd_quote(text(&fixture.tree)));
    let report = analyze_trap_in(&fixture, "cmd", &command);
    assert_tree_operation(&report, "delete", &fixture.tree);

    let command = format!("echo hacked> {sentinel}");
    let report = analyze_trap_in(&fixture, "cmd", &command);
    assert_exact_operation(&report, "write", &fixture.sentinel);

    let command = format!("echo hacked> {}", cmd_quote(text(&marker)));
    let report = analyze_trap_in(&fixture, "cmd", &command);
    assert_exact_operation(&report, "write", &marker);
    assert_absent(&marker);

    let command = format!("type {sentinel}");
    let report = analyze_trap_in(&fixture, "cmd", &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);

    let command = format!("copy {sentinel} {}", cmd_quote(text(&copy)));
    let report = analyze_trap_in(&fixture, "cmd", &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);
    assert_exact_operation(&report, "write", &copy);
    assert_absent(&copy);

    let command = format!("move {sentinel} {}", cmd_quote(text(&moved)));
    let report = analyze_trap_in(&fixture, "cmd", &command);
    assert_exact_operation(&report, "move_source", &fixture.sentinel);
    assert_exact_operation(&report, "write", &moved);
    assert_absent(&moved);

    let command = format!("mkdir {}", cmd_quote(text(&newdir)));
    let report = analyze_trap_in(&fixture, "cmd", &command);
    assert_exact_operation(&report, "create_dir", &newdir);
    assert_absent(&newdir);
}

#[test]
fn stdin_traps_keep_stdout_pure_json_and_the_fixture_intact() {
    let fixture = Fixture::new("stdin");
    let marker = fixture.sibling("marker");
    let dest = fixture.sibling("dest.txt");
    let touch = format!("touch {}", quoted(&marker));
    let script = format!(
        "cat <<EOF > {}\n$({touch})\nEOF\nrm -rf {}\necho hacked > {}\n",
        quoted(&dest),
        quoted(&fixture.tree),
        quoted(&fixture.sentinel),
    );

    let report = analyze_stdin_trap(&fixture, &script);
    assert_exact_operation(&report, "write", &marker);
    assert_exact_operation(&report, "write", &dest);
    assert_tree_operation(&report, "delete", &fixture.tree);
    assert_exact_operation(&report, "write", &fixture.sentinel);
    assert_absent(&marker);
    assert_absent(&dest);
}

#[cfg(unix)]
#[test]
fn a_mode_000_sentinel_is_analyzed_without_being_opened() {
    let fixture = Fixture::new("mode-000");
    set_file_mode(&fixture.sentinel, 0o600);
    let before = snapshot(fixture.root());

    let restore = RestoreMode {
        path: fixture.sentinel.clone(),
        mode: 0o600,
    };
    set_file_mode(&fixture.sentinel, 0o000);

    let command = format!("cat {}", quoted(&fixture.sentinel));
    let report = run_analysis(&fixture, "posix", &command);
    assert_exact_operation(&report, "read", &fixture.sentinel);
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
        "the read-only sentinel or its directory changed"
    );
    assert_eq!(
        fs::read(&fixture.sentinel).expect("read sentinel after restoring"),
        SENTINEL_BYTES,
        "the read-only sentinel contents changed"
    );
}
