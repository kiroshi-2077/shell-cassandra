# shell-cassandra-ops-yaml

Extend [Shell Cassandra](../../README.md) with rules for compilers, formatters
and other commands. The [bundled YAML](rules/default.yaml) is loaded only
when you create a registry and pass it to `analyze_ops_with`.

```toml
[dependencies]
shell-cassandra-shell = { path = "../shell-cassandra/crates/shell" }
shell-cassandra-ops-yaml = { path = "../shell-cassandra/extensions/shell-ops-yaml" }
```

```rust
use shell_cassandra_ops_yaml::{RegistryConfig, YamlRuleRegistry};
use shell_cassandra_shell::{analyze_ops_with, OpKind, Paths, Shell};

fn main() -> Result<(), shell_cassandra_ops_yaml::schema::LoadError> {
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

Shell Cassandra's original contributions are licensed under
[MITNC-1.0](../../LICENSE). See [NOTICE](../../NOTICE) for upstream terms.
