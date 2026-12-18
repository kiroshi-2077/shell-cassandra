// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The tests of the bounds on the lists a call builds.

use crate::parse::LISTED_WORD;

use super::{argument_lists_counted, Arg, LONG_WORD, MAX_LISTED, MAX_LISTED_BYTES};

fn word(text: &str) -> Vec<Arg> {
    vec![Arg::Known(text.to_string())]
}

#[test]
fn a_long_argument_list_is_built_in_work_that_grows_with_it() {
    // `subprocess.run([x, x, …])` at the length limit: one list, each
    // word put in it once, not the list copied at each word.
    let words: Vec<Vec<Arg>> = (0..20_000).map(|_| word("a")).collect();
    let (lists, put) = argument_lists_counted(words, usize::MAX, &mut Vec::new());
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].len(), 20_000);
    assert_eq!(put, 20_000);
}

#[test]
fn words_of_several_choices_copy_the_lists_a_few_times_at_most() {
    // Eight words of two strings each, after and before many of one:
    // the lists double eight times, and each copy is of what is there,
    // so the work is at most twice the arguments of the lists made.
    for at_end in [false, true] {
        let choices = || vec![Arg::Known("p".to_string()), Arg::Known("q".to_string())];
        let plain = (0..100).map(|_| word("a"));
        let several = (0..8).map(|_| choices());
        let words: Vec<Vec<Arg>> = if at_end {
            plain.chain(several).collect()
        } else {
            several.chain(plain).collect()
        };
        let (lists, put) = argument_lists_counted(words, usize::MAX, &mut Vec::new());
        assert_eq!(lists.len(), 256, "{at_end}");
        let made: usize = lists.iter().map(Vec::len).sum();
        assert_eq!(made, 256 * 108, "{at_end}");
        assert!(put <= 2 * made, "{at_end}: {put} for {made}");
    }
}

#[test]
fn a_call_of_many_words_with_names_of_several_strings_is_few_lists() {
    // `subprocess.run(['rm', a0, …, a6, b, b, …])` at the length limit:
    // seven words of two strings among thousands of one would be 128
    // lists that each hold every word.
    let choices = || vec![Arg::Known("p".to_string()), Arg::Known("q".to_string())];
    for count in [100, 1_000, 10_000, 20_000] {
        let words: Vec<Vec<Arg>> = (0..7)
            .map(|_| choices())
            .chain((0..count).map(|_| word("b")))
            .collect();
        let (lists, put) = argument_lists_counted(words, usize::MAX, &mut Vec::new());
        let made: usize = lists.iter().map(Vec::len).sum();
        assert!(made <= MAX_LISTED.max(count + 7), "{count}: {made}");
        assert!(put <= 2 * made.max(count), "{count}: {put}");
        // Every word is in every list, and what was not told apart is
        // a word only known when it runs, never fewer words.
        for list in &lists {
            assert_eq!(list.len(), count + 7, "{count}");
        }
        if count >= 10_000 {
            assert!(lists.iter().all(|list| list
                .iter()
                .take(7)
                .any(|arg| matches!(arg, Arg::Unknown(_)))));
        }
    }
}

#[test]
fn what_is_left_of_the_budget_bounds_the_lists_a_call_forks_into() {
    let choices = |a: &str, b: &str| vec![Arg::Known(a.to_string()), Arg::Known(b.to_string())];
    let words = || -> Vec<Vec<Arg>> {
        vec![
            word("rm"),
            choices("/p", "/q"),
            choices("/r", "/s"),
            word("x"),
        ]
    };
    // With all of it left, one list for each choice.
    assert_eq!(
        argument_lists_counted(words(), usize::MAX, &mut Vec::new())
            .0
            .len(),
        4
    );
    // With the four lists' bytes left, still four; with one byte less
    // (each word counts at least eight), the second name is one word.
    let four = 4 * 4 * LISTED_WORD;
    assert_eq!(
        argument_lists_counted(words(), four, &mut Vec::new())
            .0
            .len(),
        4
    );
    let (lists, _) = argument_lists_counted(words(), four - 1, &mut Vec::new());
    assert_eq!(lists.len(), 2);
    assert!(lists
        .iter()
        .all(|list| list.len() == 4 && matches!(list[2], Arg::Unknown(_))));
    // With none left, one list, every word of the call in it, a name
    // of several strings a word only known when the code runs.
    let (lists, _) = argument_lists_counted(words(), 0, &mut Vec::new());
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].len(), 4);
    assert!(matches!(lists[0][1], Arg::Unknown(_)));
    assert!(matches!(lists[0][2], Arg::Unknown(_)));
    assert_eq!(lists[0][0], Arg::Known("rm".to_string()));
}

#[test]
fn a_long_word_is_only_known_when_the_code_runs_once_the_budget_is_spent() {
    let long = "x".repeat(LONG_WORD + 1);
    let exact = "x".repeat(LONG_WORD);
    let words = || vec![word(&exact), word(&long)];
    let (lists, _) = argument_lists_counted(words(), 1, &mut Vec::new());
    assert_eq!(lists[0][0], Arg::Known(exact.clone()));
    assert_eq!(lists[0][1], Arg::Known(long.clone()));
    let (lists, _) = argument_lists_counted(words(), 0, &mut Vec::new());
    assert_eq!(lists[0][0], Arg::Known(exact));
    assert!(matches!(lists[0][1], Arg::Unknown(_)));
}

#[test]
fn long_words_are_held_to_the_bytes_the_lists_may_hold() {
    // A name of 4 KiB handed as thousands of words: the lists hold at
    // most the bytes allowed, and the rest are words only known when
    // the code runs, which hold some 64 bytes of their source each.
    let long = "x".repeat(4 * 1024);
    let words: Vec<Vec<Arg>> = (0..16_000).map(|_| word(&long)).collect();
    let (lists, _) = argument_lists_counted(words, usize::MAX, &mut Vec::new());
    assert_eq!(lists.len(), 1);
    let bytes: usize = lists[0].iter().map(|arg| arg.text().len()).sum();
    assert!(bytes <= MAX_LISTED_BYTES + 64 * 16_000, "{bytes}");
    assert_eq!(lists[0].len(), 16_000);
    assert!(lists[0].iter().any(|arg| matches!(arg, Arg::Unknown(_))));
}
