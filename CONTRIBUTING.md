# Contributing to Shell Cassandra

## Reproduce a report

Describe the shell dialect, command, working directory, home and workspace
roots. Include the expected operation, target, executor and coverage, plus
the observed report. Use synthetic paths and redacted inputs. Follow the
[security policy](SECURITY.md) for sensitive findings.

```sh
cargo run --locked -q -p shell-cassandra-shell --example probe -- \
  --shell posix --cwd /work --verbose --command 'cat input.txt > output.txt'
```

## Make a change

- Keep parsing deterministic. The analyzer takes all path context from its
  caller. Keep I/O in examples and external rule loaders.
- Add a regression test in the affected crate. Cover the expected operation
  and a nearby case where it should be absent or uncertain. Check that
  redirects, executors and unresolved units survive rule merging.
- For existing `.cases` suites in `core` and `code`, follow the neighboring
  examples. Put the expectations before ` | ` and the input after it.
  Use `\n` for a newline and `\\` for a literal backslash. Lines starting
  with `#` are comments.
- Update the [report documentation](docs/design/shell-operations.md) when
  changing public behavior. Include a short description and test results
  with the change.

## Check the workspace

Use rustup with [the pinned toolchain](rust-toolchain.toml) and a C compiler.
Run these commands from the repository root in a POSIX shell, or use
`just verify` if you already have `just`.

```sh
cargo fmt --all --check
cargo lint
cargo test --workspace --all-features --locked
cargo test -p shell-cassandra-shell --no-default-features --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --locked
```

The [Cargo alias](.cargo/config.toml) runs Clippy with warnings denied.
To exercise timing and stack limits in an optimized build, run
`just timing` or the following command. The peak memory check requires
Linux procfs. Memory and timing tests are skipped in debug builds.

```sh
cargo test --release --locked --all-features -p shell-cassandra-code \
  --test timing --test memory --test stack -- --show-output
```

Optional checks include `just deny` with cargo-deny and `just coverage` with
cargo-llvm-cov and the matching llvm-tools-preview component.

## Licensing

Unless explicitly stated otherwise, you offer your original contributions
under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE). Preserve
[upstream attribution](NOTICE) and all third-party license notices.
