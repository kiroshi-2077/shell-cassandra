//! Validate overlays, error recovery and the compiled option definitions.
use std::fs;

use shell_cassandra_ops_yaml::{schema::LoadError, RegistryConfig, YamlRuleRegistry};
use shell_cassandra_shell::{
    analyze_ops_with, Coverage, OpKind, OpsReport, Paths, Shell, TargetPath,
};

const RULE: &str = "
- id: demo
  match: {commands: [demotool]}
  ops: [{kind: write, extract: {type: positional}}]
";

fn analyze(registry: &YamlRuleRegistry, command: &str) -> OpsReport {
    let paths = Paths::new("/work", "/home", ["/work"]);
    analyze_ops_with(command, Shell::Posix, &paths, registry)
}

#[test]
fn duplicate_in_batch_does_not_register_a_partial_overlay() {
    let mut registry = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    let before = registry.len();
    let err = registry
        .extend_from_yaml_str(&format!("rules:{RULE}{RULE}"))
        .unwrap_err();
    assert!(matches!(err, LoadError::InvalidRule { rule_id, .. } if rule_id == "demo"));
    assert_eq!(registry.len(), before);
    assert!(analyze(&registry, "demotool out").ops.is_empty());
    assert_eq!(analyze(&registry, "clang -o app a.c").ops.len(), 2);
    registry
        .extend_from_yaml_str(&format!("rules:{RULE}"))
        .unwrap();
    assert_eq!(analyze(&registry, "demotool out").ops[0].op, OpKind::Write);
}

#[test]
fn failed_compilation_leaves_no_ids_or_commands() {
    let mut registry = YamlRuleRegistry::empty(RegistryConfig::default());
    let bad = RULE
        .replace("demo", "bad")
        .replace("positional", "positional, filter_glob: ['[']");
    let err = registry
        .extend_from_yaml_str(&format!("rules:{RULE}{bad}"))
        .unwrap_err();
    assert!(matches!(err, LoadError::Glob { .. }));
    assert!(registry.is_empty());
    registry
        .extend_from_yaml_str(&format!("rules:{RULE}"))
        .unwrap();
}

#[test]
fn directory_load_is_atomic_across_files_and_retryable() {
    let dir = std::env::temp_dir().join(format!("shell-cassandra-yaml-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let first = dir.join("01.YML");
    let second = dir.join("02.yaml");
    let ignored = dir.join("03.txt");
    fs::write(&first, format!("rules:{RULE}")).unwrap();
    fs::write(&second, "version: 99").unwrap();
    fs::write(&ignored, "invalid: true").unwrap();
    let mut registry = YamlRuleRegistry::empty(RegistryConfig::default());
    let invalid = registry.extend_from_dir(&dir);
    let after_invalid = registry.len();
    fs::write(&second, format!("rules:{RULE}")).unwrap();
    let duplicate = registry.extend_from_dir(&dir);
    let after_duplicate = registry.len();
    fs::write(&second, format!("rules:{}", RULE.replace("demo", "other"))).unwrap();
    let retry = registry.extend_from_dir(&dir);
    fs::remove_dir_all(&dir).unwrap();
    assert!(matches!(invalid, Err(LoadError::InvalidRule{rule_id, ..}) if rule_id == "<file>"));
    assert_eq!(after_invalid, 0);
    assert!(matches!(duplicate, Err(LoadError::InvalidRule{rule_id, ..}) if rule_id == "demo"));
    assert_eq!(after_duplicate, 0);
    retry.unwrap();
    assert_eq!(registry.len(), 2);
    assert_eq!(analyze(&registry, "othertool out").ops.len(), 1);
}

#[test]
fn blank_command_names_are_rejected_even_among_valid_names() {
    let doc = format!("rules:{}", RULE.replace("demotool", "demotool, '  '"));
    assert!(matches!(
        YamlRuleRegistry::from_yaml_str(&doc, RegistryConfig::default()),
        Err(LoadError::InvalidRule { .. })
    ));
}

#[test]
fn unknown_recursive_conditions_are_not_ignored() {
    let doc = format!(
        "rules:{}",
        RULE.replace(
            "kind: write",
            "kind: write, recursive: {if_any_flag: [-r], if_all_flags: [-a]}"
        )
    );
    assert!(matches!(
        YamlRuleRegistry::from_yaml_str(&doc, RegistryConfig::default()),
        Err(LoadError::Yaml(_))
    ));
}

#[test]
fn compiler_output_flag_forms_agree() {
    let registry = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    for command in [
        "clang -o app src.c",
        "clang --output=app src.c",
        "clang --output app src.c",
    ] {
        let report = analyze(&registry, command);
        assert_eq!(report.coverage, Coverage::Complete);
        assert!(
            report
                .ops
                .iter()
                .any(|op| op.op == OpKind::Write
                    && op.target == TargetPath::Exact("/work/app".into())),
            "{command}: {report:?}"
        );
    }
}

#[test]
fn extracted_options_consume_values_and_preserve_other_options() {
    let doc = r"
rules:
- id: render
  match: {commands: [render]}
  options: {valued_short: I, valued_long: [--config]}
  ops:
    - kind: write
      extract: {type: flag_value, short: [o], long: [--out, -MF]}
    - kind: read
      extract: {type: positional}
";
    let registry = YamlRuleRegistry::from_yaml_str(doc, RegistryConfig::default()).unwrap();
    let report = analyze(
        &registry,
        "render -I inc --config cfg -o a --out b -MF c src",
    );
    assert_eq!(report.ops.len(), 4, "{report:?}");
    for output in ["a", "b", "c"] {
        assert!(report
            .ops
            .iter()
            .any(|op| op.op == OpKind::Write && op.raw_arg == output));
    }
    assert!(report
        .ops
        .iter()
        .any(|op| op.op == OpKind::Read && op.raw_arg == "src"));
}

#[test]
fn flag_predicates_distinguish_missing_possible_and_forbidden() {
    let doc = r"
rules:
- id: sync
  match:
    commands: [savesync]
    all_flags: [-a, -b]
    any_flag: [-w, --write]
    none_flag: [--dry-run]
  ops: [{kind: write, extract: {type: fixed, paths: [out]}}]
";
    let reg = YamlRuleRegistry::from_yaml_str(doc, RegistryConfig::default()).unwrap();
    assert!(analyze(&reg, "savesync -aw").ops.is_empty());
    assert!(analyze(&reg, "savesync -ab -- -w").ops.is_empty());
    assert!(analyze(&reg, "savesync -abw --dry-run $flag")
        .ops
        .is_empty());
    assert_eq!(
        analyze(&reg, "savesync -ab --write").ops[0].certainty,
        shell_cassandra_shell::Certainty::Exact
    );
    assert_eq!(
        analyze(&reg, "savesync -a $flag").ops[0].certainty,
        shell_cassandra_shell::Certainty::Possible
    );
}
