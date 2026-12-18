# File operations

`shell-cassandra-shell` exposes a static report of the files a
shell line may read or change:

```rust
analyze_ops(command, shell, &paths) -> OpsReport
analyze_ops_with(command, shell, &paths, &dyn CommandRuleExt) -> OpsReport
```

`OpsReport.ops` is a list of `FileOp`s, each naming an `OpKind`, a
`TargetPath`, a `Certainty`, the unit that produced it (`source_unit`, or
`None` for a shell redirect), and its `raw_arg`. `OpsReport.units` carries the
parsed units, `OpsReport.non_file_ops` counts the non-file targets that were
skipped, and `OpsReport.unknown_units` says which units could not be read.
`OpsReport.coverage` is their overall reading:

- `Opaque` for an opaque parse flag, an unbounded target, or a dynamic
  program name;
- `Partial` when a unit is unknown or an unknown flag was seen;
- `Complete` otherwise.

`Complete` says the units were handled, not that the command is safe or that
every path is right.

## Where a report is built

- `analysis.rs` splits the line, runs built-in extraction, merges an optional
  `CommandRuleExt` (Fallback, Append, Override), collects remaining unknown
  units, deduplicates operations on `(op, target, source_unit)`, and computes
  coverage.
- `detect/` extracts the operation tables: `reads.rs` for reads and listings,
  `detect.rs` and its other child modules for mutations. `detect/collector.rs`
  records resolved targets and the per-unit `handled` state.
- `effect/` holds the option and operand semantics shared by `detect` and
  `launch`; `path/` and `targets.rs` turn a relative argument into a
  `TargetPath` against the caller's `Paths`.
- `ops.rs` is the public report, unit view, extension trait, and coverage
  model.

An extension sees a `UnitView` whose `dir` is an `ArgView`: a directory only
known when it runs stays `Unknown` or `Template`, so `PathNormalizer::resolve`
returns a dynamic target rather than a made-up exact path. `other_dirs` lists
the other folders the unit may run in (a failed `cd`, a loop entered again),
each a possible location.

## Single-hop SSH

Both entry points unpack a static `ssh [options] [user@]host command ...`.
The local shell expands its arguments first. The parser joins known remote
words with spaces and analyzes that text once as POSIX shell input, using
the same extension registry. A second SSH client stays in `unknown_units`,
as do interactive sessions, unavailable destinations and dynamic command
text. The aggregate remote text budget is 64 KiB per input line; exceeding
that budget in one invocation or across sibling calls marks coverage `Opaque`.

Read `FileOp.executor` and `UnitView.executor` before using a path. The client,
local shell expansions, local helper commands and outer redirects run on
`Executor::Local`. The command sent to the server uses
`Executor::Ssh { host, user, port }`. Only explicit login and port information
is reported. The first explicit value for each field wins, including a user
in the destination itself. An explicit `-o HostName=...` overrides the
destination alias (first wins, expanding `%h` and `%%`); a dynamic or invalid
`HostName` leaves the invocation unknown. A single quoted dynamic option value
such as `-i "$KEY"` leaves the following arguments available for analysis. A
value that could split into several arguments leaves the remote command
boundary uncertain while still scanning later client options for local helpers
and libraries. Bare `-` is treated as a positional operand, not an option flag.
Without `-o HostName=...`, the host may be an alias. The analyzer reads no SSH
config, performs no connection and makes no claim about the actual remote
identity. Client options such as `-i` and `-F` are consumed to locate the
command. The report does not enumerate SSH's own key, configuration or log file
I/O.

An omitted or explicit `SessionType=default` allows shell analysis, as does an
explicit first `RemoteCommand=none`. The analyzer skips remote shell expansion
for `none`, `subsystem` and unknown session types, or for an active or dynamic
`RemoteCommand`. It uses the first value of each helper setting and requires
explicit `PermitLocalCommand=yes` or `true` to expand `LocalCommand` (`no` and
`false` disable it). An unresolved permission for a configured command leaves
coverage incomplete. Native library providers (`-I`, `PKCS11Provider`,
`SecurityKeyProvider`, including dynamic settings, with `-I` overriding
`-o PKCS11Provider`) also degrade coverage to `Partial`. An active proxy jump
takes precedence over a later `ProxyCommand`. Print-only (`-G`, `-V`, `-Q`,
`-Z`) and multiplex control (`-O`) modes skip connection helpers and
`SSH_ASKPASS`. A tunnel (`-N`) can still use them.

For `ssh build 'cd /srv && cat config > /tmp/out' > /tmp/out`, the remote
read resolves to `/srv/config`. Both writes survive with different executors.
Without a known absolute working directory, relative operands produce
`TargetPath::Dynamic` with no working directory. After `cd a && echo 1 > x`,
the dynamic target retains `a/x` and `FileOp.raw_arg` retains `x`. Remote home paths also
stay dynamic. A complete report can contain dynamic targets.

The analyzer deduplicates each invocation independently. Local units come
first, then each remote group in client order. The merge rebases unit
references and pipeline numbers, sums non-file counts and keeps the least
complete coverage. An unknown unit's executor is available through
`report.units[unknown.unit_index].executor`. Extension callbacks see indices
within the current invocation and return operations in that same scope.

**Known SSH limitations.** Edge cases include helper
`ssh` being unpacked beyond one hop, `SmartcardDevice`/`SSH_SK_PROVIDER` not
degrading coverage, the 64 KiB budget counting shell-expansion variants,
locally expanded `~`/`$HOME`/globs being reinterpreted as remote paths,
unexpanded `%` tokens in `User` and helper commands, and old helper scanning
for `scp`/`sftp`/`slogin`. Treat that list as the known deviations from the
behavior described above.

## YAML rules

The workspace member `shell-cassandra-ops-yaml` implements `CommandRuleExt`.
File I/O and YAML dependencies stay in this crate. Load the bundled rules
once with `YamlRuleRegistry::default_builtin(RegistryConfig::default())?`
and pass `&registry` to `shell_cassandra_shell::analyze_ops_with` for each command.
The default configuration rejects override rules. `analyze_ops` uses only
the shell crate's built-in logic.

YAML rules resolve each operand against `unit.dir` and each entry in
`unit.other_dirs`. Alternative paths have `Certainty::Possible`. For example,
`cd /srv; clang -o app main.c` can read and write in the original directory
if the directory change fails. With `&&`, the compiler runs only on success.
Deduplication keeps the strongest certainty for identical targets.

Each `extend_from_*` call adds the entire batch or leaves the registry
unchanged. A directory forms one batch in filename order. IDs must be unique
both within that batch and across previously loaded rules.

A `flag_value` extractor declares which short and long options take values.
Use `options.valued_short` and `options.valued_long` for additional options
whose values should be skipped when collecting positional operands.
Run `cargo test --locked -p shell-cassandra-ops-yaml` to check the loader and rules.

## Git

Git support is deliberately read-only. The only supported subcommands are
those in `effect::git::opts`: `status`, `log`, `show`, `diff`, `blame`,
`rev-parse`, and `ls-files`. `effect::git::read` returns their file operands
(file-valued options, `--` paths, the two `diff --no-index` operands) and the
object paths of `show` (`REV:path`) and `blame` (the last operand).

`effect::git::invocation(unit)` chains each leading `-C` through
`path::within` from `unit.dir` and returns the subcommand and its arguments;
its `parse_globals` is the one option scanner, also called by `launch::git`.
Read targets are recorded under the effective directory by
`detect/reads.rs::collect_git_reads`. `launch::git` uses the same parser for
`git submodule foreach` and its option-launched commands.

There is no Git subcommand dispatcher. A Git subcommand absent from the read
table (for example `init`, `add`, `restore`, `rm`, `mv`, `commit`, `push`,
`clone`, or `checkout`) produces no operations and is left `handled = false`,
so it is reported in `unknown_units` and the report is `Partial`. Shell
redirects of a Git line are still recorded by the shell side at its own
directory. Git-specific environment and launch rules elsewhere in the crate
(for example the variables git reads or the commands its options run) remain
ordinary shell semantics and are outside this report's Git dispatch.

## Limitations

Use the report to guide review. Even with complete coverage, the analyzer
can miss effects or report a concrete path that differs from the one used
at runtime.

- Path resolution is lexical. Do not rely on `Paths::with_links` to resolve
  symlinks or junctions, or on a workspace prefix to establish containment.
- Loop variables, arithmetic, quoting, command substitutions in here-documents
  and directory changes in pipelines can produce inaccurate targets.
- Git work trees, pathspec magic and output options are only partly modeled.
  A read-oriented subcommand can also write output that is absent from the report.
- Shell providers, PowerShell simulation flags and interpreter-specific
  subprocess semantics can change the observed operation.
- See [single-hop SSH](#single-hop-ssh) for remote path and helper limitations.

## Tests

`crates/shell/tests/analysis.rs` holds the Git directory cases and the
extension boundary; `crates/shell/tests/ops.rs` holds operation-extraction
cases and the unknown-subcommand case.
