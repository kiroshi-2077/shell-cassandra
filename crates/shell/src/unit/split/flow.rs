//! The walk of lists and pipes: where a list starts and ends, what `&&`, `||`
//! and `;` carry, and what a line that exits leaves behind.

use std::ops::Range;

use super::{Exit, Link, List, Split};
use crate::unit::locations::moves_to;

impl Split {
    /// Begin a list of commands joined by `&&` or `||`; [`Self::list_end`]
    /// ends it. When [`Self::list_head`] said it is the left side of the
    /// list being read, it is part of that one's chain.
    pub(crate) fn list_start(&mut self) -> List {
        let outer = if std::mem::take(&mut self.lists.joins) {
            None
        } else {
            Some(std::mem::take(&mut self.lists.chain))
        };
        List {
            moves: self.cds.in_shell,
            places: self.places(),
            outer,
        }
    }

    /// Say whether the next list read, the left side of the one being read,
    /// is a list itself (`a && b && c` is `(a && b) && c`): it is then part
    /// of the same chain, whose commands it runs first.
    pub(crate) fn list_head(&mut self, head: bool) {
        self.lists.joins = head;
    }

    /// End `list`: the line may now be in any folder the list may have
    /// stopped in (see [`Chain::stops`]), unless the list is the left side
    /// of another, which says so when it ends.
    pub(crate) fn list_end(&mut self, list: List) {
        if let Some(outer) = list.outer {
            self.add_stops();
            self.lists.chain = outer;
        }
    }

    /// An `||` in `list`: its right side runs only when the left failed, so
    /// a `cd` on the left may not have moved the line, and the line may be
    /// where the list began or in any folder it may have stopped in. A plain
    /// `cd` just before it that failed is when it runs (see
    /// [`Locations::stayed`]).
    pub(crate) fn list_or(&mut self, list: &List) {
        self.locations.last_cd_stayed.clear();
        self.lists.chain.or = true;
        if self.cds.in_shell != list.moves {
            self.locations.maybe_moved = true;
            self.lists.chain.stops.extend(list.places.iter().cloned());
        }
        self.add_stops();
    }

    /// The right side of the `||` about to be read ends the shell (`cd s ||
    /// exit`): the rest of the line runs only when the left side did not
    /// fail, so a plain `cd` that ends it ran (none of the folders it may
    /// have stayed in, see [`Locations::stayed`]), and so did every right side
    /// of
    /// `&&` in it (none of the folders it may have stopped in, see
    /// [`Chain`]). Note where the line is then, before [`Self::list_or`] says
    /// the left side may have failed, which only the right side reads;
    /// [`Self::exited`] puts it back when that side ends.
    pub(crate) fn exits_after(&self) -> Exit {
        let mut stayed = self.locations.stayed.clone();
        stayed.retain(|folder| !self.locations.last_cd_stayed.contains(folder));
        Exit {
            dir: self.locations.dir.clone(),
            dir_code: self.locations.dir_holds_code,
            drive: self.cmd.current,
            drive_guess: self.cmd.guess,
            maybe_moved: self.locations.maybe_moved,
            elsewhere: self.locations.elsewhere.clone(),
            stayed,
        }
    }

    /// The right side of `||` that ended the shell has been read: put the
    /// line back where [`Self::exits_after`] noted it, for what comes after.
    /// The `cd`s read since still count as read (see [`Cds::in_shell`]), which
    /// only makes a later action less certain of where it runs.
    pub(crate) fn exited(&mut self, exit: Exit) {
        self.locations.dir = exit.dir;
        self.locations.dir_holds_code = exit.dir_code;
        self.cmd.current = exit.drive;
        self.cmd.guess = exit.drive_guess;
        self.locations.maybe_moved = exit.maybe_moved;
        self.locations.elsewhere = exit.elsewhere;
        self.locations.stayed = exit.stayed;
        self.locations.last_cd_stayed.clear();
        self.lists.chain.stops.clear();
        self.lists.chain.stayed.clear();
    }

    /// A statement the walk reads begins, or one that negates what it runs
    /// (`! cd s`, `-not (Set-Location s)`) ends: the right side of an `&&`
    /// after it runs when that statement succeeded, which says nothing of a
    /// plain `cd` before it (`cd s; [ -d b ] && rm -rf ../x`), so it is
    /// judged from the folders that `cd` may have stayed in too (see
    /// [`Self::link_start`]).
    pub(crate) fn statement(&mut self) {
        self.locations.last_cd_stayed.clear();
    }

    /// Begin a right side of `&&` or `||` in a list; [`Self::link_end`] ends
    /// it. It may not run, so it is a branch. After `&&` it runs only when
    /// the left side did, so the folders a plain `cd` that ends the left side
    /// stayed in when it failed are left for after the list (see
    /// [`Chain::stayed`]).
    pub(crate) fn link_start(&mut self) -> Link {
        let held = std::mem::take(&mut self.locations.last_cd_stayed);
        let after_cd = !held.is_empty();
        if after_cd {
            self.locations
                .stayed
                .retain(|folder| !held.contains(folder));
            self.lists.chain.stayed.extend(held);
        }
        self.depth.branches += 1;
        self.depth.links += 1;
        Link {
            moves: self.cds.in_shell,
            places: self.places(),
            after_cd,
        }
    }

    /// End `link`, a right side of `list`: when it moved the line, it may
    /// not have run, so the list may have stopped where the line was before
    /// it, or where the list began, if the left side did not move it. After
    /// a plain `cd` that may have failed it does not run only when that `cd`
    /// failed, which leaves the line where it stayed ([`Chain::stayed`]), so
    /// not where the `cd` went: `cd a && cd ..` ends where it began. A
    /// command later in the list runs only when this side did, so these are
    /// left for after the list (see [`Chain::stops`]): a chain of `n` `cd`s
    /// leaves the line in at most `n + 1` folders.
    pub(crate) fn link_end(&mut self, list: &List, link: Link) {
        self.depth.branches -= 1;
        self.depth.links -= 1;
        if self.cds.in_shell != link.moves {
            self.locations.maybe_moved = true;
            if !link.after_cd {
                self.lists.chain.stops.extend(link.places);
            }
            self.lists.chain.stops.extend(list.places.iter().cloned());
            if self.lists.chain.or {
                self.add_stops();
            }
        }
    }

    /// Say the line may be in any folder the list being read may have
    /// stopped in (see [`Chain::stops`]).
    fn add_stops(&mut self) {
        let stops = std::mem::take(&mut self.lists.chain.stops);
        if !stops.is_empty() {
            let mut folders = std::mem::take(&mut self.locations.elsewhere);
            folders.extend(stops);
            self.set_elsewhere(folders);
        }
        let stayed = std::mem::take(&mut self.lists.chain.stayed);
        if !stayed.is_empty() {
            let mut folders = std::mem::take(&mut self.locations.stayed);
            folders.extend(stayed);
            self.set_stayed(folders);
        }
    }

    /// How many `cd`s this shell has run so far, for
    /// [`Self::opens_before`]: a subshell
    /// gives the count back, as it does the directory, so a `cd` in one has
    /// not moved the line.
    pub(crate) fn moves_so_far(&self) -> usize {
        self.cds.in_shell
    }

    /// How many `cd`s the walk has read, in a subshell or not, for
    /// [`Self::opens_before`].
    pub(crate) fn moved_so_far(&self) -> usize {
        self.cds.all
    }

    /// Whether any of `units` moves the line (`cd`, `pushd`, `Set-Location`).
    pub(crate) fn moves_in(&self, units: Range<usize>) -> bool {
        self.output
            .units
            .get(units)
            .into_iter()
            .flatten()
            .any(|unit| moves_to(unit).is_some())
    }
}
