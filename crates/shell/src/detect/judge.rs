// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Run built-in extraction in report order, keeping redirects outside unit scopes.

use std::collections::HashSet;

use super::collector::OpsSnapshot;
use super::{reads, Checker};
use crate::path::ShellResolver;
use crate::unit::{Arg, Split, Write};
use crate::Shell;

/// Coverage flags collected during mutation extraction.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ExtractFlags {
    /// An extraction limit was exceeded or a shell executes arbitrary input.
    pub(crate) opaque: bool,
    /// Unread options or code with unparsed statements.
    pub(crate) unknown: bool,
}

/// Collect all built-in operations in a single log.
pub(crate) fn extract(split: &Split, resolver: &ShellResolver) -> (OpsSnapshot, ExtractFlags) {
    let mut checker = Checker::new(split, resolver);

    reads::collect_reads(split, resolver, &checker.producers, &mut checker.ops);

    // 1. Units (primary folder = Exact, fallback/loop folders = Possible).
    for (at, unit) in split.output.units.iter().enumerate() {
        checker.ops.set_unit(Some(at));
        checker.unit(unit);
        for dir in unit.others() {
            checker.with_ops_possible(|c| {
                c.unit(&unit.in_folder(dir));
            });
        }
    }
    checker.ops.set_unit(None);

    // 2. Shell output redirects (`>`, `>>`, `3>`, etc.), deduplicated by `(shell, dir, target, possible)`.
    let mut seen: HashSet<WriteKey<'_>> = HashSet::new();
    for write in &split.output.writes {
        let key = WriteKey::of(write);
        if !seen.insert(key) {
            continue;
        }
        if write.possible {
            checker.with_ops_possible(|c| {
                c.write(write.shell, write.dir.as_deref(), &write.target);
            });
        } else {
            checker.write(write.shell, write.dir.as_deref(), &write.target);
        }
    }

    (checker.ops.finish(), checker.flags)
}

#[derive(Hash, PartialEq, Eq)]
struct WriteKey<'s> {
    shell: Shell,
    dir: Option<&'s Arg>,
    target: &'s Arg,
    possible: bool,
}

impl<'s> WriteKey<'s> {
    fn of(write: &'s Write) -> Self {
        Self {
            shell: write.shell,
            dir: write.dir.as_deref(),
            target: &write.target,
            possible: write.possible,
        }
    }
}
