<!-- Modified for Shellscope from milo-guards. See NOTICE. -->

# shellscope-core

Shared path model and spelling helpers for the shellscope analyzers
([shellscope](../../README.md)).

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

## Use from a sibling checkout named `shellscope-public`

```toml
[dependencies]
shellscope-core = { path = "../shellscope-public/crates/core" }
```

## License

MIT or Apache-2.0, at your option
([LICENSE-MIT](../../LICENSE-MIT),
[LICENSE-APACHE](../../LICENSE-APACHE)).
