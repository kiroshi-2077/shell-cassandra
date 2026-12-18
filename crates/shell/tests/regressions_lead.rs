//! Regression tests for wrapper coverage findings from the 2026-12-18 audit.
//!
//! `env -C`, `sudo -D` and `xargs -a` are understood by the launcher code and
//! their paths are resolved correctly. They must not unexpectedly downgrade
//! coverage to `Opaque` merely because the wrapper option is not in the
//! effect-side option table.

use shell_cassandra_shell::{analyze_ops, Coverage, OpKind, Paths, Shell, TargetPath};

fn paths() -> Paths {
    Paths::new("/work", "/home/local", ["/work"])
}

fn has(path: &str, op: OpKind, target: &str) -> bool {
    analyze_ops(path, Shell::Posix, &paths())
        .ops
        .iter()
        .any(|found| found.op == op && found.target == TargetPath::Exact(target.into()))
}

#[test]
fn env_chdir_is_understood_and_keeps_complete_coverage() {
    for command in [
        "env -C sub rm x",
        "env -Csub rm x",
        "env --chdir sub rm x",
        "env --chdir=sub rm x",
        "env -i -C sub rm x",
        "env -S '-C sub rm x'",
    ] {
        let report = analyze_ops(command, Shell::Posix, &paths());
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(
            has(command, OpKind::Delete, "/work/sub/x"),
            "{command}: {:?}",
            report.ops
        );
    }
}

#[test]
fn sudo_chdir_is_understood_and_keeps_complete_coverage() {
    for command in [
        "sudo -D sub rm x",
        "sudo -Dsub rm x",
        "sudo --chdir sub rm x",
        "sudo --chdir=sub rm x",
        "sudo -u root -D sub rm x",
    ] {
        let report = analyze_ops(command, Shell::Posix, &paths());
        assert_eq!(report.coverage, Coverage::Complete, "{command}");
        assert!(
            has(command, OpKind::Delete, "/work/sub/x"),
            "{command}: {:?}",
            report.ops
        );
    }
}

#[test]
fn xargs_arg_file_is_not_opaque() {
    for command in [
        "xargs -a list rm",
        "xargs --arg-file list rm",
        "xargs --arg-file=list rm",
    ] {
        let report = analyze_ops(command, Shell::Posix, &paths());
        assert_ne!(report.coverage, Coverage::Opaque, "{command}");
        assert!(
            report
                .ops
                .iter()
                .any(|op| op.op == OpKind::Read
                    && op.target == TargetPath::Exact("/work/list".into())),
            "{command}: {:?}",
            report.ops
        );
    }
}
