# CLI report size and resource bounds

**Status: alpha developer preview.** This note records report-size and memory
measurements and the CLI v1 resource policy. It does not change the
[CLI v1 contract](cli.md); the summary policy also appears in the
[release notes](cli-release-notes.md#resource-bounds).

## Policy

CLI v1 is an alpha developer preview. It imposes no output cap, no silent
truncation, no field removal and no coverage change, and no built-in memory or
time budget. The 65,536-byte limit is an input budget for command text only
([input.rs](../crates/cli/src/input.rs#L10-L11)); it is not a bound on report
size or process memory. Callers must isolate the process and use v1 with
trusted input only. Use with untrusted input requires a defined and enforced
resource budget first.

## Measurements

Each case passes the same 2,000 distinct numeric `cat` operands (`1` through
`2000`) as command text only, over `--stdin`. The CLI does not read, check or
create the named paths, and no real filesystem paths are involved. Output is
the default compact JSON plus its single trailing LF, without `--pretty`. The
long cwd is `/` followed by 2,047 `d/` segments and a final `d` (4,096 bytes);
the alias is 4,096 `a` characters.

Measured 2026-12-18 on macOS arm64 (`aarch64-apple-darwin`) with Rust 1.99.1,
for the v1 preview before the project was renamed from Shellscope to Shell
Cassandra, using the then-current `shellscope 0.4.0` binary. The rename changes
no report bytes: `shell-cassandra 0.4.0` reproduces the same outputs, and the
reproduction commands below use the new name. Each case ran five times and
produced byte-identical output. Peak RSS is the median `maximum resident set
size` that `/usr/bin/time -l` reported for the measured child process.

| Case | Synthetic context | Input command | Output JSON | Output / input | Ops | Coverage | Peak RSS (median) |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: |
| Short cwd | `--cwd /w` | 8,896 B | 334,961 B | 37.7x | 2,000 | `complete` | 7,454,720 B (7.11 MiB) |
| Long cwd | `--cwd` = 4,096-byte lexical path | 8,896 B | 8,522,961 B | 958.1x | 2,000 | `complete` | 38,060,032 B (36.30 MiB) |
| Long SSH alias | 4,096-byte alias in `ssh <alias> 'cat ...'` | 12,999 B | 8,626,313 B | 663.6x | 2,000 | `complete` | 16,465,920 B (15.70 MiB) |

The five-run RSS ranges were 7,421,952-7,471,104 B (short cwd),
37,945,344-38,092,800 B (long cwd) and 16,449,536-16,531,456 B (long SSH
alias). A one-operand `cat 1` control peaked at 4,603,904 B median, so much of
the short-cwd peak is fixed process overhead. The two long-context outputs are
130.05x and 131.63x the 65,536-byte input budget.

Validation: every output is UTF-8 and parses as JSON, and ends with exactly one
LF (`}\n`). `schema_version` is 1, `coverage` is `complete`, `unknown_units` is
`[]`, `non_file_ops` is 0, and `operations` has all 2,000 entries in order with
`raw_arg` `1`..`2000`, `op: "read"` and `certainty: "exact"`. Local targets are
exactly `<cwd>/<operand>`; SSH targets are
`{"type":"dynamic","raw":"<operand>","cwd":null}` with executor
`{"type":"ssh","host":"<alias>","user":null,"port":null}`. Unit counts are 1,
1 and 2. All timed runs exited 0; a plain run without `time` confirmed that the
binary's own stderr is empty. No truncation was observed.

The long-cwd target path (`cwd` + `/` + operand) occurs 2,000 times in the JSON
and accounts for 8,200,893 of the 8,522,961 bytes (96.2%). The SSH alias occurs
2,002 times (2,000 operation executors, the SSH unit executor and the `ssh`
argument) and accounts for 8,200,192 of 8,626,313 bytes (95.1%). The alias is a synthetic string, not a
resolvable host name; no lookup is performed. Exact byte counts depend on the
generated strings and are not protocol constants.

## Why the report can be much larger than the input

- The 64 KiB budget limits command text only. The `--cwd`, `--workspace` and
  `--home` values are passed verbatim and are not counted against it (only OS
  argv limits apply), and there is no CLI cap on the number of operations.
- Serialization repeats per-operation data: every operation carries its
  executor (including the SSH host string) and its target path. Long paths and
  host names are therefore copied once per operation. Units also include the
  operand list once.
- The same 8,896-byte command produced 25.4x more JSON with the 4 KiB cwd than
  with `/w`. Adding the 4,096-byte alias to the command yielded 8.63 MB from
  12,999 bytes. Report size is data-dependent and is not bounded by the 64 KiB
  input limit; longer context or more operations produce a larger report.
- The report is never trimmed: [encoding](../crates/cli/src/report.rs#L46-L56)
  serializes the whole object into memory before any stdout write. There is no
  output budget, truncation or coverage change.

## What the peak RSS does and does not measure

`/usr/bin/time -l` reports the child's whole-process `maximum resident set
size` (macOS reports `ru_maxrss` in bytes). It covers the whole process
lifetime: runtime pages, input, the engine `OpsReport`, the borrowed v1 view,
the complete JSON `Vec<u8>` built by `encode`, and allocator-retained memory.
The peak may occur at any stage.

- Not separately measurable: engine report memory, the JSON encode buffer and
  v1 conversion allocations. No allocator instrumentation was added and
  analysis was not split from encoding, so these cannot be separated from the
  whole-process peak.
- The encoded buffer contains exactly the output byte count including its
  trailing LF. Its `Vec` capacity may be larger, so output size is only a
  lower bound on that allocation, not a measurement of it.
- Peak memory is not output size: long cwd peaked at 38,060,032 B for
  8,522,961 B of JSON (4.47x); long SSH alias at 16,465,920 B for 8,626,313 B
  (1.91x). The engine stores each exact target as an owned `PathBuf` but an
  SSH host as `Arc<str>` ([model](../crates/shell/src/ops.rs#L112-L126),
  [executor](../crates/shell/src/ops.rs#L16-L23)), consistent with the long-cwd
  case carrying more engine memory; the peak still cannot be partitioned
  between report, encode buffer and baseline.

## Caller resource isolation

v1 is an alpha developer preview for trusted input. The caller must enforce
limits outside the CLI:

- Use a wall-clock timeout and CPU limit, an address-space/RSS limit (for
  example container/cgroup limits or `ulimit`) and an unprivileged user.
- Bound report size while reading and where it is stored (for example a
  bounded reader, a size-limited file or a quota). Do not load unbounded
  output into a long-lived process.
- Do not size memory from the 64 KiB input limit or from output size. Short
  runs are largely fixed overhead (`cat 1` peaked at 4.60 MB), while long cwd
  peaked at 4.47x its JSON size. Allow headroom for both the engine report and
  the encode buffer.
- Encoding completes before the first write, so closing the output pipe early
  does not prevent the full JSON buffer from being allocated. A memory limit
  and timeout are the effective safeguards.
- Bound command text and directory options yourself. The 64 KiB budget does
  not cover `--cwd`, `--workspace` or `--home`, and it is not a report-size
  bound.
- Treat input and report as sensitive: arguments, raw operands, host names and
  nested scripts appear in the report.

Untrusted input: do not run v1 on untrusted input until a defined and enforced
budget exists. That requires a policy for output size (including boundary
behaviour and `--pretty`) and an accounting for memory before encoding; neither
is implemented in v1.

## Reproduction

From the repository root on macOS, the inputs and timing can be reproduced
with:

```sh
cargo build --release -p shell-cassandra-cli --locked
python3 - <<'PY'
import json, re, statistics, subprocess

operands = " ".join(str(i) for i in range(1, 2001))   # 8,892 bytes
short_cwd = "/w"
long_cwd = "/" + "d/" * 2047 + "d"                       # 4,096 bytes
alias = "a" * 4096                                        # 4,096 bytes
cases = [
    ("short-cwd", short_cwd, "cat " + operands),
    ("long-cwd", long_cwd, "cat " + operands),
    ("long-ssh-alias", short_cwd, "ssh " + alias + " 'cat " + operands + "'"),
]
rss_re = re.compile(r"^\s*(\d+)\s+maximum resident set size\s*$", re.M)
for name, cwd, text in cases:
    command = text.encode()
    values = []
    for _ in range(5):
        run = subprocess.run(
            ["/usr/bin/time", "-l", "target/release/shell-cassandra", "analyze",
             "--shell", "posix", "--cwd", cwd, "--stdin"],
            input=command, capture_output=True, check=True)
        values.append(int(rss_re.search(run.stderr.decode()).group(1)))
    report = json.loads(run.stdout)
    print(name, len(command), len(run.stdout), len(report["operations"]),
          report["coverage"], values, statistics.median(values))
PY
```

The three generated commands are `cat <operands>` for the two cwd cases and
`ssh <alias> 'cat <operands>'` for the alias case, where `<operands>` is
`1 2 ... 2000`. `<operands>` is 8,892 bytes (`1`..`2000` plus 1,999 spaces),
so the local command is 8,896 bytes and the SSH command is 12,999 bytes.
