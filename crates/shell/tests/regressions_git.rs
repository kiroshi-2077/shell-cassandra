//! Regression tests for read-only Git pathspec extraction.
//!
//! `git status` and `git ls-files` take pathspecs, not revisions, so their bare
//! operands are files. `log`, `diff` and `show` keep their bare operands
//! ambiguous and unchanged. `ls-files --exclude-per-directory=FILE` reads FILE.

use shell_cassandra_shell::{analyze_ops, Coverage, OpKind, Paths, Shell, TargetPath};

fn paths() -> Paths {
    Paths::new("/work", "/home/me", ["/work"])
}

fn reads(command: &str) -> Vec<TargetPath> {
    let report = analyze_ops(command, Shell::Posix, &paths());
    assert_eq!(report.coverage, Coverage::Complete, "{command}: {report:?}");
    assert!(report.unknown_units.is_empty(), "{command}: {report:?}");
    report
        .ops
        .iter()
        .filter(|op| op.op == OpKind::Read)
        .map(|op| op.target.clone())
        .collect()
}

#[test]
fn status_and_ls_files_take_bare_operands_as_pathspecs() {
    assert_eq!(
        reads("git status file.txt"),
        [TargetPath::Exact("/work/file.txt".into())]
    );
    assert_eq!(
        reads("git status -s file.txt dir/"),
        [
            TargetPath::Exact("/work/file.txt".into()),
            TargetPath::Exact("/work/dir".into()),
        ]
    );
    assert_eq!(
        reads("git -C sub status file.txt"),
        [TargetPath::Exact("/work/sub/file.txt".into())]
    );
    assert_eq!(
        reads("git ls-files src/*.c sub/"),
        [
            TargetPath::Glob {
                base: "/work/src".into(),
                pattern: "*.c".into(),
                recursive: false,
            },
            TargetPath::Exact("/work/sub".into()),
        ]
    );
    // A pathspec after `--` is unchanged, and so is an equal form.
    assert_eq!(
        reads("git status -- file.txt"),
        [TargetPath::Exact("/work/file.txt".into())]
    );
    assert_eq!(
        reads("git ls-files -- src/file.c"),
        [TargetPath::Exact("/work/src/file.c".into())]
    );
}

#[test]
fn status_bare_dynamic_operands_stay_dynamic() {
    let report = analyze_ops("git status $f", Shell::Posix, &paths());
    assert_eq!(report.coverage, Coverage::Complete);
    assert_eq!(report.ops.len(), 1);
    assert_eq!(report.ops[0].op, OpKind::Read);
    assert!(
        matches!(&report.ops[0].target, TargetPath::Dynamic { raw, .. } if raw == "$f"),
        "{report:?}"
    );
}

#[test]
fn log_diff_show_keep_bare_operands_ambiguous() {
    // These commands accept revisions as bare operands; only `--` pathspecs
    // (and `show`'s REV:path) name files.
    for command in ["git log file.txt", "git diff file.txt", "git show file.txt"] {
        assert!(reads(command).is_empty(), "{command}");
    }
    assert_eq!(
        reads("git log -- file.txt"),
        [TargetPath::Exact("/work/file.txt".into())]
    );
    assert_eq!(
        reads("git show HEAD:file.txt"),
        [TargetPath::Exact("/work/file.txt".into())]
    );
}

#[test]
fn ls_files_exclude_per_directory_is_a_file_read() {
    assert_eq!(
        reads("git ls-files --exclude-per-directory=.gitignore -- src"),
        [
            TargetPath::Exact("/work/.gitignore".into()),
            TargetPath::Exact("/work/src".into()),
        ]
    );
    assert_eq!(
        reads("git ls-files --exclude-per-directory .gitignore -- src"),
        [
            TargetPath::Exact("/work/.gitignore".into()),
            TargetPath::Exact("/work/src".into()),
        ]
    );
    assert_eq!(
        reads("git -C sub ls-files --exclude-per-directory=../.gitignore -- src"),
        [
            TargetPath::Exact("/work/sub/../.gitignore".into()),
            TargetPath::Exact("/work/sub/src".into()),
        ]
    );
    // `--exclude` is a pattern, not a file; `-X` still reads its file.
    assert_eq!(
        reads("git ls-files --exclude=.gitignore -- src"),
        [TargetPath::Exact("/work/src".into())]
    );
    assert_eq!(
        reads("git ls-files -X .gitignore -- src"),
        [
            TargetPath::Exact("/work/.gitignore".into()),
            TargetPath::Exact("/work/src".into()),
        ]
    );
}

#[test]
fn ls_files_with_tree_is_still_data_not_a_path() {
    // `--with-tree` takes a tree-ish; it is not a bare pathspec read.
    assert!(reads("git ls-files --with-tree HEAD").is_empty());
    assert_eq!(
        reads("git ls-files --with-tree HEAD -- src"),
        [TargetPath::Exact("/work/src".into())]
    );
}
