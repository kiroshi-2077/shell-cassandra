// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The names a Python or JavaScript reader works out once and keeps.
//!
//! Both readers follow what `import` (or `require`) binds, build the dotted
//! name of each node once, and put a name back as its constant only where a
//! file is read. [`NameCache`] holds that, the same for both.

use std::collections::HashMap;

use crate::parse::{Budget, NAMES_KEPT, NAME_ENTRY};

/// The names of a reader's code: what each stands for, and the dotted name of
/// each node, found once.
#[derive(Debug, Default)]
pub(crate) struct NameCache {
    /// What each name an import binds stands for: `rm` from `from os import
    /// remove as rm` is `os.remove`.
    pub(crate) aliases: HashMap<String, String>,
    /// The dotted name of each node, found once: a chain of attributes is
    /// asked for from each node in it, and would be built again each time.
    /// Only filled once the names an import bound are all known.
    names: HashMap<usize, Option<String>>,
    /// The bytes the names in `names` take (see [`NAMES_KEPT`]).
    kept: usize,
    /// Whether the reader is walking the code, and not finding what it binds.
    pub(crate) walking: bool,
    /// Whether a name is put back as its constant. Only where a file is
    /// read: a path the reader cannot name is no more than unknown, and a
    /// delete or a write to it is judged as such.
    pub(crate) constants_on: bool,
}

impl NameCache {
    /// A cache of a reader that starts with the names `aliases` binds.
    pub(crate) fn new(aliases: HashMap<String, String>) -> Self {
        Self {
            aliases,
            ..Self::default()
        }
    }

    /// Bind `name` to `value`. A name already worked out may have been
    /// worked out from what `name` stood for, so a change drops them all.
    pub(crate) fn alias(&mut self, name: String, value: String) {
        if self.aliases.get(&name) != Some(&value) {
            self.forget();
            self.aliases.insert(name, value);
        }
    }

    /// Drop the names worked out.
    pub(crate) fn forget(&mut self) {
        self.names.clear();
        self.kept = 0;
    }

    /// The name kept for a node: `None` when none is, and `Some(None)` when
    /// the node was found to have no name.
    pub(crate) fn known(&self, node: usize) -> Option<&Option<String>> {
        self.names.get(&node)
    }

    /// Keep the name of a node, while the names kept take no more than
    /// [`NAMES_KEPT`] bytes: a name of thousands of bytes read from
    /// each of thousands of nodes would otherwise be held thousands of
    /// times. A name not kept is worked out again where it is asked.
    pub(crate) fn keep(&mut self, budget: &Budget, node: usize, name: Option<&String>) {
        let size = name.map_or(0, String::len) + NAME_ENTRY;
        if self.kept.saturating_add(size) <= NAMES_KEPT {
            self.kept += size;
            budget.names_held(self.kept);
            self.names.insert(node, name.cloned());
        }
    }

    /// Whether names worked out are asked of, and kept in, the cache: while
    /// the reader walks the code, and before it whenever no string is put
    /// back as a constant, which a name worked out may be made of.
    pub(crate) fn walking_or_free(&self) -> bool {
        self.walking || !self.constants_on
    }

    /// Whether a name worked out is kept: never once the code is found too
    /// `deep` to read, since an answer cut short at the depth limit is no
    /// answer for the node.
    pub(crate) fn keeps_names(&self, deep: bool) -> bool {
        self.walking_or_free() && !deep
    }
}
