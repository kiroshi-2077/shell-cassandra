// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What the walk reads from a `${…}` expansion, a backtick substitution and the quotes around them.

use tree_sitter::Node;

use crate::posix::join::backtick_codes;
use crate::posix::kinds;
use crate::posix::Walker;
use crate::{startup, unit, values, Problem, Shell};

impl Walker<'_> {
    /// Whether a `${!…}` lists names or keys (`${!x@}`, `${!x*}`,
    /// `${!a[@]}`) rather than reading the variable a value names.
    pub(super) fn listing(name: &Named<'_>, rest: &str) -> bool {
        matches!(rest, "@" | "*") || matches!(name.index, Some("@" | "*")) && rest.is_empty()
    }

    /// A `${…}` that reads a value again: `${!x}` (but not the listings of
    /// [`Self::listing`]), `${x@P}` and `${!x@P}`, and the offset and length
    /// of `${x:i:j}`, `${@:i:j}` and `${1:i}`, which are expressions. Inside
    /// double quotes, single quotes in its word are text, so what they hold
    /// is read as the inside of double quotes.
    pub(crate) fn expansion(&mut self, node: Node<'_>) {
        let site = unit::text(&node, self.source);
        if let Some((name, rest)) = Self::parts(site) {
            let listing = Self::listing(&name, rest);
            if name.bang && !listing && !name.special {
                values::indirect(self.split, name.name, self.depth);
            }
            if rest == "@P" && !name.special {
                if name.bang {
                    let (named, _) = self.split.variables.values.named_by(name.name);
                    for named in named {
                        values::prompt(self.split, &named, self.depth);
                    }
                } else {
                    values::prompt(self.split, name.name, self.depth);
                }
            }
            let offset = rest
                .strip_prefix(':')
                .filter(|offset| !offset.starts_with(['-', '=', '?', '+']));
            if let (false, Some(offset)) = (name.bang, offset) {
                values::arithmetic(self.split, &values::names(offset), self.depth);
            }
        }
        if self.in_double_quotes(node) {
            let mut quoted = Vec::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == kinds::CONCATENATION {
                    let mut inner = child.walk();
                    quoted.extend(child.named_children(&mut inner));
                } else {
                    quoted.push(child);
                }
            }
            for part in quoted {
                let text = unit::text(&part, self.source);
                let inner = match part.kind() {
                    kinds::RAW_STRING => text.strip_prefix('\''),
                    kinds::ANSI_C_STRING => text.strip_prefix("$'"),
                    _ => None,
                }
                .and_then(|inner| inner.strip_suffix('\''));
                if let Some(inner) = inner.filter(|inner| Self::expands_in_quotes(inner)) {
                    self.quoted_text(inner);
                }
            }
        }
    }

    /// Whether `text`, read as the inside of double quotes, holds a `$` or a
    /// backtick the shell expands: one a backslash escapes is text.
    pub(super) fn expands_in_quotes(text: &str) -> bool {
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '$' | '`' => return true,
                _ => {}
            }
        }
        false
    }

    /// Read `text`, written in single quotes the shell takes as text, as the
    /// inside of double quotes: its `$(…)`, backticks and `${…}` run.
    pub(super) fn quoted_text(&mut self, text: &str) {
        if let Some(quoted) = startup::quote(text) {
            unit::script(self.split, &quoted, Shell::Posix, self.depth + 1);
        } else {
            self.split.problem(Problem::Opaque);
        }
    }

    /// Whether `node`, a `${…}`, is inside double quotes (or the body of a
    /// here-document, read the same way), and not inside a substitution in
    /// them.
    pub(super) fn in_double_quotes(&self, node: Node<'_>) -> bool {
        let mut up = node.parent();
        while let Some(parent) = up {
            match parent.kind() {
                kinds::STRING | kinds::HEREDOC_BODY => return true,
                kinds::EXPANSION | kinds::CONCATENATION => up = parent.parent(),
                _ => return false,
            }
        }
        false
    }

    /// A backtick substitution whose text holds a backslash before a
    /// backtick, a `$`, a backslash or a `"`: the shell takes the backslash
    /// off before it reads the code, so an escaped backtick inside starts a
    /// substitution of its own, which the grammar reads as words. The code is
    /// read as the shell reads it, each reading the shells differ on; `false`
    /// when there is no such escape, and the grammar's reading holds.
    pub(crate) fn escaped_backticks(&mut self, node: Node<'_>) -> bool {
        let text = unit::text(&node, self.source);
        let Some(inner) = text
            .strip_prefix('`')
            .and_then(|inner| inner.strip_suffix('`'))
        else {
            return false;
        };
        if !inner.contains('\\') {
            return false;
        }
        match backtick_codes(text, &[], false) {
            Some(codes) if codes.len() == 1 && codes[0] == inner => false,
            Some(codes) => {
                for code in codes {
                    unit::script(self.split, &code, Shell::Posix, self.depth + 1);
                }
                true
            }
            None => {
                self.split.problem(Problem::Opaque);
                true
            }
        }
    }

    /// The name a `${…}` reads, and what follows it: `${!x[i]:-y}` is `x`
    /// with `!` and the index `i`, then `:-y`. A special or positional
    /// parameter (`${@:1}`, `${1:x}`) is a name too, marked special. `None`
    /// for a `${…}` the guard does not take apart (a length).
    pub(super) fn parts(text: &str) -> Option<(Named<'_>, &str)> {
        let inner = text.strip_prefix("${")?.strip_suffix('}')?;
        if inner.starts_with('#') && inner.len() > 1 {
            return None;
        }
        let (bang, inner) = match inner.strip_prefix('!') {
            Some(rest) if !rest.is_empty() => (true, rest),
            _ => (false, inner),
        };
        let digits = inner
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(inner.len());
        let end = if digits > 0 {
            digits
        } else if inner.starts_with(['@', '*', '#', '?', '$', '!', '-']) {
            1
        } else {
            inner
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(inner.len())
        };
        let (name, rest) = inner.split_at(end);
        if name.is_empty() {
            return None;
        }
        let special = !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        let (index, rest) = match rest.strip_prefix('[') {
            Some(subscript) if !special => {
                let (index, rest) = subscript.split_once(']')?;
                (Some(index), rest)
            }
            _ => (None, rest),
        };
        Some((
            Named {
                name,
                bang,
                special,
                index,
            },
            rest,
        ))
    }
}

/// The variable a `${…}` names.
pub(super) struct Named<'a> {
    pub(super) name: &'a str,
    /// Whether it is `${!…}`.
    pub(super) bang: bool,
    /// Whether it is a special or positional parameter (`@`, `*`, `1`).
    pub(super) special: bool,
    pub(super) index: Option<&'a str>,
}
