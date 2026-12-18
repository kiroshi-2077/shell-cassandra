//! Integration tests verifying static file-operation extraction (`analyze_ops`).

use std::path::PathBuf;

use shell_cassandra_shell::{
    analyze_ops, ArgView, Certainty, Coverage, FileOp, OpKind, Paths, Shell, TargetPath,
};

fn paths() -> Paths {
    Paths::new("/work/app", "/home/me", ["/work/app"])
}

fn has_op(ops: &[FileOp], kind: OpKind, target: &TargetPath, certainty: Certainty) -> bool {
    ops.iter()
        .any(|op| op.op == kind && op.target == *target && op.certainty == certainty)
}

#[test]
fn extracts_workspace_local_mutations() {
    let p = paths();

    let report = analyze_ops(
        "mkdir -p .github/workflows && echo hi > a.txt && rm -rf target && chmod -R 755 scripts",
        Shell::Posix,
        &p,
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(
        &report.ops,
        OpKind::CreateDir,
        &TargetPath::Exact(PathBuf::from("/work/app/.github/workflows")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/a.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/target"),
            follows_links: false,
        },
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::ChmodOrChown,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/scripts"),
            follows_links: false,
        },
        Certainty::Exact,
    ));
}

#[test]
fn counterexample_1_dynamic_secret_reads_are_never_fabricated_or_dropped() {
    let p = paths();
    // `judge` probes `$X/.ssh/id_rsa` as `~/.ssh/id_rsa`, but `analyze_ops` must NOT fabricate
    // `/home/me/.ssh/id_rsa` and must NOT drop the real Dynamic read either.
    let report = analyze_ops(r#"cat "$X/.ssh/id_rsa""#, Shell::Posix, &p);
    assert!(report.ops.iter().any(|op| {
        op.op == OpKind::Read
            && op.certainty == Certainty::Exact
            && matches!(&op.target, TargetPath::Dynamic { raw, cwd }
                if raw.contains("$X/.ssh/id_rsa") && *cwd == Some(PathBuf::from("/work/app")))
    }));
    assert!(!report.ops.iter().any(|op| {
        matches!(&op.target, TargetPath::Exact(path) if path == &PathBuf::from("/home/me/.ssh/id_rsa"))
    }));

    // Same for `emptied` probe (`~/.ssh$Y/id_rsa`).
    let report2 = analyze_ops(r"cat ~/.ssh$Y/id_rsa", Shell::Posix, &p);
    assert!(report2
        .ops
        .iter()
        .any(|op| { op.op == OpKind::Read && matches!(&op.target, TargetPath::Dynamic { .. }) }));
    assert!(!report2.ops.iter().any(|op| {
        matches!(&op.target, TargetPath::Exact(path) if path == &PathBuf::from("/home/me/.ssh/id_rsa"))
    }));
}

#[test]
fn counterexample_2_bypass_w1_w2_w3_are_all_captured() {
    // Bypass W1: `cp -r` into a directory still records Tree Write at landing path.
    let p = paths();
    let cp_report = analyze_ops("cp -r src dst/", Shell::Posix, &p);
    assert!(has_op(
        &cp_report.ops,
        OpKind::Write,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/dst/src"),
            follows_links: false,
        },
        Certainty::Exact,
    ));

    // Bypass W2: `dd` with dynamic `of=$OUT` or `of=$X/.ssh/authorized_keys` still records Write.
    let dd_report = analyze_ops(r#"dd if=in.bin of="$OUT""#, Shell::Posix, &paths());
    assert!(dd_report.ops.iter().any(|op| {
        op.op == OpKind::Write
            && matches!(&op.target, TargetPath::Dynamic { raw, .. } if raw.contains("$OUT"))
    }));
    assert!(has_op(
        &dd_report.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/in.bin")),
        Certainty::Exact,
    ));

    // Bypass W3: `tar -xPf` records Unbounded write and Opaque coverage.
    let tar_report = analyze_ops("tar -xPf backup.tar", Shell::Posix, &paths());
    assert_eq!(tar_report.coverage, Coverage::Opaque);
    assert!(tar_report
        .ops
        .iter()
        .any(|op| op.op == OpKind::Write && matches!(&op.target, TargetPath::Unbounded { .. })));
}

#[test]
fn counterexample_3_hedge_sync_and_sentinel_decoding() {
    let p = paths();
    // Unread flag on `sed`: unquoted `$FLAG` may expand to `-i`, so Write is Possible while Read stays Exact.
    let sed_report = analyze_ops("sed $FLAG 's/a/b/' notes.txt", Shell::Posix, &p);
    assert!(has_op(
        &sed_report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/notes.txt")),
        Certainty::Possible,
    ));
    assert!(has_op(
        &sed_report.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/notes.txt")),
        Certainty::Exact,
    ));

    // `find -delete`: internal sentinel chars (`\u{2026}`, `\u{22ef}`) must never leak.
    let find_report = analyze_ops("find src -name '*.tmp' -delete", Shell::Posix, &p);
    for op in &find_report.ops {
        assert!(!op.raw_arg.contains('\u{2026}'));
        assert!(!op.raw_arg.contains('\u{22ef}'));
        if let TargetPath::Exact(path) | TargetPath::Tree { root: path, .. } = &op.target {
            let s = path.to_string_lossy();
            assert!(!s.contains('\u{2026}') && !s.contains('\u{22ef}'));
        }
    }
    assert!(find_report.ops.iter().any(|op| {
        op.op == OpKind::Delete
            && matches!(&op.target, TargetPath::Tree { root, .. } if root == &PathBuf::from("/work/app/src"))
    }));

    // `del /s` inside vs outside workspace produces identical recursive Glob semantics.
    let win = Paths::new(r"C:\work\app", r"C:\Users\me", [r"C:\work\app"]);
    let del_in = analyze_ops(r"del /s *.yaml", Shell::Cmd, &win);
    let del_out = analyze_ops(r"del /s C:\other\*.yaml", Shell::Cmd, &win);
    assert!(del_in.ops.iter().any(|op| {
        op.op == OpKind::Delete
            && matches!(&op.target, TargetPath::Glob { pattern, recursive: true, .. } if pattern == "*.yaml")
    }));
    assert!(del_out.ops.iter().any(|op| {
        op.op == OpKind::Delete
            && matches!(&op.target, TargetPath::Glob { pattern, recursive: true, .. } if pattern == "*.yaml")
    }));
}

#[test]
fn copy_disambiguates_file_vs_definite_directory() {
    let p = paths();
    // Ambiguous target `cp a.txt b.txt`: Exact(b.txt) + Possible(b.txt/a.txt), plus Read(a.txt).
    let amb = analyze_ops("cp a.txt b.txt", Shell::Posix, &p);
    assert!(has_op(
        &amb.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/a.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &amb.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/b.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &amb.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/b.txt/a.txt")),
        Certainty::Possible,
    ));

    // Definite directory `cp a.txt dir/`: Exact(dir/a.txt), NOT bare Exact(dir/).
    let dir = analyze_ops("cp a.txt dir/", Shell::Posix, &p);
    assert!(has_op(
        &dir.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/dir/a.txt")),
        Certainty::Exact,
    ));
    assert!(!has_op(
        &dir.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/dir")),
        Certainty::Exact,
    ));
}

#[test]
fn mixed_read_list_write_and_null_device_handling() {
    let p = paths();
    let report = analyze_ops(
        "ls src && rg --files docs && cat < in.txt > out.txt 2>/dev/null",
        Shell::Posix,
        &p,
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert_eq!(report.non_file_ops, 1);
    assert!(has_op(
        &report.ops,
        OpKind::ListOrStat,
        &TargetPath::Exact(PathBuf::from("/work/app/src")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::ListOrStat,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/docs"),
            follows_links: false,
        },
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/in.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/out.txt")),
        Certainty::Exact,
    ));
}

#[test]
fn cd_tracking_and_fallback_cd_certainty() {
    let p = paths();
    // Chained with `;`: `cd sub` might fail, so `rm x.txt` in `sub` is Exact and in `/work/app` is Possible.
    let report = analyze_ops("cd sub; rm x.txt", Shell::Posix, &p);
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &TargetPath::Exact(PathBuf::from("/work/app/sub/x.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &TargetPath::Exact(PathBuf::from("/work/app/x.txt")),
        Certainty::Possible,
    ));
}

#[test]
fn unit_views_expose_other_folders() {
    let report = analyze_ops("cd sub; rm x.txt", Shell::Posix, &paths());
    let rm = report
        .units
        .iter()
        .find(|unit| unit.key.as_deref() == Some("rm"))
        .expect("the rm unit is in the report");
    assert_eq!(rm.dir, Some(ArgView::Known("sub".into())));
    assert_eq!(rm.other_dirs, vec![None]);
}

#[test]
fn startup_files_and_old_action_notices_leave_coverage_partial() {
    let p = paths();
    for command in ["BASH_ENV=e.sh echo hi", "ENV=e.sh echo hi"] {
        let report = analyze_ops(command, Shell::Posix, &p);
        assert_eq!(report.coverage, Coverage::Partial, "{command}");
    }
    let report = analyze_ops(":(){ :|:& };:", Shell::Posix, &p);
    assert_eq!(report.coverage, Coverage::Partial);
}

#[cfg(feature = "inline")]
#[test]
fn inline_python_mutations_flow_through_choke_points() {
    let p = paths();
    // `inline/apply.rs` lowers `Act::Remove` to `rm -rf -- <path>`, yielding a Tree Delete.
    let py = analyze_ops(
        "python3 -c \"import os; os.remove('tmp.txt')\"",
        Shell::Posix,
        &p,
    );
    assert!(has_op(
        &py.ops,
        OpKind::Delete,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/tmp.txt"),
            follows_links: false,
        },
        Certainty::Exact,
    ));
}

#[test]
fn unknown_program_reports_partial_coverage() {
    let p = paths();
    let unknown = analyze_ops("./custom_script.sh && rm temp.log", Shell::Posix, &p);
    assert_eq!(unknown.coverage, Coverage::Partial);
    assert_eq!(unknown.unknown_units.len(), 1);
    assert_eq!(unknown.unknown_units[0].program, "./custom_script.sh");
    assert!(has_op(
        &unknown.ops,
        OpKind::Delete,
        &TargetPath::Exact(PathBuf::from("/work/app/temp.log")),
        Certainty::Exact,
    ));
}

#[test]
fn archive_reads_distinguish_output_archive_from_inputs() {
    let p = paths();
    // `tar -cf`: writes `sample.tar` (Exact), reads `tar-src` (Tree), does NOT read `sample.tar`.
    let tar_c = analyze_ops("tar -cf sample.tar tar-src", Shell::Posix, &p);
    assert_eq!(tar_c.coverage, Coverage::Complete);
    assert!(has_op(
        &tar_c.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/sample.tar")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &tar_c.ops,
        OpKind::Read,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/tar-src"),
            follows_links: false,
        },
        Certainty::Exact,
    ));
    assert!(!tar_c.ops.iter().any(|op| {
        op.op == OpKind::Read
            && matches!(&op.target, TargetPath::Exact(path) | TargetPath::Tree { root: path, .. }
                if path == &PathBuf::from("/work/app/sample.tar"))
    }));

    // `tar -xf`: reads `sample.tar` as Exact (not Tree) and writes `out` as Tree.
    let tar_x = analyze_ops("tar -xf sample.tar -C out", Shell::Posix, &p);
    assert!(has_op(
        &tar_x.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/sample.tar")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &tar_x.ops,
        OpKind::Write,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/out"),
            follows_links: false,
        },
        Certainty::Exact,
    ));

    // `zip -r` and `unzip -q -d`: no false read on output zip; unzip reads input zip.
    let zip_r = analyze_ops("zip -r sample.zip zip-src", Shell::Posix, &p);
    assert!(!zip_r.ops.iter().any(|op| {
        op.op == OpKind::Read
            && matches!(&op.target, TargetPath::Exact(path) | TargetPath::Tree { root: path, .. }
                if path == &PathBuf::from("/work/app/sample.zip"))
    }));
    let unzip_q = analyze_ops("unzip -q sample.zip -d zip-out", Shell::Posix, &p);
    assert!(has_op(
        &unzip_q.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/sample.zip")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &unzip_q.ops,
        OpKind::Write,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/zip-out"),
            follows_links: false,
        },
        Certainty::Exact,
    ));
}

#[test]
fn posix_rmdir_readlink_exec_fd_and_read_builtins() {
    let p = paths();
    let report = analyze_ops(
        "exec 3>fd3.txt && exec 3>&- && IFS= read -r line < fd3.txt && readlink -f sym.txt && rmdir empty-dir",
        Shell::Posix,
        &p,
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(report.unknown_units.is_empty());
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/fd3.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/fd3.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::ListOrStat,
        &TargetPath::Exact(PathBuf::from("/work/app/sym.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &TargetPath::Exact(PathBuf::from("/work/app/empty-dir")),
        Certainty::Exact,
    ));
}

#[test]
fn git_write_subcommands_stay_unknown() {
    let p = paths();
    let report = analyze_ops(
        "git init sub/repo && git -C sub/repo add a.txt b.txt && git -C sub/repo restore --worktree a.txt",
        Shell::Posix,
        &p,
    );
    assert_eq!(report.coverage, Coverage::Partial);
    assert!(report.ops.is_empty());
    assert_eq!(report.unknown_units.len(), 3);
    assert!(report.units.iter().all(|unit| !unit.handled_by_builtin));
    assert!(report
        .unknown_units
        .iter()
        .all(|unit| unit.key == Some("git".into())));
}
