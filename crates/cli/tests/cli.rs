//! Black-box harness for the Cargo-built executable. See docs/cli-handoff.md.
//! TODO(DPSK): add the integration cases, then remove the dead-code expectation.

use std::io::{self, Write};
#[allow(
    clippy::disallowed_types,
    reason = "integration tests launch only the CLI under test"
)]
use std::process::{Command, Output, Stdio};

#[expect(dead_code, reason = "integration cases are assigned to DPSK")]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "Cargo supplies the binary path for the test process"
)]
fn invoke(args: &[&str], input: &[u8]) -> io::Result<Output> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_shellscope"))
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
