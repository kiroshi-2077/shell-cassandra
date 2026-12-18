//! The files fish writes that a line does not name with a redirect: the
//! output files of its own options (`-o`, `-p`, `--profile-startup`), and
//! what its builtins and functions keep for later shells, which is a file in
//! its configuration folder: `set -U` (universal variables, in
//! `fish_variables`), `abbr` (before fish 3.6 the same), `fish_add_path`
//! (`fish_user_paths`, universal unless a scope says otherwise) and `fish_config
//! theme save`, and `funcsave`, `funced --save`, `alias --save` and `fish_config
//! prompt save` (`functions/NAME.fish`).
//!
//! Each is read as a write of the file it really writes, so that the places
//! of `core` decide what it is (a startup file, a path in the workspace,
//! somewhere else). The folder is `~/.config/fish`: the guard reads no
//! environment, and a line that moves it with `XDG_CONFIG_HOME` is judged
//! as if it had not, which is as risky or riskier than where it writes.
//!
//! These are fish's, and code known to be another shell's (`zsh -c`, `bash
//! -c`, csh and tcsh: [`Code::Other`]) is not read for them. Where it is not
//! known (the top of a line), a `set` is fish's when it has an option bash's
//! does not: `set -U` (bash has no such option, and `set -- -U x` sets
//! positional parameters, which no option reads past a `--`). An `alias` is
//! fish's with `--save` (no other shell has it), and with `-s` when it reads
//! as fish's `alias -s NAME BODY`: zsh's `alias -s txt=vim` defines a suffix
//! alias and saves nothing, so a `-s` whose every operand is `NAME=BODY` is
//! zsh's. Inside `fish -c` it is a save in either form.

use super::interpreters::{fish_codes, ShellFamily};
use crate::unit::Arg;

/// What is known of the shell that reads the line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Code {
    /// fish's own commands: `fish -c '…'`.
    Fish,
    /// Another shell's: `zsh -c`, `bash -c`, csh and tcsh.
    Other,
    /// Not known: the top of a line.
    Unknown,
}

/// Where fish keeps its universal variables.
const VARIABLES: &str = "~/.config/fish/fish_variables";

/// Where fish keeps the functions it saves.
const FUNCTIONS: &str = "~/.config/fish/functions";

/// One option of a builtin or a function: its short letter (a space for
/// none), its long name, and whether it takes a value.
type Opt = (char, &'static str, bool);

/// What a command line says of the options in `spec`.
#[derive(Default)]
struct Read<'a> {
    /// The long names of the options given, each once or more, in order. An
    /// option only known when it runs is `"?"`.
    flags: Vec<&'static str>,
    /// Those of them given by their long name (`--save`).
    longs: Vec<&'static str>,
    /// The values of the options that take one, by long name.
    values: Vec<(&'static str, Arg)>,
    /// The words that are no option, or follow a `--`.
    operands: Vec<&'a Arg>,
}

impl Read<'_> {
    fn has(&self, name: &str) -> bool {
        self.flags.contains(&name)
    }

    fn long(&self, name: &str) -> bool {
        self.longs.contains(&name)
    }

    fn value(&self, name: &str) -> Option<&Arg> {
        self.values
            .iter()
            .find(|(long, _)| *long == name)
            .map(|(_, value)| value)
    }
}

/// The long option of `spec` that `name` names: exactly, or by the one
/// option it is the start of, as `getopt_long` reads it.
fn long_of(spec: &[Opt], name: &str) -> Option<Opt> {
    if let Some(exact) = spec.iter().find(|(_, long, _)| *long == name) {
        return Some(*exact);
    }
    let mut starts = spec
        .iter()
        .filter(|(_, long, _)| !name.is_empty() && long.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// `args` read by `spec`. A fish function reads its options with `argparse`,
/// which takes them among its operands (`permutes`), the builtin `set` stops
/// at the first operand. An option `spec` does not hold is skipped, and a
/// word only known when it runs is an operand.
fn read<'a>(args: &'a [Arg], spec: &[Opt], permutes: bool) -> Read<'a> {
    let mut found = Read::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // `-$x`: a word only known when it runs may be an option.
            if arg.text().starts_with('-') {
                found.flags.push("?");
            }
            found.operands.push(arg);
            continue;
        };
        if text == "--" {
            found.operands.extend(iter);
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            if let Some((_, long, valued)) = long_of(spec, name) {
                found.flags.push(long);
                found.longs.push(long);
                if valued {
                    let value = match attached {
                        Some(value) => Some(Arg::Known(value.to_string())),
                        None => iter.next().cloned(),
                    };
                    found.values.extend(value.map(|value| (long, value)));
                }
            }
        } else if let Some(letters) = text.strip_prefix('-').filter(|letters| !letters.is_empty()) {
            for (at, letter) in letters.char_indices() {
                let Some((_, long, valued)) = spec.iter().find(|(short, _, _)| *short == letter)
                else {
                    continue;
                };
                found.flags.push(long);
                if *valued {
                    let rest = &letters[at + letter.len_utf8()..];
                    let value = if rest.is_empty() {
                        iter.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    found.values.extend(value.map(|value| (*long, value)));
                    break;
                }
            }
        } else {
            found.operands.push(arg);
            if !permutes {
                found.operands.extend(iter);
                break;
            }
        }
    }
    found
}

/// The options of fish's `set`, none of which takes a value.
const SET: [Opt; 16] = [
    ('U', "universal", false),
    ('e', "erase", false),
    ('q', "query", false),
    ('S', "show", false),
    ('n', "names", false),
    ('h', "help", false),
    ('L', "long", false),
    ('x', "export", false),
    ('u', "unexport", false),
    ('g', "global", false),
    ('l', "local", false),
    ('f', "function", false),
    ('a', "append", false),
    ('p', "prepend", false),
    (' ', "path", false),
    (' ', "unpath", false),
];

/// The options of fish's `abbr` that matter, and those that take a value
/// (`-f`, `-r`, `--position`) so that their value is no name.
const ABBR: [Opt; 14] = [
    ('a', "add", false),
    ('e', "erase", false),
    (' ', "rename", false),
    ('s', "show", false),
    ('l', "list", false),
    ('q', "query", false),
    ('h', "help", false),
    ('g', "global", false),
    ('U', "universal", false),
    ('f', "function", true),
    ('r', "regex", true),
    (' ', "position", true),
    (' ', "set-cursor", false),
    (' ', "color", true),
];

/// The options of `fish_add_path`, none of which takes a value.
const ADD_PATH: [Opt; 9] = [
    ('h', "help", false),
    ('g', "global", false),
    ('U', "universal", false),
    ('P', "path", false),
    ('a', "append", false),
    ('p', "prepend", false),
    ('v', "verbose", false),
    ('n', "dry-run", false),
    ('m', "move", false),
];

const ALIAS: [Opt; 2] = [('s', "save", false), ('h', "help", false)];

const FUNCED: [Opt; 4] = [
    ('e', "editor", true),
    ('i', "interactive", false),
    ('s', "save", false),
    ('h', "help", false),
];

const FUNCSAVE: [Opt; 3] = [
    ('q', "quiet", false),
    ('d', "directory", true),
    ('h', "help", false),
];

/// The files that `key`, run with `args`, writes beyond its output:
/// fish's own options when `key` is fish (in any shell but cmd), and the
/// builtins and functions above, which only a POSIX shell (`posix`) runs,
/// and only when the code is not known to be another shell's.
pub(super) fn written(key: &str, args: &[Arg], posix: bool, code: Code) -> Vec<Arg> {
    if ShellFamily::of(key) == Some(ShellFamily::Fish) {
        return fish_codes(args).files;
    }
    if !posix || code == Code::Other {
        return Vec::new();
    }
    match key {
        "set" => set(args),
        "abbr" => abbr(args),
        "alias" => alias(args, code),
        "fish_add_path" => add_path(args),
        "fish_config" => config(args),
        "funced" => funced(args),
        "funcsave" => funcsave(args),
        _ => Vec::new(),
    }
}

/// A universal variable is set or erased: `set -U NAME …`, `set -Ue NAME`.
/// With no name `set -U` lists them, and `-q`, `-S`, `-n` and `-h` read.
fn set(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &SET, false);
    let writes = read.has("universal")
        && !["query", "show", "names", "help"]
            .iter()
            .any(|name| read.has(name))
        && !read.operands.is_empty();
    if writes {
        vec![Arg::Known(VARIABLES.to_string())]
    } else {
        Vec::new()
    }
}

/// An abbreviation is added, erased or renamed: before fish 3.6 each is a
/// universal variable, and the guard cannot tell the version. `-g` keeps it
/// to the session in every version. A name alone (`abbr foo`) adds nothing.
fn abbr(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &ABBR, true);
    let alone = read.flags.is_empty()
        && matches!(read.operands.as_slice(), [name] if name.known().is_some());
    let writes = !["show", "list", "query", "help", "global"]
        .iter()
        .any(|name| read.has(name))
        && !read.operands.is_empty()
        && !alone;
    if writes {
        vec![Arg::Known(VARIABLES.to_string())]
    } else {
        Vec::new()
    }
}

/// `fish_add_path PATH…` saves `fish_user_paths` as a universal variable
/// unless a scope says otherwise: the last of `-g`, `-U` and `-P` wins, and
/// one only known when it runs is a write. `-n` and `-h` change nothing, and
/// no path is nothing to add.
fn add_path(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &ADD_PATH, true);
    let scope = read
        .flags
        .iter()
        .copied()
        .rfind(|name| matches!(*name, "global" | "universal" | "path" | "?"));
    let writes = !read.has("help")
        && !read.has("dry-run")
        && !read.operands.is_empty()
        && !matches!(scope, Some("global" | "path"));
    if writes {
        vec![Arg::Known(VARIABLES.to_string())]
    } else {
        Vec::new()
    }
}

/// `fish_config prompt save` writes the prompt functions, `fish_config theme
/// save` the colours as universal variables. Any other subcommand does not.
/// A subcommand only known when it runs may be a `save`, and a first word only
/// known when it runs may be either (`fish_config $sub save`).
fn config(args: &[Arg]) -> Vec<Arg> {
    let saves = match args.get(1) {
        Some(Arg::Known(word)) => word == "save",
        Some(_) => true,
        None => false,
    };
    if !saves {
        return Vec::new();
    }
    let prompt = || function_file(None, Some("fish_prompt"));
    let theme = || Arg::Known(VARIABLES.to_string());
    match args.first() {
        Some(Arg::Known(word)) if word == "prompt" => vec![prompt()],
        Some(Arg::Known(word)) if word == "theme" => vec![theme()],
        Some(Arg::Known(_)) | None => Vec::new(),
        Some(_) => vec![prompt(), theme()],
    }
}

/// `alias --save` writes a function for each name it defines. `alias -s` is
/// the same in fish, and zsh's suffix alias (`alias -s txt=vim`, every operand
/// a `NAME=BODY`) saves nothing: where the shell is not known it is read as
/// zsh's.
fn alias(args: &[Arg], code: Code) -> Vec<Arg> {
    let read = read(args, &ALIAS, true);
    let suffix = !read.operands.is_empty()
        && read
            .operands
            .iter()
            .all(|operand| operand.text().contains('='));
    if code == Code::Unknown && !read.long("save") && suffix {
        return Vec::new();
    }
    saved(&read, |read| alias_names(&read.operands))
}

/// `funced --save` writes a function for each name `names` reads from what is
/// left.
fn funced(args: &[Arg]) -> Vec<Arg> {
    saved(&read(args, &FUNCED, true), |read| names(&read.operands))
}

/// The functions `names` finds in `read`, when it saves.
fn saved(read: &Read<'_>, names: impl Fn(&Read<'_>) -> Vec<Option<String>>) -> Vec<Arg> {
    if !read.has("save") || read.has("help") {
        return Vec::new();
    }
    names(read)
        .into_iter()
        .map(|name| function_file(None, name.as_deref()))
        .collect()
}

/// `funcsave NAME…`, to `functions` or to the folder of `-d`.
fn funcsave(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &FUNCSAVE, true);
    if read.has("help") {
        return Vec::new();
    }
    let folder = read.value("directory");
    names(&read.operands)
        .into_iter()
        .map(|name| function_file(folder, name.as_deref()))
        .collect()
}

/// The names of functions in `operands`, each `None` when only known when it
/// runs.
fn names(operands: &[&Arg]) -> Vec<Option<String>> {
    operands
        .iter()
        .map(|arg| arg.known().map(str::to_string))
        .collect()
}

/// The name `alias` defines: `NAME=BODY` or `NAME BODY`. An alias with no
/// body, or with more words than that, defines none in fish.
fn alias_names(operands: &[&Arg]) -> Vec<Option<String>> {
    match operands {
        [first] => match first.known() {
            Some(text) => text
                .split_once('=')
                .filter(|(name, _)| !name.is_empty())
                .map(|(name, _)| vec![Some(name.to_string())])
                .unwrap_or_default(),
            None => vec![None],
        },
        [first, _] => vec![first.known().map(str::to_string)],
        _ => Vec::new(),
    }
}

/// The file `funcsave` writes a function to: `NAME.fish` in `folder`, or in
/// fish's `functions`. A name only known when it runs is any file of the
/// folder, a folder only known when it runs is only known when it runs.
fn function_file(folder: Option<&Arg>, name: Option<&str>) -> Arg {
    let file = match name {
        Some(name) => format!("{name}.fish"),
        None => "*.fish".to_string(),
    };
    match folder {
        None => Arg::Known(format!("{FUNCTIONS}/{file}")),
        Some(folder) => {
            let joined = format!("{}/{file}", folder.text().trim_end_matches('/'));
            if folder.known().is_some() {
                Arg::Known(joined)
            } else {
                Arg::Unknown(joined)
            }
        }
    }
}
