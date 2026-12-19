//! Shared helpers for the black-box CLI integration tests.
//!
//! The harness launches only Cargo's executable, feeds bytes, enforces a
//! wall-clock deadline while draining both output streams, and captures status
//! plus both streams. Temporary directories are created exclusively and only
//! paths this process created are ever removed.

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

pub mod examples;

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Path of the Cargo-built binary under test.
const BIN: &str = env!("CARGO_BIN_EXE_shell-cassandra");

/// Default wall-clock limit for one CLI invocation in this harness.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Candidate names tried before a temporary directory creation gives up.
pub const TEMP_DIR_ATTEMPTS: u32 = 64;

/// Result of running one CLI process under a harness deadline.
#[derive(Debug)]
pub enum RunOutcome {
    /// The process exited; both streams are captured.
    Exited(Output),
    /// The process exceeded the deadline, was killed and reaped.
    TimedOut {
        /// Identifier of the child that was killed and reaped.
        pid: u32,
    },
}

enum StdinMode {
    /// Write these bytes, then close the child's stdin.
    Bytes(Vec<u8>),
    /// Leave the child's stdin pipe open until the child exits or times out.
    Held,
}

struct Spec<'a> {
    args: &'a [OsString],
    cwd: Option<&'a Path>,
    stdin: StdinMode,
    timeout: Duration,
    close_stdout: bool,
}

/// Launch the CLI, pass `input` on stdin, close the pipe and capture everything.
pub fn invoke(args: &[&str], input: &[u8]) -> io::Result<Output> {
    invoke_with_timeout(args, input, DEFAULT_TIMEOUT)
}

/// Like [`invoke`], with an explicit wall-clock limit.
pub fn invoke_with_timeout(args: &[&str], input: &[u8], timeout: Duration) -> io::Result<Output> {
    let owned = os_args(args);
    let spec = Spec {
        args: &owned,
        cwd: None,
        stdin: StdinMode::Bytes(input.to_vec()),
        timeout,
        close_stdout: false,
    };
    expect_exit(run(spec)?, timeout)
}

/// Like [`invoke`], but run the child in `dir` (its actual working directory).
pub fn invoke_in(dir: &Path, args: &[&str], input: &[u8]) -> io::Result<Output> {
    invoke_in_with_timeout(dir, args, input, DEFAULT_TIMEOUT)
}

/// Like [`invoke_in`], with an explicit wall-clock limit.
pub fn invoke_in_with_timeout(
    dir: &Path,
    args: &[&str],
    input: &[u8],
    timeout: Duration,
) -> io::Result<Output> {
    let owned = os_args(args);
    let spec = Spec {
        args: &owned,
        cwd: Some(dir),
        stdin: StdinMode::Bytes(input.to_vec()),
        timeout,
        close_stdout: false,
    };
    expect_exit(run(spec)?, timeout)
}

/// Like [`invoke`], but with OS-string arguments (for non-UTF-8 argv tests).
pub fn invoke_os(args: &[OsString], input: &[u8]) -> io::Result<Output> {
    let spec = Spec {
        args,
        cwd: None,
        stdin: StdinMode::Bytes(input.to_vec()),
        timeout: DEFAULT_TIMEOUT,
        close_stdout: false,
    };
    expect_exit(run(spec)?, DEFAULT_TIMEOUT)
}

/// Run a successful analysis request and parse its single JSON value.
pub fn run_json(args: &[&str], input: &[u8]) -> Value {
    let output = invoke(args, input).expect("spawn shell-cassandra");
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
        stderr.starts_with("shell-cassandra: "),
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

/// Run a request whose stdin is held open and expect it to finish by itself.
///
/// The child is killed and reaped if it does not exit within the deadline, so
/// a regression fails the test quickly instead of hanging it.
pub fn invoke_holding_stdin(args: &[&str]) -> Output {
    let timeout = Duration::from_secs(10);
    match invoke_holding_stdin_outcome(args, timeout).expect("spawn shell-cassandra") {
        RunOutcome::Exited(output) => output,
        RunOutcome::TimedOut { pid } => {
            panic!("shell-cassandra process {pid} did not exit while stdin stayed open")
        }
    }
}

/// Run the CLI with stdin held open under an explicit deadline.
pub fn invoke_holding_stdin_outcome(args: &[&str], timeout: Duration) -> io::Result<RunOutcome> {
    let owned = os_args(args);
    let spec = Spec {
        args: &owned,
        cwd: None,
        stdin: StdinMode::Held,
        timeout,
        close_stdout: false,
    };
    run(spec)
}

/// Whether no process with `pid` exists anymore (Unix only).
#[cfg(unix)]
pub fn process_is_gone(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| !status.success())
}

/// Run with `--stdin`, closing stdout before any input is sent.
///
/// The child blocks reading stdin until the write end is closed, so the read
/// end of stdout is already gone when its first output write happens.
#[cfg(unix)]
pub fn invoke_with_closed_stdout(args: &[&str], input: &[u8]) -> Output {
    let owned = os_args(args);
    let timeout = DEFAULT_TIMEOUT;
    let spec = Spec {
        args: &owned,
        cwd: None,
        stdin: StdinMode::Bytes(input.to_vec()),
        timeout,
        close_stdout: true,
    };
    match run(spec).expect("spawn shell-cassandra") {
        RunOutcome::Exited(output) => output,
        RunOutcome::TimedOut { pid } => {
            panic!("shell-cassandra process {pid} did not exit after its stdout was closed")
        }
    }
}

fn os_args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn expect_exit(outcome: RunOutcome, timeout: Duration) -> io::Result<Output> {
    match outcome {
        RunOutcome::Exited(output) => Ok(output),
        RunOutcome::TimedOut { pid } => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("shell-cassandra process {pid} did not exit within {timeout:?}"),
        )),
    }
}

/// Spawn the child, drain both streams on threads, and wait with a deadline.
///
/// The input writer and output readers run concurrently, so neither a full
/// stdin pipe nor a full stdout/stderr pipe can block the deadline loop.
fn run(spec: Spec<'_>) -> io::Result<RunOutcome> {
    let mut command = Command::new(BIN);
    command.args(spec.args);
    if let Some(dir) = spec.cwd {
        command.current_dir(dir);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = child.id();

    let stdout_reader = if spec.close_stdout {
        drop(child.stdout.take());
        None
    } else {
        let pipe = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing stdout"))?;
        Some(thread::spawn(move || read_all(pipe)))
    };
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("missing stderr"))?;
    let stderr_reader = thread::spawn(move || read_all(stderr_pipe));

    let mut held_stdin = None;
    let writer = match spec.stdin {
        StdinMode::Bytes(bytes) => {
            let mut pipe = child
                .stdin
                .take()
                .ok_or_else(|| io::Error::other("missing stdin"))?;
            Some(thread::spawn(move || -> io::Result<()> {
                pipe.write_all(&bytes)?;
                pipe.flush()
            }))
        }
        StdinMode::Held => {
            held_stdin = child.stdin.take();
            None
        }
    };

    let (status, timed_out) = wait_until(&mut child, spec.timeout)?;
    drop(held_stdin);
    let stdout = match stdout_reader {
        Some(reader) => join_stream(reader)?,
        None => Vec::new(),
    };
    let stderr = join_stream(stderr_reader)?;
    let sent = match writer {
        Some(writer) => Some(
            writer
                .join()
                .map_err(|_| io::Error::other("stdin writer thread panicked"))?,
        ),
        None => None,
    };
    if timed_out {
        return Ok(RunOutcome::TimedOut { pid });
    }
    if let Some(Err(error)) = sent {
        // Early input rejection can close the pipe before the last byte is sent.
        if error.kind() != io::ErrorKind::BrokenPipe || status.success() {
            return Err(error);
        }
    }
    Ok(RunOutcome::Exited(Output {
        status,
        stdout,
        stderr,
    }))
}

fn wait_until(child: &mut Child, timeout: Duration) -> io::Result<(ExitStatus, bool)> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok((status, false)),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let status = child.wait()?;
                return Ok((status, true));
            }
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
    }
}

fn read_all(mut pipe: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn join_stream(reader: JoinHandle<io::Result<Vec<u8>>>) -> io::Result<Vec<u8>> {
    reader
        .join()
        .map_err(|_| io::Error::other("stream reader thread panicked"))?
}

/// An isolated temporary directory removed on drop.
///
/// Creation uses `create_dir` exclusively: an existing directory, file or
/// symbolic link at a candidate name is never reused, written to or removed.
#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Create a new uniquely named directory below the platform temp dir.
    pub fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let preferred = format!(
            "shell-cassandra-cli-{}-{label}-{sequence}",
            std::process::id()
        );
        Self::create_in(&std::env::temp_dir(), &preferred).expect("create temporary directory")
    }

    /// Create `parent/preferred`, falling back to numbered names on collision.
    ///
    /// The directory is created atomically; a colliding name is left untouched
    /// and the returned object can only remove the directory this call created.
    pub fn create_in(parent: &Path, preferred: &str) -> io::Result<Self> {
        for attempt in 0..TEMP_DIR_ATTEMPTS {
            let name = if attempt == 0 {
                preferred.to_owned()
            } else {
                format!("{preferred}-{attempt}")
            };
            let path = parent.join(name);
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "no free temporary directory name",
        ))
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
