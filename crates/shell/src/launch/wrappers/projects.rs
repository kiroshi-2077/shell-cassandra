// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The folders a runner works in and the program it runs from them.

use super::packages;
use crate::unit::{Arg, Unit};
use std::rc::Rc;

/// The unit a runner runs: the program at `program`, as a package without
/// its version, with the arguments after it.
pub(crate) fn running(unit: &Unit, key: &str, program: usize) -> Unit {
    let mut wrappers = unit.wrappers.clone();
    wrappers.push(key.to_string());
    Unit {
        lookalikes: unit.lookalikes_after(program),
        wrappers,
        stdin: unit.stdin.clone(),
        startup: Rc::clone(&unit.startup),
        depth: unit.depth,
        ..Unit::new(
            unit.shell,
            without_version(&unit.args[program]),
            unit.args[program + 1..].to_vec(),
            unit.stage,
        )
    }
}

/// [`running`], where deno names the package as `npm:rimraf@5`: the
/// program is the package.
pub(crate) fn running_package(unit: &Unit, key: &str, program: usize) -> Unit {
    let mut run = running(unit, key, program);
    if matches!(key, "deno" | "dx") {
        if let Arg::Known(text) = &run.program {
            let name = text.trim_start_matches("npm:");
            run.program = without_version(&Arg::Known(name.to_string()));
        }
    }
    if key == "hatch" {
        run.program = packages::hatch_command(&run.program);
    }
    run.program = packages::package_program(key, run.program);
    run
}

/// `rimraf@5` and `@scope/tool@1.2` name a package and its version: the
/// program is the package. A path or a URL is left as it is.
pub(crate) fn without_version(program: &Arg) -> Arg {
    let Arg::Known(text) = program else {
        return program.clone();
    };
    if !text.starts_with('@') && text.contains(['/', '\\', ':']) {
        return program.clone();
    }
    let from = if text.starts_with('@') {
        text.find('/').map_or(text.len(), |at| at + 1)
    } else {
        0
    };
    match text[from..].find('@') {
        Some(at) if from + at > 0 => Arg::Known(text[..from + at].to_string()),
        _ => program.clone(),
    }
}
