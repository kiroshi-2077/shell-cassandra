//! `script`, and the files it and `strace` write their output to.

use super::{
    after_getopt, getopt, getopt_script, getopt_word, runs, Getopt, Launch, Word, LTRACE_OPTIONS,
    STRACE_LONG, STRACE_SHORT, TIME_OPTIONS,
};
use crate::unit::Arg;
use crate::Shell;
use std::collections::HashSet;

/// The options of `script` that take a value: util-linux's and the BSDs'
/// (`-t time` on the BSDs and macOS). FreeBSD's `-F pipe` takes one too, and
/// macOS's `-F` none: [`script`] reads it both ways.
pub(super) const SCRIPT_SHORT: &str = "cEIOBTmot";

pub(super) const SCRIPT_LONG: &[&str] = &[
    "command",
    "echo",
    "log-in",
    "log-out",
    "log-io",
    "log-timing",
    "logging-format",
    "output-limit",
];

/// `script`: `-c` (`--command`) runs a shell line, wherever it stands, as
/// util-linux reads its options; otherwise the words after the file it
/// records to are the command (the BSDs and macOS). `-p` plays a recording
/// back and runs nothing. `-F` takes a value on FreeBSD and none on macOS,
/// so where the two readings differ both are judged.
pub(crate) fn script(args: &[Arg]) -> Launch {
    let flag = script_with(args, SCRIPT_SHORT);
    let valued = script_with(args, &format!("{SCRIPT_SHORT}F"));
    if flag == valued {
        flag
    } else {
        Launch::Either(Box::new(valued), Box::new(flag))
    }
}

/// [`script`] with the options of `short` taking a value.
pub(super) fn script_with(args: &[Arg], short: &str) -> Launch {
    if let Some(launch) =
        getopt_script(args, Some('c'), "command", short, SCRIPT_LONG, Shell::Posix)
    {
        return launch;
    }
    let Some(file) = after_getopt(args, short, SCRIPT_LONG) else {
        return Launch::Itself;
    };
    if plays_back(&args[..file], short) {
        return Launch::Itself;
    }
    let mut start = file + 1;
    if args.get(start).and_then(Arg::known) == Some("--") {
        start += 1;
    }
    runs(args, Some(start))
}

/// Whether `script`'s options `options`, read with the letters of `short`
/// taking a value, play a recording back: `-p` as a flag letter in a
/// bundle, before the first letter that takes a value (`-dp`, not `-cpwd`
/// or `-Bperf.log`), and never the value of an option (`-c -p`).
pub(super) fn plays_back(options: &[Arg], short: &str) -> bool {
    let mut at = 0;
    while let Some(text) = options.get(at).and_then(Arg::known) {
        let Some(bundle) = text.strip_prefix('-').filter(|_| text != "--") else {
            break;
        };
        if !bundle.starts_with('-')
            && bundle
                .chars()
                .take_while(|letter| !short.contains(*letter))
                .any(|letter| letter == 'p')
        {
            return true;
        }
        at += match getopt_word(text, short, SCRIPT_LONG) {
            Word::Value => 2,
            Word::Flag | Word::Operand => 1,
        };
    }
    false
}

/// The options of `script` read for the files it writes: util-linux's and
/// the BSDs', with the long names util-linux gives them (a long one may be
/// shortened, as `getopt_long` reads it). `-t` takes its file attached on
/// util-linux and a time on the BSDs: its value is read as a file either
/// way. [`SCRIPT_PIPE`] adds FreeBSD's `-F pipe`.
pub(super) const SCRIPT_OPTIONS: Getopt = Getopt {
    short: &[
        ('c', "command"),
        ('E', "echo"),
        ('I', "log-in"),
        ('O', "log-out"),
        ('B', "log-io"),
        ('T', "log-timing"),
        ('m', "logging-format"),
        ('o', "output-limit"),
        ('t', "timing"),
    ],
    long: SCRIPT_LONGS,
};

/// [`SCRIPT_OPTIONS`] with FreeBSD's `-F pipe`, the named pipe it also
/// writes the session to.
pub(super) const SCRIPT_PIPE: Getopt = Getopt {
    short: &[
        ('c', "command"),
        ('E', "echo"),
        ('I', "log-in"),
        ('O', "log-out"),
        ('B', "log-io"),
        ('T', "log-timing"),
        ('m', "logging-format"),
        ('o', "output-limit"),
        ('t', "timing"),
        ('F', "pipe"),
    ],
    long: SCRIPT_LONGS,
};

/// util-linux `script`'s long options. `--timing` takes its file only after
/// `=`, which [`script_option`] reads.
pub(super) const SCRIPT_LONGS: &[(&str, bool)] = &[
    ("append", false),
    ("command", true),
    ("echo", true),
    ("flush", false),
    ("force", false),
    ("help", false),
    ("log-in", true),
    ("log-io", true),
    ("log-out", true),
    ("log-timing", true),
    ("logging-format", true),
    ("output-limit", true),
    ("quiet", false),
    ("return", false),
    ("timing", false),
    ("version", false),
];

/// The options of `script` whose value is a file it writes.
pub(super) const SCRIPT_WRITES: [&str; 6] = [
    "log-in",
    "log-out",
    "log-io",
    "log-timing",
    "timing",
    "pipe",
];

/// What a tracer, a recorder or a timer writes its own output to, beside
/// the command it runs.
pub(crate) enum Output {
    /// A file, written as a redirect writes it.
    File(Arg),
    /// A command a shell runs, given the output on its input: `strace -o
    /// '|cmd'` (or `'!cmd'`).
    Command(Arg),
}

/// What the program `key` writes its own output to, by `args`: `strace -o`
/// (`--output`), `ltrace -o` (`--output`), `time -o` and `gtime -o` (`--output`, with or
/// without `-a`), and `script`'s file (`typescript` when it names none) and
/// the files of its `-B`, `-I`, `-O`, `-T` and `-t` (see [`script_outputs`]).
pub(crate) fn outputs(key: &str, args: &[Arg]) -> Vec<Output> {
    match key {
        "strace" => written(args, false, strace_option)
            .into_iter()
            .map(strace_output)
            .collect(),
        "ltrace" => written(args, false, |text, next| {
            named(getopt(text, next, &LTRACE_OPTIONS), &["output"])
        })
        .into_iter()
        .map(Output::File)
        .collect(),
        "time" | "gtime" => written(args, false, |text, next| {
            named(getopt(text, next, &TIME_OPTIONS), &["output"])
        })
        .into_iter()
        .map(Output::File)
        .collect(),
        "script" => script_outputs(args).into_iter().map(Output::File).collect(),
        _ => Vec::new(),
    }
}

/// The values of the options among a program's own, before what it runs,
/// that `read` says are files it writes: `read` is given each word that
/// starts with a dash and the word after it, and says what the word is (see
/// [`Word`]) and the file it names. When the program `permutes` its
/// arguments, as GNU `getopt` does, its options are read among its operands
/// too, up to a `--`.
pub(super) fn written(
    args: &[Arg],
    permutes: bool,
    read: impl Fn(&str, Option<&Arg>) -> (Word, Option<Arg>),
) -> Vec<Arg> {
    let mut files = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => break,
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                let (word, file) = read(text, args.get(at + 1));
                files.extend(file);
                at += match word {
                    Word::Flag => 1,
                    Word::Value => 2,
                    Word::Operand if permutes => 1,
                    Word::Operand => break,
                };
            }
            _ if permutes => at += 1,
            _ => break,
        }
    }
    files
}

/// What [`getopt`] read, with the value of an option among `writes`.
pub(super) fn named(
    read: (Word, Option<(&str, Option<Arg>)>),
    writes: &[&str],
) -> (Word, Option<Arg>) {
    let (word, option) = read;
    let file = option
        .filter(|(name, _)| writes.contains(name))
        .and_then(|(_, value)| value);
    (word, file)
}

/// `strace`'s option `text`, read as [`strace`] reads it, and the file of
/// `-o` (in a bundle or attached) or `--output` (or `--output=`).
pub(super) fn strace_option(text: &str, next: Option<&Arg>) -> (Word, Option<Arg>) {
    let word = getopt_word(text, STRACE_SHORT, STRACE_LONG);
    let file = if let Some(long) = text.strip_prefix("--") {
        match long.split_once('=') {
            Some(("output", value)) => Some(Arg::Known(value.to_string())),
            None if long == "output" => next.cloned(),
            _ => None,
        }
    } else {
        let bundle = text.strip_prefix('-').unwrap_or(text);
        bundle
            .char_indices()
            .find(|(_, letter)| STRACE_SHORT.contains(*letter))
            .filter(|(_, letter)| *letter == 'o')
            .and_then(|(at, letter)| match &bundle[at + letter.len_utf8()..] {
                "" => next.cloned(),
                rest => Some(Arg::Known(rest.to_string())),
            })
    };
    (word, file)
}

/// The output `file` of `strace -o`: a name that starts with `|` or `!` is
/// a command strace pipes its output to, run by a shell.
pub(super) fn strace_output(file: Arg) -> Output {
    match &file {
        Arg::Known(text) => match text.strip_prefix(['|', '!']) {
            Some(command) => Output::Command(Arg::Known(command.to_string())),
            None => Output::File(file),
        },
        Arg::Template { text, .. } if text.starts_with(['|', '!']) => Output::Command(file),
        _ => Output::File(file),
    }
}

/// The files `script` writes: the one it records to, the first word after
/// its options (`typescript`, in the folder it runs in, when there is none),
/// unless `-p` plays that back (see [`plays_back`]), and the files of `-B`, `-I`, `-O` and `-T`
/// (`--log-io`, `--log-in`, `--log-out`, `--log-timing`), of `-t` and
/// `--timing=`, and of FreeBSD's `-F pipe`, wherever they stand, as
/// util-linux reads its options. Both readings of `-F` (see [`script`]) are
/// taken.
pub(super) fn script_outputs(args: &[Arg]) -> Vec<Arg> {
    let mut files: Vec<Arg> = Vec::new();
    let mut seen: HashSet<Arg> = HashSet::new();
    for (short, spec) in [
        (SCRIPT_SHORT.to_string(), &SCRIPT_OPTIONS),
        (format!("{SCRIPT_SHORT}F"), &SCRIPT_PIPE),
    ] {
        let file = after_getopt(args, &short, SCRIPT_LONG);
        let recorded = match file {
            _ if plays_back(&args[..file.unwrap_or(args.len())], &short) => None,
            Some(at) => args.get(at).cloned(),
            None => Some(Arg::Known("typescript".to_string())),
        };
        let options = written(args, true, |text, next| script_option(text, next, spec));
        for file in recorded.into_iter().chain(options) {
            if seen.insert(file.clone()) {
                files.push(file);
            }
        }
    }
    files
}

/// `script`'s option `text` read by `spec`, and the file it names:
/// `--timing=FILE` (or a shorter start of it) names one too.
pub(super) fn script_option(text: &str, next: Option<&Arg>, spec: &Getopt) -> (Word, Option<Arg>) {
    if let Some((name, value)) = text
        .strip_prefix("--")
        .and_then(|long| long.split_once('='))
    {
        if !name.is_empty() && "timing".starts_with(name) {
            return (Word::Flag, Some(Arg::Known(value.to_string())));
        }
    }
    named(getopt(text, next, spec), &SCRIPT_WRITES)
}
