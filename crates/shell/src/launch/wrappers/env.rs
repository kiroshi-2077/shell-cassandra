// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! `env`: its assignments, options and `-S` string, and the variables a
//! wrapper sets for the program it runs.

use super::{getopt, in_folder, is_assignment_word, Launch, Word, ENV_OPTIONS};
use crate::unit::{Arg, Unit};
use crate::{unit, Shell};

/// The command `rsync -e` (`--rsh`) runs: also at the end of a bundle
/// (`-avze 'ssh -p 22'`) or joined (`-essh`, `--rsh=ssh`).
pub(crate) fn rsh(args: &[Arg]) -> Option<Arg> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        if let Some(command) = text.strip_prefix("--rsh=") {
            return Some(Arg::Known(command.to_string()));
        }
        if text == "--rsh" {
            return iter.next().cloned();
        }
        if let Some(bundle) = text
            .strip_prefix('-')
            .filter(|bundle| !bundle.starts_with('-'))
        {
            if bundle.ends_with('e') {
                return iter.next().cloned();
            }
            if let Some(command) = bundle.strip_prefix('e').filter(|rest| !rest.is_empty()) {
                return Some(Arg::Known(command.to_string()));
            }
        }
    }
    None
}

/// `env`: assignments and options, then the program. `-C DIR` (`--chdir`)
/// starts it in `DIR`. `-S STRING` (`--split-string`) splits `STRING` into
/// words and reads them again as `env`'s own arguments, in its place: the
/// options in it too (`env -S '-C / rm -rf etc'`). The options are read as
/// GNU `getopt_long` reads them: in a bundle (`-iC DIR`), with the value
/// joined (`-CDIR`, `-S'…'`) and a long one by any prefix that names it
/// alone (`--ch DIR`, `--chd=DIR`).
pub(crate) fn env(unit: &Unit) -> Launch {
    let args = unit.args.as_slice();
    let mut folder = None;
    let mut options = true;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") if options => {
                options = false;
                at += 1;
            }
            // `-` alone is `-i`.
            Some("-") if options => at += 1,
            Some(text) if options && text.len() > 1 && text.starts_with('-') => {
                let (word, option) = getopt(text, args.get(at + 1), &ENV_OPTIONS);
                let used = if matches!(word, Word::Value) { 2 } else { 1 };
                match option {
                    Some(("chdir", value)) => folder = value,
                    Some(("split-string", value)) => {
                        return split_string(unit, at, used, value, folder);
                    }
                    _ => {}
                }
                at += used;
            }
            Some(text) if text.contains('=') && !text.starts_with('=') => at += 1,
            // `X=$(f)`, `PATH=$PATH:/x`: a value only known when it runs
            // makes the word an assignment all the same.
            None if is_assignment_word(arg) => at += 1,
            _ => return in_folder(folder, Launch::Runs(at)),
        }
    }
    Launch::Itself
}

/// `env -S STRING` at `at`, the option and its value taking `used` words:
/// `env` again, with the words of the string in their place. A string only
/// known when it runs runs a command only known when it runs, and a word
/// with a `${NAME}` that `env` fills in from its environment is a word only
/// known when it runs (`rm -rf ${HOME}` deletes a path only known when it
/// runs). A string `env` refuses to split (another `$`, an escape it does not know, a quote left
/// open) runs nothing, as `env` stops there; it is still read as the shell
/// line it looks like, so a line that only differs from a working one by a
/// typo is not taken as safe.
pub(super) fn split_string(
    unit: &Unit,
    at: usize,
    used: usize,
    value: Option<Arg>,
    folder: Option<Arg>,
) -> Launch {
    let Some(value) = value else {
        return Launch::Itself;
    };
    let Some(text) = value.known() else {
        return in_folder(folder, Launch::Script(Shell::Posix, value));
    };
    let Ok(words) = env_split(text) else {
        return in_folder(folder, Launch::Script(Shell::Posix, value));
    };
    let mut again = unit.clone();
    again.args = unit.args[..at]
        .iter()
        .cloned()
        .chain(words)
        .chain(
            unit.args
                .get(at + used..)
                .unwrap_or_default()
                .iter()
                .cloned(),
        )
        .collect();
    Launch::Replace(Box::new(again))
}

/// `env` refuses an `env -S` string and runs nothing: a `$` not followed by
/// `{NAME}`, an escape it does not know, a quote left open.
pub(super) struct Refused;

/// The words `env -S` splits `text` into: at blanks, with `'…'` and `"…"`
/// quoting, the escapes of `\`, a `#` that starts a word ending the string,
/// and `\c` ending it too. GNU's and BSD's `env` both refuse a string they
/// cannot split so, and both fill in `${NAME}` outside single quotes, in
/// the word it stands in: such a word is only known when it runs.
pub(super) fn env_split(text: &str) -> Result<Vec<Arg>, Refused> {
    let mut words = Vec::new();
    let mut word = String::new();
    // Whether a word has started, though it may be empty (`''`).
    let mut started = false;
    // Whether the word fills in a `${NAME}`.
    let mut expands = false;
    let mut end = |word: &mut String, expands: &mut bool| {
        let word = std::mem::take(word);
        words.push(if std::mem::take(expands) {
            Arg::Unknown(word)
        } else {
            Arg::Known(word)
        });
    };
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, c) if c.is_whitespace() => {
                if started {
                    end(&mut word, &mut expands);
                    started = false;
                }
            }
            (None, '#') if !started => break,
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (Some(open), c) if c == open => quote = None,
            (Some('\''), '\\') => match chars.next().ok_or(Refused)? {
                c @ ('\\' | '\'') => word.push(c),
                c => {
                    word.push('\\');
                    word.push(c);
                }
            },
            (Some('\''), c) => word.push(c),
            (_, '$') => {
                word.push_str(&variable(&mut chars)?);
                expands = true;
                started = true;
            }
            (_, '\\') => {
                let escaped = match chars.next().ok_or(Refused)? {
                    c @ ('\\' | '\'' | '"' | '#' | '$') => c,
                    '_' if quote.is_none() => {
                        if started {
                            end(&mut word, &mut expands);
                            started = false;
                        }
                        continue;
                    }
                    '_' => ' ',
                    'c' if quote.is_none() => break,
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'v' => '\u{b}',
                    _ => return Err(Refused),
                };
                word.push(escaped);
                started = true;
            }
            (_, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err(Refused);
    }
    if started {
        end(&mut word, &mut expands);
    }
    Ok(words)
}

/// Reads the `{NAME}` after a `$` in an `env -S` string from `chars`: a
/// name that starts with a letter or `_` and goes on with letters, digits
/// and `_`, closed by `}`. Anything else `env` refuses. It gives `${NAME}`
/// back, as written.
pub(super) fn variable(chars: &mut std::str::Chars<'_>) -> Result<String, Refused> {
    if chars.next() != Some('{') {
        return Err(Refused);
    }
    let mut name = String::from("${");
    loop {
        match chars.next() {
            Some('}') if name.len() > 2 => {
                name.push('}');
                return Ok(name);
            }
            Some(c)
                if c == '_'
                    || c.is_ascii_alphabetic()
                    || (name.len() > 2 && c.is_ascii_digit()) =>
            {
                name.push(c);
            }
            _ => return Err(Refused),
        }
    }
}

/// The value the wrapper's own word `arg` gives the variable `name`:
/// `NAME=value` is the value; a word whose value is only known when it runs
/// (`NAME=$x`, `NAME="$(f)"`), or that appends (`NAME+=value`, to what the
/// line may not know), is only known when it runs, kept as written.
pub(super) fn value_of(arg: &Arg, name: &str) -> Option<Arg> {
    match arg {
        Arg::Known(text) => {
            let rest = text.strip_prefix(name)?;
            if let Some(value) = rest.strip_prefix('=') {
                Some(Arg::Known(value.to_string()))
            } else {
                rest.starts_with("+=").then(|| Arg::Unknown(text.clone()))
            }
        }
        Arg::Unknown(text) => {
            let rest = text.strip_prefix(name)?;
            (rest.starts_with('=') || rest.starts_with("+=")).then(|| arg.clone())
        }
        Arg::Template { source, .. } => {
            let rest = source.strip_prefix(name)?;
            (rest.starts_with('=') || rest.starts_with("+=")).then(|| arg.clone())
        }
        Arg::Input | Arg::Null => None,
    }
}

/// The most values of `npm_config_call` one runner reads, each a command it
/// may run: a line that sets more of them is a command only known when it
/// runs.
pub(super) const MOST_CALLS: usize = 8;

/// What `npx` and `npm exec` run for the values the line gave
/// `npm_config_call`, every one of them: the commands, each a reading of the
/// runner, or a command only known when it runs past [`MOST_CALLS`] of them.
/// `None` when the line gave none.
pub(super) fn npm_call_readings(shell: Shell, unit: &Unit) -> Option<Launch> {
    let mut scripts: Vec<&Arg> = Vec::new();
    for (name, script) in unit.argument_variables.iter() {
        if unit::npm_call(name) && !scripts.contains(&script) {
            if scripts.len() == MOST_CALLS {
                let word = Arg::Unknown(script.text().to_string());
                return Some(Launch::Unread(word));
            }
            scripts.push(script);
        }
    }
    let mut launches = scripts
        .into_iter()
        .map(|script| Launch::Script(shell, script.clone()));
    let first = launches.next()?;
    Some(launches.fold(first, |both, next| {
        Launch::Either(Box::new(both), Box::new(next))
    }))
}

/// The values `NODE_OPTIONS` is given by the wrapper's own arguments, the
/// ones before the program at `start` (`env NODE_OPTIONS=… node`, `sudo
/// NODE_OPTIONS=… node`, `time NODE_OPTIONS=… node`). One only known when
/// it runs is kept as it is.
pub(crate) fn node_options(args: &[Arg], start: usize) -> Vec<Arg> {
    args.iter()
        .take(start)
        .filter_map(|arg| value_of(arg, "NODE_OPTIONS"))
        .collect()
}

/// The values `PYTHONPATH` is given by the wrapper's own arguments, as
/// [`node_options`] reads `NODE_OPTIONS`.
pub(crate) fn python_path(args: &[Arg], start: usize) -> Vec<Arg> {
    args.iter()
        .take(start)
        .filter_map(|arg| value_of(arg, "PYTHONPATH"))
        .collect()
}

/// The values `ZIPOPT` and `ZIP` are given by the wrapper's own arguments,
/// by name and in order, as [`node_options`] reads `NODE_OPTIONS`.
pub(crate) fn zip_env(args: &[Arg], start: usize) -> Vec<(&'static str, Arg)> {
    args.iter()
        .take(start)
        .flat_map(|arg| {
            ["ZIPOPT", "ZIP"]
                .into_iter()
                .filter_map(move |name| value_of(arg, name).map(|value| (name, value)))
        })
        .collect()
}

/// The variables `env` takes out of the environment of the program it runs
/// with `-u` (`--unset`, in a bundle, with the value joined or as the next
/// word, a long option by any start of its name), as [`env`] reads its
/// options: the words before the program at `start`. A name only known when
/// it runs is `None`, which may be any.
pub(crate) fn env_unset(args: &[Arg], start: usize) -> Vec<Option<String>> {
    let mut names = Vec::new();
    let mut at = 0;
    while at < start {
        let Some(text) = args.get(at).and_then(Arg::known) else {
            at += 1;
            continue;
        };
        if text == "--" {
            break;
        }
        if text.len() < 2 || !text.starts_with('-') {
            at += 1;
            continue;
        }
        let (word, option) = getopt(text, args.get(at + 1), &ENV_OPTIONS);
        if let Some(("unset", value)) = option {
            names.push(value.and_then(|value| value.known().map(str::to_string)));
        }
        at += if matches!(word, Word::Value) { 2 } else { 1 };
    }
    names
}

/// The values `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>` are given by the
/// wrapper's own arguments, by name, as [`node_options`] reads
/// `NODE_OPTIONS` (`env TF_CLI_ARGS=-destroy terraform apply`). One only
/// known when it runs is kept as it is.
pub(crate) fn tf_cli_args(args: &[Arg], start: usize) -> Vec<(String, Arg)> {
    args.iter()
        .take(start)
        .filter_map(|arg| {
            let (name, value) = match arg {
                // A `~` after the `=` of a word the shell may have left as it
                // was (`env GIT_CONFIG_GLOBAL='~/x'`) is read as a folder of
                // that name, as the walk reads a quoted `~` (see
                // [`unit::literal_settings_tilde`]).
                Arg::Known(text) => {
                    let (name, value) = text.split_once('=')?;
                    (name, unit::literal_settings_tilde(name, value))
                }
                Arg::Unknown(_) | Arg::Template { .. } => {
                    let (name, _) = arg.text().trim_start_matches(['"', '\'']).split_once('=')?;
                    (name, arg.clone())
                }
                Arg::Input | Arg::Null => return None,
            };
            unit::read_as_arguments(name).then(|| (name.to_string(), value))
        })
        .collect()
}
