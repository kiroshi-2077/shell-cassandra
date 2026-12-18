// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The driver of the walk: how a line is split into units, parsed with the
//! grammar of its shell and walked node by node.

use std::rc::Rc;

use super::limits::{
    Recovery, LEXED_PIECE, MAX_DEPTH, MAX_LEN, MAX_LEXED, MAX_LEXED_BASE, MAX_NESTED_READ,
    MAX_QUIET, MAX_RECOVERIES, MAX_SCANNED, MAX_SCANNED_BASE,
};
use super::split::{
    Autocd, CmdState, ExtendedGlob, Platform, PowerShellState, ShellOptions, Split,
};
use super::{Arg, Unit};
use crate::{Problem, Shell};

/// Where a line runs: the drive its working directory is on, the drive its
/// home is on, and whether the caller names a root of Git Bash or Cygwin as a
/// mount of the drives.
pub(crate) type Host = (Option<char>, Option<char>, bool);

/// [`split_on`] a host that names no mount.
#[cfg(test)]
pub(crate) fn split(
    command: &str,
    shell: Shell,
    (drive, home_drive): (Option<char>, Option<char>),
) -> Split {
    split_on(command, shell, (drive, home_drive, false))
}

/// Split `command`, started on the drive `drive` with home on `home_drive`.
pub(crate) fn split_on(command: &str, shell: Shell, host: Host) -> Split {
    let mut split = Split::default();
    start(&mut split, false, host);
    split.work.line_len = command.len();
    split.cmd.extensions_off = crate::cmd::extensions_off(command);
    script(&mut split, command, shell, 0);
    if split.powershell.psdrive {
        start(&mut split, true, host);
        split.work.line_len = command.len();
        script(&mut split, command, shell, 0);
    }
    if (split.options.extended.ever || split.options.autocd.ever)
        && (split.bodies.has_units
            || !split.bodies.write_in_body.is_empty()
            || !split.bodies.read_in_body.is_empty())
    {
        start_again_extended(&mut split);
        split.work.line_len = command.len();
        script(&mut split, command, shell, 0);
    }
    split.hide_bodies();
    split.settle_later();
    split.settle_bodies();
    split.settle_functions();
    split.settle_pwd();
    split.settle_ruby_pwd();
    split
}

/// Whether `unit` may change the environment of the programs after it: it
/// exports a variable, turns them all on (`set -a`), reads a file that may
/// set them, or changes what a program's name stands for (an alias, a path
/// `hash` remembers, a builtin `enable` loads or turns off).
pub(super) fn sets_environment(unit: &Unit) -> bool {
    unit.key().is_some_and(|key| {
        matches!(
            key.as_str(),
            "export"
                | "declare"
                | "typeset"
                | "readonly"
                | "local"
                | "set"
                | "source"
                | "."
                | "read"
                | "let"
                | "mapfile"
                | "readarray"
                | "getopts"
                | "alias"
                | "unalias"
                | "hash"
                | "enable"
        ) || (key == "printf"
            && unit
                .args
                .iter()
                .filter_map(Arg::known)
                .any(|arg| arg.strip_prefix("-v").is_some()))
    })
}

/// Start `split` afresh for a read of the line from the drive `drive` with
/// home on `home_drive`; `psdrive` says the read knows the drives the line
/// makes. A function of its own, as [`start_again_extended`] is, so that the
/// `Split` it builds is not held on the stack while [`split`] reads the line:
/// the walk of a deeply nested line needs all of it.
#[inline(never)]
pub(super) fn start(split: &mut Split, psdrive: bool, (drive, home_drive, mounted): Host) {
    *split = Split {
        cmd: CmdState {
            current: drive,
            home: home_drive,
            ..CmdState::default()
        },
        platform: Platform {
            windows: drive.is_some() || home_drive.is_some(),
            mounted,
            ..Platform::default()
        },
        powershell: PowerShellState {
            psdrive,
            ..PowerShellState::default()
        },
        ..Split::default()
    };
}

/// Clear `split` for a second read of the line that reads the words of its
/// function bodies and loops with `extendedglob` on, and their commands of
/// one word with `autocd` on, whichever the line turns on, keeping what it was
/// started with. A function of its own, so that the `Split` it builds is
/// not held on the stack while [`split`] reads the line: the walk of a
/// deeply nested line needs all of it.
#[inline(never)]
fn start_again_extended(split: &mut Split) {
    let fresh = Split {
        options: ShellOptions {
            extended: ExtendedGlob {
                bodies: split.options.extended.ever,
                ..ExtendedGlob::default()
            },
            autocd: Autocd {
                bodies: split.options.autocd.ever,
                ..Autocd::default()
            },
            ..ShellOptions::default()
        },
        cmd: CmdState {
            current: split.cmd.current,
            home: split.cmd.home,
            ..CmdState::default()
        },
        platform: Platform {
            windows: split.platform.windows,
            mounted: split.platform.mounted,
            ..Platform::default()
        },
        powershell: PowerShellState {
            psdrive: split.powershell.psdrive,
            ..PowerShellState::default()
        },
        ..Split::default()
    };
    *split = fresh;
}

/// Whether `text`, a script or inline code `depth` levels deep, may be read:
/// not nested too deeply, not too long, and not the one that takes the
/// line past the budget of nested text. A finding says why when not.
pub(crate) fn within_limits(split: &mut Split, text: &str, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        split.problem(Problem::Opaque);
        return false;
    }
    if text.len() > MAX_LEN {
        split.problem(Problem::Opaque);
        return false;
    }
    depth == 0 || read_again(split, text)
}

/// Whether the caller's line, run by `shell`, reads another way than its text:
/// a NUL, which no program can be handed in an argument and a shell fed by
/// its input drops, in any shell; or, in a POSIX shell, a control
/// character a terminal acts on before the shell sees the line when the
/// line is typed into one, wherever it stands (a terminal does not know
/// quotes): every C0 control character but a tab and a line break (a
/// carriage return only before a line feed, where it ends the line), and
/// DEL.
fn controlled(text: &str, shell: Shell) -> bool {
    if text.contains('\0') {
        return true;
    }
    if shell != Shell::Posix {
        return false;
    }
    let bytes = text.as_bytes();
    // `\` and a carriage return and a line feed: the grammar reads a line
    // continuation, a shell the escaped carriage return and a line feed that
    // ends the command.
    if text.contains("\\\r\n") {
        return true;
    }
    bytes.iter().enumerate().any(|(at, &b)| match b {
        b'\t' | b'\n' => false,
        b'\r' => bytes.get(at + 1) != Some(&b'\n'),
        b => b < 0x20 || b == 0x7f,
    })
}

/// Whether `text`, a part of the line read again as a script of its own
/// (cmd's `ver && if …`, see [`crate::cmd`]), may be read: it is counted
/// against the budget of nested text, so a part that holds another such
/// part, and so on, cannot make the line be read again and again.
pub(crate) fn read_again(split: &mut Split, text: &str) -> bool {
    split.work.nested_bytes += text.len() + 1;
    if split.work.nested_bytes > MAX_NESTED_READ {
        split.problem(Problem::Opaque);
        return false;
    }
    true
}

/// Whether `text`, the value of a variable a program reads as the command
/// it runs (`npm_config_call='…' npx`), may be read as that command once
/// more. A line sets the value once and may run it many times (`npx; npx;
/// …`), each a reading of the whole value: the readings are bounded by the
/// longest line, as they would be had the line written the command out each
/// time (`npx -c '…'; npx -c '…'`). Past it, the line is unreadable.
pub(crate) fn read_from_variable(split: &mut Split, text: &str) -> bool {
    read_variable_command(split, text.len() + 1)
}

/// [`read_from_variable`] for a reading that costs `cost` bytes of the
/// budget. Once it is spent no command a variable sets is read again, and
/// the line has said so once.
pub(crate) fn read_variable_command(split: &mut Split, cost: usize) -> bool {
    if split.work.variable_bytes > MAX_LEN {
        return false;
    }
    split.work.variable_bytes += cost;
    if split.work.variable_bytes > MAX_LEN {
        split.problem(Problem::Opaque);
        return false;
    }
    true
}

/// Split `text`, run by `shell`, `depth` shells deep, into `split`.
pub(crate) fn script(split: &mut Split, text: &str, shell: Shell, depth: usize) {
    script_in(split, text, shell, depth, false);
}

/// As [`script`]; `here` says the script runs in this shell, as `eval`'s
/// does, so what it does to the working directory stays.
pub(crate) fn script_in(split: &mut Split, text: &str, shell: Shell, depth: usize, here: bool) {
    if !within_limits(split, text, depth) {
        return;
    }
    if depth == 0 && controlled(text, shell) {
        split.problem(Problem::Opaque);
    }
    if crate::tangled::too_tangled(text, shell, &mut split.work.pipes).is_some() {
        split.problem(Problem::Opaque);
        return;
    }
    if shell == Shell::PowerShell && split.splits_script(text) {
        split.problem(Problem::Unknown);
        return;
    }
    // A nested script (`bash -c 'cd x'`) runs in its own process: its `cd`
    // does not move the line that started it, and a function it defines is
    // not the line's. `eval`'s runs in this shell.
    let outer = split.dir_snapshot();
    // Its location stacks are its own, and empty: a `Pop-Location` there
    // does not take what the line saved.
    if !here {
        split.take_locations();
    }
    // (The line itself, at depth 0, is the shell whose functions these are.)
    let apart = !here && depth > 0;
    split.depth.subshell += usize::from(apart);
    // A group a `coproc`, `time`, `!` or `repeat` opens closes in the same
    // script.
    let groups = std::mem::take(&mut split.zsh_repeat.open_groups);
    // So does the body of a `repeat`, and a list its `do` opens.
    let repeats = split.take_repeats();
    // A new process has none of the session's default parameter values;
    // `Invoke-Expression` runs its text with them.
    let defaults = (!here).then(|| std::mem::take(&mut split.powershell.defaults));
    let (base, at) = (split.depth.tree_base, split.depth.tree_level);
    split.depth.tree_base = base + at;
    split.depth.tree_level = 0;
    match shell {
        Shell::Posix => crate::posix::split(split, text, depth),
        Shell::PowerShell => crate::powershell::split(split, text, depth),
        Shell::Cmd => crate::cmd::split(split, text, depth),
    }
    split.depth.tree_base = base;
    split.depth.tree_level = at;
    // One it never closes (`coproc {`) is a line the shell does not run
    // as written.
    if std::mem::replace(&mut split.zsh_repeat.open_groups, groups) > 0 {
        split.problem(Problem::Opaque);
    }
    split.restore_repeats(repeats);
    split.depth.subshell -= usize::from(apart);
    if let Some(defaults) = defaults {
        split.powershell.defaults = defaults;
    }
    if depth == 0 {
        split.note_end();
    }
    if !here {
        split.restore_dir(outer);
    }
}

/// `text` with each NUL written as another character of the same length (see
/// [`parse`]): a space where it is at a word's edge, a `,` inside one.
fn without_nul(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let edge =
        |c: Option<&char>| c.is_none_or(|c| c.is_whitespace() || ";|&(){}<>`\0".contains(*c));
    chars
        .iter()
        .enumerate()
        .map(|(at, &c)| {
            if c != '\0' {
                c
            } else if edge(at.checked_sub(1).and_then(|before| chars.get(before)))
                || edge(chars.get(at + 1))
            {
                ' '
            } else {
                ','
            }
        })
        .collect()
}

/// Parse `text` with `language`; `None` (and a finding) when the parser
/// gives nothing back or reads past its budget (see [`MAX_LEXED`], and for a
/// grammar whose recoveries are counted, [`MAX_RECOVERIES`] and
/// [`MAX_SCANNED`]), and a finding beside the tree when part of it is an
/// error.
///
/// A grammar whose recoveries are counted is first run without its log, for
/// as many of the line's steps as [`MAX_QUIET`] leaves: a text it reads
/// whole in them with no error is read as fast as the grammar reads, and
/// started no recovery (a recovery leaves an error or a missing node in the
/// tree). Any other is read again from its start with the log kept, so what
/// is counted is what the log of the whole parse says, and the quiet run
/// only adds the steps it was allowed.
pub(crate) fn parse(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
) -> Option<tree_sitter::Tree> {
    parse_reporting(split, text, language, recovery, true)
}

/// [`parse`] that leaves the finding for an error in the tree to its caller
/// (see [`not_read_in_full`]), which says whether the tree is read in full
/// another way; every other finding is made as `parse` makes it.
pub(crate) fn parse_unreported(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
) -> Option<tree_sitter::Tree> {
    parse_reporting(split, text, language, recovery, false)
}

/// The finding for a tree with an error in it: the line is not read in full.
pub(crate) fn not_read_in_full(split: &mut Split) {
    split.problem(Problem::Opaque);
}

fn parse_reporting(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
    report: bool,
) -> Option<tree_sitter::Tree> {
    // A grammar's scanner reads a NUL as the end of its input, and stops
    // there inside quotes: a line with one is unreadable already
    // (`controlled`), and the grammar is handed another character in its
    // place, so what follows it is still read. A shell fed the line drops a
    // NUL, so one that starts or ends a word, or stands by a space, is a
    // space; one inside a word is a `,`, which keeps the word whole. The walk
    // reads the text as written.
    let stood;
    let text = if text.contains('\0') {
        stood = without_nul(text);
        stood.as_str()
    } else {
        text
    };
    // A grammar's scanner asks the host's C library whether a character past
    // ASCII is a space or a letter, and the libraries disagree: the grammar
    // is handed none of them (see [`crate::classes`]), written as ASCII or
    // as a letter of the same length, and a text that holds one where a
    // scanner asks is `unknown`, as one that holds an ASCII control some
    // library classes as a space (U+001C to U+001F). The walk reads the text
    // as written.
    let hosted;
    let posix = *language == tree_sitter_bash::LANGUAGE.into();
    let text = if text.is_ascii() && !(posix && crate::classes::holds_control_blank(text)) {
        text
    } else if posix {
        hosted = match crate::classes::posix_varies(text) {
            crate::classes::Varies::No => crate::classes::posix_stand_in(text),
            crate::classes::Varies::Unknown => {
                split.problem(Problem::Unknown);
                crate::classes::posix_stand_in(text)
            }
            // A text the grammar would read as another is never safe, but
            // what the line does beside the here-document is still found, so
            // it is read all the same, with a blank read as a space where it
            // may end the delimiter and the lines after the document are
            // code.
            crate::classes::Varies::Unreadable => {
                split.problem(Problem::Opaque);
                crate::classes::posix_stand_in_spaced(text)
            }
        };
        hosted.as_ref()
    } else if *language == tree_sitter_powershell::LANGUAGE.into() {
        hosted = crate::classes::powershell_stand_in(text);
        hosted.as_ref()
    } else {
        text
    };
    let bytes = text.as_bytes();
    // The budgets are the line's, shared by every script and piece of code
    // in it, so a line that starts many cannot spend them many times over.
    split.work.parsed_bytes = split.work.parsed_bytes.saturating_add(bytes.len());
    let allowed = MAX_LEXED
        .saturating_mul(split.work.parsed_bytes)
        .saturating_add(MAX_LEXED_BASE);
    let scan_allowed = MAX_SCANNED
        .saturating_mul(split.work.parsed_bytes)
        .saturating_add(MAX_SCANNED_BASE);
    // A budget an earlier parse of the line spent is checked only as the
    // grammar reads, and a grammar starts its first recovery from an error
    // in full before it reads again: each later script with an error would
    // pay for one, with no limit but the length of the line. So a parse
    // starts only while every budget is left.
    if split.work.lexed_bytes > allowed
        || split.work.scanned_chars > scan_allowed
        || split.work.recoveries > MAX_RECOVERIES
    {
        split.problem(Problem::Opaque);
        return None;
    }
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(language).is_err() {
        split.problem(Problem::Opaque);
        return None;
    }
    let quiet = MAX_QUIET.saturating_sub(split.work.quiet_reports);
    if recovery == Recovery::Counted && quiet > 0 {
        let budget = allowed.saturating_sub(split.work.lexed_bytes);
        let run = parse_once(&mut parser, text, budget, Log::Quiet(quiet));
        split.work.quiet_reports = split.work.quiet_reports.saturating_add(run.steps);
        split.work.lexed_bytes = split.work.lexed_bytes.saturating_add(run.lexed);
        match run.tree {
            Some(tree) if !tree.root_node().has_error() => return Some(tree),
            _ if run.over => {
                split.problem(Problem::Opaque);
                return None;
            }
            _ => {}
        }
        // Read again from the start, not from where the quiet run stopped.
        parser.reset();
    }
    let logged = match recovery {
        Recovery::Counted => Log::Counted {
            scan: scan_allowed.saturating_sub(split.work.scanned_chars),
            recoveries: MAX_RECOVERIES.saturating_sub(split.work.recoveries),
        },
        Recovery::Cheap => Log::Off,
    };
    let budget = allowed.saturating_sub(split.work.lexed_bytes);
    let run = parse_once(&mut parser, text, budget, logged);
    split.work.lexed_bytes = split.work.lexed_bytes.saturating_add(run.lexed);
    split.work.scanned_chars = split.work.scanned_chars.saturating_add(run.scanned);
    split.work.recoveries = split.work.recoveries.saturating_add(run.recoveries);
    if run.over {
        split.problem(Problem::Opaque);
        return None;
    }
    if let Some(tree) = run.tree {
        if report && tree.root_node().has_error() {
            not_read_in_full(split);
        }
        Some(tree)
    } else {
        split.problem(Problem::Opaque);
        None
    }
}

/// How one run of a grammar over a text is watched (see [`parse`]).
#[derive(Clone, Copy)]
enum Log {
    /// No log, and no steps counted: cmd's grammar.
    Off,
    /// No log, for at most this many of the grammar's reports of its
    /// progress (see [`MAX_QUIET`]); the run stops at an error.
    Quiet(usize),
    /// The log kept, and the run stopped past this many characters its
    /// lexer moves over or recoveries it starts.
    Counted { scan: usize, recoveries: usize },
}

/// What one run of a grammar over a text read and found.
struct Run {
    tree: Option<tree_sitter::Tree>,
    /// Whether it read past a budget, the bytes it was handed or what the
    /// log counted (not the steps of a quiet run, which only end it).
    over: bool,
    lexed: usize,
    scanned: usize,
    recoveries: usize,
    /// The reports of its progress a quiet run took.
    steps: usize,
}

/// Run `parser` over `text` once, handed at most `budget` bytes and watched
/// as `log` says.
fn parse_once(parser: &mut tree_sitter::Parser, text: &str, budget: usize, log: Log) -> Run {
    use std::cell::Cell;
    let bytes = text.as_bytes();
    let (scan_budget, recovery_budget) = match log {
        Log::Counted { scan, recoveries } => (scan, recoveries),
        Log::Off | Log::Quiet(_) => (usize::MAX, usize::MAX),
    };
    // What the grammar's log has said so far: the characters its lexer moved
    // over, and the recoveries from an error it started.
    let logged = Rc::new([Cell::new(0_usize), Cell::new(0_usize)]);
    if let Log::Counted { .. } = log {
        let logged = Rc::clone(&logged);
        parser.set_logger(Some(Box::new(move |kind, message: &str| {
            let at = match kind {
                tree_sitter::LogType::Lex => 0,
                tree_sitter::LogType::Parse if message.starts_with("resume version") => 1,
                tree_sitter::LogType::Parse => return,
            };
            logged[at].set(logged[at].get().saturating_add(1));
        })));
    }
    // The bytes handed to the grammar so far.
    let lexed = Cell::new(0_usize);
    let over = || {
        lexed.get() > budget || logged[0].get() > scan_budget || logged[1].get() > recovery_budget
    };
    let mut read = |at: usize, _: tree_sitter::Point| -> &[u8] {
        // Past a budget the text ends here, so a lexer that reads on to the
        // end of the line at every token stops at once, not at the next
        // look the parser takes at its progress.
        if over() {
            lexed.set(lexed.get().saturating_add(1));
            return &[];
        }
        // A piece at a time, ending where a character does: the lexer asks
        // again past each piece, and whenever it goes back before one.
        let end = (at.saturating_add(LEXED_PIECE)..=bytes.len())
            .find(|end| text.is_char_boundary(*end))
            .unwrap_or(bytes.len());
        let piece = bytes.get(at..end).unwrap_or_default();
        lexed.set(lexed.get().saturating_add(piece.len().max(1)));
        piece
    };
    // The reports a quiet run took, and whether it may take another.
    let steps = Cell::new(0_usize);
    let mut progress = |state: &tree_sitter::ParseState| {
        let quiet_over = match log {
            Log::Quiet(allowed) => {
                steps.set(steps.get().saturating_add(1));
                state.has_error() || steps.get() > allowed
            }
            Log::Off | Log::Counted { .. } => false,
        };
        if quiet_over || over() {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let tree = parser.parse_with_options(&mut read, None, Some(options));
    if let Log::Counted { .. } = log {
        parser.set_logger(None);
    }
    Run {
        tree,
        over: over(),
        lexed: lexed.get(),
        scanned: logged[0].get(),
        recoveries: logged[1].get(),
        steps: steps.get(),
    }
}

/// Visit every node under `root`, without recursion, so a deep tree cannot
/// overflow the stack.
pub(crate) fn for_each_node<'tree>(
    root: tree_sitter::Node<'tree>,
    mut visit: impl FnMut(tree_sitter::Node<'tree>),
) {
    let mut cursor = root.walk();
    loop {
        visit(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// Visit the nodes under `root`, without recursion, going into the children
/// of a node only when `visit` says so.
pub(crate) fn for_each_node_until<'tree>(
    root: tree_sitter::Node<'tree>,
    mut visit: impl FnMut(tree_sitter::Node<'tree>) -> bool,
) {
    let mut cursor = root.walk();
    loop {
        if visit(cursor.node()) && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// The source text of `node`.
pub(crate) fn text<'s>(node: &tree_sitter::Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or_default()
}
