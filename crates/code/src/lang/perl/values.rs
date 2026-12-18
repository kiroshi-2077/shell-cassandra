// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The path and text values of Perl expressions, as far as they are known.

use tree_sitter::Node;

use crate::analysis::{environment, shorten, Parts};
use crate::lang::scripting::ScriptReader;
use crate::parse::{Arg, Budget};
use crate::Reading;

use super::Reader;

/// The start of a glob pattern, up to its first wildcard: a pattern of
/// `~` or a brace reads from where the code runs.
pub(super) fn glob_start(pattern: &str) -> Parts {
    if pattern.starts_with('~') {
        return Parts::unknown();
    }
    match pattern.find(['*', '?', '[', '{', '\\', ' ', '~']) {
        Some(at) => Parts::partial(pattern[..at].to_string()),
        None => Parts::partial(pattern.to_string()),
    }
}

/// Whether `node` is a string that interpolates nothing the reader does not
/// know, written out (not a name, not a call).
pub(super) fn is_plain_string(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "string_literal" | "interpolated_string_literal" | "binary_expression"
    )
}

impl Reader<'_, '_> {
    /// The start of a `glob` pattern that is no wildcard.
    pub(super) fn globbed(&mut self, pattern: Node<'_>, level: usize) -> Parts {
        let parts = self.parts(pattern, level + 1);
        glob_start(&parts.text)
    }

    /// The directory `$ENV{HOME}` and the like name.
    pub(super) fn environment(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        if !self.is_env(node) {
            return None;
        }
        let key = node.child_by_field_name("key")?;
        let name = if key.kind() == "autoquoted_bareword" {
            self.text(key).to_string()
        } else {
            self.parts(key, level + 1).value()?
        };
        environment(&name)
    }

    /// `File::Spec->catfile(…)` and `catdir(…)`: the parts joined with `/`;
    /// `tmpdir`, `curdir` and `rootdir`.
    pub(super) fn spec(&mut self, node: Node<'_>, level: usize) -> Parts {
        let invocant = node
            .child_by_field_name("invocant")
            .map_or("", |invocant| self.text(invocant));
        if !matches!(invocant, "File::Spec" | "File::Spec::Unix") {
            return Parts::unknown();
        }
        let Some(method) = node.child_by_field_name("method") else {
            return Parts::unknown();
        };
        let args = node
            .child_by_field_name("arguments")
            .map(|arguments| self.items(arguments))
            .unwrap_or_default();
        match self.text(method) {
            "tmpdir" => Parts::whole("/tmp".to_string()),
            "curdir" => Parts::whole(".".to_string()),
            "rootdir" => Parts::whole("/".to_string()),
            "catfile" | "catdir" => {
                let mut joined = Parts::whole(String::new());
                for (at, arg) in args.iter().enumerate() {
                    let next = self.parts(*arg, level + 1);
                    if at > 0 {
                        joined.text.push('/');
                    }
                    joined.text.push_str(&next.text);
                    if !next.whole {
                        joined.whole = false;
                        break;
                    }
                }
                // `File::Spec` takes the repeated slashes of the join as one.
                let mut squeezed = String::with_capacity(joined.text.len());
                for c in joined.text.chars() {
                    if !(c == '/' && squeezed.ends_with('/')) {
                        squeezed.push(c);
                    }
                }
                joined.text = squeezed;
                joined
            }
            _ => Parts::unknown(),
        }
    }

    /// A literal string, or a command string (`` `…` ``, `qx()`), as the
    /// reader knows it: its text up to the first interpolation only known
    /// when it runs.
    pub(super) fn literal(&mut self, node: Node<'_>, level: usize) -> Parts {
        let Some(content) = node.child_by_field_name("content") else {
            return Parts::whole(String::new());
        };
        // Single quotes, `q()` and `qx''` interpolate nothing.
        let single = node.kind() == "string_literal"
            || (node.kind() == "command_string"
                && node
                    .child(0)
                    .is_some_and(|open| self.text(open).ends_with('\'')));
        let mut text = String::new();
        let mut at = content.start_byte();
        let mut cursor = content.walk();
        let children: Vec<Node<'_>> = content.named_children(&mut cursor).collect();
        for child in children {
            text.push_str(self.src.get(at..child.start_byte()).unwrap_or_default());
            at = child.end_byte();
            match child.kind() {
                // `\'` in `'…'` is the delimiter.
                "escaped_delimiter" => {
                    let delimiter = self.text(child).chars().last().unwrap_or('\\');
                    text.push(delimiter);
                }
                "escape_sequence" => {
                    let escape = self.text(child);
                    let Some(escaped) = escape.strip_prefix('\\').and_then(|rest| {
                        let mut chars = rest.chars();
                        chars.next().filter(|_| chars.next().is_none())
                    }) else {
                        return Parts::partial(text);
                    };
                    match escaped {
                        '\\' => text.push('\\'),
                        _ if single => {
                            text.push('\\');
                            text.push(escaped);
                        }
                        'n' => text.push('\n'),
                        't' => text.push('\t'),
                        'r' => text.push('\r'),
                        c if c.is_ascii() && !c.is_ascii_alphanumeric() => text.push(c),
                        _ => return Parts::partial(text),
                    }
                }
                "hash_element_expression" => {
                    let Some(directory) = self.environment(child, level) else {
                        return Parts::partial(text);
                    };
                    text.push_str(&directory);
                }
                _ => return Parts::partial(text),
            }
        }
        text.push_str(self.src.get(at..content.end_byte()).unwrap_or_default());
        Parts::whole(text)
    }
}

impl<'s> ScriptReader<'s> for Reader<'s, '_> {
    fn src(&self) -> &'s str {
        self.src
    }

    fn budget(&self) -> &Budget {
        self.budget
    }

    fn reading_mut(&mut self) -> &mut Reading {
        &mut self.reading
    }

    fn nesting_mut(&mut self) -> &mut usize {
        &mut self.nesting
    }

    fn parts_of(&mut self, node: Node<'_>, level: usize) -> Parts {
        match node.kind() {
            "string_literal" | "interpolated_string_literal" | "command_string" => {
                self.literal(node, level)
            }
            "parenthesized_expression" if node.named_child_count() == 1 => node
                .named_child(0)
                .map_or_else(Parts::unknown, |inner| self.parts(inner, level + 1)),
            "binary_expression" => {
                let (Some(left), Some(operator), Some(right)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("operator"),
                    node.child_by_field_name("right"),
                ) else {
                    return Parts::unknown();
                };
                if self.text(operator) != "." {
                    return Parts::unknown();
                }
                let mut joined = self.parts(left, level + 1);
                if !joined.whole {
                    return joined;
                }
                let next = self.parts(right, level + 1);
                joined.text.push_str(&next.text);
                joined.whole = next.whole;
                joined
            }
            "hash_element_expression" => self
                .environment(node, level)
                .map_or_else(Parts::unknown, Parts::whole),
            "method_call_expression" => self.spec(node, level),
            "function_call_expression" | "ambiguous_function_call_expression" => {
                let Some(call) = self.shape(node) else {
                    return Parts::unknown();
                };
                match (call.name.as_str(), call.args.as_slice()) {
                    ("glob", [pattern, ..]) => self.globbed(*pattern, level),
                    ("join", [separator, rest @ ..]) => {
                        let Some(separator) = self.parts(*separator, level + 1).value() else {
                            return Parts::unknown();
                        };
                        let mut joined = Parts::whole(String::new());
                        for (at, item) in rest.iter().enumerate() {
                            if at > 0 {
                                joined.text.push_str(&separator);
                            }
                            let next = self.parts(*item, level + 1);
                            joined.text.push_str(&next.text);
                            if !next.whole {
                                joined.whole = false;
                                break;
                            }
                        }
                        joined
                    }
                    _ => Parts::unknown(),
                }
            }
            "fileglob_expression" => {
                let pattern = node
                    .child_by_field_name("content")
                    .map_or("", |content| self.text(content));
                glob_start(pattern)
            }
            _ => Parts::unknown(),
        }
    }

    /// Each path `node` names: the words of `qw()`, the elements of an array
    /// written out, or the one path.
    fn paths(&mut self, node: Node<'_>, read: bool) -> Vec<Arg> {
        match node.kind() {
            "quoted_word_list" => {
                let content = node
                    .child_by_field_name("content")
                    .map_or("", |content| self.text(content));
                if self.text(node).contains('\\') {
                    return vec![Arg::Unknown(shorten(self.text(node)))];
                }
                content
                    .split_whitespace()
                    .map(|word| Arg::Known(word.to_string()))
                    .collect()
            }
            "anonymous_array_expression" => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                let elements: Vec<Node<'_>> = children
                    .into_iter()
                    .flat_map(|child| self.items(child))
                    .collect();
                elements
                    .into_iter()
                    .flat_map(|element| match element.kind() {
                        "anonymous_array_expression" => {
                            vec![Arg::Unknown(shorten(self.text(element)))]
                        }
                        _ => self.paths(element, read),
                    })
                    .collect()
            }
            _ if read => vec![self.read_arg(node)],
            _ => vec![self.arg(node)],
        }
    }
}
