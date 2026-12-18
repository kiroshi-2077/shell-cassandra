// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The strings each name is set to in the code, and what a read of a name may be.

use std::collections::{HashMap, HashSet};

use super::paths::{shorten, under};
use crate::parse::{Arg, MEASURED_LEN};
use crate::Act;

/// The longest string worked out from names the code sets: a longer one is
/// no string the reader knows. A name set to a string built from itself, or
/// from another that was (`a = a + a`, repeated), doubles it with each line,
/// so without a limit a few hundred bytes of code take seconds and gigabytes.
/// Only where a name is put back as its strings, which is where that
/// growth comes from; a path is not longer than this.
pub(crate) const MAX_STRING: usize = 4 * 1024;

/// The most bytes of strings noted for all names together: past it the name
/// that went over is dropped, not read as any string. A few times the
/// longest code the budget was measured to, so the strings a line writes out
/// are all noted.
pub(crate) const MAX_NOTED: usize = 4 * MEASURED_LEN;

/// The most paths one piece of code reads out of names: past it the read is
/// of code the reader does not follow. A name read with every string it holds
/// is that many reads, and so is every use of it.
pub(crate) const MAX_EXPANDED: usize = 1024;

/// The strings the code sets one name to.
#[derive(Debug, Default)]
struct Noted {
    strings: Vec<String>,
    seen: HashSet<String>,
    /// Folders the name stands for a path somewhere below
    /// (`for p in Path(d).glob('*')`).
    folders: Vec<String>,
    /// Whether the name was set to more than the reader keeps: it stands for
    /// a string it does not know.
    dropped: bool,
}

impl Noted {
    fn paths(&self, code: &str) -> Vec<Arg> {
        let strings = self.strings.iter().map(|text| Arg::Known(text.clone()));
        let folders = self.folders.iter().filter_map(|folder| under(folder, code));
        strings.chain(folders).collect()
    }
}

/// What a name is read as.
#[derive(Debug)]
pub(crate) enum Holds {
    /// The code sets it to no string the reader knows.
    Nothing,
    /// Exactly one string.
    One(String),
    /// A path under a folder.
    Below(String),
    /// Strings that were dropped, or too many to give one: no string.
    Lost,
}

/// The paths a read of a name may be.
#[derive(Debug)]
pub(crate) enum Expansion {
    /// The name is none the reader noted a string for.
    Nothing,
    /// Every path it may be.
    Paths(Vec<Arg>),
    /// Some it does not know.
    Lost,
}

/// The paths a bound made words only known when the code runs (the strings
/// a name holds past the paths read out of names, [`MAX_EXPANDED`], or the
/// words of a call past the bounds of its lists), kept as paths handed to a
/// call the reader does not know ([`Act::Opaque`]): the reading is not
/// understood either way, but a key among them is judged as `cat PATH` is,
/// not lost. Each path is kept once for a reading, and all of them hold at
/// most [`MAX_NOTED`] bytes, so a name read thousands of times past the
/// bound is not thousands of acts.
#[derive(Debug, Default)]
pub(crate) struct Collapsed {
    /// The paths kept, each as whether it is a folder, and its text.
    kept: HashSet<(bool, String)>,
    /// The names whose strings were kept.
    names: HashSet<String>,
    bytes: usize,
}

/// The strings each name is set to in the code, as the reader knows them,
/// for the reads of files. Every string is kept, up to a number of bytes in
/// all; a name that went over it, or was set to a string longer than
/// [`MAX_STRING`], is dropped, and a read of it is code the reader does not
/// follow.
#[derive(Debug, Default)]
pub(crate) struct Constants {
    names: HashMap<String, Noted>,
    bytes: usize,
    expanded: usize,
    /// Evaluations made, one for each choice of a string for each name that
    /// holds more than one, in all.
    evaluations: usize,
    /// The names that hold more than one string which the value being worked
    /// out used, in the order it met them, and the string each is read as in
    /// this evaluation.
    multi: Vec<String>,
    picks: HashMap<String, usize>,
    /// Set when what was just worked out used a string that was dropped, or
    /// was cut at [`MAX_STRING`]: a read of it is then not read in full.
    pub(crate) lost: bool,
    /// The names bound in a way the reader does not work out whole (set to a
    /// value it cannot give, unpacked, looped over, a parameter, `del`eted,
    /// bound by nested code): whatever strings it noted for one, the name may
    /// stand for another, so a read of it is a path that is not fully known.
    unresolved: HashSet<String>,
    /// The names a value was worked out from in this round: one marked
    /// unresolved after that makes the round stale.
    consulted: HashSet<String>,
    /// Whether a name was marked unresolved after a value was worked out from
    /// it in this round, which makes that value stale.
    changed: bool,
    /// Set when the rounds did not settle, or nested code binds names the
    /// reader cannot list: every name is then unresolved.
    everything: bool,
}

/// The most rounds of noting strings: one more is only needed when a name is
/// found to be unresolved after a value was worked out from it, and each round
/// marks one more name, so past this every name is taken as unresolved.
pub(crate) const MAX_ROUNDS: usize = 6;

/// The most times one value is worked out again for a choice of strings, and
/// the most times in all for a piece of code.
pub(crate) const MAX_CHOICES: usize = 256;

const MAX_EVALUATIONS: usize = 64 * 1024;

impl Collapsed {
    /// Keep `path`, which a bound made a word only known when the code runs,
    /// as an [`Act::Opaque`] of `acts`, unless it was kept already, is only
    /// known when the code runs, or is past the bytes all may hold.
    pub(crate) fn keep(&mut self, acts: &mut Vec<Act>, path: Arg) {
        let key = match &path {
            Arg::Known(text) => (false, text.clone()),
            Arg::Below { folder, .. } => (true, folder.clone()),
            Arg::Unknown(_) => return,
        };
        let bytes = self.bytes + key.1.len();
        if bytes > MAX_NOTED || !self.kept.insert(key) {
            return;
        }
        self.bytes = bytes;
        acts.push(Act::Opaque(path));
    }

    /// Keep each path `name` holds (see [`Constants::noted`]), the first time
    /// a read of it goes past [`MAX_EXPANDED`].
    pub(crate) fn keep_name(&mut self, acts: &mut Vec<Act>, constants: &Constants, name: &str) {
        if self.bytes >= MAX_NOTED || !self.names.insert(name.to_string()) {
            return;
        }
        for path in constants.noted(name, name) {
            self.keep(acts, path);
        }
    }
}

impl Constants {
    /// Note `value` as a string `name` is set to.
    pub(crate) fn note(&mut self, name: &str, value: String) {
        let noted = self.names.entry(name.to_string()).or_default();
        if noted.dropped || noted.seen.contains(&value) {
            return;
        }
        if value.len() > MAX_STRING || self.bytes + 2 * value.len() > MAX_NOTED {
            self.drop_name(name);
            return;
        }
        self.bytes += 2 * value.len();
        noted.seen.insert(value.clone());
        noted.strings.push(value);
    }

    /// Note that `name` stands for a path somewhere under `folder`.
    pub(crate) fn note_folder(&mut self, name: &str, folder: String) {
        let noted = self.names.entry(name.to_string()).or_default();
        if noted.dropped || noted.folders.contains(&folder) {
            return;
        }
        if folder.len() > MAX_STRING || self.bytes + folder.len() > MAX_NOTED {
            self.drop_name(name);
            return;
        }
        self.bytes += folder.len();
        noted.folders.push(folder);
    }

    /// Whether `text`, a string being built where names are put back as their
    /// strings (`on`), is longer than [`MAX_STRING`]: it is then no string the
    /// reader knows. Asked at each step of a loop that builds one, so a
    /// join of thousands of long names is never built.
    pub(crate) fn over(&mut self, on: bool, text: &str) -> bool {
        let over = on && text.len() > MAX_STRING;
        self.lost |= over;
        over
    }

    /// `name` is set to something the reader cannot hold: it stands for no
    /// string, whatever else it is set to.
    pub(crate) fn drop_name(&mut self, name: &str) {
        let noted = self.names.entry(name.to_string()).or_default();
        let freed: usize = noted
            .strings
            .iter()
            .map(|text| 2 * text.len())
            .sum::<usize>()
            + noted.folders.iter().map(String::len).sum::<usize>();
        self.bytes = self.bytes.saturating_sub(freed);
        *noted = Noted {
            dropped: true,
            ..Noted::default()
        };
    }

    /// What `name` is, where a string is wanted from it (an operand of a
    /// `+`, a join, a template). Sets [`Self::lost`] when it is a name that
    /// holds strings the reader does not give.
    pub(crate) fn holds(&mut self, name: &str) -> Holds {
        // A name that may be another string than the ones noted is no value
        // any path worked out from it is read as.
        if self.everything || self.unresolved.contains(name) {
            self.lost = true;
        } else {
            self.consulted.insert(name.to_string());
        }
        let Some(noted) = self.names.get(name) else {
            return Holds::Nothing;
        };
        if let Some(string) = self.picks.get(name).and_then(|at| noted.strings.get(*at)) {
            return Holds::One(string.clone());
        }
        match (
            noted.dropped,
            noted.strings.as_slice(),
            noted.folders.as_slice(),
        ) {
            (false, [one], []) => Holds::One(one.clone()),
            (false, [], [folder]) => Holds::Below(folder.clone()),
            (false, [], []) => Holds::Nothing,
            // More than one string: the value is worked out again for each,
            // by [`Self::advance`]; for now it is none.
            (false, [_, _, ..], []) => {
                if !self.multi.iter().any(|met| met == name) {
                    self.multi.push(name.to_string());
                }
                Holds::Nothing
            }
            _ => {
                self.lost = true;
                Holds::Lost
            }
        }
    }

    /// `name` is bound in a way the reader does not work out whole. When a
    /// value was already worked out from it in this round, that value is stale
    /// and the round is made again.
    pub(crate) fn mark(&mut self, name: &str) {
        if self.unresolved.insert(name.to_string()) && self.consulted.contains(name) {
            self.changed = true;
        }
    }

    /// Every name is unresolved: nested code binds names that cannot be
    /// listed, or the rounds did not settle.
    pub(crate) fn everything(&mut self) {
        self.everything = true;
    }

    /// Whether the round just made worked a value out from a name that was
    /// marked unresolved after it.
    pub(crate) fn stale(&self) -> bool {
        self.changed
    }

    /// Note the strings again from nothing, keeping what is unresolved.
    pub(crate) fn start_round(&mut self) {
        self.names.clear();
        self.bytes = 0;
        self.evaluations = 0;
        self.consulted.clear();
        self.changed = false;
        self.lost = false;
        self.begin();
    }

    /// Start working a value out: no name that holds more than one string is
    /// read as any of them yet.
    pub(crate) fn begin(&mut self) {
        self.multi.clear();
        self.picks.clear();
    }

    /// Whether the evaluation just made met a name that holds more than one
    /// string and was not read as one of them: its result is not a value.
    pub(crate) fn pending(&self) -> bool {
        self.multi.iter().any(|name| !self.picks.contains_key(name))
    }

    /// Move to the next choice of one string for each name that holds more
    /// than one, the last name first. `false` when every choice has been
    /// made, or when there are more than [`MAX_CHOICES`] of them (or the
    /// piece of code has asked for [`MAX_EVALUATIONS`]), which sets
    /// [`Self::lost`].
    pub(crate) fn advance(&mut self) -> bool {
        if self.multi.is_empty() {
            return false;
        }
        self.evaluations += 1;
        if self.evaluations > MAX_EVALUATIONS {
            self.lost = true;
            return false;
        }
        // A name met for the first time is read as its first string, and
        // the same choice is worked out again.
        let mut met = false;
        for name in &self.multi {
            if !self.picks.contains_key(name) {
                self.picks.insert(name.clone(), 0);
                met = true;
            }
        }
        if met {
            return true;
        }
        let total: usize = self
            .multi
            .iter()
            .map(|name| self.names.get(name).map_or(1, |noted| noted.strings.len()))
            .fold(1, usize::saturating_mul);
        if total > MAX_CHOICES {
            self.lost = true;
            return false;
        }
        for name in self.multi.iter().rev() {
            let count = self.names.get(name).map_or(1, |noted| noted.strings.len());
            if let Some(at) = self.picks.get_mut(name) {
                if *at + 1 < count {
                    *at += 1;
                    return true;
                }
                *at = 0;
            }
        }
        false
    }

    /// Count `count` more paths read out of names: `false` when that is more
    /// than a piece of code may read ([`MAX_EXPANDED`]), which they are not.
    pub(crate) fn spend(&mut self, count: usize) -> bool {
        if self.expanded + count > MAX_EXPANDED {
            return false;
        }
        self.expanded += count;
        true
    }

    /// The paths the code sets `name` to, as noted, without counting them as
    /// read: what [`Collapsed`] keeps once a read of it is past
    /// [`MAX_EXPANDED`]. None for a name that was dropped.
    pub(crate) fn noted(&self, name: &str, code: &str) -> Vec<Arg> {
        self.names
            .get(name)
            .filter(|noted| !noted.dropped)
            .map_or_else(Vec::new, |noted| noted.paths(code))
    }

    /// Every path a read of `name` may be, when the code sets it to
    /// strings.
    pub(crate) fn paths(&mut self, name: &str, code: &str) -> Expansion {
        let Some(noted) = self.names.get(name) else {
            return Expansion::Nothing;
        };
        if noted.dropped {
            return Expansion::Lost;
        }
        let count = noted.strings.len() + noted.folders.len();
        if count == 0 {
            return Expansion::Nothing;
        }
        // Bound another way as well: the name may be a path not known at all,
        // besides the ones noted.
        let unresolved = self.everything || self.unresolved.contains(name);
        let count = count + usize::from(unresolved);
        if self.expanded + count > MAX_EXPANDED {
            return Expansion::Lost;
        }
        self.expanded += count;
        let mut paths = noted.paths(code);
        if unresolved {
            paths.push(Arg::Unknown(shorten(code)));
        }
        Expansion::Paths(paths)
    }
}
