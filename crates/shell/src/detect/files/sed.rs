//! The files `sed -i` edits, and the arguments of `sed` as its script reader takes them.

use crate::detect::Checker;
use crate::unit::Arg;
use crate::Shell;
use std::borrow::Cow;

impl Checker<'_> {
    /// The arguments of `sed` as its script reader takes them: a PowerShell
    /// double-quoted word whose variables are only known when it runs
    /// (`"s/$a/b/"`) is a template, each variable standing where it is, as a
    /// POSIX shell's is; one with a subexpression (`$(…)`) stays unknown.
    pub(super) fn sed_script_args<'a>(&self, shell: Shell, args: &'a [Arg]) -> Cow<'a, [Arg]> {
        if shell != Shell::PowerShell {
            return Cow::Borrowed(args);
        }
        Cow::Owned(
            args.iter()
                .map(|arg| match arg {
                    Arg::Unknown(source) => match self.split.template(source) {
                        Some(Arg::Template {
                            text,
                            source,
                            runs: false,
                        }) => Arg::Template {
                            text: text.replace("${}", crate::posix::OPAQUE),
                            source,
                            runs: false,
                        },
                        _ => arg.clone(),
                    },
                    _ => arg.clone(),
                })
                .collect(),
        )
    }
}

/// The files `sed -i` edits: its operands after the script (the first
/// operand, unless `-e` or `-f` gives it). BSD's `-i ''` and `-i .bak` take
/// the suffix as the next argument.
pub(super) fn sed_files(args: &[Arg]) -> Vec<&Arg> {
    let mut script_given = false;
    let mut operands = Vec::new();
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => {
                operands.extend(iter.by_ref());
                break;
            }
            Some("-e" | "-f" | "--expression" | "--file") => {
                script_given = true;
                iter.next();
            }
            Some("-i") => {
                if iter
                    .peek()
                    .and_then(|next| next.known())
                    .is_some_and(|next| next.is_empty() || next.starts_with('.'))
                {
                    iter.next();
                }
            }
            Some("-l" | "--line-length") => {
                iter.next();
            }
            Some(text) if text.starts_with("--expression=") || text.starts_with("--file=") => {
                script_given = true;
            }
            Some(text) if text.len() > 1 && text.starts_with('-') => {}
            _ => operands.push(arg),
        }
    }
    if !script_given && !operands.is_empty() {
        operands.remove(0);
    }
    operands
}
