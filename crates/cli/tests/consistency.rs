//! Independent consistency suite: direct engine report versus CLI JSON.
//!
//! Each corpus case builds the same `Paths` the CLI context would build, calls
//! `shell_cassandra_shell::analyze_ops` directly, maps the returned `OpsReport` to
//! the documented schema v1 wire shape with the local mapping below, and
//! compares that value with the JSON printed by the real binary. Hand-written
//! canonical values (the two documented examples, a plain `rm` and a plain
//! `chmod`) anchor both sides so they cannot agree on a shared misreading. The
//! default schema 2 summary is compared with an independent JSON-level
//! projection of the verbose report written from `docs/cli.md`.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test helpers make a mismatch fail the test with the case name"
)]

mod common;

use std::collections::BTreeSet;
use std::path::Path;

use common::examples::{DOC_V1_LOCAL_JSON, DOC_V1_SSH_JSON, DOC_V2_LOCAL_JSON};
use common::*;
use serde_json::{json, Value};
use shell_cassandra_shell::{
    analyze_ops, ArgView, Certainty, Coverage, Executor, FileOp, OpKind, OpsReport, Paths,
    PipelineStage, Shell, TargetPath, UnitView, UnknownUnit,
};

/// One analysis request: dialect, lexical context and command text.
#[derive(Clone, Copy, Debug)]
struct Case {
    name: &'static str,
    shell: Shell,
    cwd: &'static str,
    home: &'static str,
    workspaces: &'static [&'static str],
    command: &'static str,
}

/// A POSIX case using the documented `/work` and `/home/local` defaults.
const fn posix(name: &'static str, command: &'static str) -> Case {
    Case {
        name,
        shell: Shell::Posix,
        cwd: "/work",
        home: "/home/local",
        workspaces: &[],
        command,
    }
}

/// Corpus cases, stored as a slice so adding a valid case needs no count edit.
static CORPUS: &[Case] = &[
    posix("doc_local_example", "cat input.txt > output.txt"),
    posix(
        "all_kinds",
        "mkdir -p build && cat in.txt > out.txt && cp a.txt b.txt && mv c.txt d.txt && rm -f old.txt && chmod 755 script.sh && ln -s target.txt link.txt",
    ),
    posix("rm_tree", "rm -rf temp"),
    posix("chmod_plain", "chmod 755 script.sh"),
    posix("glob_delete", "rm *.tmp"),
    posix("grep_tree", "grep -R foo src"),
    posix("redirect_append", "echo hi >> log.txt"),
    posix("redirect_both", "cat < in.txt > out.txt"),
    posix("lexical_dotdot", "cat ../input.txt"),
    Case {
        name: "home_expansion",
        shell: Shell::Posix,
        cwd: "/srv/app",
        home: "/srv/home",
        workspaces: &["/srv"],
        command: "cat ~/notes.txt; cat rel",
    },
    Case {
        name: "workspace_explicit",
        shell: Shell::Posix,
        cwd: "/work",
        home: "/home/local",
        workspaces: &["/other", "/work"],
        command: "cat /other/a && cat /work/b",
    },
    posix("dynamic_unknown", "cat $FILE"),
    posix("cd_semi_rm", "cd sub; rm x.txt"),
    posix("cd_twice_rm", "cd sub; cd other; rm x.txt"),
    posix("cd_template", "cd \"x$Y\" && rm q"),
    posix("seq_pipelines", "ls a | cat; cat b | tee c"),
    posix("xargs_input", "ls | xargs rm"),
    posix("wrappers", "sudo env X=1 rm x.txt"),
    posix("unbounded_tar", "tar -xPf backup.tar"),
    posix("dynamic_program", "$CMD arg"),
    posix("unknown_script_partial", "./custom_script.sh && rm temp.log"),
    posix("partial_no_unknown", "BASH_ENV=e.sh echo hi"),
    posix("unterminated_quote", "echo \""),
    Case {
        name: "cmd_glob_delete",
        shell: Shell::Cmd,
        cwd: r"C:\work",
        home: r"C:\Users\local",
        workspaces: &[],
        command: "del /s *.yaml",
    },
    Case {
        name: "ps_read_null",
        shell: Shell::PowerShell,
        cwd: r"C:\work",
        home: r"C:\Users\local",
        workspaces: &[],
        command: "Get-Content $null",
    },
    Case {
        name: "ps_write_append",
        shell: Shell::PowerShell,
        cwd: r"C:\work",
        home: r"C:\Users\local",
        workspaces: &[],
        command: r"Add-Content -Path C:\work\log.txt -Value 'x'",
    },
    posix(
        "py_remove",
        "python3 -c \"import os; os.remove('tmp.txt')\"",
    ),
    posix(
        "js_write",
        "node -e \"require('fs').writeFileSync('out.txt','x')\"",
    ),
    posix("rb_read", "ruby -e \"puts File.read('in.txt')\""),
    posix("pl_unlink", "perl -e 'unlink \"tmp.txt\"'"),
    posix("ssh_basic", "ssh build 'cat config'"),
    posix(
        "ssh_doc_example",
        "ssh -p 2222 dev@build 'cat config | oddtool' > status.txt",
    ),
    posix("ssh_user_only", "ssh alice@build cat /srv/a"),
    posix("ssh_port_only", "ssh -p 2222 build cat /srv/a"),
    posix("ssh_remote_cd", "ssh build 'cd a && cat x'"),
    posix(
        "ssh_same_path",
        "cat /work/config; ssh build 'cat /work/config'",
    ),
    posix(
        "ssh_merge_pipelines",
        "ssh a \"cat /a | tee /b\" | ssh b \"cat | tee /c\"",
    ),
    posix("ssh_duplicate_units", "ssh h \"cat /x\"; ssh h \"cat /x\""),
    posix(
        "ssh_merged_nonfile",
        "cat /dev/null; ssh h 'cat /dev/null'; ssh j 'tar -xPf archive'",
    ),
    posix("ssh_nested", "ssh build 'ssh other cat config'"),
];

fn corpus_case(name: &str) -> &'static Case {
    CORPUS
        .iter()
        .find(|case| case.name == name)
        .unwrap_or_else(|| panic!("corpus has no case named {name:?}"))
}

/// Build the engine context from the same inputs the CLI context uses.
fn paths_for(case: &Case) -> Paths {
    let workspaces = if case.workspaces.is_empty() {
        vec![case.cwd]
    } else {
        case.workspaces.to_vec()
    };
    Paths::new(case.cwd, case.home, workspaces)
}

fn engine_report(case: &Case) -> OpsReport {
    analyze_ops(case.command, case.shell, &paths_for(case))
}

fn expected_report(case: &Case) -> Value {
    map_report(&engine_report(case))
}

fn cli_args(case: &Case, verbose: bool) -> Vec<&'static str> {
    let mut args = vec!["analyze"];
    if verbose {
        args.push("--verbose");
    }
    args.extend([
        "--shell",
        shell_wire(case.shell),
        "--cwd",
        case.cwd,
        "--home",
        case.home,
    ]);
    for &workspace in case.workspaces {
        args.push("--workspace");
        args.push(workspace);
    }
    args.push("--command");
    args.push(case.command);
    args
}

fn cli_report(case: &Case) -> Value {
    run_json(&cli_args(case, true), b"")
}

/// Run a corpus case without `--verbose`, so the CLI prints its default output.
fn default_cli_report(case: &Case) -> Value {
    run_json(&cli_args(case, false), b"")
}

// The three `corpus_covers_*` tests are corpus coverage checks over actual
// CLI output. They assert which documented wire values and shapes the corpus
// exercises; they do not re-compare the engine mapping.

/// Reports printed by the real CLI for every corpus case.
fn corpus_reports() -> Vec<Value> {
    CORPUS.iter().map(cli_report).collect()
}

// --- Independent engine-to-wire mapping (written from docs/cli.md and v1.rs). ---

fn shell_wire(shell: Shell) -> &'static str {
    match shell {
        Shell::Posix => "posix",
        Shell::PowerShell => "powershell",
        Shell::Cmd => "cmd",
        other => panic!("no v1 shell name for {other:?}"),
    }
}

fn coverage_wire(coverage: Coverage) -> &'static str {
    match coverage {
        Coverage::Complete => "complete",
        Coverage::Partial => "partial",
        Coverage::Opaque => "opaque",
        other => panic!("no v1 coverage name for {other:?}"),
    }
}

fn op_kind_wire(op: OpKind) -> &'static str {
    match op {
        OpKind::Read => "read",
        OpKind::ListOrStat => "list_or_stat",
        OpKind::Write => "write",
        OpKind::CreateDir => "create_dir",
        OpKind::Delete => "delete",
        OpKind::MoveSource => "move_source",
        OpKind::LinkTarget => "link_target",
        OpKind::ChmodOrChown => "chmod_or_chown",
        other => panic!("no v1 operation name for {other:?}"),
    }
}

fn certainty_wire(certainty: Certainty) -> &'static str {
    match certainty {
        Certainty::Possible => "possible",
        Certainty::Exact => "exact",
    }
}

fn path_text(path: &Path) -> &str {
    path.to_str()
        .expect("engine paths in this corpus must be UTF-8")
}

fn map_executor(executor: &Executor) -> Value {
    match executor {
        Executor::Local => json!({"type": "local"}),
        Executor::Ssh { host, user, port } => {
            let host: &str = host;
            let user: Option<&str> = user.as_deref();
            let port: Option<u16> = *port;
            json!({"type": "ssh", "host": host, "user": user, "port": port})
        }
        Executor::Unknown => json!({"type": "unknown"}),
        other => panic!("no v1 executor mapping for {other:?}"),
    }
}

fn map_target(target: &TargetPath) -> Value {
    match target {
        TargetPath::Exact(path) => json!({"type": "exact", "path": path_text(path)}),
        TargetPath::Glob {
            base,
            pattern,
            recursive,
        } => json!({
            "type": "glob",
            "base": path_text(base),
            "pattern": pattern.as_str(),
            "recursive": *recursive,
        }),
        TargetPath::Tree {
            root,
            follows_links,
        } => json!({
            "type": "tree",
            "root": path_text(root),
            "follows_links": *follows_links,
        }),
        TargetPath::Dynamic { raw, cwd } => json!({
            "type": "dynamic",
            "raw": raw.as_str(),
            "cwd": cwd.as_deref().map(path_text),
        }),
        TargetPath::Unbounded { reason } => {
            json!({"type": "unbounded", "reason": reason.as_str()})
        }
        other => panic!("no v1 target mapping for {other:?}"),
    }
}

fn map_arg(arg: &ArgView) -> Value {
    match arg {
        ArgView::Known(text) => json!({"type": "known", "text": text.as_str()}),
        ArgView::Unknown(text) => json!({"type": "unknown", "text": text.as_str()}),
        ArgView::Template(text) => json!({"type": "template", "text": text.as_str()}),
        ArgView::Input => json!({"type": "input"}),
        ArgView::Null => json!({"type": "null"}),
        other => panic!("no v1 argument mapping for {other:?}"),
    }
}

fn map_optional_arg(arg: Option<&ArgView>) -> Value {
    arg.map_or(Value::Null, map_arg)
}

fn map_stage(stage: PipelineStage) -> Value {
    json!({"pipeline": stage.pipeline, "index": stage.index})
}

fn map_operation(op: &FileOp) -> Value {
    json!({
        "executor": map_executor(&op.executor),
        "op": op_kind_wire(op.op),
        "target": map_target(&op.target),
        "certainty": certainty_wire(op.certainty),
        "source_unit": op.source_unit,
        "raw_arg": op.raw_arg.as_str(),
    })
}

fn map_unit(unit: &UnitView) -> Value {
    let args: Vec<Value> = unit.args.iter().map(map_arg).collect();
    let other_dirs: Vec<Value> = unit
        .other_dirs
        .iter()
        .map(|dir| map_optional_arg(dir.as_ref()))
        .collect();
    let wrappers: Vec<&str> = unit.wrappers.iter().map(String::as_str).collect();
    json!({
        "executor": map_executor(&unit.executor),
        "unit_index": unit.unit_index,
        "shell": shell_wire(unit.shell),
        "program": unit.program.as_str(),
        "key": unit.key.as_deref(),
        "args": args,
        "dir": map_optional_arg(unit.dir.as_ref()),
        "other_dirs": other_dirs,
        "wrappers": wrappers,
        "stage": unit.stage.map_or(Value::Null, map_stage),
        "handled_by_builtin": unit.handled_by_builtin,
    })
}

fn map_unknown_unit(unknown: &UnknownUnit) -> Value {
    json!({
        "unit_index": unknown.unit_index,
        "program": unknown.program.as_str(),
        "key": unknown.key.as_deref(),
        "reason": unknown.reason.as_str(),
    })
}

fn map_report(report: &OpsReport) -> Value {
    json!({
        "schema_version": 1,
        "coverage": coverage_wire(report.coverage),
        "operations": report.ops.iter().map(map_operation).collect::<Vec<_>>(),
        "units": report.units.iter().map(map_unit).collect::<Vec<_>>(),
        "unknown_units": report
            .unknown_units
            .iter()
            .map(map_unknown_unit)
            .collect::<Vec<_>>(),
        "non_file_ops": report.non_file_ops,
    })
}

// --- Corpus-wide equality and contract coverage. ---

#[test]
fn engine_mapping_matches_cli_output_for_every_corpus_case() {
    let mut names = BTreeSet::new();
    for case in CORPUS {
        let name = case.name;
        assert!(names.insert(name), "duplicate corpus case name: {name}");
        let expected = expected_report(case);
        let actual = cli_report(case);
        assert_eq!(
            actual, expected,
            "case `{name}` (shell {:?}): engine mapping differs from CLI output for command {:?}",
            case.shell, case.command
        );
    }
}

// --- Independent v1-to-v2 projection (written from docs/cli.md). ---

/// Project a parsed schema-1 verbose report onto the documented schema-2 summary.
///
/// This is a JSON-value transformation only: it deliberately shares no code
/// with the production summary and never looks at the engine structs.
fn project_v2(verbose: &Value) -> Value {
    let mut summary = serde_json::Map::new();
    summary.insert("schema_version".to_owned(), json!(2));
    summary.insert("coverage".to_owned(), verbose["coverage"].clone());
    summary.insert(
        "operations".to_owned(),
        Value::Array(
            verbose["operations"]
                .as_array()
                .expect("verbose operations must be an array")
                .iter()
                .map(project_operation_v2)
                .collect(),
        ),
    );
    let unknown_units: Vec<Value> = verbose["unknown_units"]
        .as_array()
        .expect("verbose unknown_units must be an array")
        .iter()
        .map(|unknown| unknown["program"].clone())
        .collect();
    if !unknown_units.is_empty() {
        summary.insert("unknown_units".to_owned(), Value::Array(unknown_units));
    }
    Value::Object(summary)
}

/// Project one v1 operation: an exact target becomes `path`, other targets are
/// kept whole; `executor` and `certainty` appear only when not the defaults.
fn project_operation_v2(operation: &Value) -> Value {
    let mut projected = serde_json::Map::new();
    projected.insert("op".to_owned(), operation["op"].clone());
    let target = &operation["target"];
    if target["type"] == "exact" {
        projected.insert("path".to_owned(), target["path"].clone());
    } else {
        projected.insert("target".to_owned(), target.clone());
    }
    let executor = &operation["executor"];
    if executor["type"] != "local" {
        projected.insert("executor".to_owned(), executor.clone());
    }
    if operation["certainty"] != "exact" {
        projected.insert("certainty".to_owned(), operation["certainty"].clone());
    }
    Value::Object(projected)
}

#[test]
fn default_output_is_the_documented_v2_projection_of_verbose_output() {
    for case in CORPUS {
        let name = case.name;
        let verbose = cli_report(case);
        let expected = project_v2(&verbose);
        let actual = default_cli_report(case);
        assert_eq!(
            actual, expected,
            "case `{name}` (shell {:?}): default v2 output is not the documented projection of the verbose report for command {:?}",
            case.shell, case.command
        );
    }

    // The documented schema-2 example is the hand-written anchor for the first
    // documented command under the default output mode.
    assert_eq!(
        default_cli_report(corpus_case("doc_local_example")),
        parse_canonical(DOC_V2_LOCAL_JSON),
        "default CLI output differs from the documented schema 2 example"
    );
}

fn wire_values<'a>(items: impl Iterator<Item = &'a Value>, key: &str) -> BTreeSet<&'a str> {
    items
        .filter_map(|item| item.get(key).and_then(Value::as_str))
        .collect()
}

fn wire_types<'a>(items: impl Iterator<Item = &'a Value>) -> BTreeSet<&'a str> {
    wire_values(items, "type")
}

#[test]
fn corpus_covers_all_coverage_operation_and_target_wire_values() {
    let reports = corpus_reports();
    let coverages: BTreeSet<&str> = reports
        .iter()
        .filter_map(|report| report["coverage"].as_str())
        .collect();
    assert_eq!(coverages, BTreeSet::from(["complete", "partial", "opaque"]));

    let operations: Vec<&Value> = reports
        .iter()
        .flat_map(|report| report["operations"].as_array().expect("operations array"))
        .collect();
    assert_eq!(
        wire_values(operations.iter().copied(), "op"),
        BTreeSet::from([
            "read",
            "list_or_stat",
            "write",
            "create_dir",
            "delete",
            "move_source",
            "link_target",
            "chmod_or_chown",
        ])
    );
    assert_eq!(
        wire_values(operations.iter().copied(), "certainty"),
        BTreeSet::from(["possible", "exact"])
    );
    assert_eq!(
        wire_types(operations.iter().map(|operation| &operation["target"])),
        BTreeSet::from(["exact", "glob", "tree", "dynamic", "unbounded"])
    );
    assert_eq!(
        wire_types(operations.iter().map(|operation| &operation["executor"])),
        BTreeSet::from(["local", "ssh"])
    );
    assert!(operations
        .iter()
        .any(|operation| operation["source_unit"].is_null()));
    assert!(operations
        .iter()
        .any(|operation| operation["source_unit"].is_u64()));
    assert!(operations.iter().any(|operation| {
        operation["target"]["type"] == "dynamic" && operation["target"]["cwd"].is_null()
    }));
    assert!(operations.iter().any(|operation| {
        operation["target"]["type"] == "dynamic" && operation["target"]["cwd"].is_string()
    }));
}

#[test]
fn corpus_covers_all_unit_argument_and_null_wire_shapes() {
    let reports = corpus_reports();
    let units: Vec<&Value> = reports
        .iter()
        .flat_map(|report| report["units"].as_array().expect("units array"))
        .collect();
    let args: Vec<&Value> = units
        .iter()
        .flat_map(|unit| unit["args"].as_array().expect("args array"))
        .collect();

    assert_eq!(
        wire_types(args.iter().copied()),
        BTreeSet::from(["known", "unknown", "template", "input", "null"])
    );
    assert_eq!(
        wire_values(units.iter().copied(), "shell"),
        BTreeSet::from(["posix", "powershell", "cmd"])
    );
    assert_eq!(
        wire_types(units.iter().map(|unit| &unit["executor"])),
        BTreeSet::from(["local", "ssh"])
    );
    assert!(units.iter().any(|unit| unit["key"].is_null()));
    assert!(units.iter().any(|unit| unit["key"].is_string()));
    assert!(units.iter().any(|unit| unit["dir"].is_null()));
    assert!(units.iter().any(|unit| unit["dir"].is_object()));
    assert!(units.iter().all(|unit| unit["other_dirs"].is_array()));
    assert!(units.iter().any(|unit| {
        unit["other_dirs"]
            .as_array()
            .expect("other_dirs array")
            .iter()
            .any(Value::is_null)
    }));
    assert!(units.iter().any(|unit| {
        unit["other_dirs"]
            .as_array()
            .expect("other_dirs array")
            .iter()
            .any(Value::is_object)
    }));
    assert!(units.iter().any(|unit| {
        !unit["wrappers"]
            .as_array()
            .expect("wrappers array")
            .is_empty()
    }));
    assert!(units.iter().any(|unit| unit["stage"].is_null()));
    assert!(units
        .iter()
        .any(|unit| { unit["stage"]["pipeline"].is_u64() && unit["stage"]["index"].is_u64() }));
    assert!(units
        .iter()
        .any(|unit| unit["handled_by_builtin"].as_bool() == Some(true)));
    assert!(units
        .iter()
        .any(|unit| unit["handled_by_builtin"].as_bool() == Some(false)));
    assert!(units.iter().all(|unit| unit["args"].is_array()));
    assert!(units
        .iter()
        .any(|unit| { unit["args"].as_array().expect("args array").is_empty() }));
    assert!(units
        .iter()
        .any(|unit| { !unit["args"].as_array().expect("args array").is_empty() }));
}

#[test]
fn corpus_covers_unknown_units_non_file_ops_and_empty_arrays() {
    let reports = corpus_reports();
    let unknowns: Vec<&Value> = reports
        .iter()
        .flat_map(|report| {
            report["unknown_units"]
                .as_array()
                .expect("unknown_units array")
        })
        .collect();

    assert!(!unknowns.is_empty());
    assert!(unknowns.iter().any(|unknown| unknown["key"].is_null()));
    assert!(unknowns.iter().any(|unknown| unknown["key"].is_string()));
    for unknown in &unknowns {
        assert!(
            unknown["unit_index"].is_u64(),
            "unknown unit_index: {unknown}"
        );
        assert!(unknown["program"].is_string(), "unknown program: {unknown}");
        let reason = unknown["reason"]
            .as_str()
            .expect("unknown reason is a string");
        assert!(!reason.is_empty(), "unknown reason is empty: {unknown}");
    }
    assert!(reports.iter().any(|report| {
        report["non_file_ops"]
            .as_u64()
            .expect("non_file_ops is a number")
            > 0
    }));
    assert!(reports.iter().any(|report| report["non_file_ops"] == 0));
    for report in &reports {
        assert!(
            report["non_file_ops"].is_u64(),
            "non_file_ops must be a number: {report}"
        );
        for key in ["operations", "units", "unknown_units"] {
            assert!(
                report[key].is_array(),
                "{key} must always be an array, got {report}"
            );
        }
    }
    assert!(reports.iter().any(|report| {
        report["operations"]
            .as_array()
            .expect("operations array")
            .is_empty()
    }));
    assert!(reports.iter().any(|report| {
        report["unknown_units"]
            .as_array()
            .expect("unknown_units array")
            .is_empty()
    }));
}

// --- Structure: array positions, references, SSH merge and unknown executors. ---

#[test]
fn unit_indices_are_array_positions_and_source_units_resolve() {
    for case in CORPUS {
        let report = cli_report(case);
        let name = case.name;
        let units = report["units"].as_array().expect("units is an array");
        for (position, unit) in units.iter().enumerate() {
            assert_eq!(
                unit["unit_index"],
                json!(position),
                "case `{name}`: unit {position} unit_index is not its array position"
            );
        }
        let operations = report["operations"]
            .as_array()
            .expect("operations is an array");
        for (position, operation) in operations.iter().enumerate() {
            let Some(raw_index) = operation["source_unit"].as_u64() else {
                assert!(
                    operation["source_unit"].is_null(),
                    "case `{name}`: operation {position} source_unit is neither null nor an integer"
                );
                continue;
            };
            let index = usize::try_from(raw_index).expect("a unit index fits in usize");
            let unit = units.get(index).unwrap_or_else(|| {
                panic!("case `{name}`: operation {position} references missing unit {index}")
            });
            assert_eq!(
                unit["executor"], operation["executor"],
                "case `{name}`: operation {position} executor differs from units[{index}]"
            );
        }
    }
}

#[test]
fn unknown_units_index_the_unit_that_reports_the_same_program() {
    for case in CORPUS {
        let report = cli_report(case);
        let name = case.name;
        let units = report["units"].as_array().expect("units is an array");
        let unknowns = report["unknown_units"]
            .as_array()
            .expect("unknown_units is an array");
        for (position, unknown) in unknowns.iter().enumerate() {
            let raw_index = unknown["unit_index"].as_u64().unwrap_or_else(|| {
                panic!("case `{name}`: unknown {position} unit_index is not an integer")
            });
            let index = usize::try_from(raw_index).expect("a unit index fits in usize");
            let unit = units.get(index).unwrap_or_else(|| {
                panic!("case `{name}`: unknown {position} references missing unit {index}")
            });
            assert!(
                unit["executor"]["type"] == "local" || unit["executor"]["type"] == "ssh",
                "case `{name}`: unknown {position} resolves to an executor object: {unit}"
            );
            assert_eq!(
                unit["program"], unknown["program"],
                "case `{name}`: unknown {position} program differs from units[{index}]"
            );
            assert_eq!(
                unit["key"], unknown["key"],
                "case `{name}`: unknown {position} key differs from units[{index}]"
            );
        }
    }
}

#[test]
fn unknown_unit_indices_resolve_to_their_remote_executors() {
    let documented = cli_report(corpus_case("ssh_doc_example"));
    assert_eq!(at(&documented, "unknown_units.0.unit_index"), 2);
    assert_eq!(at(&documented, "unknown_units.0.program"), "oddtool");
    assert_eq!(at(&documented, "unknown_units.0.key"), "oddtool");
    assert_eq!(at(&documented, "units.2.program"), "oddtool");
    assert_eq!(at(&documented, "units.2.handled_by_builtin"), false);
    assert_eq!(
        at(&documented, "units.2.executor"),
        &json!({"type": "ssh", "host": "build", "user": "dev", "port": 2222})
    );
    assert_eq!(
        at(&documented, "units.0.executor"),
        &json!({"type": "local"})
    );

    let nested = cli_report(corpus_case("ssh_nested"));
    assert_eq!(at(&nested, "coverage"), "partial");
    assert_eq!(at(&nested, "unknown_units.0.unit_index"), 1);
    assert_eq!(at(&nested, "unknown_units.0.program"), "ssh");
    assert_eq!(at(&nested, "unknown_units.0.key"), "ssh");
    assert_eq!(at(&nested, "units.1.program"), "ssh");
    assert_eq!(at(&nested, "units.1.handled_by_builtin"), false);
    assert_eq!(
        at(&nested, "units.1.executor"),
        &json!({"type": "ssh", "host": "build", "user": null, "port": null})
    );
    assert_eq!(at(&nested, "units.0.executor"), &json!({"type": "local"}));
    assert!(at(&nested, "unknown_units.0.reason")
        .as_str()
        .is_some_and(|reason| !reason.is_empty()));
    assert_eq!(at(&nested, "operations"), &json!([]));
}

#[test]
fn ssh_merge_rebases_pipeline_numbers_and_source_units() {
    let merged = cli_report(corpus_case("ssh_merge_pipelines"));
    assert_eq!(at(&merged, "coverage"), "complete");
    assert_eq!(
        at(&merged, "units.0.stage"),
        &json!({"pipeline": 1, "index": 0})
    );
    assert_eq!(
        at(&merged, "units.1.stage"),
        &json!({"pipeline": 1, "index": 1})
    );
    assert_eq!(
        at(&merged, "units.2.stage"),
        &json!({"pipeline": 2, "index": 0})
    );
    assert_eq!(
        at(&merged, "units.3.stage"),
        &json!({"pipeline": 2, "index": 1})
    );
    assert_eq!(
        at(&merged, "units.4.stage"),
        &json!({"pipeline": 3, "index": 0})
    );
    assert_eq!(
        at(&merged, "units.5.stage"),
        &json!({"pipeline": 3, "index": 1})
    );
    assert_eq!(at(&merged, "operations.0.source_unit"), 2);
    assert_eq!(at(&merged, "operations.1.source_unit"), 3);
    assert_eq!(at(&merged, "operations.2.source_unit"), 5);

    let duplicates = cli_report(corpus_case("ssh_duplicate_units"));
    assert_eq!(at(&duplicates, "operations.0.source_unit"), 2);
    assert_eq!(at(&duplicates, "operations.1.source_unit"), 3);
    assert_eq!(
        at(&duplicates, "operations.0.target"),
        at(&duplicates, "operations.1.target")
    );
    assert_eq!(
        at(&duplicates, "units.2.executor"),
        at(&duplicates, "units.3.executor")
    );
    assert_eq!(at(&duplicates, "units.2.unit_index"), 2);
    assert_eq!(at(&duplicates, "units.3.unit_index"), 3);
}

#[test]
fn same_path_local_and_remote_operations_keep_their_executors() {
    let read = cli_report(corpus_case("ssh_same_path"));
    assert_eq!(at(&read, "operations.0.target.path"), "/work/config");
    assert_eq!(at(&read, "operations.1.target.path"), "/work/config");
    assert_eq!(
        at(&read, "operations.0.executor"),
        &json!({"type": "local"})
    );
    assert_eq!(
        at(&read, "operations.1.executor"),
        &json!({"type": "ssh", "host": "build", "user": null, "port": null})
    );
    assert_eq!(at(&read, "operations.0.source_unit"), 0);
    assert_eq!(at(&read, "operations.1.source_unit"), 2);
    assert_eq!(at(&read, "units.1.executor"), &json!({"type": "local"}));
    assert_eq!(
        at(&read, "units.2.executor"),
        at(&read, "operations.1.executor")
    );
}

#[test]
fn ssh_executors_report_only_explicit_user_and_port() {
    let host_only = cli_report(corpus_case("ssh_basic"));
    assert_eq!(
        at(&host_only, "units.1.executor"),
        &json!({"type": "ssh", "host": "build", "user": null, "port": null})
    );
    let user_only = cli_report(corpus_case("ssh_user_only"));
    assert_eq!(
        at(&user_only, "units.1.executor"),
        &json!({"type": "ssh", "host": "build", "user": "alice", "port": null})
    );
    let port_only = cli_report(corpus_case("ssh_port_only"));
    assert_eq!(
        at(&port_only, "units.1.executor"),
        &json!({"type": "ssh", "host": "build", "user": null, "port": 2222})
    );
    let both = cli_report(corpus_case("ssh_doc_example"));
    assert_eq!(at(&both, "units.0.executor"), &json!({"type": "local"}));
    assert_eq!(
        at(&both, "units.1.executor"),
        &json!({"type": "ssh", "host": "build", "user": "dev", "port": 2222})
    );
    assert_eq!(
        at(&both, "operations.0.executor"),
        &json!({"type": "local"})
    );
    assert_eq!(
        at(&both, "operations.1.executor"),
        at(&both, "units.1.executor")
    );
}

#[test]
fn ssh_relative_dynamic_targets_keep_the_directory_prefix_in_raw() {
    let report = cli_report(corpus_case("ssh_remote_cd"));
    assert_eq!(at(&report, "operations.0.op"), "list_or_stat");
    assert_eq!(
        at(&report, "operations.0.target"),
        &json!({"type": "dynamic", "raw": "a", "cwd": null})
    );
    assert_eq!(at(&report, "operations.0.raw_arg"), "a");
    assert_eq!(at(&report, "operations.1.op"), "read");
    assert_eq!(
        at(&report, "operations.1.target"),
        &json!({"type": "dynamic", "raw": "a/x", "cwd": null})
    );
    assert_eq!(at(&report, "operations.1.raw_arg"), "x");
    assert_eq!(
        at(&report, "units.2.dir"),
        &json!({"type": "known", "text": "a"})
    );
    assert_eq!(at(&report, "units.2.handled_by_builtin"), true);
}

#[test]
fn parse_limit_report_has_empty_units_and_matches_engine() {
    let command = format!("echo a{}", " | cat".repeat(401));
    let paths = Paths::new("/work", "/home/local", ["/work"]);
    let expected = map_report(&analyze_ops(&command, Shell::Posix, &paths));
    let actual = run_json(
        &[
            "analyze",
            "--verbose",
            "--cwd",
            "/work",
            "--home",
            "/home/local",
            "--command",
            command.as_str(),
        ],
        b"",
    );
    assert_eq!(
        actual, expected,
        "parse-limit report differs from the engine mapping"
    );
    assert_eq!(at(&actual, "coverage"), "opaque");
    assert_eq!(at(&actual, "schema_version"), 1);
    assert_eq!(at(&actual, "non_file_ops"), 0);
    assert!(at(&actual, "units").as_array().is_some_and(Vec::is_empty));
    assert!(at(&actual, "operations")
        .as_array()
        .is_some_and(Vec::is_empty));
    assert!(at(&actual, "unknown_units")
        .as_array()
        .is_some_and(Vec::is_empty));
}

// --- Hand-written canonical values, independent of the mapping above. ---

// Transcribed by hand from the schema: `rm -rf temp` deletes a tree.
const RM_TREE_JSON: &str = r#"{
  "schema_version": 1,
  "coverage": "complete",
  "operations": [
    {
      "executor": {"type": "local"},
      "op": "delete",
      "target": {"type": "tree", "root": "/work/temp", "follows_links": false},
      "certainty": "exact",
      "source_unit": 0,
      "raw_arg": "temp"
    }
  ],
  "units": [
    {
      "executor": {"type": "local"},
      "unit_index": 0,
      "shell": "posix",
      "program": "rm",
      "key": "rm",
      "args": [{"type": "known", "text": "-rf"}, {"type": "known", "text": "temp"}],
      "dir": null,
      "other_dirs": [],
      "wrappers": [],
      "stage": null,
      "handled_by_builtin": true
    }
  ],
  "unknown_units": [],
  "non_file_ops": 0
}"#;

// Transcribed by hand from the schema: `chmod 755 script.sh` changes one path.
const CHMOD_JSON: &str = r#"{
  "schema_version": 1,
  "coverage": "complete",
  "operations": [
    {
      "executor": {"type": "local"},
      "op": "chmod_or_chown",
      "target": {"type": "exact", "path": "/work/script.sh"},
      "certainty": "exact",
      "source_unit": 0,
      "raw_arg": "script.sh"
    }
  ],
  "units": [
    {
      "executor": {"type": "local"},
      "unit_index": 0,
      "shell": "posix",
      "program": "chmod",
      "key": "chmod",
      "args": [{"type": "known", "text": "755"}, {"type": "known", "text": "script.sh"}],
      "dir": null,
      "other_dirs": [],
      "wrappers": [],
      "stage": null,
      "handled_by_builtin": true
    }
  ],
  "unknown_units": [],
  "non_file_ops": 0
}"#;

fn parse_canonical(text: &str) -> Value {
    serde_json::from_str(text).expect("hand-written canonical JSON parses")
}

#[test]
fn canonical_reports_match_hand_written_values() {
    let canonical = [
        ("doc_local_example", DOC_V1_LOCAL_JSON),
        ("ssh_doc_example", DOC_V1_SSH_JSON),
        ("rm_tree", RM_TREE_JSON),
        ("chmod_plain", CHMOD_JSON),
    ];
    for (name, text) in canonical {
        let expected = parse_canonical(text);
        let entry = corpus_case(name);
        assert_eq!(
            map_report(&engine_report(entry)),
            expected,
            "engine mapping differs from the hand-written `{name}` report"
        );
        assert_eq!(
            cli_report(entry),
            expected,
            "CLI output differs from the hand-written `{name}` report"
        );
    }
}
