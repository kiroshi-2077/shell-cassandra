// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Tests of the units and the split of a line.

use super::limits::{MAX_DIR_LEN, MAX_QUIET};
use super::variables::{
    is_option_loader, ruby_loader, ruby_parts, MOST_GRANTED, MOST_LOOKED_AT, MOST_RUBY_VALUES,
};
use super::{
    names_one_path, parse, read_variable_command, split, split_on, Arg, Dir, Recovery, Split,
    MAX_LEN,
};
use crate::Shell;
use std::rc::Rc;

#[test]
fn a_line_runs_on_windows_by_its_drives_and_names_a_mount_by_the_host() {
    let line = |drive, home, mounted| split_on("ls", Shell::Posix, (drive, home, mounted));
    for (drive, home, windows, mounted) in [
        (None, None, false, false),
        (Some('C'), None, true, false),
        (None, Some('D'), true, false),
        (None, None, false, true),
    ] {
        let split = line(drive, home, mounted);
        assert_eq!(split.on_windows(), windows);
        assert_eq!(split.mounted(), mounted);
    }
    // A host that names no mount.
    let alone = split("ls", Shell::Posix, (Some('C'), None));
    assert!(alone.on_windows());
    assert!(!alone.mounted());
    assert!(!split("ls", Shell::Posix, (None, None)).on_windows());
}

#[test]
fn a_command_a_variable_names_is_read_to_the_budget_and_said_once() {
    let mut split = Split::default();
    assert!(read_variable_command(&mut split, MAX_LEN));
    assert!(split.output.problems.is_empty());
    // Past the budget: no more reading, and the line says so once.
    assert!(!read_variable_command(&mut split, 1));
    assert!(!read_variable_command(&mut split, 1));
    assert!(!read_variable_command(&mut split, 0));
    assert_eq!(split.output.problems.len(), 1);
}

#[test]
fn a_value_given_again_right_after_is_noted_once() {
    let mut split = Split::default();
    for _ in 0..3 {
        split.note_argument_variable("PAGER".to_string(), Arg::Known("a".to_string()));
    }
    assert_eq!(split.program_env.argument_variables.len(), 1);
    split.note_argument_variable("PAGER".to_string(), Arg::Known("b".to_string()));
    split.note_argument_variable("PAGER".to_string(), Arg::Known("a".to_string()));
    assert_eq!(split.program_env.argument_variables.len(), 3);
    split.truncate_argument_variables(1);
    let kept: Vec<_> = split
        .program_env
        .argument_variables
        .iter()
        .map(|(name, value)| (name.clone(), value.text().to_string()))
        .collect();
    assert_eq!(kept, [("PAGER".to_string(), "a".to_string())]);
}

/// What `--output=…` is given, as `unknown_joined` reads the word `source`.
fn joined(source: &str) -> Option<String> {
    super::unknown_joined(&Arg::Unknown(source.to_string()), |name| name == "--output")
        .map(|value| value.text().to_string())
}

#[test]
fn the_value_of_an_option_is_what_follows_its_name_as_the_program_reads_it() {
    assert_eq!(joined("\"--output=$X\"").as_deref(), Some("$X"));
    // The quotes that close and open again, and the backtick PowerShell
    // escapes a letter with, are no part of the name or of the value.
    assert_eq!(joined("\"--out\"put=%X%").as_deref(), Some("%X%"));
    assert_eq!(joined("\"--out`put=$X\"").as_deref(), Some("$X"));
    assert_eq!(joined("\"--`output=$X\"").as_deref(), Some("$X"));
    assert_eq!(joined("\"--output=a`b$X\"").as_deref(), Some("a`b$X"));
    // A backtick before a letter that is another character in double
    // quotes (`` `t `` is a tab) is not the letter, and in single quotes
    // none escapes.
    assert_eq!(joined("\"--ou`tput=$X\""), None);
    assert_eq!(joined("\"--o`utput=$X\""), None);
    assert_eq!(joined("'--out`put='$X"), None);
    // A quote of the other kind inside quotes is a character.
    assert_eq!(joined("\"--out'put=$X\""), None);
}

#[test]
fn a_loader_holds_options_or_one_path() {
    for name in [
        "RUBYOPT",
        "JRUBY_OPTS",
        "RAKEOPT",
        "SPEC_OPTS",
        "RUBOCOP_OPTS",
        "TESTOPTS",
        "JAVA_TOOL_OPTIONS",
        "JAVA_OPTS",
    ] {
        let loader = ruby_loader(name, false).expect(name);
        assert!(is_option_loader(loader), "{name}");
        assert!(!names_one_path(name), "{name}");
    }
    for name in [
        "IRBRC",
        "PRYRC",
        "JAVACMD",
        "BUNDLE_USER_PLUGIN",
        "RAKE_SYSTEM",
        "RUBYLIB",
        "GEM_HOME",
        "BUNDLE_GEMFILE",
        "RBENV_HOOK_PATH",
    ] {
        let loader = ruby_loader(name, false);
        assert!(
            loader.is_none_or(|loader| !is_option_loader(loader)),
            "{name}"
        );
        assert!(names_one_path(name), "{name}");
    }
    // The names of variables are read in any case where Windows reads them.
    assert!(names_one_path("irbrc"));
    assert!(names_one_path("bundle_gemfile"));
    assert!(names_one_path("location"));
    assert!(names_one_path("BASH_ENV"));
    assert!(names_one_path("ENV"));
    assert!(!names_one_path("irbrc_not"));
    assert!(!names_one_path("PATH_NOT_READ"));
}

#[test]
fn the_parts_of_a_loader_are_counted_by_what_it_holds() {
    // Options count each word and each part of the lists in them.
    assert_eq!(ruby_parts("RUBYOPT", "-r a -r b"), 4);
    assert_eq!(ruby_parts("RUBYOPT", "-Ia:b"), 2);
    assert_eq!(ruby_parts("SPEC_OPTS", "-r a"), 2);
    assert_eq!(ruby_parts("JAVA_OPTS", "-Xmx2g -Da=b;c"), 3);
    // The paths a pattern of rspec's expands to count as well, each is
    // judged for every command: a group's alternatives add, groups multiply,
    // an empty alternative is one, and patterns (at a comma, in a group or
    // out of one, or a space) add.
    assert_eq!(ruby_parts("SPEC_OPTS", "-P spec/*.rb"), 2);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P spec/{a,b}"), 2 + 2);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P {a,{b,c}}x"), 2 + 3);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P {,}"), 2 + 2);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P {a,b}{c,d,e}"), 2 + 6);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P a{b,c},d{e,f},g"), 2 + 5);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P a,b,c"), 2 + 3);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P spec/a,spec/b"), 2 + 2);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P a{b,c} -P d{e,f,g}"), 4 + 5);
    assert_eq!(ruby_parts("TESTOPTS", "-P {a,b} {c,d}"), 3 + 4);
    assert_eq!(ruby_parts("RUBOCOP_OPTS", "-P {a,b}{c,d}"), 2 + 4);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P {a,b}{c,d"), 2 + 4);
    assert_eq!(ruby_parts("SPEC_OPTS", "-P a},{b"), 2 + 2);
    assert_eq!(
        ruby_parts("SPEC_OPTS", &format!("-P x{}", "{a,b}".repeat(6))),
        2 + 64
    );
    // Not a pattern of rspec's: the braces of Ruby's options count nothing.
    assert_eq!(ruby_parts("RUBYOPT", "-I{a,b}"), 1);
    assert_eq!(ruby_parts("JAVA_OPTS", "-D{a,b}"), 1);
    // A path or a list of folders counts each folder.
    assert_eq!(ruby_parts("IRBRC", "x y"), 1);
    assert_eq!(ruby_parts("RUBYLIB", "a:b:c"), 3);
    assert_eq!(ruby_parts("PRYRC", "a;b"), 2);
    // What a program does not read counts nothing.
    assert_eq!(ruby_parts("PAGER", "a b c"), 0);
}

#[test]
fn the_values_of_a_loop_are_looked_through_up_to_the_most() {
    let noted = |names: &[(&str, usize)]| {
        let mut split = Split::default();
        for (name, count) in names {
            for at in 0..*count {
                let value = Arg::Known(format!("/opt/{at}"));
                split.note_argument_variable((*name).to_string(), value);
            }
        }
        split
    };
    let unknown = |found: &[(String, Arg)]| {
        found
            .last()
            .is_some_and(|(_, value)| value.known().is_none())
    };
    // Only the variables Ruby loads code through are given, from the one
    // the body began after.
    let mut split = Split::default();
    for name in ["RUBYOPT", "PAGER", "IRBRC", "PRYRC"] {
        split.note_argument_variable(name.to_string(), Arg::Known("x".to_string()));
    }
    assert_eq!(split.ruby_values_since(0).len(), 3);
    assert_eq!(split.ruby_values_since(2).len(), 2);
    assert_eq!(split.ruby_values_since(4).len(), 0);
    // As many as are read are all known; past them, one says the rest is
    // only known when it runs.
    let found = noted(&[("IRBRC", MOST_RUBY_VALUES)]).ruby_values_since(0);
    assert_eq!(found.len(), MOST_RUBY_VALUES);
    assert!(!unknown(&found));
    let found = noted(&[("IRBRC", MOST_RUBY_VALUES), ("irbrc", 2)]).ruby_values_since(0);
    assert_eq!(found.len(), MOST_RUBY_VALUES + 1);
    assert!(unknown(&found));
    // The same where a body gave more values than are looked at.
    let found = noted(&[("IRBRC", 1), ("PAGER", MOST_LOOKED_AT - 1)]).ruby_values_since(0);
    assert_eq!(found.len(), 1);
    assert!(!unknown(&found));
    let found = noted(&[("IRBRC", 1), ("PAGER", MOST_LOOKED_AT)]).ruby_values_since(0);
    assert_eq!(found.len(), 1);
    assert!(unknown(&found));
}

#[test]
fn the_values_of_the_grants_reach_the_units_they_cover_and_no_others() {
    let units = |count: usize| {
        let line = vec!["ls"; count].join("; ");
        split_on(&line, Shell::Posix, (None, None, false))
    };
    let held = |split: &Split, at: usize| -> Vec<String> {
        split.output.units[at]
            .argument_variables
            .ruby_values()
            .into_iter()
            .map(|(name, value)| format!("{name}={}", value.text()))
            .collect()
    };
    let value = |name: &str, text: &str| (name.to_string(), Arg::Known(text.to_string()));
    // A grant reaches the units of its range, not the ones after it, and
    // where two overlap a value both hold is held once.
    let mut split = units(6);
    split.give_granted(&[
        (1..3, vec![value("IRBRC", "/opt/a")]),
        (
            2..4,
            vec![value("IRBRC", "/opt/a"), value("PRYRC", "/opt/b")],
        ),
    ]);
    let all = ["IRBRC=/opt/a".to_string(), "PRYRC=/opt/b".to_string()];
    assert!(held(&split, 0).is_empty());
    assert_eq!(held(&split, 1), all[..1]);
    assert_eq!(held(&split, 2), all);
    assert_eq!(held(&split, 3), all);
    assert!(held(&split, 4).is_empty());
    assert!(held(&split, 5).is_empty());
    // A grant that ends where the line does reaches the last unit; one
    // that starts and ends in the same place reaches none.
    let mut split = units(3);
    split.give_granted(&[
        (2..9, vec![value("IRBRC", "/opt/a")]),
        (1..1, vec![value("PRYRC", "/opt/b")]),
    ]);
    assert!(held(&split, 0).is_empty());
    assert!(held(&split, 1).is_empty());
    assert_eq!(held(&split, 2), all[..1]);
    // Only so many distinct values are kept; past them a unit is given
    // the one only known when it runs.
    let mut split = units(MOST_GRANTED + 8);
    let grants: Vec<_> = (0..MOST_GRANTED + 8)
        .map(|at| (at..at + 1, vec![value("IRBRC", &format!("/opt/{at}"))]))
        .collect();
    split.give_granted(&grants);
    assert_eq!(held(&split, 0), ["IRBRC=/opt/0".to_string()]);
    assert_eq!(
        held(&split, MOST_GRANTED - 2),
        [format!("IRBRC=/opt/{}", MOST_GRANTED - 2)]
    );
    for (at, unit) in split
        .output
        .units
        .iter()
        .enumerate()
        .take(MOST_GRANTED + 8)
        .skip(MOST_GRANTED - 1)
    {
        let found = unit.argument_variables.ruby_values();
        assert_eq!(found.len(), 1, "{at}");
        assert!(found[0].1.known().is_none(), "{at}");
    }
    // As many values as a unit looks through are all it is given.
    let mut split = units(1);
    let most: Vec<_> = (0..MOST_RUBY_VALUES)
        .map(|at| value("IRBRC", &format!("/opt/{at}")))
        .collect();
    split.give_granted(&[(0..1, most)]);
    let found = split.output.units[0].argument_variables.ruby_values();
    assert_eq!(found.len(), MOST_RUBY_VALUES);
    assert!(found.iter().all(|(_, value)| value.known().is_some()));
    // More values at once than a unit looks through end in that one too.
    let mut split = units(2);
    let many: Vec<_> = (0..MOST_RUBY_VALUES + 3)
        .map(|at| value("IRBRC", &format!("/opt/{at}")))
        .collect();
    split.give_granted(&[(0..1, many)]);
    let found = split.output.units[0].argument_variables.ruby_values();
    assert_eq!(found.len(), MOST_RUBY_VALUES + 1);
    assert!(found
        .last()
        .is_some_and(|(_, value)| value.known().is_none()));
    assert!(held(&split, 1).is_empty());
}

#[test]
fn a_long_list_of_values_drops_without_recursing() {
    let mut split = Split::default();
    for at in 0..200_000 {
        split.note_argument_variable("PAGER".to_string(), Arg::Known(at.to_string()));
    }
    assert_eq!(split.program_env.argument_variables.len(), 200_000);
    drop(split);
}

/// The allocations of the folders past [`MAX_DIR_LEN`] that `split` keeps:
/// where each unit, write and read runs, and the other
/// folders it may run from.
fn long_folder_allocations(split: &Split) -> usize {
    let mut folders: Vec<&Dir> = Vec::new();
    for unit in &split.output.units {
        folders.push(&unit.dir);
        folders.extend(&unit.elsewhere);
        folders.extend(&unit.stayed);
        folders.extend(unit.rerun.iter());
    }
    folders.extend(split.output.writes.iter().map(|write| &write.dir));
    folders.extend(split.output.reads.iter().map(|read| &read.dir));
    let mut at: Vec<*const Arg> = folders
        .into_iter()
        .flatten()
        .filter(|folder| folder.text().len() > MAX_DIR_LEN)
        .map(Rc::as_ptr)
        .collect();
    at.sort_unstable();
    at.dedup();
    at.len()
}

#[test]
fn a_folder_a_cd_kept_is_shared_by_every_command_after_it() {
    // A folder past what the guard follows keeps its whole text, and a
    // copy of it in each unit was memory that grew with the square of
    // the line (#369). Every shape holds the folder once for the line,
    // however many commands come after the `cd`: the count of
    // allocations does not grow with them.
    let folder = format!("/{}", "a".repeat(2 * MAX_DIR_LEN));
    let assigned = format!("d={folder}; cd \"$d\"; ");
    let moved = format!("cd {folder}; ");
    let tried = format!("cd {folder} || true; ");
    let joined = format!("cd \"$HOME{folder}\"; ");
    let looped = format!("cd {folder}; for i in 1 2; do ");
    for (head, each, tail) in [
        (&moved, "ls; ", ""),
        (&assigned, "ls; ", ""),
        (&joined, "ls; ", ""),
        (&moved, "touch x; cat y; ", ""),
        (&moved, "./run.sh; ", ""),
        // The `cd` that may not have run leaves the line in the folder
        // and where it began.
        (&tried, "ls; ", ""),
        (&looped, "ls; ", "done"),
    ] {
        for count in [8, 64] {
            let line = format!("{head}{}{tail}", each.repeat(count));
            let split = split(&line, Shell::Posix, (None, None));
            assert!(
                split.output.units.len() > count,
                "{head:.20}: {} units",
                split.output.units.len()
            );
            let held = long_folder_allocations(&split);
            assert_eq!(
                held, 1,
                "{head:.20} then {count} of {each:?}: {held} copies of the folder"
            );
        }
    }
}

fn parsed(text: &str, language: &tree_sitter::Language) -> Split {
    let mut split = Split::default();
    let _ = parse(&mut split, text, language, Recovery::Counted);
    split
}

#[test]
fn a_text_read_whole_without_an_error_is_read_without_the_log() {
    let posix = tree_sitter_bash::LANGUAGE.into();
    let powershell = tree_sitter_powershell::LANGUAGE.into();
    for (text, language) in [
        ("git status && ls -la src | grep foo > out.txt", &posix),
        (&"echo a b c | sort; ".repeat(40), &posix),
        (
            "Get-ChildItem -Recurse src | Where-Object { $_.Length -gt 1kb }",
            &powershell,
        ),
    ] {
        let split = parsed(text, language);
        assert_eq!(
            (split.work.scanned_chars, split.work.recoveries),
            (0, 0),
            "{text}"
        );
        assert!(split.work.quiet_reports <= MAX_QUIET, "{text}");
        assert!(split.output.problems.is_empty(), "{text}");
    }
}

#[test]
fn a_text_with_an_error_or_past_the_quiet_steps_is_read_again_with_the_log() {
    let posix = tree_sitter_bash::LANGUAGE.into();
    let powershell = tree_sitter_powershell::LANGUAGE.into();
    // An error: every recovery is counted, as the log of the whole
    // parse says.
    let split = parsed(&"1 2 ".repeat(10), &powershell);
    assert!(split.work.recoveries > 0);
    assert!(split.work.scanned_chars > 0);
    // Longer than the quiet steps allow: read again with the log.
    let split = parsed(&"echo a b c | sort; ".repeat(2_000), &posix);
    assert_eq!(split.work.quiet_reports, MAX_QUIET + 1);
    assert!(split.work.scanned_chars > 0);
    assert!(split.output.problems.is_empty());
    // Once the line's quiet steps are spent, a text is read with the log
    // from its start.
    let mut split = Split::default();
    let long = "echo a b c | sort; ".repeat(2_000);
    let _ = parse(&mut split, &long, &posix, Recovery::Counted);
    let scanned = split.work.scanned_chars;
    let _ = parse(&mut split, "ls", &posix, Recovery::Counted);
    assert!(split.work.scanned_chars > scanned);
}
