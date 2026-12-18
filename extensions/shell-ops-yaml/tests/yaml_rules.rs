//! Integration tests for `shell-cassandra-ops-yaml` declarative rule engine.

use std::path::PathBuf;

use shell_cassandra_ops_yaml::schema::LoadError;
use shell_cassandra_ops_yaml::{RegistryConfig, YamlRuleRegistry};
use shell_cassandra_shell::{
    analyze_ops_with, Certainty, Coverage, Executor, FileOp, OpKind, Paths, Shell, TargetPath,
};

fn paths() -> Paths {
    Paths::new("/work/app", "/home/me", ["/work/app"])
}

fn has_op(ops: &[FileOp], kind: OpKind, target: &TargetPath, certainty: Certainty) -> bool {
    ops.iter()
        .any(|op| op.op == kind && op.target == *target && op.certainty == certainty)
}

#[test]
fn ssh_reuses_bundled_rules_in_the_remote_directory() {
    let reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    let report = analyze_ops_with(
        "ssh build 'cd /srv && clang -o app main.c' > log; ssh other 'clang -o out src.c'",
        Shell::Posix,
        &paths(),
        &reg,
    );
    assert_eq!(report.coverage, Coverage::Complete, "{report:?}");
    let build = Executor::Ssh {
        host: "build".into(),
        user: None,
        port: None,
    };
    let other = Executor::Ssh {
        host: "other".into(),
        user: None,
        port: None,
    };
    for op in &report.ops {
        if let Some(index) = op.source_unit {
            assert_eq!(op.executor, report.units[index].executor);
        }
    }
    assert!(report.ops.iter().any(|op| op.executor == build
        && op.op == OpKind::Write
        && op.target == TargetPath::Exact("/srv/app".into())));
    assert!(report.ops.iter().any(|op| op.executor == other
        && op.op == OpKind::Read
        && matches!(&op.target, TargetPath::Dynamic {raw, cwd: None} if raw == "src.c")));
    assert!(report.ops.iter().any(|op| op.executor == Executor::Local
        && op.target == TargetPath::Exact("/work/app/log".into())));
}

#[test]
fn ssh_yaml_includes_possible_reads_and_writes_only_when_cd_can_fail_and_continue() {
    let reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    for (separator, count) in [(";", 4), (" &&", 2)] {
        let command = format!("ssh build 'cd /srv{separator} clang -o app main.c'");
        let report = analyze_ops_with(&command, Shell::Posix, &paths(), &reg);
        let clang = report
            .units
            .iter()
            .find(|unit| unit.program == "clang")
            .unwrap();
        let ops: Vec<_> = report
            .ops
            .iter()
            .filter(|op| op.source_unit == Some(clang.unit_index))
            .collect();
        assert_eq!(ops.len(), count, "{report:?}");
        assert!(ops.iter().all(|op| op.executor == clang.executor));
        for (kind, name) in [(OpKind::Read, "main.c"), (OpKind::Write, "app")] {
            assert!(has_op(
                &report.ops,
                kind,
                &TargetPath::Exact(PathBuf::from("/srv").join(name)),
                Certainty::Exact
            ));
            assert_eq!(
                has_op(
                    &report.ops,
                    kind,
                    &TargetPath::Dynamic {
                        raw: name.into(),
                        cwd: None
                    },
                    Certainty::Possible
                ),
                separator == ";"
            );
        }
    }
}

#[test]
fn yaml_fallback_preserves_relative_bases_and_deduplicates_absolute_operands() {
    let reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    let report = analyze_ops_with(
        "ssh build 'cd sub; clang -o /bin/app main.c'",
        Shell::Posix,
        &paths(),
        &reg,
    );
    assert!(has_op(
        &report.ops,
        OpKind::Read,
        &TargetPath::Dynamic {
            raw: "sub/main.c".into(),
            cwd: None
        },
        Certainty::Exact
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Read,
        &TargetPath::Dynamic {
            raw: "main.c".into(),
            cwd: None
        },
        Certainty::Possible
    ));
    let writes: Vec<_> = report
        .ops
        .iter()
        .filter(|op| op.op == OpKind::Write)
        .collect();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].certainty, Certainty::Exact);
    let local = analyze_ops_with("cd /srv; clang -o app main.c", Shell::Posix, &paths(), &reg);
    assert!(has_op(
        &local.ops,
        OpKind::Write,
        &TargetPath::Exact("/work/app/app".into()),
        Certainty::Possible
    ));
}

#[test]
fn ssh_rule_cannot_hide_an_unparsed_second_hop() {
    let reg = YamlRuleRegistry::from_yaml_str(
        "rules:\n- id: client\n  match: {commands: [ssh]}\n  ops: [{kind: read, extract: {type: fixed, paths: [/config]}}]",
        RegistryConfig::default(),
    ).unwrap();
    let report = analyze_ops_with("ssh a 'ssh b cat /file'", Shell::Posix, &paths(), &reg);
    assert_eq!(report.coverage, Coverage::Partial);
    assert_eq!(report.unknown_units.len(), 1);
    assert_eq!(report.ops.len(), 1);
    assert_eq!(report.ops[0].target, TargetPath::Exact("/config".into()));
    assert_eq!(
        report.ops[0].executor,
        report.units[report.unknown_units[0].unit_index].executor
    );
}

#[test]
fn clang_extracts_output_depfile_and_source_reads_without_include_dir() {
    let reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    let report = analyze_ops_with(
        "sudo clang -I include -MF build/app.d -o build/app src/main.c src/util.c",
        Shell::Posix,
        &paths(),
        &reg,
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/build/app")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/build/app.d")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/src/main.c")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/src/util.c")),
        Certainty::Exact,
    ));
    // `-I include` is a valued short option and must not be mistaken for a positional source file.
    assert!(!report.ops.iter().any(|op| {
        matches!(&op.target, TargetPath::Exact(p) if p == &PathBuf::from("/work/app/include"))
    }));
}

#[test]
fn ffmpeg_extracts_inputs_and_last_positional_output() {
    let reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    let report = analyze_ops_with(
        "cd media && ffmpeg -i raw.mov -c:v libx264 -b:v 2M out.mp4",
        Shell::Posix,
        &paths(),
        &reg,
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(
        &report.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/media/raw.mov")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/media/out.mp4")),
        Certainty::Exact,
    ));
}

#[test]
fn prettier_flag_branching_and_conservative_unknown_flag() {
    let reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();

    let write_report = analyze_ops_with("prettier -w src", Shell::Posix, &paths(), &reg);
    assert!(has_op(
        &write_report.ops,
        OpKind::Write,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/src"),
            follows_links: false,
        },
        Certainty::Exact,
    ));
    assert!(!write_report.ops.iter().any(|op| op.op == OpKind::Read));

    let check_report = analyze_ops_with("prettier --check src", Shell::Posix, &paths(), &reg);
    assert!(has_op(
        &check_report.ops,
        OpKind::Read,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/src"),
            follows_links: false,
        },
        Certainty::Exact,
    ));
    assert!(!check_report.ops.iter().any(|op| op.op == OpKind::Write));

    // Unknown flag `"$FLAG"` might be `-w`: emits Possible Write alongside Exact Read!
    let dyn_report = analyze_ops_with(r#"prettier "$FLAG" src"#, Shell::Posix, &paths(), &reg);
    assert!(has_op(
        &dyn_report.ops,
        OpKind::Write,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/src"),
            follows_links: false,
        },
        Certainty::Possible,
    ));
}

#[test]
fn npm_install_fixed_conventions_and_cargo_opaque() {
    let reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();

    let npm = analyze_ops_with("npm install", Shell::Posix, &paths(), &reg);
    assert_eq!(npm.coverage, Coverage::Complete);
    assert!(has_op(
        &npm.ops,
        OpKind::Read,
        &TargetPath::Exact(PathBuf::from("/work/app/package.json")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &npm.ops,
        OpKind::Write,
        &TargetPath::Tree {
            root: PathBuf::from("/work/app/node_modules"),
            follows_links: false,
        },
        Certainty::Possible,
    ));

    let cargo = analyze_ops_with("cargo build", Shell::Posix, &paths(), &reg);
    assert_eq!(cargo.coverage, Coverage::Partial);
    assert_eq!(cargo.unknown_units.len(), 1);
    assert!(cargo.unknown_units[0].reason.contains("build tool"));
}

#[test]
fn overlay_rules_and_monotonic_safety_validation() {
    let mut reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    let custom = r#"
version: 1
rules:
  - id: internal.dbtool.wipe
    mode: fallback
    match:
      commands: ["dbtool"]
      subcommands: ["wipe"]
    ops:
      - kind: delete
        extract:
          type: positional
          skip: 1
"#;
    reg.extend_from_yaml_str(custom).expect("overlay valid");
    let report = analyze_ops_with("dbtool wipe data/main.db", Shell::Posix, &paths(), &reg);
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(has_op(
        &report.ops,
        OpKind::Delete,
        &TargetPath::Exact(PathBuf::from("/work/app/data/main.db")),
        Certainty::Exact,
    ));

    // Attempting `mode: override` with default config (allow_override = false) fails fast.
    let bad_override = r#"
version: 1
rules:
  - id: weaken.rm
    mode: override
    match:
      commands: ["rm"]
    ops:
      - kind: read
        extract: { type: positional }
"#;
    let err = YamlRuleRegistry::from_yaml_str(bad_override, RegistryConfig::default()).unwrap_err();
    assert!(matches!(err, LoadError::InvalidRule { rule_id, .. } if rule_id == "weaken.rm"));

    // Duplicate rule id fails fast.
    let dup = reg.extend_from_yaml_str(custom).unwrap_err();
    assert!(
        matches!(dup, LoadError::InvalidRule { rule_id, .. } if rule_id == "internal.dbtool.wipe")
    );
}

#[test]
fn macos_xattr_write_print_delete_and_list() {
    let reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    let report = analyze_ops_with(
        "xattr -w com.example.k val f1.txt && xattr -p com.example.k f2.txt && xattr -d com.example.k f3.txt && xattr f4.txt",
        Shell::Posix,
        &paths(),
        &reg,
    );
    assert_eq!(report.coverage, Coverage::Complete);
    assert!(report.unknown_units.is_empty());
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/f1.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::ListOrStat,
        &TargetPath::Exact(PathBuf::from("/work/app/f2.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::Write,
        &TargetPath::Exact(PathBuf::from("/work/app/f3.txt")),
        Certainty::Exact,
    ));
    assert!(has_op(
        &report.ops,
        OpKind::ListOrStat,
        &TargetPath::Exact(PathBuf::from("/work/app/f4.txt")),
        Certainty::Exact,
    ));
}

#[test]
fn a_matched_rule_does_not_hide_an_opaque_rule() {
    let mut reg = YamlRuleRegistry::default_builtin(RegistryConfig::default()).unwrap();
    reg.extend_from_yaml_str(
        r#"
version: 1
rules:
  - id: test.cargo.read
    mode: fallback
    match:
      commands: ["cargo"]
    ops:
      - kind: read
        extract: { type: positional }
"#,
    )
    .expect("overlay valid");
    let report = analyze_ops_with("cargo build", Shell::Posix, &paths(), &reg);
    assert_eq!(report.coverage, Coverage::Partial);
    assert!(report.ops.is_empty());
    assert_eq!(report.unknown_units.len(), 1);
    assert!(report.unknown_units[0].reason.contains("build tool"));
}
