// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! `rake`, `rails` and their templates: which arguments run code or load
//! files of the project.

use super::{fetched, is_ruby, ruby_script, Launch};
use crate::inline;
use crate::unit::{Arg, Reads};

/// The `rails` or `rake` that `key` and `args` start, with the arguments it is
/// given: `rails` and `rake` themselves, `spring rails …` and `spring rake …`
/// (a word of `spring` only known when it runs may be either, `Err`), and a
/// Ruby that runs their file (`ruby bin/rails …`).
pub(crate) fn rails_or_rake<'a>(
    key: &str,
    args: &'a [Arg],
) -> Option<Result<(bool, &'a [Arg]), &'a Arg>> {
    match key {
        "rails" => Some(Ok((true, args))),
        "rake" => Some(Ok((false, args))),
        "spring" => {
            let (first, rest) = args.split_first()?;
            match first.known() {
                Some("rails") => Some(Ok((true, rest))),
                Some("rake") => Some(Ok((false, rest))),
                Some(_) => None,
                None => Some(Err(first)),
            }
        }
        key if is_ruby(key) => {
            // Where it is looked up is not told, and Windows and macOS read a
            // file's name in any case.
            let (name, rest) = ruby_script(key, args)?;
            match name.as_str() {
                "rails" => Some(Ok((true, rest))),
                "rake" => Some(Ok((false, rest))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// rake's long options, by what they take: the code they run, a value that
/// is not code, a value only given joined (`--jobs=4`), or nothing.
pub(super) const RAKE_CODE: [&str; 3] = ["execute", "execute-print", "execute-continue"];

pub(super) const RAKE_VALUE: [&str; 5] = [
    "libdir",
    "rakelibdir",
    "rakelib",
    "require",
    "suppress-backtrace",
];

pub(super) const RAKE_OPTIONAL: [&str; 9] = [
    "describe",
    "directory",
    "jobs",
    "job-stats",
    "rakefile",
    "tasks",
    "where",
    "backtrace",
    "trace",
];

pub(super) const RAKE_FLAG: [&str; 18] = [
    "all",
    "build-all",
    "comments",
    "dry-run",
    "multitask",
    "no-search",
    "nosearch",
    "prereqs",
    "quiet",
    "rules",
    "silent",
    "system",
    "no-system",
    "nosystem",
    "verbose",
    "version",
    "no-deprecation-warnings",
    "help",
];

/// The long option of rake that `name`, as written or by the start of its
/// name only one option has, stands for (`--execute-p` is `--execute-print`,
/// as `OptionParser` reads it); `None` for a name that no option or more than
/// one starts with.
pub(super) fn rake_long(name: &str) -> Option<&'static str> {
    let all = || {
        RAKE_CODE
            .iter()
            .chain(&RAKE_VALUE)
            .chain(&RAKE_OPTIONAL)
            .chain(&RAKE_FLAG)
            .copied()
    };
    if let Some(exact) = all().find(|known| *known == name) {
        return Some(exact);
    }
    let mut starts = all().filter(|known| !name.is_empty() && known.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(first)
}

/// Inline rake code and whether every option could be interpreted.
#[derive(Default)]
struct RakeOptions {
    pieces: Vec<Arg>,
    unplaced: bool,
}

/// Read the options of rake in `args`. They are read as `OptionParser` reads
/// them: a short one in a bundle (`-qe CODE`), taking the rest of its word,
/// or the next word, as its value when it needs one (`e`, `p`, `E`, `I`,
/// `R`, `r`); one that may have a value (`D`, `C`, `j`, `f`, `T`, `W`, and
/// `--describe`, `--directory`, `--jobs`, `--job-stats`, `--rakefile`,
/// `--tasks`, `--where`: those written `-f [FILE]`) takes the rest of its
/// word, or the next word when that does not start with a dash, while
/// `--trace=[OUT]` and `--backtrace=[OUT]` take only what follows an `=`; a
/// long one is read by any start of its name only it has.
fn rake_options(args: &[Arg]) -> RakeOptions {
    let mut reading = RakeReading {
        words: args.iter().peekable(),
        found: RakeOptions::default(),
    };
    while let Some(arg) = reading.words.next() {
        let Some(text) = arg.known() else {
            reading.found.unplaced = true;
            break;
        };
        if text == "--" {
            reading.found.unplaced |= reading.words.any(|arg| arg.known().is_none());
            break;
        }
        let placed = if let Some(long) = text.strip_prefix("--") {
            reading.long_option(long)
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            reading.bundle(bundle)
        } else {
            true
        };
        if !placed {
            break;
        }
    }
    reading.found
}

/// The options of a rake line being read, one word at a time.
struct RakeReading<'a> {
    words: std::iter::Peekable<std::slice::Iter<'a, Arg>>,
    found: RakeOptions,
}

impl RakeReading<'_> {
    /// The value an option that may have one takes: the next word, when it
    /// does not start with a dash.
    fn skip_optional(&mut self) {
        if self
            .words
            .peek()
            .is_some_and(|arg| arg.known().is_none_or(|word| !word.starts_with('-')))
        {
            self.words.next();
        }
    }

    /// Read the long option `long`, the word without its `--`: whether it
    /// could be placed.
    fn long_option(&mut self, long: &str) -> bool {
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        let Some(name) = rake_long(name) else {
            self.found.unplaced = true;
            return false;
        };
        if name == "require" {
            self.found.unplaced = true;
            return false;
        }
        if RAKE_CODE.contains(&name) {
            let code = value
                .map(|text| Arg::Known(text.to_string()))
                .or_else(|| self.words.next().cloned());
            self.found.pieces.extend(code);
        } else if value.is_none() {
            if RAKE_VALUE.contains(&name) {
                self.words.next();
            } else if RAKE_OPTIONAL.contains(&name) && !matches!(name, "backtrace" | "trace") {
                self.skip_optional();
            }
        }
        true
    }

    /// Read the letters of the bundle of short options `bundle`: whether they
    /// could be placed.
    fn bundle(&mut self, bundle: &str) -> bool {
        for (at, letter) in bundle.char_indices() {
            let rest = &bundle[at + letter.len_utf8()..];
            match letter {
                'r' => {
                    self.found.unplaced = true;
                    return false;
                }
                'I' | 'R' => {
                    if rest.is_empty() {
                        self.words.next();
                    }
                    break;
                }
                'e' | 'p' | 'E' => {
                    let value = if rest.is_empty() {
                        self.words.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    self.found.pieces.extend(value);
                    break;
                }
                'D' | 'C' | 'j' | 'f' | 'T' | 'W' => {
                    if rest.is_empty() {
                        self.skip_optional();
                    }
                    break;
                }
                'g' | 'G' => {}
                'A' | 'B' | 'n' | 'm' | 'N' | 'P' | 'q' | 's' | 't' | 'v' | 'V' | 'X' | 'h'
                | 'H' => {}
                _ => {
                    self.found.unplaced = true;
                    return false;
                }
            }
        }
        true
    }
}

/// `rake -e CODE` (`--execute`, and `-p`, `--execute-print`, `-E`,
/// `--execute-continue`, with the code joined or after `=`) runs Ruby code,
/// read as `ruby -e` reads it but never whole: rake loads its own libraries
/// first. An unresolved argument or a library to load (`-r`) leaves the code unknown.
pub(crate) fn rake(args: &[Arg]) -> Launch {
    let read = rake_options(args);
    if read.unplaced {
        return Launch::Reads(Reads::Interpreter);
    }
    if let Some(launch) = template(args) {
        return launch;
    }
    if read.pieces.is_empty() {
        return Launch::Itself;
    }
    Launch::Inline(
        inline::Language::Ruby,
        inline::Code {
            pieces: read.pieces,
            ..inline::Code::default()
        },
    )
}

/// The value of a `LOCATION=…` argument, the name in any case (Windows reads
/// the names of its variables so).
pub(super) fn location_argument(text: &str) -> Option<&str> {
    let (name, value) = text.split_once('=')?;
    name.eq_ignore_ascii_case("LOCATION").then_some(value)
}

/// Whether a word of `args` is the rake task of a template, with the
/// arguments a task may be given (`app:template[x]`).
pub(super) fn names_template(args: &[Arg]) -> bool {
    args.iter().any(|arg| {
        arg.known().is_some_and(|text| {
            // A task by its scope (`rake:app:template`, `^app:template`).
            let task = text.split('[').next().unwrap_or(text);
            let task = task.trim_start_matches('^');
            let task = task.strip_prefix("rake:").unwrap_or(task);
            matches!(task, "app:template" | "rails:template")
        })
    })
}

/// `rake rails:template LOCATION=URL` and `rails app:template LOCATION=URL`
/// run the template at `LOCATION`: a download when it is a URL, code the
/// guard does not read otherwise.
pub(super) fn template(args: &[Arg]) -> Option<Launch> {
    if !names_template(args) {
        return None;
    }
    args.iter().find_map(|arg| {
        let location = location_argument(arg.known()?)?;
        Some(template_at(location))
    })
}

/// `rake app:template` and `rails app:template` read `LOCATION` from the
/// environment too, when no argument gives it: the launch of the template it
/// names (one only known when it runs is code the guard does not read).
pub(crate) fn template_from(args: &[Arg], location: Option<&Arg>) -> Option<Launch> {
    let location = location?;
    let given = args.iter().any(|arg| {
        arg.known()
            .is_some_and(|text| location_argument(text).is_some())
    });
    if !names_template(args) || given {
        return None;
    }
    Some(match location.known() {
        Some(text) => template_at(text),
        None => Launch::Unread(location.clone()),
    })
}

/// The launch of a template at `location`.
pub(super) fn template_at(location: &str) -> Launch {
    if fetched(location) && !location.starts_with("jsr:") {
        Launch::Downloaded
    } else {
        Launch::Reads(Reads::Interpreter)
    }
}

/// Rails' own commands, which it runs itself; anything else it hands to
/// rake, with its options.
pub(super) const RAILS_COMMANDS: [&str; 24] = [
    "server",
    "s",
    "generate",
    "g",
    "new",
    "test",
    "t",
    "console",
    "c",
    "runner",
    "r",
    "dbconsole",
    "db",
    "routes",
    "credentials",
    "destroy",
    "d",
    "plugin",
    "version",
    "help",
    "notes",
    "secret",
    "initializers",
    "-h",
];

/// Whether the first word of `rails`' arguments is a command of its own.
pub(super) fn rails_own(args: &[Arg]) -> bool {
    args.first().and_then(Arg::known).is_some_and(|word| {
        RAILS_COMMANDS.contains(&word) || word == "--version" || RAILS_NAMESPACED.contains(&word)
    })
}

/// The commands of rails of its own that stand in a namespace (`rails
/// credentials:edit`), where a namespace of rake's (`db:migrate`) is rake's.
pub(super) const RAILS_NAMESPACED: [&str; 8] = [
    "credentials:edit",
    "secrets:edit",
    "credentials:show",
    "credentials:diff",
    "credentials:fetch",
    "encrypted:edit",
    "encrypted:show",
    "db:system:change",
];

/// `rails runner CODE` (`r`) and `rails console` (`c`) run Ruby, with the
/// application loaded first: code the guard does not read. `rails new` runs
/// the template its `-m` names, a download when it is a URL. Any other
/// command not Rails' own (`rails db:migrate`, `rails -e CODE`) it hands to
/// rake with its options, which are read as rake's.
pub(crate) fn rails(args: &[Arg]) -> Launch {
    let first = args.first().and_then(Arg::known);
    match first {
        Some("runner" | "r" | "console" | "c" | "dbconsole" | "db") => {
            Launch::Reads(Reads::Interpreter)
        }
        Some("new") => rails_template(args).unwrap_or(Launch::Itself),
        // `rails plugin new NAME -m TEMPLATE` runs the template too.
        Some("plugin") if args.get(1).and_then(Arg::known) == Some("new") => {
            rails_template(args).unwrap_or(Launch::Itself)
        }
        _ if rails_own(args) => Launch::Itself,
        _ => rake(args),
    }
}

/// The template `rails new` is given with `-m`, `-mURL`, `--template URL` or
/// `--template=URL`.
pub(super) fn rails_template(args: &[Arg]) -> Option<Launch> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.known()?;
        let value = if let Some(joined) = text.strip_prefix("--template=") {
            Some(joined.to_string())
        } else if let Some(joined) = text.strip_prefix("-m").filter(|rest| !rest.is_empty()) {
            Some(joined.to_string())
        } else if matches!(text, "-m" | "--template") {
            Some(iter.next()?.text().to_string())
        } else {
            None
        };
        if let Some(location) = value {
            return Some(template_at(&location));
        }
    }
    None
}
