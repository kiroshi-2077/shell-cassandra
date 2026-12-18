# shellscope-ops-yaml

Extend [Shellscope](../../README.md) with rules for compilers, formatters
and other commands. The [bundled YAML](rules/default.yaml) is loaded only
when you create a registry and pass it to `analyze_ops_with`.

```toml
[dependencies]
shellscope-shell = { path = "../shellscope-public/crates/shell" }
shellscope-ops-yaml = { path = "../shellscope-public/extensions/shell-ops-yaml" }
```

```rust
use shellscope_ops_yaml::{RegistryConfig, YamlRuleRegistry};
use shellscope_shell::{analyze_ops_with, OpKind, Paths, Shell};

fn main() -> Result<(), shellscope_ops_yaml::schema::LoadError> {
    let registry = YamlRuleRegistry::default_builtin(RegistryConfig::default())?;
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let report = analyze_ops_with("clang -o app main.c", Shell::Posix, &paths, &registry);
    assert!(report.ops.iter().any(|op| op.op == OpKind::Write && op.raw_arg == "app"));
    Ok(())
}
```

Reuse the registry across commands. File and directory loaders perform I/O.
Overrides are disabled by default. See the [rule model](../../docs/design/shell-operations.md#yaml-rules)
and [example log reader](examples/analyze_jsonl.rs). The example assumes a
synthetic home directory of `/home/me` and prints input data.

Licensed under [MIT](../../LICENSE-MIT) or [Apache-2.0](../../LICENSE-APACHE).
