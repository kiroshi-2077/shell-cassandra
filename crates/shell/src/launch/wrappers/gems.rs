// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! `gem`, `bundle`, `rvm` and `rbenv`: the files and commands they read or run.

use super::{after_options, packages, Launch, GEM_EXEC_VALUES};
use crate::unit::{Arg, Reads, Unit};
use crate::Shell;

/// `rvm-shell VERSION -c TEXT` runs TEXT in a shell, with the Ruby the version
/// picks first on `PATH`; the `-c` may stand in a bundle of flags (`-lc`), as a
/// shell reads it. Without one, it reads its commands from its input, as the
/// shell does.
pub(crate) fn rvm_shell(args: &[Arg]) -> Launch {
    let command = args.iter().position(|arg| {
        arg.known().is_some_and(|text| {
            text.strip_prefix('-')
                .is_some_and(|bundle| !bundle.starts_with('-') && bundle.contains('c'))
        })
    });
    match command.and_then(|at| args.get(at + 1)) {
        Some(text) => Launch::Script(Shell::Posix, text.clone()),
        None if command.is_some() => Launch::Itself,
        None => Launch::Reads(Reads::Shell),
    }
}

/// The commands of `rvm`, one of which as the first word is no version.
pub(super) const RVM_COMMANDS: [&str; 27] = [
    "use",
    "install",
    "uninstall",
    "reinstall",
    "remove",
    "list",
    "reload",
    "get",
    "info",
    "help",
    "gemset",
    "env",
    "cleanup",
    "current",
    "default",
    "alias",
    "implode",
    "upgrade",
    "repair",
    "rubygems",
    "requirements",
    "tools",
    "docs",
    "version",
    "fetch",
    "prepare",
    "mount",
];

/// The commands of `gem`.
pub(super) const GEM_COMMANDS: [&str; 36] = [
    "build",
    "cert",
    "check",
    "cleanup",
    "contents",
    "dependency",
    "environment",
    "exec",
    "fetch",
    "generate_index",
    "help",
    "info",
    "install",
    "list",
    "lock",
    "mirror",
    "open",
    "outdated",
    "owner",
    "pristine",
    "push",
    "query",
    "rdoc",
    "rebuild",
    "search",
    "server",
    "signin",
    "signout",
    "sources",
    "specification",
    "stale",
    "uninstall",
    "unpack",
    "update",
    "which",
    "yank",
];

/// The commands of `bundle`.
pub(super) const BUNDLE_COMMANDS: [&str; 31] = [
    "add", "binstubs", "cache", "check", "clean", "config", "console", "doctor", "env", "exec",
    "fund", "gem", "help", "info", "init", "inject", "install", "issue", "licenses", "list",
    "lock", "open", "outdated", "platform", "plugin", "pristine", "remove", "show", "update",
    "version", "viz",
];

/// The command of `names` that `word` is, as written or by the start of its
/// name only one has (`RubyGems` and Thor accept `inst` for `install`); `None`
/// for a word that starts none, or more than one.
pub(super) fn command_of(word: &str, names: &[&'static str]) -> Option<&'static str> {
    if let Some(exact) = names.iter().find(|name| **name == word) {
        return Some(exact);
    }
    let mut starts = names
        .iter()
        .filter(|name| !word.is_empty() && name.starts_with(word));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// Whether the subcommand of `bundle` in `args` is `open`, or the start of its
/// name that is no other command's: it opens a gem in the user's editor.
pub(crate) fn bundle_opens(key: &str, args: &[Arg]) -> bool {
    let values = packages::run_values(key).unwrap_or_default();
    bundle_word(args, values)
        .1
        .and_then(Arg::known)
        .and_then(bundle_command)
        == Some("open")
}

/// Whether the command of `gem` in `args` is `open`, or the start of its name
/// that is no other command's.
pub(crate) fn gem_opens(args: &[Arg]) -> bool {
    bundle_word(args, GEM_EXEC_VALUES)
        .1
        .and_then(Arg::known)
        .and_then(gem_command)
        == Some("open")
}

/// Whether the subcommand of `bundle` in `args` is `console`, or the start of
/// its name that is no other command's.
pub(super) fn bundle_console(args: &[Arg]) -> bool {
    let values = packages::run_values("bundle").unwrap_or_default();
    bundle_word(args, values)
        .1
        .and_then(Arg::known)
        .and_then(bundle_command)
        == Some("console")
}

/// The command of `gem` a word stands for.
pub(super) fn gem_command(word: &str) -> Option<&'static str> {
    match word {
        "i" => Some("install"),
        "login" => Some("signin"),
        "logout" => Some("signout"),
        word => command_of(word, &GEM_COMMANDS),
    }
}

/// The command of `bundle` a word stands for, with its aliases.
pub(super) fn bundle_command(word: &str) -> Option<&'static str> {
    match word {
        "c" => Some("check"),
        "i" => Some("install"),
        "ls" => Some("list"),
        "package" | "pack" => Some("cache"),
        word => command_of(word, &BUNDLE_COMMANDS),
    }
}

/// The arguments of `bundle` past the version `RubyGems` lets a gem's program
/// be started at (`bundle _2.4.0_ exec`), and its subcommand, the first word
/// past its options.
pub(super) fn bundle_word<'a>(args: &'a [Arg], values: &[&str]) -> (&'a [Arg], Option<&'a Arg>) {
    let skip = usize::from(
        args.first()
            .and_then(Arg::known)
            .is_some_and(|word| word.len() > 2 && word.starts_with('_') && word.ends_with('_')),
    );
    let rest = &args[skip..];
    let word = after_options(rest, values).map(|at| &rest[at]);
    (rest, word)
}

/// Why `bundle` or `asdf` with these arguments does what the line does not
/// show, when it does: `bundle plugin install` and `asdf plugin add`
/// download a plugin and run it, and `bundle config` writes the settings of
/// the user, which every project's bundle reads, unless it is `--local`
/// (`bundle config set path x` too, `--delete`, and the old `config KEY
/// VALUE`).
pub(crate) fn bundle_note(key: &str, unit: &Unit) -> Option<&'static str> {
    if key == "asdf" {
        let (rest, word) = bundle_word(&unit.args, &[]);
        let word = word?;
        let at = rest.iter().position(|arg| std::ptr::eq(arg, word))?;
        // `asdf plugin add` downloads a plugin, `plugin update` (`plugin-update`,
        // `update`) pulls a newer one and runs its hooks: code either way.
        let (adds, updates) = match word.known()? {
            "plugin-add" => (true, false),
            "plugin-update" => (false, true),
            "plugin" => {
                let verb = rest[at + 1..]
                    .iter()
                    .find(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
                    .map(Arg::known);
                (
                    verb.is_some_and(|verb| verb.is_none_or(|text| text == "add")),
                    verb.is_some_and(|verb| verb == Some("update")),
                )
            }
            _ => (false, false),
        };
        return if adds {
            Some("installs a plugin, code that is downloaded and run")
        } else {
            updates.then_some("updates a plugin, code that is downloaded and run")
        };
    }
    if super::super::is_gem(key) {
        let (_, word) = bundle_word(&unit.args, GEM_EXEC_VALUES);
        // The command is the first word that is one (`gem -C DIR install x`
        // has a word of an option before it).
        let places = unit
            .args
            .iter()
            .filter_map(Arg::known)
            .any(|word| gem_command(word).is_some());
        return word
            .and_then(Arg::known)
            .filter(|_| !places)
            .map(|_| "runs a command of gem that the guard cannot place");
    }
    if !matches!(key, "bundle" | "bundler") {
        return None;
    }
    let values = packages::run_values(key).unwrap_or_default();
    let (rest, word) = bundle_word(&unit.args, values);
    let word = word?;
    let at = rest.iter().position(|arg| std::ptr::eq(arg, word))?;
    // The words after the subcommand, each only known when it runs a word.
    let after: Vec<Option<&str>> = rest[at + 1..]
        .iter()
        .filter(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
        .map(Arg::known)
        .collect();
    let flag = |name: &str| {
        rest.iter().any(|arg| {
            arg.known().is_some_and(|text| {
                text == name
                    || text
                        .strip_prefix(name)
                        .is_some_and(|more| more.starts_with('='))
            })
        })
    };
    // A word that starts no command of bundler, or starts more than one, is
    // one the guard cannot place.
    let command = word.known().map(bundle_command)?;
    match command {
        None => Some("runs a command of bundler that the guard cannot place"),
        Some("plugin") if matches!(after.first(), Some(Some(word)) if "install".starts_with(word)) => {
            Some("installs a plugin, code that is downloaded and run")
        }
        Some("config") => {
            let reads = matches!(after.first(), Some(Some("get" | "list")));
            let writes = flag("--delete")
                || matches!(after.first(), Some(Some("set" | "unset")))
                || after.len() >= 2;
            (writes && !reads && !flag("--local"))
                .then_some("writes the settings every bundle of the user reads")
        }
        _ => None,
    }
}

/// The folder a `Gemfile`'s path names it in: a path written with `/`, or
/// with `\` where it has no `/` (`C:\Users\me\x\Gemfile`, `..\x\Gemfile`).
pub(super) fn gemfile_folder(gemfile: &Arg) -> Arg {
    match gemfile.known() {
        Some(text) => {
            let separator = if text.contains('/') { '/' } else { '\\' };
            Arg::Known(match text.rsplit_once(separator) {
                Some(("", _)) => separator.to_string(),
                Some((folder, _)) if folder.ends_with(':') => format!("{folder}{separator}"),
                Some((folder, _)) => folder.to_string(),
                None => ".".to_string(),
            })
        }
        None => gemfile.clone(),
    }
}
