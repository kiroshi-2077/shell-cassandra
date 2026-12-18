//! Regression tests for PowerShell and cmd parsing fixes.
//!
//! Each test pins one of the mismatches recorded in the PowerShell/cmd audit:
//! `-LiteralPath` wildcards, quoted cmd write redirects, reader value
//! parameters, `rd` without `/s`, PowerShell `mkdir`, and `Rename-Item`'s
//! positional new name.

use std::path::PathBuf;

use shell_cassandra_shell::{
    analyze_ops, Certainty, Coverage, FileOp, OpKind, Paths, Shell, TargetPath,
};

fn windows_paths() -> Paths {
    Paths::new(r"C:\work", r"C:\Users\me", [r"C:\work"])
}

fn exact(path: &str) -> TargetPath {
    TargetPath::Exact(PathBuf::from(path))
}

fn has_op(ops: &[FileOp], kind: OpKind, target: &TargetPath, certainty: Certainty) -> bool {
    ops.iter()
        .any(|op| op.op == kind && op.target == *target && op.certainty == certainty)
}

fn analyze(shell: Shell, command: &str) -> shell_cassandra_shell::OpsReport {
    analyze_ops(command, shell, &windows_paths())
}

#[test]
fn powershell_literal_path_wildcards_are_not_globs() {
    let report = analyze(
        Shell::PowerShell,
        r"Remove-Item -LiteralPath 'myFile[1].txt'",
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(
        has_op(
            &report.ops,
            OpKind::Delete,
            &exact(r"C:\work\myFile[1].txt"),
            Certainty::Exact,
        ),
        "{:#?}",
        report.ops
    );
    assert!(
        !report
            .ops
            .iter()
            .any(|op| matches!(op.target, TargetPath::Glob { .. })),
        "a literal path must not be a glob: {:#?}",
        report.ops
    );

    let report = analyze(Shell::PowerShell, r"Remove-Item -LiteralPath '*.txt'");
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &exact(r"C:\work\*.txt"),
        Certainty::Exact,
    ));
    assert!(!report
        .ops
        .iter()
        .any(|op| matches!(op.target, TargetPath::Glob { .. })));

    let report = analyze(Shell::PowerShell, r"Get-Content -LiteralPath '*.txt'");
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(
        &report.ops,
        OpKind::Read,
        &exact(r"C:\work\*.txt"),
        Certainty::Exact,
    ));

    // The aliases answer the same.
    let report = analyze(Shell::PowerShell, r"Remove-Item -LP 'a[0].txt'");
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &exact(r"C:\work\a[0].txt"),
        Certainty::Exact,
    ));

    // A comma list of literal paths: each item is literal.
    let report = analyze(
        Shell::PowerShell,
        r"Remove-Item -LiteralPath 'a*.txt','b?.txt'",
    );
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &exact(r"C:\work\a*.txt"),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &exact(r"C:\work\b?.txt"),
        Certainty::Exact,
    ));

    // `-Path` still expands wildcards.
    let report = analyze(Shell::PowerShell, r"Remove-Item -Path '*.txt'");
    assert!(
        report.ops.iter().any(|op| matches!(
            &op.target,
            TargetPath::Glob { base, pattern, .. }
                if base == &PathBuf::from(r"C:\work") && pattern == "*.txt"
        )),
        "{:#?}",
        report.ops
    );
}

#[test]
fn cmd_quoted_write_redirection_targets_are_unquoted() {
    let report = analyze(Shell::Cmd, r#"echo x > "a.txt""#);
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(
        has_op(
            &report.ops,
            OpKind::Write,
            &exact(r"C:\work\a.txt"),
            Certainty::Exact,
        ),
        "{:#?}",
        report.ops
    );
    assert!(!report
        .ops
        .iter()
        .any(|op| op.raw_arg.contains('"') || op.target == exact(r#"C:\work\"a.txt""#)));

    let report = analyze(Shell::Cmd, r#"echo hello > "my file.txt""#);
    assert!(
        has_op(
            &report.ops,
            OpKind::Write,
            &exact(r"C:\work\my file.txt"),
            Certainty::Exact,
        ),
        "{:#?}",
        report.ops
    );

    let report = analyze(Shell::Cmd, r#"echo x >> "a.txt""#);
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &exact(r"C:\work\a.txt"),
        Certainty::Exact,
    ));

    let report = analyze(Shell::Cmd, r#"echo x 2> "err file.txt""#);
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &exact(r"C:\work\err file.txt"),
        Certainty::Exact,
    ));

    // An unquoted target is unchanged.
    let report = analyze(Shell::Cmd, "echo x > a.txt");
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &exact(r"C:\work\a.txt"),
        Certainty::Exact,
    ));
}

#[test]
fn powershell_reader_value_parameters_are_not_file_operands() {
    for command in [
        "Get-Content -Tail 5 app.log",
        "Get-Content -TotalCount 5 a.txt",
        "Get-Content -First 5 a.txt",
        "Get-Content -ReadCount 0 a.txt",
        r"Get-Content -Delimiter ',' a.txt",
        "Get-Content -Path a.txt -Tail 5 -Wait",
    ] {
        let report = analyze(Shell::PowerShell, command);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        let reads: Vec<_> = report
            .ops
            .iter()
            .filter(|op| op.op == OpKind::Read)
            .collect();
        assert!(
            reads.iter().all(|op| {
                std::path::Path::new(&op.raw_arg)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("log") || ext.eq_ignore_ascii_case("txt")
                    })
            }),
            "{command}: {:#?}",
            report.ops
        );
        assert!(
            !report.ops.iter().any(|op| op.target == exact(r"C:\work\5")
                || op.target == exact(r"C:\work\0")
                || op.target == exact(r"C:\work\,")),
            "{command}: {:#?}",
            report.ops
        );
    }

    // Select-String's `-Context` takes one or two counts (a comma list): none
    // of them is a path.
    for command in [
        "Select-String -Pattern foo -Path a.txt -Context 2,3",
        "Select-String -Pattern foo -Path a.txt -Context 2",
        "Select-String -Pattern foo -Path a.txt -MaxCount 2",
    ] {
        let report = analyze(Shell::PowerShell, command);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(
            report
                .ops
                .iter()
                .all(|op| op.op == OpKind::Read && op.target == exact(r"C:\work\a.txt")),
            "{command}: {:#?}",
            report.ops
        );
        assert_eq!(report.ops.len(), 1, "{command}: {:#?}", report.ops);
    }
}

#[test]
fn cmd_rd_without_s_deletes_and_powershell_mkdir_creates() {
    for command in ["rd dir", "rmdir dir", "rd /q dir"] {
        let report = analyze(Shell::Cmd, command);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(
            has_op(
                &report.ops,
                OpKind::Delete,
                &exact(r"C:\work\dir"),
                Certainty::Exact,
            ),
            "{command}: {:#?}",
            report.ops
        );
    }

    // `/s` still records the tree.
    let report = analyze(Shell::Cmd, "rd /s /q dir");
    assert!(report.ops.iter().any(|op| op.op == OpKind::Delete
        && matches!(&op.target, TargetPath::Tree { root, .. } if root == &PathBuf::from(r"C:\work\dir"))));

    for command in [
        "mkdir build",
        "md build",
        "mkdir -Path build",
        "mkdir -Force build",
    ] {
        let report = analyze(Shell::PowerShell, command);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(
            has_op(
                &report.ops,
                OpKind::CreateDir,
                &exact(r"C:\work\build"),
                Certainty::Exact,
            ),
            "{command}: {:#?}",
            report.ops
        );
    }

    // `New-Item` still creates a file unless the item type is a directory.
    let report = analyze(Shell::PowerShell, "mkdir a b");
    assert!(has_op(
        &report.ops,
        OpKind::CreateDir,
        &exact(r"C:\work\a"),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::CreateDir,
        &exact(r"C:\work\b"),
        Certainty::Exact,
    ));
}

#[test]
fn rename_item_positional_new_name_is_not_a_move_source() {
    let report = analyze(
        Shell::PowerShell,
        r"Rename-Item C:\work\sub\a.txt newname.txt",
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(
        has_op(
            &report.ops,
            OpKind::MoveSource,
            &exact(r"C:\work\sub\a.txt"),
            Certainty::Exact,
        ),
        "{:#?}",
        report.ops
    );
    assert!(
        has_op(
            &report.ops,
            OpKind::Write,
            &exact(r"C:\work\sub\newname.txt"),
            Certainty::Exact,
        ),
        "{:#?}",
        report.ops
    );
    assert!(
        !report
            .ops
            .iter()
            .any(|op| op.op == OpKind::MoveSource && op.target == exact(r"C:\work\newname.txt")),
        "the positional new name is not a source: {:#?}",
        report.ops
    );

    let report = analyze(Shell::PowerShell, "Rename-Item a.txt b.txt");
    assert!(has_op(
        &report.ops,
        OpKind::MoveSource,
        &exact(r"C:\work\a.txt"),
        Certainty::Exact,
    ));
    assert!(!report
        .ops
        .iter()
        .any(|op| op.op == OpKind::MoveSource && op.target == exact(r"C:\work\b.txt")));

    // The named form still yields source + destination.
    let report = analyze(
        Shell::PowerShell,
        r"Rename-Item -Path C:\work\sub\a.txt -NewName b.txt",
    );
    assert!(has_op(
        &report.ops,
        OpKind::MoveSource,
        &exact(r"C:\work\sub\a.txt"),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &exact(r"C:\work\sub\b.txt"),
        Certainty::Exact,
    ));
}
