//! Regression tests for inline interpreter coverage and `~` path handling.
//!
//! Scripts and `-m` modules are code the analyzer does not read, so a stdin
//! redirect or a `-c`/`-e`/`-E` argument of the script must not exempt the
//! interpreter unit. Actual inline code (and code read from a here-document)
//! keeps its own handling.
#![cfg(feature = "inline")]

use std::path::PathBuf;

use shell_cassandra_shell::{analyze_ops, Certainty, Coverage, OpKind, Paths, Shell, TargetPath};

fn paths() -> Paths {
    Paths::new("/work", "/home/me", ["/work"])
}

fn report(command: &str) -> shell_cassandra_shell::OpsReport {
    analyze_ops(command, Shell::Posix, &paths())
}

fn has_op(report: &shell_cassandra_shell::OpsReport, kind: OpKind, target: TargetPath) -> bool {
    report
        .ops
        .iter()
        .any(|op| op.op == kind && op.target == target && op.certainty == Certainty::Exact)
}

#[test]
fn script_with_stdin_redirect_is_not_complete() {
    for (command, program) in [
        ("python3 script.py < input.txt", "python3"),
        ("node server.js < input", "node"),
        ("ruby script.rb < input", "ruby"),
        ("perl script.pl < input", "perl"),
        ("python3 -m http.server < /dev/null", "python3"),
        ("python3 script.py <<'PY'\nprint(1)\nPY", "python3"),
    ] {
        let r = report(command);
        assert_ne!(
            r.coverage,
            Coverage::Complete,
            "{command}: script/module run must not be Complete"
        );
        assert_eq!(r.coverage, Coverage::Partial, "{command}");
        assert!(
            r.unknown_units.iter().any(|u| u.program == program),
            "{command}: expected unknown {program} unit, got {:?}",
            r.unknown_units
        );
    }
}

#[test]
fn script_and_module_arguments_are_not_inline_exemptions() {
    for command in [
        "python3 -m pip install -e .",
        "python3 -m pytest -c pyproject.toml",
        "python3 app.py -c config.ini",
        "python3 app.py -e x",
        "python3 app.py -E x",
        "node server.js -e x",
        "ruby script.rb -e x",
        "perl script.pl -e x",
    ] {
        let r = report(command);
        assert_eq!(r.coverage, Coverage::Partial, "{command}");
        assert!(
            !r.unknown_units.is_empty(),
            "{command}: expected an unknown interpreter unit"
        );
    }
}

#[test]
fn actual_inline_code_is_still_exempt_when_understood() {
    for command in [
        "python3 -c 'x=1'",
        "python3 -c \"x = 1\"",
        "node -e 'x=1'",
        "node --eval 'x=1'",
        "node -p '1+1'",
        "deno eval '1+1'",
        "bun -e '1+1'",
        "ruby -e 'x = 1'",
    ] {
        let r = report(command);
        assert_eq!(
            r.coverage,
            Coverage::Complete,
            "{command}: {:?}",
            r.unknown_units
        );
        assert!(r.unknown_units.is_empty(), "{command}");
    }
}

#[test]
fn inline_code_that_acts_still_reports_its_ops() {
    let r = report("python3 -c 'import os; os.remove(\"x\")'");
    assert_eq!(r.coverage, Coverage::Partial);
    assert!(has_op(
        &r,
        OpKind::Delete,
        TargetPath::Tree {
            root: PathBuf::from("/work/x"),
            follows_links: false,
        }
    ));
    assert!(r
        .unknown_units
        .iter()
        .any(|u| u.program == "python3" && u.reason.contains("inline interpreter")));

    let r = report("python3 - <<'PY'\nimport os\nos.remove('x')\nPY");
    assert_eq!(r.coverage, Coverage::Partial);
    assert!(has_op(
        &r,
        OpKind::Delete,
        TargetPath::Tree {
            root: PathBuf::from("/work/x"),
            follows_links: false,
        }
    ));

    let r = report("node <<'JS'\nrequire('fs').rmSync('x')\nJS");
    assert_eq!(r.coverage, Coverage::Partial);
    assert!(has_op(
        &r,
        OpKind::Delete,
        TargetPath::Tree {
            root: PathBuf::from("/work/x"),
            follows_links: false,
        }
    ));
}

#[test]
fn stdin_redirect_without_code_stays_unknown() {
    let r = report("python3 script.py < input.txt");
    assert_eq!(r.coverage, Coverage::Partial);
    assert!(r.unknown_units.iter().any(|u| u.program == "python3"));
    assert!(has_op(
        &r,
        OpKind::Read,
        TargetPath::Exact(PathBuf::from("/work/input.txt"))
    ));

    let r = report("python3 < script.py");
    assert_eq!(r.coverage, Coverage::Partial);
    assert!(r.unknown_units.iter().any(|u| u.program == "python3"));
    assert!(has_op(
        &r,
        OpKind::Read,
        TargetPath::Exact(PathBuf::from("/work/script.py"))
    ));
}

#[test]
fn literal_tilde_in_inline_write_and_delete_is_in_working_directory() {
    let r = report("python3 -c \"open('~/x','w')\"");
    assert_eq!(r.coverage, Coverage::Complete);
    assert!(has_op(
        &r,
        OpKind::Write,
        TargetPath::Exact(PathBuf::from("/work/~/x"))
    ));

    let r = report("python3 -c \"import os; os.remove('~/x')\"");
    assert!(has_op(
        &r,
        OpKind::Delete,
        TargetPath::Tree {
            root: PathBuf::from("/work/~/x"),
            follows_links: false,
        }
    ));

    // Reads already judged both names; the home read is kept.
    let r = report("python3 -c \"open('~/x')\"");
    assert!(has_op(
        &r,
        OpKind::Read,
        TargetPath::Exact(PathBuf::from("/work/~/x"))
    ));
    assert!(has_op(
        &r,
        OpKind::Read,
        TargetPath::Exact(PathBuf::from("/home/me/x"))
    ));
}
