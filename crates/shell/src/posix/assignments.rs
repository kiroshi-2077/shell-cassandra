// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The variables a line sets before the walk, from assignments,
//! declarations, `printf -v`, `read`, `set` and loops, and the places the
//! walk looks them up.

use tree_sitter::Node;

use crate::posix::kinds;
use crate::startup;
use crate::unit::{self, Arg, Attributes};

/// The variables a walk of the line finds set.
pub(super) struct AssignedNames {
    /// Every variable the line sets anywhere.
    pub(super) names: Vec<String>,
    /// The ones a `for` loop or a `read` sets.
    pub(super) looped: Vec<String>,
    /// Whether a declaration sets a variable by a name only known when it
    /// runs.
    pub(super) unread: bool,
}

/// The variables the line sets anywhere (assignments, also after `export`
/// or `local`, `for` variables, `unset` and `read`), and among them the ones
/// a `for` loop or a `read` sets: each of those holds one item of what the
/// loop walks or the input it reads. One walk of the tree finds both, and
/// hands each node to `also` on the way.
pub(super) fn assigned_names<'t>(
    root: Node<'t>,
    source: &str,
    mut also: impl FnMut(Node<'t>),
) -> AssignedNames {
    let mut names = Vec::new();
    let mut looped = Vec::new();
    let mut unread = false;
    unit::for_each_node(root, |node| {
        also(node);
        match node.kind() {
            // `cdpath[1]=/` sets `cdpath`.
            kinds::VARIABLE_ASSIGNMENT => {
                names.extend(node.child_by_field_name("name").map(|name| {
                    let text = unit::text(&name, source);
                    text.split('[').next().unwrap_or(text).to_string()
                }));
            }
            // `: ${CDPATH:=/}` sets it when it is empty.
            kinds::EXPANSION => names.extend(default_set(unit::text(&node, source))),
            // `declare -n r=CDPATH` makes `r` a name for another variable,
            // which an assignment to `r` sets.
            kinds::DECLARATION_COMMAND => {
                names.extend(named_by_reference(node, source));
                unread |= declared_names(node, source, &mut names);
            }
            kinds::UNSET_COMMAND => {
                let mut cursor = node.walk();
                names.extend(
                    node.named_children(&mut cursor)
                        .map(|name| unit::text(&name, source).to_string()),
                );
            }
            _ => {
                names.extend(names_set_by_builtin(node, source));
                let found = loop_variables(node, source);
                names.extend(found.iter().cloned());
                looped.extend(found);
            }
        }
    });
    AssignedNames {
        names,
        looped,
        unread,
    }
}

/// Read the words of a declaration (`export`, `declare` and the like) that
/// the grammar does not take for an assignment, as written: a plain name
/// before an `=` is one more variable it sets (into `names`), and a word whose
/// part before its `=` (all of it, without one) is not a plain name may set
/// any (`export "PATH=./bin"`, `export PA''TH=./bin`, `export {PATH,X}=./bin`,
/// `export "$v=./bin"`), which the result says. An option and a plain name
/// alone (`export PATH`) set nothing.
pub(super) fn declared_names(node: Node<'_>, source: &str, names: &mut Vec<String>) -> bool {
    let plain = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let mut unread = false;
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let text = unit::text(&child, source);
        if child.kind() == kinds::VARIABLE_ASSIGNMENT || text.starts_with(['-', '+']) {
            continue;
        }
        match text.split_once('=') {
            Some((name, _)) if plain(name.strip_suffix('+').unwrap_or(name)) => {
                names.push(name.strip_suffix('+').unwrap_or(name).to_string());
            }
            Some(_) => unread = true,
            None => unread |= !plain(text),
        }
    }
    unread
}

/// The variable `${NAME:=…}` or `${NAME=…}` sets, from the expansion's text.
fn default_set(text: &str) -> Option<String> {
    let rest = text.strip_prefix("${")?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(end);
    (!name.is_empty() && (after.starts_with(":=") || after.starts_with('=')))
        .then(|| name.to_string())
}

/// The variables a nameref declaration (`declare -n r=CDPATH`, `typeset
/// -n`, `local -n`) makes another name for: the name it is given, and,
/// when that is only known when it runs, `CDPATH`, which moves a `cd`.
fn named_by_reference(node: Node<'_>, source: &str) -> Vec<String> {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    let nameref = children.iter().any(|child| {
        let text = unit::text(child, source);
        child.kind() != kinds::VARIABLE_ASSIGNMENT
            && text.starts_with('-')
            && !text.starts_with("--")
            && text.contains('n')
    });
    if !nameref {
        return Vec::new();
    }
    let mut names = vec!["CDPATH".to_string()];
    for child in children
        .iter()
        .filter(|child| child.kind() == kinds::VARIABLE_ASSIGNMENT)
    {
        if let Some(value) = child.child_by_field_name("value") {
            let text = unit::text(&value, source).trim_matches(['"', '\'']);
            names.push(text.split('[').next().unwrap_or(text).to_string());
        }
    }
    names
}

/// Whether `program`, one of the builtins that declare variables, may not set
/// what it is given, so that a value the line gives a variable with it is not
/// surely what the variable holds after: `local` outside a function fails (in
/// a function the line is not sure of the body anyway), and so does a builtin
/// that is given an option it does not know. Only the options that come
/// before the names are read; the options of bash's builtins that only set an
/// attribute are known, and `-f`, `-F` and `-p`, which name or print
/// functions and variables instead of setting them, are not. A word only
/// known when it runs, that is no assignment, may be an option.
pub(super) fn declaration_fails<'w>(
    program: &str,
    words: impl IntoIterator<Item = &'w Arg>,
) -> bool {
    // The letters of the options, `-` and `+` (`+x` takes an attribute off).
    let (minus, plus) = match program {
        "local" => return true,
        "export" => ("n", ""),
        "declare" | "typeset" => ("aAgilrtux", "iltux"),
        "readonly" => ("aA", ""),
        _ => return true,
    };
    for word in words {
        match word.known() {
            Some("--") => return false,
            Some("-" | "+") => return true,
            Some(option) if option.starts_with(['-', '+']) => {
                let (sign, letters) = option.split_at(1);
                let known = if sign == "-" { minus } else { plus };
                if !letters.chars().all(|letter| known.contains(letter)) {
                    return true;
                }
            }
            // A name or an assignment: the options are over.
            Some(_) => return false,
            None if word.text().contains('=') => return false,
            None => return true,
        }
    }
    false
}

/// What a declaration does to the variables it names besides setting them.
#[derive(Default)]
pub(super) struct Declared {
    /// The variables it names; `None` for one only known when it runs, which
    /// may be any.
    pub(super) names: Vec<Option<String>>,
    /// Whether an assignment to one later fails: `readonly`, `declare -r`,
    /// and `local`, which outside a function names no variable of the line.
    pub(super) locks: bool,
    /// What an assignment to one may give besides what it is given: the
    /// attributes of `declare` that change a value (`-l`, `-u`, `-i`, `-A`,
    /// `-n`).
    pub(super) attributes: Option<Attributes>,
    /// `export -n` and `declare +x`: the variables are no longer handed to
    /// the programs.
    pub(super) unexports: bool,
    /// What each `declare -n NAME=TARGET` makes `NAME` stand for; `None` for
    /// a target only known when it runs.
    pub(super) references: Vec<Option<String>>,
}

/// The variable a word of a declaration names, as the shell reads it:
/// before an `=` or `+=`, without a subscript. `None` for a word that names
/// no variable, `Some(None)` for a name only known when it runs, which may
/// be any.
pub(super) fn declared_name(word: &Arg) -> Option<Name> {
    let text = word.text();
    let name = text.split('=').next().unwrap_or(text);
    if word.known().is_none() && name.contains(['$', '`', '"', '\\', '\'']) {
        return Some(Name(None));
    }
    match plain_name(name) {
        Some(name) => Some(Name(Some(name))),
        None => word.known().is_none().then_some(Name(None)),
    }
}

/// A variable's name, or `None` for any variable (see [`declared_name`]).
pub(super) struct Name(pub(super) Option<String>);

/// `name` as a variable's name, `+` and subscript off.
pub(super) fn plain_name(name: &str) -> Option<String> {
    let name = name.strip_suffix('+').unwrap_or(name);
    let name = name.split('[').next().unwrap_or(name);
    let mut chars = name.chars();
    let first = chars.next()?;
    ((first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then(|| name.to_string())
}

/// What the declaration `program` (one of [`DECLARERS`]) given `words`
/// does to the variables it names (see [`Declared`]).
pub(super) fn effects_of_declaration(program: &str, words: &[Arg]) -> Declared {
    let mut flags = String::new();
    let mut unflags = String::new();
    // A word only known when it runs, before the names, may be an option or
    // a name.
    let mut unsure = false;
    let mut at = 0;
    while let Some(word) = words.get(at) {
        match word.known() {
            Some("--") => {
                at += 1;
                break;
            }
            Some(option) if option.len() > 1 && option.starts_with(['-', '+']) => {
                if let Some(letters) = option
                    .strip_prefix('-')
                    .filter(|rest| !rest.starts_with('-'))
                {
                    flags.push_str(letters);
                } else if let Some(letters) = option.strip_prefix('+') {
                    unflags.push_str(letters);
                }
                at += 1;
            }
            Some(_) => break,
            // A word only known when it runs, before the names, may be an
            // option.
            None if word.text().contains('=') || plain_name(word.text()).is_some() => break,
            None => {
                flags.push_str("rluA");
                unsure = true;
                at += 1;
            }
        }
    }
    // `-f`, `-F` and `-p` name functions or print.
    if flags.contains(['f', 'F', 'p']) && program != "readonly" {
        return Declared::default();
    }
    let attribute = matches!(program, "declare" | "typeset" | "local");
    let named = words.get(at..).unwrap_or_default();
    let mut names: Vec<Option<String>> = named
        .iter()
        .filter_map(declared_name)
        .map(|name| name.0)
        .collect();
    // With no name after it, the word only known when it runs may be one.
    if unsure && names.is_empty() {
        names.push(None);
    }
    let attributes = Attributes {
        lower: flags.contains('l'),
        upper: flags.contains('u'),
        other: flags.contains(['i', 'A', 'n', 'c']),
        reference: flags.contains('n'),
    };
    Declared {
        names,
        locks: matches!(program, "readonly" | "local") || (attribute && flags.contains('r')),
        attributes: (attribute && (attributes.lower || attributes.upper || attributes.other))
            .then_some(attributes),
        unexports: (program == "export" && flags.contains('n'))
            || (attribute && unflags.contains('x')),
        references: if attribute && flags.contains('n') {
            named
                .iter()
                .filter_map(|word| word.text().split_once('='))
                .map(|(_, target)| plain_name(target.trim_matches(['"', '\''])))
                .collect()
        } else {
            Vec::new()
        },
    }
}

/// The builtin `program` is once the `builtin` and `command` in front of it
/// are off, and where its own words start in `args` (`builtin` takes a `--`
/// before the name, as `command` takes its options); `None` for `command -v`
/// and `-V`, which only say what a name is.
pub(super) fn behind_builtins<'a>(
    program: Option<&'a str>,
    args: &'a [Arg],
) -> Option<(Option<&'a str>, usize)> {
    let mut at = 0;
    let mut name = program;
    while matches!(name, Some("builtin" | "command")) {
        if name == Some("command") {
            while let Some(flags) = args
                .get(at)
                .and_then(Arg::known)
                .filter(|word| word.starts_with('-'))
            {
                if flags.contains(['v', 'V']) {
                    return None;
                }
                at += 1;
            }
        }
        if name == Some("builtin") && args.get(at).and_then(Arg::known) == Some("--") {
            at += 1;
        }
        name = args.get(at).and_then(Arg::known);
        at += 1;
    }
    Some((name, at.min(args.len())))
}

/// The variable `printf` sets, and where its format starts in `words` (the
/// words after `printf`), as bash reads them: only the words before the
/// format are options, `--` ends them, and `-v NAME` or `-vNAME` is the one
/// that sets a variable (the last of them is the one). Any other word before
/// the format that starts with `-` is an invalid option, and `printf` then
/// sets nothing, as it does with no `-v` and with no format, so `None`. The
/// first word that is not an option, or that is only known when it runs, is
/// the format.
pub(super) fn printf_variable(words: &[Arg]) -> Option<(Arg, usize)> {
    let mut variable = None;
    let mut at = 0;
    while let Some(text) = words.get(at).and_then(Arg::known) {
        if text == "--" {
            at += 1;
            break;
        }
        if !text.starts_with('-') || text == "-" {
            break;
        }
        match text.strip_prefix("-v") {
            Some("") => {
                variable = Some(words.get(at + 1)?.clone());
                at += 2;
            }
            Some(name) => {
                variable = Some(Arg::Known(name.to_string()));
                at += 1;
            }
            None => return None,
        }
    }
    // With no format, `printf` only says how it is used.
    variable
        .filter(|_| at < words.len())
        .map(|variable| (variable, at))
}

/// The word before the format of `printf` that is only known when it runs, when
/// it may be `-v` and so make `printf` set the variable the word after it names
/// (`printf "$o" NAME %s x`, with `o=-v`): given the words after `printf`, the
/// first word of its options that is only known when it runs, when a name and a
/// format follow it and the name is one only known when it runs, or one a
/// program reads ([`reads_variable`]). The words before it are read as
/// [`printf_variable`] reads them.
pub(super) fn printf_option_unknown(words: &[Arg]) -> Option<&Arg> {
    let mut at = 0;
    loop {
        let word = words.get(at)?;
        let Some(text) = word.known() else {
            let name = words.get(at + 1)?;
            words.get(at + 2)?;
            return name.known().is_none_or(reads_variable).then_some(word);
        };
        if text == "--" || text == "-" || !text.starts_with('-') {
            return None;
        }
        match text.strip_prefix("-v") {
            Some("") => at += 2,
            Some(_) => at += 1,
            None => return None,
        }
    }
}

/// Whether the variable `name` (an element of an array is the variable) is one
/// that the guard keeps the value of for the programs after it: the file a shell
/// runs first, a function a bash imports, `NODE_OPTIONS`, `PYTHONPATH`, the
/// options of `zip` and the variables a program reads as arguments or as a
/// command.
fn reads_variable(name: &str) -> bool {
    let name = name.split('[').next().unwrap_or(name);
    startup::named_file(name)
        || startup::function_variable(name, false)
        || matches!(name, "NODE_OPTIONS" | "PYTHONPATH" | "ZIPOPT" | "ZIP")
        || unit::read_as_arguments(name)
}

/// What `printf` puts in the variable of `-v NAME`, given the words after the
/// options (see [`printf_variable`]): its format and what it prints for them
/// when every word is known and the format is plain text, `%s` and `%%`;
/// otherwise only known when it runs.
pub(super) fn printf_value(words: &[Arg]) -> Arg {
    let mut texts = Vec::new();
    for word in words {
        match word.known() {
            Some(text) => texts.push(text),
            None => return Arg::Unknown(word.text().to_string()),
        }
    }
    let Some((format, given)) = texts.split_first() else {
        return Arg::Unknown(String::new());
    };
    printf_text(format, given).map_or_else(|| Arg::Unknown(format.to_string()), Arg::Known)
}

/// The text `printf FORMAT WORDS…` prints, when `format` holds no escape and
/// no conversion but `%s` and `%%`: the format again for the words it did not
/// use, and an empty string for a word it lacks. What it prints is the format
/// as many times as it takes for the words, so a format and words of a line
/// that make more than the longest line (`unit::MAX_LEN`) are not printed
/// here: `None`, only known when it runs, before any of it is built.
fn printf_text(format: &str, words: &[&str]) -> Option<String> {
    if format.contains('\\') {
        return None;
    }
    // Each part of the format: its text and whether a word follows it.
    let mut parts: Vec<(String, bool)> = Vec::new();
    let mut text = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => text.push('%'),
            Some('s') => parts.push((std::mem::take(&mut text), true)),
            _ => return None,
        }
    }
    parts.push((text, false));
    let slots = parts.iter().filter(|(_, word)| *word).count();
    let passes = if slots == 0 {
        1
    } else {
        words.len().div_ceil(slots).max(1)
    };
    if passes.saturating_mul(format.len()) > unit::MAX_LEN {
        return None;
    }
    let mut out = String::new();
    let mut next = 0;
    for _ in 0..passes {
        for (text, word) in &parts {
            out.push_str(text);
            if *word {
                out.push_str(words.get(next).copied().unwrap_or_default());
                next += 1;
            }
        }
    }
    Some(out)
}

/// Whether `node` is a numeric comparison of a `[[ … ]]` (`-eq`, `-ne`, `-lt`,
/// `-le`, `-gt`, `-ge`), one of whose operands, as written, assigns: bash reads
/// the operands as arithmetic, so `[[ x=1 -eq 1 ]]` and `[[ a[x=1] -eq 1 ]]`
/// set `x`, as `(( x=1 ))` does. An operand that is an arithmetic expansion
/// is read where it stands.
pub(super) fn assigns_in_test(node: Node<'_>, source: &str) -> bool {
    node.kind() == kinds::BINARY_EXPRESSION
        && node
            .child_by_field_name("operator")
            .is_some_and(|operator| {
                matches!(
                    unit::text(&operator, source),
                    "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge"
                )
            })
        && ["left", "right"].into_iter().any(|side| {
            node.child_by_field_name(side).is_some_and(|operand| {
                let text = unit::text(&operand, source);
                operand.kind() != kinds::ARITHMETIC_EXPANSION
                    && (text.contains('=') || text.contains("++") || text.contains("--"))
            })
        })
}

/// Where in `words`, the arguments of a builtin, the variables that its
/// options `sets` name are: the word and the byte of it the name starts at.
/// The options are the words before the first that is not one (`--` ends
/// them), each a run of letters, and `takes` are the letters that take an
/// argument, the rest of the word or else the next word. `wait -p NAME`,
/// `wait -fp NAME`, `wait -pNAME`.
pub(super) fn option_variables(words: &[Arg], takes: &str, sets: char) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(flags) = words
        .get(at)
        .and_then(Arg::known)
        .and_then(|word| word.strip_prefix('-'))
        .filter(|flags| !matches!(*flags, "" | "-"))
    {
        let mut next = at + 1;
        if let Some((offset, flag)) = flags.char_indices().find(|(_, flag)| takes.contains(*flag)) {
            let from = offset + flag.len_utf8();
            let attached = from < flags.len();
            if flag == sets {
                found.push(if attached {
                    (at, 1 + from)
                } else {
                    (at + 1, 0)
                });
            }
            if !attached {
                next = at + 2;
            }
        }
        at = next;
    }
    found
}

/// Where in `words`, the arguments of `zparseopts`, the arrays it sets are:
/// the word after `-a` and `-A`, the part after the last `=` of each word that
/// has one (a spec: `a=NAME`, `-flag:=NAME`), and any word only known when it
/// runs, which may be one.
pub(super) fn zparseopts_arrays(words: &[Arg]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for (at, word) in words.iter().enumerate() {
        match word.known() {
            None => found.push((at, 0)),
            Some("-a" | "-A") => found.push((at + 1, 0)),
            Some(text) => {
                if let Some((before, _)) = text.rsplit_once('=') {
                    found.push((at, before.len() + 1));
                }
            }
        }
    }
    found
}

/// The variables a builtin that is not an assignment sets: `printf -v
/// NAME`, the array of `mapfile` and `readarray`, and the variable of
/// `getopts`. Any word that is not an option may be one.
pub(super) fn names_set_by_builtin(node: Node<'_>, source: &str) -> Vec<String> {
    if node.kind() != kinds::COMMAND {
        return Vec::new();
    }
    let Some(name) = node.child_by_field_name("name") else {
        return Vec::new();
    };
    let program = unit::text(&name, source);
    let mut cursor = node.walk();
    let args: Vec<&str> = node
        .children_by_field_name("argument", &mut cursor)
        .map(|arg| unit::text(&arg, source).trim_matches(['"', '\'']))
        .collect();
    // A name only known when it runs may be `CDPATH`.
    let bare = |text: &str| {
        if text.contains(['$', '`']) {
            "CDPATH".to_string()
        } else {
            text.split('[').next().unwrap_or(text).to_string()
        }
    };
    match program {
        "printf" => {
            let mut names = Vec::new();
            for (at, arg) in args.iter().enumerate() {
                if *arg == "-v" {
                    names.extend(args.get(at + 1).map(|name| bare(name)));
                } else if let Some(name) = arg.strip_prefix("-v") {
                    names.push(bare(name));
                }
            }
            names
        }
        "mapfile" | "readarray" | "getopts" => args
            .iter()
            .filter(|arg| !arg.starts_with('-'))
            .map(|arg| bare(arg))
            .collect(),
        _ => Vec::new(),
    }
}

/// The variable of a `for` statement, or the names a `read` is given.
fn loop_variables(node: Node<'_>, source: &str) -> Vec<String> {
    match node.kind() {
        kinds::FOR_STATEMENT => node
            .child_by_field_name("variable")
            .map(|name| unit::text(&name, source).to_string())
            .into_iter()
            .collect(),
        kinds::COMMAND
            if node
                .child_by_field_name("name")
                .is_some_and(|name| unit::text(&name, source) == "read") =>
        {
            let mut cursor = node.walk();
            node.children_by_field_name("argument", &mut cursor)
                .map(|arg| unit::text(&arg, source).to_string())
                .filter(|arg| !arg.starts_with('-'))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Whether `body` may set `name`, or define a function, which runs later: an
/// assignment, `unset`, a loop of the same name, an arithmetic assignment or
/// increment, `${name:=…}`, or a declaration that mentions it.
pub(super) fn reassigns(body: Node<'_>, name: &str, source: &str) -> bool {
    let mut found = false;
    let set = format!("${{{name}");
    unit::for_each_node(body, |node| {
        let text = unit::text(&node, source);
        found |= match node.kind() {
            kinds::FUNCTION_DEFINITION => true,
            kinds::VARIABLE_ASSIGNMENT => node
                .child_by_field_name("name")
                .is_some_and(|assigned| unit::text(&assigned, source) == name),
            kinds::UNSET_COMMAND => text.split_whitespace().any(|word| word == name),
            kinds::FOR_STATEMENT => node
                .child_by_field_name("variable")
                .is_some_and(|inner| unit::text(&inner, source) == name),
            kinds::BINARY_EXPRESSION => {
                node.child_by_field_name("left")
                    .is_some_and(|left| unit::text(&left, source) == name)
                    && node.children(&mut node.walk()).any(|part| {
                        !part.is_named() && {
                            let operator = unit::text(&part, source);
                            operator.ends_with('=')
                                && !matches!(operator, "==" | "!=" | "<=" | ">=")
                        }
                    })
            }
            kinds::POSTFIX_EXPRESSION | kinds::UNARY_EXPRESSION => {
                text.contains(name) && (text.contains("++") || text.contains("--"))
            }
            kinds::EXPANSION => text
                .strip_prefix(set.as_str())
                .is_some_and(|rest| rest.starts_with(":=") || rest.starts_with('=')),
            kinds::DECLARATION_COMMAND => text.contains(name),
            _ => false,
        };
    });
    found
}

/// The nodes a chain of `&&`, `||` and `|` is made of, around the commands
/// in it: zsh's short `repeat N cmd` repeats the chain `cmd` starts.
pub(super) const CHAINS: [&str; 4] = [
    kinds::LIST,
    kinds::PIPELINE,
    kinds::NEGATED_COMMAND,
    kinds::REDIRECTED_STATEMENT,
];

/// The kinds of node that are a statement of their own: the right side of
/// an `&&` after one runs when it succeeded, whatever a `cd` before it did
/// (see [`Split::statement`]).
pub(super) const STATEMENTS: [&str; 18] = [
    kinds::COMMAND,
    kinds::REDIRECTED_STATEMENT,
    kinds::VARIABLE_ASSIGNMENT,
    kinds::VARIABLE_ASSIGNMENTS,
    kinds::DECLARATION_COMMAND,
    kinds::UNSET_COMMAND,
    kinds::TEST_COMMAND,
    kinds::NEGATED_COMMAND,
    kinds::LIST,
    kinds::PIPELINE,
    kinds::SUBSHELL,
    kinds::COMPOUND_STATEMENT,
    kinds::IF_STATEMENT,
    kinds::CASE_STATEMENT,
    kinds::WHILE_STATEMENT,
    kinds::FOR_STATEMENT,
    kinds::C_STYLE_FOR_STATEMENT,
    kinds::FUNCTION_DEFINITION,
];

/// Whether `name`, a command's name, is a bare `word`: `}`, the reserved
/// word that closes a group, or `done`, the one that closes a loop's list,
/// which the grammar reads as a command when it did not see the group or
/// the list open (`coproc { ls; }`, `repeat 3 do ls; done`). A quoted `'}'`
/// is a program's name.
pub(super) fn bare_word(name: Node<'_>, source: &str, word: &str) -> bool {
    name.named_child_count() == 1
        && name
            .named_child(0)
            .is_some_and(|child| child.kind() == kinds::WORD && unit::text(&child, source) == word)
}
