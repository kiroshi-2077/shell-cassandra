<!-- Modified for Shell Cassandra from milo-guards. See NOTICE. -->

# shell-cassandra-shell

Statically reads a shell command line (POSIX shell, PowerShell or cmd) and
reports the file operations it would perform. It is the shell analyzer of
[Shell Cassandra](../../README.md).

```rust
use shell_cassandra_shell::{analyze_ops, Coverage, OpKind, Paths, Shell, TargetPath};

let paths = Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"]);
let report = analyze_ops("cat input > out", Shell::Posix, &paths);

assert_eq!(report.coverage, Coverage::Complete);
assert!(report.ops.iter().any(|op| op.op == OpKind::Read
    && op.target == TargetPath::Exact("/home/me/work/repo/input".into())));
assert!(report.ops.iter().any(|op| op.op == OpKind::Write
    && op.target == TargetPath::Exact("/home/me/work/repo/out".into())));
```

`analyze_ops` returns an `OpsReport`: the extracted `ops`, the parsed `units`,
the `unknown_units` whose file effect could not be enumerated, the count of
`non_file_ops`, and a `Coverage` (`Opaque`, `Partial`, or `Complete`). A
`Coverage::Complete` report still has to be checked for path accuracy; it does
not say the command is safe.

`analyze_ops_with` also runs a caller-provided `CommandRuleExt` for each unit.
The trait offers `ArgView`, `PathNormalizer`, `UnitView`, `FileOp`, and
`RuleMode` (`Fallback`, `Append`, `Override`) for that purpose.

Both entry points analyze one SSH hop. Check `FileOp.executor` and
`UnitView.executor` to distinguish local operations from the requested SSH
destination. The remote command is parsed as POSIX shell text. Remote
relative paths stay dynamic until an absolute working directory is known.
A second SSH hop is reported in `unknown_units`.

The analyzer reads POSIX shells, PowerShell and cmd with tree-sitter, unwraps
wrappers (`sudo`, `env`, `xargs`, `find -exec`), follows nested shells, tracks
`cd`, and optionally reads the Python, JavaScript, Ruby and Perl an interpreter
is given inline (`shell-cassandra-code`). The `inline`, `ruby` and `perl` features
are on by default; with inline off, inline code is not read and the unit is
unknown.

It touches neither the filesystem nor the environment: paths are resolved
against the `Paths` the caller passes. Git support is read-only: the read
subcommands listed in `effect::git::opts` are extracted with their effective
`-C` folder; other Git subcommands stay `unknown_units`.

The report model, coverage, extension boundary and Git scope are described in
[File operations](../../docs/design/shell-operations.md).

## Use from a sibling checkout named `shell-cassandra`

```toml
[dependencies]
shell-cassandra-shell = { path = "../shell-cassandra/crates/shell" }
```

## License

Shell Cassandra's original contributions are licensed under
[MITNC-1.0](../../LICENSE). See [NOTICE](../../NOTICE) for upstream terms.
