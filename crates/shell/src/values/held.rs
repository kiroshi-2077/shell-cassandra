//! What the line gives the variables a command's words expand, read
//! together: the values as loop bindings, and the words each is read with.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::{Splits, Values};
use crate::unit::{self, Arg};

/// The most variables one command's words are read with the values of
/// together.
const MOST_HELD_NAMES: usize = 3;

/// The most readings the values of those make together.
const MOST_HELD_READINGS: usize = 64;

/// The most words one value is read as when a command expands it outside
/// quotes: a value that splits into more is not read, and the word is `lost`.
const MOST_SPLIT: usize = 16;

/// What the line gives the variables a command's words expand.
#[derive(Debug, Default)]
pub(crate) struct Held {
    /// The values as loop bindings, in groups each read with its variables
    /// together.
    pub(crate) groups: Vec<Vec<unit::Binding>>,
    /// Whether a word is read with fewer values than the line gives: a
    /// variable has more than are kept, or the words expand more variables,
    /// or the values make more readings, than are read together.
    pub(crate) lost: bool,
    /// Whether a word expands a variable with a value outside quotes that
    /// splits differently at the `IFS` the line sets, which is only known
    /// when it runs: a value of letters and digits alone is the same
    /// wherever it splits.
    pub(crate) split_unknown: bool,
}

/// The values the line gives the variables the words `args` expand, as
/// loop bindings, to read the words with each in place of its variable: a
/// word only known when it runs that expands variables the line gives a
/// value written out. Every value of a variable counts, whichever the
/// variable holds where the words are read. The bindings come in groups, each
/// read with its variables together: all of them when they are few and their
/// values make few readings, else the variables of each word, when those are
/// few and their values make few readings, so that a word is still read with
/// its values. A word whose own variables are more than that is `lost`, and
/// so is one with a variable that has more values than are kept. Empty when
/// no variable in the words has a value.
pub(crate) fn held(values: &Values, args: &[Arg]) -> Held {
    let mut held = Held::default();
    if values.is_empty() {
        return held;
    }
    let splits = values.splits();
    // The variables the words expand outside quotes, where a value splits.
    let split = split_variables(args);
    let Gathered { bindings, words } = Gathered::of(values, &splits, &split, args, &mut held);
    if bindings.is_empty() {
        return held;
    }
    held.split_unknown = splits.unknown
        && bindings.iter().any(|binding| {
            split.contains(&binding.variable)
                && binding
                    .words
                    .iter()
                    .any(|word| !word.chars().all(|c| c.is_ascii_alphanumeric()))
        });
    let every: Vec<usize> = (0..bindings.len()).collect();
    let groups: Vec<Vec<usize>> = if readings(&bindings, &every).is_some() {
        vec![every]
    } else {
        // Each word is read with the values of its own variables, and one
        // with more than are read together is not read with them.
        let (read, lost): (Vec<_>, Vec<_>) = words
            .into_iter()
            .partition(|word| readings(&bindings, word).is_some());
        held.lost |= !lost.is_empty();
        read
    };
    held.groups = groups
        .into_iter()
        .map(|group| {
            group
                .into_iter()
                .filter_map(|index| bindings.get(index).cloned())
                .collect()
        })
        .collect();
    held
}

/// The source of `arg` when it is a word only known when it runs, which may
/// expand variables.
fn expanding_source(arg: &Arg) -> Option<&str> {
    match arg {
        Arg::Unknown(source) => Some(source.as_str()),
        Arg::Template { source, .. } => Some(source),
        _ => None,
    }
}

/// The variables the words `args` expand outside quotes, where a value
/// splits.
fn split_variables(args: &[Arg]) -> HashSet<String> {
    let mut split = HashSet::new();
    for source in args.iter().filter_map(expanding_source) {
        split.extend(
            crate::effect::operands::expansions(source)
                .into_iter()
                .filter(|expansion| !expansion.quoted)
                .filter_map(|expansion| expansion.name),
        );
    }
    split
}

/// How many readings the bindings at `of` make together, or `None` when more
/// than [`MOST_HELD_READINGS`], or when they are more than
/// [`MOST_HELD_NAMES`].
fn readings(bindings: &[unit::Binding], of: &[usize]) -> Option<usize> {
    of.iter()
        .try_fold(1_usize, |count, index| {
            count.checked_mul(bindings.get(*index)?.words.len())
        })
        .filter(|count| *count <= MOST_HELD_READINGS)
        .filter(|_| of.len() <= MOST_HELD_NAMES)
}

/// The variables the words expand that the line gives values, once each, and
/// by word the ones it expands.
struct Gathered {
    bindings: Vec<unit::Binding>,
    words: Vec<Vec<usize>>,
}

/// What [`Gathered::of`] keeps while it reads the words.
struct Gathering<'a> {
    values: &'a Values,
    splits: &'a Rc<Splits>,
    split: &'a HashSet<String>,
    bindings: Vec<unit::Binding>,
    /// Where each variable's binding is, or `None` when it has none.
    at: HashMap<String, Option<usize>>,
}

impl Gathered {
    fn of(
        values: &Values,
        splits: &Rc<Splits>,
        split: &HashSet<String>,
        args: &[Arg],
        held: &mut Held,
    ) -> Self {
        let mut gathering = Gathering {
            values,
            splits,
            split,
            bindings: Vec::new(),
            at: HashMap::new(),
        };
        let mut words: Vec<Vec<usize>> = Vec::new();
        let mut seen: HashSet<Vec<usize>> = HashSet::new();
        for source in args.iter().filter_map(expanding_source) {
            let mut word: Vec<usize> = Vec::new();
            for expansion in crate::effect::operands::expansions(source) {
                let Some(name) = expansion.name else {
                    continue;
                };
                let index = gathering.binding_of(name, held);
                if let Some(index) = index.filter(|index| !word.contains(index)) {
                    word.push(index);
                }
            }
            if !word.is_empty() && seen.insert(word.clone()) {
                words.push(word);
            }
        }
        Self {
            bindings: gathering.bindings,
            words,
        }
    }
}

impl Gathering<'_> {
    /// The place of the binding of the variable `name`, made at the first
    /// word that expands it; `None` when the line gives it no value to read.
    fn binding_of(&mut self, name: String, held: &mut Held) -> Option<usize> {
        if let Some(index) = self.at.get(&name) {
            return *index;
        }
        let index = self.values.kept_by_use(&name).and_then(|(texts, dropped)| {
            held.lost |= dropped;
            // A value that splits into more words than are read is
            // not read, and the word is `lost`; one expanded only
            // inside quotes stays one word, whatever it holds.
            let all = texts.len();
            let texts: Vec<String> = texts
                .iter()
                .filter(|text| {
                    !self.split.contains(&name) || self.splits.most_fields(text) <= MOST_SPLIT
                })
                .cloned()
                .collect();
            held.lost |= texts.len() != all;
            (!texts.is_empty()).then(|| {
                self.bindings.push(unit::Binding {
                    variable: name.clone(),
                    words: texts,
                    ifs: Rc::clone(self.splits),
                    units: 0..0,
                    reads: 0..0,
                });
                self.bindings.len() - 1
            })
        });
        self.at.insert(name, index);
        index
    }
}
