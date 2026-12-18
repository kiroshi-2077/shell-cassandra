# Shellscope

[简体中文](README.zh-CN.md) · [Report format](docs/design/shell-operations.md) · [Contributing](CONTRIBUTING.md)

Shellscope is a Rust library that predicts which files a shell command may
read or change. Give it a command line, a shell dialect and a directory
context. It parses the text without running the command.

For example, `ssh build 'cat /srv/status' > status.txt` involves two machines.
From a working directory of `/work`, Shellscope reports both operations.

| Executor | Operation | Target |
| --- | --- | --- |
| SSH host `build` | Read | `/srv/status` |
| Local shell | Write | `/work/status.txt` |

This distinction lets a review UI show where data comes from and where it
will land. Shellscope does not connect to the host or check file contents.

## Try it locally

Use [rustup](https://rustup.rs/) and a C compiler for the tree-sitter grammars.
The repository pins Rust 1.99.1. Run this from the checkout in a POSIX shell.

```sh
cargo run --locked -q -p shellscope-shell --example probe -- \
  --shell posix --cwd /work --command "ssh build 'cat /srv/status' > status.txt"
```

The example prints the command and its report. The paths and host above
can be fictional. Add `--verbose` after the `--` separator to see parsed
commands. The other dialects are `--shell powershell` and `--shell cmd`.

## Use from Rust

This is a source checkout. The API may change. For a Rust application next
to a directory named `shellscope-public`, add this path dependency to its
`Cargo.toml`. Adjust the directory name if you cloned elsewhere.

```toml
[dependencies]
shellscope-shell = { path = "../shellscope-public/crates/shell" }
```

```rust
use shellscope_shell::{analyze_ops, Coverage, OpKind, Paths, Shell, TargetPath};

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
| [shellscope-shell](crates/shell/README.md) | POSIX shell, PowerShell and cmd analysis, redirects, directory changes, selected Git reads and one SSH hop |
| [shellscope-core](crates/core/README.md) | POSIX and Windows path handling and glob matching |
| [shellscope-code](crates/code/README.md) | Inline Python, JavaScript, Ruby and Perl analysis |
| [shellscope-ops-yaml](extensions/shell-ops-yaml/README.md) | Optional declarative rules for additional commands |

The shell crate enables `inline`, `ruby` and `perl` by default. Disable default
features to omit the code reader. To add rules, pass a `CommandRuleExt`
implementation to `analyze_ops_with`. The YAML registry is one implementation.

## Development

```sh
cargo test --workspace --all-features --locked
cargo doc --workspace --all-features --no-deps --locked
```

See the [contribution guide](CONTRIBUTING.md) for additional checks and
[security policy](SECURITY.md) for responsible reporting.

## Origin and license

Shellscope is an independent derivative of
[Camilo Azula's milo-guards](https://github.com/camiloazula/milo-guards).
It replaces the guard verdict API with file-operation reports.
See [NOTICE](NOTICE) for attribution and the upstream revision.

Choose either the [MIT License](LICENSE-MIT) or the
[Apache License, Version 2.0](LICENSE-APACHE).
