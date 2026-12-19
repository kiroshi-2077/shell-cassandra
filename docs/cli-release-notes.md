# Shell Cassandra CLI v1 release notes

**Status: alpha developer preview.** This document records the CLI v1 preview
scope, supported build targets, resource policy and known limits. The current
tagged pre-release is [`v0.1.0-alpha.1`](releases/v0.1.0-alpha.1.md).

## Unreleased changes

Source builds default to schema 2 summaries. Use `--verbose` for the alpha.1
schema 1 report or `--human` for terminal text. Both JSON modes support
`--pretty`. The sections below describe the published alpha.1 binary.

## Platforms and build coverage

Prebuilt archives are produced by the release workflow for macOS arm64
(`aarch64-apple-darwin`), Linux x86_64 (`x86_64-unknown-linux-gnu`, built on
Ubuntu 22.04) and Windows x86_64 (`x86_64-pc-windows-msvc`, built on Windows
Server 2025). The release workflow smoke-tests each built binary with
`--version`, `--help` and `analyze` from both input sources before packaging.

The workspace pins Rust 1.99.1 for these builds. The manifest declares Rust
1.90 as its minimum version, but other toolchains have not been tested. CLI v1
has been exercised on macOS arm64 and Linux x86_64. Windows is built and
smoke-tested by the release workflow, but has not received full test-suite
coverage; treat the Windows archive as experimental. Other targets, including
Intel macOS and Linux arm64, are not provided.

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
- The `shell-cassandra-cli` package version is 0.1.0-alpha.1, independent of
  the JSON `schema_version` (1).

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

CLI v1 is an alpha developer preview only and does not support untrusted input
until a defined and enforced resource budget exists. Callers should isolate
the process (for example, set container memory and output limits) and treat
input and report as sensitive.

## Versioning and distribution

The workspace and `shell-cassandra-cli` package version is 0.1.0-alpha.1
(`publish = false`) and the JSON protocol `schema_version` is 1. Tagged previews
publish prebuilt archives plus `SHA256SUMS` as GitHub Pre-releases; see the
[current release notes](releases/v0.1.0-alpha.1.md). Build from source with
`cargo build --release --locked -p shell-cassandra-cli`; crates.io packages are
not published.
