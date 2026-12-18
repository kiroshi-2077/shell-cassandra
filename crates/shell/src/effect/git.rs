// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Git's leading options, and the options of the subcommands that only read
//! and which of them name a file.

use std::borrow::Cow;

use super::operands::dashed;
use crate::path;
use crate::unit::{Arg, Unit};
use crate::Shell;

/// Where a `git` command's leading options leave its subcommand.
pub(crate) struct Invocation<'a> {
    /// Index of the subcommand in the arguments.
    pub(crate) at: usize,
    /// The folder Git works in: the unit's folder after every leading `-C`.
    pub(crate) dir: Option<Arg>,
    /// The subcommand word, when it is known.
    pub(crate) subcommand: Option<&'a str>,
    /// Arguments after the subcommand.
    pub(crate) rest: &'a [Arg],
}

/// Parse a unit's leading Git options, chaining its `-C` folders onto `unit.dir`.
pub(crate) fn invocation(unit: &Unit) -> Invocation<'_> {
    parse_globals(&unit.args, unit.dir.as_deref(), unit.shell)
}

/// Parse Git's leading options from `args`, starting in `base`.
///
/// A `-C` moves the next one relative to the folder the previous ones leave;
/// an absolute one starts over through [`path::within`]. Options whose name
/// is not known here stop the scan, so the option word is not read as a
/// subcommand and the unit stays unhandled.
pub(crate) fn parse_globals<'a>(
    args: &'a [Arg],
    base: Option<&Arg>,
    shell: Shell,
) -> Invocation<'a> {
    let mut dir = base.cloned();
    let mut at = 0;

    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            if joined_option(arg.text()) {
                at += 1;
                continue;
            }
            break;
        };
        match text {
            "-C" => {
                if let Some(next) = args.get(at + 1) {
                    dir = Some(path::within(dir.as_ref(), next, shell));
                    at += 2;
                } else {
                    at += 1;
                }
            }
            "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env"
            | "--super-prefix" | "--attr-source" => {
                at += 2;
            }
            "--no-pager"
            | "-P"
            | "-p"
            | "--paginate"
            | "--no-optional-locks"
            | "--bare"
            | "--no-replace-objects"
            | "--literal-pathspecs"
            | "--glob-pathspecs"
            | "--noglob-pathspecs"
            | "--icase-pathspecs" => {
                at += 1;
            }
            s if s.starts_with("--git-dir=")
                || s.starts_with("--work-tree=")
                || s.starts_with("--namespace=")
                || s.starts_with("--config-env=")
                || s.starts_with("--super-prefix=")
                || s.starts_with("--attr-source=")
                || (s.starts_with("-C") && s.len() > 2) =>
            {
                if let Some(inline_dir) = s.strip_prefix("-C").filter(|v| !v.is_empty()) {
                    let arg_dir = Arg::Known(inline_dir.to_string());
                    dir = Some(path::within(dir.as_ref(), &arg_dir, shell));
                }
                at += 1;
            }
            _ => break,
        }
    }

    Invocation {
        at,
        dir,
        subcommand: args.get(at).and_then(Arg::known),
        rest: args.get(at + 1..).unwrap_or_default(),
    }
}

/// Whether `text` is a long option with its name written out and its value
/// joined to it with `=`: `--git-dir="$D"`. Such an option takes no word
/// after it, so it can be skipped without knowing its value.
fn joined_option(text: &str) -> bool {
    text.strip_prefix("--")
        .and_then(|rest| rest.split_once('='))
        .is_some_and(|(name, _)| {
            name.starts_with(|c: char| c.is_ascii_alphabetic())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

/// The options a subcommand knows as reading ones.
struct Opts {
    /// Long options whose value is data (a revision, a pattern, a number):
    /// attached or the next argument.
    valued: &'static [&'static str],
    /// Long options whose value is a file, attached or the next argument.
    files: &'static [&'static str],
    /// Short options that stand alone, in a bundle or with digits after
    /// (`-5`, `-M90`).
    shorts: &'static str,
    /// Short options whose value is data, attached or the next argument.
    short_valued: &'static str,
    /// Short options that take a value only attached (`-uno`, `-M90%`), and
    /// stand alone without one.
    attached: &'static str,
    /// Short options whose value is a file.
    short_files: &'static str,
}

/// The options of `log` whose value is data, given attached or as the next
/// word. Options that only accept an attached value do not consume the next word.
const LOG_VALUED: &[&str] = &[
    "author",
    "committer",
    "grep",
    "since",
    "until",
    "after",
    "before",
    "max-count",
    "skip",
    "min-parents",
    "max-parents",
    "decorate-refs",
    "decorate-refs-exclude",
    "exclude",
    "grep-reflog",
];

/// `-p -u -q -s -R -w -b -z -a -c -m -i -t -E -F -P -g -W` and the digits
/// (`-5`) are alone; `-M`, `-C`, `-B` and `-l` take a number attached; `-n`, `-S`, `-G`, `-L` and `-U` take data;
/// `-O` takes a file (the order file of a diff).
const DIFF_SHORTS: &str = "puqsRwbzacmitEFPgW";

const STATUS: Opts = Opts {
    valued: &[],
    files: &[],
    shorts: "sbvz",
    short_valued: "",
    attached: "u",
    short_files: "",
};

const LOG: Opts = Opts {
    valued: LOG_VALUED,
    files: &["orderfile"],
    shorts: DIFF_SHORTS,
    short_valued: "nSGLU",
    attached: "MCBl",
    short_files: "O",
};

const GIT_DIFF: Opts = Opts {
    valued: &[],
    files: &["orderfile"],
    shorts: DIFF_SHORTS,
    short_valued: "SGLU",
    attached: "MCBl",
    short_files: "O",
};

const BLAME: Opts = Opts {
    valued: &["ignore-rev", "date", "encoding"],
    files: &["contents", "ignore-revs-file"],
    shorts: "befnpstwl",
    short_valued: "L",
    attached: "MC",
    short_files: "S",
};

const REV_PARSE: Opts = Opts {
    valued: &["git-path"],
    files: &[],
    shorts: "q",
    short_valued: "",
    attached: "",
    short_files: "",
};

const LS_FILES: Opts = Opts {
    valued: &["exclude", "with-tree"],
    files: &["exclude-from", "exclude-per-directory"],
    shorts: "cdmosuktzvf",
    short_valued: "x",
    attached: "",
    short_files: "X",
};

fn opts(subcommand: &str) -> Option<&'static Opts> {
    Some(match subcommand {
        "status" => &STATUS,
        "log" | "show" => &LOG,
        "diff" => &GIT_DIFF,
        "blame" => &BLAME,
        "rev-parse" => &REV_PARSE,
        "ls-files" => &LS_FILES,
        _ => return None,
    })
}

/// File options, paths after `--`, both operands of `diff --no-index`, the
/// bare pathspecs of `status` and `ls-files`, and the object paths `show` and
/// `blame` name.
pub(crate) fn read<'a>(subcommand: &str, args: &'a [Arg]) -> Option<Vec<Cow<'a, Arg>>> {
    let mut scan = Scan {
        opts: opts(subcommand)?,
        diff: subcommand == "diff",
        no_index: false,
        bare_pathspecs: matches!(subcommand, "status" | "ls-files"),
        objects: match subcommand {
            "show" => ObjectReads::RevPath,
            "blame" => ObjectReads::LastFile,
            _ => ObjectReads::None,
        },
        ended: false,
        paths: Vec::new(),
        operands: Vec::new(),
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (head, tail) = match arg {
            Arg::Known(text) => (text.as_str(), false),
            Arg::Template { text, .. } => (
                &text[..text.find(crate::posix::OPAQUE).unwrap_or(text.len())],
                true,
            ),
            // An operand only known when it runs may still be a file; keep it
            // so the report can resolve it to a dynamic target.
            Arg::Unknown(_) | Arg::Input | Arg::Null => {
                scan.operands.push(arg);
                continue;
            }
        };
        if head == "--" && !tail {
            scan.ended = true;
            scan.paths.extend(iter.by_ref().map(Cow::Borrowed));
            break;
        }
        if let Some(long) = head.strip_prefix("--") {
            scan.long(arg, long, tail, &mut iter);
        } else if let Some(bundle) = head.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            scan.bundle(arg, bundle, tail, &mut iter);
        } else {
            scan.operands.push(arg);
        }
    }
    Some(scan.finish())
}

/// The operands that name a file in the repository rather than the work tree.
#[derive(Clone, Copy)]
enum ObjectReads {
    /// No operand names one.
    None,
    /// `show REV:path`: the path after the first colon.
    RevPath,
    /// `blame [REV] FILE`: the last operand.
    LastFile,
}

/// The state of reading the arguments of a git subcommand that only reads.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate property of one arg scan; enums would add no meaning"
)]
struct Scan<'a> {
    opts: &'static Opts,
    diff: bool,
    /// `--no-index`: the operands are places.
    no_index: bool,
    /// Bare operands are pathspecs, not revisions: `status` and `ls-files`
    /// take no revision, so an operand such as `git status file` names a file.
    bare_pathspecs: bool,
    /// Object paths its operands name.
    objects: ObjectReads,
    /// A standalone `--` ended the option scanning.
    ended: bool,
    paths: Vec<Cow<'a, Arg>>,
    operands: Vec<&'a Arg>,
}

impl<'a> Scan<'a> {
    /// Take the file the next argument gives, which is unknown when it could
    /// be an option.
    fn file_next(&mut self, iter: &mut std::slice::Iter<'a, Arg>) {
        if let Some(file) = iter.next().filter(|next| !dashed(next)) {
            self.paths.push(Cow::Borrowed(file));
        }
    }

    /// A long option (`long` is what follows its `--`), with the value it
    /// holds or takes.
    fn long(&mut self, arg: &'a Arg, long: &str, tail: bool, iter: &mut std::slice::Iter<'a, Arg>) {
        let known = |text: &str| Cow::Owned(Arg::Known(text.to_string()));
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        if tail && value.is_none() {
            return;
        }
        if self.opts.files.contains(&name) {
            match value {
                Some(_) if tail => self.paths.push(Cow::Borrowed(arg)),
                Some(value) => self.paths.push(known(value)),
                None => self.file_next(iter),
            }
        } else if self.opts.valued.contains(&name) && value.is_none() {
            iter.next();
        } else if self.diff && name == "no-index" {
            self.no_index = true;
        }
    }

    /// A bundle of short options (`bundle` is what follows its `-`).
    fn bundle(
        &mut self,
        arg: &'a Arg,
        bundle: &str,
        tail: bool,
        iter: &mut std::slice::Iter<'a, Arg>,
    ) {
        let opts = self.opts;
        for (at, letter) in bundle.char_indices() {
            let rest = &bundle[at + letter.len_utf8()..];
            let attached = !rest.is_empty() || tail;
            if opts.short_files.contains(letter) {
                if tail {
                    self.paths.push(Cow::Borrowed(arg));
                } else if attached {
                    self.paths.push(Cow::Owned(Arg::Known(rest.to_string())));
                } else {
                    self.file_next(iter);
                }
                break;
            }
            if opts.short_valued.contains(letter) {
                if !attached {
                    iter.next();
                }
                break;
            }
            if opts.attached.contains(letter) {
                break;
            }
            if !opts.shorts.contains(letter) && !letter.is_ascii_digit() {
                break;
            }
        }
    }

    fn finish(mut self) -> Vec<Cow<'a, Arg>> {
        if self.no_index || self.bare_pathspecs {
            self.paths
                .extend(self.operands.iter().copied().map(Cow::Borrowed));
        }
        match self.objects {
            ObjectReads::RevPath => {
                for operand in &self.operands {
                    let Some(text) = operand.known() else {
                        self.paths.push(Cow::Borrowed(operand));
                        continue;
                    };
                    if text.contains("://") {
                        continue;
                    }
                    if let Some((_, path)) = text.split_once(':') {
                        let path = path.strip_prefix("./").unwrap_or(path);
                        if !path.is_empty() {
                            self.paths.push(Cow::Owned(Arg::Known(path.to_string())));
                        }
                    }
                }
            }
            ObjectReads::LastFile => {
                if !self.ended {
                    if let Some(file) = self.operands.last() {
                        self.paths.push(Cow::Borrowed(*file));
                    }
                }
            }
            ObjectReads::None => {}
        }
        self.paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_option_with_a_joined_value_is_one_of_gits_own() {
        assert!(joined_option("--git-dir=\"$D\""));
        assert!(joined_option("--work-tree=$W"));
        assert!(!joined_option("--$o"));
        assert!(!joined_option("--$o=x"));
        assert!(!joined_option("$CMD"));
        assert!(!joined_option("-c$x"));
        let args = [
            Arg::Unknown("--git-dir=\"$D\"".to_string()),
            Arg::Known("clean".to_string()),
        ];
        assert_eq!(parse_globals(&args, None, Shell::Posix).at, 1);
    }

    #[test]
    fn dash_c_directories_chain_from_the_starting_folder() {
        let base = Arg::Known("/work".to_string());
        let args: Vec<Arg> = ["-C", "a", "-C", "/abs", "-C", "b", "diff"]
            .into_iter()
            .map(|text| Arg::Known(text.to_string()))
            .collect();
        let invocation = parse_globals(&args, Some(&base), Shell::Posix);
        assert_eq!(invocation.at, 6);
        assert_eq!(invocation.subcommand, Some("diff"));
        assert_eq!(invocation.dir.as_ref().map(Arg::text), Some("/abs/b"));

        let args: Vec<Arg> = ["-Csub", "log"]
            .into_iter()
            .map(|text| Arg::Known(text.to_string()))
            .collect();
        let invocation = parse_globals(&args, Some(&base), Shell::Posix);
        assert_eq!(invocation.at, 1);
        assert_eq!(invocation.subcommand, Some("log"));
        assert_eq!(invocation.dir.as_ref().map(Arg::text), Some("/work/sub"));
    }
}
