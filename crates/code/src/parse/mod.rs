//! Bounded tree-sitter parsing, work budgets, and non-recursive AST traversal.

use std::cell::{Cell, RefCell};
use std::ops::ControlFlow;
use std::rc::Rc;

use crate::scan::Scanned;

mod budget;
mod tree;

use self::budget::Kept;
pub use self::budget::{Arg, Budget, MAX_DEPTH, MAX_LEN, MAX_TREE_DEPTH};
#[cfg(feature = "__testing")]
pub(crate) use self::budget::{
    Spent, HANDED_BASE, HANDED_BYTES, LISTED_BASE, LISTED_BYTES, LOGGED_WEIGHT, MAX_QUIET,
    MAX_SELECTED, PIECE, QUIET_IN_ALL, REPORT_BASE, REPORT_BYTES, SELECTED_IN_ALL, TANGLE_BASE,
    TANGLE_RATE, WALK_BASE, WALK_BYTES,
};
#[cfg(not(feature = "__testing"))]
use self::budget::{
    Spent, LOGGED_WEIGHT, MAX_QUIET, MAX_SELECTED, PIECE, QUIET_IN_ALL, REPORT_BYTES,
    SELECTED_IN_ALL, TANGLE_BASE, TANGLE_RATE,
};
pub(crate) use self::budget::{LISTED_WORD, MEASURED_LEN, NAMES_KEPT, NAME_ENTRY};
pub(crate) use self::tree::{chain_end, chain_ends, for_each_node, text, walk, Ancestor};

/// How many of the trees its parses built a [`Budget`] keeps, the last
/// ones, to give again for the same code: a caller asks each question of a
/// piece of code in turn (`read`, then `understand`), and each would parse
/// it again.
const KEPT: usize = 4;

/// What one parse gave.
pub(crate) enum Parsed {
    /// The tree, with no error in it.
    Tree(tree_sitter::Tree),
    /// The grammar met an error in the code: the parse was stopped where the
    /// parser started to recover from it, or its tree holds one. The code is
    /// not read through the error, and does not parse.
    Error,
    /// The parse went past its [`Budget`], or an earlier one of the same
    /// budget did: the code is not read, and is not taken for code that does
    /// not parse (which raises before it runs a thing).
    Stopped,
    /// The grammar gave nothing back.
    Failed,
}

/// Why a scan of code before its parse refuses it (see `scan`).
pub(crate) enum Refusal {
    /// The language refuses it: it is code with an error.
    Error,
    /// The parse would cost more than any count of it sees: it is not read.
    Stopped,
}

/// Parse `code` with `language`, within what is left of `budget`: what the
/// budget kept for the same code, or first without the log, then, unless
/// that read it to its end or met an error, again from its start with the
/// log (see [`MAX_QUIET`]).
///
/// Code longer than [`MAX_LEN`] is not read, and nor is code `scan`
/// refuses: it is not parsed, and is code with an error or code not read,
/// as it says.
pub(crate) fn parse(
    budget: &Budget,
    language: &tree_sitter::Language,
    code: &str,
    scan: impl Fn(&str) -> (Scanned, Option<Refusal>),
) -> Parsed {
    if budget.is_spent() {
        return Parsed::Stopped;
    }
    let kept = budget
        .kept
        .borrow()
        .iter()
        .find(|kept| kept.language == *language && *kept.code == *code)
        .map(|kept| kept.tree.clone());
    if let Some(tree) = kept {
        return tree.map_or(Parsed::Error, Parsed::Tree);
    }
    if code.len() > MAX_LEN {
        budget.stop();
        return Parsed::Stopped;
    }
    let (scanned, refusal) = scan(code);
    budget.scanned(scanned);
    let parsed = match refusal {
        Some(Refusal::Error) => {
            budget.met_error();
            Parsed::Error
        }
        Some(Refusal::Stopped) => {
            budget.stop();
            return Parsed::Stopped;
        }
        None => parse_anew(budget, language, code),
    };
    let tree = match &parsed {
        Parsed::Tree(tree) => Some(tree.clone()),
        Parsed::Error => None,
        Parsed::Stopped | Parsed::Failed => return parsed,
    };
    let mut kept = budget.kept.borrow_mut();
    if kept.len() >= KEPT {
        kept.remove(0);
    }
    kept.push(Kept {
        language: language.clone(),
        code: code.into(),
        tree,
    });
    drop(kept);
    parsed
}

/// Parse `code` with `language` (see [`parse`]), keeping nothing.
fn parse_anew(budget: &Budget, language: &tree_sitter::Language, code: &str) -> Parsed {
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(language).is_err() {
        return Parsed::Failed;
    }
    // Short code may make as few reports without the log as it may make in
    // all, so it costs no more than it would with it; and the budget's
    // reports without the log may be spent.
    let quiet = MAX_QUIET
        .min(code.len() / REPORT_BYTES)
        .min(QUIET_IN_ALL.saturating_sub(budget.spent.get().quiet));
    if quiet > 0 {
        // Without a tree, the run was cut short, or the grammar gave
        // nothing back: either is read again.
        match parse_once(&mut parser, budget, code, Some(quiet)) {
            Parsed::Failed => {}
            done => return done,
        }
        // Read again from the start, not from where the quiet run stopped.
        parser.reset();
    }
    parse_once(&mut parser, budget, code, None)
}

/// What the log of one parse has said so far.
#[derive(Default)]
struct Logged {
    /// Whether the parser started to recover from an error, and whether a
    /// version read the code to its end.
    erred: bool,
    accepted: bool,
    /// The drops and merges left over the code moved through, in
    /// thousandths (see [`TANGLE_RATE`]), the most they came to, and how
    /// far into the code the lexers were when they were last counted.
    level: usize,
    most_level: usize,
    counted_at: usize,
    /// How far the lexers have read: the text handed so far.
    read_to: Rc<Cell<usize>>,
    /// The choices between the trees of two ways (see [`MAX_SELECTED`]).
    selected: usize,
}

impl Logged {
    /// Read one entry of the log of the parser (not of the lexer).
    fn parse_entry(&mut self, message: &str) {
        if message.starts_with("resume version") {
            // tree-sitter writes this when the best version of the parse has
            // met an error (one alone may meet one, and is dropped, where
            // the grammar reads the code two ways): it is about to recover,
            // and every recovery starts here. Once a version has read the
            // code to its end, another that recovers there loses to it.
            self.erred |= !self.accepted;
        } else if message == "accept" {
            self.accepted = true;
        } else if message == "condense" {
            let at = self.read_to.get();
            let moved = at.saturating_sub(self.counted_at);
            self.counted_at = self.counted_at.max(at);
            self.level = self
                .level
                .saturating_sub(moved.saturating_mul(TANGLE_RATE))
                .saturating_add(1024);
            self.most_level = self.most_level.max(self.level);
        } else if message.starts_with("select_") {
            self.selected = self.selected.saturating_add(1);
        }
    }
}

/// Run `parser` over `code` once, within what is left of `budget`: without
/// the log for at most `quiet` reports, stopping at an error, or with it.
/// [`Parsed::Stopped`] when it went past the budget, which is then spent;
/// [`Parsed::Error`] when it met an error, which spends nothing more;
/// [`Parsed::Failed`] when the run gave no tree, a run without the log cut
/// short included.
fn parse_once(
    parser: &mut tree_sitter::Parser,
    budget: &Budget,
    code: &str,
    quiet: Option<usize>,
) -> Parsed {
    let spent = budget.spent.get();
    let logging = quiet.is_none();
    let read_to = Rc::new(Cell::new(0_usize));
    let logged = start_log(parser, spent.level, &read_to, logging);
    let weight = if logging { LOGGED_WEIGHT } else { 1 };
    let bytes = code.as_bytes();
    let handed = Cell::new(spent.handed);
    let over_handed = || handed.get() > budget.handed;
    let selected = spent.selected;
    let over_logged = || {
        let log = logged.borrow();
        log.level > TANGLE_BASE * 1024
            || log.selected > MAX_SELECTED
            || selected.saturating_add(log.selected) > SELECTED_IN_ALL
    };
    let erred = || logged.borrow().erred;
    let mut read = |at: usize, _: tree_sitter::Point| -> &[u8] {
        // Past the budget the text ends here, so a lexer that reads on
        // stops at once, not at the next report.
        if over_handed() {
            handed.set(handed.get().saturating_add(1));
            return &[];
        }
        let stop = (at.saturating_add(PIECE)..=bytes.len())
            .find(|stop| code.is_char_boundary(*stop))
            .unwrap_or(bytes.len());
        let piece = bytes.get(at..stop).unwrap_or_default();
        read_to.set(read_to.get().max(stop));
        handed.set(
            handed
                .get()
                .saturating_add(piece.len().max(1).saturating_mul(weight)),
        );
        piece
    };
    let reports = Cell::new(spent.reports);
    let steps = Cell::new(0_usize);
    let past = Cell::new(false);
    let in_error = Cell::new(false);
    let mut progress = |state: &tree_sitter::ParseState| {
        reports.set(reports.get().saturating_add(1));
        steps.set(steps.get().saturating_add(1));
        if reports.get() > budget.reports || over_handed() || over_logged() {
            past.set(true);
            return ControlFlow::Break(());
        }
        // The flag is on once a recovery left every version in error, which
        // the log sees earlier, as the recovery starts.
        if state.has_error() || erred() {
            in_error.set(true);
            return ControlFlow::Break(());
        }
        // A run without the log stops past its reports.
        if quiet.is_some_and(|quiet| steps.get() > quiet) {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let tree = parser.parse_with_options(&mut read, None, Some(options));
    if logging {
        parser.set_logger(None);
    }
    // A text cut short by the bytes handed may still give a tree, of less
    // than the code.
    let stopped = past.get() || over_handed() || over_logged();
    let ended = Ended {
        reports: reports.get(),
        handed: handed.get(),
        quiet_steps: quiet.map(|_| steps.get()),
        in_error: in_error.get(),
        stopped,
    };
    let log = logged.borrow();
    let parsed = settle(budget, spent, &log, ended, tree);
    drop(log);
    parsed
}

/// Start the parse log for [`parse_once`] when `logging`: the shared record
/// the parser's logger fills in, starting at `level`.
fn start_log(
    parser: &mut tree_sitter::Parser,
    level: usize,
    read_to: &Rc<Cell<usize>>,
    logging: bool,
) -> Rc<RefCell<Logged>> {
    let logged = Rc::new(RefCell::new(Logged {
        erred: false,
        accepted: false,
        level,
        most_level: level,
        counted_at: 0,
        read_to: Rc::clone(read_to),
        selected: 0,
    }));
    if logging {
        let logged = Rc::clone(&logged);
        parser.set_logger(Some(Box::new(move |kind, message: &str| {
            if kind == tree_sitter::LogType::Parse {
                logged.borrow_mut().parse_entry(message);
            }
        })));
    }
    logged
}

/// What one parse of [`parse_once`] counted, once the parser returned.
struct Ended {
    reports: usize,
    handed: usize,
    /// The steps of a run without the log, none for a run with it.
    quiet_steps: Option<usize>,
    in_error: bool,
    stopped: bool,
}

/// Add what a parse spent to the budget and say what it gave.
fn settle(
    budget: &Budget,
    mut spent: Spent,
    log: &Logged,
    ended: Ended,
    tree: Option<tree_sitter::Tree>,
) -> Parsed {
    spent.level = log.level;
    spent.tangled = spent.tangled.max(log.most_level.div_ceil(1024));
    spent.selected = spent.selected.saturating_add(log.selected);
    spent.reports = ended.reports;
    spent.handed = ended.handed;
    if let Some(steps) = ended.quiet_steps {
        spent.quiet = spent.quiet.saturating_add(steps);
    }
    spent.stopped = ended.stopped;
    let parsed = if spent.stopped {
        Parsed::Stopped
    } else if ended.in_error || tree.as_ref().is_some_and(|t| t.root_node().has_error()) {
        spent.errors = spent.errors.saturating_add(1);
        Parsed::Error
    } else {
        tree.map_or(Parsed::Failed, Parsed::Tree)
    };
    budget.spent.set(spent);
    parsed
}
