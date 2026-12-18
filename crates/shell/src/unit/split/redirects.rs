// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! File operations from redirects and the bindings of shell loops.

use super::{Binding, Read, Split};
use crate::unit::{Arg, Write};
use crate::Shell;

impl Split {
    /// Add a redirect's write, made where the line has moved to, or from
    /// where the unit it is on started (see [`Self::open_from`]).
    pub(crate) fn write(&mut self, shell: Shell, target: Arg) {
        let hidden = self.hidden();
        for (dir, possible) in self.redirect_dirs() {
            if self.depth.bodies > 0 {
                self.bodies.write_in_body.push(self.output.writes.len());
            }
            self.output.writes.push(Write {
                shell,
                target: target.clone(),
                dir,
                hidden,
                possible,
            });
        }
    }

    /// Record a `for` loop over `words` whose body, the units and the
    /// redirects from `start` on, does not set `variable`.
    pub(crate) fn bind(&mut self, variable: &str, words: Vec<String>, start: (usize, usize)) {
        self.output.bindings.push(Binding {
            variable: variable.to_string(),
            words,
            ifs: self.variables.values.splits(),
            units: start.0..self.output.units.len(),
            reads: start.1..self.output.reads.len(),
        });
    }

    /// Add a redirect's read, made where the line has moved to, or from
    /// where the unit it is on started (see [`Self::open_from`]).
    pub(crate) fn read(&mut self, shell: Shell, target: Arg) {
        let hidden = self.hidden();
        for (dir, _) in self.redirect_dirs() {
            if self.depth.bodies > 0 {
                self.bodies.read_in_body.push(self.output.reads.len());
            }
            self.output.reads.push(Read {
                shell,
                target: target.clone(),
                dir,
                hidden,
            });
        }
    }
}
