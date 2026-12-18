//! Run `shell-cassandra-shell` + `shell-cassandra-ops-yaml` against a JSONL log of tool calls.
//!
//! Usage:
//! ```sh
//! cargo run --manifest-path extensions/shell-ops-yaml/Cargo.toml \
//!   --example analyze_jsonl -- /path/to/calls.jsonl [extra_rules.yaml ...]
//! ```

use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs;
use std::path::Path;

use serde_json::Value;
use shell_cassandra_ops_yaml::{RegistryConfig, YamlRuleRegistry};
use shell_cassandra_shell::{
    analyze_ops_with, Certainty, Coverage, OpKind, Paths, Shell, TargetPath,
};

fn format_target(target: &TargetPath) -> String {
    match target {
        TargetPath::Exact(path) => format!("Exact({})", path.display()),
        TargetPath::Glob {
            base,
            pattern,
            recursive,
        } => format!("Glob({}/{pattern}, rec={recursive})", base.display()),
        TargetPath::Tree {
            root,
            follows_links,
        } => format!("Tree({}, follow={follows_links})", root.display()),
        TargetPath::Dynamic { raw, cwd } => match cwd {
            Some(dir) => format!("Dynamic({raw:?} @ {})", dir.display()),
            None => format!("Dynamic({raw:?})"),
        },
        TargetPath::Unbounded { reason } => format!("Unbounded({reason})"),
        other => format!("{other:?}"),
    }
}

fn format_op_kind(kind: OpKind) -> &'static str {
    match kind {
        OpKind::Read => "Read",
        OpKind::ListOrStat => "ListOrStat",
        OpKind::Write => "Write",
        OpKind::CreateDir => "CreateDir",
        OpKind::Delete => "Delete",
        OpKind::MoveSource => "MoveSource",
        OpKind::LinkTarget => "LinkTarget",
        OpKind::ChmodOrChown => "ChmodOrChown",
        _ => "Other",
    }
}

fn resolve_cwd(entry: &Value, default_root: &str) -> String {
    if let Some(cwd) = entry
        .pointer("/result/meta/cwd")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return cwd.to_string();
    }
    if let Some(workdir) = entry
        .pointer("/arguments/workdir")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        let joined = Path::new(default_root).join(workdir);
        return joined.to_string_lossy().into_owned();
    }
    default_root.to_string()
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let Some(jsonl_path) = args.next() else {
        eprintln!("Usage: analyze_jsonl <calls.jsonl> [extra_rules.yaml ...]");
        return Ok(());
    };

    let mut registry = YamlRuleRegistry::default_builtin(RegistryConfig::default())?;
    for extra in args {
        let path = Path::new(&extra);
        if path.is_dir() {
            registry.extend_from_dir(path)?;
        } else {
            registry.extend_from_file(path)?;
        }
    }

    let content = fs::read_to_string(&jsonl_path)?;
    let mut entries: Vec<Value> = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(line)
            .map_err(|err| format!("line {}: invalid JSON: {err}", idx + 1))?;
        entries.push(val);
    }

    let default_root = entries
        .iter()
        .find_map(|v| v.pointer("/result/meta/cwd").and_then(Value::as_str))
        .unwrap_or("/workspace")
        .to_string();

    let mut summary = Summary::default();

    for entry in &entries {
        if entry.get("tool").and_then(Value::as_str) != Some("bash") {
            continue;
        }
        let Some(command) = entry.pointer("/arguments/command").and_then(Value::as_str) else {
            continue;
        };
        analyze_entry(entry, command, &default_root, &registry, &mut summary);
    }

    summary.print();
    Ok(())
}

#[derive(Default)]
struct Summary {
    total_bash: usize,
    complete: usize,
    partial: usize,
    opaque: usize,
    op_counts: BTreeMap<&'static str, usize>,
    unknown_counts: BTreeMap<String, usize>,
}

impl Summary {
    fn print(&self) {
        println!("\n================ SUMMARY ================");
        println!("Total bash commands : {}", self.total_bash);
        println!("  Complete          : {}", self.complete);
        println!("  Partial           : {}", self.partial);
        println!("  Opaque            : {}", self.opaque);
        println!("Ops by kind:");
        for (kind, count) in &self.op_counts {
            println!("  {kind:<14}: {count}");
        }
        println!("Unknown units:");
        if self.unknown_counts.is_empty() {
            println!("  (none)");
        } else {
            for (label, count) in &self.unknown_counts {
                println!("  {count:>3}x  {label}");
            }
        }
    }
}

fn analyze_entry(
    entry: &Value,
    command: &str,
    default_root: &str,
    registry: &YamlRuleRegistry,
    summary: &mut Summary,
) {
    summary.total_bash += 1;
    let seq = entry.get("seq").and_then(Value::as_u64).unwrap_or(0);
    let desc = entry
        .pointer("/arguments/description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let cwd = resolve_cwd(entry, default_root);
    let paths = Paths::new(&cwd, "/home/me", [default_root]);

    let report = analyze_ops_with(command, Shell::Posix, &paths, registry);
    match report.coverage {
        Coverage::Complete => summary.complete += 1,
        Coverage::Partial => summary.partial += 1,
        Coverage::Opaque => summary.opaque += 1,
        _ => {}
    }

    let cmd_preview = command.lines().next().unwrap_or("");
    let multi = if command.lines().count() > 1 {
        " [multiline]"
    } else {
        ""
    };
    println!(
        "=== seq={seq} | {:?} | {desc} ===\n  cwd: {cwd}\n  cmd: {cmd_preview}{multi}",
        report.coverage
    );
    for op in &report.ops {
        let kind = format_op_kind(op.op);
        *summary.op_counts.entry(kind).or_insert(0) += 1;
        let cert = match op.certainty {
            Certainty::Exact => "Exact",
            Certainty::Possible => "Possible",
        };
        println!(
            "  [{kind:<12} {cert:<8}] {}  (executor={:?}, unit={:?}, raw={:?})",
            format_target(&op.target),
            op.executor,
            op.source_unit,
            op.raw_arg
        );
    }
    if report.non_file_ops > 0 {
        println!("  (non_file_ops={})", report.non_file_ops);
    }
    for unk in &report.unknown_units {
        let label = unk.key.clone().unwrap_or_else(|| unk.program.clone());
        *summary
            .unknown_counts
            .entry(format!("{label} :: {}", unk.reason))
            .or_insert(0) += 1;
        println!(
            "  [UNKNOWN unit={}, executor={:?}] program={:?} key={:?} reason={}",
            unk.unit_index, report.units[unk.unit_index].executor, unk.program, unk.key, unk.reason
        );
    }
}
