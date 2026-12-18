// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Ruby calls that open a file, and the mode they open it in.

use tree_sitter::Node;

use crate::analysis::{mode, named_path, path, read_path, shorten, writes, Parts};
use crate::lang::scripting::ScriptReader;
use crate::parse::Arg;
use crate::Act;

use super::strings::key_name;
use super::Reader;

impl Reader<'_, '_> {
    /// Whether the options a read (`File.read`, `readlines`, `foreach`) is
    /// given open the file for writing, or may: a `mode` that is not a string
    /// of a mode that only reads (a number is flags), `flags`, `open_args`,
    /// or a hash only known when it runs, wherever they are given (`mode:`,
    /// `:mode =>`, `{mode: …}`).
    pub(super) fn opens_for_write(&mut self, args: &[Node<'_>]) -> bool {
        let mut pairs: Vec<Node<'_>> = Vec::new();
        for arg in args.iter().skip(1) {
            match arg.kind() {
                "pair" => pairs.push(*arg),
                "hash" => {
                    let mut cursor = arg.walk();
                    for child in arg.named_children(&mut cursor) {
                        if child.kind() == "pair" {
                            pairs.push(child);
                        } else {
                            return true;
                        }
                    }
                }
                // A literal that is no hash is a length, an offset or a
                // separator; any other value may be the hash of a mode.
                "string" | "integer" | "nil" | "block_argument" => {}
                _ => return true,
            }
        }
        pairs.into_iter().any(|pair| {
            let Some(key) = pair.child_by_field_name("key") else {
                return true;
            };
            match key_name(key, self.src) {
                "mode" => pair.child_by_field_name("value").is_none_or(|value| {
                    value.kind() != "string"
                        || self
                            .parts(value, 1)
                            .value()
                            .is_none_or(|text| writes(Some(&text)))
                }),
                "flags" | "open_args" => true,
                _ => false,
            }
        })
    }

    /// `open(path, mode)`: `File.open` (`piped` false) or `Kernel#open` and
    /// `URI.open`, which run a command when the path starts with `|`, and
    /// fetch a URL.
    pub(super) fn open(&mut self, call: Node<'_>, args: &[Node<'_>], piped: bool) {
        let Some(first) = args.first() else {
            return;
        };
        if self.piped(call, args, piped) {
            return;
        }
        let parts = self.parts(*first, 1);
        let lower = parts.text.to_ascii_lowercase();
        if piped
            && ["http://", "https://", "ftp://"]
                .iter()
                .any(|scheme| lower.starts_with(scheme))
        {
            return;
        }
        let given = args.iter().skip(1).find_map(|arg| match arg.kind() {
            "pair" => arg
                .child_by_field_name("key")
                .filter(|key| key_name(*key, self.src) == "mode")
                .and_then(|_| arg.child_by_field_name("value")),
            "hash" | "block_argument" => None,
            _ => Some(*arg),
        });
        let write = match given {
            None => false,
            Some(given) => match self.parts(given, 1).value() {
                Some(text) => writes(Some(&text)),
                // A mode only known when it runs, or flags, may write.
                None => true,
            },
        };
        // `flags: File::TRUNC` and the like: flags that are not only
        // `RDONLY` may write.
        let mut pairs: Vec<Node<'_>> = Vec::new();
        for arg in args.iter().skip(1) {
            match arg.kind() {
                "pair" => pairs.push(*arg),
                "hash" => {
                    let mut cursor = arg.walk();
                    pairs.extend(
                        arg.named_children(&mut cursor)
                            .filter(|n| n.kind() == "pair"),
                    );
                }
                _ => {}
            }
        }
        let flagged = pairs.iter().any(|pair| {
            pair.child_by_field_name("key")
                .is_some_and(|key| key_name(key, self.src) == "flags")
                && pair.child_by_field_name("value").is_none_or(|value| {
                    !matches!(
                        self.text(value).trim_start_matches("::"),
                        "File::RDONLY" | "IO::RDONLY" | "0"
                    )
                })
        });
        let write = write || flagged;
        let source = self.text(*first).to_string();
        if write {
            self.act(Act::Write(path(parts.value(), &source)));
        } else {
            self.act(Act::Read(read_path(parts, &source)));
        }
    }

    /// The mode `chmod` is given: octal for a number.
    pub(super) fn mode_of(&mut self, node: Node<'_>) -> Arg {
        let text = self.text(node).to_string();
        if node.kind() == "integer" {
            if let Some(octal) = mode(&text) {
                return Arg::Known(octal);
            }
        }
        match self.parts(node, 1).value() {
            Some(value) => Arg::Known(value),
            None => Arg::Unknown(shorten(&text)),
        }
    }

    /// A call of a `Pathname`'s method.
    pub(super) fn pathname_call(
        &mut self,
        call: Node<'_>,
        name: &str,
        parts: Parts,
        args: &[Node<'_>],
    ) {
        let source = self.text(call).to_string();
        match name {
            "delete" | "unlink" | "rmtree" | "rmdir" => {
                self.act(Act::Remove(path(parts.value(), &source)));
            }
            "write" | "binwrite" | "mkdir" | "mkpath" | "truncate" => {
                self.act(Act::Write(path(parts.value(), &source)));
            }
            "read" | "binread" | "readlines" | "each_line" => {
                self.act(Act::Read(read_path(parts, &source)));
            }
            "open" => {
                let write = args.first().is_some_and(|given| {
                    self.parts(*given, 1)
                        .value()
                        .is_none_or(|text| writes(Some(&text)))
                });
                if write {
                    self.act(Act::Write(path(parts.value(), &source)));
                } else {
                    self.act(Act::Read(read_path(parts, &source)));
                }
            }
            "rename" => {
                if let Some(to) = args.first() {
                    let to = self.arg(*to);
                    self.act(Act::Move {
                        from: path(parts.value(), &source),
                        to,
                    });
                }
            }
            "make_symlink" | "make_link" => {
                if let Some(target) = args.first() {
                    let target = self.arg(*target);
                    self.act(Act::Link {
                        target,
                        link: path(parts.value(), &source),
                    });
                }
            }
            "chmod" | "lchmod" => {
                if let Some(given) = args.first() {
                    let mode = self.mode_of(*given);
                    self.act(Act::Chmod {
                        path: path(parts.value(), &source),
                        mode,
                    });
                }
            }
            "chown" | "lchown" => self.act(Act::Chown(path(parts.value(), &source))),
            // What only works a path out, or asks what is there.
            "join" | "+" | "/" | "parent" | "dirname" | "basename" | "extname" | "to_s"
            | "to_path" | "expand_path" | "cleanpath" | "sub_ext" | "exist?" | "file?"
            | "directory?" | "absolute?" | "relative?" | "size" | "mtime" => {}
            _ => {
                // A path handed to a method the reader has no row for.
                if let Some(found) = parts.value().as_deref().and_then(named_path) {
                    self.act(Act::Opaque(found));
                }
            }
        }
    }
}
