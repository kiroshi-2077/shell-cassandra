//! Shared state-machine operations for language readers that track imported
//! names, constant strings, and collapsed path expansions (`python` and
//! `javascript`).

use tree_sitter::Node;

use crate::analysis::{
    argument_lists, read_path, shorten, ActSink, Collapsed, Constants, Expansion, NameCache, Parts,
    MAX_ROUNDS,
};
use crate::parse::{self, Arg, Budget, MAX_TREE_DEPTH};
use crate::{Act, Reading};

/// Mutable view of the shared state fields held by a [`TrackedReader`].
pub(crate) struct ReaderCore<'a, 's> {
    pub(crate) src: &'s str,
    pub(crate) budget: &'s Budget,
    pub(crate) right: u16,
    pub(crate) cache: &'a mut NameCache,
    pub(crate) reading: &'a mut Reading,
    pub(crate) collapsed: &'a mut Collapsed,
    pub(crate) constants: &'a mut Constants,
}

impl<'s> ReaderCore<'_, 's> {
    /// Source slice for `node` with the reader's original source lifetime.
    pub(crate) fn text(&self, node: Node<'_>) -> &'s str {
        parse::text(&node, self.src)
    }
}

/// Shared name-resolution, constant-expansion, and program-argv logic for
/// readers with tracked names and constants.
pub(crate) trait TrackedReader<'s>: ActSink {
    /// Tree-sitter node kind for a chained assignment (`assignment` in Python,
    /// `assignment_expression` in JavaScript).
    const ASSIGNMENT_KIND: &'static str;

    /// Borrow the shared state fields of this reader.
    fn core_mut(&mut self) -> ReaderCore<'_, 's>;

    /// Resolve one syntax node to a qualified name without cache or budget
    /// bookkeeping (called by [`Self::qualified`]).
    fn resolve_name(&mut self, node: Node<'_>, level: usize) -> Option<String>;

    /// Evaluate the string/path parts of `nodes` under the current constant
    /// assignment choice (called by [`Self::all_parts`]).
    fn eval_parts(&mut self, nodes: &[Node<'_>]) -> Parts;

    /// Evaluate a literal string node's value (called by [`Self::word`]).
    fn eval_value(&mut self, node: Node<'_>) -> Option<String>;

    /// The name a chain of assignments (`a = b = c`) ends in, from its first
    /// assignment, `level` deep: each assignment in it is a level, and each is
    /// given the name the chain ends in. Followed in one loop so long chains
    /// do not re-walk their tail at every link.
    fn qualified_chain(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        let mut links = Vec::new();
        let mut value = node;
        let mut level = level;
        let name = loop {
            if value.kind() != Self::ASSIGNMENT_KIND {
                break self.qualified(value, level);
            }
            let core = self.core_mut();
            if level > MAX_TREE_DEPTH {
                core.reading.deep = true;
                return None;
            }
            if core.cache.walking_or_free() && value.id() != node.id() {
                if let Some(known) = core.cache.known(value.id()) {
                    break known.clone();
                }
            }
            links.push(value.id());
            if !core.budget.walk(1) {
                return None;
            }
            value = value.child_by_field_id(core.right)?;
            level += 1;
        };
        let core = self.core_mut();
        if core.cache.keeps_names(core.reading.deep) {
            for link in links.into_iter().skip(1) {
                core.cache.keep(core.budget, link, name.as_ref());
            }
        }
        name
    }

    /// The dotted name `node` stands for once bound aliases are resolved,
    /// charging budget and memoizing results in [`NameCache`].
    fn qualified(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        {
            let core = self.core_mut();
            // Each name worked out is a unit of the reader's own work.
            if !core.budget.walk(1) {
                return None;
            }
            // Code found too deep to read is read no further during pre-walk
            // passes so each deep chain is reported once.
            if core.reading.deep && !core.cache.walking {
                return None;
            }
            if level > MAX_TREE_DEPTH {
                core.reading.deep = true;
                return None;
            }
            if core.cache.walking_or_free() {
                if let Some(known) = core.cache.known(node.id()) {
                    return known.clone();
                }
            }
        }
        let name = self.resolve_name(node, level);
        let core = self.core_mut();
        // Charge name bytes on non-identifier expressions so long names copied
        // along chains count toward the walk budget.
        if node.kind() != "identifier"
            && !core.budget.walk_name(name.as_ref().map_or(0, String::len))
        {
            return None;
        }
        if core.cache.keeps_names(core.reading.deep) {
            core.cache.keep(core.budget, node.id(), name.as_ref());
        }
        name
    }

    /// Evaluate `nodes` once for each choice of string for every tracked name
    /// in it that holds more than one value.
    fn all_parts(&mut self, nodes: &[Node<'_>]) -> Vec<Parts> {
        self.core_mut().constants.begin();
        let mut found: Vec<Parts> = Vec::new();
        loop {
            let parts = self.eval_parts(nodes);
            let core = self.core_mut();
            let seen = found
                .iter()
                .any(|other| other.text == parts.text && other.whole == parts.whole);
            if !core.constants.pending() && !seen {
                found.push(parts);
            }
            if !core.constants.advance() {
                break;
            }
        }
        self.core_mut().constants.begin();
        if found.is_empty() {
            found.push(Parts::unknown());
        }
        found
    }

    /// Resolve the paths `nodes` may name for a file read: each string a name
    /// is set to, the known folder prefix when the rest is dynamic, and an
    /// `Unread` fallback when a bound collapses the expansion.
    fn read_nodes(&mut self, nodes: &[Node<'_>]) -> Vec<Arg> {
        let Some(first) = nodes.first().copied() else {
            return Vec::new();
        };
        let text = self.core_mut().text(first);
        if let [node] = nodes {
            if node.kind() == "identifier" {
                let core = self.core_mut();
                match core.constants.paths(text, text) {
                    Expansion::Paths(paths) => return paths,
                    Expansion::Lost => {
                        core.reading.unread(text);
                        core.collapsed
                            .keep_name(&mut core.reading.acts, core.constants, text);
                        return Vec::new();
                    }
                    Expansion::Nothing => {}
                }
            }
        }
        {
            let core = self.core_mut();
            core.cache.constants_on = true;
            core.constants.lost = false;
        }
        let all = self.all_parts(nodes);
        let core = self.core_mut();
        core.cache.constants_on = false;
        let mut args: Vec<Arg> = Vec::new();
        for parts in all {
            let arg = read_path(parts, text);
            if !args.contains(&arg) {
                args.push(arg);
            }
        }
        if !core.constants.spend(args.len()) {
            core.constants.lost = true;
            let collapsed = std::mem::take(&mut args);
            self.keep_collapsed(collapsed);
        }
        let core = self.core_mut();
        if std::mem::take(&mut core.constants.lost) {
            core.reading.unread(text);
        }
        args
    }

    /// An argument of a program as the strings it may be: a literal string as
    /// written, or else each expanded path/string or an unknown word.
    fn word(&mut self, node: Node<'_>) -> Vec<Arg> {
        if node.kind() == "string" {
            if let Some(text) = self.eval_value(node) {
                return vec![Arg::Known(text)];
            }
        }
        let choices = self.read_nodes(&[node]);
        if choices.is_empty() {
            let text = self.core_mut().text(node);
            vec![Arg::Unknown(shorten(text))]
        } else {
            choices
        }
    }

    /// Emit an [`Act::Program`] for each argument-list combination in `words`.
    fn programs(&mut self, words: Vec<Vec<Arg>>) {
        let mut collapsed = Vec::new();
        let lists = argument_lists(words, self.core_mut().budget, &mut collapsed);
        self.keep_collapsed(collapsed);
        let reading = self.core_mut().reading;
        for list in lists {
            reading.acts.push(Act::Program(list));
        }
    }

    /// Run `note_round` until constant values settle or [`MAX_ROUNDS`] is
    /// reached (at which point every remaining name is marked unresolved).
    fn run_constant_rounds(&mut self, mut note_round: impl FnMut(&mut Self)) {
        let mut round = 0;
        loop {
            {
                let constants = self.core_mut().constants;
                if round == MAX_ROUNDS {
                    constants.everything();
                }
                constants.start_round();
            }
            note_round(self);
            if !self.core_mut().constants.stale() || round == MAX_ROUNDS {
                break;
            }
            round += 1;
        }
    }
}
