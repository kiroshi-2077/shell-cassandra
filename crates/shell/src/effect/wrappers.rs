// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Wrapper option classification (`sudo`, `env`, `nice`, `time`, `timeout`, `xargs`, etc.).

use super::operands::dashed;
use crate::unit::Arg;

/// Whether a wrapper's own options before the wrapped command include one
/// the guard does not read.
pub(crate) fn wrapper(key: &str, own: &[Arg]) -> bool {
    let none = Options::default();
    let spec = match key {
        "sudo" | "doas" | "gsudo" | "pkexec" => Options {
            flags: "nHSk",
            valued: "Dug",
            longs: &["non-interactive", "set-home", "stdin", "reset-timestamp"],
            valued_longs: &["user", "group", "chdir"],
            ..none
        },
        "env" => Options {
            flags: "i0",
            valued: "uC",
            longs: &["ignore-environment", "null"],
            valued_longs: &["unset", "chdir"],
            ..none
        },
        "nice" => Options {
            flags: "0123456789",
            valued: "n",
            valued_longs: &["adjustment"],
            ..none
        },
        "ionice" => Options {
            flags: "t",
            valued: "cn",
            longs: &["ignore"],
            valued_longs: &["class", "classdata"],
            ..none
        },
        "time" | "gtime" => Options {
            flags: "pvla",
            valued: "f",
            writes: "o",
            longs: &["portability", "verbose", "append"],
            valued_longs: &["format"],
            write_longs: &["output"],
        },
        "timeout" | "gtimeout" => Options {
            flags: "v",
            valued: "sk",
            longs: &["preserve-status", "foreground", "verbose"],
            valued_longs: &["signal", "kill-after"],
            ..none
        },
        "stdbuf" => Options {
            valued: "ioe",
            valued_longs: &["input", "output", "error"],
            ..none
        },
        "xargs" => Options {
            flags: "0rtxpo",
            valued: "anPLsdEeRSIJil",
            longs: &[
                "null",
                "no-run-if-empty",
                "verbose",
                "exit",
                "open-tty",
                "interactive",
                "show-limits",
            ],
            valued_longs: &[
                "arg-file",
                "max-args",
                "max-procs",
                "max-lines",
                "max-chars",
                "delimiter",
                "eof",
                "replace",
                "process-slot-var",
            ],
            ..none
        },
        "command" => Options { flags: "p", ..none },
        _ => return false,
    };
    options(own, &spec)
}

#[derive(Default)]
struct Options {
    flags: &'static str,
    valued: &'static str,
    writes: &'static str,
    longs: &'static [&'static str],
    valued_longs: &'static [&'static str],
    write_longs: &'static [&'static str],
}

fn options(own: &[Arg], spec: &Options) -> bool {
    let mut unknown = false;
    let mut iter = own.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            unknown = true;
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, false), |(name, _)| (name, true));
            if spec.write_longs.contains(&name) || spec.valued_longs.contains(&name) {
                if !value {
                    unknown |= iter.next().is_some_and(dashed);
                }
            } else if !spec.longs.contains(&name) {
                unknown = true;
            }
        } else if let Some(bundle) = text.strip_prefix('-') {
            for (at, letter) in bundle.char_indices() {
                let value = at + letter.len_utf8() < bundle.len();
                if !spec.writes.contains(letter)
                    && !spec.valued.contains(letter)
                    && !spec.flags.contains(letter)
                {
                    unknown = true;
                    break;
                }
                if spec.writes.contains(letter) || spec.valued.contains(letter) {
                    if !value {
                        unknown |= iter.next().is_some_and(dashed);
                    }
                    break;
                }
            }
        }
    }
    unknown
}
