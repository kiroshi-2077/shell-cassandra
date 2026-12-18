// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The values a unit takes, and the problems the walk reports about a line.

use super::work::{MOST_VALUED, MOST_VALUED_BYTES, MOST_VALUED_WORK};
use super::{Binding, Notice, Split};
use crate::unit::Unit;
use crate::{Problem, Shell};

impl Split {
    /// Note a word the guard reads as two: one the grammar cut apart at an
    /// escaped blank. Said once for the line.
    pub(crate) fn read_as_two(&mut self, _target: Option<&str>) {
        if self.notices.first(Notice::TwoWords) {
            self.problem(Problem::Unknown);
        }
    }

    /// The command `unit` read with the values the line gives the variables
    /// it expands in place of them, one reading for each combination of
    /// values: a variable the line sets to a text is that text where the
    /// command expands it. Every value the line gives it is read, wherever in
    /// the line it is set; the command as written is read as well, as a
    /// variable only known when it runs. More readings than a line may make,
    /// and a word read with fewer values than the line gives, are `unknown`.
    pub(crate) fn valued_units(&mut self, unit: &Unit) -> Vec<Unit> {
        // A program a variable names (`x=rm; $x -rf ~`) is read with its
        // values too: its words are put in front of the arguments, and the
        // first word of each copy is the program it runs.
        let program = unit.shell == Shell::Posix && unit.program.is_unknown();
        let whole;
        let unit = if program {
            whole = Unit {
                args: std::iter::once(unit.program.clone())
                    .chain(unit.args.iter().cloned())
                    .collect(),
                lookalikes: Vec::new(),
                ..unit.clone()
            };
            &whole
        } else {
            unit
        };
        let copies = self.valued_copies(unit);
        if !program {
            return copies;
        }
        copies
            .into_iter()
            .filter_map(|mut copy| {
                if copy.args.is_empty() {
                    return None;
                }
                copy.program = copy.args.remove(0);
                copy.lookalikes = Vec::new();
                Some(copy)
            })
            .collect()
    }

    /// The copies of `unit` [`Self::valued_units`] reads, with the values
    /// put in place of the variables its arguments expand.
    fn valued_copies(&mut self, unit: &Unit) -> Vec<Unit> {
        let held = crate::values::held(&self.variables.values, &unit.args);
        if held.lost {
            self.too_many_values(Some(unit.program.text()));
        }
        if held.split_unknown && self.notices.first(Notice::UnknownIfs) {
            self.problem(Problem::Unknown);
        }
        let mut copies = Vec::new();
        for group in &held.groups {
            // What reading the command again costs is in the words it comes
            // to once the values are split, so what a line may spend on it is
            // counted in those before any copy is made.
            let readings = group.iter().fold(1_usize, |count, binding| {
                count.saturating_mul(binding.words.len())
            });
            // Each is read split at the default `IFS` and at the ones the
            // line sets.
            let readings = readings.saturating_mul(
                group
                    .first()
                    .map_or(1, |binding| binding.ifs.texts.len() + 1),
            );
            // The bytes are counted before the words: a long value that a command
            // uses many times is copied, and read for its words, in full for
            // each use.
            let bytes = unit.args.iter().fold(0_usize, |count, arg| {
                count.saturating_add(crate::effect::operands::most_bytes(arg, group, readings))
            });
            self.work.valued_bytes = self.work.valued_bytes.saturating_add(bytes);
            if self.work.valued_bytes > MOST_VALUED_BYTES {
                self.too_many_values(Some(unit.program.text()));
                return Vec::new();
            }
            let posix = unit.shell == Shell::Posix;
            let words = unit.args.iter().fold(1_usize, |count, arg| {
                count.saturating_add(crate::effect::operands::most_words(arg, group, posix))
            });
            self.work.valued_words = self
                .work
                .valued_words
                .saturating_add(readings.saturating_mul(words));
            if self.work.valued_words > MOST_VALUED_WORK {
                self.too_many_values(Some(unit.program.text()));
                return Vec::new();
            }
            let enclosing: Vec<&Binding> = group.iter().collect();
            copies
                .extend(crate::effect::operands::substituted(unit, &enclosing).unwrap_or_default());
        }
        self.work.valued_readings += copies.len();
        if self.work.valued_readings > MOST_VALUED {
            self.too_many_values(Some(unit.program.text()));
            return Vec::new();
        }
        copies
    }

    /// Note that the line gives its commands more readings with the values of
    /// their variables than the guard makes, once for the line.
    pub(crate) fn too_many_values(&mut self, _target: Option<&str>) {
        if self.notices.first(Notice::ValuedReadings) {
            self.problem(Problem::Unknown);
        }
    }

    /// Note a word the guard does not spell out: a brace list it cannot read,
    /// or one in a command it reads as written only. Said once for the line.
    pub(crate) fn unspelled(&mut self, _target: Option<&str>) {
        if self.notices.first(Notice::UnspelledBraces) {
            self.problem(Problem::Unknown);
        }
    }

    /// Note a coverage-affecting problem encountered while splitting.
    pub(crate) fn problem(&mut self, problem: Problem) {
        self.output.problems.push(problem);
    }
}
