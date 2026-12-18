# Shell Cassandra CLI v1 release notes

**Status: local developer preview.** This document records the CLI v1 preview
scope, tested platform, resource policy and known limits.

## Tested platform

CLI v1 has been tested on macOS arm64 (`aarch64-apple-darwin`) with the pinned
Rust 1.99.1 toolchain only. Linux and Windows have not been verified yet. Do
not rely on the CLI there; in particular, this preview makes no claim of
Windows support. The workspace manifest declares Rust 1.90 as its minimum
version, but other toolchains have not been tested yet.

## What the preview provides

- `shell-cassandra analyze` reads one command from `--command TEXT` or `--stdin`,
  accepts `--shell posix|powershell|cmd`, `--cwd`, `--home`, repeatable
  `--workspace` and `--pretty`, and writes one `schema_version` 1 JSON object.
  See the [CLI v1 protocol](cli.md) for the full contract and examples.
- Exit codes: 0 for a report (including `partial` and `opaque` coverage),
  `--help` and `--version`; 2 for usage or input validation errors; 1 for
  runtime I/O, encoding or conversion failures. Diagnostics omit
  caller-supplied values; inputs and reports can still contain secrets, so
  prefer `--stdin` for sensitive input.
- CLI v1 calls the built-in analyzer only. YAML rules are library-only through
  `shell-cassandra-shell`'s `analyze_ops_with` and the `shell-cassandra-ops-yaml` registry.
- The `shell-cassandra-cli` package version is 0.4.0, independent of the JSON
  `schema_version` (1).

## Known engine limitations

The CLI reports the engine result unchanged, including its approximations and
gaps. See [analysis limits](design/shell-operations.md#limitations) for the
engine-level list. Known examples:

- The CLI only analyzes text: it does not execute commands, contact SSH hosts
  or inspect the named files.
- Path resolution is lexical. Symlinks, runtime expansion, shell startup files
  and program-specific behavior can change the actual effect.
- Quoted glob-looking operands (`cat 'file[1].txt'`) are reported as `glob`.
- `cp`, `mv` and `ln` also emit a possible "destination is a directory" write.
- PowerShell units always have a `stage` key, but synthesized units can report
  `null`; do not infer pipeline syntax from that value.
- SSH analysis is single-hop; remote working directories can be unknown, and
  nested or helper SSH cases remain limited.
- Dynamic paths can remain in a `complete` report; `unknown_units` and
  `coverage` describe extraction gaps, not a permission verdict.

## Resource bounds

The 65,536-byte (64 KiB) input budget limits command text only. It is not a
report or memory bound: long paths, SSH host names and repeated operands are
copied into each operation, and the CLI encodes the complete JSON object in
memory before writing it. Reports can therefore be much larger than the input.
CLI v1 adds no output cap or built-in memory/time budget, and does not
truncate reports or change coverage to fit a limit. Measurements,
methodology and caller isolation advice are in
[resource bounds](cli-resource-bounds.md).

CLI v1 is a local developer preview only and does not support untrusted input
until a defined and enforced resource budget exists. Callers should isolate
the process (for example, set container memory and output limits) and treat
input and report as sensitive.

## Versioning and distribution

The workspace and `shell-cassandra-cli` package version is 0.4.0 (`publish = false`)
and the JSON protocol `schema_version` is 1. Build from source with
`cargo build --release --locked -p shell-cassandra-cli`; prebuilt binaries and
crates.io packages are not published for this preview.
