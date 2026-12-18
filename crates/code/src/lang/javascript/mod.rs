// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Inline JavaScript (Node, Bun, Deno): the calls that delete, write, move
//! and run, with the paths they name, found with tree-sitter-javascript.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::analysis::{
    ActSink, Collapsed, Constants, NameCache, Parts, PathArgs, ReaderCore, TrackedReader,
};
use crate::parse::{self, Arg, Budget, Parsed, Refusal, MAX_TREE_DEPTH};
use crate::scan;
use crate::Reading;

mod args;
mod calls;
mod constants;
mod environment;
mod imports;
mod kinds;
mod methods;
mod tables;
mod values;
mod walk;

use self::args::Args;

pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    let ended = end_hashbang(code);
    let code = ended.as_ref();
    // Code with an error is not read through it, and code whose parse is
    // stopped is not read.
    let Parsed::Tree(tree) = parse(budget, code) else {
        return Reading::only_unread(code);
    };
    let mut reader = Reader::new(code, budget, HashMap::new(), HashSet::new(), 0);
    let root = tree.root_node();
    reader.collect_aliases(root);
    reader.walk_all(root);
    // Code inside it whose parse was stopped is not read, wherever the
    // reader met it.
    reader.reading.unread_if_stopped(budget, code);
    reader.reading
}

/// Whether `code` parses whole, read as [`read`] reads it.
///
/// Code whose parse is stopped (see [`Budget`]) is not said to parse.
pub(super) fn parses(code: &str, budget: &Budget) -> bool {
    matches!(parse(budget, &end_hashbang(code)), Parsed::Tree(_))
}

/// Parse `code` as JavaScript, within what is left of `budget`. Code whose
/// brackets and templates nest deeper than [`MAX_TREE_DEPTH`] (as the text is
/// read, or on its bytes alone),
/// with more than [`scan::MAX_AWAITED_SLASHES`] `await`s before a `/` (see
/// [`scan::javascript`]), or with more than [`scan::MAX_ODD_SPACES`] spaces
/// of [`scan::odd_space`] outside its strings and comments, is not read.
pub(crate) fn parse(budget: &Budget, code: &str) -> Parsed {
    parse::parse(
        budget,
        &tree_sitter_javascript::LANGUAGE.into(),
        code,
        |code| {
            let scanned = scan::javascript(code);
            let refused = scanned.depth > MAX_TREE_DEPTH
                || scanned.raw_depth > scan::MAX_RAW_DEPTH
                || scanned.marks > scan::MAX_AWAITED_SLASHES
                || scanned.odd > scan::MAX_ODD_SPACES
                || scanned.classed > 0;
            (scanned, refused.then_some(Refusal::Stopped))
        },
    )
}

/// `code` with the line a hashbang (`#!…`) starts ended as JavaScript ends
/// it: at any line terminator, which is `\r`, U+2028 and U+2029 as well as
/// `\n`. tree-sitter-javascript ends it at `\n` only, so the code after
/// another terminator would be read as part of the comment, and not read.
pub(crate) fn end_hashbang(code: &str) -> Cow<'_, str> {
    if !code.starts_with("#!") {
        return Cow::Borrowed(code);
    }
    let Some((at, terminator)) = code
        .char_indices()
        .find(|(_, c)| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
    else {
        return Cow::Borrowed(code);
    };
    if terminator == '\n' {
        return Cow::Borrowed(code);
    }
    let mut ended = String::with_capacity(code.len());
    ended.push_str(&code[..at]);
    ended.push('\n');
    ended.push_str(&code[at + terminator.len_utf8()..]);
    Cow::Owned(ended)
}

struct Reader<'s> {
    src: &'s str,
    /// The work the parses of the call that reads this code may do, shared
    /// with the readers of the code inside it.
    budget: &'s Budget,
    /// The grammar's id of the field `right`, the value of an assignment.
    right: u16,
    /// What the names the code binds stand for, and the names worked out.
    cache: NameCache,
    /// The modules `require` and `import` named: an object that holds the
    /// calls the reader looks for, which handed on as a value may come back
    /// under a name it does not follow.
    modules: HashSet<String>,
    reading: Reading,
    /// The paths of the words a bound made ones only known when the code
    /// runs, kept as paths handed to a call it does not know.
    collapsed: Collapsed,
    /// How many pieces of literal code (`eval("…")`) this code is inside.
    nesting: usize,
    /// Whether literal code given to `eval` in this code, or in code inside
    /// it, binds or uses a name the reader follows.
    shared: bool,
    /// The strings each name is set to in the code, as the reader knows
    /// them.
    constants: Constants,
    /// Every name the code binds itself (set, looped over, a parameter, a
    /// function, a class, a `catch`): a call on one is a method of a value,
    /// not a function of a module.
    bound: HashSet<String>,
    /// The names the code defines as something to call: a function, a class,
    /// or a name set to an arrow function. Their own calls are read where
    /// written.
    callables: HashSet<String>,
    /// The names of the methods and functions the code defines, which a
    /// method call on a value of its own may be (`obj.run()` with a `run() {}`).
    methods: HashSet<String>,
}

impl ActSink for Reader<'_> {
    fn sink(&mut self) -> (&mut Reading, &mut Collapsed) {
        (&mut self.reading, &mut self.collapsed)
    }
}

impl<'s> TrackedReader<'s> for Reader<'s> {
    const ASSIGNMENT_KIND: &'static str = "assignment_expression";

    fn core_mut(&mut self) -> ReaderCore<'_, 's> {
        ReaderCore {
            src: self.src,
            budget: self.budget,
            right: self.right,
            cache: &mut self.cache,
            reading: &mut self.reading,
            collapsed: &mut self.collapsed,
            constants: &mut self.constants,
        }
    }

    fn resolve_name(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        self.name(node, level)
    }

    fn eval_parts(&mut self, nodes: &[Node<'_>]) -> Parts {
        nodes
            .first()
            .map_or_else(Parts::unknown, |&node| self.parts(node, 0))
    }

    fn eval_value(&mut self, node: Node<'_>) -> Option<String> {
        self.value(node, 0)
    }
}

impl PathArgs<Args<'_>> for Reader<'_> {
    fn path_target(&mut self, args: &Args<'_>, at: usize, _names: &[&str]) -> Option<Arg> {
        self.target(args, at)
    }
}

impl<'s> Reader<'s> {
    fn new(
        src: &'s str,
        budget: &'s Budget,
        aliases: HashMap<String, String>,
        modules: HashSet<String>,
        nesting: usize,
    ) -> Self {
        Self {
            src,
            budget,
            right: tree_sitter::Language::from(tree_sitter_javascript::LANGUAGE)
                .field_id_for_name("right")
                .map_or(0, u16::from),
            cache: NameCache::new(aliases),
            modules,
            reading: Reading::default(),
            collapsed: Collapsed::default(),
            nesting,
            shared: false,
            constants: Constants::default(),
            bound: HashSet::new(),
            callables: HashSet::new(),
            methods: HashSet::new(),
        }
    }
}
