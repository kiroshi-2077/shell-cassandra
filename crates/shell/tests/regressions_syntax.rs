//! POSIX execution-model regressions: background commands and sourced files
//! must not leave the line in a folder it did not move to.

use std::path::PathBuf;

use shell_cassandra_shell::{
    analyze_ops, Certainty, Coverage, FileOp, OpKind, Paths, Shell, TargetPath,
};

fn paths() -> Paths {
    Paths::new("/work/app", "/home/me", ["/work/app"])
}

fn has_op(ops: &[FileOp], kind: OpKind, target: &TargetPath, certainty: Certainty) -> bool {
    ops.iter()
        .any(|op| op.op == kind && op.target == *target && op.certainty == certainty)
}

fn has_delete(report: &shell_cassandra_shell::OpsReport, target: &TargetPath) -> bool {
    report
        .ops
        .iter()
        .any(|op| op.op == OpKind::Delete && op.target == *target)
}

fn has_dynamic(report: &shell_cassandra_shell::OpsReport, kind: OpKind, raw: &str) -> bool {
    report.ops.iter().any(|op| {
        op.op == kind && matches!(&op.target, TargetPath::Dynamic { raw: got, .. } if got == raw)
    })
}

fn exact(path: &str) -> TargetPath {
    TargetPath::Exact(PathBuf::from(path))
}

#[test]
fn background_cd_does_not_move_the_line() {
    let p = paths();
    let report = analyze_ops("cd /tmp & rm x", Shell::Posix, &p);
    assert!(has_op(
        &report.ops,
        OpKind::ListOrStat,
        &exact("/tmp"),
        Certainty::Exact
    ));
    // The `cd` ran in a background subshell: `rm x` is in the line's folder.
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &exact("/work/app/x"),
        Certainty::Exact
    ));
    assert!(!has_delete(&report, &exact("/tmp/x")), "{:#?}", report.ops);
}

#[test]
fn background_group_and_wait_do_not_move_the_line() {
    let p = paths();
    for command in [
        "{ cd /tmp; } & rm x",
        "(cd /tmp) & rm x",
        "cd /tmp & wait; rm x",
        "true; cd /tmp & rm x",
        "if true; then cd /tmp & rm x; fi",
    ] {
        let report = analyze_ops(command, Shell::Posix, &p);
        assert!(
            has_op(
                &report.ops,
                OpKind::Delete,
                &exact("/work/app/x"),
                Certainty::Exact
            ),
            "{command}: {:#?}",
            report.ops
        );
        assert!(!has_delete(&report, &exact("/tmp/x")), "{command}");
    }
}

#[test]
fn a_later_cd_after_a_background_cd_still_moves_the_line() {
    let p = paths();
    let report = analyze_ops("cd /tmp & cd /var; rm x", Shell::Posix, &p);
    // `cd /tmp` runs in the background; only the plain `cd /var` moves the
    // line (and may fail, leaving it in /work/app).
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &exact("/var/x"),
        Certainty::Exact
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &exact("/work/app/x"),
        Certainty::Possible
    ));
    assert!(!has_delete(&report, &exact("/tmp/x")), "{:#?}", report.ops);
}

#[test]
fn source_of_an_unread_file_leaves_cwd_unknown() {
    let p = paths();
    for command in [
        "source ./env.sh; rm y",
        ". ./env.sh; rm y",
        "source ./env.sh && rm y",
    ] {
        let report = analyze_ops(command, Shell::Posix, &p);
        assert_eq!(report.coverage, Coverage::Partial, "{command}");
        // The source unit itself still reports its Read.
        assert!(
            has_op(
                &report.ops,
                OpKind::Read,
                &exact("/work/app/env.sh"),
                Certainty::Exact
            ),
            "{command}: {:#?}",
            report.ops
        );
        // The sourced file may cd anywhere: no Exact target in /work/app.
        assert!(!has_delete(&report, &exact("/work/app/y")), "{command}");
        assert!(has_dynamic(&report, OpKind::Delete, "y"), "{command}");
    }
}

#[test]
fn source_of_a_dynamic_path_also_leaves_cwd_unknown() {
    let p = paths();
    for command in [r#"source "$f"; rm y"#, r#"source <(echo "rm x"); rm y"#] {
        let report = analyze_ops(command, Shell::Posix, &p);
        assert_eq!(report.coverage, Coverage::Partial, "{command}");
        assert!(
            has_dynamic(&report, OpKind::Read, "\"$f\"")
                || has_dynamic(&report, OpKind::Read, "<(echo \"rm x\")")
        );
        assert!(
            !has_delete(&report, &exact("/work/app/y")),
            "{command}: {:#?}",
            report.ops
        );
        assert!(has_dynamic(&report, OpKind::Delete, "y"), "{command}");
    }
}

#[test]
fn source_in_a_subshell_or_the_background_does_not_move_the_line() {
    let p = paths();
    for command in ["(source ./env.sh); rm y", "source ./env.sh & rm y"] {
        let report = analyze_ops(command, Shell::Posix, &p);
        assert_eq!(report.coverage, Coverage::Partial, "{command}");
        assert!(
            has_op(
                &report.ops,
                OpKind::Delete,
                &exact("/work/app/y"),
                Certainty::Exact
            ),
            "{command}: {:#?}",
            report.ops
        );
    }
}

#[test]
fn redirects_after_a_source_are_dynamic() {
    let p = paths();
    let report = analyze_ops("source ./env.sh; echo hi > out", Shell::Posix, &p);
    assert_eq!(report.coverage, Coverage::Partial);
    assert!(
        has_dynamic(&report, OpKind::Write, "out"),
        "{:#?}",
        report.ops
    );
}
