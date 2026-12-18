// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Redirects: what a redirect opens, reads or writes, where its descriptor
//! points, and the here-documents and here-strings that feed a command.

use std::ops::Range;

use tree_sitter::Node;

use super::cuts::{is_descriptor, lost_in};
use super::join::backtick_codes;
use super::lists::last_simple;
use super::words::{literal_tilde, literal_user_tilde};
use super::{Walker, DOWNLOADED_INPUT};
use crate::posix::kinds;
use crate::unit::{self, Arg, OpensFrom, Stage, Unit};
use crate::{Problem, Shell};

/// The words after the file of a redirect on a statement (`rm 2>/dev/null
/// -rf ~`, `command >out rm -rf ~`): the grammar reads every word after the
/// operator as one more file, and the shell only the first, so the rest are
/// arguments of the command the redirect is on, after the ones before it.
pub(super) struct Lost {
    /// The node id of that command: the statement's body, or the last
    /// command of the list, pipeline or negation it is.
    pub(super) command: usize,
    /// The node ids of the redirects the words were taken from.
    pub(super) redirects: Vec<usize>,
    pub(super) words: Vec<Arg>,
    /// Where each of `words` is in the text.
    pub(super) ranges: Vec<Range<usize>>,
    /// Whether one of the words had a `(D)` glob qualifier.
    pub(super) qualified: bool,
}

/// The redirects of a statement whose body is a command: the node id of
/// that command, what redirects its input, and where the redirects start.
pub(super) struct Redirected {
    pub(super) body: usize,
    inputs: Vec<Option<Arg>>,
    pub(super) from: usize,
}

impl Walker<'_> {
    /// What redirects the input of the command at `node`: a here-document or
    /// here-string gives its text, and any other redirect of the input (a
    /// file, a second one) an unknown, since which one the program reads is
    /// not worth working out. The byte where the redirects start comes too.
    /// `None` when the input is not redirected, or the command is part of a
    /// pipeline, where the tree does not say which command a here-document
    /// is for.
    pub(super) fn input(&self, node: Node<'_>) -> Option<(Arg, usize)> {
        // A here-string is a redirect of the command itself; the others are
        // the redirected statement's, whose body the command is.
        let mut inputs = Vec::new();
        let mut from = usize::MAX;
        let mut cursor = node.walk();
        for redirect in node.children_by_field_name("redirect", &mut cursor) {
            from = from.min(redirect.start_byte());
            self.inputs(redirect, &mut inputs);
        }
        if let Some(redirected) = self.redirected.as_ref().filter(|r| r.body == node.id()) {
            inputs.extend(redirected.inputs.iter().cloned());
            from = from.min(redirected.from);
        }
        let input = match inputs.len() {
            0 => return None,
            1 => inputs.pop().flatten(),
            _ => None,
        };
        Some((
            input.unwrap_or_else(|| Arg::Unknown("<input>".to_string())),
            from,
        ))
    }

    /// What the redirects of a redirected statement are for its body, when
    /// the body is a command; asking the tree for a node's parent walks it
    /// from the top, which a long line would pay for at each command.
    pub(super) fn redirects(&self, statement: Node<'_>) -> Option<Redirected> {
        let body = statement
            .child_by_field_name("body")
            .filter(|body| body.kind() == kinds::COMMAND)?;
        let mut inputs = Vec::new();
        let mut from = usize::MAX;
        let mut cursor = statement.walk();
        for redirect in statement.children_by_field_name("redirect", &mut cursor) {
            from = from.min(redirect.start_byte());
            self.inputs(redirect, &mut inputs);
        }
        Some(Redirected {
            body: body.id(),
            inputs,
            from,
        })
    }

    /// The `NAME` of `word`, an argument, when it is a `{NAME}` (one word to
    /// the grammar, or a concatenation) stuck to the redirect operator after
    /// it (`exec {fd}>out`, `exec {fd}>&-`): bash opens a descriptor and puts
    /// its number in `NAME`.
    pub(super) fn names_descriptor(&self, word: Node<'_>) -> Option<String> {
        let text = unit::text(&word, self.source);
        text.strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .filter(|name| {
                name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            .filter(|_| {
                self.source
                    .get(word.end_byte()..)
                    .is_some_and(|rest| rest.starts_with(['<', '>']))
            })
            .map(str::to_string)
    }

    /// The words the grammar took for more files of the redirects of
    /// `statement` (see [`Lost`]), with the command they are arguments of.
    /// `None` when there are none, or when the statement's body is a group,
    /// a loop, a branch or a subshell, which takes no arguments: the
    /// redirects are then unreadable (see the `file_redirect` arm of
    /// [`Self::node`]).
    pub(super) fn lost_words(&self, statement: Node<'_>) -> Option<Lost> {
        let mut redirects = Vec::new();
        let mut nodes = Vec::new();
        let mut dashes = Vec::new();
        let mut cursor = statement.walk();
        for redirect in statement.children_by_field_name("redirect", &mut cursor) {
            // The redirects the grammar holds inside a here-document's
            // (`cat <<EOF > out -n`) are the command's too.
            let mut inner = redirect.walk();
            let held: Vec<Node<'_>> = if redirect.kind() == kinds::HEREDOC_REDIRECT {
                redirect
                    .children_by_field_name("redirect", &mut inner)
                    .collect()
            } else {
                Vec::new()
            };
            for redirect in std::iter::once(redirect).chain(held) {
                // A redirect the grammar reads differently from the shell
                // leaves the words unread: it is left to `lost_unread`.
                if self.unreadable_number(redirect) {
                    continue;
                }
                let dropped = self.dashes(redirect).unwrap_or_default().to_vec();
                let lost = lost_in(redirect, self.source);
                if lost.is_empty() && dropped.is_empty() {
                    continue;
                }
                redirects.push(redirect.id());
                nodes.extend(lost);
                // The `-` words the grammar dropped are put back, each in
                // its place.
                dashes.extend(dropped);
            }
        }
        if redirects.is_empty() {
            return None;
        }
        nodes.sort_by_key(Node::start_byte);
        let qualified = nodes.iter().any(|word| self.qualified(*word));
        let mut found: Vec<(Range<usize>, Arg)> = nodes
            .iter()
            .map(|word| (word.byte_range(), self.arg(*word)))
            .chain(
                dashes
                    .into_iter()
                    .map(|range| (range, Arg::Known("-".to_string()))),
            )
            .collect();
        found.sort_by_key(|(range, _)| range.start);
        let (ranges, words): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let body = statement.child_by_field_name("body")?;
        let command = if body.kind() == kinds::COMMAND {
            body
        } else {
            last_simple(body)?
        };
        Some(Lost {
            command: command.id(),
            redirects,
            words,
            ranges,
            qualified,
        })
    }

    /// The redirects of the input at `redirect`, also the ones the tree
    /// nests inside a here-document: each is its text when it is one, and
    /// `None` when the program reads something else.
    fn inputs(&self, redirect: Node<'_>, inputs: &mut Vec<Option<Arg>>) {
        let on_input = match redirect.child_by_field_name("descriptor") {
            Some(descriptor) => unit::text(&descriptor, self.source) == "0",
            None => self
                .adjacent_descriptor(redirect)
                .is_none_or(|number| number == 0),
        };
        let mut cursor = redirect.walk();
        match redirect.kind() {
            kinds::HEREDOC_REDIRECT => {
                if on_input {
                    inputs.push(self.heredoc(redirect));
                }
                for child in redirect.named_children(&mut cursor) {
                    if matches!(
                        child.kind(),
                        kinds::FILE_REDIRECT | kinds::HERESTRING_REDIRECT
                    ) {
                        self.inputs(child, inputs);
                    }
                }
            }
            kinds::HERESTRING_REDIRECT if on_input => {
                let text = redirect
                    .named_children(&mut cursor)
                    .find(|child| child.kind() != kinds::FILE_DESCRIPTOR);
                inputs.push(text.and_then(|text| match self.arg(text) {
                    Arg::Known(text) => Some(Arg::Known(format!("{text}\n"))),
                    _ => None,
                }));
            }
            kinds::FILE_REDIRECT if on_input => {
                let operator = redirect
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .map(|child| unit::text(&child, self.source));
                if operator.is_some_and(|operator| operator.starts_with('<')) {
                    let downloads = redirect
                        .child_by_field_name("destination")
                        .filter(|to| to.kind() == kinds::PROCESS_SUBSTITUTION)
                        .is_some_and(|to| self.downloads(to));
                    inputs.push(downloads.then(|| Arg::Unknown(DOWNLOADED_INPUT.to_string())));
                }
            }
            _ => {}
        }
    }

    /// The text of a here-document, when it is plain text: the delimiter is
    /// quoted, or the body has nothing the shell would expand. `<<-` takes
    /// the tabs off the front of each line.
    fn heredoc(&self, redirect: Node<'_>) -> Option<Arg> {
        let mut cursor = redirect.walk();
        let children: Vec<Node<'_>> = redirect.named_children(&mut cursor).collect();
        let start = children
            .iter()
            .find(|child| child.kind() == kinds::HEREDOC_START)?;
        let body = children
            .iter()
            .find(|child| child.kind() == kinds::HEREDOC_BODY)?;
        let delimiter = unit::text(start, self.source);
        let body = unit::text(body, self.source);
        let quoted = delimiter.contains(['\'', '"', '\\']);
        if !quoted && body.contains(['$', '`', '\\']) {
            return None;
        }
        let strips = redirect
            .children(&mut cursor)
            .any(|child| !child.is_named() && unit::text(&child, self.source) == "<<-");
        let text = if strips {
            body.lines()
                .map(|line| line.trim_start_matches('\t'))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            body.to_string()
        };
        Some(Arg::Known(text))
    }

    /// Walk `redirect`, a redirect of a file on a command whose own units are
    /// `own`. The shell opens the file before the command runs, so when the
    /// command moves the line (`cd sub < f`) the file is read from the folder
    /// the command starts in, not the one it goes to.
    pub(super) fn walk_redirect(
        &mut self,
        redirect: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        own: Range<usize>,
    ) {
        let by_folder = self.opens_by_folder(redirect);
        let from = self.split.starts_in(own, by_folder);
        self.walk_redirect_from(redirect, stage, level, from);
    }

    /// Walk `redirect`, a redirect of a file that the shell opens from the
    /// folder `from` says.
    pub(super) fn walk_redirect_from(
        &mut self,
        redirect: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: OpensFrom,
    ) {
        let outer = self.split.open_from(from);
        self.walk(redirect, stage, level + 1);
        self.split.open_from(outer);
    }

    /// The backtick substitutions in the body of an unquoted here-document,
    /// which the shell runs as it does a `$(…)` and the grammar does not read:
    /// each is read as a script of its own. What cannot be read is
    /// `Unreadable`: a backtick that never closes, one in a part the grammar
    /// read itself (`${x:-`…`}`), and one in a here-document that sits in a
    /// backtick substitution, where the outer one takes a backslash off first
    /// and the body is not what it looks like.
    pub(super) fn heredoc_backticks(&mut self, redirect: Node<'_>) {
        let mut cursor = redirect.walk();
        let parts: Vec<Node<'_>> = redirect.children(&mut cursor).collect();
        let quoted = parts.iter().any(|part| {
            part.kind() == kinds::HEREDOC_START
                && unit::text(part, self.source).contains(['\'', '"', '\\'])
        });
        let strips = parts
            .iter()
            .any(|part| !part.is_named() && unit::text(part, self.source) == "<<-");
        let Some(body) = parts.iter().find(|part| part.kind() == kinds::HEREDOC_BODY) else {
            return;
        };
        if quoted {
            return;
        }
        // The grammar ends a backtick substitution at the first backtick, one
        // a backslash escapes too, so what it holds around an unquoted
        // here-document is not what the shell reads.
        let mut escaped = false;
        let mut within = redirect.parent();
        while let Some(parent) = within {
            escaped |= parent.kind() == kinds::COMMAND_SUBSTITUTION
                && unit::text(&parent, self.source).starts_with('`')
                && unit::text(&parent, self.source).contains("\\`");
            within = parent.parent();
        }
        let text = unit::text(body, self.source);
        if !escaped && !text.contains('`') {
            return;
        }
        let from = body.start_byte();
        let mut cursor = body.walk();
        let mut skip = Vec::new();
        let mut inner = escaped;
        for part in body.named_children(&mut cursor) {
            // The body's plain text between expansions is a part of the tree
            // too, but not one the grammar read: `backtick_codes` scans it.
            if matches!(part.kind(), kinds::HEREDOC_CONTENT | kinds::HEREDOC_END) {
                continue;
            }
            let range =
                part.start_byte().saturating_sub(from)..part.end_byte().saturating_sub(from);
            inner |= part.kind() != kinds::COMMAND_SUBSTITUTION
                && unit::text(&part, self.source).contains('`');
            skip.push(range);
        }
        let codes = if inner {
            None
        } else {
            backtick_codes(text, &skip, strips)
        };
        let Some(codes) = codes else {
            self.split.problem(Problem::Opaque);
            return;
        };
        for code in codes {
            unit::script(self.split, &code, Shell::Posix, self.depth + 1);
        }
    }

    /// A here-document's redirect. The grammar holds the redirects written
    /// after its start (`<<EOF < f`) inside it: when `from` says where the
    /// statement it belongs to opens its redirects from, they are placed like
    /// any redirect of that statement.
    pub(super) fn walk_heredoc(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: Option<OpensFrom>,
    ) {
        self.lost_unread(node);
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        self.heredoc_backticks(node);
        for (at, child) in children.iter().enumerate() {
            if !child.is_named() {
                continue;
            }
            match &from {
                Some(from) if child.kind() == kinds::FILE_REDIRECT => {
                    self.walk_redirect_from(*child, stage, level, from.clone());
                }
                _ => {
                    let background = children
                        .get(at + 1)
                        .is_some_and(|next| next.kind() == kinds::AMPERSAND);
                    self.walk_in(*child, stage, level + 1, background);
                }
            }
        }
    }

    /// The number written right against `redirect`, with a blank or nothing
    /// before it, when the grammar did not read it as the redirect's
    /// descriptor (it took it for a word of the redirect before, or of the
    /// command): `0` in `bash 3< x.sh 0<&3`, which the shell reads as its
    /// descriptor.
    fn adjacent_descriptor(&self, redirect: Node<'_>) -> Option<u64> {
        let before = self.source.get(..redirect.start_byte())?;
        let rest = before.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &before[rest.len()..];
        // A number an `int` does not hold is a word, not a descriptor.
        (is_descriptor(digits) && rest.chars().next_back().is_none_or(char::is_whitespace))
            .then(|| digits.parse().ok())
            .flatten()
    }

    /// The file a redirect names, and whether it feeds input (`<`) rather
    /// than taking output; `None` for any other node, or a descriptor.
    pub(super) fn file_redirect(&self, node: Node<'_>) -> Option<(Arg, bool)> {
        if node.kind() != kinds::FILE_REDIRECT {
            return None;
        }
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        if operator == Some("<&") {
            return None;
        }
        let destination = node.child_by_field_name("destination")?;
        Some((self.arg(destination), matches!(operator, Some("<" | "<>"))))
    }

    /// A redirect that writes: `>`, `>>`, `&>`, `>|`, `<>`, and `>&` to a
    /// file rather than a descriptor.
    pub(super) fn redirect(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        let Some(destination) = node.child_by_field_name("destination") else {
            return;
        };
        let target = literal_user_tilde(self.arg(destination), destination, self.source);
        // `bash /dev/fd/3 3< <(curl -s https://x)`: a process substitution
        // whose commands download, opened on a descriptor a shell runs, is
        // a download.
        if destination.kind() == kinds::PROCESS_SUBSTITUTION && self.downloads(destination) {
            self.split
                .output
                .downloads
                .insert(unit::text(&destination, self.source).to_string());
        }
        let before = self.split.qualify(self.qualified(destination));
        self.redirect_at(operator, destination, target);
        self.split.restore_qualified(before);
    }

    /// What a redirect to `destination` reads and writes, once the words of
    /// the destination have their `(D)` qualifier.
    fn redirect_at(&mut self, operator: Option<&str>, destination: Node<'_>, target: Arg) {
        // The report judges where a read comes from: bash opens
        // `/dev/tcp/HOST/PORT` itself, so a read from it is a connection.
        // zsh with `extendedglob` on opens what its reading of the word
        // matches; bash, the word as written: both are judged. A quoted `~`
        // is judged both ways too (see `literal_tilde`).
        let reading = self
            .zsh_reading(destination)
            .or_else(|| literal_tilde(&target, destination, self.source).map(|arg| vec![arg]))
            .unwrap_or_default();
        if operator == Some("<") {
            self.split.read(Shell::Posix, target.clone());
            for reading in &reading {
                self.split.read(Shell::Posix, reading.clone());
            }
        }
        let writes = match operator {
            Some(">" | ">>" | "&>" | "&>>" | ">|" | "<>") => true,
            Some(">&" | "&>&") => !target
                .known()
                .is_some_and(|text| text == "-" || text.chars().all(|c| c.is_ascii_digit())),
            _ => false,
        };
        if writes {
            // The file as the values the line gives its variables make it.
            let named = Unit::new(
                Shell::Posix,
                Arg::Known(String::new()),
                vec![target.clone()],
                None,
            );
            let valued = self.split.valued_units(&named);
            self.split.write(Shell::Posix, target);
            for reading in reading {
                self.split.write(Shell::Posix, reading);
            }
            for copy in valued {
                if let Some(each) = copy.args.into_iter().next() {
                    self.split.write(Shell::Posix, each);
                }
            }
        }
    }
}
