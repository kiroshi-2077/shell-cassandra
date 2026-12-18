// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Environment and working directory values used by inline programs.

use super::Split;
use crate::unit::variables::{
    matters_to_ruby, writes_folder, RubyValue, MOST_GRANTED, MOST_LOOKED_AT, MOST_RUBY_VALUES,
    OVERFLOW_MAIN,
};
use crate::unit::Arg;
use crate::Problem;
use std::ops::Range;

impl Split {
    /// Give each unit the values of the grants (a range of units, and the
    /// values each of them holds) that reach it, as ones the line may give
    /// it. A unit is given no more than [`MOST_RUBY_VALUES`] of them, and a
    /// value only known when it runs past that: the work is that of the
    /// units and the grants, whatever the number of grants a unit is in.
    pub(crate) fn give_granted(&mut self, grants: &[(Range<usize>, Vec<RubyValue>)]) {
        // The distinct values of every grant, as far as they are kept; a
        // grant of more is given the value only known when it runs.
        let unknown: RubyValue = (
            "RUBYOPT".to_string(),
            Arg::Unknown("variables set past what is read".to_string()),
        );
        let mut distinct: Vec<RubyValue> = vec![unknown];
        let mut held: Vec<Vec<usize>> = Vec::with_capacity(grants.len());
        for (_, values) in grants {
            let mut indexes = Vec::new();
            for value in values {
                let at = match distinct.iter().position(|seen| seen == value) {
                    Some(at) => at,
                    None if distinct.len() < MOST_GRANTED => {
                        distinct.push(value.clone());
                        distinct.len() - 1
                    }
                    None => 0,
                };
                if !indexes.contains(&at) {
                    indexes.push(at);
                }
            }
            held.push(indexes);
        }
        let end = self.output.units.len();
        let mut events: Vec<(usize, bool, usize)> = Vec::with_capacity(grants.len() * 2);
        for (at, (range, _)) in grants.iter().enumerate() {
            let (from, to) = (range.start.min(end), range.end.min(end));
            if from < to {
                events.push((from, true, at));
                events.push((to, false, at));
            }
        }
        events.sort_unstable_by_key(|&(position, adds, _)| (position, adds));
        // How many of the grants in force hold each distinct value.
        let mut counts = vec![0usize; distinct.len()];
        let mut at = 0;
        while at < events.len() {
            let position = events[at].0;
            while let Some(&(_, adds, grant)) = events.get(at).filter(|event| event.0 == position) {
                for &index in &held[grant] {
                    if adds {
                        counts[index] += 1;
                    } else {
                        counts[index] -= 1;
                    }
                }
                at += 1;
            }
            let next = events.get(at).map_or(end, |event| event.0);
            let mut current: Vec<RubyValue> = counts
                .iter()
                .zip(&distinct)
                .filter(|(count, _)| **count > 0)
                .map(|(_, value)| value.clone())
                .collect();
            if current.len() > MOST_RUBY_VALUES {
                current.truncate(MOST_RUBY_VALUES);
                current.push(distinct[0].clone());
            }
            self.give_values(position..next, &current);
        }
    }

    /// The values of the variables Ruby loads code through that the line
    /// gave after its first `from` values, in order, with a value only
    /// known when it runs in place of those past what is looked through.
    pub(crate) fn ruby_values_since(&self, from: usize) -> Vec<RubyValue> {
        let count = self
            .program_env
            .argument_variables
            .len()
            .saturating_sub(from);
        let mut found: Vec<RubyValue> = self
            .program_env
            .argument_variables
            .newest_marked_first()
            .take(count.min(MOST_LOOKED_AT))
            // An entry with no name is the mark of a value the line set past
            // what is noted ([`Noted::mark_ruby_overflow`]): the value is not
            // held, so it is a value only known when it runs, named as the
            // class of names that overflowed (the lower case is one a
            // POSIX machine does not read).
            .filter(|(name, _, _)| name.is_empty() || matters_to_ruby(name))
            .map(|(name, value, overflow)| {
                if name.is_empty() {
                    let name = if overflow & OVERFLOW_MAIN == 0 {
                        "rubyopt"
                    } else {
                        "RUBYOPT"
                    };
                    (
                        name.to_string(),
                        Arg::Unknown("variables set past what is read".to_string()),
                    )
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect();
        found.reverse();
        if count > MOST_LOOKED_AT || found.len() > MOST_RUBY_VALUES {
            found.truncate(MOST_RUBY_VALUES);
            found.push((
                "RUBYOPT".to_string(),
                Arg::Unknown("variables set past what is read".to_string()),
            ));
        }
        found
    }

    /// Give each unit in `units` the values `values` among those it holds,
    /// as ones the line may give it (`sure` is false): the units of a body
    /// that runs again, or later, than the line gives them.
    fn give_values(&mut self, units: Range<usize>, values: &[RubyValue]) {
        if values.is_empty() {
            return;
        }
        for unit in self.output.units.get_mut(units).unwrap_or_default() {
            for (name, value) in values {
                unit.argument_variables
                    .push(name.clone(), value.clone(), false);
            }
        }
    }

    /// Note the value of the variable `name`, written as `source`, when it is
    /// one Ruby's tools read and holds the folder the line is in (`$PWD`,
    /// `${PWD}`, `~+`, `$(pwd)`, cmd's `%CD%`, `%^CD%`): a value the commands
    /// after it read is the folder it was written in, not where they run, so
    /// when the line moves its folder anywhere, which is only known once the
    /// line is read, it is only known when it runs (see
    /// [`Self::settle_ruby_pwd`]).
    pub(crate) fn note_ruby_pwd(&mut self, name: &str, source: &str) {
        if self.program_env.ruby_pwd.is_none() && matters_to_ruby(name) && writes_folder(source) {
            self.program_env.ruby_pwd = Some(source.to_string());
        }
    }

    /// [`Self::note_ruby_pwd`] for a word of a command (`env RUBYLIB=$PWD`,
    /// `export RUBYOPT=-r$PWD/x`), `value` as the shell reads it and `source`
    /// as it was written: its name is the one it is read as (`R\UBYOPT`,
    /// `"RUBYLIB"`), and a name only known when it runs (`RUBY$X`) may be any.
    pub(crate) fn note_ruby_pwd_word(&mut self, value: &Arg, source: &str) {
        if !writes_folder(source) || !source.contains('=') {
            return;
        }
        match value.known() {
            Some(text) => {
                if let Some((name, _)) = text.split_once('=') {
                    self.note_ruby_pwd(name.trim_end_matches('+'), source);
                }
            }
            None => {
                if self.program_env.ruby_pwd.is_none() {
                    self.program_env.ruby_pwd = Some(source.to_string());
                }
            }
        }
    }

    /// Note that a program starts in a folder of its own (`env -C`, `ruby -C`,
    /// `find -execdir`), which moves the folder its commands run in.
    pub(crate) fn starts_elsewhere(&mut self) {
        self.program_env.elsewhere_starts += 1;
    }

    /// After the whole line is read: a value of a variable Ruby's tools read
    /// that holds the folder the line is in is only known when it runs if the
    /// line moves its folder anywhere, before it or after it, in a loop, a
    /// function, a wrapper or a script it runs.
    pub(crate) fn settle_ruby_pwd(&mut self) {
        if (self.cds.all > 0 || self.program_env.elsewhere_starts > 0)
            && self.program_env.ruby_pwd.take().is_some()
        {
            self.problem(Problem::Unknown);
        }
    }
}
