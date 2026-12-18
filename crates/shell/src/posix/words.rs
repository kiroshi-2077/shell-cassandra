// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Reading a word into the text the shell would give a program: quotes,
//! escapes, tildes, expansions and the words a brace or a glob spells out.

use std::ops::Range;

use tree_sitter::Node;

use super::cuts::{after_name, cut_after, cut_chain};
use super::{bare_balance, Walker, OPAQUE};
use crate::brace::{self, Made, Spelled};
use crate::launch;
use crate::posix::kinds;
use crate::source_text;
use crate::unit::{self, Arg};

/// A brace word spelled out: the arguments it is, instead of the `count`
/// arguments the line as written has from `at` on.
pub(super) struct Alt {
    pub(super) at: usize,
    pub(super) count: usize,
    pub(super) args: Vec<Arg>,
}

/// Where a word ends, and how many nodes after its first are part of it.
pub(super) struct WordEnd {
    /// Where the word ends.
    pub(super) end: usize,
    /// How many of the nodes after its first the word takes in.
    pub(super) joined: usize,
}

/// The arguments of a command read with its brace words spelled out, with
/// the assignment status of each argument.
pub(super) struct SpelledArguments {
    /// The arguments.
    pub(super) args: Vec<Arg>,
    /// Whether each only reads as an assignment.
    pub(super) looks: Vec<bool>,
}

/// The arguments of a command with its brace words spelled out: `args` with
/// each of `alts` in place of the arguments it spells out, and each word the grammar took for a redirect's after `before_lost`
/// in place of `lost_alts`, where it has one.
pub(super) fn spelled_arguments(
    args: &[Arg],
    looks: &[bool],
    before_lost: usize,
    alts: &[Alt],
    lost_alts: &[Option<Alt>],
) -> SpelledArguments {
    let mut spelled = Vec::new();
    // Which of `spelled` only read as assignments. The words a brace word is
    // spelled out as all do: the shell takes its words off before it
    // spells the list out, so none of them is one.
    let mut spelled_looks = Vec::new();
    let reads_as = |arg: &Arg| arg.known().is_some_and(launch::is_assignment);
    let mut alts = alts.iter().peekable();
    let mut skip = 0;
    for (at, arg) in args.iter().enumerate() {
        if let Some(lost) = at.checked_sub(before_lost) {
            if let Some(Some(alt)) = lost_alts.get(lost) {
                spelled.extend(alt.args.iter().cloned());
                spelled_looks.extend(alt.args.iter().map(reads_as));
                continue;
            }
        } else if skip > 0 {
            skip -= 1;
            continue;
        } else if let Some(alt) = alts.next_if(|alt| alt.at == at) {
            spelled.extend(alt.args.iter().cloned());
            spelled_looks.extend(alt.args.iter().map(reads_as));
            skip = alt.count - 1;
            continue;
        }
        spelled.push(arg.clone());
        spelled_looks.push(looks.get(at).copied().unwrap_or(false));
    }
    SpelledArguments {
        args: spelled,
        looks: spelled_looks,
    }
}

/// Whether `node` is a command substitution (`$(…)`, a backtick), or holds
/// one (`${x:-$(…)}`, `$(( $(…) ))`): an expansion that runs a command.
pub(super) fn runs_command(node: Node<'_>) -> bool {
    let mut runs = false;
    unit::for_each_node(node, |inner| {
        runs |= inner.kind() == kinds::COMMAND_SUBSTITUTION;
    });
    runs
}

/// A bare word as the program receives it: a backslash keeps the next
/// character (`\rm` is `rm`).
fn unescape(word: &str) -> String {
    source_text::unescape_with(word, '\\')
}

/// `value`, the word at `node`, as the path it names when the `~` it starts
/// with is quoted or escaped (`"~/x"`, `'~'/x`, `\~/x`): the shell leaves
/// it, so the program is handed a name in the working directory (`./~/x`).
/// A program that expands `~` itself reads the home directory, as the word
/// is read too, so each is judged. `None` for any other word.
pub(super) fn literal_tilde(value: &Arg, node: Node<'_>, source: &str) -> Option<Arg> {
    // A part of the prefix only known when it runs (`~"$x"/y`) is a name of
    // one part, the folder the word is read through.
    let text = match value {
        Arg::Template { text, .. } => text.replace(OPAQUE, "_"),
        other => other.known()?.to_string(),
    };
    if !text.starts_with('~') {
        return None;
    }
    quotes_tilde(node, source).then(|| Arg::Known(format!("./{text}")))
}

/// `value`, the word at `node`, as the name in the working directory it is
/// when its `~` is quoted or escaped and a user's name follows it (`\~user`,
/// `~"user"`, `~'user'`): the shell leaves it, so the program is handed a name
/// that is no one's home directory (`./~user`), and there is no home to read
/// for it, as there is for a quoted `~` alone, which a program may expand.
/// Any other word is itself.
pub(super) fn literal_user_tilde(value: Arg, node: Node<'_>, source: &str) -> Arg {
    let named = match &value {
        Arg::Known(text) => crate::path::user_homes(text, false).is_some(),
        _ => false,
    };
    if !named || !quotes_tilde(node, source) {
        return value;
    }
    match value {
        Arg::Known(text) => Arg::Known(format!("./{text}")),
        other => other,
    }
}

/// Whether the `~` the word at `node` starts with is one the shell does not
/// expand: escaped (`\~`), in quotes (`"~"`, `'~'`), after quotes that hold
/// nothing (`""~`), or one whose tilde-prefix (the text up to the first
/// slash the shell reads as one) holds a quoted or escaped character:
/// `~"/x"`, `~'/x'`, `~\/x`, `~a"b"/x`. Asked only of a word whose value
/// starts with `~`: one from `$HOME` (`"$HOME"/x`) is the home directory.
fn quotes_tilde(node: Node<'_>, source: &str) -> bool {
    let concatenated = node.kind() == kinds::CONCATENATION;
    let first = if concatenated {
        node.named_child(0)
    } else {
        Some(node)
    };
    let Some(first) = first else {
        return false;
    };
    let text = unit::text(&first, source);
    match first.kind() {
        kinds::WORD | kinds::NUMBER => {
            let prefix = text.split('/').next().unwrap_or(text);
            text.starts_with("\\~")
                || prefix.contains('\\')
                // `~` and a quoted part before any slash: the prefix holds
                // the quoted text.
                || (concatenated && !text.contains('/') && node.named_child_count() > 1)
        }
        kinds::RAW_STRING | kinds::ANSI_C_STRING => true,
        kinds::STRING => text.starts_with("\"~") || text == "\"\"",
        _ => false,
    }
}

/// Text inside double quotes: a backslash only escapes `"`, `\`, `$` and
/// `` ` ``.
fn unescape_quoted(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && chars
                .peek()
                .is_some_and(|next| matches!(next, '"' | '\\' | '$' | '`'))
        {
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(c);
        }
    }
    value
}

/// Whether `value`, the word written `written`, reads as a `NAME=value`
/// assignment by its value and is not written as one: a name that is quoted
/// or escaped (`'X'=v`, `"X"=v`, `X\=v`) is no assignment to the shell, which
/// takes the word for the program (see [`crate::unit::Unit::lookalikes`]).
pub(super) fn only_reads_as_assignment(value: &Arg, written: &str) -> bool {
    matches!(value, Arg::Known(text) if launch::is_assignment(text) && !launch::is_assignment(written))
}

/// Whether `value`, the word written `written`, is `time` written quoted or
/// escaped (`'time'`, `\time`): the shell's reserved word is only found
/// unquoted, so the word is the program `time`.
pub(super) fn quoted_time(value: &Arg, written: &str) -> bool {
    matches!(value, Arg::Known(text) if text == "time") && written != "time"
}

impl Walker<'_> {
    /// The words the shell makes of the word the line writes at `range` when
    /// it holds a brace list or a sequence outside quotes (`x.{a,b}`,
    /// `{1..3}`), each an argument of its own, as the walk reads a plain word
    /// (a tilde, a quoted empty word, a part only known when it runs as a
    /// template). A word that zsh reads another way with `extendedglob` on
    /// (`zsh`) is read as each element of its lists alone. A word the guard
    /// cannot read at all (a list too long to read, a form it does not model)
    /// is one only known when it runs, and a finding of its own. `None` for a
    /// word with no list, which is read as it is written.
    pub(super) fn spelled_words(&mut self, range: Range<usize>, zsh: bool) -> Option<Vec<Arg>> {
        let text: &str = self.source;
        let source = text.get(range)?;
        let spelled = if zsh {
            brace::elements(source, self.split)
        } else {
            brace::spell(source, self.split)
        };
        match spelled {
            Spelled::Plain => None,
            Spelled::Words(words) => Some(
                words
                    .into_iter()
                    .map(|made| self.made_arg(made, source))
                    .collect(),
            ),
            // Each element alone, in no order: the words are read as well,
            // and the word is one the guard does not spell out too.
            Spelled::Alone(words) => {
                self.split.unspelled(Some(source));
                Some(
                    words
                        .into_iter()
                        .map(|made| self.made_arg(made, source))
                        .collect(),
                )
            }
            // The command is read as written, and a word the guard cannot
            // read is no word it can call safe.
            Spelled::Unknown => {
                self.split.unspelled(Some(source));
                Some(vec![Arg::Unknown(source.to_string())])
            }
        }
    }

    /// One word of a brace word spelled out, read as the walk reads a word
    /// of the line: a part only known when it runs makes it a template, `~+`
    /// is `$PWD`, and a `~` is only known when it runs once the line sets
    /// `HOME`.
    fn made_arg(&self, made: Made, source: &str) -> Arg {
        let Made { text, hole, runs } = made;
        if hole {
            return Arg::Template {
                text,
                source: source.into(),
                runs,
            };
        }
        if let Some(rest) = text
            .strip_prefix("~+")
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        {
            return match self.variable("$PWD") {
                Arg::Known(pwd) => Arg::Known(format!("{pwd}{rest}")),
                _ if rest.is_empty() => Arg::Unknown(text),
                _ => Arg::Template {
                    text: format!("{OPAQUE}{rest}"),
                    source: source.into(),
                    runs: false,
                },
            };
        }
        if text.starts_with('~') && self.split.reassigned("HOME") {
            Arg::Unknown(text)
        } else {
            Arg::Known(text)
        }
    }

    /// Where the word that starts at `start` and so far ends at `end` ends, and
    /// how many of the nodes `after` it take part: while it holds a bare `{`
    /// that is not closed, the nodes that touch it are the rest of it (the
    /// grammar cuts a word that has a substitution in backticks inside a
    /// list, or an escape after its `{`).
    pub(super) fn word_end(&self, start: usize, end: usize, after: &[Node<'_>]) -> WordEnd {
        let mut open = bare_balance(source_text::slice(self.source, start..end));
        let (mut end, mut joined) = (end, 0);
        while open > 0 {
            let Some(next) = after.get(joined).filter(|next| next.start_byte() == end) else {
                break;
            };
            open += bare_balance(unit::text(next, self.source));
            end = next.end_byte();
            joined += 1;
        }
        WordEnd { end, joined }
    }

    /// The reading of the argument at `node` as the words the shell makes
    /// of it, and where it is in `args`. The grammar cuts a word that is a
    /// substitution in backticks inside a list in two, the first with the
    /// list's `{` unclosed (`{a,`x`}`): the nodes that touch it are the
    /// same word, read as one, so that the reading takes the arguments of
    /// all of them.
    pub(super) fn spelled(
        &mut self,
        node: Node<'_>,
        after: &[Node<'_>],
        at: usize,
    ) -> (usize, Option<Alt>) {
        let chain = cut_chain(node, self.source);
        let WordEnd { end, joined } = self.word_end(
            node.start_byte(),
            chain.end,
            after.get(chain.joined..).unwrap_or_default(),
        );
        let count = 1 + joined;
        let zsh = self.zsh_reading(node).is_some();
        let range = node.start_byte()..end;
        let Some(args) = self.spelled_words(range, zsh) else {
            return (end, None);
        };
        (end, Some(Alt { at, count, args }))
    }

    /// The characters of the word at `node`, each with whether the shell
    /// reads it as written: an escaped or quoted one is itself, and so is
    /// what an expansion gives (`$PWD/.gi#t`: zsh does not read the value
    /// as a pattern, but the rest of the word still is one). An expansion
    /// whose value is only known when it runs stands as one character that is
    /// itself, and sets `unknown`. `None` for a word of another kind.
    pub(super) fn word_chars(
        &self,
        node: Node<'_>,
        chars: &mut Vec<(char, bool)>,
        unknown: &mut bool,
    ) -> Option<()> {
        let source = unit::text(&node, self.source);
        match node.kind() {
            kinds::WORD | kinds::NUMBER => {
                let mut escaped = false;
                for c in source.chars() {
                    if escaped {
                        chars.push((c, false));
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else {
                        chars.push((c, true));
                    }
                }
            }
            kinds::RAW_STRING
            | kinds::STRING
            | kinds::SIMPLE_EXPANSION
            | kinds::EXPANSION
            | kinds::COMMAND_SUBSTITUTION
            | kinds::ARITHMETIC_EXPANSION => {
                if let Arg::Known(text) = self.arg(node) {
                    chars.extend(text.chars().map(|c| (c, false)));
                } else {
                    chars.push(('\0', false));
                    *unknown = true;
                }
            }
            kinds::CONCATENATION => {
                let mut cursor = node.walk();
                for part in node.children(&mut cursor) {
                    if !part.is_named() {
                        return None;
                    }
                    self.word_chars(part, chars, unknown)?;
                }
            }
            _ => return None,
        }
        Some(())
    }

    /// An argument's value, where its spelling gives it.
    pub(super) fn arg(&self, node: Node<'_>) -> Arg {
        if cut_after(node, self.source).is_some() {
            return self.cut_arg(node);
        }
        self.plain_arg(node)
    }

    /// The word the grammar cut at a `$` (see [`cut_after`]) as the one word
    /// it is: the parts of each piece side by side, the variable the `$`
    /// starts standing as one only known when it runs, and a template when
    /// anything in it is. A piece that does not start with a variable's name
    /// makes the whole word only known when it runs.
    fn cut_arg(&self, node: Node<'_>) -> Arg {
        let end = cut_chain(node, self.source).end;
        let source = source_text::slice(self.source, node.start_byte()..end);
        let mut template = String::new();
        let mut runs = false;
        let mut piece = Some(node);
        let mut first = true;
        while let Some(part) = piece {
            let (text, hole) = match self.plain_arg(part) {
                Arg::Known(text) => (text, false),
                Arg::Template { text, runs, .. } => (text, runs),
                Arg::Unknown(_) | Arg::Input | Arg::Null => {
                    return Arg::Unknown(source.to_string())
                }
            };
            runs |= hole;
            if first {
                template.push_str(&text);
            } else {
                let Some(rest) = after_name(&text) else {
                    return Arg::Unknown(source.to_string());
                };
                template.push_str(OPAQUE);
                template.push_str(rest);
            }
            first = false;
            piece = cut_after(part, self.source);
        }
        Arg::Template {
            text: template,
            source: source.into(),
            runs,
        }
    }

    /// One node's own reading, as the word it is, with no regard to a word
    /// the grammar cut it from (see [`Self::arg`]).
    fn plain_arg(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        match node.kind() {
            kinds::WORD | kinds::NUMBER => {
                // `~+` is `$PWD`, and read as `$PWD` is (see `variable`).
                if let Some(rest) = source
                    .strip_prefix("~+")
                    .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                {
                    let rest = unescape(rest);
                    return match self.variable("$PWD") {
                        Arg::Known(pwd) => Arg::Known(format!("{pwd}{rest}")),
                        _ if rest.is_empty() => Arg::Unknown(source.to_string()),
                        _ => Arg::Template {
                            text: format!("{OPAQUE}{rest}"),
                            source: source.into(),
                            runs: false,
                        },
                    };
                }
                let value = unescape(source);
                // `~` is `$HOME`: once the line sets `HOME`, it is unknown.
                if value.starts_with('~') && self.split.reassigned("HOME") {
                    Arg::Unknown(source.to_string())
                } else {
                    Arg::Known(value)
                }
            }
            kinds::RAW_STRING => Arg::Known(
                source
                    .strip_prefix('\'')
                    .and_then(|inner| inner.strip_suffix('\''))
                    .unwrap_or(source)
                    .to_string(),
            ),
            kinds::STRING => self.string(node),
            // `'rm -rf '"$d"`: known text and expansions side by side. A
            // value only when every part is; otherwise a template, which a
            // script can still be read from.
            kinds::CONCATENATION => {
                let mut value = String::new();
                let mut template = String::new();
                let mut partial = false;
                let mut runs = false;
                let mut cursor = node.walk();
                for part in node.children(&mut cursor) {
                    // The grammar leaves a `$$` out of the named parts when
                    // dashes come before it (`-$$`, `kill -- -$$`): the
                    // shell's own process id, which `kill` reads as its own
                    // process group. After other text (`/tmp/x$$`) it only
                    // names a file, and is left as it was read.
                    if !part.is_named() {
                        if unit::text(&part, self.source) == "$$"
                            && !value.is_empty()
                            && value.bytes().all(|b| b == b'-')
                        {
                            partial = true;
                            template.push_str("$$");
                        }
                        continue;
                    }
                    match self.arg(part) {
                        Arg::Known(text) => {
                            value.push_str(&text);
                            template.push_str(&text);
                        }
                        Arg::Template {
                            text, runs: hole, ..
                        } => {
                            partial = true;
                            runs |= hole;
                            template.push_str(&text);
                        }
                        Arg::Unknown(_) | Arg::Input | Arg::Null
                            if matches!(
                                part.kind(),
                                kinds::SIMPLE_EXPANSION
                                    | kinds::EXPANSION
                                    | kinds::COMMAND_SUBSTITUTION
                            ) =>
                        {
                            partial = true;
                            runs |= runs_command(part);
                            template.push_str(OPAQUE);
                        }
                        Arg::Unknown(_) | Arg::Input | Arg::Null => {
                            return Arg::Unknown(source.to_string())
                        }
                    }
                }
                if partial {
                    Arg::Template {
                        text: template,
                        source: source.into(),
                        runs,
                    }
                } else {
                    Arg::Known(value)
                }
            }
            kinds::SIMPLE_EXPANSION | kinds::EXPANSION => self.variable(source),
            kinds::COMMAND_NAME => match node.named_child(0) {
                Some(child) => self.arg(child),
                None => Arg::Unknown(source.to_string()),
            },
            _ => Arg::Unknown(source.to_string()),
        }
    }

    /// A double-quoted string: its text with the variables the guard can name
    /// put in. Anything else expanded inside makes it a template: the text
    /// with each such expansion replaced by an opaque variable, which is not
    /// a value but can be read as a script. The expansion's own source is not
    /// kept: a `$(…)` in it is read where it stands, and reading it again in
    /// the script would double the work at each level of nesting.
    pub(super) fn string(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        let start = node.start_byte() + 1;
        let end = node.end_byte().saturating_sub(1).max(start);
        let mut value = String::new();
        let mut template = String::new();
        let mut partial = false;
        let mut runs = false;
        let mut at = start;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let gap = unescape_quoted(source_text::slice(self.source, at..child.start_byte()));
            value.push_str(&gap);
            template.push_str(&gap);
            let written = unit::text(&child, self.source);
            match child.kind() {
                kinds::STRING_CONTENT => {
                    let text = unescape_quoted(written);
                    value.push_str(&text);
                    template.push_str(&text);
                }
                kinds::SIMPLE_EXPANSION | kinds::EXPANSION => match self.variable(written) {
                    Arg::Known(text) => {
                        value.push_str(&text);
                        template.push_str(&text);
                    }
                    Arg::Unknown(_) | Arg::Template { .. } | Arg::Input | Arg::Null => {
                        partial = true;
                        runs |= runs_command(child);
                        template.push_str(OPAQUE);
                    }
                },
                _ => {
                    partial = true;
                    runs |= runs_command(child);
                    template.push_str(OPAQUE);
                }
            }
            at = child.end_byte();
        }
        let rest = unescape_quoted(source_text::slice(self.source, at..end));
        value.push_str(&rest);
        template.push_str(&rest);
        if partial {
            Arg::Template {
                text: template,
                source: source.into(),
                runs,
            }
        } else {
            Arg::Known(value)
        }
    }

    /// `$HOME`, `${HOME}`, `$PWD` and `$TMPDIR` as paths the resolver reads,
    /// unless the line sets them (or moves, for `$PWD`, to a name that may
    /// hold code); any other variable is only known when it runs.
    pub(super) fn variable(&self, source: &str) -> Arg {
        let name = source
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
            .or_else(|| source.strip_prefix('$'))
            .filter(|name| !self.split.reassigned(name));
        match name {
            Some("HOME") => Arg::Known("~".to_string()),
            // After a `cd` to a name the line chose that may hold code
            // (`d$(rm -rf ~)`, or one only known when it runs), `$PWD` is
            // that name: text a `PS4` or `BASH_ENV` expands again.
            Some("PWD") if self.split.pwd_is_plain() => Arg::Known(".".to_string()),
            Some("TMPDIR") => Arg::Known("/tmp".to_string()),
            _ => Arg::Unknown(source.to_string()),
        }
    }
}
