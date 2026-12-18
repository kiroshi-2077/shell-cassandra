// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What a POSIX shell, csh and `trap` run: a `-c` script, a script file or
//! their input, and the options in front of them.

use super::{bash_long, cluster, fish, is_stdin, long_option, Launch, ShellFamily};
use crate::unit::{Arg, Reads};
use crate::Shell;

/// A POSIX shell: `-c` runs its first operand; a script file is its own
/// business; `--version` and `--help` print; with none of them, it reads
/// commands from its input. A letter or a long option that the shell's table
/// does not know, or that means one thing in one shell of that name and
/// another in another (`sh -O`), is not guessed at: the line is unknown.
pub(crate) fn shell(key: &str, args: &[Arg], line: Shell) -> Launch {
    match ShellFamily::of(key) {
        Some(ShellFamily::Fish) => fish(key, args).unwrap_or_else(|| generic(key, args)),
        Some(ShellFamily::Csh | ShellFamily::Tcsh) => csh(key, args, line),
        _ => generic(key, args),
    }
}

/// How bash reads the word `text` that has one dash and the name of a long
/// option (`-rcfile`): as the option, which it takes. `sh` may be bash, or
/// read the same word as a cluster of flags.
pub(crate) enum Dashed {
    /// A cluster of flags, or no long option of the shell.
    No,
    /// The long option, spelled with two dashes.
    Long(String),
    /// Either of them: the line is unknown.
    Either,
}

pub(crate) fn single_dash(key: &str, text: &str) -> Dashed {
    let family = ShellFamily::of(key);
    let named = text
        .strip_prefix('-')
        .filter(|name| !name.starts_with('-') && bash_long(name));
    match (family, named) {
        (Some(ShellFamily::Bash), Some(_)) => Dashed::Long(format!("-{text}")),
        (Some(ShellFamily::Sh), Some(_)) => Dashed::Either,
        _ => Dashed::No,
    }
}

pub(super) fn generic(key: &str, args: &[Arg]) -> Launch {
    generic_script(key, args, &mut None)
}

/// [`generic`], and the script it is given (the word after its options) in
/// `script`.
pub(super) fn generic_script(key: &str, args: &[Arg], script: &mut Option<Arg>) -> Launch {
    let mut command = false;
    let mut stdin = false;
    // Whether every word so far is a long option: bash reads one with a
    // single dash only in the run of them that starts its arguments, and
    // reads any other `-word` as a cluster of flags.
    let mut leading = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            return Launch::Script(Shell::Posix, arg.clone());
        };
        let spelled;
        let dashed = if leading {
            single_dash(key, text)
        } else {
            Dashed::No
        };
        let text = match dashed {
            Dashed::No => text,
            Dashed::Long(long) => {
                spelled = long;
                &spelled
            }
            Dashed::Either => return Launch::Unread(arg.clone()),
        };
        leading &= text.starts_with("--");
        match text {
            "--" => break,
            // `bash --version` prints and runs nothing.
            "--version" | "--help" if !command && !stdin => return Launch::Itself,
            "-" => {
                stdin = true;
                break;
            }
            text if text.starts_with("--") => {
                let long = long_option(key, text);
                if !long.known {
                    return Launch::Unread(arg.clone());
                }
                if long.skip {
                    iter.next();
                }
            }
            text if (text.starts_with('-') || text.starts_with('+')) && text.len() > 1 => {
                let flags = cluster(key, text);
                if flags.unknown {
                    return Launch::Unread(arg.clone());
                }
                if text[1..].contains('c') {
                    command = true;
                }
                if text[1..].contains('s') {
                    stdin = true;
                }
                for _ in 0..flags.taken {
                    iter.next();
                }
            }
            _ => {
                return if command {
                    Launch::Script(Shell::Posix, arg.clone())
                } else if stdin || is_stdin(text) {
                    Launch::Reads(Reads::Shell)
                } else {
                    *script = Some(arg.clone());
                    Launch::Itself
                };
            }
        }
    }
    match (command, iter.next()) {
        (true, Some(operand)) => Launch::Script(Shell::Posix, operand.clone()),
        (true, None) => Launch::Itself,
        (false, Some(operand @ Arg::Known(text))) if !stdin && !is_stdin(text) => {
            *script = Some(operand.clone());
            Launch::Itself
        }
        (false, Some(operand)) if !stdin && operand.known().is_none() => {
            Launch::Script(Shell::Posix, operand.clone())
        }
        _ => Launch::Reads(Reads::Shell),
    }
}

/// The line of csh or tcsh with a word it cannot read, after the commands
/// already read, which are judged still.
pub(super) fn unknown_after(mut codes: Vec<Arg>, word: Arg) -> Launch {
    if codes.is_empty() {
        return Launch::Unread(word);
    }
    // A command only known when it runs makes the line unknown already.
    if codes.iter().all(|code| code.known().is_some()) {
        codes.push(Arg::Unknown(word.text().to_string()));
    }
    Launch::Commands {
        shell: Shell::Posix,
        commands: codes,
        moves: false,
    }
}

/// csh and tcsh: the word after `-c` is the command, whatever it is, and
/// each later `-c` has one more; the other words after it are what the
/// command is given, but for one that may split into several words. Without a command, the first word that is no option is
/// the script, or the input when it names it (`/dev/stdin`), and the options
/// end there, and at `--` and after `-b`. A word that starts like an option
/// after `-c` is not guessed at. A word that may be several when the `line`'s
/// shell expands it (see [`crate::unit::may_split`]), or a wildcard a POSIX
/// shell expands into the names it matches, may be options.
pub(super) fn csh(key: &str, args: &[Arg], line: Shell) -> Launch {
    let mut codes: Vec<Arg> = Vec::new();
    let mut command = false;
    let mut operand = false;
    let mut stdin = false;
    let mut options = true;
    // `--` has been read: the next word is the script, `-` its input.
    let mut ended = false;
    // A word only known when it runs after the command: an argument of it,
    // unless a word follows it, which it may have made an option.
    let mut pending: Option<Arg> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(word) = pending.take() {
            return unknown_after(codes, word);
        }
        let Some(text) = arg.known() else {
            if codes.is_empty() && !command {
                return Launch::Script(Shell::Posix, arg.clone());
            }
            // One that may split into several words may hold a `-c` and its
            // command, at the end of the line too.
            if crate::unit::may_split(arg, line) {
                return unknown_after(codes, arg.clone());
            }
            pending = Some(arg.clone());
            continue;
        };
        if options && text == "--" {
            options = false;
            ended = true;
            continue;
        }
        if !options || !text.starts_with('-') || text == "-" {
            if text == "-" && (options || ended) {
                stdin = true;
                break;
            }
            if codes.is_empty() && !command {
                return if stdin || is_stdin(text) {
                    Launch::Reads(Reads::Shell)
                } else {
                    Launch::Itself
                };
            }
            // The names a wildcard matches may be options.
            if options && line == Shell::Posix && !codes.is_empty() && crate::unit::pattern(text) {
                return unknown_after(codes, arg.clone());
            }
            operand = true;
            continue;
        }
        match text {
            "--version" | "--help" if codes.is_empty() && !command && !stdin => {
                return Launch::Itself;
            }
            text if text.starts_with("--") => {
                if !long_option(key, text).known {
                    return unknown_after(codes, arg.clone());
                }
            }
            text => {
                if cluster(key, text).unknown {
                    return unknown_after(codes, arg.clone());
                }
                // `-s`, `-t` and `-i` read the commands from the input, and
                // the words after them are only arguments.
                if text[1..].contains(['s', 't', 'i']) {
                    stdin = true;
                }
                // `-b` ends the options: what follows is the script.
                if text[1..].contains('b') {
                    options = false;
                }
                if text[1..].contains('c') {
                    command = true;
                    let Some(code) = iter.next() else {
                        break;
                    };
                    if code
                        .known()
                        .is_some_and(|word| word.starts_with(['-', '+']))
                    {
                        return unknown_after(codes, code.clone());
                    }
                    codes.push(code.clone());
                }
            }
        }
    }
    match codes.len() {
        0 if command => Launch::Itself,
        0 if stdin || !operand => Launch::Reads(Reads::Shell),
        0 => Launch::Itself,
        1 => {
            let code = codes.remove(0);
            Launch::Script(Shell::Posix, code)
        }
        _ => Launch::Commands {
            shell: Shell::Posix,
            commands: codes,
            moves: false,
        },
    }
}

/// `trap ACTION SIGNAL…`: the action is a script that runs later, in this
/// shell. `trap -p` and `trap -l` print, `trap - SIGNAL` puts the default
/// back and `trap '' SIGNAL` ignores the signal: none runs anything.
pub(crate) fn trap(args: &[Arg]) -> Launch {
    match trap_operands(args) {
        None => Launch::Itself,
        Some((action, _)) => Launch::Script(Shell::Posix, action.clone()),
    }
}

/// The action of a `trap` and its signals, when the command sets one.
pub(super) fn trap_operands(args: &[Arg]) -> Option<(&Arg, &[Arg])> {
    let mut rest = args;
    if let Some(Arg::Known(first)) = rest.first() {
        if first == "--" {
            rest = &rest[1..];
        } else if first.len() > 1
            && first.starts_with('-')
            && first[1..]
                .chars()
                .all(|letter| matches!(letter, 'p' | 'l' | 'P'))
        {
            return None;
        }
    }
    match rest.split_first() {
        Some((Arg::Known(action), _)) if action == "-" => None,
        Some((action, signals)) => Some((action, signals)),
        None => None,
    }
}

/// Whether a subshell may copy the trap: zsh copies `ERR` (`ZERR`) and
/// `DEBUG`, bash `ERR` with `set -E` and `DEBUG` and `RETURN` with `set -T`,
/// also in `$(…)`. Then it runs from where a subshell has moved to as well.
/// A signal the guard does not know, or one only known when it runs, counts
/// as one that is. `EXIT` and the ordinary signals are reset in a subshell.
pub(crate) fn trap_inherited(args: &[Arg]) -> bool {
    let Some((_, signals)) = trap_operands(args) else {
        return false;
    };
    if signals.is_empty() {
        return true;
    }
    signals.iter().any(|signal| {
        let Some(name) = signal.known() else {
            return true;
        };
        let upper = name.to_ascii_uppercase();
        let name = upper.strip_prefix("SIG").unwrap_or(&upper);
        let real = name == "EXIT"
            || name.chars().all(|c| c.is_ascii_digit()) && !name.is_empty()
            || [
                "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "IOT", "BUS", "FPE", "KILL", "USR1",
                "SEGV", "USR2", "PIPE", "ALRM", "TERM", "STKFLT", "CHLD", "CLD", "CONT", "STOP",
                "TSTP", "TTIN", "TTOU", "URG", "XCPU", "XFSZ", "VTALRM", "PROF", "WINCH", "IO",
                "POLL", "PWR", "SYS", "EMT", "INFO", "LOST", "THR", "LIBRT",
            ]
            .contains(&name)
            || name.starts_with("RTMIN")
            || name.starts_with("RTMAX");
        !real
    })
}
