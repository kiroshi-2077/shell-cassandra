//! Shared helpers for the black-box CLI integration tests.
//!
//! The harness launches only Cargo's executable, passes bytes, closes stdin
//! and captures status plus both streams.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test helpers are shared across several integration-test binaries"
)]

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Path of the Cargo-built binary under test.
const BIN: &str = env!("CARGO_BIN_EXE_shellscope");

/// Launch the CLI, pass `input` on stdin, close the pipe and capture everything.
pub fn invoke(args: &[&str], input: &[u8]) -> io::Result<Output> {
    let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
    invoke_os(&owned, input)
}

/// Like [`invoke`], but with OS-string arguments (for non-UTF-8 argv tests).
pub fn invoke_os(args: &[OsString], input: &[u8]) -> io::Result<Output> {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let sent = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("missing stdin"))
        .and_then(|mut pipe| pipe.write_all(input));
    let result = child.wait_with_output()?;
    // Early input rejection can close the pipe before the last byte is sent.
    if let Err(error) = sent {
        if error.kind() != io::ErrorKind::BrokenPipe || result.status.success() {
            return Err(error);
        }
    }
    Ok(result)
}

/// Run a successful analysis request and parse its single JSON value.
pub fn run_json(args: &[&str], input: &[u8]) -> Value {
    let output = invoke(args, input).expect("spawn shellscope");
    assert_success(&output);
    parse_json(&output.stdout)
}

/// Assert exit 0, empty stderr and the usual one-LF-terminated stdout.
pub fn assert_success(output: &Output) {
    assert_eq!(
        output.status.code(),
        Some(0),
        "unexpected status {:?}; stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "stderr should be empty: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.ends_with(b"\n"), "stdout has no terminal LF");
}

/// Assert exit 2, empty stdout and one fixed diagnostic line on stderr.
pub fn assert_usage(output: &Output) {
    assert_eq!(
        output.status.code(),
        Some(2),
        "unexpected status {:?}; stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "stdout should be empty: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
    let stderr = std::str::from_utf8(&output.stderr).expect("stderr must be UTF-8");
    assert!(
        stderr.starts_with("shellscope: "),
        "stderr has no diagnostic prefix: {stderr:?}"
    );
    assert!(
        stderr.ends_with('\n'),
        "stderr has no terminal LF: {stderr:?}"
    );
    assert_eq!(
        stderr.matches('\n').count(),
        1,
        "stderr should be one line: {stderr:?}"
    );
}

/// Parse exactly one JSON value from `bytes`, allowing only its trailing LF.
pub fn parse_json(bytes: &[u8]) -> Value {
    let text = std::str::from_utf8(bytes).expect("stdout must be valid UTF-8");
    assert!(text.ends_with('\n'), "stdout does not end with LF");
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    let value = stream
        .next()
        .expect("stdout has no JSON value")
        .expect("stdout is not valid JSON");
    assert!(
        stream.next().is_none(),
        "stdout contains more than one JSON value"
    );
    value
}

/// Return the value at a dotted JSON path (object keys or array indices).
pub fn at<'a>(value: &'a Value, path: &str) -> &'a Value {
    let mut current = value;
    for key in path.split('.') {
        let next = current
            .as_array()
            .and_then(|array| key.parse::<usize>().ok().and_then(|index| array.get(index)))
            .or_else(|| current.get(key));
        current = next.unwrap_or_else(|| panic!("missing JSON path segment {key:?} in {path:?}"));
    }
    current
}

/// Run a request whose stdin is held open forever and expect it to finish anyway.
///
/// The child is killed if it does not exit within the deadline, so a regression
/// fails the test quickly instead of hanging it.
pub fn invoke_holding_stdin(args: &[&str]) -> Output {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn shellscope");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                break;
            }
            Err(error) => panic!("could not poll child: {error}"),
        }
    }
    child.wait_with_output().expect("wait for child")
}

/// Run with `--stdin`, closing stdout before any input is sent.
///
/// The child blocks reading stdin until the write end is closed, so the read
/// end of stdout is already gone when its first output write happens.
#[cfg(unix)]
pub fn invoke_with_closed_stdout(args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn shellscope");
    drop(child.stdout.take());
    let sent = child.stdin.take().expect("missing stdin").write_all(input);
    let output = child.wait_with_output().expect("wait for child");
    if let Err(error) = sent {
        assert_eq!(
            error.kind(),
            io::ErrorKind::BrokenPipe,
            "unexpected write error"
        );
    }
    output
}

/// An isolated temporary directory removed on drop.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Create a new uniquely named directory below the platform temp dir.
    pub fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "shellscope-cli-{}-{label}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create temporary directory");
        Self { path }
    }

    /// The directory's absolute path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Quote `text` as a single literal POSIX shell word.
pub fn posix_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}
