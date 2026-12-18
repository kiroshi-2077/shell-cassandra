# DPSK handoff for Shellscope CLI v1

> **Completion status.** Implemented on local `feature/cli`. All five pending
> functions are filled in and the acceptance coverage below lives in
> `crates/cli/tests` plus module tests. See the
> [completion record](#completion-record) for the changes, verification
> results and remaining engine limitations.

Start in the **shellscope-public** checkout on local `feature/cli`. The engine
base is `main` at `3b1e06973d0d581ea2c5e5e8b11011f454587662`. Start implementation
from the framework commit that added this file. Identify it even after later
commits with `git log -1 --diff-filter=A --format=%H -- docs/cli-handoff.md`.

## Read first

1. [CLI contract and complete examples](cli.md). The examples follow the
   existing [probe](../crates/shell/examples/probe.rs). The framework does
   not generate reports yet.
2. [Engine entry point](../crates/shell/src/lib.rs), [model](../crates/shell/src/ops.rs)
   and [analysis semantics](design/shell-operations.md). Use the final merged report.
3. [Entry point](../crates/cli/src/main.rs), [arguments](../crates/cli/src/args.rs),
   [errors](../crates/cli/src/error.rs) and [wire types](../crates/cli/src/v1.rs).
   The executable already handles clap, error routing, exit codes, stdout
   writes and flushes. Valid requests stop at the first pending step.

## Implementation checklist

Search `rg -F 'TODO(DPSK)' crates/cli`. Replace all five pending functions
and populate the test harness. Add private helpers as needed.

| Function | Required behavior |
| --- | --- |
| [`input::context`](../crates/cli/src/input.rs) | Map the three dialects explicitly to engine `Shell`. Reject blank directory values. Keep directory spelling, root order and duplicates. Substitute `[cwd]` only when no roots were supplied. Construct `Paths::new`. No environment, metadata, canonicalization or working directory changes. |
| [`input::read_command`](../crates/cli/src/input.rs) | Use the selected source only. For stdin, limit the reader to `MAX_COMMAND_BYTES + 1` before reading bytes to EOF. Validate byte length before UTF-8 decoding. Apply identical length, NUL and whitespace rules to argv and stdin. Use trimming only for the emptiness check. Preserve the original text. |
| [`report::analyze`](../crates/cli/src/report.rs) | Call `shellscope_shell::analyze_ops` once with the entire string, dialect and context. Return its report for every coverage. No separate parsing, extension registry, command execution or network access. |
| [`report::convert`](../crates/cli/src/report.rs) | Build `v1::Report` with `SCHEMA_VERSION`. Borrow text from the engine. Map every field and variant in the contract. Return a runtime error on unrepresentable data. |
| [`report::encode`](../crates/cli/src/report.rs) | Use `serde_json::to_vec` or `to_vec_pretty`, append exactly one LF, return the buffer. Map encoding errors to a fixed runtime diagnostic. Leave stdout to `run`. |

For conversion, split the adapter by engine type. Explicitly match `Coverage`,
`OpKind`, `Certainty`, `Shell`, `Executor`, `TargetPath` and `ArgView`. Use
fallible fallbacks for non-exhaustive enums. Preserve the real `Executor::Unknown`
variant. Convert paths with `Path::to_str` and reject failure. Preserve argument
variants directly, since `ArgView::text` collapses distinctions. Keep all
`FileOp`, `UnitView`, `PipelineStage` and `UnknownUnit` fields, including
nulls inside `other_dirs`. Copy final indices without filtering, sorting,
renumbering or deduplicating. No Debug strings or inferred remote defaults.

Use `CliError::Usage` for invalid options or input and `CliError::Runtime` for
read failures, unsupported conversion and encoding failures. Use fixed messages
without original values or raw parser errors. Keep `Output` for write and flush
failures. Remove `Pending` and its match arms once all five steps work.
Remove temporary `expect(dead_code)` attributes as items become used. The
workspace denies unfulfilled expectations under `cargo lint`. Update the
framework status in [cli.md](cli.md) when the implementation passes.

## Acceptance tests to add

Use [`tests/cli.rs`](../crates/cli/tests/cli.rs). Its `invoke` helper launches
only Cargo's executable, passes bytes, closes stdin and captures status and
both streams. There are no CLI test cases yet. Use synthetic input. Check JSON
as structured data, independently of object key order. Add focused module
tests for bounds, conversion helpers and I/O failures that are hard to induce
through the process.

- Check help and version at both levels, all dialects, default and explicit
  paths, home expansion, repeated workspace order and cwd fallback. Inspect
  `Paths` directly when the report cannot distinguish contexts.
- Exercise missing, duplicate and conflicting sources, unknown flags, invalid
  dialect, blank directories, leading dash via `--command=...`, empty/blank
  text, NUL and malformed UTF-8. Verify exit 2, empty stdout and a diagnostic
  without a synthetic secret, including malformed argv.
- Check 65,535, 65,536 and 65,537 bytes including multibyte boundaries for
  both sources. Use unit tests where OS argv limits interfere. Verify bounded
  reads, no stdin read for argv, EOF, CRLF, embedded and trailing newlines.
- Compare both complete examples with real output. Verify one JSON value,
  UTF-8 escaping, terminal LF, compact/pretty equality, empty stderr, exit 0
  for all three coverage levels, and no additional command field.
- Cover every operation kind, both certainties, all targets and arguments,
  wrappers, alternate directories including null, skipped non-file count,
  nullable keys, stage numbering and unknown units. Include nearby negative
  cases. Dynamic targets must lack `path`. Check SSH with and without explicit
  user/port, redirects and multiple merged unit references. Exercise reserved
  variants with wire fixtures if the engine cannot emit them.
- Inject read, write and flush errors. Check exit 1 and the absence of a
  fabricated report. Verify unsupported data fails before output where
  constructible. Check that command text cannot cause side effects, using
  a harmless sentinel in an isolated test directory.

## Scope and checks

Work in `crates/cli/src/`, `crates/cli/tests/` and the two CLI documents.
Keep the v1 contract stable. The current manifest already supplies the required
dependencies. Keep the engine crates, extensions, probe, root workspace settings
and lint policy unchanged. Record engine discrepancies separately. No new rules,
YAML options, policy decisions, batch mode, services, bindings or network analysis.
Keep work local. No push or release.

Use the pinned toolchain, retain Rust 1.90 compatibility and run these from
the checkout root. Report any ignored or unavailable checks separately.

```sh
cargo fmt --all --check
cargo check --workspace --all-targets --all-features --locked
cargo lint
cargo test -p shellscope-cli --locked
cargo test --workspace --all-features --locked
cargo test -p shellscope-shell --no-default-features --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --locked
```

## Completion record

Implemented on local `feature/cli` without changing the v1 JSON contract, the
engine crates, workspace lint policy, versions or CI configuration.

### Implementation

- `input::context` maps the three dialect names explicitly, rejects blank
  `--cwd`, `--home` and `--workspace` values while passing nonblank spelling on
  verbatim, keeps explicit workspace roots in order with duplicates, and falls
  back to `[cwd]` only when no root was supplied.
- `input::read_command` uses only the selected source. Stdin is read through
  `MAX_COMMAND_BYTES + 1` bytes before decoding; byte length, UTF-8, NUL and
  blank checks apply identically to argv and stdin, and the original text is
  preserved byte for byte.
- `report::analyze` delegates once to `shellscope_shell::analyze_ops`.
- `report::convert` explicitly maps every contract enum and field, borrows
  text from the engine, rejects non-UTF-8 paths and unknown non-exhaustive
  variants, and copies indices, order and duplicates unchanged.
- `report::encode` selects compact or pretty `serde_json` output, appends one
  LF, and maps encoding failures to a fixed runtime diagnostic.
- `CliError::Pending`, all `TODO(DPSK)` markers and the temporary
  `expect(dead_code)` attributes are removed. Usage errors exit 2; runtime,
  read, encoding and output failures exit 1.

### Tests

Unit tests (41) live in `crates/cli/src`: input bounds and multibyte
boundaries, bounded stdin reads, source selection, context construction, each
enum/target/argument conversion (including the reserved `Executor::Unknown`),
non-UTF-8 path rejection, JSON framing and escaping, and injected read, write
and flush failures.

Black-box suites under `crates/cli/tests` (113 tests):

| Suite | Tests | Focus |
| --- | --- | --- |
| `cli.rs` | 26 | arguments, sources, bounds, streams, exit codes, help/version, framing |
| `protocol.rs` | 28 | all wire kinds, targets, arguments, stages and indices; examples; escaping |
| `semantics.rs` | 30 | file operations, dialects, cd/globs/dynamic paths, inline scripts, SSH, coverage |
| `consistency.rs` | 13 | direct `analyze_ops` report vs CLI JSON over a 40-case corpus and hand-written values |
| `security.rs` | 16 | sentinel fixtures and traps: no execution, network or filesystem side effects |

`crates/cli/tests/common/mod.rs` holds the shared black-box harness (the
original `invoke` helper, now reused by every suite).

### Verification

All commands below were run from the checkout root and passed:

- `cargo fmt --all --check`
- `cargo check --workspace --all-targets --all-features --locked`
- `cargo lint`
- `cargo test -p shellscope-cli --locked` — 154 passed, 0 failed
- `cargo test --workspace --all-features --locked` — 617 passed, 0 failed,
  6 ignored (the pre-existing timing and memory tests)
- `cargo test -p shellscope-shell --no-default-features --locked` — 229 passed,
  0 failed
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --locked`
- `cargo build --release -p shellscope-cli --locked`; the release binary was
  run on both documented examples and on `--pretty`, `--stdin` and `--help`.

### Differences from the framework

- No wire or CLI behavior changes. Private conversion helpers
  `convert_certainty` and `convert_unknown_unit` are infallible because their
  engine types cannot represent unsupported values; all non-exhaustive engine
  enums keep explicit fallbacks.
- `report::analyze` keeps the scaffold's `Result` signature; a local
  `#[allow(clippy::unnecessary_wraps)]` records that the engine call itself is
  infallible.
- The shared `invoke` helper moved to `tests/common/mod.rs` so all suites can
  reuse it.
- Exact diagnostic wording was chosen here: the contract fixes the error
  classes, exit codes and streams, not the text.
- Test-only local lint allowances cover panicking helpers and the security
  suite's synthetic fixture I/O; workspace lint configuration is unchanged.

### Known engine limitations recorded by the tests (not CLI defects)

- PowerShell units always carry a `stage` object even outside a pipeline
  (`Get-Content $null` gives pipeline 1, index 0). `cli.md` now states this
  explicitly; the CLI reports the engine value unchanged.
- Quoted glob-looking operands (`cat 'file[1].txt'`) are classified as `glob`
  by the engine.
- Operation order is engine extraction order: reads and listings, then
  mutations, then redirects, with local groups before remote groups.
- `cp`, `mv` and `ln` also emit a Possible "destination is a directory" write.
- Inline interpreter classification has engine-specific shapes: deletes lower
  to a `tree` target and a synthetic `rm` unit, writes have a null
  `source_unit`, and `File.write` is Complete while other inline cases are
  Partial.
- `Executor::Unknown` is reserved: the engine never constructs it, so
  `{"type":"unknown"}` is covered by the conversion unit tests only.
- `--workspace` did not change any report target in the probed corpus; root
  order, duplicates and the `[cwd]` fallback are verified directly on `Paths`.
