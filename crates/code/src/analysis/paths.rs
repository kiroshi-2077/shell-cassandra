// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Path values and partially-known string prefixes built from source text.

use crate::parse::Arg;

/// A piece of code short enough to show in a prompt: its first line, cut.
pub(crate) fn shorten(code: &str) -> String {
    let line = code.lines().next().unwrap_or_default().trim();
    let mut short: String = line.chars().take(60).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    short
}

/// A path as a caller's rules take it: its text when the code gives it,
/// and what it is made of when only known when it runs.
pub(crate) fn path(value: Option<String>, code: &str) -> Arg {
    match value {
        Some(text) => Arg::Known(text),
        None => Arg::Unknown(shorten(code)),
    }
}

/// A string the code gives, as far as the reader knows it: the text up to
/// the first part only known when it runs, and whether that was all of it.
/// A concatenation, a join and a template keep the start they know
/// (`'/home/me/.ssh/' + name`), as a shell word with `$name` in it does.
#[derive(Debug, Default)]
pub(crate) struct Parts {
    pub(crate) text: String,
    pub(crate) whole: bool,
}

/// The place a string names when the code hands it to a call, for a string
/// that is one: an absolute path, one in the home directory, one that goes up
/// from where the code runs, or a `file:` URL (whose path is the place, and
/// is only known when it runs if it holds an escape). A bare name is the
/// workspace's own, and the rest of the strings are words.
pub(crate) fn named_path(text: &str) -> Option<Arg> {
    if text.contains('\n') {
        return None;
    }
    if text
        .get(..5)
        .is_some_and(|head| head.eq_ignore_ascii_case("file:"))
    {
        let rest = &text[5..];
        let rest = match rest.strip_prefix("//") {
            Some(after) => after.find('/').map_or("", |at| &after[at..]),
            None => rest,
        };
        return Some(if rest.is_empty() || rest.contains('%') {
            Arg::Unknown(shorten(text))
        } else {
            Arg::Known(rest.to_string())
        });
    }
    (text.starts_with(['/', '~']) || text == ".." || text.starts_with("../"))
        .then(|| Arg::Known(text.to_string()))
}

/// A read of a path that starts as `known` says and ends in something only
/// known when it runs: the folder it is under, with the rest left open
/// (`'/home/me/.ssh/id_' + n` is a file in `/home/me/.ssh/`). `None` when no
/// folder is known.
pub(crate) fn under(known: &str, code: &str) -> Option<Arg> {
    let end = known.rfind('/')? + 1;
    Some(Arg::Below {
        folder: known[..end].to_string(),
        source: shorten(code),
    })
}

/// A path read from the start of `parts`: its text when whole, the folder it
/// is under when only the start is known, else a path only known when the
/// code runs.
pub(crate) fn read_path(parts: Parts, code: &str) -> Arg {
    if parts.whole {
        Arg::Known(parts.text)
    } else {
        under(&parts.text, code).unwrap_or_else(|| Arg::Unknown(shorten(code)))
    }
}

impl Parts {
    pub(crate) fn whole(text: String) -> Self {
        Self { text, whole: true }
    }

    pub(crate) fn partial(text: String) -> Self {
        Self { text, whole: false }
    }

    /// Nothing is known of it.
    pub(crate) fn unknown() -> Self {
        Self::default()
    }

    /// The text when it is the whole string.
    pub(crate) fn value(self) -> Option<String> {
        self.whole.then_some(self.text)
    }
}
