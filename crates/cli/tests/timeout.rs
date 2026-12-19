//! Focused tests for the harness wall-clock deadline (review F05).
//!
//! A blocked `analyze --stdin` is held open on purpose: the harness must
//! return, report the timeout, kill and reap the child, and must not mistake
//! a normal large report for a deadlock.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "integration-test helpers may fail a test by panicking"
)]

mod common;

use std::time::Duration;

use common::*;

/// A blocked child gets a short deadline so a broken timeout path fails fast
/// instead of waiting for the harness default.
#[cfg(unix)]
#[test]
fn a_blocked_stdin_child_times_out_and_is_reaped() {
    let timeout = Duration::from_millis(250);
    match invoke_holding_stdin_outcome(&["analyze", "--stdin"], timeout)
        .expect("spawn shell-cassandra")
    {
        RunOutcome::TimedOut { pid } => {
            assert!(process_is_gone(pid), "timed-out child {pid} still exists");
        }
        RunOutcome::Exited(output) => panic!("blocked child exited unexpectedly: {output:?}"),
    }
}

#[test]
fn a_large_report_is_drained_without_a_false_timeout() {
    let names: Vec<String> = (0..2200).map(|number| format!("{number:04}")).collect();
    let command = format!("cat {}", names.join(" "));
    let output = invoke_with_timeout(
        &["analyze", "--cwd", "/work", "--command", &command],
        b"",
        Duration::from_secs(15),
    )
    .expect("a large report must not block the harness");
    assert_success(&output);
    assert!(
        output.stdout.len() > 64 * 1024,
        "the report ({} bytes) did not exceed a typical pipe buffer",
        output.stdout.len()
    );
    let report = parse_json(&output.stdout);
    assert_eq!(
        at(&report, "operations")
            .as_array()
            .expect("operations must be an array")
            .len(),
        names.len()
    );
}
