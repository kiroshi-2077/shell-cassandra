// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What fish runs: its `-c` commands, the init commands and the options that
//! may hold them.

use super::{generic_script, Launch};
use crate::fish::{self, Spelling};
use crate::unit::Arg;
use crate::Shell;

/// What fish is given to run, in the order it runs it: the commands of
/// `-C` (`--init-command`), then those of `-c` (`--command`), each by where
/// it is (a long option by any prefix of its name that no other starts
/// with, a value as the word after it or attached), and a word only known
/// when it runs among the options, which may be one.
pub(crate) struct FishCodes {
    pub codes: Vec<Arg>,
    /// How many of them are `-c`'s: with none, fish goes on to run what it
    /// is handed, or to read its input.
    pub commands: usize,
    pub unknown: Option<Arg>,
    /// The files it writes its own output to: `-o` (`--debug-output`) the
    /// debug output, `-p` (`--profile`) and `--profile-startup` the profile
    /// of what it runs, each a file as `getopt_long` reads its value.
    pub files: Vec<Arg>,
}

pub(super) const FISH_LONG: [&str; 17] = [
    "command",
    "init-command",
    "debug",
    "debug-output",
    "debug-stack-frames",
    "features",
    "help",
    "interactive",
    "login",
    "no-config",
    "no-execute",
    "print-debug-categories",
    "print-rusage-self",
    "private",
    "profile",
    "profile-startup",
    "version",
];

/// The long option of fish that `name` names: exactly, or by the one option
/// it is a prefix of.
pub(super) fn fish_option(name: &str) -> Option<&'static str> {
    if let Some(exact) = FISH_LONG.iter().find(|full| **full == name) {
        return Some(exact);
    }
    let mut starts = FISH_LONG
        .iter()
        .filter(|full| !name.is_empty() && full.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// Whether the long option `option` of fish takes a value.
pub(super) fn fish_valued(option: &str) -> bool {
    matches!(
        option,
        "command"
            | "init-command"
            | "debug"
            | "debug-output"
            | "debug-stack-frames"
            | "features"
            | "profile"
            | "profile-startup"
    )
}

pub(crate) fn fish_codes(args: &[Arg]) -> FishCodes {
    let mut init = Vec::new();
    let mut commands = Vec::new();
    let mut files = Vec::new();
    let mut unknown = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            unknown.get_or_insert_with(|| arg.clone());
            continue;
        };
        if text == "--" || text == "-" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            let Some(option) = fish_option(name) else {
                unknown.get_or_insert_with(|| arg.clone());
                continue;
            };
            if !fish_valued(option) {
                continue;
            }
            let found = match value {
                Some(value) => Some(Arg::Known(value.to_string())),
                None => iter.next().cloned(),
            };
            match (option, found) {
                ("command", Some(code)) => commands.push(code),
                ("init-command", Some(code)) => init.push(code),
                ("debug-output" | "profile" | "profile-startup", Some(file)) => {
                    files.push(file);
                }
                _ => {}
            }
            continue;
        }
        if text.len() > 1 && text.starts_with('-') {
            let letters = &text[1..];
            for (at, letter) in letters.char_indices() {
                let rest = &letters[at + letter.len_utf8()..];
                if "cCdDfop".contains(letter) {
                    let found = if rest.is_empty() {
                        iter.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    match (letter, found) {
                        ('c', Some(code)) => commands.push(code),
                        ('C', Some(code)) => init.push(code),
                        ('o' | 'p', Some(file)) => files.push(file),
                        _ => {}
                    }
                    break;
                }
            }
            continue;
        }
        break;
    }
    let count = commands.len();
    init.extend(commands);
    FishCodes {
        codes: init,
        commands: count,
        unknown,
        files,
    }
}

/// What fish does with what it is given to run: all of it is one script, as
/// fish reads every command in one parser, so a `cd` or a `set` carries to
/// the next, and each is read on its own besides, as fish parses each alone,
/// so that no construct that the shell grammar reads across the joins of
/// them (a heredoc, a quote, a backtick, a backslash) hides the next: a line
/// with many (see `MAX_FISH_CODES`) is not read. A command only known when
/// it runs is another, and a word only known when it runs among the options
/// makes the line unknown. With no `-c`, fish runs what it is handed
/// besides, or reads its input, which is unknown for a script named by a
/// relative path, since the `-C` commands may have changed the folder.
/// `None` when it is given no command.
pub(super) fn fish(key: &str, args: &[Arg]) -> Option<Launch> {
    let FishCodes {
        codes,
        commands: given,
        unknown,
        ..
    } = fish_codes(args);
    if codes.is_empty() {
        return unknown.map(Launch::Unread);
    }
    // What fish reads in a way the grammar does not is spelled the grammar's
    // way; what cannot be is read as written, and the line is unknown.
    let mut unsure = false;
    let codes: Vec<Arg> = codes
        .into_iter()
        .map(|code| match &code {
            Arg::Known(text) => match fish::to_posix(text) {
                Spelling::Same => code,
                Spelling::Other(spelled) => Arg::Known(spelled),
                Spelling::Unsure => {
                    unsure = true;
                    code
                }
            },
            _ => code,
        })
        .collect();
    let launch = if codes.len() == 1 && unknown.is_none() {
        let code = codes.into_iter().next()?;
        Launch::Script(Shell::Posix, code)
    } else {
        let known: Vec<&str> = codes.iter().filter_map(Arg::known).collect();
        let mut commands: Vec<Arg> = Vec::new();
        if known.len() > 1 {
            commands.push(Arg::Known(known.join("\n")));
        }
        commands.extend(codes);
        commands.extend(unknown.map(|word| Arg::Unknown(word.text().to_string())));
        Launch::Commands {
            shell: Shell::Posix,
            commands,
            moves: false,
        }
    };
    let launch = if given > 0 {
        launch
    } else {
        let mut script = None;
        let mut then = generic_script(key, args, &mut script);
        if let (Some(script), Launch::Itself) = (script, &then) {
            if !script
                .known()
                .is_some_and(|text| text.starts_with(['/', '~']))
            {
                then = Launch::Unread(script);
            }
        }
        Launch::Either(Box::new(launch), Box::new(then))
    };
    Some(if unsure {
        Launch::Unsure(UNREAD_FISH, Box::new(launch))
    } else {
        launch
    })
}

/// What a line says of a command fish is given that it reads in a way the
/// grammar cannot be handed exactly.
pub(crate) const UNREAD_FISH: &str = "holds fish syntax the guard does not read";
