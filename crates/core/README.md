<!-- Modified for Shell Cassandra from milo-guards. See NOTICE. -->

# shell-cassandra-core

Shared path model and spelling helpers for the Shell Cassandra analyzers
([Shell Cassandra](../../README.md)).

- `Paths` carries the caller's working directory, home directory, workspace
  folders, drive mounts, an optional Windows home, and caller-resolved
  `Link`s. `Link`/`Links` describe a symbolic link or junction the caller
  knows.
- `Flavour`, `Spelling` and `Resolver` are the pure spelling-based path model:
  they say where a POSIX or Windows path lands against `Paths` without
  touching the host filesystem.
- `Place` and `SessionKind` classify non-file devices and PowerShell session
  drives.
- The `spelling` module exposes the spelling and glob helpers used by the
  analyzers.

It depends on nothing beyond `std` and does no I/O or environment reading.

## Use from a sibling checkout named `shell-cassandra`

```toml
[dependencies]
shell-cassandra-core = { path = "../shell-cassandra/crates/core" }
```

## License

Shell Cassandra's original contributions are licensed under
[MITNC-1.0](../../LICENSE). See [NOTICE](../../NOTICE) for upstream terms.
