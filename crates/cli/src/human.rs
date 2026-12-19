//! Terminal output. Keep command-controlled text on one line.
use std::fmt::Write as _;

use crate::compact::{Destination, Summary};
use crate::v1::{Coverage, Executor, OpKind, TargetPath};

pub(crate) fn render(report: &Summary<'_>) -> Vec<u8> {
    let mut text = String::new();
    match report.coverage {
        Coverage::Complete => {}
        Coverage::Partial => text.push_str("Coverage: partial\n"),
        Coverage::Opaque => text.push_str("Coverage: opaque\n"),
    }
    let show_location = report
        .operations
        .iter()
        .any(|effect| effect.executor.is_some());
    for effect in &report.operations {
        let label = match effect.op {
            OpKind::Read => "READ",
            OpKind::ListOrStat => "LIST_OR_STAT",
            OpKind::Write => "WRITE",
            OpKind::CreateDir => "CREATE_DIR",
            OpKind::Delete => "DELETE",
            OpKind::MoveSource => "MOVE_SOURCE",
            OpKind::LinkTarget => "LINK_TARGET",
            OpKind::ChmodOrChown => "CHMOD_OR_CHOWN",
        };
        let _ = write!(text, "{label:<7} ");
        if show_location {
            text.push_str(&location(effect.executor));
            text.push_str("  ");
        }
        if effect.certainty.is_some() {
            text.push_str("[possible] ");
        }
        text.push_str(&describe(&effect.destination));
        text.push('\n');
    }
    if report.operations.is_empty() {
        text.push_str("No file operations predicted.\n");
    }
    for program in &report.unknown_units {
        let _ = writeln!(text, "Unknown or incomplete command: {}", word(program));
    }
    text.into_bytes()
}

fn location(executor: Option<&Executor<'_>>) -> String {
    match executor {
        None | Some(Executor::Local) => "local".into(),
        Some(Executor::Unknown) => "[unknown executor]".into(),
        Some(Executor::Ssh { host, user, port }) => {
            let login = user.map_or_else(String::new, |name| format!("{name}@"));
            let suffix = port.map_or_else(String::new, |number| format!(":{number}"));
            word(&format!("ssh://{login}{host}{suffix}"))
        }
    }
}

fn describe(destination: &Destination<'_>) -> String {
    let target = match destination {
        Destination::Exact { path } => return word(path),
        Destination::Other { target } => target,
    };
    match target {
        TargetPath::Exact { path } => word(path),
        TargetPath::Glob {
            base,
            pattern,
            recursive,
        } => {
            let kind = if *recursive { "recursive glob" } else { "glob" };
            format!("[{kind}] {} in {}", word(pattern), word(base))
        }
        TargetPath::Tree {
            root,
            follows_links,
        } => {
            let kind = if *follows_links {
                "tree, follows links"
            } else {
                "tree"
            };
            format!("[{kind}] {}", word(root))
        }
        TargetPath::Dynamic { raw, cwd } => {
            let dir = cwd.map_or_else(|| "unknown cwd".into(), word);
            format!("[dynamic] {} in {dir}", word(raw))
        }
        TargetPath::Unbounded { reason } => format!("[unbounded] {}", word(reason)),
    }
}

fn word(value: &str) -> String {
    if value.is_empty()
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"')
    {
        format!("{value:?}")
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compact::summarize;
    use crate::v1::{Certainty, Coverage, Executor, Operation, Report, TargetPath, UnknownUnit};

    fn local_operation(op: OpKind, target: TargetPath<'_>) -> Operation<'_> {
        Operation {
            executor: Executor::Local,
            op,
            target,
            certainty: Certainty::Exact,
            source_unit: None,
            raw_arg: "",
        }
    }

    fn report<'a>(
        coverage: Coverage,
        operations: Vec<Operation<'a>>,
        unknown_units: Vec<UnknownUnit<'a>>,
    ) -> Report<'a> {
        Report {
            schema_version: 1,
            coverage,
            operations,
            units: Vec::new(),
            unknown_units,
            non_file_ops: 0,
        }
    }

    fn render_report(report: &Report<'_>) -> String {
        String::from_utf8(render(&summarize(report))).expect("human output is UTF-8")
    }

    #[test]
    fn every_operation_kind_has_a_label() {
        let cases = [
            (OpKind::Read, "READ"),
            (OpKind::ListOrStat, "LIST_OR_STAT"),
            (OpKind::Write, "WRITE"),
            (OpKind::CreateDir, "CREATE_DIR"),
            (OpKind::Delete, "DELETE"),
            (OpKind::MoveSource, "MOVE_SOURCE"),
            (OpKind::LinkTarget, "LINK_TARGET"),
            (OpKind::ChmodOrChown, "CHMOD_OR_CHOWN"),
        ];
        for (kind, label) in cases {
            let report = report(
                Coverage::Complete,
                vec![local_operation(
                    kind,
                    TargetPath::Exact { path: "/work/item" },
                )],
                Vec::new(),
            );
            assert_eq!(
                render_report(&report),
                format!("{label:<7} /work/item\n"),
                "label for {label}"
            );
        }
    }

    #[test]
    fn every_target_shape_is_rendered_on_one_line() {
        let cases = [
            (
                TargetPath::Exact {
                    path: "/work/plain",
                },
                "/work/plain",
            ),
            (
                TargetPath::Glob {
                    base: "/work",
                    pattern: "*.txt",
                    recursive: false,
                },
                "[glob] *.txt in /work",
            ),
            (
                TargetPath::Glob {
                    base: "/work/src",
                    pattern: "**/*.rs",
                    recursive: true,
                },
                "[recursive glob] **/*.rs in /work/src",
            ),
            (
                TargetPath::Tree {
                    root: "/work/tmp",
                    follows_links: false,
                },
                "[tree] /work/tmp",
            ),
            (
                TargetPath::Tree {
                    root: "/work/tree",
                    follows_links: true,
                },
                "[tree, follows links] /work/tree",
            ),
            (
                TargetPath::Dynamic {
                    raw: "$HOME",
                    cwd: Some("/work"),
                },
                "[dynamic] $HOME in /work",
            ),
            (
                TargetPath::Dynamic {
                    raw: "config",
                    cwd: None,
                },
                "[dynamic] config in unknown cwd",
            ),
            (
                TargetPath::Unbounded {
                    reason: "archive extraction",
                },
                "[unbounded] \"archive extraction\"",
            ),
        ];
        for (target, expected) in cases {
            let report = report(
                Coverage::Complete,
                vec![local_operation(OpKind::Read, target)],
                Vec::new(),
            );
            assert_eq!(render_report(&report), format!("READ    {expected}\n"));
        }
    }

    #[test]
    fn coverage_empty_and_unknown_states_are_rendered() {
        let empty = report(Coverage::Complete, Vec::new(), Vec::new());
        assert_eq!(render_report(&empty), "No file operations predicted.\n");

        let unknown = report(
            Coverage::Opaque,
            Vec::new(),
            vec![
                UnknownUnit {
                    unit_index: 0,
                    program: "python3",
                    key: Some("python3"),
                    reason: "inline analysis is partial",
                },
                UnknownUnit {
                    unit_index: 1,
                    program: "oddtool",
                    key: None,
                    reason: "program is not recognized",
                },
            ],
        );
        assert_eq!(
            render_report(&unknown),
            "Coverage: opaque\n\
             No file operations predicted.\n\
             Unknown or incomplete command: python3\n\
             Unknown or incomplete command: oddtool\n"
        );
    }

    #[test]
    fn locations_and_possible_certainty_are_rendered() {
        let local = local_operation(OpKind::Read, TargetPath::Exact { path: "/work/a" });
        let mut remote = local_operation(OpKind::Read, TargetPath::Exact { path: "/etc/a" });
        remote.executor = Executor::Ssh {
            host: "build",
            user: None,
            port: None,
        };
        remote.certainty = Certainty::Possible;
        let mixed = report(Coverage::Partial, vec![local, remote], Vec::new());
        assert_eq!(
            render_report(&mixed),
            "Coverage: partial\n\
             READ    local  /work/a\n\
             READ    ssh://build  [possible] /etc/a\n"
        );

        let mut unknown = local_operation(OpKind::Read, TargetPath::Exact { path: "/work/u" });
        unknown.executor = Executor::Unknown;
        let report = report(Coverage::Complete, vec![unknown], Vec::new());
        assert_eq!(
            render_report(&report),
            "READ    [unknown executor]  /work/u\n"
        );
    }
}
