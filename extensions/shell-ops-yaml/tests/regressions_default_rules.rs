//! Regression tests for the bundled default rules' option handling.
//!
//! Value-taking options must consume their value so it is not reported as a
//! file target. Prettier's `-c` is `--check`, not a value option. Ruff's
//! `--output-file`/`-o` names a file that is written, not read. gofmt's `-r`
//! takes a rewrite rule. Ruff's global `--color VALUE` may precede the
//! subcommand.

use std::path::PathBuf;

use shell_cassandra_ops_yaml::{RegistryConfig, YamlRuleRegistry};
use shell_cassandra_shell::{
    analyze_ops_with, Certainty, Coverage, FileOp, OpKind, Paths, Shell, TargetPath,
};

fn paths() -> Paths {
    Paths::new("/work", "/home/me", ["/work"])
}

#[allow(
    clippy::unwrap_used,
    reason = "the bundled rules must load in this test"
)]
fn ops(command: &str) -> Vec<FileOp> {
    let registry = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    let report = analyze_ops_with(command, Shell::Posix, &paths(), &registry);
    assert_eq!(report.coverage, Coverage::Complete, "{command}: {report:?}");
    assert!(report.unknown_units.is_empty(), "{command}: {report:?}");
    report.ops
}

fn tree(path: &str) -> TargetPath {
    TargetPath::Tree {
        root: PathBuf::from(path),
        follows_links: false,
    }
}

fn exact(path: &str) -> TargetPath {
    TargetPath::Exact(PathBuf::from(path))
}

/// Assert the report's operations are exactly `kind` on `target` (and raw arg).
fn only(command: &str, kind: OpKind, target: TargetPath, raw: &str) {
    let ops = ops(command);
    assert_eq!(ops.len(), 1, "{command}: {ops:?}");
    assert_eq!(ops[0].op, kind, "{command}: {ops:?}");
    assert_eq!(ops[0].target, target, "{command}: {ops:?}");
    assert_eq!(ops[0].certainty, Certainty::Exact, "{command}: {ops:?}");
    assert_eq!(ops[0].raw_arg, raw, "{command}: {ops:?}");
}

#[test]
fn prettier_short_check_flag_is_not_a_value_option() {
    only(
        "prettier -c src/a.js",
        OpKind::Read,
        tree("/work/src/a.js"),
        "src/a.js",
    );
    only(
        "prettier -lc src/a.js",
        OpKind::Read,
        tree("/work/src/a.js"),
        "src/a.js",
    );
    only(
        "prettier -cw src/a.js",
        OpKind::Write,
        tree("/work/src/a.js"),
        "src/a.js",
    );
    only(
        "prettier --check src/a.js",
        OpKind::Read,
        tree("/work/src/a.js"),
        "src/a.js",
    );
    only(
        "prettier -w src/a.js",
        OpKind::Write,
        tree("/work/src/a.js"),
        "src/a.js",
    );
}

#[test]
fn prettier_value_options_are_not_file_targets() {
    only(
        "prettier --trailing-comma all --write src",
        OpKind::Write,
        tree("/work/src"),
        "src",
    );
    only(
        "prettier --arrow-parens always --write src",
        OpKind::Write,
        tree("/work/src"),
        "src",
    );
    only(
        "prettier --log-level debug --check src",
        OpKind::Read,
        tree("/work/src"),
        "src",
    );
    only(
        "prettier --cache-location .cache --write src",
        OpKind::Write,
        tree("/work/src"),
        "src",
    );
}

#[test]
fn ruff_value_options_are_not_file_targets() {
    only(
        "ruff check --line-length 100 src",
        OpKind::Read,
        tree("/work/src"),
        "src",
    );
    only(
        "ruff check --output-format json src",
        OpKind::Read,
        tree("/work/src"),
        "src",
    );
    only(
        "ruff format --line-length 100 file",
        OpKind::Write,
        tree("/work/file"),
        "file",
    );
    only(
        "ruff check --color never file",
        OpKind::Read,
        tree("/work/file"),
        "file",
    );
    only(
        "ruff format --color never file",
        OpKind::Write,
        tree("/work/file"),
        "file",
    );
}

#[test]
fn ruff_global_color_value_can_precede_the_subcommand() {
    only(
        "ruff --color never check file",
        OpKind::Read,
        tree("/work/file"),
        "file",
    );
    only(
        "ruff --color=never format file",
        OpKind::Write,
        tree("/work/file"),
        "file",
    );
}

#[test]
fn ruff_output_file_is_written_not_read() {
    for command in [
        "ruff check --output-file out.txt src",
        "ruff check --output-file=out.txt src",
        "ruff check -o out.txt src",
    ] {
        let ops = ops(command);
        assert_eq!(ops.len(), 2, "{command}: {ops:?}");
        assert_eq!(
            (ops[0].op, &ops[0].target),
            (OpKind::Read, &tree("/work/src")),
            "{command}: {ops:?}"
        );
        assert_eq!(
            (ops[1].op, &ops[1].target, ops[1].raw_arg.as_str()),
            (OpKind::Write, &exact("/work/out.txt"), "out.txt"),
            "{command}: {ops:?}"
        );
    }

    let fix = ops("ruff check --fix -o out.txt src");
    assert_eq!(fix.len(), 2, "{fix:?}");
    assert_eq!(
        (fix[0].op, &fix[0].target),
        (OpKind::Write, &tree("/work/src")),
        "{fix:?}"
    );
    assert_eq!(
        (fix[1].op, &fix[1].target),
        (OpKind::Write, &exact("/work/out.txt")),
        "{fix:?}"
    );
    only(
        "ruff check --fix src",
        OpKind::Write,
        tree("/work/src"),
        "src",
    );
}

#[test]
fn gofmt_rewrite_rule_is_a_value_not_a_file() {
    only(
        "gofmt -r \"a->b\" file.go",
        OpKind::Read,
        tree("/work/file.go"),
        "file.go",
    );
    only(
        "gofmt -w -r \"a->b\" file.go",
        OpKind::Write,
        tree("/work/file.go"),
        "file.go",
    );
    only(
        "gofmt file.go",
        OpKind::Read,
        tree("/work/file.go"),
        "file.go",
    );
}
