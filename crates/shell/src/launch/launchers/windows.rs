// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The Windows launchers: `conhost`, `wt`, `psexec`, `gsudo`, `nircmd`,
//! `pcalua`, `rundll32` and `mshta`.

use super::{
    after_known, folder_option, in_folder, join, running, runs, Launch, Table, Word,
    UNKNOWN_OPTION, UNKNOWN_WORD,
};
use crate::unit::{Arg, Unit};
use crate::Shell;

/// `conhost [OPTIONS] [--] COMMAND…`, the console host: it runs the command
/// line after its options in a console of its own. Its options compare
/// without case; a handle it is given first (`0x4`) is one of them.
pub(crate) fn conhost(args: &[Arg]) -> Launch {
    const VALUES: &[&str] = &[
        "--server",
        "--signal",
        "--width",
        "--height",
        "--feature",
        "--vtmode",
        "--textmeasurement",
    ];
    const FLAGS: &[&str] = &[
        "--headless",
        "--inheritcursor",
        "--resizequirk",
        "--forcev1",
        "-forcev1",
        "--win32input",
    ];
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        // A word only known when it runs is the program, as for `sudo`.
        let Some(text) = arg.known().map(str::to_ascii_lowercase) else {
            return runs(args, Some(at));
        };
        match text.as_str() {
            "--" => return runs(args, Some(at + 1)),
            text if VALUES.contains(&text) => at += 2,
            text if FLAGS.contains(&text) || text.starts_with("0x") => at += 1,
            text if text.starts_with('-') => return Launch::Opaque(UNKNOWN_OPTION),
            _ => return runs(args, Some(at)),
        }
    }
    Launch::Itself
}

/// Windows Terminal, `wt [OPTIONS] [SUBCOMMAND [OPTIONS] [COMMAND…]] [; …]`:
/// each `new-tab` (`nt`) and `split-pane` (`sp`), and the commands written
/// with neither (a new tab), runs the command line after its options, in
/// the folder `-d` (`--startingDirectory`) names; the commands are set
/// apart by a `;` word. The subcommands that only move the focus or a pane
/// run nothing. Every command is judged, so the riskiest counts.
pub(crate) fn wt(unit: &Unit) -> Launch {
    const GLOBAL: Table = Table {
        values: &["-w", "--window", "--pos", "--size"],
        flags: &["-M", "--maximized", "-F", "--fullscreen", "-f", "--focus"],
    };
    const PANE: Table = Table {
        values: &[
            "-p",
            "--profile",
            "-d",
            "--startingDirectory",
            "--title",
            "--tabColor",
            "--colorScheme",
            "-s",
            "--size",
        ],
        flags: &[
            "--suppressApplicationTitle",
            "--useApplicationTitle",
            "-H",
            "--horizontal",
            "-V",
            "--vertical",
            "-D",
            "--duplicate",
            "--inheritEnvironment",
        ],
    };
    const RUNS: [&str; 4] = ["new-tab", "nt", "split-pane", "sp"];
    const MOVES: [&str; 9] = [
        "focus-tab",
        "ft",
        "move-focus",
        "mf",
        "move-pane",
        "mp",
        "swap-pane",
        "focus-pane",
        "fp",
    ];
    let args = &unit.args;
    let mut readings = Vec::new();
    let mut start = 0;
    let mut first = true;
    while start <= args.len() {
        let end = args[start..]
            .iter()
            .position(|arg| arg.known() == Some(";"))
            .map_or(args.len(), |at| start + at);
        let segment = &args[start..end];
        let mut at = 0;
        if first {
            match after_known(segment, 0, |text| {
                GLOBAL.read(text).or_else(|| PANE.read(text))
            }) {
                Ok(next) => at = next,
                Err(_) => return Launch::Opaque(UNKNOWN_OPTION),
            }
        }
        first = false;
        let sub = segment.get(at).and_then(Arg::known);
        if sub.is_some_and(|sub| MOVES.contains(&sub)) {
            start = end + 1;
            continue;
        }
        if sub.is_some_and(|sub| RUNS.contains(&sub)) {
            at += 1;
        }
        let Ok(program) = after_known(segment, at, |text| PANE.read(text)) else {
            return Launch::Opaque(UNKNOWN_OPTION);
        };
        if program < segment.len() {
            let mut run = running(unit, "wt", start + program);
            run.args.truncate(end - start - program - 1);
            let own = &segment[..program];
            let folder = folder_option(own, &["-d", "--startingDirectory"], false, |text, _| {
                if PANE.read(text) == Some(2) {
                    Word::Value
                } else {
                    Word::Flag
                }
            });
            readings.push(in_folder(folder, Launch::Replace(Box::new(run))));
            // Each command is one more reading: past the forks a line may make
            // it is unreadable whatever follows, so no more are built.
            if readings.len() > super::super::MAX_FORKS {
                return Launch::Opaque("reads in too many ways to judge each");
            }
        }
        start = end + 1;
    }
    readings
        .into_iter()
        .reduce(|first, second| Launch::Either(Box::new(first), Box::new(second)))
        .unwrap_or(Launch::Itself)
}

/// `psexec [\\COMPUTER | @FILE] [OPTIONS] PROGRAM [ARGS…]` (Sysinternals'
/// `PsExec`, `PsExec64`, and `PAExec`, which reads the same options and some
/// more): it runs the program, here or on the computer it names, through a
/// service it installs, so as an administrator. Its options start with `-`
/// or `/` and compare without case; `-w DIR` starts the program in `DIR`,
/// and `-i` takes a session only when a number follows it.
pub(crate) fn psexec(args: &[Arg]) -> Launch {
    const VALUES: &[&str] = &[
        "u", "p", "n", "r", "w", "a", "lo", "rlo", "to", "csrc", "clist", "share", "sname",
    ];
    const FLAGS: &[&str] = &[
        "h",
        "l",
        "s",
        "e",
        "x",
        "d",
        "c",
        "f",
        "v",
        "accepteula",
        "nobanner",
        "low",
        "belownormal",
        "abovenormal",
        "high",
        "realtime",
        "background",
        "dbg",
        "noname",
        "cnodel",
        "dfr",
    ];
    let mut at = 0;
    if args
        .first()
        .and_then(Arg::known)
        .is_some_and(|first| first.starts_with("\\\\") || first.starts_with('@'))
    {
        at = 1;
    }
    let mut folder = None;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            return in_folder(folder, runs(args, Some(at)));
        };
        // The computers may stand after the options too (`psexec -s
        // \\server cmd`).
        if text.starts_with("\\\\") || text.starts_with('@') {
            at += 1;
            continue;
        }
        let Some(option) = text
            .strip_prefix('-')
            .or_else(|| text.strip_prefix('/'))
            .filter(|option| !option.is_empty())
        else {
            return in_folder(folder, runs(args, Some(at)));
        };
        let option = option.to_ascii_lowercase();
        if option == "w" {
            folder = args.get(at + 1).cloned();
        }
        at += if VALUES.contains(&option.as_str()) {
            2
        } else if option == "i" {
            let session = args
                .get(at + 1)
                .and_then(Arg::known)
                .is_some_and(|next| !next.is_empty() && next.bytes().all(|b| b.is_ascii_digit()));
            1 + usize::from(session)
        } else if FLAGS.contains(&option.as_str()) {
            1
        } else {
            return Launch::Opaque(UNKNOWN_OPTION);
        };
    }
    Launch::Itself
}

/// `gsudo [OPTIONS] COMMAND…`: it runs the command as an administrator.
/// Its options compare without case; `-i` (`--integrity`), `-u` (`--user`),
/// and `--loglevel` take a value.
pub(crate) fn gsudo(args: &[Arg]) -> Launch {
    const VALUES: &[&str] = &["-i", "--integrity", "-u", "--user", "--loglevel"];
    const FLAGS: &[&str] = &[
        "-n",
        "--new",
        "-w",
        "--wait",
        "--keepshell",
        "--keepwindow",
        "--close",
        "-d",
        "--direct",
        "--loadprofile",
        "-s",
        "--system",
        "--ti",
        "-k",
        "--copyns",
        "--copyev",
        "--debug",
    ];
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known().map(str::to_ascii_lowercase) else {
            return runs(args, Some(at));
        };
        match text.as_str() {
            "--" => return runs(args, Some(at + 1)),
            text if VALUES.contains(&text) => at += 2,
            text if FLAGS.contains(&text) => at += 1,
            text if text.len() > 1 && text.starts_with('-') => {
                return Launch::Opaque(UNKNOWN_OPTION)
            }
            _ => return runs(args, Some(at)),
        }
    }
    Launch::Itself
}

/// `nircmd` (also `nircmdc`), the command runner of `NirSoft`: `exec SHOW PROGRAM
/// ARGS…`, `exec2 SHOW FOLDER PROGRAM ARGS…` (started in `FOLDER`),
/// `elevate PROGRAM ARGS…` and `runassystem PROGRAM ARGS…` run a program;
/// `execmd COMMAND…` runs a line of cmd; `elevatecmd COMMAND…` and
/// `cmdwait MS COMMAND…` run one of its own commands. Its others run none.
pub(crate) fn nircmd(unit: &Unit, key: &str) -> Launch {
    let args = &unit.args;
    let Some(command) = args
        .first()
        .and_then(Arg::known)
        .map(str::to_ascii_lowercase)
    else {
        return match args.first() {
            Some(_) => Launch::Opaque(UNKNOWN_WORD),
            None => Launch::Itself,
        };
    };
    let again = |at: usize| {
        if at < args.len() {
            let mut run = running(unit, key, at - 1);
            run.program = Arg::Known(key.to_string());
            Launch::Replace(Box::new(run))
        } else {
            Launch::Itself
        }
    };
    match command.as_str() {
        "exec" => runs(args, Some(2)),
        "exec2" => in_folder(args.get(2).cloned(), runs(args, Some(3))),
        "elevate" | "runassystem" => runs(args, Some(1)),
        "execmd" if args.len() > 1 => Launch::Script(Shell::Cmd, join(&args[1..])),
        "elevatecmd" => again(1),
        "cmdwait" => again(2),
        _ => Launch::Itself,
    }
}

/// `pcalua -a PROGRAM [-c ARGS] [-d FOLDER]`, the Program Compatibility
/// Assistant: it starts the program with the command line `-c` gives, in
/// the folder `-d` names. The program and its arguments are one command
/// line, read as cmd reads one. A library it is given (`-a x.dll`) is
/// native code, `unknown` (`detect`).
pub(crate) fn pcalua(args: &[Arg]) -> Launch {
    let value = |name: &str| {
        args.iter()
            .position(|arg| {
                arg.known()
                    .is_some_and(|text| text.eq_ignore_ascii_case(name))
            })
            .and_then(|at| args.get(at + 1))
    };
    let Some(program) = value("-a") else {
        return Launch::Itself;
    };
    // The command line `-c` gives runs to the next option of pcalua's own,
    // quoted or not (`-c /c rd /s /q C:\x`).
    let own = |arg: &Arg| {
        arg.known().is_some_and(|text| {
            ["-a", "-c", "-d", "-m", "-p"]
                .iter()
                .any(|name| text.eq_ignore_ascii_case(name))
        })
    };
    let arguments: Vec<Arg> = args
        .iter()
        .position(|arg| {
            arg.known()
                .is_some_and(|text| text.eq_ignore_ascii_case("-c"))
        })
        .map(|at| {
            args[at + 1..]
                .iter()
                .take_while(|arg| !own(arg))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let line: Vec<Arg> = std::iter::once(program.clone()).chain(arguments).collect();
    in_folder(
        value("-d").cloned(),
        Launch::Script(Shell::Cmd, join(&line)),
    )
}

/// `rundll32 LIBRARY,FUNCTION ARGS…` where the function starts the program
/// its arguments name: shell32's `ShellExec_RunDLL` (and its `A` and `W`),
/// url's `FileProtocolHandler` and zipfldr's `RouteTheCall`. Any other
/// function is the program itself.
pub(crate) fn rundll32(args: &[Arg]) -> Launch {
    let Some(first) = args.first().and_then(Arg::known) else {
        return Launch::Itself;
    };
    let lower = first.to_ascii_lowercase();
    let (library, mut function, mut at) = match lower.split_once(',') {
        Some((library, function)) => (library.to_string(), function.trim().to_string(), 1),
        None => (lower.clone(), String::new(), 1),
    };
    if function.is_empty() {
        function = args
            .get(1)
            .and_then(Arg::known)
            .map(|text| text.trim_start_matches(',').trim().to_ascii_lowercase())
            .unwrap_or_default();
        at = 2;
    }
    let library = library.rsplit(['\\', '/']).next().unwrap_or(&library);
    let library = library.strip_suffix(".dll").unwrap_or(library);
    let launches = matches!(
        (library, function.as_str()),
        (
            "shell32",
            "shellexec_rundll" | "shellexec_rundlla" | "shellexec_rundllw"
        ) | ("url", "fileprotocolhandler")
            | ("zipfldr", "routethecall")
    );
    if launches {
        runs(args, Some(at))
    } else {
        Launch::Itself
    }
}

/// `mshta`, the HTML application host: given a file (`app.hta`, a path on
/// this machine's disk) it runs the workspace's own application, as a
/// script file is. Any other target is code the line does not show: one on
/// another machine (`http:`, `https:`, `ftp:`, a share, `\\server\x.hta`) a
/// script it downloads, and any other scheme (`vbscript:`, `javascript:`,
/// `about:` with a script in it, `file:`, `res:`, `mhtml:`) code the guard
/// does not read.
pub(crate) fn mshta(args: &[Arg]) -> Launch {
    let Some(first) = args.first() else {
        return Launch::Itself;
    };
    let Some(text) = first.known() else {
        return Launch::Unread(first.clone());
    };
    let target = text.trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
    let lower = target.to_ascii_lowercase();
    let remote = ["http:", "https:", "ftp:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        || lower.starts_with("\\\\")
        || lower.starts_with("//")
        || lower.starts_with("file://")
            && !lower.starts_with("file:///")
            && !lower["file://".len()..].starts_with("localhost/");
    let scheme = lower.split_once(':').is_some_and(|(name, _)| {
        name.len() > 1
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if remote {
        Launch::Downloaded
    } else if scheme || target.is_empty() {
        Launch::Reads(crate::unit::Reads::Interpreter)
    } else {
        Launch::Itself
    }
}
