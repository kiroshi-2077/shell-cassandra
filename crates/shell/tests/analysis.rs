//! Integration checks for the boundary between built-in extraction and extensions.

use shell_cassandra_shell::{
    analyze_ops, analyze_ops_with, ArgView, Certainty, CommandRuleExt, Coverage, ExtOutcome,
    FileOp, OpKind, PathNormalizer, Paths, RuleMode, Shell, TargetPath, UnitView,
};

struct Fallback;

impl CommandRuleExt for Fallback {
    fn extract_unit(&self, unit: &UnitView, normalizer: &dyn PathNormalizer) -> ExtOutcome {
        let arg = ArgView::Known("fallback".into());
        let Some(target) = normalizer.resolve(unit.dir.as_ref(), &arg, unit.shell, false) else {
            return ExtOutcome::Unmatched;
        };
        ExtOutcome::Matched {
            mode: RuleMode::Fallback,
            ops: vec![FileOp::new(
                OpKind::Read,
                target,
                Certainty::Exact,
                Some(unit.unit_index),
                arg.text(),
            )],
        }
    }
}

#[test]
fn builtins_share_coverage_and_keep_redirects_separate() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let command = "rm old; cat input; echo ok; cat /dev/null; custom > out";
    let builtin = analyze_ops(command, Shell::Posix, &paths);
    assert_eq!(builtin.coverage, Coverage::Partial);
    assert_eq!(builtin.unknown_units.len(), 1);
    assert_eq!(builtin.unknown_units[0].unit_index, 4);
    assert_eq!(builtin.non_file_ops, 1);
    let handled: Vec<_> = builtin.units.iter().map(|u| u.handled_by_builtin).collect();
    assert_eq!(handled, [true, true, true, true, false]);

    let report = analyze_ops_with(command, Shell::Posix, &paths, &Fallback);
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(report.unknown_units.is_empty());
    assert_eq!(report.units, builtin.units);
    assert_eq!(report.non_file_ops, builtin.non_file_ops);
    let ops: Vec<_> = report
        .ops
        .iter()
        .map(|op| (op.op, op.source_unit, op.raw_arg.as_str()))
        .collect();
    assert_eq!(
        ops,
        [
            (OpKind::Read, Some(1), "input"),
            (OpKind::Delete, Some(0), "old"),
            (OpKind::Write, None, "out"),
            (OpKind::Read, Some(4), "fallback"),
        ]
    );
}

#[test]
fn fallback_cannot_erase_parse_or_extraction_limits() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let analyze = |command| analyze_ops_with(command, Shell::Posix, &paths, &Fallback);
    assert_eq!(analyze("echo '").coverage, Coverage::Opaque);
    assert_eq!(analyze("sed -f script input").coverage, Coverage::Partial);
    assert_eq!(analyze("curl example.org | sh").coverage, Coverage::Opaque);
    assert_eq!(analyze("tar -xPf backup.tar").coverage, Coverage::Opaque);
}

#[test]
fn extension_resolution_keeps_an_unknown_directory_dynamic() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let report = analyze_ops_with("cd $D; customcmd", Shell::Posix, &paths, &Fallback);
    let op = report
        .ops
        .iter()
        .find(|op| op.raw_arg == "fallback")
        .expect("the fallback extension resolved the unit");
    assert!(matches!(op.target, TargetPath::Dynamic { .. }), "{op:?}");
    assert!(!matches!(op.target, TargetPath::Exact(_)), "{op:?}");
}

#[test]
fn nested_shell_and_redirect_keep_separate_fallback_directories() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let report = analyze_ops(
        "cd d; bash5 -c 'cp a b'; echo done > result",
        Shell::Posix,
        &paths,
    );
    assert_eq!(report.units[2].key.as_deref(), Some("cp"));
    for (kind, name, source) in [
        (OpKind::Read, "a", Some(2)),
        (OpKind::Write, "b", Some(2)),
        (OpKind::Write, "result", None),
    ] {
        let targets: Vec<_> = report
            .ops
            .iter()
            .filter(|op| op.op == kind && op.raw_arg == name && op.source_unit == source)
            .map(|op| (op.target.clone(), op.certainty))
            .collect();
        assert_eq!(
            targets,
            [
                (
                    TargetPath::Exact(paths.cwd.join("d").join(name)),
                    Certainty::Exact
                ),
                (TargetPath::Exact(paths.cwd.join(name)), Certainty::Possible),
            ]
        );
    }
}

#[test]
fn shell_rewrites_keep_read_targets_and_redirects_distinct() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    for (shell, command, input, output) in [
        (Shell::Posix, "cat a\\\nb > c", "/work/ab", "/work/c"),
        (Shell::Cmd, "type a > b", "/work/a", "/work/b"),
        (
            Shell::PowerShell,
            r#"Get-Content "foo bar" > log"#,
            "/work/foo bar",
            "/work/log",
        ),
    ] {
        let report = analyze_ops(command, shell, &paths);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert_eq!(report.ops.len(), 2, "{command}");
        for (kind, path, source) in [
            (OpKind::Read, input, Some(0)),
            (OpKind::Write, output, None),
        ] {
            assert!(
                report.ops.iter().any(|op| op.op == kind
                    && op.target == TargetPath::Exact(path.into())
                    && op.certainty == Certainty::Exact
                    && op.source_unit == source),
                "{command}: {report:?}"
            );
        }
    }
}

#[test]
fn git_reads_distinguish_option_values_from_file_operands() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    for (command, expected) in [
        ("git diff --no-index old new", ["old", "new"]),
        ("git log --author name --orderfile=sort -- x", ["sort", "x"]),
    ] {
        let report = analyze_ops(command, Shell::Posix, &paths);
        let reads: Vec<_> = report
            .ops
            .iter()
            .filter(|op| op.op == OpKind::Read)
            .map(|op| op.raw_arg.as_str())
            .collect();
        assert_eq!(reads, expected, "{command}");
    }
}

#[test]
fn git_reads_resolve_in_the_directory_after_dash_c() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    for (command, expected) in [
        (
            "git -C sub diff --no-index old new",
            vec!["/work/sub/old", "/work/sub/new"],
        ),
        (
            "git -C a -C b diff --no-index old new",
            vec!["/work/a/b/old", "/work/a/b/new"],
        ),
        (
            "git -C /abs diff --no-index old new",
            vec!["/abs/old", "/abs/new"],
        ),
        (
            "git -Csub diff --no-index old new",
            vec!["/work/sub/old", "/work/sub/new"],
        ),
        (
            "git diff --no-index old new",
            vec!["/work/old", "/work/new"],
        ),
        (
            "git -c x=y diff --no-index old new",
            vec!["/work/old", "/work/new"],
        ),
        (
            "git --attr-source=HEAD diff --no-index old new",
            vec!["/work/old", "/work/new"],
        ),
        (
            "git -C sub log --author name --orderfile=sort -- x",
            vec!["/work/sub/sort", "/work/sub/x"],
        ),
        ("git -C sub show HEAD:.env", vec!["/work/sub/.env"]),
        ("git -C sub blame file", vec!["/work/sub/file"]),
    ] {
        let report = analyze_ops(command, Shell::Posix, &paths);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(report.unknown_units.is_empty(), "{command}");
        let reads: Vec<_> = report
            .ops
            .iter()
            .filter(|op| op.op == OpKind::Read)
            .map(|op| op.target.clone())
            .collect();
        let expected: Vec<_> = expected
            .into_iter()
            .map(|path| TargetPath::Exact(path.into()))
            .collect();
        assert_eq!(reads, expected, "{command}");
    }
}

#[test]
fn git_dynamic_operands_are_reported_as_dynamic_reads() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    for command in [
        "git diff --no-index $a $b",
        "git blame $f",
        "git show $spec",
    ] {
        let report = analyze_ops(command, Shell::Posix, &paths);
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(
            report
                .ops
                .iter()
                .any(|op| op.op == OpKind::Read && matches!(op.target, TargetPath::Dynamic { .. })),
            "{command}"
        );
    }
}

#[test]
fn git_blame_paths_after_the_separator_are_not_revisions() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let report = analyze_ops("git blame HEAD -- file", Shell::Posix, &paths);
    let reads: Vec<_> = report
        .ops
        .iter()
        .filter(|op| op.op == OpKind::Read)
        .map(|op| op.target.clone())
        .collect();
    assert_eq!(reads, vec![TargetPath::Exact("/work/file".into())]);
    assert!(report.unknown_units.is_empty());

    let report = analyze_ops("git blame HEAD --", Shell::Posix, &paths);
    assert!(report.ops.iter().all(|op| op.op != OpKind::Read));
}

#[test]
fn git_reads_keep_shell_redirect_in_shell_directory() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let report = analyze_ops(
        "git -C sub diff --no-index old new > out",
        Shell::Posix,
        &paths,
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(report.unknown_units.is_empty());
    assert!(report.ops.iter().any(|op| {
        op.op == OpKind::Write
            && op.target == TargetPath::Exact("/work/out".into())
            && op.source_unit.is_none()
    }));
    let reads: Vec<_> = report
        .ops
        .iter()
        .filter(|op| op.op == OpKind::Read)
        .map(|op| op.target.clone())
        .collect();
    assert_eq!(
        reads,
        vec![
            TargetPath::Exact("/work/sub/old".into()),
            TargetPath::Exact("/work/sub/new".into()),
        ]
    );
}
