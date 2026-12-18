//! Tests of which names of `.git` a pattern can match or reach.

use super::*;

#[test]
fn dos_wildcards_are_read_by_the_file_system_only() {
    let windows = Flavour::Windows;
    for pattern in [
        "HEA<", "<", "a<", "o<", "HEA>", "HEAD>>", "HEAD\"", "stash\"", "sta>>",
    ] {
        assert!(can_match_git_entry(pattern, windows), "{pattern}");
        assert!(!can_match_git_entry_powershell(pattern), "{pattern}");
    }
    for pattern in [".gi<", "<", ".git>", ".gi>>", ".git\"", ".g>it", "<.git"] {
        assert!(can_match_git_folder(pattern), "{pattern}");
    }
    for pattern in ["x<", ".gx>", "node_modules\"", "*.t>", ">"] {
        assert!(!can_match_git_folder(pattern), "{pattern}");
    }
    for pattern in ["*.t>", "x<.tmp", "node_modules\"", "b>>n"] {
        assert!(!can_match_git_entry(pattern, windows), "{pattern}");
    }
    assert!(can_match_git_entry("stash", windows));
    assert!(can_match_git_entry("*stash*", Flavour::Posix));
    assert!(can_match_git_entry_powershell("stash"));
}

#[test]
fn a_filter_finds_the_git_folder_by_its_short_name() {
    for pattern in ["g*", "*~1", "GIT~?", "?????", "GIT~1", "git~1", "*"] {
        assert!(can_match_git_short_name(pattern), "{pattern}");
    }
    // cmd's dot before the wildcards at the end of a pattern may match nothing.
    for pattern in [
        "GIT~1.*", "GIT~1.?", "GIT~1.>", "GIT~1.>>", "GIT~1.<", "G*.*",
    ] {
        assert!(can_match_git_short_name(pattern), "{pattern}");
    }
    for pattern in [
        "x*", "GIT~2", ".git", "GIT", "*~2", "GIT~11", "", "GIT~1.x", "GIT~2.>",
    ] {
        assert!(!can_match_git_short_name(pattern), "{pattern}");
    }
}

#[test]
fn a_name_search_can_find_the_files_of_git() {
    let windows = Flavour::Windows;
    for pattern in [
        "HEAD",
        "head",
        "config",
        "index",
        "*",
        "*.*",
        "*.",
        "H*",
        "?????",
        "pack-*",
        "*.pack",
        "*.idx",
        "com*",
        "HEAD.",
        "ma?n",
        "[a-z]ndex",
        "main.*",
        "HEAD.*",
        "HEAD.*.*",
        "*.?.?",
        "*.*.*.*",
        "HEAD?",
        "main.?",
        "????????",
        "ma?n?.*",
        "*.pac",
        "COMMIT~1",
        "PACK-0~1.IDX",
        "pack",
        "Heads",
        "tags",
        "remotes",
        "ORIGIN",
        "pac?",
        "??",
        "???",
        "pack?",
        "1*",
        "*7*",
        "[a-f]?",
        "?a",
        "*ff",
        "0*",
        "pack-1*",
        "pack-*.idx",
        "*.pack",
        "pack-?*.pack",
        "??????~1",
        "AB*~1",
        "PACK-A~1.PAC",
        "*~1.IDX",
    ] {
        assert!(can_match_git_entry(pattern, windows), "{pattern}");
    }
    for pattern in [
        "",
        ".",
        "..",
        "*.obj",
        "*.tmp",
        "*.log",
        "*.exe",
        "Thumbs.db",
        "a.txt",
        "x*y",
        "*.sample",
        "main.obj",
        "*.orig",
        "foo.*",
        "foo?.*",
        "HEAD?.x",
        "mainx.*",
        "bin",
        "obj",
        "Debug",
        "node_modules",
        "target",
        "?x",
        "[g-z]?",
        "x*",
        "*.d",
        "*.o",
        "pack-x*",
        "*.packx",
    ] {
        assert!(!can_match_git_entry(pattern, windows), "{pattern}");
    }
    assert!(can_match_git_entry("HEAD", Flavour::Posix));
    assert!(!can_match_git_entry("head", Flavour::Posix));
    assert!(!can_match_git_entry("HEAD.", Flavour::Posix));
    assert!(!can_match_git_entry("main.*", Flavour::Posix));
    assert!(!can_match_git_entry("*.pac", Flavour::Posix));
    // An object's name is lower case on a case-sensitive file system.
    assert!(can_match_git_entry("1*", Flavour::Posix));
    assert!(can_match_git_entry("??", Flavour::Posix));
    assert!(!can_match_git_entry("A?", Flavour::Posix));
    assert!(!can_match_git_entry("??????~1", Flavour::Posix));
}

#[test]
fn a_name_search_without_case_finds_the_files_of_git() {
    for pattern in ["head", "HEAD", "Config", "*.PACK", "PACK-*", "??", "AB"] {
        assert!(can_match_git_entry_ignoring_case(pattern), "{pattern}");
    }
    for pattern in ["", "*.o", "*.LOG", "node_modules", "x*", "HEAD.", "[!h]ead"] {
        assert!(!can_match_git_entry_ignoring_case(pattern), "{pattern}");
    }
    assert!(matches_ignoring_case(".GIT", ".git", Flavour::Posix, true));
    assert!(!matches(".GIT", ".git", Flavour::Posix, true));
    // A bash equivalence class (`[=h=]`) is an element of the bracket, read
    // in a pattern folded to lower case as it is in the pattern.
    assert!(can_match_git_entry_ignoring_case("[[=h=]]ead"));
    assert!(matches_ignoring_case(
        "[[=h=]]EAD",
        "HEAD",
        Flavour::Posix,
        false
    ));
}

#[test]
fn a_path_search_finds_the_files_of_git_below_it() {
    for pattern in [
        "*",
        "*/HEAD",
        "./.git/*",
        "*/refs/*",
        "*/objects/??",
        "*.pack",
        "./.git/HEAD",
        "./.git/refs/heads/main",
        "./*/config",
        "*D",
        "./.g[i]t/*",
        "./.git/x",
        "./.git/head",
        "./.git/refs/heads/my-branch",
        "*/.git/refs/heads/feature/x",
        "./.git/modules/sub/HEAD",
        "./.git/worktrees/w/HEAD",
        "*.git/x",
        "./.git?x",
    ] {
        assert!(
            path_can_reach_git_entry(pattern, "./.git", false),
            "{pattern}"
        );
    }
    for pattern in [
        "",
        "*.o",
        "*/__pycache__/*",
        "*/node_modules/*",
        "./src/*",
        "./.git",
        "*/.git",
        "./.gi/*",
        "*/HEAD/x",
        "*.log",
        "./.git/",
        "*/.git/",
        "./.g[i]t/x",
    ] {
        assert!(
            !path_can_reach_git_entry(pattern, "./.git", false),
            "{pattern}"
        );
    }
    assert!(path_can_reach_git_entry("*/OBJECTS/*", "./.git", true));
    assert!(path_can_reach_git_entry("./.GIT/head", "./.git", true));
    assert!(!path_can_reach_git_entry("*/OBJECTS/*", "./.git", false));
    assert!(path_can_reach_git_entry("/w/.git/*", "/w/.git", false));
    assert!(!path_can_reach_git_entry("./.git/*", "src/.git", false));
    assert!(!path_can_reach_git_entry("*/x", "./.git", false));
    assert!(!path_can_reach_git_entry("*/src/*", "./.git", false));
    assert!(!path_can_reach_git_entry("./.git/x", "src/.git", false));
    assert!(path_can_reach_git_entry("./.GIT/x", "./.git", true));
    assert!(!path_can_reach_git_entry("./.GIT/x", "./.git", false));
    assert!(path_can_reach_git_entry(".git/x", ".git", false));
}

#[test]
fn the_work_of_a_path_search_grows_with_its_pattern() {
    let short = path_reach_work("*/HEAD", "./.git");
    let long = path_reach_work(&"*/HEAD".repeat(10), "./.git");
    assert!(short > 0);
    assert!(long > 8 * short);
    assert!(path_reach_work("[a]", "./.git") > path_reach_work("a", "./.git"));
}

/// The bound a guard that asks `path_can_reach_git_entry` of many folders
/// holds the work to is written here: for each reading of the pattern,
/// each token (and one more) costs the table (128), the folder's text, two
/// times `.git` and a step, and six levels of the names and shapes of
/// `.git` (400 steps each).

#[test]
fn the_work_of_a_path_search_is_the_one_written_here() {
    assert_eq!(path_reach_work("a", "./.git"), 2 * (128 + 6 + 10 + 6 * 400));
    assert_eq!(path_reach_work("", ".git"), 128 + 4 + 10 + 6 * 400);
    assert_eq!(
        path_reach_work("ab", "/w/.git"),
        3 * (128 + 7 + 10 + 6 * 400)
    );
    // A bracket is read as bash and as zsh read it.
    assert_eq!(
        path_reach_work("[a]", "./.git"),
        2 * 4 * (128 + 6 + 10 + 6 * 400)
    );
}

#[test]
fn a_path_pattern_reaches_the_names_of_objects_and_packs_in_git() {
    // The names of the packs are their shape: `pack-`, forty hex digits
    // and an extension, each position its own.
    let hex = "0123456789abcdef0123456789abcdef01234567";
    for pattern in [
        "./.g*/pack/pack-*.idx".to_string(),
        "./.g*/pack/pack-*.pack".to_string(),
        format!("./.g*/pack/pack-{hex}.idx"),
        format!("./.g*/pack/pack-{hex}.pack"),
        "./.g*/pack/pack-????????????????????????????????????????.idx".to_string(),
        "./.g*/pack/p*".to_string(),
    ] {
        assert!(
            path_can_reach_git_entry(&pattern, "./.git", false),
            "{pattern}"
        );
    }
    for pattern in [
        "./.g*/pack/xack-*.idx".to_string(),
        "./.g*/pack/pack_*.idx".to_string(),
        "./.g*/pack/pack-*.ido".to_string(),
        format!("./.g*/pack/pack-{hex}0.idx"),
        format!("./.g*/pack/pack-{hex}.idx0"),
        "./.g*/pack/pack-g*.idx".to_string(),
    ] {
        assert!(
            !path_can_reach_git_entry(&pattern, "./.git", false),
            "{pattern}"
        );
    }
}

#[test]
fn a_path_may_hold_any_character_before_git() {
    // A character past the table of those it is asked of at once
    // (`\u{80}` is the first) is asked of the pattern itself.
    for git in ["\u{80}/.git", "\u{7f}/.git", "\u{e9}/.git", "/w\u{e9}/.git"] {
        let pattern = format!("{git}/x");
        assert!(path_can_reach_git_entry(&pattern, git, false), "{git:?}");
        assert!(!path_can_reach_git_entry("a/.git/x", git, false), "{git:?}");
    }
}

#[test]
fn globstar_matches_no_folder_at_all_on_posix_only() {
    // `**/*git` reaches `.git` where `*git` does, where `**` is a
    // globstar: bash and zsh, not Windows.
    let parts = ["**", "*git"];
    assert!(reaches_git(&parts[1..], Flavour::Posix, true));
    assert!(reaches_git(&parts, Flavour::Posix, true));
    assert!(reaches_git(&["***", "*git"], Flavour::Posix, true));
    assert!(!reaches_git(&parts, Flavour::Windows, true));
    // Not with a part before it that is no globstar, nor with nothing after.
    assert!(!reaches_git(&["x*", "*git"], Flavour::Posix, true));
    assert!(!reaches_git(&["**", "x"], Flavour::Posix, true));
}

#[test]
fn a_long_path_pattern_is_read_in_linear_time() {
    let pattern = "*a".repeat(5000);
    assert!(!path_can_reach_git_entry(&pattern, "./.git", false));
    let pattern = "?".repeat(10_000);
    assert!(!path_can_reach_git_entry(&pattern, "./.git", true));
    let pattern = "[".repeat(10_000);
    assert!(!path_can_reach_git_entry(&pattern, "./.git", false));
}

#[test]
fn a_pattern_takes_the_shape_of_its_last_part() {
    let posix = Flavour::Posix;
    assert_eq!(shape("*", posix), Shape::All);
    assert_eq!(shape("src/*/*", posix), Shape::All);
    assert_eq!(shape("?*", posix), Shape::All);
    assert_eq!(shape("[!.]*", posix), Shape::All);
    assert_eq!(shape("*.log", posix), Shape::Entries);
    assert_eq!(shape("src/*/*.o", posix), Shape::Entries);
    assert_eq!(shape(".g*", posix), Shape::Hidden);
    assert_eq!(shape("*/.git", posix), Shape::Hidden);
    assert_eq!(shape("a/*/../b", posix), Shape::Entries);
}

#[test]
fn windows_patterns_split_at_both_separators() {
    assert_eq!(shape(r"src\*\.git", Flavour::Windows), Shape::Hidden);
    assert_eq!(shape(r"src\*\.git", Flavour::Posix), Shape::Entries);
    assert_eq!(shape(r"build\*", Flavour::Windows), Shape::All);
}

#[test]
fn a_windows_wildcard_matches_a_leading_dot() {
    let windows = Flavour::Windows;
    for pattern in [
        "*git", "?git", "*", ".*", "*.git", "*.*", ".g*", "????", "[.]git", "[!.]git", "[^.]git",
        "*[a-z]t",
    ] {
        assert!(matches(pattern, ".git", windows, true), "{pattern}");
    }
    for pattern in [
        "*.tmp", "?git2", "*x", "git", "???", "[a-z]git", "[!x]git", "*gi", "t*",
    ] {
        assert!(!matches(pattern, ".git", windows, true), "{pattern}");
    }
}

#[test]
fn a_windows_class_has_no_negation_and_a_backtick_escapes() {
    let windows = Flavour::Windows;
    // `!` and `^` are members of the class, as in PowerShell.
    assert!(matches("[!.]git", ".git", windows, true));
    assert!(matches("[^.]git", ".git", windows, true));
    assert!(matches("[!x]git", "!git", windows, true));
    assert!(!matches("[!x]git", "ygit", windows, true));
    assert!(matches("[a-]", "-", windows, true));
    // A backtick makes the next character itself.
    assert!(matches("`.gi?", ".git", windows, true));
    assert!(matches("`*git", "*git", windows, true));
    assert!(!matches("`*git", ".git", windows, true));
    assert!(matches("[`]]x", "]x", windows, true));
    assert!(matches("a`", "a`", windows, true));
    // POSIX keeps both as they are.
    assert!(matches("`a", "`a", Flavour::Posix, false));
    assert!(!matches("[!.]git", ".git", Flavour::Posix, true));
    assert!(matches("[!.]git", "xgit", Flavour::Posix, true));
}

#[test]
fn a_windows_wildcard_compares_without_case() {
    let windows = Flavour::Windows;
    assert!(matches("*GIT", ".git", windows, true));
    assert!(matches(".G?T", ".git", windows, true));
    assert!(matches("[A-Z]git", "xgit", windows, true));
    assert!(matches("[a-z]GIT", "Xgit", windows, true));
    assert!(!matches("[A-Z]git", "!git", windows, true));
    assert!(!matches("*GIT", ".git", Flavour::Posix, true));
}

#[test]
fn a_windows_name_compares_by_unicode_case() {
    let windows = Flavour::Windows;
    // A dotless `ı` and a dotted `İ` count as an `i`, to be safe.
    assert!(matches("*g\u{131}t", ".git", windows, true));
    assert!(matches("*G\u{130}T", ".git", windows, true));
    assert!(matches(".G\u{130}T", ".git", windows, true));
    assert!(matches("*\u{212a}", "k", windows, true));
    assert!(!matches("*g\u{131}t", ".git", Flavour::Posix, true));
    assert!(!matches("*g\u{e9}t", ".git", windows, true));
    // A class member folds too.
    assert!(matches("*g[\u{131}]t", ".git", windows, true));
    assert!(matches("*g[x\u{130}]t", ".git", windows, true));
    assert!(!matches("*g[x\u{e9}]t", ".git", windows, true));
    assert!(!matches("*g[\u{131}]t", ".git", Flavour::Posix, true));
}

#[test]
fn a_posix_wildcard_skips_a_leading_dot_unless_the_pattern_has_one() {
    let posix = Flavour::Posix;
    for pattern in ["*git", "?git", "*", "*.*", "????", "[.]git", "[!x]git"] {
        assert!(!matches(pattern, ".git", posix, false), "{pattern}");
    }
    for pattern in [".git", ".g*", ".*", ".???", ".[a-z]it"] {
        assert!(matches(pattern, ".git", posix, false), "{pattern}");
    }
    assert!(matches("*git", "xgit", posix, false));
    assert!(matches("*", "x.git", posix, false));
}

#[test]
fn the_hidden_flag_is_the_only_difference_for_dot_names() {
    // What `dotglob` will switch on for a POSIX shell.
    assert!(matches("*git", ".git", Flavour::Posix, true));
    assert!(!matches("*git", ".git", Flavour::Posix, false));
    assert!(!matches("*GIT", ".git", Flavour::Posix, true));
}

#[test]
fn classes_ranges_and_negation() {
    let posix = Flavour::Posix;
    assert!(matches("[abc]x", "bx", posix, false));
    assert!(!matches("[abc]x", "dx", posix, false));
    assert!(matches("[a-c]x", "bx", posix, false));
    assert!(matches("[!a-c]x", "dx", posix, false));
    assert!(matches("[^a-c]x", "dx", posix, false));
    assert!(!matches("[!a-c]x", "bx", posix, false));
    // A `]` first in a class is a member; a trailing `-` is a dash.
    assert!(matches("[]a]x", "]x", posix, false));
    assert!(matches("[a-]x", "-x", posix, false));
    // A `[` with no `]` after it is a plain character.
    assert!(matches("[a", "[a", posix, false));
    assert!(matches("a[", "a[", posix, false));
    assert!(!matches("[a", "a", posix, false));
    assert!(matches("[!", "[!", posix, false));
}

/// Each class holds what it names and not what another does: a letter
/// of the one case, a digit, a space, a control character, and, outside
/// ASCII, what Unicode says.

#[test]
fn each_posix_class_holds_what_it_names() {
    let posix = Flavour::Posix;
    let holds =
        |class: &str, c: char| matches(&format!("[[:{class}:]]"), &c.to_string(), posix, true);
    let table: [(&str, &str, &str); 12] = [
        ("alpha", "aZ\u{e9}", "1_ \u{a1}"),
        ("digit", "07", "a \u{661}"),
        ("alnum", "a7\u{e9}", "_ \u{a1}"),
        ("upper", "A\u{c9}", "a1_\u{e9}"),
        ("lower", "a\u{e9}", "A1_\u{c9}"),
        ("punct", "_.~\u{a1}\u{2014}", "a1 \t\u{e9}\u{a0}\u{85}"),
        ("space", " \t\n\u{a0}", "a1_"),
        ("blank", " \t", "a\n\u{a0}"),
        ("cntrl", "\u{0}\u{7f}\n\u{85}", "a ~"),
        ("print", "a ~\u{e9}", "\u{0}\u{7f}\n"),
        ("graph", "a~\u{e9}_", " \t\u{0}\u{a0}"),
        ("xdigit", "09afAF", "g_ \u{661}"),
    ];
    for (class, inside, outside) in table {
        for c in inside.chars() {
            assert!(holds(class, c), "{class} holds {c:?}");
        }
        for c in outside.chars() {
            assert!(!holds(class, c), "{class} holds not {c:?}");
        }
    }
}

#[test]
fn a_dash_beside_a_class_or_a_range_is_a_dash() {
    let posix = Flavour::Posix;
    // A dash at the end of a bracket, after a class or after a range, is
    // itself; a range ends on the character after the dash, and the
    // dash after it starts nothing.
    assert!(matches("[[:digit:]-]x", "-x", posix, false));
    assert!(matches("[[:digit:]-]x", "5x", posix, false));
    assert!(!matches("[[:digit:]-]x", "ax", posix, false));
    assert!(matches("[a-c-x]", "b", posix, false));
    assert!(matches("[a-c-x]", "-", posix, false));
    assert!(matches("[a-c-x]", "x", posix, false));
    assert!(!matches("[a-c-x]", "m", posix, false));
    assert!(!matches("[a-c-x]", "d", posix, false));
}

#[test]
fn a_cmd_quote_is_a_dot_or_nothing() {
    let windows = Flavour::Windows;
    // `"` matches the dot in `pack-0.pack` or none: nothing else.
    assert!(can_match_git_entry("pack-0\"pack", windows));
    assert!(can_match_git_entry("pack-0\"\"pack", windows));
    assert!(!can_match_git_entry("pack-0x\"pack", windows));
    assert!(!can_match_git_entry("pack-0\"\"\"x", windows));
}

#[test]
fn posix_classes_inside_a_bracket() {
    let posix = Flavour::Posix;
    assert!(matches("[[:alpha:]]x", "bx", posix, false));
    assert!(!matches("[[:alpha:]]x", "1x", posix, false));
    assert!(matches("[[:digit:]]x", "1x", posix, false));
    assert!(matches("[[:punct:]]git", ".git", posix, true));
    assert!(!matches("[[:punct:]]git", ".git", posix, false));
    assert!(matches("[.[:alpha:]]git", ".git", posix, true));
    assert!(matches("*[[:alpha:]]it", ".git", posix, true));
    assert!(matches("?[[:alpha:]]it", ".git", posix, true));
    assert!(matches("[[:punct:][:alpha:]]x", "_x", posix, false));
    assert!(matches("[[:blank:]]x", "\tx", posix, false));
    assert!(matches("[[:xdigit:]]x", "fx", posix, false));
    assert!(!matches("[[:xdigit:]]x", "gx", posix, false));
}

#[test]
fn posix_classes_beside_a_range_or_a_literal_or_negated_and_ones_not_read_exactly() {
    let posix = Flavour::Posix;
    // Negated, and with a range or a literal beside the class.
    assert!(matches("[![:alpha:]]x", "1x", posix, false));
    assert!(!matches("[![:alpha:]]x", "bx", posix, false));
    assert!(matches("[^[:digit:]]x", "bx", posix, false));
    assert!(matches("[a-c[:digit:]]x", "5x", posix, false));
    assert!(!matches("[a-c[:digit:]]x", "dx", posix, false));
    // Not read exactly: any character, whether negated or not.
    assert!(matches("[[:nosuch:]]x", "?x", posix, false));
    assert!(matches("[![:nosuch:]]x", "bx", posix, false));
    assert!(matches("[[=a=]]x", "qx", posix, false));
    assert!(matches("[[.ab.]]x", "qx", posix, false));
    assert!(matches("[a-[.z.]]x", "qx", posix, false));
    assert!(matches("[[:alpha:]-z]x", "1x", posix, false));
    // Without the closing `:]` the `[` is a member of the class.
    assert!(matches("[[:alpha]x", ":x", posix, false));
    assert!(matches("[[:alpha]x", "ax", posix, false));
    assert!(!matches("[[:alpha]x", "bx", posix, false));
    // PowerShell reads no such class: the brackets close at the first `]`.
    assert!(!matches("[[:alpha:]]x", "bx", Flavour::Windows, true));
}

#[test]
fn a_bracket_with_a_collating_element_is_read_as_bash_and_as_zsh_do() {
    let posix = Flavour::Posix;
    // zsh has no `[.x.]` or `[=x=]`: `[` and `.` are members and the first
    // `]` closes the bracket. Bash has no `]` left to close the first `[`,
    // so it is a plain `[`. A pattern matches when either reading does.
    for pattern in [
        "[[.x.]*git",
        "[[.x.]git",
        "[a[.x.]git",
        "[[=.=]*git",
        "[[=.=]git",
    ] {
        assert!(matches(pattern, ".git", posix, true), "{pattern}");
        assert!(!matches(pattern, ".git", posix, false), "{pattern}");
    }
    // Neither reading has a member that takes the dot.
    assert!(!matches("[[=x=]git", ".git", posix, true));
    assert!(!matches("[a[.x.]git", "git", posix, true));
    // Bash's reading still holds: the `[` is plain and `[.x]` a class.
    assert!(matches("[[.x.]*git", "[.git", posix, true));
    assert!(matches("[[.x.]*git", "[xgit", posix, true));
    // With a `]` after the element, bash reads an element and a class.
    assert!(matches("[[.x.]]git", "xgit", posix, true));
    assert!(matches("[[=x=]]git", "qgit", posix, true));
    // PowerShell reads it as zsh does, with its one reading.
    assert!(matches("[[.x.]*git", ".git", Flavour::Windows, true));
    assert!(!matches("[[.x.]]git", "xgit", Flavour::Windows, true));
}

#[test]
fn a_shape_is_matched_by_either_reading_of_a_posix_bracket() {
    // zsh reads `[[.a.]` as a class of `[`, `.` and `a`, so `[[.a.]?` can
    // be a loose object's two hex digits (`a0`); bash reads a plain `[`.
    assert!(can_match_git_entry("[[.a.]?", Flavour::Posix));
    // Neither reading takes a name of two hex digits.
    assert!(!can_match_git_entry("[[.x.]?", Flavour::Posix));
}

#[test]
fn a_long_run_of_posix_class_openers_is_read() {
    let pattern = "[:".repeat(40_000);
    let closed = format!("[{pattern}]");
    for flavour in [Flavour::Posix, Flavour::Windows] {
        assert!(!matches(&closed, ".git", flavour, true));
    }
    let equals = format!("[{}]", "[=".repeat(40_000));
    assert!(!matches(&equals, ".git", Flavour::Posix, true));
    let dots = format!("[{}]", "[.".repeat(40_000));
    assert!(!matches(&dots, ".git", Flavour::Posix, true));
    // A bracket whose only `]`s close elements never closes itself, and
    // each `[` after it must not scan to the end again.
    for element in ["[[:a:]", "[[.x.]", "[[=x=]", "[[:alpha:]", "[[::]"] {
        let run = element.repeat(10_000);
        for pattern in [run.clone(), format!("{run}]"), format!("x{run}y")] {
            assert!(!matches(&pattern, ".git", Flavour::Posix, true));
        }
    }
    // The `]` that closes is still found after a run that did not.
    assert!(matches("[[:a:][[:a:]]x", "[x", Flavour::Posix, true));
    assert!(matches("[[:a:][[:a:][[:a:]]x", "[x", Flavour::Posix, true));
    assert!(matches("[[:a:][[:a:]]]x", "?]x", Flavour::Posix, true));
}

/// What each `[` of `pattern` that can be closed reads, the way [`tokens`]
/// asks `class`; `shared` keeps the marks of failed scans from one `[` to
/// the next, as `tokens` does, and otherwise each scan starts clean.

#[test]
fn star_dot_star_is_a_catch_all_on_windows_only() {
    let windows = Flavour::Windows;
    assert_eq!(shape("*.*", windows), Shape::All);
    assert_eq!(shape(r"build\*.*", windows), Shape::All);
    assert_eq!(shape("*.*", Flavour::Posix), Shape::Entries);
    assert_eq!(shape("*.tmp", windows), Shape::Entries);
    assert_eq!(shape("*git", windows), Shape::Entries);
    assert_eq!(shape(r"build\*", windows), Shape::All);
}

#[test]
fn a_pattern_in_the_workspace_folder_reaches_git_when_a_wildcard_can_match_it() {
    let windows = Flavour::Windows;
    let reaches = |parts: &[&str]| reaches_git(parts, windows, true);
    // The first part is the last: it must match `.git` and pick names.
    for parts in [&["*git"][..], &["?git"], &["*GIT"], &["????"], &["[!.]git"]] {
        assert!(reaches(parts), "{parts:?}");
    }
    for parts in [&["*"][..], &["*.*"], &["*.tmp"], &["*gitx"], &["?git2"]] {
        assert!(!reaches(parts), "{parts:?}");
    }
    // Otherwise the next part must match an entry of `.git`.
    for parts in [
        &["*", "objects"][..],
        &["*", "OBJECTS", "x"],
        &["????", "HEAD"],
        &["*git", "refs"],
        &["*", "*"],
        &["*", "*s"],
        &["*", "pack?d-refs"],
        &["*", "modules"],
        &["*", "LFS"],
        &["*", "worktrees"],
        &["*", "shallow"],
        &["*", "ORIG_HEAD"],
        &["*", "MERGE_HEAD"],
        &["*", "rebase-*"],
        &["*", "sequencer"],
        &["*", ".."],
    ] {
        assert!(reaches(parts), "{parts:?}");
    }
    for parts in [
        &["*", "bin"][..],
        &["*", "obj"],
        &["*", "*.o"],
        &["*", "dist", "objects"],
        &["*tmp", "objects"],
        &["x*", "HEAD"],
    ] {
        assert!(!reaches(parts), "{parts:?}");
    }
    assert!(!reaches(&[]));
}

#[test]
fn a_windows_part_is_trimmed_before_it_is_matched() {
    let windows = Flavour::Windows;
    let reaches = |parts: &[&str]| reaches_git(parts, windows, true);
    // The last part loses every trailing dot and space.
    for parts in [&["*git."][..], &["*git "], &["*git. . "], &["????."]] {
        assert!(reaches(parts), "{parts:?}");
    }
    // A part before the last loses one trailing dot.
    for parts in [
        &["*git.", "objects"][..],
        &["*", "objects."],
        &["*", "objects. "],
    ] {
        assert!(reaches(parts), "{parts:?}");
    }
    // A part that only trimming makes a catch-all is not the whole folder:
    // it matches `.git` and takes it.
    for parts in [&["*."][..], &["*. "], &["?*."], &["*.*."], &["*.* "]] {
        assert!(reaches(parts), "{parts:?}");
    }
    // A name stays a name.
    for parts in [&["*gitx."][..], &["*git.", "bin"], &["*", "bin."]] {
        assert!(!reaches(parts), "{parts:?}");
    }
    // On POSIX a dot is part of the name.
    assert!(!reaches_git(&["*git."], Flavour::Posix, true));
    assert!(!reaches_git(&["*", "objects."], Flavour::Posix, true));
}

#[test]
fn the_part_after_git_is_not_read_as_a_short_name() {
    // `GIT~1` is not an entry of `.git`, so the part after the one that
    // matches `.git` never reaches it by a short name.
    assert!(!reaches_git(&["*", "GIT~1"], Flavour::Windows, true));
    assert!(!reaches_git(&["*", "G*"], Flavour::Windows, true));
    assert!(!reaches_git(&["*", "*1"], Flavour::Windows, true));
    assert!(reaches_git(&["*", "obj*"], Flavour::Windows, true));
}

#[test]
fn a_pattern_reaches_git_by_its_short_name_on_windows() {
    let reaches = |parts: &[&str]| reaches_git(parts, Flavour::Windows, true);
    for parts in [
        &["GIT~1"][..],
        &["git~*"],
        &["GIT~?"],
        &["GIT~[0-9]"],
        &["GIT~??"],
        &["G?T~1"],
        &["*~1"],
        &["*~?"],
        &["*T~1"],
        &["GI????~1"],
        &["GI3F2A~1"],
        &["GI3f2?~?"],
        &["GI[A-F]???~1"],
        &["GI*~1"],
        &["GI3F2A~*"],
        &["*GIT~1"],
        &["GIT~?.", "objects"],
        &["GIT~?", "HEAD"],
        &["*~1", "objects"],
    ] {
        assert!(reaches(parts), "{parts:?}");
    }
    for parts in [
        &["GIT~"][..],
        &["GIT~x"],
        &["GIT~1x"],
        &["GIT~?x"],
        &["GI~?"],
        &["GI??~1"],
        &["GI?????~1"],
        &["GI[g-z]???~1"],
        &["GIT?~1"],
        &["GITX~?"],
        &["PROGRA~?"],
        &["GITHUB~?"],
        &["GITIGN~?"],
        &["*~x"],
        &["*~"],
        &["~1"],
        &["~*"],
        &["GIT~1.txt"],
        &["GIT~?", "bin"],
        &["*~1", "bin"],
        // No literal `~`: an ordinary pattern, though it matches `GIT~1`.
        &["GI*"],
        &["*1"],
        &["git*"],
        &["G*"],
        &["*2"],
        &["?????"],
        &["Git*", "objects"],
        // The hashed form needs a literal `~`.
        &["*2024*"],
        &["*a*"],
        &["*e*"],
        &["*cafe*"],
    ] {
        assert!(!reaches(parts), "{parts:?}");
    }
    // A POSIX name has no short name.
    assert!(!reaches_git(&["GIT~?"], Flavour::Posix, true));
    assert!(!reaches_git(&["*~1"], Flavour::Posix, true));
}

#[test]
fn a_long_short_name_pattern_is_read_in_linear_time() {
    // The number after the `~` has any length, so a long run of `?` fits.
    let pattern = "*~1".to_string() + &"?".repeat(2000);
    assert!(reaches_git(&[&pattern], Flavour::Windows, true));
    // A name before the `~` is six characters at most.
    let pattern = "?*".repeat(2000) + "~1";
    assert!(!reaches_git(&[&pattern], Flavour::Windows, true));
    let pattern = "[".repeat(5000) + "~1";
    assert!(!reaches_git(&[&pattern], Flavour::Windows, true));
}

#[test]
fn a_posix_pattern_reaches_git_only_with_dotglob() {
    let posix = Flavour::Posix;
    assert!(!reaches_git(&["*git"], posix, false));
    assert!(!reaches_git(&["*", "objects"], posix, false));
    assert!(reaches_git(&["*git"], posix, true));
    assert!(reaches_git(&["*", "objects"], posix, true));
}

#[test]
fn a_long_run_of_open_brackets_is_read() {
    let pattern = "[".repeat(60_000);
    for flavour in [Flavour::Posix, Flavour::Windows] {
        assert!(!matches(&pattern, ".git", flavour, true));
        assert_eq!(shape(&pattern, flavour), Shape::Entries);
    }
    let closed = format!("{pattern}]");
    assert!(!matches(&closed, ".git", Flavour::Windows, true));
    let spaced = "[]".repeat(30_000);
    assert!(!matches(&spaced, ".git", Flavour::Posix, true));
}
