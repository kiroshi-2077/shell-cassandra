// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Splitting a PowerShell line with tree-sitter-powershell, PowerShell's
//! aliases, and how a cmdlet's parameters are read.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use tree_sitter::Node;

mod aliases;
mod aliasing;
mod blocks;
mod commands;
mod defaults;
mod dotnet;
mod elements;
mod jobs;
mod kinds;
mod listings;
mod locations;
pub(crate) mod native;
mod numbers;
mod operators;
mod params;
mod quoting;
mod readings;
mod redirects;
mod session;
mod set_variables;
mod spelling;
mod variables;
mod verbs;
mod words;

use self::dotnet::has_dotnet_effect;
pub(crate) use self::locations::{location_binds, made_drive, names_location, LOCATION};
pub(crate) use self::params::{
    Param, Params, CLEAR_CONTENT, EXPORT_CLIXML, EXPORT_CSV, FOREACH_OBJECT, NEW_ITEM, OUT_FILE,
    SET_ACL, SET_CONTENT, TEE_OBJECT,
};
use self::quoting::{quoted_arguments, variable_paths};
use self::redirects::Redirects;
pub(crate) use self::verbs::is_cmdlet;
use self::words::unescape;

pub(crate) use aliases::Aliases;
pub(crate) use defaults::Defaults;

use crate::unit::{self, Arg, Split, Stage, Unit};
use crate::{Problem, Shell};

use self::operators::refused_input;
pub(crate) use self::set_variables::{variable_name, variables, variables_set};

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    let language = tree_sitter_powershell::LANGUAGE.into();
    // A space, quote or dash PowerShell reads as an ASCII one is written as
    // that one, which is all the grammar knows.
    let ascii = spelling::ascii(text);
    // A number's letters in any case (`1MB`), which the grammar reads only
    // in lower case.
    let lowered = numbers::lower(ascii.as_ref());
    let text = lowered.as_ref();
    let Some(first) = unit::parse_unreported(split, text, &language, unit::Recovery::Counted)
    else {
        return;
    };
    // Where the quotes put around a variable that is a path are.
    let mut quoted = Vec::new();
    // A line the grammar cannot read stays unreadable, whatever else is found
    // in it. When it holds a word that is a variable and a path
    // (`$HOME\.ssh\id_rsa`), which the grammar fails on, it is also read again
    // with those words quoted, so the rules see the paths.
    let fixed;
    let (text, tree) = if first.root_node().has_error() {
        if let Cow::Owned(rewritten) = variable_paths(text, Some(&mut quoted)) {
            fixed = rewritten;
            let Some(again) =
                unit::parse_unreported(split, &fixed, &language, unit::Recovery::Counted)
            else {
                return;
            };
            if again.root_node().has_error() || !quoted_arguments(&again, &quoted) {
                unit::not_read_in_full(split);
            }
            (fixed.as_str(), again)
        } else {
            unit::not_read_in_full(split);
            (text, first)
        }
    } else {
        (text, first)
    };
    walk(split, text, &tree, depth);
}

/// Walk `tree`, the grammar's reading of `text`, into `split`.
fn walk(split: &mut Split, text: &str, tree: &tree_sitter::Tree, depth: usize) {
    // `sort < x.txt`, `python 0<&3`: PowerShell reserves `<` and refuses
    // the whole line, which the grammar reads as a redirect or a word.
    if refused_input(tree.root_node(), text).is_some() {
        split.problem(Problem::Opaque);
    }
    // `$env:TEMP = $HOME`: a variable the line sets no longer names its
    // usual place.
    let mut names = Vec::new();
    unit::for_each_node(tree.root_node(), |node| {
        if node.kind() == kinds::ASSIGNMENT_EXPRESSION {
            if let Some(left) = node.named_child(0) {
                let left = unit::text(&left, text).trim();
                let name = left
                    .strip_prefix("${")
                    .and_then(|rest| rest.strip_suffix('}'))
                    .or_else(|| left.strip_prefix('$'))
                    .unwrap_or(left);
                names.push(name.to_string());
            }
        }
    });
    for name in names {
        split.reassign(&name);
    }
    // `foreach ($c in …)`: the variable holds one item of what it walks.
    unit::for_each_node(tree.root_node(), |node| {
        if node.kind() == kinds::FOREACH_STATEMENT {
            let mut cursor = node.walk();
            let variable = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == kinds::VARIABLE);
            if let Some(variable) = variable {
                let name = unit::text(&variable, text).trim();
                let name = name
                    .strip_prefix("${")
                    .and_then(|rest| rest.strip_suffix('}'))
                    .or_else(|| name.strip_prefix('$'))
                    .unwrap_or(name);
                split.loop_variable(name);
            }
        }
    });
    let mut walker = Walker {
        source: text,
        depth,
        split,
        item: None,
        holds: HashSet::new(),
        variables: variables::Variables::read(tree.root_node(), text),
        streams: HashSet::new(),
        env_location: false,
        variable_location: false,
        hooks_named: HashMap::new(),
        roots: HashMap::new(),
    };
    walker.mark_listings(tree.root_node());
    walker.define(tree.root_node());
    walker.session_changes(tree.root_node());
    walker.read_defaults(tree.root_node());
    walker.walk(tree.root_node(), None, 0);
}

/// The cmdlets that register a script block to run when an event happens:
/// the block is read where it is written, and runs later.
const EVENTS: [&str; 4] = [
    "register-engineevent",
    "register-objectevent",
    "register-wmievent",
    "register-cimindicationevent",
];

/// Whether `node` is a script block written out, however it is wrapped by
/// the grammar (`{ … }` is an array of one unary expression of the block).
fn is_script_block(node: Node<'_>) -> bool {
    let mut node = node;
    loop {
        match node.kind() {
            kinds::SCRIPT_BLOCK_EXPRESSION => return true,
            kinds::ARRAY_LITERAL_EXPRESSION | kinds::UNARY_EXPRESSION
                if node.named_child_count() == 1 =>
            {
                match node.named_child(0) {
                    Some(only) => node = only,
                    None => return false,
                }
            }
            _ => return false,
        }
    }
}

/// Whether a command's name is a script block written out (`& { … }`,
/// `. ({ … })`), however the grammar wraps it: its commands are read where
/// they stand.
fn names_block(node: Node<'_>) -> bool {
    let mut node = node;
    loop {
        if node.kind() == kinds::SCRIPT_BLOCK_EXPRESSION {
            return true;
        }
        if node.named_child_count() != 1 {
            return false;
        }
        match node.named_child(0) {
            Some(only) => node = only,
            None => return false,
        }
    }
}

/// Whether `node` is a splat (`@args`), however the grammar wraps it.
fn is_splat(node: Node<'_>, source: &str) -> bool {
    let mut node = node;
    loop {
        match node.kind() {
            kinds::VARIABLE => return unit::text(&node, source).starts_with('@'),
            kinds::ARRAY_LITERAL_EXPRESSION | kinds::UNARY_EXPRESSION
                if node.named_child_count() == 1 =>
            {
                match node.named_child(0) {
                    Some(only) => node = only,
                    None => return false,
                }
            }
            _ => return false,
        }
    }
}

/// The cmdlet an alias stands for, in lower case; any other name as given.
pub(crate) fn canonical(name: &str) -> &str {
    match name {
        "rm" | "ri" | "del" | "erase" | "rd" | "rmdir" => "remove-item",
        "cp" | "copy" | "cpi" => "copy-item",
        "ren" | "rni" => "rename-item",
        "si" => "set-item",
        "cli" => "clear-item",
        "clp" => "clear-itemproperty",
        "rnp" => "rename-itemproperty",
        "cpp" => "copy-itemproperty",
        "mp" => "move-itemproperty",
        "mv" | "move" | "mi" => "move-item",
        "sc" => "set-content",
        "ni" => "new-item",
        "ndr" | "mount" => "new-psdrive",
        "sp" => "set-itemproperty",
        "rp" => "remove-itemproperty",
        "ac" => "add-content",
        "epcsv" => "export-csv",
        "clc" => "clear-content",
        "gci" | "ls" | "dir" => "get-childitem",
        "gi" => "get-item",
        "iwr" | "curl" | "wget" => "invoke-webrequest",
        "irm" => "invoke-restmethod",
        "iex" => "invoke-expression",
        "icm" => "invoke-command",
        "sajb" => "start-job",
        "sbp" => "set-psbreakpoint",
        "start" | "saps" => "start-process",
        "kill" | "spps" => "stop-process",
        "gps" | "ps" => "get-process",
        "sal" => "set-alias",
        "nal" => "new-alias",
        "ipal" => "import-alias",
        "nmo" => "new-module",
        "ipmo" => "import-module",
        "icim" => "invoke-cimmethod",
        "iwmi" => "invoke-wmimethod",
        "r" | "ihy" => "invoke-history",
        "%" | "foreach" => "foreach-object",
        "tee" => "tee-object",
        "cd" | "sl" | "chdir" => "set-location",
        "pushd" => "push-location",
        "popd" => "pop-location",
        "?" | "where" => "where-object",
        name => name,
    }
}

/// Whether the command `node` holds only plain words, parameters and the
/// spaces between them: nothing in it runs when the session reads its
/// arguments (no sub-expression, variable, string or redirection).
fn plain(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    let plain = node
        .named_children(&mut cursor)
        .all(|part| match part.kind() {
            kinds::COMMAND_NAME => part.named_child_count() == 0,
            kinds::COMMAND_ELEMENTS => {
                let mut cursor = part.walk();
                let words = part.named_children(&mut cursor).all(|element| {
                    matches!(
                        element.kind(),
                        kinds::GENERIC_TOKEN
                            | kinds::COMMAND_PARAMETER
                            | kinds::COMMAND_ARGUMENT_SEP
                    ) && element.named_child_count() == 0
                });
                words
            }
            _ => false,
        });
    plain
}

struct Walker<'a> {
    source: &'a str,
    depth: usize,
    split: &'a mut Split,
    /// Inside a `ForEach-Object` block: the stage whose input `$_` is.
    item: Option<Stage>,
    /// The nodes with a `Get-Process` somewhere below them, worked out once
    /// for the whole tree so that each `Stop-Process` reads only the nodes
    /// that lead to a listing.
    holds: HashSet<usize>,
    /// What the line sets its variables to, where it shows it for certain.
    variables: variables::Variables,
    /// The variables set from a network stream (`$s = $tcp.GetStream()`),
    /// whose `Write` sends what it is given.
    streams: HashSet<String>,
    /// Whether a word names the `Env:` drive itself (`cd Env:`), so an item
    /// cmdlet's plain name may be a variable of the environment.
    env_location: bool,
    /// The same for the `Variable:` drive (`cd Variable:`), so a plain name
    /// may be a variable of the session.
    variable_location: bool,
    /// Whether each link of a chain of members, items and calls read so far
    /// names a hook as text, by node id (see [`Walker::names_hook`]).
    hooks_named: HashMap<usize, bool>,
    /// The variable each link of a chain read so far starts at, by node id
    /// (see [`Walker::root_is`]).
    roots: HashMap<usize, Option<String>>,
}

impl Walker<'_> {
    /// Run `body` with `count` more branches the line may not take.
    pub(super) fn with_branches<R>(
        &mut self,
        count: usize,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.split.depth.branches += count;
        let result = body(self);
        self.split.depth.branches -= count;
        result
    }

    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if level + self.split.depth.tree_base > unit::MAX_TREE_DEPTH {
            self.split.problem(Problem::Opaque);
            return;
        }
        let above = std::mem::replace(&mut self.split.depth.tree_level, level);
        self.walk_kind(node, stage, level);
        self.split.depth.tree_level = above;
    }

    fn walk_kind(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        match node.kind() {
            // `a && b`, `a || b`: the right side may not run, and the right
            // side of `||` runs only when the left failed, so a `cd` on the
            // left may not have moved the line.
            kinds::PIPELINE => self.chain_node(node, stage, level),
            kinds::PIPELINE_CHAIN => self.pipeline_node(node, stage, level),
            kinds::COMMAND => self.command_node(node, stage, level),
            // `trap { … }`: its block runs on a terminating error, later.
            kinds::TRAP_STATEMENT => self.trap_node(node, stage, level),
            // `foreach ($l in …) { … }`: the variable holds each item of what
            // the collection runs prints, and the body runs once for each.
            kinds::FOREACH_STATEMENT => self.foreach(node, stage, level),
            // A loop, or a function that is called more than once, runs
            // what it holds again with other values.
            kinds::FOR_STATEMENT
            | kinds::WHILE_STATEMENT
            | kinds::DO_STATEMENT
            | kinds::FUNCTION_STATEMENT => {
                self.repeated_node(node, stage, level);
            }
            // What a condition guards, or a `try` may stop short of, may not
            // run.
            // `switch (…) { … }` runs a clause for each item of what its
            // condition runs prints, or of the lines of the file `-File`
            // names, which a clause reads as `$_` (or `$PSItem`).
            kinds::SWITCH_STATEMENT => self.switch(node, stage, level),
            kinds::IF_STATEMENT | kinds::TRY_STATEMENT => self.branch_node(node, stage, level),
            kinds::REDIRECTION => self.redirection_node(node, level),
            kinds::COMPARISON_EXPRESSION | kinds::COMPARISON_ARGUMENT_EXPRESSION => {
                self.comparison_node(node, stage, level);
            }
            kinds::INVOKATION_EXPRESSION => self.invokation_node(node, stage, level),
            kinds::ASSIGNMENT_EXPRESSION => self.assignment_node(node, stage, level),
            _ => self.children(node, stage, level),
        }
    }

    /// A chain of pipelines joined by `&&` and `||`. An arm of [`Self::walk`],
    /// kept out of its frame.
    #[inline(never)]
    fn chain_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.statement();
        let list = self.split.list_start();
        let mut cursor = node.walk();
        let mut at = 0;
        for child in node.named_children(&mut cursor) {
            if child.kind() == kinds::PIPELINE_CHAIN_TAIL {
                if unit::text(&child, self.source) == "||" {
                    self.split.list_or(&list);
                }
                continue;
            }
            // A `cd` on the right side runs only when the left let
            // it: when it did not, the line may still be where that
            // side began, or where the chain did.
            if at > 0 {
                let link = self.split.link_start();
                self.walk(child, stage, level + 1);
                self.split.link_end(&list, link);
            } else {
                self.walk(child, stage, level + 1);
            }
            at += 1;
        }
        self.split.list_end(list);
    }

    /// A pipeline, its stages in order. An arm of [`Self::walk`], kept out of
    /// its frame.
    #[inline(never)]
    fn pipeline_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.statement();
        let pipeline = self.split.pipeline(stage.or(self.item));
        let mut cursor = node.walk();
        let stages: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // The right side of an `&&` after a chain that is not one
        // command runs when the chain succeeded, not when a `cd` in
        // it did (`-not (Set-Location s) && …`).
        let command = matches!(stages.as_slice(), [only] if only.kind() == kinds::COMMAND);
        for (index, child) in stages.iter().enumerate() {
            // A value that is piped on (`'DROP TABLE t' | psql`) is
            // a stage that says it, as `Write-Output` would.
            if child.kind() == kinds::LOGICAL_EXPRESSION && index + 1 < stages.len() {
                self.value_stage(*child, Stage { pipeline, index });
            }
            // The first command in a `ForEach-Object` block reads
            // `$_` from the stage the block is.
            let stage = match (index, self.item) {
                (0, Some(item)) => item,
                _ => Stage { pipeline, index },
            };
            self.walk(*child, Some(stage), level + 1);
        }
        if !command {
            self.split.statement();
        }
    }

    /// A command, with the blocks and the sub-expressions its arguments hold.
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.output.units.len();
        let keys = self.command(node, stage);
        let own = first..self.split.output.units.len();
        let outer = self.item;
        // The block of `ForEach-Object` and `Where-Object` runs once
        // for each item of its input.
        let each = keys
            .iter()
            .any(|key| matches!(key.as_str(), "foreach-object" | "where-object"));
        if each {
            self.item = stage;
            self.split.depth.repeats += 1;
            self.split.begin_body();
        }
        // The block of an event, and a breakpoint's action, runs
        // later, in this session.
        let later = keys
            .iter()
            .any(|key| EVENTS.contains(&key.as_str()) || key == "set-psbreakpoint")
            .then(|| self.split.begin_later());
        // A job, a thread job and a `-Parallel` block run apart
        // from the session, whose location stacks they do not share;
        // so only when every command the name may run is one, as an
        // alias the line sets may make it run another.
        let job = !keys.is_empty() && keys.iter().all(|key| key == "start-job");
        let stacks = (!keys.is_empty()
            && keys
                .iter()
                .all(|key| self.own_runspace(Some(key), own.clone())))
        .then(|| self.split.take_locations());
        self.command_children(node, own, level, job);
        if let Some(stacks) = stacks {
            self.split.restore_locations(stacks);
        }
        if let Some(began) = later {
            self.split.end_later(began, false);
        }
        self.item = outer;
        if each {
            self.split.end_body(None);
            self.split.depth.repeats -= 1;
        }
    }

    /// `trap { … }`, whose block runs later. An arm of [`Self::walk`], kept out
    /// of its frame.
    #[inline(never)]
    fn trap_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let began = self.split.begin_later();
        self.children(node, stage, level);
        self.split.end_later(began, false);
    }

    /// A loop, or a function, which runs what it holds again. An arm of
    /// [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn repeated_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A function named as a location cmdlet stands in for it.
        if node.kind() == kinds::FUNCTION_STATEMENT && self.names_location(node) {
            self.split.lose_locations();
        }
        self.split.depth.repeats += 1;
        self.split.begin_body();
        self.children(node, stage, level);
        self.end_body(node);
        self.split.depth.repeats -= 1;
    }

    /// What a condition guards, or a `try` may stop short of. An arm of
    /// [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn branch_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.with_branches(1, |walker| walker.children(node, stage, level));
    }

    /// A comparison, which may replace text with a block. An arm of
    /// [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn comparison_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.replace(node);
        self.children(node, stage, level);
    }

    /// A method call. An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn invokation_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A method call is no unit, and the report knows only some of
        // them: it cannot say what the call does.
        self.split.opaque();
        self.dotnet(node, stage);
        // A hook's block, set by its method, runs later, and so does
        // a default parameter value.
        let defaults = self.adds_default(node);
        let later =
            (blocks::sets_hook(node, self.source) || defaults).then(|| self.split.begin_later());
        self.children(node, stage, level);
        if let Some(began) = later {
            self.split.end_later(began, false);
        }
    }

    /// An assignment, which may set a hook, a default or a block held in a
    /// variable. An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn assignment_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        blocks::hook(self.split, node, self.source);
        let named_hook = self.session_member(node);
        self.env_assignment(node);
        // `[Environment]::CurrentDirectory = …` moves the process,
        // whose folder a .NET call and a program the session starts
        // may take: where the line is, is only known when it runs.
        if blocks::assigned_member(node, self.source).as_deref() == Some("currentdirectory") {
            self.moves_unknown(node);
        }
        // A hook's block runs later, when a command is looked up; a
        // default parameter value when its command runs; and a block
        // held in a variable where the line uses the variable.
        let defaults = self.sets_defaults(node);
        let later = (blocks::assigned_member(node, self.source)
            .is_some_and(|name| blocks::HOOKS.contains(&name.as_str()))
            || named_hook
            || defaults
            || self.variables.runs_later(node))
        .then(|| self.split.begin_later());
        self.children(node, stage, level);
        if let Some(began) = later {
            self.split.end_later(began, false);
        }
        self.note_stream_assignment(node);
    }

    /// `foreach ($l in …) { … }`: the variable holds each item of what the
    /// collection runs prints, and the body runs once for each. (Each of
    /// these arms is a method of its own, so that the frame of
    /// [`Self::walk`], which nests as deep as the tree, stays small.)
    fn foreach(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.depth.repeats += 1;
        self.split.begin_body();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.walk(child, stage, level + 1);
        }
        self.split.end_body(None);
        self.split.depth.repeats -= 1;
    }

    /// `switch (…) { … }`: a clause runs for each item of what the condition
    /// runs prints, or of the lines of the file `-File` names (see
    /// [`Self::switch_file`]), and reads it as `$_` (or `$PSItem`). What a
    /// condition guards may not run.
    fn switch(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.depth.branches += 1;
        self.split.depth.repeats += 1;
        self.split.begin_body();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let condition = child.kind() == kinds::SWITCH_CONDITION;
            if condition {
                self.switch_file(child);
            }
            self.walk(child, stage, level + 1);
        }
        self.split.end_body(None);
        self.split.depth.repeats -= 1;
        self.split.depth.branches -= 1;
    }

    /// Track assignments of network streams for later method calls.
    fn note_stream_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.named_child(0) else {
            return;
        };
        let mut cursor = node.walk();
        let values: Vec<Node<'_>> = node.children_by_field_name("value", &mut cursor).collect();
        if values.iter().any(|value| self.opens_stream(*value)) {
            self.streams.extend(variables(left, self.source));
        }
    }

    /// A stage that is an expression and not a command: it says its value
    /// to the next stage, as `Write-Output value` does. A string says its
    /// text; a variable or anything computed says what is only known when it
    /// runs.
    fn value_stage(&mut self, node: Node<'_>, stage: Stage) {
        let mut node = node;
        // The chain of expressions a value is wrapped in, one child each.
        while matches!(
            node.kind(),
            kinds::LOGICAL_EXPRESSION
                | kinds::BITWISE_EXPRESSION
                | kinds::COMPARISON_EXPRESSION
                | kinds::ADDITIVE_EXPRESSION
                | kinds::MULTIPLICATIVE_EXPRESSION
                | kinds::FORMAT_EXPRESSION
                | kinds::RANGE_EXPRESSION
        ) {
            let mut cursor = node.walk();
            let mut children = node.named_children(&mut cursor);
            match (children.next(), children.next()) {
                (Some(only), None) => node = only,
                _ => break,
            }
        }
        let value = self.expr(node);
        let program = Arg::Known("Write-Output".to_string());
        let unit = Unit::new(Shell::PowerShell, program, vec![value], Some(stage));
        self.split.push(unit);
    }

    fn children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        // Taken once: asking each child for the one after it walks the
        // children from the first again.
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        for (at, &child) in children.iter().enumerate() {
            // A pipeline followed by `&` runs as a job of its own: a `cd` in
            // it does not move the session.
            let job = children
                .get(at + 1)
                .is_some_and(|next| next.kind() == kinds::BACKGROUND_OPERATOR);
            self.with_branches(usize::from(job), |walker| {
                walker.walk(child, stage, level + 1);
            });
        }
    }

    /// What a command holds, `own` being its own units. A redirect on a
    /// command that moves the line (`Set-Location sub > f`) is opened before
    /// it runs: from where it starts. So is a sub-expression in an argument
    /// walked (`Set-Location $(Get-Content ..\x)`), as the session runs it
    /// before the command. Once one has moved the line, the arguments that
    /// follow are read from where it went, as the session runs them before
    /// the command too, a redirect that follows from there and from where
    /// the command moves the line on to, and the command moves it on from
    /// there once all are read.
    fn command_children(&mut self, node: Node<'_>, own: Range<usize>, level: usize, job: bool) {
        let folder = job.then(|| self.job_folder(own.clone()));
        self.split.enter_start(&own, plain(node));
        let mut state = Redirects {
            seen: own.end,
            own,
            moved: false,
            pending: false,
            job: job.then(Vec::new),
            at_start: true,
            then: None,
        };
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == kinds::COMMAND_ELEMENTS {
                let mut inner = child.walk();
                for element in child.named_children(&mut inner) {
                    self.command_child(element, level + 2, &mut state);
                }
            } else {
                self.command_child(child, level + 1, &mut state);
            }
        }
        // `echo x 1>` with no file after it.
        if state.pending {
            self.unclear_redirect();
        }
        if state.at_start {
            self.split.leave_start();
        }
        if let Some(mover) = state.then {
            self.split.move_on(mover);
        }
        if let (Some(blocks), Some(folder)) = (state.job, folder) {
            self.job(node, &blocks, folder.as_ref(), level);
        }
    }

    /// The name a call of the function `node` defines uses, in lower case
    /// and without its scope (`function global:Build { }` is called as
    /// `build`), as a PowerShell unit's name is matched.
    fn function_name(&self, node: Node<'_>) -> Option<String> {
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == kinds::FUNCTION_NAME)?;
        let name = unit::text(&name, self.source).to_ascii_lowercase();
        let bare = [
            "global:",
            "script:",
            "local:",
            "private:",
            "using:",
            "workflow:",
        ]
        .iter()
        .find_map(|scope| name.strip_prefix(scope))
        .unwrap_or(&name);
        Some(bare.to_string())
    }

    /// `'a' -replace 'a', $b`: since PowerShell 6 a replacement may be a
    /// script block, which runs for each match. One that is not text, a
    /// number or a block written out may be a block only known when it runs,
    /// and so may a right side that is not a list written out (`-replace
    /// $pair`, which may hold a pattern and a block). `-split` takes a block
    /// as its delimiter, first in its list (`'a,b' -split $b, 2`), and runs
    /// it for each character.
    fn replace(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in children.iter().enumerate() {
            if child.kind() != kinds::COMPARISON_OPERATOR {
                continue;
            }
            let operator = unit::text(child, self.source).to_ascii_lowercase();
            let split = matches!(operator.as_str(), "-split" | "-isplit" | "-csplit");
            if !split && !matches!(operator.as_str(), "-replace" | "-ireplace" | "-creplace") {
                continue;
            }
            let Some(right) = children.iter().skip(at + 1).find(|next| next.is_named()) else {
                continue;
            };
            let right = blocks::unwrap(*right);
            let unread = if right.kind() == kinds::ARRAY_LITERAL_EXPRESSION {
                // The pattern of `-replace` is never run; every other value
                // may be the block.
                let mut cursor = right.walk();
                let unread = right
                    .named_children(&mut cursor)
                    .skip(usize::from(!split))
                    .any(|value| !self.variables.inert(value, self.source));
                unread
            } else {
                !self.variables.inert(right, self.source)
            };
            if unread {
                self.split.problem(Problem::Unknown);
            }
        }
    }
}
