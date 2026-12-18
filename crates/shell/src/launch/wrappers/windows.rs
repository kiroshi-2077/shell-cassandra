// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The Windows wrappers: `cmd /c`, `powershell -Command`, `Start-Process` and
//! cmd's `start`.

use super::{in_folder, is_stdin, join, Launch};
use crate::powershell::{native, Params};
use crate::unit::{Arg, Reads, Unit};
use crate::{unit, Shell};
use std::rc::Rc;

/// `cmd /c …` or `cmd /k …` runs the rest of the line in cmd; without
/// either, cmd reads commands from its input. A line that is not cmd's hands
/// cmd its words as one command line (see [`command_line`]), which cmd reads
/// by its own rules.
pub(crate) fn cmd(args: &[Arg], shell: Shell) -> Launch {
    // MSYS2 and Git Bash hand a word that starts with `//` to a Windows
    // program with one `/` off, so a POSIX line writes cmd's switches so
    // (`cmd //c "rd /s /q x"`, `cmd //c del //q x`).
    let unescaped: Vec<Arg>;
    let args = if shell == Shell::Posix {
        unescaped = args
            .iter()
            .map(
                |arg| match arg.known().and_then(|text| text.strip_prefix('/')) {
                    Some(rest) if rest.starts_with('/') => Arg::Known(rest.to_string()),
                    _ => arg.clone(),
                },
            )
            .collect();
        unescaped.as_slice()
    } else {
        args
    };
    let line;
    let args = if shell == Shell::Cmd {
        args
    } else {
        line = command_line(args, shell);
        line.as_slice()
    };
    for (at, arg) in args.iter().enumerate() {
        let Some(text) = arg.known() else { continue };
        let lower = text.to_ascii_lowercase();
        if lower == "/c" || lower == "/k" || lower == "/r" {
            return Launch::Script(Shell::Cmd, join(&args[at + 1..]));
        }
        if let Some(rest) = ["/c", "/k", "/r"]
            .iter()
            .find_map(|switch| lower.strip_prefix(switch))
        {
            if !rest.starts_with(' ') && !rest.is_empty() && !rest.starts_with(':') {
                let mut script = vec![Arg::Known(text[2..].to_string())];
                script.extend(args[at + 1..].iter().cloned());
                return Launch::Script(Shell::Cmd, join(&script));
            }
        }
    }
    if unit::plain(args).is_empty() {
        Launch::Reads(Reads::Shell)
    } else {
        Launch::Itself
    }
}

/// The words `args` as `cmd` reads them when a PowerShell or POSIX line
/// starts it: the shell builds one command line, putting a word that holds
/// white space in double quotes, and cmd splits it again, keeping the
/// quotes, by its own rule for those around the command after `/c` (see
/// [`native::words`]). So `cmd /c bash -c "rm -rf ~"` runs `bash -c "rm -rf
/// ~"` from any shell, not `bash -c rm -rf ~`. PowerShell quotes a word with
/// white space outside the quotes it holds and leaves those as they are (as
/// it does for `cmd.exe` in every mode of passing arguments); a POSIX shell
/// on Windows (Cygwin, MSYS2) quotes one with white space or a quote, and
/// puts `\` before each quote in it, as the C runtime reads them. A word only
/// known when it runs stays one, where it stands.
pub(super) fn command_line(args: &[Arg], shell: Shell) -> Vec<Arg> {
    let mut words = Vec::new();
    let mut line: Vec<String> = Vec::new();
    for arg in args {
        if let Some(text) = arg.known() {
            line.push(quoted_for_cmd(text, shell));
            continue;
        }
        let split = native::words("cmd", &words, &line.join(" "));
        words.extend(split.into_iter().map(Arg::Known));
        line.clear();
        words.push(arg.clone());
    }
    let split = native::words("cmd", &words, &line.join(" "));
    words.extend(split.into_iter().map(Arg::Known));
    words
}

/// `word` as `shell` writes it on the command line it hands `cmd` (see
/// [`command_line`]).
pub(super) fn quoted_for_cmd(word: &str, shell: Shell) -> String {
    let powershell = shell == Shell::PowerShell;
    let mut inside = false;
    let quote = word.is_empty()
        || word.chars().any(|c| {
            if c == '"' {
                inside = !inside;
                !powershell
            } else {
                c.is_whitespace() && !(powershell && inside)
            }
        });
    if !quote {
        return word.to_string();
    }
    if powershell {
        return format!("\"{word}\"");
    }
    // The C runtime's escapes: the backslashes before a quote doubled and
    // one more for the quote, and those at the end doubled before the
    // closing quote.
    let mut text = String::with_capacity(word.len() + 2);
    text.push('"');
    let mut backslashes = 0;
    for c in word.chars() {
        if c == '"' {
            text.extend(std::iter::repeat_n('\\', backslashes + 1));
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        text.push(c);
    }
    text.extend(std::iter::repeat_n('\\', backslashes));
    text.push('"');
    text
}

/// `powershell` and `pwsh`: `-Command` (or, in Windows PowerShell, a first
/// argument that is not a parameter) runs the rest; `-EncodedCommand` runs
/// what cannot be read; `-File` runs a script file; with none of them it
/// reads commands from its input.
/// `-WorkingDirectory` (`-wd`) starts the script in a folder of its own.
pub(crate) fn powershell(args: &[Arg]) -> Launch {
    let (entry, folder) = powershell_entry(args);
    match entry {
        Entry::Launch(launch @ Launch::Script(..)) => in_folder(folder, launch),
        Entry::Launch(launch) => launch,
        Entry::File => Launch::Itself,
        Entry::Rest(rest) => in_folder(folder, Launch::Script(Shell::PowerShell, join(rest))),
    }
}

/// How `powershell` and `pwsh` start, before it is a [`Launch`].
pub(super) enum Entry<'a> {
    /// What the arguments make it do.
    Launch(Launch),
    /// `-File name`, with the name known now: it runs that script file.
    File,
    /// A first word that is not a parameter, with the words after it: run as
    /// a command.
    Rest(&'a [Arg]),
}

/// [`Entry`], with the folder `-WorkingDirectory` (`-wd`) names, the last
/// one given before the entry.
pub(super) fn powershell_entry(args: &[Arg]) -> (Entry<'_>, Option<Arg>) {
    let mut folder = None;
    let entry = powershell_entry_in(args, &mut folder);
    (entry, folder)
}

pub(super) fn powershell_entry_in<'a>(args: &'a [Arg], folder: &mut Option<Arg>) -> Entry<'a> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            return Entry::Rest(&args[at..]);
        };
        // pwsh takes `--wd` as `-wd`: a second dash after the first is
        // dropped before the name is matched.
        let Some(name) = text
            .strip_prefix('-')
            .map(|name| name.strip_prefix('-').unwrap_or(name))
            .or_else(|| text.strip_prefix('/'))
        else {
            return Entry::Rest(&args[at..]);
        };
        // `-File:name`: the value joined to the parameter.
        if let Some((param, value)) = name.split_once(':') {
            let param = param.to_ascii_lowercase();
            if !value.is_empty() && !param.is_empty() && "file".starts_with(&param) {
                return Entry::File;
            }
            // `-wd:DIR`, `-wo:DIR`.
            if !value.is_empty() && working_directory(&param) {
                *folder = Some(Arg::Known(value.to_string()));
                at += 1;
                continue;
            }
        }
        let name = name.trim_end_matches(':').to_ascii_lowercase();
        if name.is_empty() {
            return Entry::Launch(Launch::Reads(Reads::Shell));
        }
        if matches!(name.as_str(), "help" | "h" | "?") {
            return Entry::Launch(Launch::Itself);
        }
        // `-Version 2` picks the engine and the command after it still runs;
        // `-Version` alone prints the version.
        if name == "v" || (name.len() >= 2 && "version".starts_with(&name)) {
            let value = args
                .get(at + 1)
                .and_then(Arg::known)
                .is_some_and(|next| !next.starts_with(['-', '/']));
            if !value {
                return Entry::Launch(Launch::Itself);
            }
            at += 2;
        } else if matches!(name.as_str(), "ex" | "ep")
            || (name.len() >= 3 && "executionpolicy".starts_with(&name))
        {
            at += 2;
        } else if name == "e"
            || name == "ec"
            || (name.len() >= 2 && "encodedcommand".starts_with(&name))
        {
            return Entry::Launch(Launch::Encoded);
        } else if "command".starts_with(&name) {
            let rest = &args[at + 1..];
            return Entry::Launch(match rest {
                [] => Launch::Itself,
                [only] if only.known() == Some("-") => Launch::Reads(Reads::Shell),
                rest => Launch::Script(Shell::PowerShell, join(rest)),
            });
        } else if "file".starts_with(&name) {
            return match args.get(at + 1) {
                Some(Arg::Known(stdin)) if is_stdin(stdin) => {
                    Entry::Launch(Launch::Reads(Reads::Shell))
                }
                Some(Arg::Known(_)) => Entry::File,
                None => Entry::Launch(Launch::Itself),
                Some(script) => Entry::Launch(Launch::Script(Shell::PowerShell, script.clone())),
            };
        } else if working_directory(&name)
            || matches!(
                name.as_str(),
                "windowstyle"
                    | "w"
                    | "win"
                    | "configurationname"
                    | "outputformat"
                    | "of"
                    | "o"
                    | "inputformat"
                    | "if"
                    | "settingsfile"
                    | "custompipename"
            )
        {
            if working_directory(&name) {
                *folder = args.get(at + 1).cloned();
            }
            at += 2;
        } else {
            at += 1;
        }
    }
    Entry::Launch(Launch::Reads(Reads::Shell))
}

/// Whether `name`, a parameter of `pwsh` or `powershell` in lower case,
/// is `-WorkingDirectory`: `-wd`, or any prefix of it from `-wo` on, as
/// pwsh matches it.
pub(super) fn working_directory(name: &str) -> bool {
    name == "wd"
        || (name.len() >= 2 && name.starts_with("wo") && "workingdirectory".starts_with(name))
}

/// `Start-Process`: the program in `-FilePath` (or its aliases `-Path` and
/// `-PSPath`; or first), its arguments in `-ArgumentList` (or after it), split
/// again by the program (see [`native::words`]), and `-Verb RunAs` to run it
/// elevated. Every other parameter that takes a value takes it
/// (`-WindowStyle Hidden`).
pub(crate) fn start_process(unit: &Unit) -> Launch {
    let params = Params::start_process(&unit.args);
    let mut positional = params.positional.iter();
    let program = params
        .values(&["filepath"])
        .first()
        .copied()
        .or_else(|| positional.next().copied());
    let Some(program) = program else {
        return Launch::Itself;
    };
    // The arguments are joined into one command line, which the program
    // splits by its own rules: a run of strings known now is split as one.
    let key = program
        .known()
        .map(|program| unit::key(program, Shell::PowerShell))
        .unwrap_or_default();
    let mut args = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    for arg in params
        .values(&["argumentlist"])
        .into_iter()
        .chain(positional.copied())
    {
        if let Arg::Known(text) = arg {
            line.push(text);
            continue;
        }
        let words = native::words(&key, &args, &line.join(" "));
        args.extend(words.into_iter().map(Arg::Known));
        line.clear();
        args.push(arg.clone());
    }
    let words = native::words(&key, &args, &line.join(" "));
    args.extend(words.into_iter().map(Arg::Known));
    let mut wrappers = unit.wrappers.clone();
    wrappers.push("start-process".to_string());
    if params.values(&["verb"]).iter().any(|verb| {
        verb.known()
            .is_some_and(|verb| verb.eq_ignore_ascii_case("runas"))
    }) {
        wrappers.push("runas".to_string());
    }
    // `-WorkingDirectory` starts the program in a folder of its own.
    let folder = params
        .values(&["workingdirectory"])
        .last()
        .map(|folder| (*folder).clone());
    let launch = Launch::Replace(Box::new(Unit {
        wrappers,
        // `-Environment @{ BASH_ENV = … }` is for the program it starts.
        startup: Rc::clone(&unit.startup),
        depth: unit.depth,
        // Its arguments are not the unit's.
        ..Unit::new(unit.shell, program.clone(), args, unit.stage)
    }));
    in_folder(folder, launch)
}

/// cmd's `start`: a quoted title first, its `/` options, then the program,
/// which `/d DIR` (also `/dDIR`) starts in `DIR`.
pub(crate) fn start(args: &[Arg]) -> Launch {
    let mut folder = None;
    let mut at = 0;
    if args
        .first()
        .and_then(Arg::known)
        .is_some_and(|title| title.is_empty() || title.contains(char::is_whitespace))
    {
        at = 1;
    }
    while let Some(arg) = args.get(at) {
        match arg.known().map(str::to_ascii_lowercase) {
            Some(text) if text == "/d" => {
                folder = args.get(at + 1).cloned();
                at += 2;
            }
            Some(text) if matches!(text.as_str(), "/affinity" | "/node") => at += 2,
            Some(text) if text.starts_with("/d") => {
                folder = arg.known().map(|text| Arg::Known(text[2..].to_string()));
                at += 1;
            }
            Some(text) if text.starts_with('/') => at += 1,
            _ => return in_folder(folder, Launch::Runs(at)),
        }
    }
    Launch::Itself
}
