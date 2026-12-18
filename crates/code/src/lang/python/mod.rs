// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Inline Python: the calls that delete, write, move and run, with the
//! paths they name, found with tree-sitter-python.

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
mod encoding;
mod environment;
mod imports;
mod kinds;
mod methods;
mod tables;
mod values;
mod walk;

use self::args::Args;

pub(crate) use self::encoding::declares_other_encoding;

pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    // CPython turns CRLF and a lone CR into a newline before it reads code
    // (`translate_newlines`); tree-sitter-python does not, so a comment that
    // ends at a CR would swallow the code after it.
    let translated = translate_newlines(code);
    let code = translated.as_ref();
    // Code with an error is not read through it, and code whose parse is
    // stopped is not read.
    let Parsed::Tree(tree) = parse(budget, code) else {
        return Reading::only_unread(code);
    };
    let mut reader = Reader::new(code, budget, HashMap::new(), HashSet::new(), 0);
    let root = tree.root_node();
    reader.collect_imports(root);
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
    matches!(parse(budget, &translate_newlines(code)), Parsed::Tree(_))
}

/// Parse `code` as Python, within what is left of `budget`. Code whose
/// brackets nest deeper than [`MAX_TREE_DEPTH`], or with more than
/// [`scan::MAX_ODD_SPACES`] spaces of [`scan::odd_space`] outside its
/// strings and comments, is not read; and code with a backtick outside them,
/// or more than [`scan::MAX_STARS_AFTER_OPERATORS`] stars where Python allows
/// none (see [`scan::python`]), is not parsed: Python refuses it, and it is
/// code that does not parse.
pub(crate) fn parse(budget: &Budget, code: &str) -> Parsed {
    parse::parse(budget, &tree_sitter_python::LANGUAGE.into(), code, |code| {
        let scanned = scan::python(code);
        // What Python itself refuses is code that does not parse, before
        // anything else past a bound.
        let refusal = if scanned.backticks > 0 || scanned.marks > scan::MAX_STARS_AFTER_OPERATORS {
            Some(Refusal::Error)
        } else if scanned.depth > MAX_TREE_DEPTH
            || scanned.raw_depth > scan::MAX_RAW_DEPTH
            || scanned.raw_marks > scan::MAX_RAW_STARS
            || scanned.odd > scan::MAX_ODD_SPACES
        {
            Some(Refusal::Stopped)
        } else {
            None
        };
        (scanned, refusal)
    })
}

/// `code` with CRLF and a lone CR read as a newline, as Python itself does.
pub(crate) fn translate_newlines(code: &str) -> Cow<'_, str> {
    if !code.contains('\r') {
        return Cow::Borrowed(code);
    }
    Cow::Owned(code.replace("\r\n", "\n").replace('\r', "\n"))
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
    /// The modules `import` and `__import__` bound, by their real names: a
    /// module reaches the modules it imported, so one handed on as a value
    /// can be used under a name the reader does not follow.
    modules: HashSet<String>,
    reading: Reading,
    /// The paths of the words a bound made ones only known when the code
    /// runs, kept as paths handed to a call it does not know.
    collapsed: Collapsed,
    /// How many pieces of literal code (`exec("…")`) this code is inside.
    nesting: usize,
    /// Whether literal code given to `exec` or `eval` in this code, or in
    /// code inside it, binds or uses a name the reader follows.
    shared: bool,
    /// The strings each name is set to in the code, as the reader knows
    /// them.
    constants: Constants,
    /// What the names the code sets to an archive or a config parser stand
    /// for (`TAR`, `ZIP`, `CONFIG`, or more than one): a method call on one
    /// of them reads a file.
    objects: HashMap<String, u8>,
    /// Every name the code binds itself (set, looped over, a parameter, a
    /// function, a class, `as`): a call on one is a method of a value, not a
    /// function of a module.
    bound: HashSet<String>,
    /// The names the code defines as something to call: a function, a class,
    /// or a name set to a `lambda`. Their own calls are read where written.
    callables: HashSet<String>,
    /// The names of the functions the code defines, which a method call on a
    /// value of its own may be (`obj.run()` with a `def run`).
    methods: HashSet<String>,
}

impl ActSink for Reader<'_> {
    fn sink(&mut self) -> (&mut Reading, &mut Collapsed) {
        (&mut self.reading, &mut self.collapsed)
    }
}

impl<'s> TrackedReader<'s> for Reader<'s> {
    const ASSIGNMENT_KIND: &'static str = "assignment";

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
        self.joined(String::new(), nodes, 0)
    }

    fn eval_value(&mut self, node: Node<'_>) -> Option<String> {
        self.value(node, 0)
    }
}

impl PathArgs<Args<'_>> for Reader<'_> {
    fn path_target(&mut self, args: &Args<'_>, at: usize, names: &[&str]) -> Option<Arg> {
        self.target(args, at, names)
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
            right: tree_sitter::Language::from(tree_sitter_python::LANGUAGE)
                .field_id_for_name("right")
                .map_or(0, u16::from),
            cache: NameCache::new(aliases),
            modules,
            reading: Reading::default(),
            collapsed: Collapsed::default(),
            nesting,
            shared: false,
            constants: Constants::default(),
            objects: HashMap::new(),
            bound: HashSet::new(),
            callables: HashSet::new(),
            methods: HashSet::new(),
        }
    }
}
