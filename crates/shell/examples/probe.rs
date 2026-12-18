//! Small developer probe for inspecting `OpsReport`s.
//!
//! ```sh
//! cargo run -p shell-cassandra-shell --example probe -- \
//!   --shell posix --cwd /work --home /home/local --workspace /work \
//!   --command 'cat input > out'
//! ```
//!
//! This is intentionally argument-driven and has no shell-specific runtime
//! dependencies so that reviewers can compare the static report with a real
//! command run in a disposable directory.

#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::exit,
    reason = "a developer-facing CLI example prints its report and exits"
)]

use std::env;
use std::path::PathBuf;

use shell_cassandra_shell::{
    analyze_ops, Certainty, Coverage, Executor, OpKind, OpsReport, Paths, Shell, TargetPath,
};

fn usage() -> ! {
    eprintln!(
        "usage: probe [--shell posix|powershell|cmd] [--cwd DIR] [--home DIR] \
         [--workspace DIR]... [--verbose] --command COMMAND"
    );
    std::process::exit(2);
}

fn main() {
    let mut shell = Shell::Posix;
    let mut cwd = PathBuf::from("/work");
    let mut home = PathBuf::from("/home/local");
    let mut workspaces = Vec::new();
    let mut command: Option<String> = None;
    let mut verbose = false;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--shell" => {
                shell = match args.next().unwrap_or_else(|| usage()).as_str() {
                    "posix" | "sh" | "bash" | "zsh" => Shell::Posix,
                    "powershell" | "pwsh" => Shell::PowerShell,
                    "cmd" => Shell::Cmd,
                    other => {
                        eprintln!("unknown shell: {other}");
                        usage();
                    }
                };
            }
            "--cwd" => cwd = args.next().unwrap_or_else(|| usage()).into(),
            "--home" => home = args.next().unwrap_or_else(|| usage()).into(),
            "--workspace" => workspaces.push(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "--command" | "-c" => command = Some(args.next().unwrap_or_else(|| usage())),
            "--verbose" | "-v" => verbose = true,
            "-h" | "--help" => usage(),
            other => {
                eprintln!("unknown argument: {other}");
                usage();
            }
        }
    }

    if workspaces.is_empty() {
        workspaces.push(cwd.clone());
    }
    let Some(command) = command else { usage() };
    let paths = Paths::new(cwd, home, workspaces);
    let report = analyze_ops(&command, shell, &paths);
    print_report(&command, &report, verbose);
}

fn kind_name(kind: OpKind) -> &'static str {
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

fn certainty_name(certainty: Certainty) -> &'static str {
    match certainty {
        Certainty::Exact => "Exact",
        Certainty::Possible => "Possible",
    }
}

fn coverage_name(coverage: Coverage) -> &'static str {
    match coverage {
        Coverage::Complete => "Complete",
        Coverage::Partial => "Partial",
        Coverage::Opaque => "Opaque",
        _ => "Other",
    }
}

fn target_text(target: &TargetPath) -> String {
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

fn executor_text(executor: &Executor) -> String {
    match executor {
        Executor::Local => "local".to_owned(),
        Executor::Ssh { host, user, port } => format!(
            "ssh({}{}{})",
            user.as_deref().map(|u| format!("{u}@")).unwrap_or_default(),
            host,
            port.map(|p| format!(":{p}")).unwrap_or_default()
        ),
        other => format!("{other:?}"),
    }
}

fn print_report(command: &str, report: &OpsReport, verbose: bool) {
    println!("command: {command:?}");
    println!("coverage: {}", coverage_name(report.coverage));
    for (index, op) in report.ops.iter().enumerate() {
        println!(
            "  op[{index}] {:<12} {:<8} {} executor={} unit={:?} raw={:?}",
            kind_name(op.op),
            certainty_name(op.certainty),
            target_text(&op.target),
            executor_text(&op.executor),
            op.source_unit,
            op.raw_arg
        );
    }
    if report.non_file_ops > 0 {
        println!("  non_file_ops: {}", report.non_file_ops);
    }
    for unknown in &report.unknown_units {
        let executor = report
            .units
            .get(unknown.unit_index)
            .map_or_else(|| "?".to_owned(), |unit| executor_text(&unit.executor));
        println!(
            "  unknown[{}] program={:?} key={:?} executor={} reason={}",
            unknown.unit_index, unknown.program, unknown.key, executor, unknown.reason
        );
    }
    if verbose {
        println!("units:");
        for (index, unit) in report.units.iter().enumerate() {
            println!(
                "  unit[{index}] exec={} shell={:?} program={:?} key={:?} dir={:?} other_dirs={:?} wrappers={:?} stage={:?} builtin={}",
                executor_text(&unit.executor),
                unit.shell,
                unit.program,
                unit.key,
                unit.dir,
                unit.other_dirs,
                unit.wrappers,
                unit.stage,
                unit.handled_by_builtin
            );
            println!("    args={:?}", unit.args);
        }
    }
}
