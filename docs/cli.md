# Shell Cassandra CLI

**Status.** Implemented as an alpha developer preview. Argument parsing, context
construction, input validation, static analysis, report conversion and UTF-8
output are covered by the unit tests in `crates/cli/src` and the black-box
suites in `crates/cli/tests`. The examples below are compared with real output
in those tests.

## Invoke the binary

Tagged previews publish prebuilt archives and `SHA256SUMS` for macOS arm64,
Linux x86_64 and Windows x86_64; see the [release notes](cli-release-notes.md).
For a source checkout, build with `cargo build --locked -p shell-cassandra-cli`.
Use `target/debug/shell-cassandra` from the checkout or put the binary on your
PATH.

```sh
shell-cassandra analyze --shell posix --cwd /work --command "cat input.txt > output.txt"
printf '%s' 'cat input.txt > output.txt' | shell-cassandra analyze --shell posix --cwd /work --stdin
```

Pass an argument array directly when calling from another program. Shell Cassandra
never executes the text, contacts hosts, loads SSH configuration or inspects
the named files. An enclosing shell can still expand unquoted input before
Shell Cassandra receives it. Use a pipe for sensitive input to keep it out of argv.
Treat reports as sensitive too. Arguments, raw operands, expressions, hostnames
and nested scripts can contain secrets or even whole commands. The protocol adds
no copy of the input command. Diagnostics omit caller-supplied values.

| Option after `analyze` | Default and meaning |
| --- | --- |
| `--shell NAME` | `posix`. Exactly `posix`, `powershell` or `cmd`, case-sensitive. |
| `--cwd DIR` | `/work`, the starting local directory. |
| `--home DIR` | `/home/local` for home expansion. |
| `--workspace DIR` | Repeat to supply roots in order. If omitted use only the effective cwd. Explicit roots replace that default. |
| `--command TEXT` | One argv value. Use `--command=-text` for a leading dash. Does not read stdin. |
| `--stdin` | Read one command through EOF. The caller must close the pipe. |
| `--pretty` | Indent either JSON format. |
| `--verbose` | Emit the original full schema 1 JSON report. |
| `--human` | Print text. Incompatible with both JSON flags. |
| `--help`, `--version` | Also available at the root. Print text to stdout and exit 0 without analysis. |

Exactly one input source is required. Only `--workspace` may repeat. Missing
values, unknown options, invalid dialects, conflicting inputs and invalid UTF-8
are usage errors. Directory arguments are nonblank UTF-8 strings passed verbatim
to `Paths::new`. Supply absolute paths in the target environment's spelling
for meaningful results. There is no host-specific absolute-path check, tilde
expansion of options, normalization by the CLI or existence check. The defaults
match the [probe](../crates/shell/examples/probe.rs) across all dialects.
Workspace roots provide context only.

Both sources accept **1 through 65,536 UTF-8 bytes**, inclusive, matching the
current shell parser's top-level byte budget. Reject NUL, empty input and
Unicode-whitespace-only input. Count all bytes, including CR and LF.
Preserve leading and trailing whitespace, internal newlines and the final
newline. Do not strip a BOM or split lines. Stop and reject as soon as byte
65,537 arrives, even before EOF. OS argv limits may be lower. Syntax or
internal analysis limits on accepted text are reported through coverage.

## Resource bounds and preview status

The CLI is an alpha developer preview for trusted input. The 65,536-byte
budget above limits command text only: `--cwd`, `--home` and `--workspace`
values are not counted, and the report has no output-size or memory cap. Path
context and SSH host names are repeated in every operation, so a small command
can produce a report many times larger than its input. The CLI encodes the
whole report in memory before writing it.

Do not pass untrusted input to the CLI until a defined and enforced resource budget
exists. Callers should apply process memory, CPU and wall-clock limits and
bound report size while reading. See [report size and resource
bounds](cli-resource-bounds.md) for measurements at 2,000 operations and
isolation guidance; [preview release notes](cli-release-notes.md) list platform
status and known limits.

## Process contract

| Exit | stdout | stderr |
| --- | --- | --- |
| 0 | One UTF-8 JSON object followed by LF, or LF-terminated text with `--human`. Help and version are text exceptions. | Empty |
| 2 | Empty | Argument or input validation diagnostic |
| 1 | Empty before writing starts | Runtime diagnostic for I/O, read, unsupported conversion or encoding failures |

Encode before writing. A failed write or flush can leave a prefix on stdout.
Always check status before consuming output. Never infer coverage from status.
`complete`, `partial` and `opaque` all succeed. The CLI supplies no risk score,
permission check or policy decision. See [analysis limits](design/shell-operations.md#limitations).

## Default output (schema 2)

The two commands above produce this summary with `--pretty`:

```json
{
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
}
```

The three top-level fields above are required. When present, `unknown_units`
lists unrecognized or incompletely analyzed program names in engine order.
Use `--verbose` for reasons, source references, raw arguments, the unit table
and the count of non-file operations. Existing schema 1 consumers upgrading
from alpha.1 should add `--verbose`.

Each operation includes `op` and exactly one of `path` (exact path) or
`target` (schema 1 glob, tree, dynamic or unbounded object). Missing
`executor` means local. SSH and unknown executors retain their schema 1
objects. Missing `certainty` means exact. A possible operation carries
`"certainty": "possible"` even when its path is exact.

## Terminal output

With `--human` the same example prints:

```text
READ    /work/input.txt
WRITE   /work/output.txt
```

Operation lines in mixed or remote reports carry the execution location.
Incomplete coverage, unknown or incomplete commands, possible effects and
non-exact targets are marked explicitly. Unknown or incomplete units are listed
by program name only; use JSON for automation and `--verbose` for details such
as reasons and unit metadata.

## Schema 1 (`--verbose`)

The [Serde model](../crates/cli/src/v1.rs) defines the wire fields. All listed
keys are required for their object or selected variant. `?` below allows JSON
`null`. Lists are arrays, empty as `[]`, never null. Counts and indices are
nonnegative JSON integers. Paths are UTF-8 strings preserving engine spelling,
including `..` and Windows separators. No lossy conversion or Debug formatting.
Object key order has no meaning. Preserve array order and duplicates.

| Top-level key | Value |
| --- | --- |
| `schema_version` | Integer `1`, independent of the binary version. |
| `coverage` | `complete` for handled units, `partial` for incomplete extraction, `opaque` for opaque syntax, dynamic programs or unbounded effects. Even complete reports may have dynamic paths. |
| `operations` | Array of the final `OpsReport.ops`, including redirects. |
| `units` | Array of merged command units, local first followed by remote groups. |
| `unknown_units` | Array of incomplete units, each with `unit_index`, `program` (string), `key` (string?) and `reason` (string). Look up the executor through `units[unit_index]`. |
| `non_file_ops` | Count of skipped non-file effects, for example redirects to `/dev/null`. |

Each operation carries `executor`, `op`, `target`, `certainty`, `source_unit`
(integer?) and `raw_arg` (string, the reported operand or unbounded reason).
`op` is one of `read`, `list_or_stat`, `write`, `create_dir`, `delete`,
`move_source`, `link_target` or `chmod_or_chown`. `certainty` is `possible`
or `exact` and describes the attempt independently of path resolution.
`source_unit` indexes `units` from zero. Redirects have a null reference
and retain their own executor.

Tagged objects use a string `type` plus only the payload keys below.

| Object | `type` | Payload |
| --- | --- | --- |
| Target | `exact` | `path`, one concrete path |
| Target | `glob` | `base`, relative `pattern` (strings), `recursive` (boolean) |
| Target | `tree` | `root` (string), `follows_links` (boolean) |
| Target | `dynamic` | `raw` (unresolved expression), `cwd` (string?). Never synthesize `path`. An SSH-relative prefix can appear in `raw` while `raw_arg` preserves the operand. |
| Target | `unbounded` | `reason` (string) |
| Executor | `local`, `unknown` | None |
| Executor | `ssh` | `host` (string, possibly an alias), `user` (string?), `port` (integer? in 0–65535). Only explicit user and port values. |
| Argument | `known`, `unknown`, `template` | `text` (string), respectively literal value, unresolved value or mixed source including quotes |
| Argument | `input`, `null` | None. Pipeline input and PowerShell `$null` are tagged objects. |

Each unit has these fields.

| Field | Meaning |
| --- | --- |
| `unit_index` | Zero-based array position. Use final indices after SSH merging. |
| `executor`, `shell` | Executor object and grammar string using the CLI dialect names. |
| `program`, `key` | Unwrapped program word and normalized name (string?). |
| `args`, `wrappers` | Array of argument objects and array of stripped wrapper strings. |
| `dir` | Argument object? A JSON null means the executor's start directory, which can be unknown over SSH. |
| `other_dirs` | Array of alternative directories, each with the same null convention. Keep null entries. |
| `stage` | Object with one-based `pipeline` and zero-based `index`, or `null` when the engine reports no pipeline for that unit. The key is always present in every dialect. A PowerShell command without `|` may still carry a stage object, while some synthesized PowerShell units are `null`; do not infer the source text's pipeline syntax from this field. |
| `handled_by_builtin` | Boolean indicating built-in recognition of file semantics. |

### Compatibility

Use explicit snake_case names. Readers should ignore additional object keys,
reject unsupported schema versions and treat unknown enum values as unsupported.
Schema 1 may gain additive fields. Changing meanings, removing keys, altering
types or adding enum values requires a version bump. When the engine gains
a variant without a wire mapping, fail conversion with exit 1 and no JSON.
Never silently drop it or repurpose `unknown`. Review new struct fields at
engine upgrades. Human-readable reasons are opaque strings, not stable codes.

## Complete examples

Add `--verbose --pretty` to either invocation above to reproduce this report.

```json
{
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
}
```

For `ssh -p 2222 dev@build 'cat config | oddtool' > status.txt` the redirect
is local. The remote working directory is unknown, and the second pipeline
stage explains the partial coverage.

```json
{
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
}
```
