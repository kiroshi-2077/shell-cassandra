// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Where the Python and JavaScript readers put the acts they find.

use super::constants::Collapsed;
use crate::parse::Arg;
use crate::{Act, Reading};

/// A reader that adds the acts it finds to a [`Reading`] and keeps the paths
/// of the words only known when the code runs in a [`Collapsed`].
pub(crate) trait ActSink {
    /// The reading the acts go to, and the paths kept as unknown.
    fn sink(&mut self) -> (&mut Reading, &mut Collapsed);

    /// Add `act`, if there is one, to the reading.
    fn act(&mut self, act: Option<Act>) {
        self.sink().0.acts.extend(act);
    }

    /// Keep the paths of the words a bound made ones only known when the
    /// code runs (see [`Collapsed`]).
    fn keep_collapsed(&mut self, collapsed: Vec<Arg>) {
        let (reading, kept) = self.sink();
        for path in collapsed {
            kept.keep(&mut reading.acts, path);
        }
    }
}
