//! The findings about the line's own limits that the walk says only once.

/// A finding about the line's own limits that the walk says once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notice {
    /// The line has more readings with the values of variables than it makes.
    ValuedReadings,
    /// The line splits a value at an `IFS` only known when it runs.
    UnknownIfs,
    /// The line holds a brace list it does not spell out.
    UnspelledBraces,
    /// The line has a word the guard reads as two.
    TwoWords,
    /// The line has set more `BASH_ENV` files than it reads.
    StartupFiles,
    /// The line defines more than [`MAX_MOVING_FUNCTIONS`] functions that
    /// move the line or redirect their definition.
    ///
    /// [`MAX_MOVING_FUNCTIONS`]: crate::unit::limits::MAX_MOVING_FUNCTIONS
    MovingFunctions,
}

/// The notices the walk has said so far.
#[derive(Debug, Default)]
pub(crate) struct Notices {
    said: Vec<Notice>,
}

impl Notices {
    /// Note that `notice` is said, and tell whether this is the first time:
    /// only then is there something to say.
    pub(crate) fn first(&mut self, notice: Notice) -> bool {
        if self.said.contains(&notice) {
            return false;
        }
        self.said.push(notice);
        true
    }
}
