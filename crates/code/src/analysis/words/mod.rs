// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The lists of words a call's arguments make, and the bounds on them.

use super::constants::MAX_CHOICES;
use super::paths::shorten;
use crate::parse::{Arg, Budget, LISTED_WORD};

#[cfg(test)]
mod tests;

/// The argument lists a call that starts a program may run with, when a word
/// of the list may be any of several strings (a name a loop sets to each of
/// them): one list for each choice of one string for each word, so each is
/// judged. Past [`MAX_CHOICES`] lists, or [`MAX_LISTED`] arguments and
/// [`MAX_LISTED_BYTES`] bytes in all the lists (the lists as they would end,
/// with every word of the call in each), the words that are left are each one
/// word only known when it runs: a call of thousands of words with a name of
/// two strings among them is one list, not hundreds that each hold the
/// thousands. A word with no choice is one only known when it runs too, and
/// so is a word that would take the lists past the bytes they may hold.
///
/// A word with one choice is put at the end of each list as it is, so a
/// list of many words is built in time that grows with its words, not with
/// their square: only a word with several choices copies the lists, and
/// that can happen only a few times before the bounds are reached.
///
/// The bytes of the lists are spent from `budget` (see `LISTED_BYTES`), and
/// what is left of it bounds the lists a call may fork into: past it a call
/// is one list, each word of several choices and each word longer than
/// [`LONG_WORD`] one only known when it runs. The reading goes on, and every
/// act after the call is read, never stopped for this count: each later call
/// costs its own words.
///
/// Each path a word held that a bound made one only known when it runs (a
/// string, or the folder a path is under) is put in `collapsed`, so the
/// reader keeps it as a path handed to a call it does not know (see
/// `Collapsed`): a key among the strings of a name is still judged.
pub(crate) fn argument_lists(
    words: Vec<Vec<Arg>>,
    budget: &Budget,
    collapsed: &mut Vec<Arg>,
) -> Vec<Vec<Arg>> {
    let lists = argument_lists_counted(words, budget.listed_left(), collapsed).0;
    budget.list(
        lists
            .iter()
            .flatten()
            .fold(0_usize, |sum, word| sum.saturating_add(charged(word))),
    );
    lists
}

/// What a word of a list spends from the budget of the lists: its bytes, or
/// [`LISTED_WORD`], the more.
pub(crate) fn charged(word: &Arg) -> usize {
    word.text().len().max(LISTED_WORD)
}

/// The longest word a list holds as it is once the budget of the lists is
/// spent: a longer one is a word only known when the code runs, so a name of
/// a few KB put in each of thousands of calls is not copied into each.
pub(crate) const LONG_WORD: usize = 256;

/// The most arguments all the lists of one call may hold together, as they
/// would end: a count of the lists times the words of the call, never of
/// what the code writes, so it holds on every machine.
pub(crate) const MAX_LISTED: usize = 32 * 1024;

/// The most bytes of the arguments all the lists of one call may hold
/// together.
pub(crate) const MAX_LISTED_BYTES: usize = 256 * 1024;

/// [`argument_lists`] with `left` bytes of the budget of the lists to spend,
/// and how many arguments it put in a list, copied or for the first time: the
/// work it did. The paths of the words it made ones only known when the code
/// runs are put in `collapsed`.
pub(crate) fn argument_lists_counted(
    words: Vec<Vec<Arg>>,
    left: usize,
    collapsed: &mut Vec<Arg>,
) -> (Vec<Vec<Arg>>, usize) {
    let count = words.len();
    // Each word at its longest, as the budget counts it: what each list
    // would spend at most.
    let longest: usize = words
        .iter()
        .map(|choices| choices.iter().map(charged).max().unwrap_or_default())
        .fold(0_usize, usize::saturating_add);
    let mut lists: Vec<Vec<Arg>> = vec![Vec::new()];
    let mut put = 0_usize;
    // The bytes the lists hold.
    let mut held = 0_usize;
    for mut choices in words {
        let single = match choices.len() {
            0 => Some(Arg::Unknown(shorten("an argument"))),
            1 => choices.pop(),
            len => {
                let next = lists.len().saturating_mul(len);
                let forks = next <= MAX_CHOICES
                    && next.saturating_mul(count) <= MAX_LISTED
                    && next.saturating_mul(longest) <= MAX_LISTED_BYTES.min(left);
                if forks {
                    None
                } else {
                    let shown = choices.first().map_or("an argument", Arg::text);
                    let unknown = Arg::Unknown(shorten(shown));
                    collapsed.append(&mut choices);
                    Some(unknown)
                }
            }
        };
        if let Some(mut only) = single {
            // A word that would take the lists past the bytes they may
            // hold is only known when the code runs, and so is a long
            // one once the budget of the lists is spent.
            if held.saturating_add(lists.len().saturating_mul(charged(&only))) > MAX_LISTED_BYTES
                || (left == 0 && only.text().len() > LONG_WORD)
            {
                let unknown = Arg::Unknown(shorten(only.text()));
                collapsed.push(std::mem::replace(&mut only, unknown));
            }
            held = held.saturating_add(lists.len().saturating_mul(charged(&only)));
            for list in &mut lists {
                list.push(only.clone());
            }
            put = put.saturating_add(lists.len());
            continue;
        }
        let before = lists.len();
        lists = lists
            .iter()
            .flat_map(|list| {
                choices.iter().map(move |choice| {
                    let mut next = list.clone();
                    next.push(choice.clone());
                    next
                })
            })
            .collect();
        // Each list was copied once for each choice, and each choice put at
        // the end of each of the lists it came from.
        let copies = choices.len();
        let added: usize = choices.iter().map(charged).sum();
        held = held
            .saturating_mul(copies)
            .saturating_add(before.saturating_mul(added));
        put = put.saturating_add(lists.iter().map(Vec::len).sum::<usize>());
    }
    (lists, put)
}
