# Shell Cassandra

[简体中文](README.zh-CN.md) · [CLI](docs/cli.md) · [Report format](docs/design/shell-operations.md) · [Contributing](CONTRIBUTING.md)

Shell Cassandra is a CLI and Rust library that predicts which files a shell
command may read or change. It analyzes the text without running the command
or connecting to remote hosts.

## Preview file operations with `--human`

**One operation per line.** Take this SSH command. Which machine gets
`status.txt`?

```sh
shell-cassandra analyze --human --shell posix --cwd /work \
  --command "ssh build 'cat /srv/status' > status.txt"
```

```text
WRITE   local  /work/status.txt
READ    ssh://build  /srv/status
```

The `WRITE` line gives the answer. The local shell writes `/work/status.txt`
because the redirection sits outside the quoted SSH command. Only the `READ`
happens on `build`.

`--human` flags incomplete analysis and marks possible effects. For scripts,
use the default JSON output.

## Quick start: Shell Cassandra CLI

### Prebuilt binaries

Tagged alpha previews publish prebuilt archives for macOS arm64, Linux x86_64
and Windows x86_64 on the [releases page](https://github.com/kiroshi-2077/shell-cassandra/releases).
Each release also ships a `SHA256SUMS` file; verify your archive before
extracting. The [v0.1.0-alpha.2 release notes](docs/releases/v0.1.0-alpha.2.md)
list the asset names, checksum commands and platform status. The archives are
preview builds for trusted input and are not signed with a publisher
certificate.

### Build from source

Use [rustup](https://rustup.rs/) and a C compiler for the tree-sitter grammars.
The repository pins Rust 1.99.1. Build the release binary from the checkout
root in a POSIX shell and analyze a command:

```sh
cargo build --release --locked -p shell-cassandra-cli
./target/release/shell-cassandra analyze --human --shell posix --cwd /work \
  --command 'cat input.txt > output.txt'
```

```text
READ    /work/input.txt
WRITE   /work/output.txt
```

The single-quoted command reaches Shell Cassandra as one literal argument, without
outer-shell expansion. For stdin, use a quoted `printf` literal:

```sh
printf '%s' 'cat input.txt > output.txt' | \
  ./target/release/shell-cassandra analyze --shell posix --cwd /work --stdin
```

The stdin example omits `--human` and prints compact schema 2 JSON.
Use `--verbose` for the full schema 1 JSON from alpha.1. Add `--pretty` to
indent either JSON format. The
[CLI protocol](docs/cli.md) covers options, schema and
[complete examples](docs/cli.md#complete-examples). Use `--command=-TEXT` when
the command text begins with `-`; the attached form is required. From another
program, pass an argument array directly. The other dialects are
`--shell powershell` and `--shell cmd`.

Exit status is 0 for a report, `--help` or `--version`, 2 for usage or input
validation errors, and 1 for runtime I/O, encoding or conversion failures.
Coverage does not change the status: `complete`, `partial` and `opaque` all
exit 0. Check the status before reading stdout. Diagnostics go to stderr and
omit caller-supplied values. Inputs and reports may still contain secrets from
commands, operands, expressions, hostnames and nested scripts; prefer stdin for
sensitive input to keep it out of argv.

CLI uses the built-in analyzer only and does not load YAML rules. YAML rules
are library-only: pass the `shell-cassandra-ops-yaml` registry to
`shell-cassandra-shell`'s `analyze_ops_with`. The `shell-cassandra-cli` package
version is 0.1.0-alpha.2 (`shell-cassandra --version`), independent of the JSON
`schema_version` (2 by default, 1 with `--verbose`). CLI is an alpha developer preview; see the
[CLI release notes](docs/cli-release-notes.md) for platform status and
resource limits, and [analysis limits](docs/design/shell-operations.md#limitations)
for engine behavior.

## Use from Rust

This is a source checkout. The API may change. For a Rust application next
to a directory named `shell-cassandra`, add this path dependency to its
`Cargo.toml`. Adjust the directory name if you cloned elsewhere.

```toml
[dependencies]
shell-cassandra-shell = { path = "../shell-cassandra/crates/shell" }
```

```rust
use shell_cassandra_shell::{analyze_ops, Coverage, OpKind, Paths, Shell, TargetPath};

fn main() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let report = analyze_ops("cat input.txt > output.txt", Shell::Posix, &paths);

    assert_eq!(report.coverage, Coverage::Complete);
    assert!(report.ops.iter().any(|op| {
        op.op == OpKind::Write && op.target == TargetPath::Exact("/work/output.txt".into())
    }));
}
```

`Paths::new` takes the working directory, home and workspace roots.
The built-in analyzer resolves paths from this context without inspecting
the host filesystem or reading environment variables.

## Interpret a report

Read each operation's `executor`, `target` and `certainty` together. A target
may be a path, glob, directory tree, dynamic expression or unbounded set.
Inspect `unknown_units` for commands the analyzer could not model.

| `coverage` | What it tells you |
| --- | --- |
| `Complete` | The analyzer handled the parsed units. Dynamic paths can remain. |
| `Partial` | Some units or syntax remain unresolved. The extracted operations are still available. |
| `Opaque` | A parse limit, dynamic program name or unbounded effect prevents a bounded account. |

**Keep permission checks separate.** Even a complete report can miss an
effect or attribute a path incorrectly. Runtime expansion, symlinks, shell
startup files and program-specific behavior can change the outcome.
See [analysis limits](docs/design/shell-operations.md#limitations).

## Workspace

| Crate | Purpose |
| --- | --- |
| [shell-cassandra-cli](docs/cli.md) | JSON and text CLI wrapping the built-in analyzer |
| [shell-cassandra-shell](crates/shell/README.md) | POSIX shell, PowerShell and cmd analysis, redirects, directory changes, selected Git reads and one SSH hop |
| [shell-cassandra-core](crates/core/README.md) | POSIX and Windows path handling and glob matching |
| [shell-cassandra-code](crates/code/README.md) | Inline Python, JavaScript, Ruby and Perl analysis |
| [shell-cassandra-ops-yaml](extensions/shell-ops-yaml/README.md) | Optional declarative rules for additional commands |

The shell crate enables `inline`, `ruby` and `perl` by default. Disable default
features to omit the code reader. To add rules, pass a `CommandRuleExt`
implementation to `analyze_ops_with`. The YAML registry is one implementation.

## Development

```sh
cargo test --workspace --all-features --locked
cargo doc --workspace --all-features --no-deps --locked
```

To inspect the engine directly, run the probe example from the checkout:

```sh
cargo run --locked -q -p shell-cassandra-shell --example probe -- \
  --shell posix --cwd /work --command "ssh build 'cat /srv/status' > status.txt"
```

Add `--verbose` after the `--` separator to see parsed commands. The paths
and host can be fictional.

See the [contribution guide](CONTRIBUTING.md) for additional checks and
[security policy](SECURITY.md) for responsible reporting.

## Origin and license

Shell Cassandra is an independent derivative of
[Camilo Azula's milo-guards](https://github.com/camiloazula/milo-guards).
It replaces the guard verdict API with file-operation reports.
See [NOTICE](NOTICE) for attribution and the upstream revision.

Shell Cassandra's original contributions are available under the
[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE). This source-available
license excludes Anthropic and the other parties defined in Section 2.

Code inherited from milo-guards remains available under either the
[MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE).
