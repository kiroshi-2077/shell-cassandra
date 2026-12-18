// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The walk over the syntax tree and the receiver of each call.

use tree_sitter::Node;

use crate::analysis::path;
use crate::lang::scripting::ScriptReader;
use crate::parse;
use crate::{Act, Language};

use super::strings::arguments;
use super::tables::MAX_FETCH_ROUNDS;
use super::{Reader, Receiver};

impl Reader<'_, '_> {
    /// Note what the walk needs ahead of it: the names set to a fetch from
    /// the network, and an `include FileUtils`.
    pub(super) fn prepare(&mut self, root: Node<'_>) {
        let mut fetching = Vec::new();
        let mut includes = false;
        parse::for_each_node(self.budget, root, |node| match node.kind() {
            "assignment" => {
                if let (Some(left), Some(right)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ) {
                    if left.kind() == "identifier" {
                        fetching.push((left, right));
                    }
                }
            }
            "call" => {
                let name = node
                    .child_by_field_name("method")
                    .map_or("", |method| parse::text(&method, self.src));
                if node.child_by_field_name("receiver").is_none()
                    && matches!(name, "include" | "extend")
                    && arguments(node)
                        .iter()
                        .any(|argument| parse::text(argument, self.src).ends_with("FileUtils"))
                {
                    includes = true;
                }
            }
            _ => {}
        });
        self.fileutils = includes;
        // A name set from another that holds a fetch fetches too, to a
        // few rounds.
        for _ in 0..MAX_FETCH_ROUNDS {
            let mut more = false;
            for (left, right) in &fetching {
                let name = self.text(*left).to_string();
                if !self.fetched.contains(&name) && self.fetches(*right) {
                    self.fetched.insert(name);
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
    }

    /// Whether `node` holds what fetches code from the network: `Net::HTTP`,
    /// `URI`, `OpenURI` and the HTTP clients, a URL of `http:`, `https:` or
    /// `ftp:`, or a name set to one of those.
    pub(super) fn fetches(&self, node: Node<'_>) -> bool {
        let mut found = false;
        parse::for_each_node(self.budget, node, |inner| {
            let text = self.text(inner);
            found |= match inner.kind() {
                "scope_resolution" => text.trim_start_matches("::").starts_with("Net::"),
                "constant" => matches!(
                    text,
                    "URI" | "OpenURI" | "HTTParty" | "Faraday" | "RestClient" | "Excon" | "HTTP"
                ),
                "string_content" => {
                    let lower = text.trim_start().to_ascii_lowercase();
                    ["http://", "https://", "ftp://"]
                        .iter()
                        .any(|scheme| lower.starts_with(scheme))
                }
                "identifier" => self.fetched.contains(text),
                _ => false,
            };
        });
        found
    }

    /// The grammar ends the code at `__END__` wherever it starts a line's
    /// words; Ruby only at one alone on its line, at its start, and reads on
    /// past any other (`__END__ x`, `  __END__`, `__END__\r…`): the code after
    /// it is code Ruby runs, read again as a `Code` act.
    pub(super) fn past_end(&mut self, root: Node<'_>) {
        let mut cursor = root.walk();
        let Some(rest) = root
            .named_children(&mut cursor)
            .find(|child| child.kind() == "uninterpreted")
        else {
            return;
        };
        let start = rest.start_byte();
        let text = self.text(rest);
        let keyword = start
            .checked_sub(7)
            .filter(|at| self.src.get(*at..start) == Some("__END__"));
        let alone = keyword.is_some_and(|at| {
            (at == 0 || self.src.as_bytes().get(at - 1) == Some(&b'\n'))
                && (text.is_empty() || text.starts_with('\n') || text.starts_with("\r\n"))
        });
        if !alone {
            self.act(Act::Code(Language::Ruby, text.to_string()));
        }
    }

    pub(super) fn visit(&mut self, node: Node<'_>) {
        // A keyword (`alias`) is the business of the node it is in.
        if !node.is_named() {
            return;
        }
        match node.kind() {
            "call" => self.call(node),
            "subshell" => {
                let parts = self.literal(node, 0);
                let script = path(parts.value(), self.text(node));
                self.act(Act::Script(script));
            }
            // `alias s system` calls `system` by another name.
            "alias" | "undef" => self.unread(node),
            "assignment" | "operator_assignment" => {
                let Some(left) = node.child_by_field_name("left") else {
                    return;
                };
                match left.kind() {
                    "element_reference" => {
                        let object = left
                            .child_by_field_name("object")
                            .map_or("", |object| self.text(object));
                        if object.trim_start_matches("::") == "ENV" {
                            self.act(Act::Environment);
                        }
                    }
                    // `$LOAD_PATH = …`, `$: = …`: where a `require` looks.
                    "global_variable" if matches!(self.text(left), "$LOAD_PATH" | "$:" | "$-I") => {
                        self.unread(node);
                    }
                    _ => {}
                }
            }
            // `$LOAD_PATH << dir`: where a `require` looks.
            "binary"
                if node.child_by_field_name("left").is_some_and(|left| {
                    left.kind() == "global_variable"
                        && matches!(self.text(left), "$LOAD_PATH" | "$:" | "$-I")
                }) =>
            {
                self.unread(node);
            }
            _ => {}
        }
    }

    /// What the receiver of `call` is.
    pub(super) fn receiver(&mut self, call: Node<'_>) -> Receiver {
        let Some(receiver) = call.child_by_field_name("receiver") else {
            return Receiver::Kernel;
        };
        match receiver.kind() {
            "self" => Receiver::Kernel,
            "constant" | "scope_resolution" => {
                let name = self.text(receiver).trim_start_matches("::");
                let name = match name {
                    "Kernel" => return Receiver::Kernel,
                    "FileUtils::Verbose" => "FileUtils",
                    other => other,
                };
                if name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
                {
                    Receiver::Named(name.to_string())
                } else {
                    Receiver::Value
                }
            }
            "call" => match self.pathname(receiver, 0) {
                Some(parts) => Receiver::Path(parts),
                None => Receiver::Value,
            },
            "parenthesized_statements" if receiver.named_child_count() == 1 => {
                match receiver
                    .named_child(0)
                    .and_then(|inner| self.pathname(inner, 0))
                {
                    Some(parts) => Receiver::Path(parts),
                    None => Receiver::Value,
                }
            }
            _ => Receiver::Value,
        }
    }
}
