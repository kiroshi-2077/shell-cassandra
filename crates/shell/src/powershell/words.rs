//! Reading a word or a string into the text PowerShell gives a command:
//! escapes, expansions, comma lists and the names and values the grammar
//! leaves bare.

use tree_sitter::Node;

use super::quoting::variable_word;
use super::session::place_variable;
use super::Walker;
use crate::powershell::kinds;
use crate::source_text;
use crate::unit::{self, Arg, Split};

/// The one named child of `node`, when it has just one.
pub(super) fn only_child(node: Node<'_>) -> Option<Node<'_>> {
    (node.named_child_count() == 1)
        .then(|| node.named_child(0))
        .flatten()
}

/// A colon right after a parameter (`-Name:value`) binds the next argument
/// to it: the parameter ends in `:`.
pub(super) fn attach_colon(args: &mut [Arg]) {
    if let Some(Arg::Known(param)) = args.last_mut() {
        if param.starts_with('-') && !param.ends_with(':') {
            param.push(':');
        }
    }
}

/// PowerShell's escape character is the backtick: `` `$ `` is `$`.
/// Whether a bare word holds an expansion PowerShell puts its value in, in
/// argument mode as in a double-quoted string (`of=$d`, `x${d}`,
/// `x$($d)`): `Some(true)` when one runs a command, `None` when there is
/// none. A `$` after a backtick or inside single quotes is text, and so is
/// one that starts no name (`a$`, `$:`).
fn bare_expansion(source: &str) -> Option<bool> {
    let mut found = None;
    let mut single = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => single = !single,
            '`' if !single => {
                chars.next();
            }
            '$' if !single => match chars.peek() {
                Some('(') => return Some(true),
                Some(&next)
                    if next.is_alphanumeric() || matches!(next, '_' | '{' | '?' | '^' | '$') =>
                {
                    found = Some(false);
                }
                _ => {}
            },
            _ => {}
        }
    }
    found
}

/// The item of a word the grammar reads with the comma before it (`,~`):
/// the rest of the word, read as a bare word is, and only known when it
/// runs when it is anything but plain text (`,'~'`, `,$h`), or nothing.
pub(super) fn comma_item(item: &str, source: &str) -> Arg {
    if item.is_empty() || item.contains(['\'', '"', '$', '(', ')', '{', '}', '@']) {
        Arg::Unknown(source.to_string())
    } else {
        Arg::Known(unescape(item))
    }
}

/// A bare word as PowerShell hands it on: a backtick keeps the next
/// character.
pub(super) fn unescape(text: &str) -> String {
    source_text::unescape_with(text, '`')
}

/// What a parameter word is (`--execute='DROP TABLE t'`,
/// `--command="… $t"`, `--command=$q`): PowerShell hands a native program the
/// word with its quotes taken off, `--execute=DROP TABLE t`, a single-quoted
/// part as it is written, and a double-quoted part and the rest as
/// expandable text, whose variables and subexpressions it puts in. The
/// grammar keeps the word whole, so it is read here.
pub(super) struct Parameter {
    /// The text, each expansion in it standing as `${}`.
    pub(super) text: String,
    /// What a `` `u{…} `` made, as for [`unescape_expandable`].
    pub(super) made: Vec<char>,
    /// Whether it holds an expansion, and then whether one of them runs a
    /// command (`$(…)`).
    expands: Option<bool>,
}

/// The parameter word `source` read (see [`Parameter`]). `None` when a quote
/// or an expansion is never closed, or when it holds an expansion and a `$`
/// or backtick of its own, which a reader of its text would take for one.
fn quoted_parameter(source: &str) -> Option<Parameter> {
    if !source.contains(['\'', '"', '$']) {
        return Some(Parameter {
            text: unescape(source),
            made: Vec::new(),
            expands: None,
        });
    }
    let mut text = String::new();
    let mut made = Vec::new();
    let mut expands: Option<bool> = None;
    // Whether the text holds a `$` or a backtick that is no expansion.
    let mut odd = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' => {
                let next = chars.next();
                odd |= matches!(next, Some('$' | '`'));
                text.extend(next);
            }
            '$' => match expansion(&mut chars)? {
                Dollar::Itself => {
                    odd = true;
                    text.push('$');
                }
                Dollar::Variable => {
                    text.push_str("${}");
                    expands = expands.or(Some(false));
                }
                Dollar::Runs => {
                    text.push_str("${}");
                    expands = Some(true);
                }
            },
            '\'' => loop {
                match chars.next()? {
                    '\'' if chars.peek() == Some(&'\'') => {
                        chars.next();
                        text.push('\'');
                    }
                    '\'' => break,
                    c => {
                        odd |= matches!(c, '$' | '`');
                        text.push(c);
                    }
                }
            },
            '"' => {
                // The plain text since the last expansion, read with its
                // backticks when the expansion or the closing quote ends it.
                let mut inner = String::new();
                let mut plain = |inner: &mut String, text: &mut String, odd: &mut bool| {
                    let (part, splits) = unescape_expandable(inner);
                    *odd |= part.contains(['$', '`']);
                    text.push_str(&part);
                    made.extend(splits);
                    inner.clear();
                };
                loop {
                    match chars.next()? {
                        '`' => {
                            inner.push('`');
                            inner.push(chars.next()?);
                        }
                        '"' if chars.peek() == Some(&'"') => {
                            chars.next();
                            inner.push('"');
                        }
                        '"' => break,
                        '$' => match expansion(&mut chars)? {
                            Dollar::Itself => inner.push('$'),
                            Dollar::Variable => {
                                plain(&mut inner, &mut text, &mut odd);
                                text.push_str("${}");
                                expands = expands.or(Some(false));
                            }
                            Dollar::Runs => {
                                plain(&mut inner, &mut text, &mut odd);
                                text.push_str("${}");
                                expands = Some(true);
                            }
                        },
                        c => inner.push(c),
                    }
                }
                plain(&mut inner, &mut text, &mut odd);
            }
            c => text.push(c),
        }
    }
    if expands.is_some() && odd {
        return None;
    }
    Some(Parameter {
        text,
        made,
        expands,
    })
}

/// Whether the parameter word `source` ends in a `$` that is not escaped,
/// where the grammar ends it before a `(` or `{`.
pub(super) fn ends_in_dollar(source: &str) -> bool {
    let Some(head) = source.strip_suffix('$') else {
        return false;
    };
    head.chars().rev().take_while(|c| *c == '`').count() % 2 == 0
}

/// The parameter word `whole` that the grammar split after its `$`, at
/// `split` (`--execute=$(gc x.sql)`, `--execute=${q}`): a template whose
/// last expansion runs a command when `runs`, or only known when it runs.
pub(super) fn joined_dollar(whole: &str, split: usize, runs: bool) -> Arg {
    let head = whole.get(..split.saturating_sub(1)).unwrap_or_default();
    match quoted_parameter(head) {
        Some(Parameter {
            mut text, expands, ..
        }) if expands.is_some() || !text.contains(['$', '`']) => {
            text.push_str("${}");
            Arg::Template {
                text,
                source: whole.into(),
                runs: runs || expands == Some(true),
            }
        }
        _ => Arg::Unknown(whole.to_string()),
    }
}

/// What a `$` starts in a parameter word.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dollar {
    /// A subexpression (`$(…)`), which runs a command.
    Runs,
    /// A variable: `$q`, `${q}`, `$env:Q`.
    Variable,
    /// Nothing: the `$` is itself.
    Itself,
}

/// What the `$` just read starts in a parameter word, read past it. `None`
/// when a subexpression or `${` is never closed.
pub(super) fn expansion(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<Dollar> {
    match chars.peek() {
        Some('(') => {
            let mut depth = 0usize;
            loop {
                match chars.next()? {
                    '(' => depth += 1,
                    ')' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return Some(Dollar::Runs);
                        }
                    }
                    _ => {}
                }
            }
        }
        Some('{') => loop {
            if chars.next()? == '}' {
                return Some(Dollar::Variable);
            }
        },
        Some(c) if c.is_alphanumeric() || matches!(c, '_' | '?' | '^' | '$') => {
            let special = matches!(c, '?' | '^' | '$');
            chars.next();
            if !special {
                while chars
                    .peek()
                    .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ':'))
                {
                    chars.next();
                }
            }
            Some(Dollar::Variable)
        }
        _ => Some(Dollar::Itself),
    }
}

/// What a backtick makes of the text in an expandable string or here-string:
/// `` `n `` is a line break, `` `t `` a tab, `` `u{1F600} `` a character; any
/// other character after it is itself (`` `$ ``, `` `" ``). The second value
/// holds each character a `` `u{…} `` made that PowerShell reads as more than
/// a character once the text is run as code (a space that is not an ASCII one,
/// a dash or a quote that looks like another): as an argument the string is
/// the text it holds, but read again as a script it is not the words it runs
/// as.
fn unescape_expandable(text: &str) -> (String, Vec<char>) {
    let mut splits = Vec::new();
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '`' {
            value.push(c);
            continue;
        }
        let Some(next) = chars.next() else { break };
        match next {
            '0' => value.push('\0'),
            'a' => value.push('\x07'),
            'b' => value.push('\x08'),
            'e' => value.push('\x1b'),
            'f' => value.push('\x0c'),
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            'v' => value.push('\x0b'),
            'u' if chars.peek() == Some(&'{') => {
                chars.next();
                let mut digits = String::new();
                while let Some(digit) = chars.next_if(char::is_ascii_hexdigit) {
                    digits.push(digit);
                }
                let closed = chars.next_if_eq(&'}').is_some();
                let decoded = u32::from_str_radix(&digits, 16)
                    .ok()
                    .filter(|_| closed)
                    .and_then(char::from_u32);
                if let Some(decoded) = decoded {
                    if splits_words(decoded) {
                        splits.push(decoded);
                    }
                    value.push(decoded);
                } else {
                    // Not a character: PowerShell does not run the line.
                    value.push_str("`u{");
                    value.push_str(&digits);
                    if closed {
                        value.push('}');
                    }
                }
            }
            other => value.push(other),
        }
    }
    (value, splits)
}

/// Whether PowerShell reads `c`, run as code, as something other than the
/// character it is: a space that is not an ASCII one (U+00A0, U+0085,
/// U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000) splits
/// words, a dash (U+2013 to U+2015) starts a parameter, and a typographic
/// quote (U+2018 to U+201E) opens or closes a string. The guard's own read of
/// a nested line does not know them, so a script with one in it is not read.
fn splits_words(c: char) -> bool {
    (!c.is_ascii() && c.is_whitespace())
        || matches!(c, '\u{2013}'..='\u{2015}' | '\u{2018}'..='\u{201e}')
}

/// The path a bare word that is a variable and a path names (`$HOME\.ssh\x`,
/// which the grammar reads as something it cannot see into), when the variable
/// is one the guard names and the line does not set: the place and the rest.
pub(crate) fn bare_path(source: &str, split: &Split) -> Option<String> {
    let chars: Vec<char> = source.chars().collect();
    if variable_word(&chars, 0)? != chars.len() {
        return None;
    }
    let end = source
        .find(['\\', '/'])
        .filter(|end| source[..*end].starts_with('$'))?;
    let lower = source[..end].to_ascii_lowercase();
    let name = lower
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| lower.strip_prefix('$'))?;
    if split.reassigned(name) {
        return None;
    }
    Some(format!("{}{}", place_variable(name)?, &source[end..]))
}

/// The word an option with its value attached is, when the value is a
/// variable and a path (`--post-file=$HOME\.ssh\id_rsa`): PowerShell
/// expands the variable in it as it does in any bare word, and the program
/// reads what follows the `=` as a path of its own. When [`bare_path`] spells
/// the place out, the word is known, `--post-file=~\.ssh\id_rsa`; when it
/// does not (a variable that names no place, or one the line sets), the
/// value is a path under a folder only known when it runs, which the rules
/// that follow a secret read by the name it ends in, as they read `$d/.env`
/// in a POSIX shell. An option is a `-` or `--` and a plain name (see
/// [`unit::attached`]); anything else in the word stays as it was read.
pub(super) fn attached_path(source: &str, split: &Split) -> Option<Arg> {
    let (option, value) = unit::attached(source)?;
    if !value.starts_with('$') {
        return None;
    }
    if let Some(path) = bare_path(value, split) {
        return Some(Arg::Known(format!("{option}={path}")));
    }
    let chars: Vec<char> = value.chars().collect();
    if variable_word(&chars, 0)? != chars.len() {
        return None;
    }
    let (_, rest) = value.split_once(['\\', '/'])?;
    let rest = unescape(rest.trim_start_matches(['\\', '/']));
    Some(Arg::Template {
        text: format!("{option}={}/{rest}", crate::posix::OPAQUE),
        source: source.into(),
        runs: false,
    })
}

/// The items of a bare word the grammar reads whole though it holds a
/// comma (`--post-file=.env,x`), split at each comma that is not quoted,
/// escaped, or inside an expansion or brackets: `None` when there is none.
pub(super) fn comma_items(source: &str) -> Option<Vec<&str>> {
    if !source.contains(',') || ends_in_dollar(source) {
        return None;
    }
    let mut items = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    let mut quote = None;
    let mut chars = source.char_indices();
    while let Some((at, c)) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '`') => {
                chars.next();
            }
            (Some('"'), '"') => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(' | '{' | '[') => depth += 1,
            (None, ')' | '}' | ']') => depth = depth.saturating_sub(1),
            (None, ',') if depth == 0 => {
                items.push(&source[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if items.is_empty() {
        return None;
    }
    items.push(&source[start..]);
    Some(items)
}

impl Walker<'_> {
    pub(super) fn name(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        match node.kind() {
            kinds::COMMAND_NAME => Arg::Known(unescape(source)),
            kinds::COMMAND_NAME_EXPR | kinds::PATH_COMMAND_NAME => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                match children.as_slice() {
                    [] => Arg::Known(unescape(source)),
                    [only] => self.name(*only),
                    _ => Arg::Unknown(source.to_string()),
                }
            }
            _ => self.expr(node),
        }
    }

    /// A value: a token, a string, a variable the guard can name; anything
    /// computed is only known when it runs.
    pub(super) fn expr(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        // An option with a path attached (`--post-file=$HOME/.env`) is read for the
        // path before anything else. Not written as `if let` guards on the
        // arms: they are stable only from Rust 1.95, newer than the oldest the
        // crates support (`rust-version`), and clippy does not catch them.
        match node.kind() {
            kinds::GENERIC_TOKEN => match bare_expansion(source) {
                None => Arg::Known(unescape(source)),
                Some(runs) => {
                    let attached = if runs {
                        None
                    } else {
                        attached_path(source, self.split)
                    };
                    attached.unwrap_or_else(|| Arg::Template {
                        text: unescape(source),
                        source: source.into(),
                        runs,
                    })
                }
            },
            kinds::COMMAND_PARAMETER => match attached_path(source, self.split) {
                Some(word) => word,
                None => match quoted_parameter(source) {
                    Some(Parameter {
                        text,
                        made,
                        expands: None,
                    }) => {
                        self.split.note_splitting(&made);
                        Arg::Known(text)
                    }
                    Some(Parameter {
                        text,
                        expands: Some(runs),
                        ..
                    }) => Arg::Template {
                        text,
                        source: source.into(),
                        runs,
                    },
                    None => Arg::Unknown(source.to_string()),
                },
            },
            kinds::INTEGER_LITERAL
            | kinds::DECIMAL_INTEGER_LITERAL
            | kinds::HEXADECIMAL_INTEGER_LITERAL
            | kinds::REAL_LITERAL => Arg::Known(source.to_string()),
            kinds::UNARY_EXPRESSION | kinds::ARRAY_LITERAL_EXPRESSION => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                match children.as_slice() {
                    [only] => self.expr(*only),
                    _ => Arg::Unknown(source.to_string()),
                }
            }
            kinds::STRING_LITERAL => self.string(node),
            kinds::VARIABLE => self.variable(source),
            kinds::MEMBER_ACCESS => match node.named_child(0) {
                Some(object)
                    if object.kind() == kinds::VARIABLE
                        && self.is_item(unit::text(&object, self.source)) =>
                {
                    Arg::Input
                }
                _ => Arg::Unknown(source.to_string()),
            },
            _ => Arg::Unknown(source.to_string()),
        }
    }

    pub(super) fn string(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        let Some(literal) = node.named_child(0) else {
            return Arg::Unknown(source.to_string());
        };
        let text = unit::text(&literal, self.source);
        match literal.kind() {
            kinds::VERBATIM_STRING_CHARACTERS => Arg::Known(
                text.strip_prefix('\'')
                    .and_then(|inner| inner.strip_suffix('\''))
                    .unwrap_or(text)
                    .replace("''", "'"),
            ),
            kinds::EXPANDABLE_STRING_LITERAL | kinds::EXPANDABLE_HERE_STRING_LITERAL => {
                // `"…"` or `@"` … `"@`.
                let here = literal.kind() == kinds::EXPANDABLE_HERE_STRING_LITERAL;
                let quotes = if here { 2 } else { 1 };
                let start = literal.start_byte() + quotes;
                let end = literal.end_byte().saturating_sub(quotes).max(start);
                let mut value = String::new();
                let mut nulls = false;
                let mut splits = Vec::new();
                let mut at = start;
                let mut cursor = literal.walk();
                for child in literal.named_children(&mut cursor) {
                    let (before, made) = unescape_expandable(source_text::slice(
                        self.source,
                        at..child.start_byte(),
                    ));
                    splits.extend(made);
                    value.push_str(&before);
                    if child.kind() != kinds::VARIABLE {
                        return self.unknown_string(literal, source);
                    }
                    match self.variable(unit::text(&child, self.source)) {
                        // Inside a string `$null` is the empty string, so
                        // `"$null\Windows"` is `\Windows`.
                        Arg::Null => nulls = true,
                        Arg::Known(text) => value.push_str(&text),
                        Arg::Unknown(_) | Arg::Template { .. } | Arg::Input => {
                            return self.unknown_string(literal, source);
                        }
                    }
                    at = child.end_byte();
                }
                let (rest, made) = unescape_expandable(source_text::slice(self.source, at..end));
                splits.extend(made);
                value.push_str(&rest);
                // A string of nothing but `$null` is still the null value.
                if nulls && value.is_empty() {
                    return Arg::Null;
                }
                let value = if here {
                    // The lines between the two markers.
                    value.trim_matches(['\r', '\n']).to_string()
                } else {
                    value.replace("\"\"", "\"")
                };
                // The value is the string as an argument; only a script read
                // from it is not what it says (see `Split::note_splitting`).
                self.split.note_splitting(&splits);
                Arg::Known(value)
            }
            kinds::VERBATIM_HERE_STRING_CHARACTERS => Arg::Known(
                text.trim_start_matches("@'")
                    .trim_end_matches("'@")
                    .trim_matches(['\r', '\n'])
                    .to_string(),
            ),
            _ => Arg::Unknown(source.to_string()),
        }
    }

    /// A double-quoted string or here-string whose value is only known when
    /// it runs, its text noted as a template (see [`Split::template`]).
    fn unknown_string(&self, literal: Node<'_>, source: &str) -> Arg {
        self.split.note_template(source, self.template(literal));
        Arg::Unknown(source.to_string())
    }

    /// The text the expandable string or here-string `literal` holds, with
    /// each variable and subexpression in it standing as `${}`, and whether
    /// it holds a subexpression, which runs a command: `None` when it holds
    /// anything else, or a `$` or backtick of its own (an escaped `` `$ ``, a
    /// lone `$`), which a reader of the text would take for an expansion.
    fn template(&self, literal: Node<'_>) -> Option<(String, bool)> {
        let here = literal.kind() == kinds::EXPANDABLE_HERE_STRING_LITERAL;
        let quotes = if here { 2 } else { 1 };
        let start = literal.start_byte() + quotes;
        let end = literal.end_byte().saturating_sub(quotes).max(start);
        let mut text = String::new();
        let mut runs = false;
        let mut at = start;
        let mut cursor = literal.walk();
        let plain = |part: &str, text: &mut String| {
            let (part, _) = unescape_expandable(part);
            let part = if here {
                part
            } else {
                part.replace("\"\"", "\"")
            };
            if part.contains(['$', '`']) {
                return false;
            }
            text.push_str(&part);
            true
        };
        for child in literal.named_children(&mut cursor) {
            if !matches!(child.kind(), kinds::VARIABLE | kinds::SUB_EXPRESSION)
                || !plain(self.source.get(at..child.start_byte())?, &mut text)
            {
                return None;
            }
            runs |= child.kind() == kinds::SUB_EXPRESSION;
            text.push_str("${}");
            at = child.end_byte();
        }
        if !plain(self.source.get(at..end)?, &mut text) {
            return None;
        }
        let text = if here {
            text.trim_matches(['\r', '\n']).to_string()
        } else {
            text
        };
        Some((text, runs))
    }

    /// A word after `--%` with each `%NAME%` in it put in: a variable that
    /// names a known place is that place, and any other (or one the line
    /// sets) is only known when it runs. A `%` with no name after it is
    /// text.
    pub(super) fn environment(&self, word: &str) -> Arg {
        let mut value = String::with_capacity(word.len());
        let mut rest = word;
        while let Some(at) = rest.find('%') {
            value.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let Some(end) = after.find('%').filter(|&end| end > 0) else {
                value.push('%');
                rest = after;
                continue;
            };
            let name = &after[..end];
            match crate::cmd::place(name) {
                Some(place) if !self.split.reassigned(&format!("env:{name}")) => {
                    value.push_str(place);
                }
                _ => return Arg::Unknown(word.to_string()),
            }
            rest = &after[end + 1..];
        }
        value.push_str(rest);
        Arg::Known(value)
    }

    /// Whether `node` gives a native program nothing: the variable `$null`
    /// (in any case, or as `${null}`), not in a string; an empty `$()` or
    /// `@()`; a pipeline that ends in `Out-Null`; or one of these in
    /// parentheses or a subexpression (`(Out-Null)`, `$($null)`).
    pub(super) fn is_null(&self, node: Node<'_>) -> bool {
        let mut node = node;
        for _ in 0..unit::MAX_TREE_DEPTH {
            match node.kind() {
                kinds::ARRAY_LITERAL_EXPRESSION
                | kinds::UNARY_EXPRESSION
                | kinds::PARENTHESIZED_EXPRESSION
                | kinds::STATEMENT_LIST
                | kinds::PIPELINE
                | kinds::LOGICAL_EXPRESSION
                | kinds::BITWISE_EXPRESSION
                | kinds::COMPARISON_EXPRESSION
                | kinds::ADDITIVE_EXPRESSION
                | kinds::MULTIPLICATIVE_EXPRESSION
                | kinds::FORMAT_EXPRESSION
                | kinds::RANGE_EXPRESSION => match only_child(node) {
                    Some(only) => node = only,
                    None => return false,
                },
                kinds::SUB_EXPRESSION | kinds::ARRAY_EXPRESSION => match only_child(node) {
                    Some(only) => node = only,
                    None => return node.named_child_count() == 0,
                },
                // A pipeline gives what its last stage does.
                kinds::PIPELINE_CHAIN => {
                    let count = node.named_child_count();
                    match node
                        .named_child(u32::try_from(count.saturating_sub(1)).unwrap_or(u32::MAX))
                    {
                        Some(last) if last.kind() == kinds::COMMAND => {
                            return self.command_key(last).as_deref() == Some("out-null")
                        }
                        Some(only) if count == 1 => node = only,
                        _ => return false,
                    }
                }
                kinds::COMMAND => return self.command_key(node).as_deref() == Some("out-null"),
                kinds::VARIABLE => {
                    return matches!(self.variable(unit::text(&node, self.source)), Arg::Null)
                }
                _ => return false,
            }
        }
        false
    }

    pub(super) fn is_item(&self, source: &str) -> bool {
        self.item.is_some()
            && matches!(
                source.to_ascii_lowercase().as_str(),
                "$_" | "$psitem" | "${_}" | "${psitem}"
            )
    }

    /// The variables that name a known place, as paths the resolver reads;
    /// `$_` inside a `ForEach-Object` block is the pipeline's input.
    pub(super) fn variable(&self, source: &str) -> Arg {
        if self.is_item(source) {
            return Arg::Input;
        }
        let lower = source.to_ascii_lowercase();
        let name = lower
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
            .or_else(|| lower.strip_prefix('$'))
            .unwrap_or_default();
        if name == "null" {
            return Arg::Null;
        }
        if self.split.reassigned(name) {
            return Arg::Unknown(source.to_string());
        }
        let Some(value) = place_variable(name) else {
            return Arg::Unknown(source.to_string());
        };
        Arg::Known(value.to_string())
    }
}
