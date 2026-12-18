// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Reading the elements of a PowerShell command, one at a time, into the
//! arguments the program is handed and what the grammar says of each.

use tree_sitter::Node;

use super::blocks;
use super::native;
use super::redirects::{bare_redirect, Bare};
use super::verbs::is_cmdlet;
use super::words::{
    attach_colon, attached_path, comma_item, comma_items, ends_in_dollar, joined_dollar, unescape,
};
use super::Walker;
use crate::powershell::kinds;
use crate::unit::{self, Arg};
use crate::Shell;

/// A parameter that ends in a `$`: what comes right after it is the rest of
/// its word.
struct Dangling {
    /// Where the parameter starts.
    start: usize,
    /// Where it ends.
    end: usize,
    /// The index of its argument.
    arg_index: usize,
}

/// The program an element reader reads the elements of.
struct Program<'k> {
    /// The key of the program, when it is known.
    key: Option<&'k str>,
    /// Whether this is the first reading of the name, which reads again only
    /// what the program changes after it.
    first: bool,
    /// Whether the program is a native one, not a cmdlet.
    native: bool,
}

/// What the elements of one command have been read as, and what the next
/// one needs to know of the ones before it.
pub(super) struct ElementReader<'k> {
    program: Program<'k>,
    pub(super) args: Vec<Arg>,
    pub(super) shapes: Vec<blocks::Shape>,
    /// Whether an argument is a download, as `iex (iwr url)` runs one.
    pub(super) downloads: bool,
    /// Whether the last word was a redirect operator alone (`1>`).
    file_next: bool,
    dangling: Option<Dangling>,
    /// Where the element before ends, when no separator follows it.
    last_end: Option<usize>,
    /// Whether the element before is an argument, not a parameter: a word
    /// that starts with a comma goes on its list.
    after_argument: bool,
    /// Where a colon between two words with no space on either side ends: a
    /// native program is handed `${HOME}:/app` as one word.
    colon: Option<usize>,
}

impl<'k> ElementReader<'k> {
    pub(super) fn new(program_key: Option<&'k str>, first: bool) -> Self {
        Self {
            program: Program {
                key: program_key,
                first,
                native: !program_key.is_some_and(is_cmdlet),
            },
            args: Vec::new(),
            shapes: Vec::new(),
            downloads: false,
            file_next: false,
            dangling: None,
            last_end: None,
            after_argument: false,
            colon: None,
        }
    }

    /// Whether `element` is the file of a redirect whose operator was the
    /// word before (`1>`, then the file): it is no argument. A parameter is
    /// not taken for the file (see `command_child`): it stays an argument.
    fn is_redirect_file(&mut self, element: Node<'_>) -> bool {
        if !self.file_next {
            return false;
        }
        if element.kind() == kinds::COMMAND_PARAMETER {
            self.file_next = false;
            return false;
        }
        if matches!(element.kind(), kinds::COMMAND_ARGUMENT_SEP | kinds::COMMENT) {
            return false;
        }
        self.file_next = false;
        true
    }
}

impl Walker<'_> {
    /// Read the elements of the command at `node` into `reader`.
    pub(super) fn read_elements(&mut self, node: Node<'_>, reader: &mut ElementReader<'_>) {
        let Some(elements) = node.child_by_field_name("command_elements") else {
            return;
        };
        let mut cursor = elements.walk();
        for element in elements.named_children(&mut cursor) {
            let before = reader.args.len();
            let glued = reader
                .colon
                .take()
                .is_some_and(|end| end == element.start_byte());
            self.element(element, reader);
            // `${HOME}:/app`: the word before, the colon and this one are
            // one word, with the colon in it.
            if glued
                && before > 0
                && reader.args.len() > before
                && reader.shapes.len() == reader.args.len()
            {
                join_with_colon(reader, before);
            }
        }
        merge_reader_values(&mut reader.args, &mut reader.shapes);
        mark_literal_paths(&mut reader.args, &reader.shapes);
    }

    /// Read one element into `reader`.
    fn element(&mut self, element: Node<'_>, reader: &mut ElementReader<'_>) {
        // `--%` passes the rest verbatim, but only up to a `|`: the grammar
        // runs it to the end of the line, so what follows the pipe is read
        // again as the next command.
        let source = unit::text(&element, self.source);
        if let Some(verbatim) = source.strip_prefix("--%") {
            self.verbatim_rest(verbatim, reader);
            return;
        }
        // A native program is not handed `$null` at all: the arguments after
        // it move up (`git $null push` is `git push`). A cmdlet binds it, and
        // a string that holds it is a value.
        if reader.program.native && self.is_null(element) {
            return;
        }
        // A `1>` word and the file after it are a redirect, not arguments
        // (see `command_child`).
        if reader.is_redirect_file(element) {
            return;
        }
        if matches!(
            element.kind(),
            kinds::GENERIC_TOKEN | kinds::COMMAND_PARAMETER
        ) {
            if let Bare::Redirect { word, target } = bare_redirect(source) {
                if !word.is_empty() {
                    reader.args.push(Arg::Known(unescape(word)));
                    reader.shapes.push(blocks::Shape::default());
                }
                reader.file_next = target.is_empty();
                return;
            }
        }
        reader.downloads |= self.downloads(element);
        if Self::joins_dangling(element, reader, self.source) {
            return;
        }
        if element.kind() == kinds::COMMAND_PARAMETER && ends_in_dollar(source) {
            reader.dangling = Some(Dangling {
                start: element.start_byte(),
                end: element.end_byte(),
                arg_index: reader.args.len(),
            });
        }
        match element.kind() {
            kinds::COMMAND_ARGUMENT_SEP => Self::separator(element, reader, self.source),
            kinds::REDIRECTION | kinds::COMMENT => {}
            kinds::ARRAY_LITERAL_EXPRESSION => self.array_items(element, reader),
            _ => self.word_element(element, source, reader),
        }
        if !matches!(element.kind(), kinds::COMMAND_ARGUMENT_SEP | kinds::COMMENT) {
            reader.after_argument = !matches!(
                element.kind(),
                kinds::COMMAND_PARAMETER | kinds::REDIRECTION
            );
        }
        reader.last_end =
            (element.kind() != kinds::COMMAND_ARGUMENT_SEP).then(|| element.end_byte());
    }

    /// `--% rest`: the words are handed on as written but for `%NAME%`, which
    /// PowerShell puts the environment variable in, and the program splits
    /// them by its own rules. `cmd` puts the variables in itself, and is read
    /// so. What follows a `|` is another command.
    fn verbatim_rest(&mut self, verbatim: &str, reader: &mut ElementReader<'_>) {
        let (own, rest) = verbatim
            .split_once('|')
            .map_or((verbatim, None), |(own, rest)| (own, Some(rest)));
        let key = reader.program.key.unwrap_or_default();
        for word in native::words(key, &reader.args, own) {
            let arg = if key == "cmd" {
                Arg::Known(word)
            } else {
                self.environment(&word)
            };
            reader.args.push(arg);
            reader.shapes.push(blocks::Shape::default());
        }
        if let Some(rest) = rest.filter(|_| reader.program.first) {
            unit::script(self.split, rest, Shell::PowerShell, self.depth + 1);
        }
    }

    /// Whether `element` is the rest of a parameter that ends in a `$`
    /// (`--execute=$(…)` and `--execute=${q}`): the grammar ends the
    /// parameter at its `$`, and the rest of the word is the next element.
    /// They are one word, which is only known when it runs.
    fn joins_dangling(element: Node<'_>, reader: &mut ElementReader<'_>, source: &str) -> bool {
        let Some(dangling) = reader.dangling.take() else {
            return false;
        };
        if dangling.end != element.start_byte()
            || !matches!(
                element.kind(),
                kinds::PARENTHESIZED_EXPRESSION | kinds::SCRIPT_BLOCK_EXPRESSION
            )
        {
            return false;
        }
        let whole = source.get(dangling.start..element.end_byte());
        if let (Some(slot), Some(whole)) = (reader.args.get_mut(dangling.arg_index), whole) {
            *slot = joined_dollar(
                whole,
                dangling.end - dangling.start,
                element.kind() == kinds::PARENTHESIZED_EXPRESSION,
            );
        }
        true
    }

    /// A separator between arguments, which may hold a colon (`-Path :x`).
    fn separator(element: Node<'_>, reader: &mut ElementReader<'_>, source: &str) {
        let text = unit::text(&element, source);
        if !text.contains(':') {
            return;
        }
        attach_colon(&mut reader.args);
        if reader.program.native
            && text == ":"
            && reader.after_argument
            && reader.last_end == Some(element.start_byte())
        {
            reader.colon = Some(element.end_byte());
        }
    }

    /// The items of a comma list written out, each an argument.
    fn array_items(&mut self, element: Node<'_>, reader: &mut ElementReader<'_>) {
        let mut items = element.walk();
        for (index, item) in element.named_children(&mut items).enumerate() {
            self.push_element(
                &mut reader.args,
                &mut reader.shapes,
                item,
                reader.program.key,
                index > 0,
            );
        }
    }

    /// An element that is a word, a string or an expression: one argument,
    /// or a list when it holds commas.
    fn word_element(&mut self, element: Node<'_>, source: &str, reader: &mut ElementReader<'_>) {
        // `Name, @{e=$b}`: the grammar reads a word with the comma after it,
        // and what follows is the next item of the same list.
        let joined = reader
            .last_end
            .and_then(|end| self.source.get(end..element.start_byte()))
            .is_some_and(|between| between.trim() == ",");
        // `x ,~` and `,~`: a comma after a space is the start of the grammar's
        // next word, but it puts the word on the list of the argument before,
        // or starts a list of one, and is not part of it.
        let item = source.trim_start_matches(',');
        let bare = matches!(
            element.kind(),
            kinds::GENERIC_TOKEN | kinds::COMMAND_PARAMETER
        );
        if element.kind() == kinds::GENERIC_TOKEN && item.len() < source.len() {
            reader.args.push(comma_item(item, source));
            reader
                .shapes
                .push(self.shape(element, reader.after_argument));
        } else if let Some(items) = bare.then(|| comma_items(source)).flatten() {
            // `--post-file=.env,x`: the grammar reads the word whole, but
            // PowerShell ends a bare word at a comma, and hands each item on
            // as an argument.
            for (index, item) in items.into_iter().enumerate() {
                let arg = attached_path(item, self.split).unwrap_or_else(|| comma_item(item, item));
                reader.shapes.push(if index == 0 {
                    self.shape(element, joined)
                } else {
                    blocks::Shape {
                        joined: true,
                        plain: arg.known().is_some(),
                        ..blocks::Shape::default()
                    }
                });
                reader.args.push(arg);
            }
        } else {
            self.push_element(
                &mut reader.args,
                &mut reader.shapes,
                element,
                reader.program.key,
                joined,
            );
        }
    }
}

/// `-Context 2,3` is one value given as a comma list (`-Context` takes
/// `int[]`): the grammar makes `2` and `3` two arguments, the second joined
/// to the first by a comma. Join them into the one value the parameter takes,
/// so the second number is not left among the positional operands (where a
/// reader would report it as a file). Other values joined by commas are left
/// as they are (`-Path a,b`, `-Include *.a,*.b`).
fn merge_reader_values(args: &mut Vec<Arg>, shapes: &mut Vec<blocks::Shape>) {
    let mut at = 0;
    while at + 1 < args.len() {
        let value = args[at]
            .known()
            .and_then(|text| text.strip_prefix('-'))
            .map(|name| name.trim_end_matches(':').to_ascii_lowercase())
            .is_some_and(|name| super::params::is_reader_value(&name));
        if !value {
            at += 1;
            continue;
        }
        let mut end = at + 2;
        while end < args.len() && shapes.get(end).is_some_and(|shape| shape.joined) {
            end += 1;
        }
        if end > at + 2 {
            let mut text = String::new();
            let mut all_known = true;
            for arg in &args[at + 1..end] {
                if let Some(part) = arg.known() {
                    text.push_str(part);
                } else {
                    all_known = false;
                    break;
                }
            }
            if all_known {
                args[at + 1] = Arg::Known(text);
                args.drain(at + 2..end);
                shapes.drain(at + 2..end);
            }
        }
        at += 1;
    }
}

/// Prefix every value of `-LiteralPath` (and its aliases `-LP`/`-PSPath`, and
/// their unambiguous prefixes) with [`crate::path::LITERAL`], so the resolver
/// takes wildcard characters in it as part of the name. A comma list given
/// to the parameter is marked item by item.
fn mark_literal_paths(args: &mut [Arg], shapes: &[blocks::Shape]) {
    let mut after_parameter = false;
    let mut in_list = false;
    for (at, arg) in args.iter_mut().enumerate() {
        let joined = shapes.get(at).is_some_and(|shape| shape.joined);
        if after_parameter || (in_list && joined) {
            if let Arg::Known(text) = arg {
                let marked = crate::path::literal(text);
                *arg = Arg::Known(marked);
            }
            after_parameter = false;
            in_list = true;
            continue;
        }
        in_list = false;
        after_parameter = arg.known().is_some_and(literal_parameter);
    }
}

/// Whether `arg` is a `-LiteralPath` parameter: its name, `-LP`, `-PSPath`,
/// or a prefix of one of them that names no other parameter (`-Literal`,
/// `-L`, `-PSP`).
fn literal_parameter(arg: &str) -> bool {
    let Some(name) = arg.strip_prefix('-') else {
        return false;
    };
    let name = name.trim_end_matches(':').to_ascii_lowercase();
    !name.is_empty()
        && (name == "lp"
            || "pspath".starts_with(&name)
            || (name.len() >= 2 && "literalpath".starts_with(&name))
            || name == "l")
}

/// Join the argument at `before`, which follows a colon, to the one before
/// it: `${HOME}:/app` is one word, with the colon in it.
fn join_with_colon(reader: &mut ElementReader<'_>, before: usize) {
    let next = reader.args.remove(before);
    reader.shapes.remove(before);
    if let Some(word) = reader.args.get_mut(before - 1) {
        *word = match (&*word, &next) {
            (Arg::Known(first), Arg::Known(second)) => Arg::Known(format!("{first}:{second}")),
            (first, second) => Arg::Unknown(format!("{}:{}", first.text(), second.text())),
        };
    }
}
