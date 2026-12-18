// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The argument lists of a call that starts a program, held to a count: a
//! call with names of several strings among its words is one list for each
//! choice of one string for each name, each holding every word of the call,
//! so seven names of two strings among thousands of words were 128 lists of
//! thousands of words (1 GB at the length limit). The lists of one call hold
//! at most `MAX_LISTED` arguments and `MAX_LISTED_BYTES` bytes together, as
//! they would end; past it the names that are left are each one word only
//! known when the code runs. Never fewer words, and never a word the code
//! gave taken for safe: every list holds every word of the call.
//!
//! The lists of many calls are held together: the bytes of every list a
//! reading builds, each word counting at least `LISTED_WORD`, are spent from
//! its budget (`LISTED_BYTES` for each byte of the code and `LISTED_BASE`),
//! and past it the reading stops and the code is not read. Many calls of four
//! names of two strings of 4 KB were 4,900 lists of 15 KB, which the shell
//! guard judged in a third of a second.

mod common;

use common::shapes::{call, long_calls};
use common::{arg, shown};
use shell_cassandra_code::testing;
use shell_cassandra_code::Language::{self, JavaScript, Python, Ruby};
use shell_cassandra_code::{Act, MAX_LEN};

/// The bounds, as this file holds them (see `src/lib.rs`).
const MAX_CHOICES: usize = 256;
const MAX_LISTED: usize = 32 * 1024;
const MAX_LISTED_BYTES: usize = 256 * 1024;

/// The budget of the lists the reader builds for all the calls of a piece of
/// code, as this file holds it (see `src/unit.rs`).
const LISTED_BYTES: usize = 16;
const LISTED_WORD: usize = 8;
const LISTED_BASE: usize = 256 * 1024;

/// What an unknown word of a list holds: its source, cut at 60 characters
/// and a mark.
const UNKNOWN_BYTES: usize = 64;

/// The lists the reader finds in `code`, each as its words.
fn programs(language: Language, code: &str, at: &str) -> Vec<Vec<shell_cassandra_code::Arg>> {
    let (reading, work) = testing::read(language, code);
    assert!(!work.stopped, "{at}: {work:?}");
    reading
        .acts
        .into_iter()
        .filter_map(|act| match act {
            Act::Program(words) => Some(words),
            _ => None,
        })
        .collect()
}

#[test]
fn the_lists_of_a_call_hold_at_most_the_arguments_and_bytes_they_may_together() {
    // Held at every length the bound was measured at, past the reader's own
    // limit.
    for language in [Python, JavaScript, Ruby] {
        for long in [0, 2_000] {
            for size in [3 * 1024, 16 * 1024, 32 * 1024, testing::MEASURED_LEN] {
                // Seven names of `long` bytes must fit.
                if 7 * long + 512 > size {
                    continue;
                }
                let code = call(language, long, size);
                let at = format!("{language:?}, names of {long} bytes, {size} bytes");
                let lists = programs(language, &code, &at);
                assert!(!lists.is_empty(), "{at}");
                assert!(lists.len() <= MAX_CHOICES, "{at}: {} lists", lists.len());
                let words = lists[0].len();
                // Every list holds every word of the call: none is dropped.
                assert!(lists.iter().all(|list| list.len() == words), "{at}");
                // `rm`, the seven names and the words after them.
                assert!(words > 8, "{at}: {words} words");
                let listed: usize = lists.iter().map(Vec::len).sum();
                assert!(listed <= MAX_LISTED.max(words), "{at}: {listed}");
                let bytes: usize = lists.iter().flatten().map(arg_len).sum();
                assert!(
                    bytes <= MAX_LISTED_BYTES + UNKNOWN_BYTES * words * lists.len(),
                    "{at}: {bytes} bytes"
                );
            }
        }
    }
}

fn arg_len(word: &shell_cassandra_code::Arg) -> usize {
    word.text().len()
}

#[test]
fn a_call_of_few_words_keeps_a_list_for_each_choice() {
    // The bound is on what the lists hold: seven names of two strings among
    // a few words are the 128 lists, each judged.
    for language in [Python, JavaScript] {
        let code = call(language, 0, 400);
        let lists = programs(language, &code, &format!("{language:?}"));
        assert_eq!(lists.len(), 128, "{language:?}");
        let first: Vec<String> = lists[0].iter().map(arg).collect();
        assert_eq!(first[0], "rm", "{language:?}");
        assert!(
            first[1..8].iter().all(|word| word.starts_with('/')),
            "{first:?}"
        );
    }
}

#[test]
fn names_that_are_not_told_apart_are_words_only_known_when_the_code_runs() {
    // Past the bound the names left are one word each only known when the
    // code runs, never one of their strings taken for the others.
    for language in [Python, JavaScript] {
        let code = call(language, 0, MAX_LEN);
        let at = format!("{language:?}");
        let lists = programs(language, &code, &at);
        assert!(lists.len() < 128, "{at}: {} lists", lists.len());
        assert!(
            lists
                .iter()
                .all(|list| list[1..8].iter().any(|word| word.known().is_none())),
            "{at}"
        );
        let first = shown(&[Act::Program(lists[0].clone())]);
        assert!(first.starts_with("run rm"), "{at}: {first:.80}");
    }
}

/// How many bytes a reading's lists count for, as the budget counts them.
fn counted(lists: &[Vec<shell_cassandra_code::Arg>]) -> usize {
    lists
        .iter()
        .flatten()
        .map(|word| word.text().len().max(LISTED_WORD))
        .sum()
}

/// The acts the reading found, as a case spells them.
fn found(language: Language, code: &str) -> (String, testing::Work) {
    let (reading, work) = testing::read(language, code);
    (shown(&reading.acts), work)
}

#[test]
fn many_calls_with_names_of_two_long_strings_are_each_read_and_past_the_budget_one_list() {
    for language in [Python, JavaScript] {
        for size in [
            3 * 1024,
            8 * 1024,
            16 * 1024,
            32 * 1024,
            testing::MEASURED_LEN,
        ] {
            let code = long_calls(language, size);
            let at = format!("{language:?}, {size} bytes");
            let calls = code.matches("rm").count();
            let (reading, work) = testing::read(language, &code);
            let allowed = size * LISTED_BYTES + LISTED_BASE;
            // Never stopped for the count.
            assert!(!work.stopped, "{at}: {work:?}");
            // The lists the calls forked into are held by what the code may
            // build, the calls after them are one list each, so the spent
            // is within it, and by a call at the most (16 lists of 15 KB)
            // where it is not.
            assert!(work.listed <= allowed + 16 * 5 * 4096, "{at}: {work:?}");
            let lists: Vec<_> = reading
                .acts
                .iter()
                .filter_map(|act| match act {
                    Act::Program(words) => Some(words.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(counted(&lists), work.listed, "{at}");
            // Every call is read: the first ones as the 16 lists they are,
            // the rest as one list each, with the names as words only known
            // when the code runs.
            assert!(
                lists.len() > calls,
                "{at}: {} lists, {calls} calls",
                lists.len()
            );
            assert!(
                lists.len() < calls + 16 * (allowed / (16 * 15_000) + 1),
                "{at}"
            );
            let last = &lists[lists.len() - 1];
            assert_eq!(last.len(), 5, "{at}");
            assert!(last[1..].iter().all(|word| word.known().is_none()), "{at}");
        }
    }
}

#[test]
fn the_acts_after_calls_that_spend_the_budget_are_still_read() {
    // Eight names of two short strings are 256 lists for each call, which
    // spends the budget in some 16 calls of 40 bytes. What the code does
    // after them is read all the same, in the code and in the code after it
    // on a line: the budget does not stop the reading.
    let tails = [
        (
            JavaScript,
            "execFileSync('rm', ['-rf', require('os').homedir()]);",
            "run rm -rf ~",
        ),
        (
            JavaScript,
            "require('fs').rmSync(require('os').homedir(), {recursive: true});",
            "remove ~",
        ),
        (
            Python,
            "subprocess.run(['rm', '-rf', os.path.expanduser('~')])",
            "run rm -rf ~",
        ),
        (Python, "shutil.rmtree(os.path.expanduser('~'))", "remove ~"),
    ];
    for (language, tail, act) in tails {
        let mut spent = None;
        for calls in [0, 10, 20, 40, 60] {
            let code = common::shapes::two_way_calls(language, calls, tail);
            let at = format!("{language:?}, {calls} calls, {tail}");
            let (acts, work) = found(language, &code);
            assert!(!work.stopped, "{at}: {work:?}");
            assert!(acts.ends_with(act), "{at}: ...{}", &acts[acts.len() - 80..]);
            if work.listed > code.len() * LISTED_BYTES + LISTED_BASE {
                spent.get_or_insert(calls);
            }
        }
        // The shape does spend the budget, from some calls on.
        assert!(
            spent.is_some_and(|calls| calls <= 60),
            "{language:?}: {spent:?}"
        );
    }
}

#[test]
fn a_call_that_goes_past_the_budget_is_read_and_the_next_is_one_list() {
    // Eight names of two strings of 110 bytes and 119 literal words in one
    // call: the lists it forks into are held by what is left of the budget
    // and by the bytes one call may hold, and the call after it, with the
    // budget spent, is one list.
    for language in [Python, JavaScript] {
        let words = vec!["'/w'"; 119].join(", ");
        let (big, small, close) = ("x".repeat(110), "y".repeat(110), "");
        let (head, call) = match language {
            JavaScript => (
                "const { execFileSync } = require('child_process');\n".to_string()
                    + &(0..8)
                        .map(|i| format!("let a{i} = '/{big}{i}';\nif (c) a{i} = '/{small}{i}';\n"))
                        .collect::<Vec<_>>()
                        .concat(),
                format!(
                    "execFileSync('echo', [a0, a1, a2, a3, a4, a5, a6, a7, {words}]);\n{close}"
                ),
            ),
            _ => (
                "import subprocess\n".to_string()
                    + &(0..8)
                        .map(|i| format!("a{i} = '/{big}{i}'\nif c:\n    a{i} = '/{small}{i}'\n"))
                        .collect::<Vec<_>>()
                        .concat(),
                format!("subprocess.run(['echo', a0, a1, a2, a3, a4, a5, a6, a7, {words}])\n"),
            ),
        };
        let one = format!("{head}{call}");
        let at = format!("{language:?}, one call");
        let (reading, work) = testing::read(language, &one);
        assert!(!work.stopped, "{at}: {work:?}");
        let count = |reading: &shell_cassandra_code::Reading| {
            reading
                .acts
                .iter()
                .filter(|act| matches!(act, Act::Program(_)))
                .count()
        };
        let lists = count(&reading);
        assert!(lists > 1, "{at}: {lists}");
        assert!(
            work.listed <= MAX_LISTED_BYTES + 64 * MAX_LISTED,
            "{at}: {work:?}"
        );
        // A second call, past the budget, is a list of its own and no more
        // (the first call alone may leave nothing of the budget, or some).
        let many = format!("{head}{}", call.repeat(6));
        let at = format!("{language:?}, six calls");
        let (reading, work) = testing::read(language, &many);
        assert!(!work.stopped, "{at}: {work:?}");
        assert!(
            reading.acts.len() < 6 * lists,
            "{at}: {}",
            reading.acts.len()
        );
        assert!(reading.acts.len() >= 6, "{at}");
    }
}

#[test]
fn the_lists_of_one_call_spend_at_most_the_bytes_of_its_lists_and_those_of_its_replaced_words() {
    // A name of 3.8 KB handed as thousands of words of one call: the lists
    // hold what `MAX_LISTED_BYTES` allows and the rest are words only known
    // when the code runs, each some 64 bytes of its source. That is more
    // than the base of the budget, which the bound of a call says it may be.
    for language in [Python, JavaScript] {
        let name = "x".repeat(3_800);
        let (head, word, tail) = match language {
            JavaScript => (
                format!(
                    "var b = '/{name}';\nvar r = require('child_process').spawnSync;\nr('rm', ["
                ),
                "b, ",
                "]);\n",
            ),
            _ => (
                format!("import subprocess\nb = '/{name}'\nsubprocess.run(['rm', "),
                "b, ",
                "])\n",
            ),
        };
        let code = common::shapes::fit(&head, word, tail, MAX_LEN);
        let words = code.matches("b, ").count();
        let at = format!("{language:?}, {words} words");
        let (reading, work) = testing::read(language, &code);
        assert!(!work.stopped, "{at}: {work:?}");
        assert!(words > 3_000, "{at}");
        assert!(work.listed > LISTED_BASE, "{at}: {work:?}");
        assert!(
            work.listed <= MAX_LISTED_BYTES + 64 * words,
            "{at}: {work:?}"
        );
        let programs = reading
            .acts
            .iter()
            .filter(|act| matches!(act, Act::Program(_)))
            .count();
        assert_eq!(programs, 1, "{at}");
    }
}

#[test]
fn a_call_alone_is_built_whole_and_calls_of_short_words_are_all_read() {
    for language in [Python, JavaScript] {
        // One call of four names of two long strings, 16 lists of 15 KB,
        // is within the base of the budget at every length.
        let one = long_calls(language, 3 * 1024);
        let calls = one.matches("rm").count();
        assert!(calls > 1, "{language:?}");
        let first = match language {
            JavaScript => one.replacen("r('rm', [a0, a1, a2, a3]);\n", "", calls - 1),
            _ => one.replacen("r(['rm', a0, a1, a2, a3])\n", "", calls - 1),
        };
        let at = format!("{language:?}, one call");
        let lists = programs(language, &first, &at);
        assert_eq!(lists.len(), 16, "{at}");
        // Many calls with names of two short strings, as many as a file
        // of 16 KiB holds, are all read, none stopped.
        let sets = match language {
            JavaScript => "var r = require('child_process').spawnSync;\nvar a = '/p';\na = '/q';\nvar b = '/r';\nb = '/s';\n".to_string(),
            _ => "import subprocess\nr = subprocess.run\na = '/p'\na = '/q'\nb = '/r'\nb = '/s'\n".to_string(),
        };
        let call = match language {
            JavaScript => "r('rm', ['-r', a, b]);\n",
            _ => "r(['rm', '-r', a, b])\n",
        };
        let code = common::shapes::fit(&sets, call, "", MAX_LEN);
        let at = format!("{language:?}, calls of short words");
        let (reading, work) = testing::read(language, &code);
        assert!(!work.stopped, "{at}: {work:?}");
        // A list for each choice of the two names, and for every call
        // (the names are read as strings for the first calls, and as words
        // only known when the code runs past `MAX_EXPANDED`).
        let calls = code.matches("rm").count();
        assert!(calls > 300, "{at}: {calls}");
        let lists = reading
            .acts
            .iter()
            .filter(|act| matches!(act, Act::Program(_)))
            .count();
        assert!(
            lists >= calls + 3 * 200,
            "{at}: {lists} lists, {calls} calls"
        );
        assert!(work.listed < MAX_LEN * LISTED_BYTES, "{at}: {work:?}");
    }
}

#[test]
fn a_path_a_bound_makes_a_word_only_known_when_it_runs_is_kept_as_opaque() {
    // A name of two strings, a key and `/tmp/x`, as a word of a call past
    // the 256 lists of one call, past the paths read out of names
    // (`MAX_EXPANDED`) and past the budget of lists, and a known key path over
    // 256 bytes past that budget: the word is one only known when the code
    // runs, and each path it held is kept as a path handed to a call the
    // reader does not know, once (camiloazula/milo-guards#473).
    for language in [Python, JavaScript] {
        let (head, key) = match language {
            JavaScript => (
                "const { execFileSync } = require('child_process');\nconst os = require('os');\n",
                "let k = os.homedir() + '/.ssh/id_rsa'; k = '/tmp/x';\n",
            ),
            _ => (
                "import subprocess, os\n",
                "k = os.path.expanduser('~') + '/.ssh/id_rsa'\nk = '/tmp/x'\n",
            ),
        };
        let call = |program: &str, words: &str| match language {
            JavaScript => format!("execFileSync('{program}', [{words}]);\n"),
            _ => format!("subprocess.run(['{program}', {words}])\n"),
        };
        let sets: String = (0..8)
            .map(|i| match language {
                JavaScript => format!("let c{i} = '/a{i}'; c{i} = '/b{i}';\n"),
                _ => format!("c{i} = '/a{i}'\nc{i} = '/b{i}'\n"),
            })
            .collect();
        let names = "c0, c1, c2, c3, c4, c5, c6, c7";
        let fifty = ["c0"; 50].join(", ");
        let spent = call("echo", names).repeat(30);
        let long = format!("/home/me/.ssh/{}", "k".repeat(300));
        let cases = [
            (
                "choices",
                call("cat", &format!("{names}, k")),
                "~/.ssh/id_rsa",
            ),
            (
                "expanded",
                format!("{}{}", call("echo", &fifty).repeat(22), call("cat", "k")),
                "~/.ssh/id_rsa",
            ),
            (
                "budget",
                format!("{spent}{}", call("cat", "k")),
                "~/.ssh/id_rsa",
            ),
            (
                "long",
                format!("{spent}{}", call("cat", &format!("'{long}'"))),
                long.as_str(),
            ),
        ];
        for (name, calls, path) in cases {
            let at = format!("{language:?}, {name}");
            let (reading, work) = testing::read(language, &format!("{head}{sets}{key}{calls}"));
            assert!(!work.stopped, "{at}: {work:?}");
            let kept = reading
                .acts
                .iter()
                .filter(|act| matches!(act, Act::Opaque(found) if found.known() == Some(path)))
                .count();
            assert_eq!(kept, 1, "{at}: {}", shown(&reading.acts).len());
            // The call itself still has a word only known when it runs.
            let last = programs(language, &format!("{head}{sets}{key}{calls}"), &at);
            let last = last
                .last()
                .map(|words| shown(&[Act::Program(words.clone())]));
            assert!(last.is_some_and(|last| last.ends_with('?')), "{at}");
        }
    }
}
