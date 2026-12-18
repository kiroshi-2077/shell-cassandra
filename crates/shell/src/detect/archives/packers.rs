//! `7z`, `rar`, `Expand-Archive` and `Compress-Archive`: the folder each unpacks into, the
//! archive it writes and the files it removes.

use super::tar::from_list;
use super::zip::readable;
use super::{git_reached, may_be_switch, Recursion};
use crate::powershell::Params;
use crate::unit::{may_be_option, Arg};
use crate::Shell;

/// The folders `7z x` and `7z e` unpack into: `-oDIR`, or the working
/// directory.
pub(super) fn seven_zip(args: &[Arg]) -> Option<Vec<Arg>> {
    let command = args.iter().find_map(|arg| {
        arg.known()
            .filter(|text| !text.starts_with('-'))
            .map(str::to_ascii_lowercase)
    })?;
    if !matches!(command.as_str(), "x" | "e") {
        return None;
    }
    let mut folders = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (text, known) = match arg {
            Arg::Known(text) => (text.as_str(), true),
            Arg::Unknown(_) | Arg::Template { .. } => (arg.text(), false),
            Arg::Input | Arg::Null => continue,
        };
        // Switches are not case-sensitive; `-ao` is another switch.
        let Some(folder) = text
            .get(..2)
            .filter(|prefix| prefix.eq_ignore_ascii_case("-o"))
            .map(|_| &text[2..])
            .filter(|folder| !folder.is_empty())
        else {
            continue;
        };
        // PowerShell reads `-oC:\Windows` as `-oC:` and `\Windows`; the
        // program may get either, so the folder is the two together.
        let folder = match iter.clone().next() {
            Some(rest) if folder.ends_with(':') && known => format!("{folder}{}", rest.text()),
            _ => folder.to_string(),
        };
        folders.push(if known {
            Arg::Known(folder)
        } else {
            Arg::Unknown(folder)
        });
    }
    if folders.is_empty() {
        folders.push(Arg::Known(".".to_string()));
    }
    Some(folders)
}

/// The folder `Expand-Archive` unpacks into: `-DestinationPath`, or the
/// second positional argument (the first when `-Path` is named), or the
/// working directory.
pub(super) fn expand_archive(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let named = params.values(&["destinationpath"]);
    if let Some(folder) = named.first() {
        return vec![(*folder).clone()];
    }
    let path_named = !params.values(&["path", "literalpath"]).is_empty();
    let folder = params
        .positional
        .get(usize::from(!path_named))
        .map_or_else(|| Arg::Known(".".to_string()), |folder| (*folder).clone());
    vec![folder]
}

/// The archive `Compress-Archive` writes: `-DestinationPath`, or the second
/// positional argument (the first when `-Path` or `-LiteralPath` is named).
pub(super) fn compress_archive(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let named = params.values(&["destinationpath"]);
    if let Some(archive) = named.first() {
        return vec![(*archive).clone()];
    }
    let path_named = !params.values(&["path", "literalpath"]).is_empty();
    params
        .positional
        .get(usize::from(!path_named))
        .map(|archive| (*archive).clone())
        .into_iter()
        .collect()
}

/// The archive `7z a`, `u`, `d` and `rn` write: the operand after the
/// command. A command only known when it runs may be one of them. An
/// argument whose readable start is `-` is a switch. With it, whether the
/// command is only known when it runs.
pub(super) fn seven_zip_written(args: &[Arg]) -> (Vec<Arg>, bool) {
    let mut positional = args.iter().filter(|arg| {
        let start = readable(arg);
        !(start.starts_with('-') && start.len() > 1)
    });
    let command = positional.next();
    let unsure = command.is_some_and(|command| command.known().is_none());
    let writes = command.is_some_and(|command| {
        command.known().is_none_or(|command| {
            matches!(
                command.to_ascii_lowercase().as_str(),
                "a" | "u" | "d" | "rn"
            )
        })
    });
    if !writes {
        return (Vec::new(), false);
    }
    (positional.next().cloned().into_iter().collect(), unsure)
}

/// The files `7z a` and `7z u` delete after adding them, which `-sdel`
/// asks for: the operands after the archive's name, the patterns of `-i`,
/// and the lists named with `@`; with none of them, `*`. `-si` packs its
/// input, not files, so with it there is no `*`. An argument whose
/// readable start is `-` is a switch whatever follows (`-p"$PASS"`); one
/// that may be `-i` adds a member only known when it runs. An argument
/// wholly unknown (`$OPTS`) may be a switch too, so the default `*` stays
/// among the members when the operands that are known leave none. One that
/// may be `-sdel` (see [`may_be_option`]) may delete them; with the members,
/// whether only such an argument does.
pub(super) fn seven_zip_removes(args: &[Arg], shell: Shell) -> (Vec<Arg>, bool) {
    let list = || Arg::Unknown("<files from a list>".to_string());
    let unread = may_be_option(args, shell, |start| {
        let start = start.to_ascii_lowercase();
        "-sdel".starts_with(&start) || start.starts_with("-sdel")
    });
    let mut recurses = if may_be_option(args, shell, |start| {
        let start = start.to_ascii_lowercase();
        "-r".starts_with(&start) || start.starts_with("-r")
    }) {
        Recursion::Every
    } else {
        Recursion::None
    };
    let mut deletes = false;
    let mut adds = false;
    let mut included = false;
    let mut input = false;
    let mut positional = 0;
    // The operands that cannot be a switch: the command, the archive and
    // the names after it.
    let mut definite = 0;
    let mut members = Vec::new();
    // The `-i!` patterns, and how each is looked for in the folders below.
    let mut recursive_members = Vec::new();
    let mut options_done = false;
    for arg in args {
        let start = readable(arg);
        let is_switch = !options_done && start.starts_with('-') && start.len() > 1;
        let text = match arg.known() {
            Some(text) if is_switch => text,
            None if is_switch => {
                // Only known when it runs: a switch, which may be `-i`.
                let letter = start[1..].chars().next();
                if letter.is_none_or(|c| c.eq_ignore_ascii_case(&'i') || !c.is_ascii_alphabetic()) {
                    included = true;
                    members.push(Arg::Unknown(arg.text().to_string()));
                }
                continue;
            }
            _ => {
                positional += 1;
                definite += usize::from(!may_be_switch(arg));
                match positional {
                    // The command: one that is not known may add.
                    1 => {
                        adds = arg.known().is_none_or(|text| {
                            matches!(text.to_ascii_lowercase().as_str(), "a" | "u")
                        });
                    }
                    2 => {}
                    _ => members.push(match arg.known() {
                        Some(text) if text.starts_with('@') => list(),
                        _ => arg.clone(),
                    }),
                }
                continue;
            }
        };
        if text == "--" {
            options_done = true;
        } else if text.eq_ignore_ascii_case("-sdel") {
            deletes = true;
        } else if text.eq_ignore_ascii_case("-r") {
            recurses = Recursion::Every;
        } else if text.eq_ignore_ascii_case("-r0") {
            recurses = Recursion::Patterns;
        } else if text.eq_ignore_ascii_case("-r-") {
            recurses = Recursion::None;
        } else if text
            .get(..3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("-si"))
        {
            // `-si` and `-si{name}`: what it packs is its input.
            input = true;
        } else if text
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("-i"))
        {
            // `-i!pattern`, `-ir!pattern`, `-ir0!pattern`, `-i@list`.
            included = true;
            match include_switch(text) {
                Include::Pattern(pattern, recursion) => {
                    recursive_members.push((Arg::Known(pattern.to_string()), recursion));
                    members.push(Arg::Known(pattern.to_string()));
                }
                Include::List => members.push(list()),
                Include::Nothing => {}
            }
        }
    }
    // Given no names and no `-i`, `a` and `u` pack everything under the
    // working directory (the default wildcard `*`). An argument that may be
    // a switch leaves it as one reading, so it stays when the operands that
    // are certain are no more than the command and the archive.
    let all_known = members.iter().all(|member| member.known().is_some());
    if !included && !input && positional >= 2 && definite <= 2 && all_known {
        members.push(Arg::Known("*".to_string()));
    }
    if (deletes || unread) && adds {
        members.extend(git_members(&members, &recursive_members, recurses, shell));
        (members, !deletes)
    } else {
        (Vec::new(), false)
    }
}

/// What a `-i` switch of 7-Zip includes.
enum Include<'a> {
    /// `-i!pattern`, with how the name is looked for in the folders below.
    Pattern(&'a str, Recursion),
    /// `-i@list`: the names a file lists.
    List,
    Nothing,
}

/// Reads the `-i` switch `text`: `-i!pattern`, `-ir!pattern`, `-ir0!pattern`,
/// `-i@list`.
fn include_switch(text: &str) -> Include<'_> {
    let rest =
        text[2..].trim_start_matches(|c: char| matches!(c, 'r' | 'R' | '-') || c.is_ascii_digit());
    // `-ir!` looks for the name in every folder below, and `-ir0!`
    // for a wildcard.
    let own = text[2..].len() - rest.len();
    let recursion = match text[2..2 + own].to_ascii_lowercase().as_str() {
        "r" => Recursion::Every,
        "r0" => Recursion::Patterns,
        _ => Recursion::None,
    };
    if let Some(pattern) = rest.strip_prefix('!') {
        Include::Pattern(pattern, recursion)
    } else if rest.starts_with('@') {
        Include::List
    } else {
        Include::Nothing
    }
}

/// The names a tracked-file listing adds to what 7-Zip packs: the files git
/// reaches below the members, and below each `-i!` pattern as it is looked
/// for.
fn git_members(
    members: &[Arg],
    recursive_members: &[(Arg, Recursion)],
    recurses: Recursion,
    shell: Shell,
) -> Vec<Arg> {
    let mut git = git_reached(members, recurses, shell, true);
    for (pattern, recursion) in recursive_members {
        for found in git_reached(
            std::slice::from_ref(pattern),
            (*recursion).max(recurses),
            shell,
            true,
        ) {
            if !git.contains(&found) {
                git.push(found);
            }
        }
    }
    git
}

/// The archive `rar` (and `WinRAR.exe`) writes with a command that makes,
/// adds to or changes one (`a`, `m`, `mf`, `u`, `f`, `d`, `c`, `ch`, `k`,
/// `rn`, `rr`, `s`, any case): the operand after the command. A command
/// only known when it runs may be one of them. Switches are single words
/// that start with `-`, anywhere before `--`. With it, whether the command
/// is only known when it runs.
pub(crate) fn rar_written(args: &[Arg]) -> (Vec<Arg>, bool) {
    let mut options_done = false;
    let mut positional = args.iter().filter(|arg| {
        let start = readable(arg);
        if options_done || !start.starts_with('-') || start.len() < 2 {
            return true;
        }
        options_done |= arg.known() == Some("--");
        false
    });
    let command = positional.next();
    let unsure = command.is_some_and(|command| command.known().is_none());
    let writes = command.is_some_and(|command| {
        command.known().is_none_or(|command| {
            matches!(
                command.to_ascii_lowercase().as_str(),
                "a" | "m" | "mf" | "u" | "f" | "d" | "c" | "ch" | "k" | "rn" | "rr" | "s"
            )
        })
    });
    if !writes {
        return (Vec::new(), false);
    }
    (positional.next().cloned().into_iter().collect(), unsure)
}

/// The files `rar` deletes after adding them: those of `m` and `mf`, and of
/// `a`, `u` and `f` given `-df`, `-dr` (to the recycle bin) or `-dw` (wiped).
/// They are the operands after the archive's name, and the lists named with
/// `@`; with none, everything under the working directory (`*`). Switches
/// are single words, not case-sensitive, and may stand anywhere before
/// `--`. A command only known when it runs may be `m`, and a switch only
/// known when it runs may be `-df`.
pub(super) fn rar_removes(args: &[Arg]) -> Vec<Arg> {
    let mut deletes = false;
    let mut positional: Vec<&Arg> = Vec::new();
    let mut options_done = false;
    for arg in args {
        let start = readable(arg);
        if options_done || !start.starts_with('-') || start.len() < 2 {
            positional.push(arg);
            continue;
        }
        match arg.known().map(str::to_ascii_lowercase).as_deref() {
            Some("--") => options_done = true,
            Some("-df" | "-dr" | "-dw") => deletes = true,
            Some(_) => {}
            None => {
                let letter = start[1..].chars().next();
                deletes |=
                    letter.is_none_or(|c| c.eq_ignore_ascii_case(&'d') || !c.is_ascii_alphabetic());
            }
        }
    }
    let Some((command, rest)) = positional.split_first() else {
        return Vec::new();
    };
    let removes =
        command
            .known()
            .is_none_or(|command| match command.to_ascii_lowercase().as_str() {
                "m" | "mf" => true,
                "a" | "u" | "f" => deletes,
                _ => false,
            });
    if !removes {
        return Vec::new();
    }
    // The first operand after the command is the archive, unless it is not
    // known which it is.
    let skip = usize::from(rest.first().is_some_and(|first| first.known().is_some()));
    let mut members: Vec<Arg> = rest
        .iter()
        .skip(skip)
        .map(|arg| match arg.known() {
            Some(text) if text.starts_with('@') => from_list(),
            _ => (*arg).clone(),
        })
        .collect();
    if members.is_empty() && !rest.is_empty() {
        members.push(Arg::Known("*".to_string()));
    }
    members
}
