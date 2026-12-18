//! CLI argument tokenizer and path extractor for YAML extension rules.

use std::collections::{HashMap, HashSet};

use shell_cassandra_shell::{ArgView, Shell};

use crate::schema::OptionsSpec;

/// Parsed view of one command unit's arguments according to an [`OptionsSpec`].
#[derive(Debug, Default)]
pub(crate) struct ParsedArgs {
    /// All recognized option names seen (e.g. `"-w"`, `"--write"`, `"-MF"`).
    pub(crate) flags: HashSet<String>,
    /// Values captured for each option key (e.g. `"-o"`, `"--output"`, `"-MF"`).
    pub(crate) flag_values: HashMap<String, Vec<ArgView>>,
    /// Positional operands (in order, excluding option tokens and consumed option values).
    pub(crate) positionals: Vec<ArgView>,
    /// Whether an argument before `--` had runtime expansion that could stand for a flag.
    pub(crate) has_unknown_flag: bool,
}

/// Scan `args` using `options` to separate flags, flag values, and positional operands.
pub(crate) fn parse_args(args: &[ArgView], options: &OptionsSpec, shell: Shell) -> ParsedArgs {
    let mut parsed = ParsedArgs::default();
    let mut options_active = true;
    let mut iter = args.iter();

    while let Some(arg) = iter.next() {
        if !options_active {
            parsed.positionals.push(arg.clone());
            continue;
        }
        let Some(text) = arg.known() else {
            record_unknown_arg(&mut parsed, arg);
            continue;
        };
        if text == "--" {
            options_active = false;
            continue;
        }
        if text.starts_with("--") || is_named_long_option(text, options) {
            consume_long_option(&mut parsed, text, options, &mut iter);
            continue;
        }
        if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty()) {
            consume_short_bundle(&mut parsed, bundle, options, &mut iter);
            continue;
        }
        if shell == Shell::Cmd && text.starts_with('/') && text.len() > 1 {
            parsed.flags.insert(text.to_ascii_lowercase());
            continue;
        }
        parsed.positionals.push(arg.clone());
    }

    parsed
}

/// Record a dynamically expanded argument before `--`.
fn record_unknown_arg(parsed: &mut ParsedArgs, arg: &ArgView) {
    match arg {
        ArgView::Unknown(_) | ArgView::Template(_) => {
            parsed.has_unknown_flag = true;
            // Only omit from positionals if it unmistakably begins with `-` (e.g. `-$F`).
            if !arg.text().starts_with('-') {
                parsed.positionals.push(arg.clone());
            }
        }
        ArgView::Input => parsed.positionals.push(arg.clone()),
        _ => {}
    }
}

/// Whether `text` matches an entry in `options.valued_long` (either exact or `name=value`).
fn is_named_long_option(text: &str, options: &OptionsSpec) -> bool {
    let key = text.split_once('=').map_or(text, |(name, _)| name);
    options.valued_long.iter().any(|known| known == key)
}

/// Parse a long or multi-character option (`--flag`, `--flag=val`, `-MF val`).
fn consume_long_option<'a>(
    parsed: &mut ParsedArgs,
    text: &str,
    options: &OptionsSpec,
    iter: &mut impl Iterator<Item = &'a ArgView>,
) {
    if let Some((name, value)) = text.split_once('=') {
        parsed.flags.insert(name.to_string());
        parsed
            .flag_values
            .entry(name.to_string())
            .or_default()
            .push(ArgView::Known(value.to_string()));
        return;
    }

    parsed.flags.insert(text.to_string());
    if options.valued_long.iter().any(|known| known == text) {
        if let Some(next) = iter.next() {
            parsed
                .flag_values
                .entry(text.to_string())
                .or_default()
                .push(next.clone());
        }
    }
}

/// Parse a POSIX short-option bundle (`-w`, `-rvf`, `-oout.bin`, `-o out.bin`).
fn consume_short_bundle<'a>(
    parsed: &mut ParsedArgs,
    bundle: &str,
    options: &OptionsSpec,
    iter: &mut impl Iterator<Item = &'a ArgView>,
) {
    for (at, letter) in bundle.char_indices() {
        let key = format!("-{letter}");
        parsed.flags.insert(key.clone());

        if options.valued_short.contains(letter) {
            let rest = &bundle[at + letter.len_utf8()..];
            if !rest.is_empty() {
                let value = rest.strip_prefix('=').unwrap_or(rest);
                parsed
                    .flag_values
                    .entry(key)
                    .or_default()
                    .push(ArgView::Known(value.to_string()));
            } else if let Some(next) = iter.next() {
                parsed
                    .flag_values
                    .entry(key)
                    .or_default()
                    .push(next.clone());
            }
            break;
        }
    }
}

/// Collect values matching `key=` prefixes across positional arguments (e.g. `of=disk.img`).
pub(crate) fn extract_kv_prefixes(args: &[ArgView], prefixes: &[String]) -> Vec<ArgView> {
    if prefixes.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for arg in args {
        match arg {
            ArgView::Known(text) => {
                for prefix in prefixes {
                    if let Some(val) = text.strip_prefix(prefix.as_str()) {
                        out.push(ArgView::Known(val.to_string()));
                        break;
                    }
                }
            }
            ArgView::Template(src) | ArgView::Unknown(src) => {
                for prefix in prefixes {
                    if let Some(val) = src.strip_prefix(prefix.as_str()) {
                        out.push(ArgView::Unknown(val.to_string()));
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}
