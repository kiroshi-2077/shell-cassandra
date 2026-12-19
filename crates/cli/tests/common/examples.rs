//! Documented output examples shared by the black-box CLI suites.
//!
//! These constants are the single in-repo copy of the examples in
//! `docs/cli.md`. `protocol.rs` reads the documentation fences back and
//! compares them with these values, so a change on either side must be made
//! on both.
//!
//! The JSON constants carry the text inside their documentation fences
//! (without the surrounding fence and its final LF). The human-readable text
//! is the exact stdout of `--human`, including its trailing LF.

/// Schema 1 (`--verbose --pretty`) JSON for the local example.
pub const DOC_V1_LOCAL_JSON: &str = r#"{
  "schema_version": 1,
  "coverage": "complete",
  "operations": [
    {
      "executor": {"type": "local"},
      "op": "read",
      "target": {"type": "exact", "path": "/work/input.txt"},
      "certainty": "exact",
      "source_unit": 0,
      "raw_arg": "input.txt"
    },
    {
      "executor": {"type": "local"},
      "op": "write",
      "target": {"type": "exact", "path": "/work/output.txt"},
      "certainty": "exact",
      "source_unit": null,
      "raw_arg": "output.txt"
    }
  ],
  "units": [
    {
      "executor": {"type": "local"},
      "unit_index": 0,
      "shell": "posix",
      "program": "cat",
      "key": "cat",
      "args": [{"type": "known", "text": "input.txt"}],
      "dir": null,
      "other_dirs": [],
      "wrappers": [],
      "stage": null,
      "handled_by_builtin": true
    }
  ],
  "unknown_units": [],
  "non_file_ops": 0
}"#;

/// Schema 1 (`--verbose --pretty`) JSON for the SSH example.
pub const DOC_V1_SSH_JSON: &str = r#"{
  "schema_version": 1,
  "coverage": "partial",
  "operations": [
    {
      "executor": {"type": "local"},
      "op": "write",
      "target": {"type": "exact", "path": "/work/status.txt"},
      "certainty": "exact",
      "source_unit": null,
      "raw_arg": "status.txt"
    },
    {
      "executor": {"type": "ssh", "host": "build", "user": "dev", "port": 2222},
      "op": "read",
      "target": {"type": "dynamic", "raw": "config", "cwd": null},
      "certainty": "exact",
      "source_unit": 1,
      "raw_arg": "config"
    }
  ],
  "units": [
    {
      "executor": {"type": "local"},
      "unit_index": 0,
      "shell": "posix",
      "program": "ssh",
      "key": "ssh",
      "args": [
        {"type": "known", "text": "-p"},
        {"type": "known", "text": "2222"},
        {"type": "known", "text": "dev@build"},
        {"type": "known", "text": "cat config | oddtool"}
      ],
      "dir": null, "other_dirs": [], "wrappers": [], "stage": null,
      "handled_by_builtin": true
    },
    {
      "executor": {"type": "ssh", "host": "build", "user": "dev", "port": 2222},
      "unit_index": 1,
      "shell": "posix",
      "program": "cat",
      "key": "cat",
      "args": [{"type": "known", "text": "config"}],
      "dir": null, "other_dirs": [], "wrappers": [],
      "stage": {"pipeline": 1, "index": 0},
      "handled_by_builtin": true
    },
    {
      "executor": {"type": "ssh", "host": "build", "user": "dev", "port": 2222},
      "unit_index": 2,
      "shell": "posix",
      "program": "oddtool",
      "key": "oddtool",
      "args": [],
      "dir": null, "other_dirs": [], "wrappers": [],
      "stage": {"pipeline": 1, "index": 1},
      "handled_by_builtin": false
    }
  ],
  "unknown_units": [
    {
      "unit_index": 2,
      "program": "oddtool",
      "key": "oddtool",
      "reason": "program is not covered by built-in or extension file-op rules"
    }
  ],
  "non_file_ops": 0
}"#;

/// Schema 2 (`--pretty`) JSON for the local example, the default output.
pub const DOC_V2_LOCAL_JSON: &str = r#"{
  "schema_version": 2,
  "coverage": "complete",
  "operations": [
    {
      "op": "read",
      "path": "/work/input.txt"
    },
    {
      "op": "write",
      "path": "/work/output.txt"
    }
  ]
}"#;

/// Schema 2 (`--human`) terminal output for the local example, including its
/// trailing LF.
pub const DOC_HUMAN_LOCAL_TEXT: &str = "READ    /work/input.txt\nWRITE   /work/output.txt\n";
