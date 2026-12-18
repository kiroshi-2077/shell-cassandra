//! Tests of the spelling out of brace lists and sequences.

use super::*;

fn spelled(source: &str) -> Spelled {
    spell(source, &mut Split::default())
}

/// The text of each word `source` is spelled into, or `None` when it is
/// not spelled out.
fn words(source: &str) -> Option<Vec<String>> {
    match spelled(source) {
        Spelled::Words(made) | Spelled::Alone(made) => {
            Some(made.into_iter().map(|word| word.text).collect())
        }
        Spelled::Plain | Spelled::Unknown => None,
    }
}

#[test]
fn a_list_is_the_words_it_makes() {
    assert_eq!(words("a{b,c}d"), Some(vec!["abd".into(), "acd".into()]));
    assert_eq!(words("{-c,'x y'}"), Some(vec!["-c".into(), "x y".into()]));
    assert_eq!(words("{a,b}{1..2}").map(|w| w.len()), Some(4));
    assert_eq!(
        words("x{01..03}"),
        Some(vec!["x01".into(), "x02".into(), "x03".into()])
    );
    assert_eq!(
        words("{c..a}"),
        Some(vec!["c".into(), "b".into(), "a".into()])
    );
}

#[test]
fn what_is_quoted_escaped_or_no_list_is_plain() {
    for source in [
        "'{a,b}'",
        "\"{a,b}\"",
        "\\{a,b}",
        "{a}",
        "{}",
        "${x,,}",
        "{a,b",
    ] {
        assert_eq!(spelled(source), Spelled::Plain, "{source}");
    }
}

#[test]
fn an_empty_word_is_an_argument_only_when_it_is_quoted() {
    assert_eq!(words("{,a}"), Some(vec!["a".into()]));
    assert_eq!(words("{'',a}"), Some(vec![String::new(), "a".into()]));
    assert_eq!(words("{\"\",a}"), Some(vec![String::new(), "a".into()]));
    assert_eq!(words("{$'',a}"), Some(vec![String::new(), "a".into()]));
}

#[test]
fn a_part_only_known_when_it_runs_makes_a_template_word() {
    let Spelled::Words(made) = spelled("~/.ssh/{$f,x,$(y)}") else {
        panic!("not spelled");
    };
    let each: Vec<(&str, bool, bool)> = made
        .iter()
        .map(|word| (word.text.as_str(), word.hole, word.runs))
        .collect();
    assert_eq!(
        each,
        [
            ("~/.ssh/$__v", true, false),
            ("~/.ssh/x", false, false),
            ("~/.ssh/$__v", true, true)
        ]
    );
}

#[test]
fn a_list_past_the_bounds_is_each_element_alone_with_the_rest_any() {
    assert_eq!(
        words("id_rsa{,{1..300}}"),
        Some(vec!["id_rsa".into(), "id_rsa*".into()])
    );
    assert_eq!(
        words("{{1..300},-delete}"),
        Some(vec!["*".into(), "-delete".into()])
    );
    let letters = words("{,{a..z}{a..z}}").unwrap_or_default();
    assert!(letters.contains(&"a*".to_string()) && letters.contains(&"*z".to_string()));
    // Too long to be read so, and more lists than are read.
    let long = format!("{}{{a,b}}{{1..300}}", "y".repeat(MAX_APPROXIMATED));
    assert_eq!(spelled(&long), Spelled::Unknown);
    let each = words("{a,b}{c,d}{1..300}").unwrap_or_default();
    assert!(each.contains(&"*c*".to_string()) && !each.contains(&"c".to_string()));
    assert!(each.contains(&"b**".to_string()));
    let many = words(&format!("{{-delete,}}{}", "{,}".repeat(MAX_LISTS))).unwrap_or_default();
    assert!(many.contains(&"-delete".to_string()), "{many:?}");
}

#[test]
fn nothing_for_a_list_that_cannot_make_nothing_and_never_an_absolute_word() {
    let each = words("{a..z}/{a..z}").unwrap_or_default();
    assert!(
        !each.is_empty() && each.iter().all(|word| !word.starts_with('/')),
        "{each:?}"
    );
    // A list with an empty element may make nothing.
    let each = words("x{,{a..z}}{1,{b..z}}{,y}").unwrap_or_default();
    assert!(each.contains(&"x*".to_string()), "{each:?}");
    // A list that may make nothing may open a word: a word of it is
    // absolute where it makes nothing.
    let each = words("{,x}/etc{,{1..300}}").unwrap_or_default();
    assert!(each.contains(&"/etc".to_string()), "{each:?}");
    // A word of one sequence is its numbers, any, and no more doubt.
    assert!(matches!(spelled("{1..300}"), Spelled::Words(_)));
    assert!(matches!(spelled("file{001..500}"), Spelled::Words(_)));
    assert!(matches!(spelled("{1..300}{a,b}"), Spelled::Alone(_)));
}

#[test]
fn a_line_that_has_spelled_all_it_may_spells_no_more() {
    let mut split = Split::default();
    assert!(matches!(spell("{1..256}", &mut split), Spelled::Words(_)));
    assert_eq!(split.work.spelled_words, MAX_BRACES);
    // The rest is each element alone, which needs no room.
    let Spelled::Words(rest) = spell("{-x,y}", &mut split) else {
        panic!("not read");
    };
    assert_eq!(rest.len(), 2);
    assert_eq!(split.work.spelled_words, MAX_BRACES);
}

#[test]
fn a_form_zsh_or_ksh_reads_as_words_is_not_read() {
    assert_eq!(spelled("{a-z}"), Spelled::Unknown);
    assert_eq!(spelled("{1..3%d}"), Spelled::Unknown);
    assert_eq!(spelled("{-c}"), Spelled::Plain);
    assert_eq!(spelled("{a--b}"), Spelled::Plain);
}

#[test]
fn a_word_as_a_path_operand_reads_it_is_read_as_it_always_was() {
    let split = Split::default();
    let each = |source: &str| {
        braces(source, &split).map(|args| {
            args.iter()
                .map(|arg| arg.text().to_string())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        each("~/.ssh/{id_rsa,x}"),
        Some(vec!["~/.ssh/id_rsa".into(), "~/.ssh/x".into()])
    );
    // Sequences are not read, and a list past the bounds is the folder
    // before it.
    assert_eq!(each("~/.ssh/id_{1..3}"), None);
    assert_eq!(
        each(&format!("~/.ssh/{}", "{a,b}".repeat(9))),
        Some(vec!["~/.ssh/".into()])
    );
    assert_eq!(each("{a,$x}"), None);
}
