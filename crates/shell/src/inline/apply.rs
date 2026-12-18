// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the reader of inline code found, in the shell's own terms: a delete
//! is `rm -rf PATH`, a move `mv`, a command line a script `sh -c` reads, a
//! literal argument list a unit. The code itself is read by
//! `shell-cassandra-code`; nothing here knows a language.

use shell_cassandra_code::{self as reader, Act, Budget, Language};

use super::Code;
use crate::launch;
use crate::unit::{self, Arg, Split, Unit};
use crate::{Problem, Shell};

/// A value of the code as the shell's rules take an argument.
fn arg(value: reader::Arg) -> Arg {
    match value {
        reader::Arg::Known(text) => Arg::Known(text),
        reader::Arg::Unknown(text) => Arg::Unknown(text),
        // A path somewhere in a folder reads as a word with an expansion at
        // its end: `'/home/me/.ssh/id_' + n` as `~/.ssh/$n` is.
        reader::Arg::Below { folder, source } => Arg::Template {
            text: format!("{folder}{}", crate::posix::OPAQUE),
            source: source.into(),
            runs: false,
        },
    }
}

/// The work the reader may do for the line: every reading of its code, and of
/// the code inside that code, draws from the one budget, made for the line's
/// length at its first reading, so nesting does not multiply the work.
fn budget<'s>(split: &'s mut Split, code: &str) -> &'s Budget {
    let len = split.work.line_len.max(code.len());
    split.work.reader.get_or_insert_with(|| Budget::new(len))
}

/// Read `pieces` of code in `language`, run `depth` levels deep, from the
/// directory the interpreter is told to work in, and add what they do to the
/// split.
pub(crate) fn apply_all(split: &mut Split, language: Language, code: &Code, depth: usize) {
    let outer = split.dir_snapshot();
    match &code.dir {
        Some(dir @ Arg::Known(_)) => run(split, "cd", vec![flag("--"), dir.clone()], depth),
        Some(_) => split.problem(Problem::Unknown),
        None => {}
    }
    if code.input {
        split.problem(Problem::Unknown);
    }
    // Code in an ANSI-C word is the text it decodes to.
    let ansi = split.ansi_c_words();
    let pieces: Vec<Arg> = code
        .pieces
        .iter()
        .map(|piece| match crate::brace::ansi_word(piece) {
            Some(text) if ansi => Arg::Known(text),
            _ => piece.clone(),
        })
        .collect();
    for piece in &pieces {
        match piece {
            Arg::Known(text) => apply(split, language, text, depth, false),
            _ => split.problem(Problem::Unknown),
        }
    }
    // Only a single plain script in an unchanged environment can be fully understood.
    let read = match pieces.as_slice() {
        [Arg::Known(text)] if code.plain && !split.environment_set() => {
            let understood = if code.python2 {
                budget(split, text).understand_python2(text)
            } else {
                budget(split, text).understand(language, text)
            };
            matches!(understood, reader::Understanding::Understood { .. })
        }
        _ => false,
    };
    split.output.unread |= !read;
    split.restore_dir(outer);
}

/// Read code an interpreter takes from its input (a here-document or
/// here-string), run `depth` levels deep, and add what it does to the split.
/// What it finds is kept, but code that is not written whole on the line is
/// never read whole, so a line it finds nothing in is `unknown`. Python reads
/// its input as bytes, and honours a coding declaration in the first two
/// lines that decodes them to other text than the reader sees: such code is
/// not read.
pub(crate) fn apply_input(split: &mut Split, language: Language, code: &str, depth: usize) {
    split.output.unread = true;
    if language == Language::Python && reader::declares_other_encoding(code) {
        split.problem(Problem::Unknown);
    }
    apply(split, language, code, depth, false);
}

/// Read `code` in `language`, run `depth` levels deep, and add what it does
/// to the split. `unplaced` is whether the code starts in a directory only
/// known when it runs (it is a piece of nested code run after a `chdir` the
/// reader cannot place).
fn apply(split: &mut Split, language: Language, code: &str, depth: usize, unplaced: bool) {
    if !unit::within_limits(split, code, depth) {
        return;
    }
    if split.depth.tree_base + split.depth.tree_level > unit::MAX_LEVELS_ABOVE_CODE {
        split.problem(Problem::Opaque);
        return;
    }
    read_code(split, language, code, depth, unplaced);
}

/// [`apply`], once the code is let be read.
fn read_code(split: &mut Split, language: Language, code: &str, depth: usize, unplaced: bool) {
    let reading = budget(split, code).read(language, code);
    if reading.deep {
        split.problem(Problem::Opaque);
    }
    // A `chdir` in the code moves its own process, not the line.
    let outer = split.dir_snapshot();
    let places = places(budget(split, code), &reading.acts, depth);
    if places.len() == 1 {
        for act in reading.acts {
            perform(split, act, depth, unplaced);
        }
    } else {
        // The code can be in any of these places when it runs an act: a
        // function is defined before the `chdir` and called after it, a loop's
        // second pass follows the first pass's `chdir`, an action registered
        // for later runs when the code ends. So each act is judged from
        // each place, and from nowhere known where that cannot be told.
        for act in reading.acts {
            if matches!(act, Act::Chdir(_)) {
                // Only where it goes is read here; the places hold the rest.
                perform(split, act, depth, unplaced);
                split.restore_dir(outer.clone());
                continue;
            }
            for place in &places {
                for dir in place {
                    run(split, "cd", vec![flag("--"), dir.clone()], depth);
                }
                let unplaced = after(unplaced, place);
                perform(split, act.clone(), depth, unplaced);
                split.restore_dir(outer.clone());
            }
        }
    }
    split.restore_dir(outer);
}

/// Whether nested code (`exec("…")`, `eval("…")`), run `depth` levels deep,
/// may change the directory: it is read, with its own language and at any
/// depth, and holds a `chdir`. Code the reader cannot follow, or that is too
/// long or too deep to read, may.
fn changes_directory(budget: &Budget, language: Language, code: &str, depth: usize) -> bool {
    if depth > unit::MAX_DEPTH || code.len() > unit::MAX_LEN {
        return true;
    }
    let reading = budget.read(language, code);
    reading.deep
        || reading.acts.iter().any(|act| match act {
            Act::Chdir(_) | Act::Unread(_) => true,
            Act::Code(language, text) => changes_directory(budget, *language, text, depth + 1),
            _ => false,
        })
}

/// The most places code is judged from: past it, from none known.
const MAX_PLACES: usize = 12;

/// Where the code may be when it runs an act: each is the `cd`s that lead
/// there from where the code starts. Just the start (one place, no `cd`s)
/// when the code never changes directory. Else the start, each `chdir`'s
/// target and the places the `chdir`s lead to one after another as they are
/// written: a target that is an absolute folder is where the code is, and one
/// below where it was (`sub`) is another folder below the start, so those
/// places hold wherever the code can be. When the targets mix the two, one
/// goes up (`..`) or is only known when it runs, or a nested piece of code
/// holds a `chdir` (read, not searched for, at any depth) or cannot be read,
/// the code may be anywhere, and a relative path is only known when it runs.
/// The count is known before any place is built, so many `chdir`s cost no
/// more than their number.
fn places(budget: &Budget, acts: &[Act], depth: usize) -> Vec<Vec<Arg>> {
    let mut targets = Vec::new();
    let mut hidden = false;
    for act in acts {
        match act {
            Act::Chdir(target) => targets.push(arg(target.clone())),
            Act::Code(language, text) => {
                hidden |= changes_directory(budget, *language, text, depth + 1);
            }
            _ => {}
        }
    }
    placed(&targets, hidden)
}

/// The places of [`places`], for the `chdir` targets of the code and whether
/// nested code may change directory.
fn placed(targets: &[Arg], hidden: bool) -> Vec<Vec<Arg>> {
    if targets.is_empty() && !hidden {
        return vec![Vec::new()];
    }
    let (mut absolute, mut below, mut unknown) = (false, false, hidden);
    for target in targets {
        match target.known() {
            Some(dir) if dir.starts_with(['/', '~']) => absolute = true,
            Some(dir) if !dir.split('/').any(|part| part == "..") => below = true,
            _ => unknown = true,
        }
    }
    // The start, each target, and each run of targets from the first, which
    // is one fewer than the targets: counted before any is built, as each run
    // holds the targets before it, so that many `chdir`s cost no more than
    // their number and not the square of it. (With no target the code is
    // `unknown` here, from nested code that may change directory.)
    let count = 2 * targets.len();
    if unknown || (absolute && below) || count > MAX_PLACES {
        return vec![Vec::new(), vec![Arg::Unknown("a directory".to_string())]];
    }
    let mut places = vec![Vec::new()];
    for (at, target) in targets.iter().enumerate() {
        places.push(vec![target.clone()]);
        built(1);
        if at > 0 {
            places.push(targets[..=at].to_vec());
            built(at + 1);
        }
    }
    places
}

thread_local! {
    /// The targets the places [`placed`] built hold, in all, for its test.
    #[cfg(test)]
    static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Note that a place of `targets` targets was built, for the test of
/// [`placed`] (nothing outside it).
fn built(targets: usize) {
    #[cfg(test)]
    BUILT.with(|built| built.set(built.get() + targets));
    #[cfg(not(test))]
    let _ = targets;
}

/// Add what one act does to the split, as the shell command that does the
/// same.
///
/// `unplaced` is whether the code is in a directory only known when it runs:
/// a path that counts from there, and a program or script run from there, is
/// only known when it runs too, so each is `unknown` (a delete or a write is
/// judged as the shell judges one from such a place, and a path of its own
/// that is absolute or in the home directory is judged as it is anywhere).
fn perform(split: &mut Split, act: Act, depth: usize, unplaced: bool) {
    match act {
        // A `~` in the code is the home directory to the reader (`~` stands
        // for `os.path.expanduser('~')`, `Path.home()` and for a shell word
        // the shell expanded), but Python, Node, Ruby and Perl write and
        // delete the literal `./~/…` name the code spells. A read already
        // judges both; so do a write and a delete.
        Act::Remove(path) => {
            for path in tilde_paths(arg(path)) {
                run(split, "rm", vec![flag("-rf"), flag("--"), path], depth);
            }
        }
        Act::Write(path) => {
            for path in tilde_paths(arg(path)) {
                split.write(Shell::Posix, path);
            }
        }
        Act::Read(path) => read_file(split, arg(path), depth, unplaced),
        Act::ReadTree(path) => read_tree(split, arg(path), depth, unplaced),
        Act::Opaque(path) => opened(split, "cat", vec![flag("--")], arg(path), true, depth),
        Act::Move { from, to } => run(split, "mv", vec![flag("--"), arg(from), arg(to)], depth),
        Act::Link { target, link } => {
            run(
                split,
                "ln",
                vec![flag("-s"), flag("--"), arg(target), arg(link)],
                depth,
            );
        }
        Act::Chmod { path, mode } => {
            run(
                split,
                "chmod",
                vec![flag("--"), arg(mode), arg(path)],
                depth,
            );
        }
        Act::Chown(path) => run(
            split,
            "chown",
            vec![flag("--"), Arg::Known("user".to_string()), arg(path)],
            depth,
        ),
        Act::Chdir(path) => run(split, "cd", vec![flag("--"), arg(path)], depth),
        Act::In(dir, acts) => in_directory(split, arg(dir), acts, depth, unplaced),
        Act::Script(script) => run_script(split, arg(script), depth, unplaced),
        Act::Program(words) => run_program(split, words, depth, unplaced),
        Act::Code(language, text) => apply(split, language, &text, depth + 1, unplaced),
        Act::Unread(_) | Act::Loads(_) => split.problem(Problem::Unknown),
        Act::Downloaded(_) => {
            split.problem(Problem::Opaque);
            split.problem(Problem::Unknown);
        }
        Act::Environment => {}
        Act::Started(acts) => {
            split.problem(Problem::Unknown);
            for act in acts {
                perform(split, act, depth, unplaced);
            }
        }
    }
}

/// Add the read of the file `path` as `cat` does it.
fn read_file(split: &mut Split, path: Arg, depth: usize, unplaced: bool) {
    let doubt = read_doubt(&path, unplaced);
    if let Some(literal) = literal_tilde(&path) {
        opened(split, "cat", vec![flag("--")], literal, false, depth);
    }
    opened(split, "cat", vec![flag("--")], path, doubt, depth);
}

/// Add the read of every file under `path` as `grep -r` does it.
fn read_tree(split: &mut Split, path: Arg, depth: usize, unplaced: bool) {
    let doubt = read_doubt(&path, unplaced);
    let args = vec![flag("-r"), flag("--"), Arg::Known("x".to_string())];
    if let Some(literal) = literal_tilde(&path) {
        opened(split, "grep", args.clone(), literal, false, depth);
    }
    opened(split, "grep", args, path, doubt, depth);
}

/// `path` as the code writes it, and as the name in the working directory it
/// also is when it starts with `~` (`./~/…`). The literal name is first, as
/// [`read_file`] gives it.
fn tilde_paths(path: Arg) -> Vec<Arg> {
    match literal_tilde(&path) {
        Some(literal) => vec![literal, path],
        None => vec![path],
    }
}

/// Add the acts that run in the directory `dir`, as a `cd` to it and back.
fn in_directory(split: &mut Split, dir: Arg, acts: Vec<Act>, depth: usize, unplaced: bool) {
    let outer = split.dir_snapshot();
    let unplaced = after(unplaced, std::slice::from_ref(&dir));
    run(split, "cd", vec![flag("--"), dir], depth);
    for act in acts {
        perform(split, act, depth, unplaced);
    }
    split.restore_dir(outer);
}

/// Add the run of `script` by a shell, as `sh -c` does it.
fn run_script(split: &mut Split, script: Arg, depth: usize, unplaced: bool) {
    if unplaced {
        split.problem(Problem::Unknown);
    }
    run(split, "sh", vec![flag("-c"), script], depth);
}

/// Add the start of a program with its arguments, `words`.
fn run_program(split: &mut Split, words: Vec<reader::Arg>, depth: usize, unplaced: bool) {
    let mut words: Vec<Arg> = words.into_iter().map(arg).collect();
    if words.is_empty() {
        return;
    }
    if unplaced {
        split.problem(Problem::Unknown);
    }
    let program = words.remove(0);
    let unknown = words.iter().any(|word| word.known().is_none());
    let name = program.known().map(str::to_string);
    let before = split.output.units.len();
    launch::add(split, Unit::new(Shell::Posix, program, words, None), depth);
    if unknown
        && !split
            .output
            .units
            .get(before..)
            .unwrap_or_default()
            .iter()
            .any(|unit| unit.key().is_some() && unit.key() == name)
    {
        split.problem(Problem::Unknown);
    }
}

/// Whether the code is still in a directory only known when it runs after the
/// `cd`s of `dirs` from a start that was (`unplaced`) or was not: an absolute
/// folder places it, one below where it was or above it (`..`) keeps it
/// where it was, and one only known when it runs leaves it unplaced.
fn after(unplaced: bool, dirs: &[Arg]) -> bool {
    dirs.iter().fold(unplaced, |state, dir| match dir.known() {
        Some(text) if text.starts_with(['/', '~']) => false,
        Some(_) => state,
        None => true,
    })
}

/// Why a read of `path` is `unknown`, if it is: the path is only known when
/// the code runs, or known in part, or counts from a directory only known
/// when it runs (`unplaced`). A path of the home directory or an absolute one
/// is the same wherever the code is, and so is a key it names (which the unit
/// finds and says as `read_secret`).
/// A path the code reads that starts with `~` as the name in the working
/// directory it also is: Python and JavaScript do not expand a `~`, so
/// `open('~/x')` opens `./~/x`. The path is read as the home directory's
/// too (`os.path.expanduser` gives the same text), so each is judged.
fn literal_tilde(path: &Arg) -> Option<Arg> {
    let text = path.known().filter(|text| text.starts_with('~'))?;
    Some(Arg::Known(format!("./{text}")))
}

fn read_doubt(path: &Arg, unplaced: bool) -> bool {
    match path.known() {
        None => true,
        Some(text) => unplaced && !text.starts_with(['/', '~']),
    }
}

fn flag(text: &str) -> Arg {
    Arg::Known(text.to_string())
}

/// Add the unit `program args… path`, which opens the file the code names.
/// If the program was replaced or skipped, report any uncertainty about its path.
fn opened(
    split: &mut Split,
    program: &str,
    mut args: Vec<Arg>,
    path: Arg,
    doubt: bool,
    depth: usize,
) {
    args.push(path);
    let before = split.output.units.len();
    run(split, program, args, depth);
    if !doubt {
        return;
    }
    if !split
        .output
        .units
        .get(before..)
        .unwrap_or_default()
        .iter()
        .any(|unit| unit.key().as_deref() == Some(program))
    {
        split.problem(Problem::Unknown);
    }
}

/// Add the unit `program args…`, as if the line had run it.
fn run(split: &mut Split, program: &str, args: Vec<Arg>, depth: usize) {
    launch::add(
        split,
        Unit::new(Shell::Posix, flag(program), args, None),
        depth,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shorten(code: &str) -> String {
        let line = code.lines().next().unwrap_or_default().trim();
        let mut short: String = line.chars().take(60).collect();
        if short.len() < line.len() {
            short.push('…');
        }
        short
    }

    /// The targets the places of `count` `chdir`s to `target` hold, built.
    fn built_for(count: usize, target: &str) -> (usize, usize) {
        BUILT.with(|built| built.set(0));
        let targets = vec![Arg::Known(target.to_string()); count];
        let places = placed(&targets, false);
        (places.len(), BUILT.with(std::cell::Cell::get))
    }

    /// The places of many `chdir`s are counted before they are built: each
    /// run of targets holds those before it, so building them all took the
    /// square of the `chdir`s in memory (#346). Six are twelve places, the
    /// most there may be, and hold 1 + 3 + 4 + 5 + 6 + 7 = 26 targets in all;
    /// a seventh is more, so none is built, whatever the count.
    #[test]
    fn many_chdirs_build_no_place_past_the_limit() {
        assert_eq!(built_for(1, "/a"), (2, 1));
        assert_eq!(built_for(3, "a"), (6, 1 + 3 + 4));
        assert_eq!(built_for(6, "/a"), (MAX_PLACES, 26));
        for count in [7, 8, 100, 5_000] {
            assert_eq!(built_for(count, "/a"), (2, 0), "{count} chdirs");
        }
        // Targets only known when they run, or that mix absolute folders and
        // folders below, are the same two places, none built.
        assert_eq!(built_for(5, ".."), (2, 0));
        BUILT.with(|built| built.set(0));
        let mixed = [Arg::Known("/a".to_string()), Arg::Known("b".to_string())];
        assert_eq!(placed(&mixed, false).len(), 2);
        assert_eq!(BUILT.with(std::cell::Cell::get), 0);
    }

    /// The reader holds code to the limits the shell holds a line to, its
    /// length to the same one, and shows the start of code the way the
    /// shell does (two copies, one in each crate, because the shell shows it
    /// with or without the reader).
    #[test]
    fn the_reader_and_the_shell_agree_on_the_limits_and_on_the_start_of_code() {
        assert_eq!(reader::MAX_DEPTH, unit::MAX_DEPTH);
        assert_eq!(reader::MAX_TREE_DEPTH, unit::MAX_TREE_DEPTH);
        const { assert!(reader::MAX_LEN <= unit::MAX_LEN) };
        for code in [
            "if (",
            "  if ( second line\nthird",
            &format!("if ( {}", "x".repeat(200)),
            &format!("if ( {}\nmore", "é".repeat(80)),
            "if (\u{3000}",
        ] {
            let acts = reader::read(Language::JavaScript, code).acts;
            let [Act::Unread(shown)] = acts.as_slice() else {
                panic!("{code:?}: {acts:?}");
            };
            assert_eq!(*shown, shorten(code), "{code:?}");
        }
    }
}
