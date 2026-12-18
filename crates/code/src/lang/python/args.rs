// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The arguments of a Python call.

use tree_sitter::Node;

use crate::parse;

/// The arguments of a call.
pub(super) struct Args<'t> {
    pub(super) positional: Vec<Node<'t>>,
    pub(super) keywords: Vec<(String, Node<'t>)>,
    /// Whether `*args` or `**kwargs` may stand for any argument.
    pub(super) splat: bool,
    /// How many positional arguments come before the first `*args` or
    /// `**kwargs`: a path joined from them is only known up to there.
    pub(super) splat_at: Option<usize>,
    /// Whether a `dir_fd`, `src_dir_fd` or `dst_dir_fd` makes a relative path
    /// count from a directory only known when it runs.
    pub(super) dir_fd: bool,
}

impl<'t> Args<'t> {
    pub(super) fn read(call: Node<'t>, src: &str) -> Self {
        let mut args = Self {
            positional: Vec::new(),
            keywords: Vec::new(),
            splat: false,
            splat_at: None,
            dir_fd: false,
        };
        let Some(list) = call.child_by_field_name("arguments") else {
            return args;
        };
        if list.kind() != "argument_list" {
            args.positional.push(list);
            return args;
        }
        let mut cursor = list.walk();
        for child in list.named_children(&mut cursor) {
            match child.kind() {
                "keyword_argument" => {
                    if let (Some(name), Some(value)) = (
                        child.child_by_field_name("name"),
                        child.child_by_field_name("value"),
                    ) {
                        let name = parse::text(&name, src).to_string();
                        args.dir_fd |=
                            matches!(name.as_str(), "dir_fd" | "src_dir_fd" | "dst_dir_fd");
                        args.keywords.push((name, value));
                    }
                }
                "list_splat" | "dictionary_splat" => {
                    args.splat = true;
                    args.splat_at.get_or_insert(args.positional.len());
                }
                "comment" => {}
                _ => args.positional.push(child),
            }
        }
        args
    }

    /// The argument at position `at` or named `name`.
    pub(super) fn get(&self, at: usize, names: &[&str]) -> Option<Node<'t>> {
        self.positional.get(at).copied().or_else(|| {
            self.keywords
                .iter()
                .find(|(name, _)| names.contains(&name.as_str()))
                .map(|(_, value)| *value)
        })
    }
}
