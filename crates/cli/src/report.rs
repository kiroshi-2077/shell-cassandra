//! Adapter boundary between the engine, the v1 data model and UTF-8 output.

use std::path::Path;

use shell_cassandra_shell::{
    ArgView, Certainty, Coverage, Executor, FileOp, OpKind, OpsReport, Paths, Shell, TargetPath,
    UnitView, UnknownUnit,
};

use crate::error::CliError;
use crate::v1::{self, Report, SCHEMA_VERSION};

/// The only engine entry point for this command.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the scaffold keeps analysis fallible at the CLI boundary"
)]
pub(crate) fn analyze(command: &str, shell: Shell, paths: &Paths) -> Result<OpsReport, CliError> {
    Ok(shell_cassandra_shell::analyze_ops(command, shell, paths))
}

/// Convert the final merged report without reordering or reinterpreting it.
pub(crate) fn convert(report: &OpsReport) -> Result<Report<'_>, CliError> {
    Ok(Report {
        schema_version: SCHEMA_VERSION,
        coverage: convert_coverage(report.coverage)?,
        operations: report
            .ops
            .iter()
            .map(convert_operation)
            .collect::<Result<_, _>>()?,
        units: report
            .units
            .iter()
            .map(convert_unit)
            .collect::<Result<_, _>>()?,
        unknown_units: report
            .unknown_units
            .iter()
            .map(convert_unknown_unit)
            .collect(),
        non_file_ops: report.non_file_ops,
    })
}

/// Buffer one JSON object and its terminating LF before touching stdout.
pub(crate) fn encode(report: &Report<'_>, pretty: bool) -> Result<Vec<u8>, CliError> {
    let mut bytes = if pretty {
        serde_json::to_vec_pretty(report)
    } else {
        serde_json::to_vec(report)
    }
    .map_err(|_| CliError::Runtime("could not encode JSON report"))?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn convert_coverage(coverage: Coverage) -> Result<v1::Coverage, CliError> {
    match coverage {
        Coverage::Complete => Ok(v1::Coverage::Complete),
        Coverage::Partial => Ok(v1::Coverage::Partial),
        Coverage::Opaque => Ok(v1::Coverage::Opaque),
        _ => Err(CliError::Runtime("unsupported coverage in report")),
    }
}

fn convert_op_kind(op: OpKind) -> Result<v1::OpKind, CliError> {
    match op {
        OpKind::Read => Ok(v1::OpKind::Read),
        OpKind::ListOrStat => Ok(v1::OpKind::ListOrStat),
        OpKind::Write => Ok(v1::OpKind::Write),
        OpKind::CreateDir => Ok(v1::OpKind::CreateDir),
        OpKind::Delete => Ok(v1::OpKind::Delete),
        OpKind::MoveSource => Ok(v1::OpKind::MoveSource),
        OpKind::LinkTarget => Ok(v1::OpKind::LinkTarget),
        OpKind::ChmodOrChown => Ok(v1::OpKind::ChmodOrChown),
        _ => Err(CliError::Runtime("unsupported operation kind in report")),
    }
}

fn convert_certainty(certainty: Certainty) -> v1::Certainty {
    match certainty {
        Certainty::Possible => v1::Certainty::Possible,
        Certainty::Exact => v1::Certainty::Exact,
    }
}

fn convert_shell(shell: Shell) -> Result<v1::Dialect, CliError> {
    match shell {
        Shell::Posix => Ok(v1::Dialect::Posix),
        Shell::PowerShell => Ok(v1::Dialect::PowerShell),
        Shell::Cmd => Ok(v1::Dialect::Cmd),
        _ => Err(CliError::Runtime("unsupported shell in report")),
    }
}

fn convert_executor(executor: &Executor) -> Result<v1::Executor<'_>, CliError> {
    match executor {
        Executor::Local => Ok(v1::Executor::Local),
        Executor::Ssh { host, user, port } => Ok(v1::Executor::Ssh {
            host: host.as_ref(),
            user: user.as_deref(),
            port: *port,
        }),
        Executor::Unknown => Ok(v1::Executor::Unknown),
        _ => Err(CliError::Runtime("unsupported executor in report")),
    }
}

fn path_text(path: &Path) -> Result<&str, CliError> {
    path.to_str().ok_or(CliError::Runtime(
        "report contains a path that is not valid UTF-8",
    ))
}

fn convert_target(target: &TargetPath) -> Result<v1::TargetPath<'_>, CliError> {
    match target {
        TargetPath::Exact(path) => Ok(v1::TargetPath::Exact {
            path: path_text(path)?,
        }),
        TargetPath::Glob {
            base,
            pattern,
            recursive,
        } => Ok(v1::TargetPath::Glob {
            base: path_text(base)?,
            pattern,
            recursive: *recursive,
        }),
        TargetPath::Tree {
            root,
            follows_links,
        } => Ok(v1::TargetPath::Tree {
            root: path_text(root)?,
            follows_links: *follows_links,
        }),
        TargetPath::Dynamic { raw, cwd } => Ok(v1::TargetPath::Dynamic {
            raw,
            cwd: cwd.as_deref().map(path_text).transpose()?,
        }),
        TargetPath::Unbounded { reason } => Ok(v1::TargetPath::Unbounded { reason }),
        _ => Err(CliError::Runtime("unsupported target path in report")),
    }
}

fn convert_arg(arg: &ArgView) -> Result<v1::ArgView<'_>, CliError> {
    match arg {
        ArgView::Known(text) => Ok(v1::ArgView::Known { text }),
        ArgView::Unknown(text) => Ok(v1::ArgView::Unknown { text }),
        ArgView::Template(text) => Ok(v1::ArgView::Template { text }),
        ArgView::Input => Ok(v1::ArgView::Input),
        ArgView::Null => Ok(v1::ArgView::Null),
        _ => Err(CliError::Runtime("unsupported argument view in report")),
    }
}

fn convert_operation(op: &FileOp) -> Result<v1::Operation<'_>, CliError> {
    Ok(v1::Operation {
        executor: convert_executor(&op.executor)?,
        op: convert_op_kind(op.op)?,
        target: convert_target(&op.target)?,
        certainty: convert_certainty(op.certainty),
        source_unit: op.source_unit,
        raw_arg: &op.raw_arg,
    })
}

fn convert_unit(unit: &UnitView) -> Result<v1::Unit<'_>, CliError> {
    Ok(v1::Unit {
        executor: convert_executor(&unit.executor)?,
        unit_index: unit.unit_index,
        shell: convert_shell(unit.shell)?,
        program: &unit.program,
        key: unit.key.as_deref(),
        args: unit
            .args
            .iter()
            .map(convert_arg)
            .collect::<Result<_, _>>()?,
        dir: unit.dir.as_ref().map(convert_arg).transpose()?,
        other_dirs: unit
            .other_dirs
            .iter()
            .map(|dir| dir.as_ref().map(convert_arg).transpose())
            .collect::<Result<_, _>>()?,
        wrappers: &unit.wrappers,
        stage: unit.stage.as_ref().map(|stage| v1::PipelineStage {
            pipeline: stage.pipeline,
            index: stage.index,
        }),
        handled_by_builtin: unit.handled_by_builtin,
    })
}

fn convert_unknown_unit(unknown: &UnknownUnit) -> v1::UnknownUnit<'_> {
    v1::UnknownUnit {
        unit_index: unknown.unit_index,
        program: &unknown.program,
        key: unknown.key.as_deref(),
        reason: &unknown.reason,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn every_coverage_maps_to_a_wire_name() {
        let cases = [
            (Coverage::Complete, "complete"),
            (Coverage::Partial, "partial"),
            (Coverage::Opaque, "opaque"),
        ];
        for (coverage, expected) in cases {
            let converted = convert_coverage(coverage).unwrap();
            assert_eq!(
                serde_json::to_string(&converted).unwrap(),
                format!("\"{expected}\"")
            );
        }
    }

    #[test]
    fn every_operation_kind_maps_to_a_wire_name() {
        let cases = [
            (OpKind::Read, "read"),
            (OpKind::ListOrStat, "list_or_stat"),
            (OpKind::Write, "write"),
            (OpKind::CreateDir, "create_dir"),
            (OpKind::Delete, "delete"),
            (OpKind::MoveSource, "move_source"),
            (OpKind::LinkTarget, "link_target"),
            (OpKind::ChmodOrChown, "chmod_or_chown"),
        ];
        for (kind, expected) in cases {
            let converted = convert_op_kind(kind).unwrap();
            assert_eq!(
                serde_json::to_string(&converted).unwrap(),
                format!("\"{expected}\"")
            );
        }
    }

    #[test]
    fn every_certainty_maps_to_a_wire_name() {
        let cases = [
            (Certainty::Possible, "possible"),
            (Certainty::Exact, "exact"),
        ];
        for (certainty, expected) in cases {
            let converted = convert_certainty(certainty);
            assert_eq!(
                serde_json::to_string(&converted).unwrap(),
                format!("\"{expected}\"")
            );
        }
    }

    #[test]
    fn every_shell_maps_to_a_wire_dialect() {
        let cases = [
            (Shell::Posix, "posix"),
            (Shell::PowerShell, "powershell"),
            (Shell::Cmd, "cmd"),
        ];
        for (shell, expected) in cases {
            let converted = convert_shell(shell).unwrap();
            assert_eq!(
                serde_json::to_string(&converted).unwrap(),
                format!("\"{expected}\"")
            );
        }
    }

    #[test]
    fn every_executor_maps_to_wire_form() {
        let converted = convert_executor(&Executor::Local).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({"type": "local"})
        );

        let converted = convert_executor(&Executor::Unknown).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({"type": "unknown"})
        );

        let ssh = Executor::Ssh {
            host: "build".into(),
            user: Some("dev".into()),
            port: Some(2222),
        };
        let converted = convert_executor(&ssh).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({"type": "ssh", "host": "build", "user": "dev", "port": 2222})
        );

        let bare = Executor::Ssh {
            host: "build".into(),
            user: None,
            port: None,
        };
        let converted = convert_executor(&bare).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({"type": "ssh", "host": "build", "user": null, "port": null})
        );
    }

    #[test]
    fn every_target_variant_maps_without_losing_fields() {
        let exact = TargetPath::Exact(PathBuf::from("/work/../input"));
        let converted = convert_target(&exact).unwrap();
        // Deliberately out of wire order: JSON object key order is irrelevant.
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({"path": "/work/../input", "type": "exact"})
        );

        let glob = TargetPath::Glob {
            base: PathBuf::from("/work/src"),
            pattern: "**/*.rs".to_owned(),
            recursive: true,
        };
        let converted = convert_target(&glob).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({
                "type": "glob",
                "base": "/work/src",
                "pattern": "**/*.rs",
                "recursive": true
            })
        );

        let tree = TargetPath::Tree {
            root: PathBuf::from("/work/tmp"),
            follows_links: true,
        };
        let converted = convert_target(&tree).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({
                "type": "tree",
                "root": "/work/tmp",
                "follows_links": true
            })
        );

        let dynamic = TargetPath::Dynamic {
            raw: "$HOME".to_owned(),
            cwd: Some(PathBuf::from("/work")),
        };
        let converted = convert_target(&dynamic).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({"type": "dynamic", "raw": "$HOME", "cwd": "/work"})
        );

        let dynamic = TargetPath::Dynamic {
            raw: "config".to_owned(),
            cwd: None,
        };
        let converted = convert_target(&dynamic).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({"type": "dynamic", "raw": "config", "cwd": null})
        );

        let unbounded = TargetPath::Unbounded {
            reason: "archive extraction".to_owned(),
        };
        let converted = convert_target(&unbounded).unwrap();
        assert_eq!(
            serde_json::to_value(&converted).unwrap(),
            serde_json::json!({"type": "unbounded", "reason": "archive extraction"})
        );
    }

    #[test]
    fn every_argument_variant_keeps_its_tag_and_text() {
        let cases = [
            (
                ArgView::Known("value".to_owned()),
                serde_json::json!({"type": "known", "text": "value"}),
            ),
            (
                ArgView::Unknown("$X".to_owned()),
                serde_json::json!({"type": "unknown", "text": "$X"}),
            ),
            (
                ArgView::Template("a\"$X\"".to_owned()),
                serde_json::json!({"type": "template", "text": "a\"$X\""}),
            ),
            (ArgView::Input, serde_json::json!({"type": "input"})),
            (ArgView::Null, serde_json::json!({"type": "null"})),
        ];
        for (view, expected) in cases {
            let converted = convert_arg(&view).unwrap();
            assert_eq!(serde_json::to_value(&converted).unwrap(), expected);
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_are_rejected_without_exposing_them() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let path = PathBuf::from(OsStr::from_bytes(b"/work/\xff"));
        for target in [
            TargetPath::Exact(path.clone()),
            TargetPath::Glob {
                base: path.clone(),
                pattern: "*".to_owned(),
                recursive: false,
            },
            TargetPath::Tree {
                root: path.clone(),
                follows_links: false,
            },
            TargetPath::Dynamic {
                raw: "x".to_owned(),
                cwd: Some(path),
            },
        ] {
            let Err(error) = convert_target(&target) else {
                panic!("a non-UTF-8 path was represented");
            };
            assert!(matches!(
                error,
                CliError::Runtime("report contains a path that is not valid UTF-8")
            ));
            assert!(!error.to_string().contains('\u{fffd}'));
        }
    }

    fn example_report() -> OpsReport {
        let paths = Paths::new("/work", "/home/local", ["/work"]);
        shell_cassandra_shell::analyze_ops("cat input.txt > output.txt", Shell::Posix, &paths)
    }

    #[test]
    fn encode_terminates_with_exactly_one_line_feed() {
        let report = example_report();
        let model = convert(&report).unwrap();
        let compact = encode(&model, false).unwrap();
        assert!(compact.ends_with(b"\n"));
        assert!(!compact.ends_with(b"\n\n"));
        assert!(serde_json::from_slice::<serde_json::Value>(&compact).is_ok());
        let pretty = encode(&model, true).unwrap();
        assert!(pretty.ends_with(b"\n"));
        assert!(!pretty.ends_with(b"\n\n"));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&compact).unwrap(),
            serde_json::from_slice::<serde_json::Value>(&pretty).unwrap()
        );
    }

    #[test]
    fn encode_preserves_utf8_as_utf8() {
        let paths = Paths::new("/work", "/home/local", ["/work"]);
        let report =
            shell_cassandra_shell::analyze_ops("cat 'café 日本.txt'", Shell::Posix, &paths);
        let model = convert(&report).unwrap();
        let bytes = encode(&model, false).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value["operations"][0]["target"]["path"],
            serde_json::Value::String("/work/café 日本.txt".to_owned())
        );
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("café 日本.txt"));
    }
}
