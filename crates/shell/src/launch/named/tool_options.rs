// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The options of `cargo`, `sort`, `less`, `fd` and `rg` that run a command
//! or name a file.

use super::{read_value, shell_word, values_of, Launch, Value};
use crate::unit;
use crate::unit::{Arg, Unit};

/// The program GNU `sort --compress-program=PROG` compresses its temporary
/// files with, also given as any prefix of the name that no other option
/// starts (`--co`), and with its value as the next word. `sort` runs it by
/// its name with no shell, but the value is read as a command line, as
/// `tar -I` reads its own: a value with spaces (`'rm -rf ~'`) is the command
/// it says.
pub(super) fn sort_options(args: &[Arg]) -> Vec<Arg> {
    values_of(
        args,
        None,
        |text| {
            text.strip_prefix("--")
                .is_some_and(|name| name.len() > 1 && "compress-program".starts_with(name))
        },
        "kotST",
        &[
            "key",
            "output",
            "field-separator",
            "buffer-size",
            "temporary-directory",
            "parallel",
            "batch-size",
            "files0-from",
            "sort",
            "random-source",
        ],
    )
    .iter()
    .map(|program| read_value(program, Value::Line))
    .collect()
}

/// The command line of a program cargo runs, with the words cargo gives it
/// (`$CARGO_ARGS`), which are only known when it runs.
pub(super) fn with_cargo_arguments(line: Arg) -> Arg {
    match line {
        Arg::Known(text) => Arg::Known(format!("{text} \"$CARGO_ARGS\"")),
        other => other,
    }
}

/// What a setting of cargo's `--config KEY=VALUE` runs, by its key: the
/// compiler and the programs that wrap it, the documentation tool and the
/// browser it opens, the linker of a target, which are one program
/// ([`Value::Program`]); the runner of a target and the credential providers,
/// a command line or the words of one.
pub(super) fn cargo_setting(key: &str) -> Option<Value> {
    let key: String = key
        .chars()
        .filter(|c| !matches!(c, '"' | '\'' | ' '))
        .collect();
    match key.as_str() {
        "build.rustc-wrapper"
        | "build.rustc-workspace-wrapper"
        | "build.rustc"
        | "build.rustdoc"
        | "doc.browser" => Some(Value::Program),
        "registry.credential-provider" | "registry.global-credential-providers" => {
            Some(Value::Line)
        }
        key if key.starts_with("target.") && key.ends_with(".runner") => Some(Value::Line),
        key if key.starts_with("target.") && key.ends_with(".linker") => Some(Value::Program),
        key if key.starts_with("registries.") && key.ends_with(".credential-provider") => {
            Some(Value::Line)
        }
        key if key.starts_with("credential-alias.") => Some(Value::Line),
        _ => None,
    }
}

/// The words of a TOML value of a setting that names a program: a string
/// (basic or literal, or the bare word cargo accepts) is one, an array of
/// strings is each of its elements.
pub(super) fn toml_words(value: &str) -> Vec<String> {
    let value = value.trim();
    let unquote = |text: &str| -> String {
        let text = text.trim();
        if let Some(inner) = text
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
        {
            inner.replace("\\\"", "\"").replace("\\\\", "\\")
        } else if let Some(inner) = text
            .strip_prefix('\'')
            .and_then(|rest| rest.strip_suffix('\''))
        {
            inner.to_string()
        } else {
            text.to_string()
        }
    };
    let Some(inner) = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return vec![unquote(value)];
    };
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for c in inner.chars() {
        match (quote, c) {
            (Some(open), c) if c == open => {
                quote = None;
                word.push(c);
            }
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                word.push(c);
            }
            (None, ',') => words.push(unquote(&std::mem::take(&mut word))),
            (None, c) => word.push(c),
        }
    }
    if !word.trim().is_empty() {
        words.push(unquote(&word));
    }
    words
}

/// The programs `cargo` is told to run by `--config KEY=VALUE`, read as the
/// setting is: each as a command line that runs it with what cargo gives it
/// (`$CARGO_ARGS`, only known when it runs). A
/// setting only known when it runs (`--config "$C"`) may be any of them.
pub(super) fn cargo_options(args: &[Arg]) -> Vec<Arg> {
    let mut found = Vec::new();
    for setting in values_of(args, None, |text| text == "--config", "CZ", &["--color"]) {
        let Some(text) = setting.known() else {
            // Its key written out and not one of those is no program.
            let source = setting.text().trim_matches(['"', '\'']);
            let key = source.split('=').next().unwrap_or(source);
            if source.contains('=')
                && !key.contains(['$', '`', '%', '!'])
                && cargo_setting(key).is_none()
            {
                continue;
            }
            found.push(Arg::Unknown(setting.text().to_string()));
            continue;
        };
        let Some((key, value)) = text.split_once('=') else {
            continue;
        };
        let Some(kind) = cargo_setting(key) else {
            continue;
        };
        let words = toml_words(value);
        let mut line: Vec<String> = match (kind, words.as_slice()) {
            (_, []) => continue,
            // A runner or a provider given as a string is a command line.
            (Value::Line, [one]) if !value.trim_start().starts_with('[') => vec![one.clone()],
            (_, words) => words.iter().map(|word| shell_word(word)).collect(),
        };
        if line.iter().all(|word| word.trim().is_empty()) {
            continue;
        }
        if kind == Value::Program && words.len() == 1 {
            line = vec![shell_word(&words[0])];
        }
        found.push(with_cargo_arguments(Arg::Known(line.join(" "))));
    }
    found
}

/// The shell commands `less` is given to run when it starts: `+!CMD`
/// (also `++!CMD`, and after other commands, `+G!CMD`), and `+|mCMD`, which
/// pipes to `CMD`.
pub(super) fn less_options(args: &[Arg]) -> Vec<Arg> {
    let mut commands = Vec::new();
    for arg in args {
        let Some(text) = arg.known() else {
            if arg.text().starts_with('+') {
                commands.push(arg.clone());
            }
            continue;
        };
        if text == "--" {
            break;
        }
        let Some(command) = text.strip_prefix('+') else {
            continue;
        };
        let command = command.trim_start_matches('+');
        // `+G!cmd`: the commands before a `!` run first, then the shell.
        if let Some((_, line)) = command.split_once('!') {
            commands.push(Arg::Known(line.to_string()));
        } else if let Some(marked) = command.strip_prefix('|') {
            let mut chars = marked.chars();
            chars.next();
            commands.push(Arg::Known(chars.as_str().to_string()));
        }
    }
    commands
}

/// What `fd` (Debian's `fdfind`) does: it reads, and with `-x CMD…`
/// (`--exec`) it runs the command for each path it finds, with `-X CMD…`
/// (`--exec-batch`) once with them all. The command is the words after the
/// option up to a `;`, fd starts it itself with no shell, and each
/// placeholder in it (`{}`, `{/}`, `{//}`, `{.}`, `{/.}`) is a path only known
/// when it runs, put after the words when none is written. Both are judged:
/// fd itself, and the command.
pub(crate) fn fd(unit: &Unit, key: &str) -> Launch {
    let args = &unit.args;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        let first = if let Some(text) = arg.known() {
            if text == "--" {
                break;
            }
            match text {
                "--exec" | "--exec-batch" => None,
                _ => match text
                    .strip_prefix("--exec=")
                    .or_else(|| text.strip_prefix("--exec-batch="))
                {
                    Some(first) => Some(Arg::Known(first.to_string())),
                    None => match fd_bundle(text) {
                        Some(attached) => {
                            (!attached.is_empty()).then(|| Arg::Known(attached.to_string()))
                        }
                        None => continue,
                    },
                },
            }
        } else {
            // `--exec=$X` and `-x$X`: the command's first word is only
            // known when it runs.
            match fd_unknown(arg) {
                Some(first) => Some(first),
                None => continue,
            }
        };
        let end = args[at..]
            .iter()
            .position(|word| word.known() == Some(";"))
            .map_or(args.len(), |end| at + end);
        let mut words: Vec<Arg> = first
            .into_iter()
            .chain(args[at..end].iter().cloned())
            .collect();
        if words.is_empty() {
            return Launch::Itself;
        }
        let mut placed = false;
        for word in &mut words {
            if word
                .known()
                .is_some_and(|text| PLACEHOLDERS.contains(&text))
            {
                placed = true;
                *word = Arg::Unknown(word.text().to_string());
            }
        }
        if !placed {
            words.push(Arg::Unknown("{}".to_string()));
        }
        let mut run = super::super::wrappers::running(unit, key, 0);
        let mut words = words.into_iter();
        run.program = words.next().unwrap_or(Arg::Unknown(String::new()));
        run.args = words.collect();
        return Launch::Either(
            Box::new(Launch::Itself),
            Box::new(Launch::Replace(Box::new(run))),
        );
    }
    Launch::Itself
}

/// fd's short options that take a value.
pub(super) const FD_VALUED: &str = "dteEcjSoC";

/// The first word of the command `fd --exec=$X` or `-x$X` (also `-Hx$X`,
/// `-x=$X`) gives, when the option is attached to a word only known when it
/// runs.
pub(super) fn fd_unknown(arg: &Arg) -> Option<Arg> {
    unit::unknown_joined(arg, |name| matches!(name, "--exec" | "--exec-batch")).or_else(|| {
        let attached = unit::unknown_attached(arg, |c| matches!(c, 'x' | 'X'), FD_VALUED)?;
        let text = attached.text();
        Some(Arg::Unknown(
            text.strip_prefix('=').unwrap_or(text).to_string(),
        ))
    })
}

/// What a bundle of fd's short options (`-Hx`, `-HIxrm`, `-X=rm`) says
/// of `-x` or `-X`, read as clap reads one: `None` when it holds neither
/// before a letter that takes a value of its own (`-dx` gives `-d` the value
/// `x`); otherwise the command's first word when it is attached, after an
/// optional `=`, and an empty text when none is.
pub(super) fn fd_bundle(text: &str) -> Option<&str> {
    let bundle = text
        .strip_prefix('-')
        .filter(|rest| !rest.starts_with('-'))?;
    for (at, letter) in bundle.char_indices() {
        if letter == 'x' || letter == 'X' {
            let rest = &bundle[at + 1..];
            let rest = rest.strip_prefix('=').unwrap_or(rest);
            return Some(rest);
        }
        if FD_VALUED.contains(letter) {
            return None;
        }
    }
    None
}

/// The placeholders of `fd -x` for the path it found.
pub(super) const PLACEHOLDERS: [&str; 5] = ["{}", "{/}", "{//}", "{.}", "{/.}"];

/// The programs `rg` runs: `--pre PROG`, the preprocessor it hands each
/// file to, and `--hostname-bin PROG`, which prints the host's name.
pub(super) fn rg_options(args: &[Arg]) -> Vec<Arg> {
    values_of(
        args,
        None,
        |text| matches!(text, "--pre" | "--hostname-bin"),
        "ABCdEefgjMmrtT",
        &[
            "after-context",
            "before-context",
            "context",
            "encoding",
            "regexp",
            "file",
            "glob",
            "iglob",
            "threads",
            "max-columns",
            "max-count",
            "replace",
            "type",
            "type-not",
            "pre-glob",
            "type-add",
            "type-clear",
            "sort",
            "sortr",
            "colors",
            "color",
            "path-separator",
            "max-depth",
            "max-filesize",
            "ignore-file",
            "field-match-separator",
            "field-context-separator",
            "context-separator",
            "dfa-size-limit",
            "regex-size-limit",
            "engine",
            "hyperlink-format",
        ],
    )
    .iter()
    .map(|program| read_value(program, Value::Program))
    .collect()
}
