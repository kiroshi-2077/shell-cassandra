// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! A rename or a link: the new name of each source, and where a write through a link lands.

use crate::detect::Checker;
use crate::unit::{Arg, Unit};
use crate::Shell;
use std::collections::HashSet;

impl Checker<'_> {
    /// Record the target path a newly created link points at.
    pub(super) fn links_to(&mut self, shell: Shell, dir: Option<&'_ Arg>, source: &Arg) {
        self.record_op(crate::detect::collector::RecordSpec {
            op: crate::OpKind::LinkTarget,
            dir,
            arg: source,
            shell,
            mode: crate::targets::TargetMode::default(),
            certainty: crate::Certainty::Exact,
        });
    }

    /// A rename of `sources` to the name `name`: what is moved away is
    /// judged as `mv` judges it, and the new name, in each source's folder,
    /// is written. A name that is not known, or a source whose folder is
    /// not, is a file only known when it runs.
    pub(super) fn rename(&mut self, unit: &Unit, sources: &[&Arg], name: Option<&Arg>) {
        let moved: Vec<&Arg> = sources
            .iter()
            .copied()
            .filter(|source| **source != Arg::Input)
            .collect();
        self.move_from(unit, &moved);
        self.renamed_to(unit, sources, name);
    }

    /// The new name of a rename, in each source's folder: written.
    pub(super) fn renamed_to(&mut self, unit: &Unit, sources: &[&Arg], name: Option<&Arg>) {
        let Some(name) = name else { return };
        let none = Arg::Known(String::new());
        let sources = if sources.is_empty() {
            vec![&none]
        } else {
            sources.to_vec()
        };
        // Many items of one folder land on the same name: each is judged once.
        let mut seen = HashSet::new();
        for source in sources {
            let (found, _) = self.expand(unit, source);
            for from in found {
                let to = renamed(&from, name);
                if seen.insert((to.known().is_some(), to.text().to_string())) {
                    self.write(unit.shell, unit.dir.as_deref(), &to);
                }
            }
        }
    }

    /// The `rename` of util-linux (`perl` says it is perl's), `rename FROM TO file...`, whose new names
    /// are plain text: the first `FROM` in each name (every one, with `-a`)
    /// becomes `TO`. Only these options are read: `-v`, `-n`, `-o`, `-s`,
    /// `-i`, `-a` and their long forms; any other changes what the new name
    /// is, and so does an expression, which is perl's `rename` and code the
    /// guard does not read. Both leave the new name of each file, in its own
    /// folder, unknown. What is renamed away is judged as `mv` judges it.
    pub(super) fn rename_files(&mut self, unit: &Unit, perl: bool) {
        const KNOWN: [&str; 6] = [
            "--verbose",
            "--no-act",
            "--no-overwrite",
            "--symlink",
            "--interactive",
            "--all",
        ];
        let mut all = false;
        let mut unread = false;
        let mut operands: Vec<&Arg> = Vec::new();
        let mut options = true;
        for arg in &unit.args {
            let Some(text) = arg.known().filter(|_| options) else {
                operands.push(arg);
                continue;
            };
            if text == "--" {
                options = false;
            } else if let Some(long) = text.strip_prefix("--") {
                unread |= !KNOWN.contains(&text) || long.contains('=');
                all |= text == "--all";
            } else if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty()) {
                unread |= !bundle.chars().all(|c| "vnosia".contains(c));
                all |= bundle.contains('a');
            } else {
                operands.push(arg);
            }
        }
        // An expression is perl's: it takes the place of `FROM TO`, so there
        // are fewer than three operands, or the first is not plain text.
        let code = perl
            || operands.len() < 3
            || operands[0].known().is_none_or(|first| {
                first.contains(|c: char| "$@;(){}=|\\[]*+?^'\"`".contains(c) || c.is_whitespace())
            });
        self.flags.unknown |= unread || (code && !operands.is_empty());
        let pair = match operands.as_slice() {
            [from, to, ..] if !code && !unread => from.known().zip(to.known()),
            _ => None,
        };
        let Some((from, to)) = pair else {
            // Every operand can be a file, and what it becomes is unknown: a
            // `TO` only known when it runs is no better.
            // The expression is the first operand, and no file.
            let named = if code && !unread && !operands.is_empty() {
                &operands[1..]
            } else {
                &operands[..]
            };
            self.move_from(unit, named);
            for operand in named {
                let to = Arg::Unknown(operand.text().to_string());
                self.write(unit.shell, unit.dir.as_deref(), &to);
            }
            return;
        };
        let files = &operands[2..];
        for file in files {
            let new = match file.known() {
                Some(text) if !from.is_empty() => Arg::Known(replace(text, from, to, all)),
                Some(text) => Arg::Known(text.to_string()),
                None => Arg::Unknown(file.text().to_string()),
            };
            if file.known() == new.known() && new.known().is_some() {
                continue;
            }
            self.move_from(unit, &[file]);
            self.write(unit.shell, unit.dir.as_deref(), &new);
        }
    }
}

/// `text` with the first `from` in it (every one, with `all`) replaced.
pub(super) fn replace(text: &str, from: &str, to: &str, all: bool) -> String {
    if all {
        text.replace(from, to)
    } else {
        text.replacen(from, to, 1)
    }
}

/// The path of the name `name` in the folder `from` is in (`from` itself
/// ends in a separator when it is the folder); unknown when either is.
fn renamed(from: &Arg, name: &Arg) -> Arg {
    let (Some(from), Some(name)) = (from.known(), name.known()) else {
        return Arg::Unknown(name.text().to_string());
    };
    let folder = from.rfind(['/', '\\']).map_or("", |at| &from[..=at]);
    Arg::Known(format!("{folder}{name}"))
}
