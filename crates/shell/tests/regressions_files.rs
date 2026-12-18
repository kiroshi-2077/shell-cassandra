//! Regression tests for POSIX file-command semantics (audit 2026-12-18).
//!
//! Each case is a minimal command from `/tmp/shellscope-audit/posix-files.md`
//! whose report was wrong before the bounded fixes.

use std::path::PathBuf;

use shell_cassandra_shell::{
    analyze_ops, Certainty, Coverage, FileOp, OpKind, OpsReport, Paths, Shell, TargetPath,
};

fn paths() -> Paths {
    Paths::new("/work/app", "/home/me", ["/work/app"])
}

fn analyze(command: &str) -> OpsReport {
    analyze_ops(command, Shell::Posix, &paths())
}

fn exact(path: &str) -> TargetPath {
    TargetPath::Exact(PathBuf::from(path))
}

fn tree(path: &str) -> TargetPath {
    TargetPath::Tree {
        root: PathBuf::from(path),
        follows_links: false,
    }
}

fn has_op(ops: &[FileOp], kind: OpKind, target: &TargetPath) -> bool {
    ops.iter()
        .any(|op| op.op == kind && op.target == *target && op.certainty == Certainty::Exact)
}

fn has_tree_delete(ops: &[FileOp], root: &str) -> bool {
    ops.iter().any(|op| {
        op.op == OpKind::Delete
            && matches!(&op.target, TargetPath::Tree { root: target, .. } if target == &PathBuf::from(root))
    })
}

fn has_read_named(ops: &[FileOp], name: &str) -> bool {
    ops.iter()
        .any(|op| op.op == OpKind::Read && op.raw_arg == name)
}

#[test]
fn install_directory_creates_directories() {
    for command in [
        "install -d dir",
        "install -d -m 755 dir",
        "install --directory dir",
    ] {
        let report = analyze(command);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(
            has_op(&report.ops, OpKind::CreateDir, &exact("/work/app/dir")),
            "{command}: expected CreateDir dir, got {:?}",
            report.ops
        );
        assert!(
            report.ops.iter().all(|op| op.op == OpKind::CreateDir),
            "{command}: install -d copies nothing, got {:?}",
            report.ops
        );
    }

    let multiple = analyze("install -d one two");
    assert!(has_op(
        &multiple.ops,
        OpKind::CreateDir,
        &exact("/work/app/one")
    ));
    assert!(has_op(
        &multiple.ops,
        OpKind::CreateDir,
        &exact("/work/app/two")
    ));
}

#[test]
fn sort_output_option_is_not_an_input() {
    // `sort -o out in` reads only `in`; `out` need not exist.
    let report = analyze("sort -o out in");
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_read_named(&report.ops, "in"), "{:?}", report.ops);
    assert!(
        !has_read_named(&report.ops, "out"),
        "sort -o out must not read out: {:?}",
        report.ops
    );
    assert!(has_op(&report.ops, OpKind::Write, &exact("/work/app/out")));

    // Attached short value: `-oout` still has `in` as an operand.
    let attached = analyze("sort -oout in");
    assert!(has_read_named(&attached.ops, "in"), "{:?}", attached.ops);
    assert!(!has_read_named(&attached.ops, "out"), "{:?}", attached.ops);
    assert!(has_op(
        &attached.ops,
        OpKind::Write,
        &exact("/work/app/out")
    ));

    // No input operand (stdin): only the write.
    let stdin = analyze("sort -o out");
    assert!(!has_read_named(&stdin.ops, "out"), "{:?}", stdin.ops);
    assert!(has_op(&stdin.ops, OpKind::Write, &exact("/work/app/out")));

    // The long forms were already right and stay so.
    for command in ["sort --output=out in", "sort --out=out in"] {
        let report = analyze(command);
        assert!(has_read_named(&report.ops, "in"), "{command}");
        assert!(!has_read_named(&report.ops, "out"), "{command}");
        assert!(has_op(&report.ops, OpKind::Write, &exact("/work/app/out")));
    }
}

#[test]
fn touch_mtime_flag_and_bundled_values() {
    // `-m` is `touch`'s "modify time only", not `mkdir -m MODE`.
    let report = analyze("touch -m f");
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(
        report.unknown_units.is_empty(),
        "{:?}",
        report.unknown_units
    );
    assert!(has_op(&report.ops, OpKind::Write, &exact("/work/app/f")));

    let report = analyze("touch -a -m f");
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(&report.ops, OpKind::Write, &exact("/work/app/f")));

    // `-m -d DATE` and `-md DATE`: `-m` is a flag, so `-d` takes DATE as its
    // value. (`-dm DATE` is `-d m` for a real touch: `-d` takes the rest of
    // the bundle as its value, so it is deliberately not tested here.)
    for command in ["touch -m -d '2020-01-01' f", "touch -md '2020-01-01' f"] {
        let report = analyze(command);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(has_op(&report.ops, OpKind::Write, &exact("/work/app/f")));
        assert!(
            !report
                .ops
                .iter()
                .any(|op| op.target == exact("/work/app/2020-01-01")),
            "{command}: the date is not a file: {:?}",
            report.ops
        );
    }

    // A short bundle ends in the value-taking letter.
    let report = analyze("mkdir -pm 700 d");
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(
        &report.ops,
        OpKind::CreateDir,
        &exact("/work/app/d")
    ));
    assert!(!report
        .ops
        .iter()
        .any(|op| op.target == exact("/work/app/700")));

    let report = analyze("truncate -cs 0 f");
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(&report.ops, OpKind::Write, &exact("/work/app/f")));
    assert!(!report
        .ops
        .iter()
        .any(|op| op.target == exact("/work/app/0")));
}

#[test]
fn quoted_brace_lists_are_not_expanded() {
    // Single-quoted braces are literal: grep reads only f, never a1/a2.
    let grep = analyze("grep -E 'a{1,2}' f");
    assert!(has_read_named(&grep.ops, "f"), "{:?}", grep.ops);
    assert!(
        !grep
            .ops
            .iter()
            .any(|op| op.target == exact("/work/app/a1") || op.target == exact("/work/app/a2")),
        "quoted grep pattern was brace-expanded: {:?}",
        grep.ops
    );

    // An awk program is one operand; its commas are not a brace list.
    let awk = analyze("awk '{print $1, $2}' f");
    assert!(has_read_named(&awk.ops, "f"), "{:?}", awk.ops);
    assert!(
        awk.ops.iter().all(|op| !op.raw_arg.contains("$2")),
        "awk program was brace-expanded: {:?}",
        awk.ops
    );

    // A sed script keeps its braces; only f is read and written.
    let sed = analyze("sed -i 's/{a,b}/x/' f");
    assert!(has_read_named(&sed.ops, "f"), "{:?}", sed.ops);
    assert!(has_op(&sed.ops, OpKind::Write, &exact("/work/app/f")));
    assert!(
        !sed.ops.iter().any(|op| op.raw_arg.contains("{a,b}")),
        "sed script was brace-expanded: {:?}",
        sed.ops
    );

    // A quoted source name is the literal file, not two words.
    let cp = analyze("cp 'a{1,2}' b");
    assert!(has_op(&cp.ops, OpKind::Write, &exact("/work/app/b")));
    assert!(
        !cp.ops
            .iter()
            .any(|op| op.target == exact("/work/app/a1") || op.target == exact("/work/app/a2")),
        "quoted cp source was brace-expanded: {:?}",
        cp.ops
    );

    // Unquoted braces still make the words the shell makes.
    let unquoted = analyze("cp a{1,2} b");
    assert!(has_op(&unquoted.ops, OpKind::Read, &exact("/work/app/a1")));
    assert!(has_op(&unquoted.ops, OpKind::Read, &exact("/work/app/a2")));
    assert!(has_op(
        &unquoted.ops,
        OpKind::Write,
        &exact("/work/app/b/a1")
    ));
}

#[test]
fn rsync_source_trailing_slash_copies_contents() {
    // `src/` copies what the folder holds into dest, not dest/src.
    let report = analyze("rsync -a src/ dest/");
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(&report.ops, OpKind::Read, &tree("/work/app/src")));
    assert!(
        has_op(&report.ops, OpKind::Write, &tree("/work/app/dest")),
        "expected the destination folder itself: {:?}",
        report.ops
    );
    assert!(
        !report
            .ops
            .iter()
            .any(|op| op.target == tree("/work/app/dest/src")),
        "trailing source slash must not add a src folder: {:?}",
        report.ops
    );

    let nested = analyze("rsync -a src/ dest/sub/");
    assert!(has_op(
        &nested.ops,
        OpKind::Write,
        &tree("/work/app/dest/sub")
    ));
    assert!(!nested
        .ops
        .iter()
        .any(|op| op.target == tree("/work/app/dest/sub/src")));

    // Without the source slash the folder itself is copied: dest/src.
    let plain = analyze("rsync -a src dest/");
    assert!(has_op(
        &plain.ops,
        OpKind::Write,
        &tree("/work/app/dest/src")
    ));
}

#[test]
fn rsync_dry_run_does_not_write_or_delete() {
    for command in [
        "rsync -avn --delete src/ dest/",
        "rsync -av --dry-run --delete src/ dest/",
        "rsync -avn --remove-source-files src/ dest/",
    ] {
        let report = analyze(command);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(
            report.unknown_units.is_empty(),
            "{command}: {:?}",
            report.unknown_units
        );
        assert!(
            report
                .ops
                .iter()
                .all(|op| op.op == OpKind::Read || op.op == OpKind::ListOrStat),
            "{command}: a dry run writes and deletes nothing: {:?}",
            report.ops
        );
        assert!(
            report.ops.iter().any(|op| op.op == OpKind::Read),
            "{command}: the source is still read: {:?}",
            report.ops
        );
    }
}

#[test]
fn rsync_del_alias_deletes() {
    // `--del` is rsync's alias for `--delete`.
    let report = analyze("rsync -a --del src/ dest/");
    assert!(
        has_tree_delete(&report.ops, "/work/app/dest"),
        "expected a delete of the destination: {:?}",
        report.ops
    );
    assert!(has_op(&report.ops, OpKind::Write, &tree("/work/app/dest")));
}
