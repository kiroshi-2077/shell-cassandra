//! Black-box behavior of the `shell-cassandra` executable: arguments, streams,
//! input bounds, exit codes and JSON framing. Analysis content lives in the
//! sibling protocol, semantics, consistency and security suites.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "integration-test helpers may fail a test by panicking"
)]

mod common;

#[cfg(unix)]
use std::ffi::OsString;
use std::process::Output;

use common::examples::{DOC_HUMAN_LOCAL_TEXT, DOC_V2_LOCAL_JSON};
use common::*;

/// Build an `analyze` invocation with the documented `/work` context.
fn analyze<'a>(extra: &'a [&'a str]) -> Vec<&'a str> {
    let mut args = vec!["analyze", "--cwd", "/work"];
    args.extend_from_slice(extra);
    args
}

fn analyze_command(command: &str) -> Output {
    invoke(&analyze(&["--command", command]), b"").expect("spawn shell-cassandra")
}

fn analyze_stdin(command: &[u8]) -> Output {
    invoke(&analyze(&["--stdin"]), command).expect("spawn shell-cassandra")
}

fn assert_stdout_message(output: &Output, expected: &str) {
    assert_usage(output);
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("shell-cassandra: {expected}\n")
    );
}

#[test]
#[allow(
    clippy::disallowed_macros,
    reason = "asserts the version that clap reports for this package"
)]
fn root_help_and_version_are_text_on_stdout() {
    let help = invoke(&["--help"], b"").expect("spawn shell-cassandra");
    assert_success(&help);
    let text = String::from_utf8(help.stdout).expect("help is UTF-8");
    assert!(text.contains("Usage: shell-cassandra <COMMAND>"), "{text}");
    assert!(text.contains("analyze"), "{text}");

    let version = invoke(&["--version"], b"").expect("spawn shell-cassandra");
    assert_success(&version);
    assert_eq!(
        String::from_utf8(version.stdout).unwrap(),
        format!("shell-cassandra {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
#[allow(
    clippy::disallowed_macros,
    reason = "asserts the version that clap reports for this package"
)]
fn analyze_help_and_version_are_text_on_stdout() {
    let help = invoke(&analyze(&["--help"]), b"").expect("spawn shell-cassandra");
    assert_success(&help);
    let text = String::from_utf8(help.stdout).expect("help is UTF-8");
    assert!(text.contains("Usage: shell-cassandra analyze"), "{text}");
    for option in [
        "--shell",
        "--cwd",
        "--home",
        "--workspace",
        "--command",
        "--stdin",
        "--pretty",
        "--verbose",
        "--human",
    ] {
        assert!(text.contains(option), "help is missing {option}: {text}");
    }
    assert!(
        text.contains("Incompatible with --pretty and --verbose"),
        "help does not explain --human conflicts: {text}"
    );

    let version = invoke(&analyze(&["--version"]), b"").expect("spawn shell-cassandra");
    assert_success(&version);
    assert_eq!(
        String::from_utf8(version.stdout).unwrap(),
        format!("shell-cassandra-analyze {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn command_and_stdin_agree_on_the_documented_example() {
    let command = "cat input.txt > output.txt";
    let from_arg = analyze_command(command);
    let from_stdin = analyze_stdin(command.as_bytes());
    assert_success(&from_arg);
    assert_success(&from_stdin);
    assert_eq!(from_arg.stdout, from_stdin.stdout);
    let value = parse_json(&from_arg.stdout);
    assert_eq!(at(&value, "schema_version"), 2);
    assert_eq!(at(&value, "coverage"), "complete");
    assert_eq!(at(&value, "operations.0.op"), "read");
    assert_eq!(at(&value, "operations.0.path"), "/work/input.txt");
    assert_eq!(at(&value, "operations.1.op"), "write");
    assert_eq!(at(&value, "operations.1.path"), "/work/output.txt");
}

#[test]
fn default_context_matches_the_probe_defaults() {
    let output = invoke(&["analyze", "--command", "cat a; echo b > c"], b"").expect("spawn");
    assert_success(&output);
    let value = parse_json(&output.stdout);
    assert_eq!(at(&value, "operations.0.path"), "/work/a");
    assert_eq!(at(&value, "operations.1.path"), "/work/c");
}

#[test]
fn compact_json_is_one_line_and_pretty_json_has_the_same_value() {
    let compact = analyze_command("cat a");
    assert_success(&compact);
    let body = compact.stdout.strip_suffix(b"\n").expect("terminal LF");
    assert!(!body.contains(&b'\n'), "compact output has extra newlines");
    assert!(body.starts_with(b"{") && body.ends_with(b"}"));
    assert_eq!(parse_json(&compact.stdout)["schema_version"], 2);

    let pretty = invoke(&analyze(&["--pretty", "--command", "cat a"]), b"").expect("spawn");
    assert_success(&pretty);
    let text = String::from_utf8(pretty.stdout.clone()).expect("UTF-8");
    assert!(text.starts_with("{\n  \""), "{text}");
    assert!(
        text.contains("    {"),
        "pretty output is not indented: {text}"
    );
    assert_eq!(parse_json(&compact.stdout), parse_json(&pretty.stdout));
}

#[test]
fn multiline_command_and_final_newline_are_preserved() {
    let without = analyze_command("cat a\ncat b");
    let with = analyze_command("cat a\ncat b\n");
    let piped = analyze_stdin(b"cat a\ncat b\n");
    for output in [&without, &with, &piped] {
        assert_success(output);
    }
    let value = parse_json(&with.stdout);
    assert_eq!(at(&value, "coverage"), "complete");
    let operations = at(&value, "operations").as_array().expect("operations");
    assert_eq!(operations.len(), 2);
    assert_eq!(operations[0]["path"], "/work/a");
    assert_eq!(operations[1]["path"], "/work/b");
    assert_eq!(parse_json(&without.stdout), value);
    assert_eq!(parse_json(&piped.stdout), value);

    let crlf = analyze_stdin(b"cat a\r\ncat b\r\n");
    assert_success(&crlf);
    assert_eq!(parse_json(&crlf.stdout), value);
    let crlf_arg = analyze_command("cat a\r\ncat b\r\n");
    assert_success(&crlf_arg);
    assert_eq!(parse_json(&crlf_arg.stdout), value);
}

#[test]
fn both_input_sources_are_rejected_in_either_order() {
    let cases = [
        analyze(&["--command", "cat a", "--stdin"]),
        analyze(&["--stdin", "--command", "cat a"]),
    ];
    for args in &cases {
        let output = invoke(args, b"").expect("spawn shell-cassandra");
        assert_stdout_message(
            &output,
            "invalid arguments, see shell-cassandra analyze --help",
        );
    }
}

#[test]
fn duplicate_options_are_rejected() {
    let cases = [
        analyze(&["--command", "cat a", "--command", "cat b"]),
        analyze(&["--stdin", "--stdin"]),
        analyze(&["--shell", "posix", "--shell", "cmd", "--command", "cat a"]),
        analyze(&["--home", "/one", "--home", "/two", "--command", "cat a"]),
        analyze(&["--pretty", "--pretty", "--command", "cat a"]),
        vec![
            "analyze",
            "--cwd",
            "/one",
            "--cwd",
            "/two",
            "--command",
            "cat a",
        ],
    ];
    for args in &cases {
        let output = invoke(args, b"").expect("spawn shell-cassandra");
        assert_stdout_message(
            &output,
            "invalid arguments, see shell-cassandra analyze --help",
        );
    }
}

#[test]
fn a_missing_input_source_is_rejected() {
    let cases = [vec!["analyze"], analyze(&["--pretty"])];
    for args in &cases {
        let output = invoke(args, b"").expect("spawn shell-cassandra");
        assert_stdout_message(
            &output,
            "invalid arguments, see shell-cassandra analyze --help",
        );
    }
}

#[test]
fn missing_option_values_are_rejected() {
    for option in ["--shell", "--cwd", "--home", "--workspace", "--command"] {
        let output = invoke(&["analyze", option], b"").expect("spawn shell-cassandra");
        assert_stdout_message(
            &output,
            "invalid arguments, see shell-cassandra analyze --help",
        );
    }
}

#[test]
fn invalid_options_do_not_echo_their_values() {
    let unknown = invoke(&analyze(&["--synthetic-secret", "value"]), b"").expect("spawn");
    assert_stdout_message(
        &unknown,
        "invalid arguments, see shell-cassandra analyze --help",
    );
    assert!(!String::from_utf8_lossy(&unknown.stderr).contains("synthetic-secret"));

    let dialect = invoke(
        &analyze(&["--shell", "synthetic-secret", "--command", "cat a"]),
        b"",
    )
    .expect("spawn");
    assert_stdout_message(
        &dialect,
        "invalid arguments, see shell-cassandra analyze --help",
    );
    assert!(!String::from_utf8_lossy(&dialect.stderr).contains("synthetic-secret"));

    let subcommand = invoke(&["frobnicate"], b"").expect("spawn");
    assert_stdout_message(
        &subcommand,
        "invalid arguments, see shell-cassandra analyze --help",
    );
}

#[test]
fn no_arguments_are_a_usage_error() {
    let output = invoke(&[], b"").expect("spawn shell-cassandra");
    assert_stdout_message(
        &output,
        "invalid arguments, see shell-cassandra analyze --help",
    );
}

#[test]
fn empty_and_blank_inputs_are_rejected_for_both_sources() {
    // The full whitespace matrix lives in `src/input.rs`; keep empty and a
    // non-ASCII blank here to cover both CLI input paths.
    for text in ["", "\u{3000}\n"] {
        let from_arg = analyze_command(text);
        assert_stdout_message(&from_arg, "command input is empty or blank");
        let from_stdin = analyze_stdin(text.as_bytes());
        assert_stdout_message(&from_stdin, "command input is empty or blank");
    }
}

#[test]
fn a_nul_byte_is_rejected() {
    let output = analyze_stdin(b"cat a\0b");
    assert_stdout_message(&output, "command input contains a NUL byte");
}

#[test]
fn invalid_utf8_stdin_is_rejected() {
    let output = analyze_stdin(b"cat \xff");
    assert_stdout_message(&output, "command input is not valid UTF-8");
}

#[cfg(unix)]
#[test]
fn invalid_utf8_argv_is_rejected_without_echoing_the_value() {
    use std::os::unix::ffi::OsStringExt;

    let args = vec![
        OsString::from("analyze"),
        OsString::from_vec(b"--command=cat \xffsecret".to_vec()),
    ];
    let output = invoke_os(&args, b"").expect("spawn shell-cassandra");
    assert_stdout_message(
        &output,
        "invalid arguments, see shell-cassandra analyze --help",
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("secret"));
}

// Windows CreateProcessW limits a command line to 32,767 UTF-16 code units, so
// a 65,536-byte argv case cannot be spawned there. The in-process argv budget
// tests in `src/input.rs` still cover the boundary on every platform.
#[cfg(not(windows))]
#[test]
fn the_argv_budget_is_inclusive_at_65536_bytes() {
    let accepted = format!("cat a{}", " ".repeat(65_536 - "cat a".len()));
    let output = analyze_command(&accepted);
    assert_success(&output);
    let value = parse_json(&output.stdout);
    assert_eq!(at(&value, "coverage"), "complete");
    assert_eq!(at(&value, "operations.0.path"), "/work/a");

    let rejected = format!("{accepted} ");
    let output = analyze_command(&rejected);
    assert_stdout_message(&output, "command input exceeds 65536 bytes");
}

#[test]
fn the_stdin_budget_is_inclusive_at_65536_bytes() {
    let accepted = format!("cat a{}", " ".repeat(65_536 - "cat a".len()));
    let output = analyze_stdin(accepted.as_bytes());
    assert_success(&output);
    let value = parse_json(&output.stdout);
    assert_eq!(at(&value, "coverage"), "complete");
    assert_eq!(at(&value, "operations.0.path"), "/work/a");

    let rejected = format!("{accepted} ");
    let output = analyze_stdin(rejected.as_bytes());
    assert_stdout_message(&output, "command input exceeds 65536 bytes");
}

#[test]
fn a_leading_dash_command_needs_the_equals_form() {
    let accepted = invoke(&analyze(&["--verbose", "--command=-cat a"]), b"").expect("spawn");
    assert_success(&accepted);
    let value = parse_json(&accepted.stdout);
    assert_eq!(at(&value, "units.0.program"), "-cat");

    let rejected = invoke(&analyze(&["--command", "-cat a"]), b"").expect("spawn");
    assert_stdout_message(
        &rejected,
        "invalid arguments, see shell-cassandra analyze --help",
    );
}

#[test]
fn a_command_does_not_wait_for_stdin_to_close() {
    let output = invoke_holding_stdin(&analyze(&["--command", "cat a"]));
    assert_success(&output);
    let value = parse_json(&output.stdout);
    assert_eq!(at(&value, "operations.0.path"), "/work/a");
}

#[test]
fn blank_directory_options_are_rejected() {
    // `src/input.rs` covers the complete blank-character matrix. Exercise
    // each CLI option once here to verify its diagnostic and exit status.
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["analyze", "--cwd", " ", "--command", "cat a"],
            "--cwd must not be blank",
        ),
        (
            analyze(&["--home", "\t", "--command", "cat a"]),
            "--home must not be blank",
        ),
        (
            analyze(&["--workspace", "\n", "--command", "cat a"]),
            "--workspace must not be blank",
        ),
    ];
    for (args, message) in &cases {
        let output = invoke(args, b"").expect("spawn shell-cassandra");
        assert_stdout_message(&output, message);
    }
}

#[test]
fn repeated_workspace_roots_are_accepted() {
    let output = invoke(
        &[
            "analyze",
            "--cwd",
            "/work",
            "--workspace",
            "/first",
            "--workspace",
            "/second",
            "--workspace",
            "/first",
            "--command",
            "cat a > b",
        ],
        b"",
    )
    .expect("spawn shell-cassandra");
    assert_success(&output);
    let value = parse_json(&output.stdout);
    assert_eq!(at(&value, "operations.0.path"), "/work/a");
    assert_eq!(at(&value, "operations.1.path"), "/work/b");
}

#[test]
fn explicit_context_options_change_resolution_without_touching_the_host() {
    let output = invoke(
        &[
            "analyze",
            "--cwd",
            "/srv/app",
            "--home",
            "/srv/home",
            "--workspace",
            "/srv",
            "--command",
            "cat ~/notes; cat rel",
        ],
        b"",
    )
    .expect("spawn shell-cassandra");
    assert_success(&output);
    let value = parse_json(&output.stdout);
    assert_eq!(at(&value, "operations.0.path"), "/srv/home/notes");
    assert_eq!(at(&value, "operations.1.path"), "/srv/app/rel");
}

#[cfg(unix)]
#[test]
fn a_closed_stdout_is_an_output_error_with_exit_one() {
    let output = invoke_with_closed_stdout(&["analyze", "--stdin"], b"cat a");
    assert_eq!(output.status.code(), Some(1), "stderr: {:?}", output.stderr);
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "shell-cassandra: could not write stdout\n"
    );
}

#[test]
fn summary_and_human_output_only_show_the_two_local_effects() {
    let command = "cat input.txt > output.txt";
    assert_eq!(
        run_json(&["analyze", "--command", command], b""),
        serde_json::from_str::<serde_json::Value>(DOC_V2_LOCAL_JSON)
            .expect("documented schema 2 example")
    );
    let output = invoke(&["analyze", "--human", "--stdin"], command.as_bytes()).unwrap();
    assert_success(&output);
    assert_eq!(output.stdout, DOC_HUMAN_LOCAL_TEXT.as_bytes());
}

#[test]
fn summary_keeps_remote_context_and_coverage_gaps() {
    let command = "cat *.txt; ssh -p 2222 dev@build 'cat /etc/a'; odd foo";
    let report = run_json(&["analyze", "--command", command], b"");
    assert_eq!(report["coverage"], "partial");
    assert_eq!(report["unknown_units"], serde_json::json!(["odd"]));
    assert_eq!(
        report["operations"][0]["target"],
        serde_json::json!({
            "type":"glob","base":"/work","pattern":"*.txt","recursive":false
        })
    );
    assert_eq!(
        report["operations"][1]["executor"],
        serde_json::json!({
            "type":"ssh","host":"build","user":"dev","port":2222
        })
    );
    let output = invoke(&["analyze", "--human", "--command", command], b"").unwrap();
    assert_success(&output);
    let text = String::from_utf8(output.stdout).unwrap();
    for expected in [
        "Coverage: partial",
        "local  [glob]",
        "ssh://dev@build:2222  /etc/a",
        "Unknown or incomplete command: odd",
    ] {
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn human_does_not_call_a_partially_analyzed_command_unknown() {
    let command = r#"python3 -c "import os; os.remove('tmp.txt')""#;
    let output = invoke(&["analyze", "--human", "--command", command], b"").unwrap();
    assert_success(&output);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Coverage: partial"), "{text}");
    assert!(
        text.contains("Unknown or incomplete command: python3"),
        "{text}"
    );
    assert!(!text.contains("Unknown command:"), "{text}");
}

#[test]
fn summary_preserves_unknown_unit_order_and_duplicates() {
    let command = "odd alpha; nope beta; odd gamma";
    let report = run_json(&["analyze", "--command", command], b"");
    assert_eq!(report["coverage"], "partial");
    assert_eq!(
        report["unknown_units"],
        serde_json::json!(["odd", "nope", "odd"])
    );

    let output = invoke(&["analyze", "--human", "--command", command], b"").unwrap();
    assert_success(&output);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "Coverage: partial\n\
         No file operations predicted.\n\
         Unknown or incomplete command: odd\n\
         Unknown or incomplete command: nope\n\
         Unknown or incomplete command: odd\n"
    );
}

#[test]
fn possible_effects_stay_visible_and_paths_cannot_inject_lines() {
    let report = run_json(&["analyze", "--command", "cp a.txt b.txt"], b"");
    assert!(report["operations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|op| op["certainty"] == "possible"));
    let output = invoke(
        &[
            "analyze",
            "--human",
            "--command",
            "cp a.txt b.txt; cat 'a\nFAKE\u{1b}[31m'",
        ],
        b"",
    )
    .unwrap();
    assert_success(&output);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("[possible]"));
    assert!(text.contains(r"a\nFAKE"));
    assert!(!text.contains('\u{1b}'));
}

#[test]
fn human_rejects_json_options() {
    for option in ["--pretty", "--verbose"] {
        assert_usage(&invoke(&["analyze", "--human", option, "--command", "cat a"], b"").unwrap());
    }
}
