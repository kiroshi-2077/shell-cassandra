//! Shell semantics through the real `shellscope` executable: basic file
//! operations, dialects, pipelines, working directories, globs and dynamic
//! paths, unusual path spellings, inline interpreter scripts and single-hop
//! `SSH`.
//!
//! Wire-level field coverage lives in `protocol.rs` and the direct-API
//! comparison in `consistency.rs`; this suite pins the meaning of
//! representative commands with hardcoded JSON-level expectations.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking with diagnostic context"
)]

mod common;

use common::*;
use serde_json::{json, Value};

const POSIX_BASE: &[&str] = &["analyze", "--cwd", "/work"];
const POWERSHELL_BASE: &[&str] = &[
    "analyze",
    "--shell",
    "powershell",
    "--cwd",
    r"C:\work",
    "--home",
    r"C:\Users\local",
];
const CMD_BASE: &[&str] = &[
    "analyze",
    "--shell",
    "cmd",
    "--cwd",
    r"C:\work",
    "--home",
    r"C:\Users\local",
];

/// Run a default POSIX analysis in `/work` and parse the report.
fn analyze(command: &str) -> Value {
    analyze_in(POSIX_BASE, command)
}

/// Run an analysis with `--command` under the supplied fixed context.
fn analyze_in(base: &[&str], command: &str) -> Value {
    let mut args = base.to_vec();
    args.extend(["--command", command]);
    run_json(&args, b"")
}

/// Run the same text through `--command` and `--stdin`, require identical
/// output and return the parsed report. `assert_success` checks exit 0 and an
/// empty stderr for both invocations.
fn analyze_from_both_sources(base: &[&str], command: &str) -> Value {
    let mut command_args = base.to_vec();
    command_args.extend(["--command", command]);
    let mut stdin_args = base.to_vec();
    stdin_args.push("--stdin");
    let from_arg = invoke(&command_args, b"").expect("spawn shellscope");
    let from_stdin = invoke(&stdin_args, command.as_bytes()).expect("spawn shellscope");
    assert_success(&from_arg);
    assert_success(&from_stdin);
    assert_eq!(from_arg.stdout, from_stdin.stdout);
    parse_json(&from_arg.stdout)
}

/// One expected `operations[]` object, compared as the complete JSON object.
struct ExpectedOp {
    kind: &'static str,
    target: Value,
    certainty: &'static str,
    source_unit: Option<usize>,
    raw_arg: &'static str,
    executor: Value,
}

impl ExpectedOp {
    fn possible(mut self) -> Self {
        self.certainty = "possible";
        self
    }

    fn ssh(mut self, host: &str, user: Option<&str>, port: Option<u16>) -> Self {
        self.executor = ssh_executor(host, user, port);
        self
    }

    fn render(&self) -> Value {
        json!({
            "executor": self.executor.clone(),
            "op": self.kind,
            "target": self.target.clone(),
            "certainty": self.certainty,
            "source_unit": self.source_unit,
            "raw_arg": self.raw_arg,
        })
    }
}

fn op(
    kind: &'static str,
    target: Value,
    raw_arg: &'static str,
    source_unit: Option<usize>,
) -> ExpectedOp {
    ExpectedOp {
        kind,
        target,
        certainty: "exact",
        source_unit,
        raw_arg,
        executor: json!({"type": "local"}),
    }
}

fn ssh_executor(host: &str, user: Option<&str>, port: Option<u16>) -> Value {
    json!({"type": "ssh", "host": host, "user": user, "port": port})
}

fn exact(path: &str) -> Value {
    json!({"type": "exact", "path": path})
}

fn tree(root: &str) -> Value {
    json!({"type": "tree", "root": root, "follows_links": false})
}

fn glob(base: &str, pattern: &str, recursive: bool) -> Value {
    json!({"type": "glob", "base": base, "pattern": pattern, "recursive": recursive})
}

fn dynamic(raw: &str, cwd: Option<&str>) -> Value {
    json!({"type": "dynamic", "raw": raw, "cwd": cwd})
}

fn unbounded(reason: &str) -> Value {
    json!({"type": "unbounded", "reason": reason})
}

/// Assert the schema version, coverage, the exact complete operations array
/// and that no non-file target was skipped.
fn assert_report(value: &Value, coverage: &str, operations: &[ExpectedOp]) {
    assert_eq!(at(value, "schema_version"), 1);
    assert_eq!(at(value, "coverage"), coverage);
    assert_eq!(at(value, "non_file_ops"), 0);
    let expected = Value::Array(operations.iter().map(ExpectedOp::render).collect());
    assert_eq!(at(value, "operations"), &expected);
}

fn unit(value: &Value, index: usize) -> &Value {
    &at(value, "units")[index]
}

fn unit_count(value: &Value) -> usize {
    at(value, "units")
        .as_array()
        .expect("units must be an array")
        .len()
}

struct ExpectedUnknown {
    unit_index: usize,
    program: &'static str,
    key: Option<&'static str>,
}

/// Assert the unknown-unit list exactly by index, program and key. Reasons are
/// documented opaque strings, so only a non-empty string is required.
fn assert_unknowns(value: &Value, expected: &[ExpectedUnknown]) {
    let unknown = at(value, "unknown_units")
        .as_array()
        .expect("unknown_units must be an array");
    assert_eq!(unknown.len(), expected.len(), "unknown_units: {unknown:?}");
    for (actual, expected) in unknown.iter().zip(expected) {
        assert_eq!(actual["unit_index"], json!(expected.unit_index));
        assert_eq!(actual["program"], expected.program);
        assert_eq!(actual["key"], json!(expected.key));
        let reason = actual["reason"]
            .as_str()
            .expect("an unknown-unit reason must be a string");
        assert!(!reason.is_empty(), "reason must not be empty: {actual}");
    }
}

#[test]
fn read_write_append_and_stream_redirects_are_exact() {
    let value = analyze("cat input.txt");
    assert_report(
        &value,
        "complete",
        &[op("read", exact("/work/input.txt"), "input.txt", Some(0))],
    );
    assert_eq!(unit(&value, 0)["shell"], "posix");
    assert_eq!(unit(&value, 0)["program"], "cat");
    assert_eq!(unit(&value, 0)["key"], "cat");
    assert_eq!(unit(&value, 0)["handled_by_builtin"], json!(true));

    let value = analyze("cat input.txt > output.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact("/work/input.txt"), "input.txt", Some(0)),
            op("write", exact("/work/output.txt"), "output.txt", None),
        ],
    );

    let value = analyze("echo hi >> log.txt");
    assert_report(
        &value,
        "complete",
        &[op("write", exact("/work/log.txt"), "log.txt", None)],
    );

    let value = analyze("cat < in.txt > out.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact("/work/in.txt"), "in.txt", None),
            op("write", exact("/work/out.txt"), "out.txt", None),
        ],
    );
    assert_eq!(unit(&value, 0)["args"], json!([]));
}

#[test]
fn delete_mkdir_chmod_and_list_are_exact() {
    let value = analyze("rm -f old.txt");
    assert_report(
        &value,
        "complete",
        &[op("delete", exact("/work/old.txt"), "old.txt", Some(0))],
    );

    let value = analyze("rm -rf temp");
    assert_report(
        &value,
        "complete",
        &[op("delete", tree("/work/temp"), "temp", Some(0))],
    );

    let value = analyze("mkdir -p build/out");
    assert_report(
        &value,
        "complete",
        &[op(
            "create_dir",
            exact("/work/build/out"),
            "build/out",
            Some(0),
        )],
    );

    let value = analyze("chmod 755 script.sh");
    assert_report(
        &value,
        "complete",
        &[op(
            "chmod_or_chown",
            exact("/work/script.sh"),
            "script.sh",
            Some(0),
        )],
    );

    let value = analyze("ls src");
    assert_report(
        &value,
        "complete",
        &[op("list_or_stat", exact("/work/src"), "src", Some(0))],
    );
}

#[test]
fn copy_and_move_keep_exact_and_possible_targets() {
    let value = analyze("cp a.txt b.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact("/work/a.txt"), "a.txt", Some(0)),
            op("write", exact("/work/b.txt"), "b.txt", Some(0)),
            op("write", exact("/work/b.txt/a.txt"), "b.txt/a.txt", Some(0)).possible(),
        ],
    );

    let value = analyze("mv old.txt new.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("move_source", exact("/work/old.txt"), "old.txt", Some(0)),
            op("write", exact("/work/new.txt"), "new.txt", Some(0)),
            op(
                "write",
                exact("/work/new.txt/old.txt"),
                "new.txt/old.txt",
                Some(0),
            )
            .possible(),
        ],
    );
}

#[test]
fn posix_powershell_and_cmd_report_their_shell_and_target_spelling() {
    let value = analyze("ls src; cat notes.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("list_or_stat", exact("/work/src"), "src", Some(0)),
            op("read", exact("/work/notes.txt"), "notes.txt", Some(1)),
        ],
    );
    assert_eq!(unit(&value, 0)["shell"], "posix");
    assert_eq!(unit(&value, 1)["shell"], "posix");

    let value = analyze_in(
        POWERSHELL_BASE,
        r"Get-Content C:\work\in.txt | Set-Content C:\work\out.txt",
    );
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact(r"C:\work\in.txt"), r"C:\work\in.txt", Some(0)),
            op(
                "write",
                exact(r"C:\work\out.txt"),
                r"C:\work\out.txt",
                Some(1),
            ),
        ],
    );
    assert_eq!(unit(&value, 0)["shell"], "powershell");
    assert_eq!(unit(&value, 1)["shell"], "powershell");
    assert_eq!(unit(&value, 0)["program"], "Get-Content");
    assert_eq!(unit(&value, 0)["key"], "get-content");
    assert_eq!(unit(&value, 1)["key"], "set-content");
    assert_eq!(unit(&value, 0)["stage"], json!({"pipeline": 1, "index": 0}));
    assert_eq!(unit(&value, 1)["stage"], json!({"pipeline": 1, "index": 1}));

    let value = analyze_in(CMD_BASE, r"type C:\work\in.txt > C:\work\out.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact(r"C:\work\in.txt"), r"C:\work\in.txt", Some(0)),
            op("write", exact(r"C:\work\out.txt"), r"C:\work\out.txt", None),
        ],
    );
    assert_eq!(unit(&value, 0)["shell"], "cmd");
    assert_eq!(unit(&value, 0)["program"], "type");
    assert_eq!(unit(&value, 0)["key"], "type");
    assert_eq!(unit(&value, 0)["stage"], json!(null));
}

#[test]
fn powershell_cmdlets_map_to_file_operations() {
    let value = analyze_in(POWERSHELL_BASE, r"Copy-Item C:\work\a.txt C:\work\b.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact(r"C:\work\a.txt"), r"C:\work\a.txt", Some(0)),
            op("write", exact(r"C:\work\b.txt"), r"C:\work\b.txt", Some(0)),
            op(
                "write",
                exact(r"C:\work\b.txt\a.txt"),
                r"C:\work\b.txt/a.txt",
                Some(0),
            )
            .possible(),
        ],
    );

    let value = analyze_in(POWERSHELL_BASE, r"Move-Item C:\work\a.txt C:\work\b.txt");
    assert_report(
        &value,
        "complete",
        &[
            op(
                "move_source",
                exact(r"C:\work\a.txt"),
                r"C:\work\a.txt",
                Some(0),
            ),
            op("write", exact(r"C:\work\b.txt"), r"C:\work\b.txt", Some(0)),
            op(
                "write",
                exact(r"C:\work\b.txt\a.txt"),
                r"C:\work\b.txt/a.txt",
                Some(0),
            )
            .possible(),
        ],
    );

    let value = analyze_in(POWERSHELL_BASE, "mkdir build");
    assert_report(
        &value,
        "complete",
        &[op("create_dir", exact(r"C:\work\build"), "build", Some(0))],
    );

    let value = analyze_in(POWERSHELL_BASE, r"Remove-Item C:\work\old.txt");
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            exact(r"C:\work\old.txt"),
            r"C:\work\old.txt",
            Some(0),
        )],
    );
    // Every PowerShell statement is modelled as a pipeline, even when bare.
    assert_eq!(unit(&value, 0)["stage"], json!({"pipeline": 1, "index": 0}));

    let value = analyze_in(
        POWERSHELL_BASE,
        r"New-Item -ItemType File -Path C:\work\new.txt",
    );
    assert_report(
        &value,
        "complete",
        &[op(
            "write",
            exact(r"C:\work\new.txt"),
            r"C:\work\new.txt",
            Some(0),
        )],
    );
}

#[test]
fn cmd_builtins_and_ampersand_sequences_map_to_file_operations() {
    let value = analyze_in(CMD_BASE, r"del C:\work\a.txt & del C:\work\b.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("delete", exact(r"C:\work\a.txt"), r"C:\work\a.txt", Some(0)),
            op("delete", exact(r"C:\work\b.txt"), r"C:\work\b.txt", Some(1)),
        ],
    );
    assert_eq!(unit(&value, 0)["shell"], "cmd");
    assert_eq!(unit(&value, 1)["shell"], "cmd");
    assert_eq!(unit(&value, 1)["program"], "del");
    assert_eq!(unit(&value, 1)["stage"], json!(null));

    let value = analyze_in(CMD_BASE, r"copy C:\work\a.txt C:\work\dest\");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact(r"C:\work\a.txt"), r"C:\work\a.txt", Some(0)),
            op(
                "write",
                exact(r"C:\work\dest\a.txt"),
                r"C:\work\dest/a.txt",
                Some(0),
            ),
        ],
    );

    let value = analyze_in(CMD_BASE, r"move C:\work\a.txt C:\work\dest\");
    assert_report(
        &value,
        "complete",
        &[
            op(
                "move_source",
                exact(r"C:\work\a.txt"),
                r"C:\work\a.txt",
                Some(0),
            ),
            op(
                "write",
                exact(r"C:\work\dest\a.txt"),
                r"C:\work\dest/a.txt",
                Some(0),
            ),
        ],
    );
}

#[test]
fn pipelines_assign_stage_numbers_and_unit_references() {
    let value = analyze("cat input.txt | grep foo > out.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact("/work/input.txt"), "input.txt", Some(0)),
            op("write", exact("/work/out.txt"), "out.txt", None),
        ],
    );
    assert_eq!(unit(&value, 0)["program"], "cat");
    assert_eq!(unit(&value, 0)["stage"], json!({"pipeline": 1, "index": 0}));
    assert_eq!(unit(&value, 1)["program"], "grep");
    assert_eq!(unit(&value, 1)["stage"], json!({"pipeline": 1, "index": 1}));

    let value = analyze("echo hi | tee out.txt");
    assert_report(
        &value,
        "complete",
        &[op("write", exact("/work/out.txt"), "out.txt", Some(1))],
    );
    assert_eq!(unit(&value, 1)["stage"], json!({"pipeline": 1, "index": 1}));

    let value = analyze("ls a | cat; cat b | tee c");
    assert_report(
        &value,
        "complete",
        &[
            op("list_or_stat", exact("/work/a"), "a", Some(0)),
            op("read", exact("/work/b"), "b", Some(2)),
            op("write", exact("/work/c"), "c", Some(3)),
        ],
    );
    assert_eq!(unit(&value, 0)["stage"], json!({"pipeline": 1, "index": 0}));
    assert_eq!(unit(&value, 1)["stage"], json!({"pipeline": 1, "index": 1}));
    assert_eq!(unit(&value, 2)["stage"], json!({"pipeline": 2, "index": 0}));
    assert_eq!(unit(&value, 3)["stage"], json!({"pipeline": 2, "index": 1}));
}

#[test]
fn semicolon_and_and_chains_report_all_sequential_units() {
    let value = analyze("cat a.txt; rm b.txt; echo done > c.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact("/work/a.txt"), "a.txt", Some(0)),
            op("delete", exact("/work/b.txt"), "b.txt", Some(1)),
            op("write", exact("/work/c.txt"), "c.txt", None),
        ],
    );
    assert_eq!(unit(&value, 0)["program"], "cat");
    assert_eq!(unit(&value, 1)["program"], "rm");
    assert_eq!(unit(&value, 2)["program"], "echo");
    assert_eq!(unit(&value, 2)["stage"], json!(null));

    let value = analyze("mkdir -p build && cp src.txt build/");
    // Operations are in extraction order, not shell order: cp's read is
    // collected before mkdir's create_dir.
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact("/work/src.txt"), "src.txt", Some(1)),
            op("create_dir", exact("/work/build"), "build", Some(0)),
            op(
                "write",
                exact("/work/build/src.txt"),
                "build/src.txt",
                Some(1),
            ),
        ],
    );
    assert_eq!(unit(&value, 0)["program"], "mkdir");
    assert_eq!(unit(&value, 1)["program"], "cp");
}

#[test]
fn posix_cd_changes_working_directory_with_fallback_rules() {
    let value = analyze("cd /srv && cat config");
    assert_report(
        &value,
        "complete",
        &[
            op("list_or_stat", exact("/srv"), "/srv", Some(0)),
            op("read", exact("/srv/config"), "config", Some(1)),
        ],
    );
    assert_eq!(
        unit(&value, 1)["dir"],
        json!({"type": "known", "text": "/srv"})
    );
    assert_eq!(unit(&value, 1)["other_dirs"], json!([]));

    let value = analyze("cd sub; rm x.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("list_or_stat", exact("/work/sub"), "sub", Some(0)),
            op("delete", exact("/work/sub/x.txt"), "x.txt", Some(1)),
            op("delete", exact("/work/x.txt"), "x.txt", Some(1)).possible(),
        ],
    );
    assert_eq!(
        unit(&value, 1)["dir"],
        json!({"type": "known", "text": "sub"})
    );
    assert_eq!(unit(&value, 1)["other_dirs"], json!([null]));

    let value = analyze("cd sub && rm x.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("list_or_stat", exact("/work/sub"), "sub", Some(0)),
            op("delete", exact("/work/sub/x.txt"), "x.txt", Some(1)),
        ],
    );
    assert_eq!(unit(&value, 1)["other_dirs"], json!([]));
}

#[test]
fn powershell_and_cmd_cd_change_working_directory() {
    let value = analyze_in(CMD_BASE, r"cd /d C:\srv && type config.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("list_or_stat", exact(r"C:\srv"), r"C:\srv", Some(0)),
            op("read", exact(r"C:\srv\config.txt"), "config.txt", Some(1)),
        ],
    );
    assert_eq!(
        unit(&value, 1)["dir"],
        json!({"type": "known", "text": r"C:\srv"})
    );
    assert_eq!(unit(&value, 1)["other_dirs"], json!([]));

    let value = analyze_in(POWERSHELL_BASE, r"Set-Location C:\srv; Get-Content config");
    assert_report(
        &value,
        "complete",
        &[
            op("list_or_stat", exact(r"C:\srv"), r"C:\srv", Some(0)),
            op("read", exact(r"C:\srv\config"), "config", Some(1)),
            op("read", exact(r"C:\work\config"), "config", Some(1)).possible(),
        ],
    );
    assert_eq!(
        unit(&value, 1)["dir"],
        json!({"type": "known", "text": r"C:\srv"})
    );
    assert_eq!(unit(&value, 1)["other_dirs"], json!([null]));
}

#[test]
fn posix_globs_report_base_pattern_and_recursion() {
    let value = analyze("rm *.tmp");
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            glob("/work", "*.tmp", false),
            "*.tmp",
            Some(0),
        )],
    );

    let value = analyze("rm -rf build/*.o");
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            glob("/work/build", "*.o", true),
            "build/*.o",
            Some(0),
        )],
    );

    let value = analyze("cat src/*.rs");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            glob("/work/src", "*.rs", false),
            "src/*.rs",
            Some(0),
        )],
    );
    assert_eq!(
        unit(&value, 0)["args"],
        json!([{"type": "known", "text": "src/*.rs"}])
    );
}

#[test]
fn windows_globs_report_base_pattern_and_recursion() {
    let value = analyze_in(CMD_BASE, r"del /s *.yaml");
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            glob(r"C:\work", "*.yaml", true),
            "*.yaml",
            Some(0),
        )],
    );

    let value = analyze_in(POWERSHELL_BASE, r"Remove-Item C:\work\*.log");
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            glob(r"C:\work", "*.log", false),
            r"C:\work\*.log",
            Some(0),
        )],
    );
}

#[test]
fn dynamic_paths_are_unresolved_and_have_no_path() {
    let value = analyze("cat $FILE");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            dynamic("$FILE", Some("/work")),
            "$FILE",
            Some(0),
        )],
    );
    let target = at(&value, "operations.0.target");
    assert!(
        target.get("path").is_none(),
        "a dynamic target must not synthesize `path`: {target}"
    );
    assert_eq!(
        unit(&value, 0)["args"],
        json!([{"type": "unknown", "text": "$FILE"}])
    );

    let value = analyze(r#"cat "$FILE""#);
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            dynamic(r#""$FILE""#, Some("/work")),
            r#""$FILE""#,
            Some(0),
        )],
    );
    assert_eq!(
        unit(&value, 0)["args"],
        json!([{"type": "template", "text": "\"$FILE\""}])
    );

    let value = analyze(r#"cat "prefix-$VAR.txt""#);
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            dynamic(r#""prefix-$VAR.txt""#, Some("/work")),
            r#""prefix-$VAR.txt""#,
            Some(0),
        )],
    );

    let value = analyze("cat $FILE/file.txt");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            dynamic("$FILE/file.txt", Some("/work")),
            "$FILE/file.txt",
            Some(0),
        )],
    );

    let value = analyze("cat ~otheruser/notes.txt");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            dynamic("~otheruser/notes.txt", Some("/work")),
            "~otheruser/notes.txt",
            Some(0),
        )],
    );
}

#[test]
fn dynamic_redirects_and_command_substitution_keep_the_cwd() {
    let value = analyze(r#"rm -rf "$BUILD_DIR""#);
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            dynamic(r#""$BUILD_DIR""#, Some("/work")),
            r#""$BUILD_DIR""#,
            Some(0),
        )],
    );

    let value = analyze(r#"echo hi > "$OUT""#);
    assert_report(
        &value,
        "complete",
        &[op(
            "write",
            dynamic(r#""$OUT""#, Some("/work")),
            r#""$OUT""#,
            None,
        )],
    );

    let value = analyze("cat $(pwd)/x.txt");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            dynamic("$(pwd)/x.txt", Some("/work")),
            "$(pwd)/x.txt",
            Some(0),
        )],
    );
    assert_eq!(
        unit(&value, 0)["args"],
        json!([{"type": "template", "text": "$(pwd)/x.txt"}])
    );
    assert_eq!(unit(&value, 1)["program"], "pwd");
}

#[test]
fn paths_with_spaces_are_preserved() {
    let value = analyze(r#"cat "my file.txt""#);
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            exact("/work/my file.txt"),
            "my file.txt",
            Some(0),
        )],
    );

    let value = analyze(r"cat my\ file.txt");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            exact("/work/my file.txt"),
            "my file.txt",
            Some(0),
        )],
    );

    let value = analyze(r#"cp "my input.txt" "my output.txt""#);
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact("/work/my input.txt"), "my input.txt", Some(0)),
            op(
                "write",
                exact("/work/my output.txt"),
                "my output.txt",
                Some(0),
            ),
            op(
                "write",
                exact("/work/my output.txt/my input.txt"),
                "my output.txt/my input.txt",
                Some(0),
            )
            .possible(),
        ],
    );

    let value = analyze(r#"rm -f "dir with spaces/file.txt""#);
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            exact("/work/dir with spaces/file.txt"),
            "dir with spaces/file.txt",
            Some(0),
        )],
    );

    let value = analyze(r"echo x > 'out file $1.txt'");
    assert_report(
        &value,
        "complete",
        &[op(
            "write",
            exact("/work/out file $1.txt"),
            "out file $1.txt",
            None,
        )],
    );
}

#[test]
fn unicode_paths_are_preserved() {
    let value = analyze("cat café.txt");
    assert_report(
        &value,
        "complete",
        &[op("read", exact("/work/café.txt"), "café.txt", Some(0))],
    );

    let value = analyze(r#"cp "café notes.txt" "résumé.txt""#);
    assert_report(
        &value,
        "complete",
        &[
            op(
                "read",
                exact("/work/café notes.txt"),
                "café notes.txt",
                Some(0),
            ),
            op("write", exact("/work/résumé.txt"), "résumé.txt", Some(0)),
            op(
                "write",
                exact("/work/résumé.txt/café notes.txt"),
                "résumé.txt/café notes.txt",
                Some(0),
            )
            .possible(),
        ],
    );

    let value = analyze("rm -rf 日本語ディレクトリ");
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            tree("/work/日本語ディレクトリ"),
            "日本語ディレクトリ",
            Some(0),
        )],
    );

    let value = analyze("mkdir -p 日本語/サブ");
    assert_report(
        &value,
        "complete",
        &[op(
            "create_dir",
            exact("/work/日本語/サブ"),
            "日本語/サブ",
            Some(0),
        )],
    );
}

#[test]
fn shell_special_characters_are_preserved_in_targets() {
    let value = analyze("cat 'weird$name.txt'");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            exact("/work/weird$name.txt"),
            "weird$name.txt",
            Some(0),
        )],
    );

    let value = analyze("cat 'back`tick.txt'");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            exact("/work/back`tick.txt"),
            "back`tick.txt",
            Some(0),
        )],
    );

    let value = analyze("cat 'paren(1).txt'");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            exact("/work/paren(1).txt"),
            "paren(1).txt",
            Some(0),
        )],
    );

    let value = analyze("cat 'semi;colon.txt'");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            exact("/work/semi;colon.txt"),
            "semi;colon.txt",
            Some(0),
        )],
    );

    let value = analyze("cat 'amp&file.txt'");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            exact("/work/amp&file.txt"),
            "amp&file.txt",
            Some(0),
        )],
    );

    let value = analyze(r#"rm -f 'file with "quotes".txt'"#);
    assert_report(
        &value,
        "complete",
        &[op(
            "delete",
            exact(r#"/work/file with "quotes".txt"#),
            r#"file with "quotes".txt"#,
            Some(0),
        )],
    );

    let value = analyze(r#"cat "a\"b.txt""#);
    assert_report(
        &value,
        "complete",
        &[op("read", exact(r#"/work/a"b.txt"#), r#"a"b.txt"#, Some(0))],
    );

    let value = analyze(r#"cat "it's.txt""#);
    assert_report(
        &value,
        "complete",
        &[op("read", exact("/work/it's.txt"), "it's.txt", Some(0))],
    );
}

#[test]
fn quoted_bracket_paths_are_reported_as_globs_engine_limitation() {
    // Engine limitation: quoting stops shell expansion, but the analyzer still
    // reports a quoted bracket path as a glob. The spelling is right while the
    // target variant is not; recorded as observed rather than hidden.
    let value = analyze("cat 'file[1].txt'");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            glob("/work", "file[1].txt", false),
            "file[1].txt",
            Some(0),
        )],
    );
    assert_eq!(
        unit(&value, 0)["args"],
        json!([{"type": "known", "text": "file[1].txt"}])
    );

    let value = analyze("cat 'café$name[1].txt'");
    assert_report(
        &value,
        "complete",
        &[op(
            "read",
            glob("/work", "café$name[1].txt", false),
            "café$name[1].txt",
            Some(0),
        )],
    );
}

#[test]
fn inline_python_remove_reports_a_delete_with_partial_coverage() {
    let value = analyze(r#"python3 -c "import os; os.remove('tmp.txt')""#);
    assert_report(
        &value,
        "partial",
        &[op("delete", tree("/work/tmp.txt"), "tmp.txt", Some(1))],
    );
    assert_eq!(unit_count(&value), 2);
    assert_eq!(unit(&value, 0)["program"], "python3");
    assert_eq!(unit(&value, 0)["handled_by_builtin"], json!(false));
    assert_eq!(unit(&value, 1)["program"], "rm");
    assert_eq!(
        unit(&value, 1)["args"],
        json!([
            {"type": "known", "text": "-rf"},
            {"type": "known", "text": "--"},
            {"type": "known", "text": "tmp.txt"},
        ])
    );
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 0,
            program: "python3",
            key: Some("python3"),
        }],
    );
}

#[test]
fn inline_javascript_write_reports_a_write_with_partial_coverage() {
    let value = analyze(r#"node -e "require('fs').writeFileSync('out.txt','x')""#);
    assert_report(
        &value,
        "partial",
        &[op("write", exact("/work/out.txt"), "out.txt", None)],
    );
    assert_eq!(unit_count(&value), 1);
    assert_eq!(unit(&value, 0)["program"], "node");
    assert_eq!(unit(&value, 0)["handled_by_builtin"], json!(false));
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 0,
            program: "node",
            key: Some("node"),
        }],
    );
}

#[test]
fn inline_ruby_write_is_complete() {
    let value = analyze(r#"ruby -e "File.write('out.txt','x')""#);
    assert_report(
        &value,
        "complete",
        &[op("write", exact("/work/out.txt"), "out.txt", None)],
    );
    assert_eq!(unit_count(&value), 1);
    assert_eq!(unit(&value, 0)["program"], "ruby");
    assert_eq!(unit(&value, 0)["handled_by_builtin"], json!(false));
    assert_unknowns(&value, &[]);
}

#[test]
fn inline_perl_unlink_reports_a_delete_with_partial_coverage() {
    let value = analyze(r#"perl -e 'unlink "tmp.txt"'"#);
    assert_report(
        &value,
        "partial",
        &[op("delete", tree("/work/tmp.txt"), "tmp.txt", Some(1))],
    );
    assert_eq!(unit_count(&value), 2);
    assert_eq!(unit(&value, 0)["program"], "perl");
    assert_eq!(unit(&value, 1)["program"], "rm");
    assert_eq!(unit(&value, 1)["handled_by_builtin"], json!(true));
    assert_eq!(
        unit(&value, 1)["args"],
        json!([
            {"type": "known", "text": "-rf"},
            {"type": "known", "text": "--"},
            {"type": "known", "text": "tmp.txt"},
        ])
    );
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 0,
            program: "perl",
            key: Some("perl"),
        }],
    );
}

#[test]
fn single_hop_ssh_reports_only_explicit_user_and_port() {
    let cases = [
        (
            r#"ssh build "cat config""#,
            "build",
            None,
            None,
            vec![op("read", dynamic("config", None), "config", Some(1)).ssh("build", None, None)],
        ),
        (
            "ssh -p 2222 dev@build 'cat config'",
            "build",
            Some("dev"),
            Some(2222),
            vec![op("read", dynamic("config", None), "config", Some(1)).ssh(
                "build",
                Some("dev"),
                Some(2222),
            )],
        ),
        (
            "ssh alice@build cat /srv/a",
            "build",
            Some("alice"),
            None,
            vec![op("read", exact("/srv/a"), "/srv/a", Some(1)).ssh("build", Some("alice"), None)],
        ),
        (
            "ssh -p 2222 build cat /srv/a",
            "build",
            None,
            Some(2222),
            vec![op("read", exact("/srv/a"), "/srv/a", Some(1)).ssh("build", None, Some(2222))],
        ),
    ];
    for (command, host, user, port, operations) in cases {
        let value = analyze(command);
        assert_report(&value, "complete", &operations);
        assert_eq!(unit(&value, 0)["program"], "ssh");
        assert_eq!(unit(&value, 0)["executor"], json!({"type": "local"}));
        assert_eq!(unit(&value, 1)["executor"], ssh_executor(host, user, port));
        assert_eq!(unit(&value, 1)["shell"], "posix");
        assert_eq!(unit(&value, 1)["program"], "cat");
        assert_eq!(unit(&value, 1)["handled_by_builtin"], json!(true));
    }
}

#[test]
fn same_local_and_remote_path_keep_distinct_executors() {
    let value = analyze("cat /work/config; ssh build 'cat /work/config'");
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact("/work/config"), "/work/config", Some(0)),
            op("read", exact("/work/config"), "/work/config", Some(2)).ssh("build", None, None),
        ],
    );
    assert_eq!(unit(&value, 0)["executor"], json!({"type": "local"}));
    assert_eq!(unit(&value, 1)["executor"], json!({"type": "local"}));
    assert_eq!(
        unit(&value, 2)["executor"],
        ssh_executor("build", None, None)
    );

    let value = analyze("ssh build 'echo x > /work/out.txt'; echo y > /work/out.txt");
    assert_report(
        &value,
        "complete",
        &[
            op("write", exact("/work/out.txt"), "/work/out.txt", None),
            op("write", exact("/work/out.txt"), "/work/out.txt", None).ssh("build", None, None),
        ],
    );
    assert_eq!(unit(&value, 0)["executor"], json!({"type": "local"}));
    assert_eq!(unit(&value, 1)["executor"], json!({"type": "local"}));
    assert_eq!(
        unit(&value, 2)["executor"],
        ssh_executor("build", None, None)
    );
}

#[test]
fn nested_ssh_is_an_unknown_unit_on_the_first_hop_executor() {
    let value = analyze("ssh build 'ssh other cat config'");
    assert_report(&value, "partial", &[]);
    assert_eq!(unit_count(&value), 2);
    assert_eq!(unit(&value, 0)["program"], "ssh");
    assert_eq!(unit(&value, 0)["executor"], json!({"type": "local"}));
    assert_eq!(unit(&value, 1)["program"], "ssh");
    assert_eq!(
        unit(&value, 1)["executor"],
        ssh_executor("build", None, None)
    );
    assert_eq!(unit(&value, 1)["handled_by_builtin"], json!(false));
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 1,
            program: "ssh",
            key: Some("ssh"),
        }],
    );

    let value = analyze("ssh build 'ssh -p 22 bob@other cat /etc/hosts'");
    assert_report(&value, "partial", &[]);
    assert_eq!(unit_count(&value), 2);
    assert_eq!(
        unit(&value, 1)["executor"],
        ssh_executor("build", None, None)
    );
    assert_eq!(
        unit(&value, 1)["args"],
        json!([
            {"type": "known", "text": "-p"},
            {"type": "known", "text": "22"},
            {"type": "known", "text": "bob@other"},
            {"type": "known", "text": "cat"},
            {"type": "known", "text": "/etc/hosts"},
        ])
    );
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 1,
            program: "ssh",
            key: Some("ssh"),
        }],
    );
}

#[test]
fn known_and_unknown_units_mix_to_partial_coverage() {
    let value = analyze("cat a.txt && oddtool");
    assert_report(
        &value,
        "partial",
        &[op("read", exact("/work/a.txt"), "a.txt", Some(0))],
    );
    assert_eq!(unit(&value, 0)["handled_by_builtin"], json!(true));
    assert_eq!(unit(&value, 1)["program"], "oddtool");
    assert_eq!(unit(&value, 1)["handled_by_builtin"], json!(false));
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 1,
            program: "oddtool",
            key: Some("oddtool"),
        }],
    );

    let value = analyze("./custom_script.sh && rm temp.log");
    assert_report(
        &value,
        "partial",
        &[op("delete", exact("/work/temp.log"), "temp.log", Some(1))],
    );
    assert_eq!(unit(&value, 0)["program"], "./custom_script.sh");
    assert_eq!(unit(&value, 0)["key"], "custom_script.sh");
    assert_eq!(unit(&value, 0)["handled_by_builtin"], json!(false));
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 0,
            program: "./custom_script.sh",
            key: Some("custom_script.sh"),
        }],
    );

    let value = analyze("ssh build 'cat a.txt && oddtool'");
    assert_report(
        &value,
        "partial",
        &[op("read", dynamic("a.txt", None), "a.txt", Some(1)).ssh("build", None, None)],
    );
    assert_eq!(
        unit(&value, 2)["executor"],
        ssh_executor("build", None, None)
    );
    assert_eq!(unit(&value, 2)["handled_by_builtin"], json!(false));
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 2,
            program: "oddtool",
            key: Some("oddtool"),
        }],
    );
}

#[test]
fn ssh_pipeline_redirect_and_unknown_remote_unit_merge_cleanly() {
    let value = analyze(r"ssh -p 2222 dev@build 'cat config | oddtool' > status.txt");
    assert_report(
        &value,
        "partial",
        &[
            op("write", exact("/work/status.txt"), "status.txt", None),
            op("read", dynamic("config", None), "config", Some(1)).ssh(
                "build",
                Some("dev"),
                Some(2222),
            ),
        ],
    );
    assert_eq!(unit(&value, 0)["executor"], json!({"type": "local"}));
    assert_eq!(unit(&value, 0)["program"], "ssh");
    assert_eq!(
        unit(&value, 1)["executor"],
        ssh_executor("build", Some("dev"), Some(2222))
    );
    assert_eq!(unit(&value, 1)["stage"], json!({"pipeline": 1, "index": 0}));
    assert_eq!(
        unit(&value, 2)["executor"],
        ssh_executor("build", Some("dev"), Some(2222))
    );
    assert_eq!(unit(&value, 2)["stage"], json!({"pipeline": 1, "index": 1}));
    assert_eq!(unit(&value, 2)["handled_by_builtin"], json!(false));
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 2,
            program: "oddtool",
            key: Some("oddtool"),
        }],
    );
}

#[test]
fn complete_partial_and_opaque_coverage_all_exit_zero() {
    for (command, coverage) in [
        ("echo hello", "complete"),
        ("cat input.txt > output.txt", "complete"),
        ("cat a.txt && oddtool", "partial"),
        ("$CMD arg", "opaque"),
        ("tar -xPf backup.tar", "opaque"),
    ] {
        let output = invoke(&["analyze", "--cwd", "/work", "--command", command], b"")
            .expect("spawn shellscope");
        assert_success(&output);
        let value = parse_json(&output.stdout);
        assert_eq!(at(&value, "coverage"), coverage, "command: {command}");
    }
}

#[test]
fn opaque_dynamic_program_and_unbounded_archive_record_their_targets() {
    let value = analyze("$CMD arg");
    assert_report(&value, "opaque", &[]);
    assert_eq!(unit(&value, 0)["program"], "$CMD");
    assert_eq!(unit(&value, 0)["key"], json!(null));
    assert_eq!(unit(&value, 0)["handled_by_builtin"], json!(false));
    assert_eq!(
        unit(&value, 0)["args"],
        json!([{"type": "known", "text": "arg"}])
    );
    assert_unknowns(
        &value,
        &[ExpectedUnknown {
            unit_index: 0,
            program: "$CMD",
            key: None,
        }],
    );

    let value = analyze("tar -xPf backup.tar");
    assert_report(
        &value,
        "opaque",
        &[
            op("read", exact("/work/backup.tar"), "backup.tar", Some(0)),
            op(
                "write",
                unbounded("unpacks to absolute paths only known when it runs"),
                "unpacks to absolute paths only known when it runs",
                Some(0),
            ),
            op("write", tree("/work"), ".", Some(0)),
        ],
    );
    assert_eq!(unit(&value, 0)["key"], "tar");
    assert_unknowns(&value, &[]);
}

#[test]
fn command_and_stdin_agree_for_multiline_posix_and_windows_input() {
    let value = analyze_from_both_sources(POSIX_BASE, "cd /srv && cat config\nrm -f /tmp/out\n");
    assert_report(
        &value,
        "complete",
        &[
            op("list_or_stat", exact("/srv"), "/srv", Some(0)),
            op("read", exact("/srv/config"), "config", Some(1)),
            op("delete", exact("/tmp/out"), "/tmp/out", Some(2)),
        ],
    );
    assert_eq!(
        unit(&value, 1)["dir"],
        json!({"type": "known", "text": "/srv"})
    );

    let value = analyze_from_both_sources(
        POWERSHELL_BASE,
        concat!(
            "Get-Content C:\\work\\in.txt | Set-Content C:\\work\\out.txt\n",
            "Remove-Item C:\\work\\old.txt\n"
        ),
    );
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact(r"C:\work\in.txt"), r"C:\work\in.txt", Some(0)),
            op(
                "write",
                exact(r"C:\work\out.txt"),
                r"C:\work\out.txt",
                Some(1),
            ),
            op(
                "delete",
                exact(r"C:\work\old.txt"),
                r"C:\work\old.txt",
                Some(2),
            ),
        ],
    );
    assert_eq!(unit(&value, 0)["shell"], "powershell");
    assert_eq!(unit(&value, 1)["stage"], json!({"pipeline": 1, "index": 1}));
    // A newline starts a new PowerShell pipeline; stage is never null there.
    assert_eq!(unit(&value, 2)["stage"], json!({"pipeline": 2, "index": 0}));

    let value = analyze_from_both_sources(
        CMD_BASE,
        concat!("type C:\\work\\a.txt\n", "del C:\\work\\b.txt\n"),
    );
    assert_report(
        &value,
        "complete",
        &[
            op("read", exact(r"C:\work\a.txt"), r"C:\work\a.txt", Some(0)),
            op("delete", exact(r"C:\work\b.txt"), r"C:\work\b.txt", Some(1)),
        ],
    );
    assert_eq!(unit(&value, 0)["shell"], "cmd");
    assert_eq!(unit(&value, 1)["program"], "del");
}
