//! The walk's side of [`crate::values`]: the values a line gives its
//! variables, read from the tree before the walk, and the places the walk
//! finds that read a value again as code (arithmetic, `${!x}`, `${x@P}`, a
//! subscript in a variable's name), or read quoted text as code where the
//! grammar does not (single quotes in a `${…}` word inside double quotes, an
//! escaped backtick inside backticks).

use tree_sitter::Node;

use super::{Walker, OPAQUE};
use crate::posix::kinds;
use crate::startup;
use crate::unit::{self, Arg};
use crate::values::{self, Value};

mod arithmetic;
mod expansions;
mod reads;

/// The tests of `[[ … ]]` that read both sides as arithmetic.
const ARITHMETIC_TESTS: [&str; 6] = ["-eq", "-ne", "-lt", "-le", "-gt", "-ge"];

/// The kinds of node whose text runs, or names a value, only when it runs.
const EXPANDING: [&str; 4] = [
    kinds::SIMPLE_EXPANSION,
    kinds::EXPANSION,
    kinds::COMMAND_SUBSTITUTION,
    kinds::PROCESS_SUBSTITUTION,
];

/// The special parameters whose value is always a number: the status, the
/// count of arguments, and process ids.
const NUMBERS: [&str; 4] = ["?", "#", "$", "!"];

/// The variables bash gives a number each time they are read, as long as the
/// line does not unset or declare them, which takes that away.
pub(super) const COUNTERS: [&str; 9] = [
    "RANDOM",
    "SRANDOM",
    "SECONDS",
    "EPOCHSECONDS",
    "LINENO",
    "BASHPID",
    "PPID",
    "UID",
    "EUID",
];

/// The builtins that set the variables they are given by name, and read a
/// subscript in the name as arithmetic.
const SETTERS: [&str; 5] = ["read", "mapfile", "readarray", "printf", "getopts"];

/// The builtins that declare variables.
const DECLARERS: [&str; 5] = ["declare", "typeset", "local", "export", "readonly"];

/// The attributes a `declare` gives the variables it names.
#[derive(Default, Clone, Copy)]
struct Attributes {
    /// `-i`: each value is read as arithmetic.
    integer: bool,
    /// `-A`: the keys of the array are text.
    associative: bool,
    /// `-n`: the value names another variable.
    reference: bool,
}

impl Attributes {
    /// The attributes the option words `words` of `program`, one of
    /// [`DECLARERS`], give. `export -n` takes the export away, and gives no
    /// reference.
    fn of<'w>(program: &str, words: impl IntoIterator<Item = &'w str>) -> Self {
        let mut found = Self::default();
        for word in words {
            if word.starts_with('-') && !word.starts_with("--") {
                found.integer |= word.contains('i');
                found.associative |= word.contains('A');
                found.reference |= word.contains('n') && program != "export";
            }
        }
        found
    }
}

impl Walker<'_> {
    /// Note the value `node` gives a variable, if it gives one: an
    /// assignment (also after `declare` and the like, and `+=`), the words of
    /// a `for` loop, a `${x:=v}`, the positional parameters `set --` and a
    /// call of a function the line defines give, and a value only known when
    /// it runs from `read`, `mapfile`, `printf -v` and `getopts`. Every node
    /// of the line is handed here before the walk, and which value reaches a
    /// read is not worked out: every value counts.
    pub(super) fn note_value(&mut self, node: Node<'_>) {
        match node.kind() {
            kinds::VARIABLE_ASSIGNMENT => self.note_assignment(node),
            kinds::FOR_STATEMENT => self.note_loop(node),
            kinds::DECLARATION_COMMAND => self.note_declaration(node),
            kinds::COMMAND => self.note_command(node),
            kinds::EXPANSION => {
                self.note_default(node);
                self.note_alternative(node);
            }
            kinds::FUNCTION_DEFINITION => {
                if let Some(name) = node.child_by_field_name("name") {
                    let name = unit::text(&name, self.source).to_string();
                    self.functions.insert(name);
                }
            }
            _ => {}
        }
    }

    /// After every node was noted: what a `shift` does to the positional
    /// parameters.
    pub(super) fn noted(&mut self) {
        self.split.variables.values.settle();
    }

    /// Note that `node` gives `name` the value `value`: kept for every read
    /// of `name`, and for the walk to read again where `node` runs, when
    /// `name` has the integer attribute or is a reference.
    fn record(&mut self, node: Node<'_>, name: &str, value: Value) {
        // `IFS=: cmd` sets it for `cmd` only, and the shell still splits the
        // words of the line at what it was.
        if name == "IFS" && !Self::is_prefix(node) {
            self.split.variables.values.set_ifs(&value);
        }
        self.split.variables.values.add(name, value.clone());
        self.sets
            .entry(node.id())
            .or_default()
            .push((name.to_string(), value));
    }

    /// Whether `node` is an assignment before a command (`IFS=: cmd`), which
    /// the command alone sees, and not one the shell makes.
    fn is_prefix(node: Node<'_>) -> bool {
        node.kind() == kinds::VARIABLE_ASSIGNMENT
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == kinds::COMMAND)
    }

    /// The name an assignment sets, without a subscript: `a[i]=x` sets `a`.
    fn assigned_name(&self, name: Node<'_>) -> String {
        let name = match name.kind() {
            kinds::SUBSCRIPT => name.child_by_field_name("name").unwrap_or(name),
            _ => name,
        };
        unit::text(&name, self.source).to_string()
    }

    fn note_assignment(&mut self, node: Node<'_>) {
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        let name = self.assigned_name(name);
        let mut cursor = node.walk();
        let appends = node
            .children(&mut cursor)
            .any(|child| !child.is_named() && unit::text(&child, self.source) == "+=");
        let found: Vec<Value> = match node.child_by_field_name("value") {
            None => vec![Value::Text(String::new())],
            Some(array) if array.kind() == kinds::ARRAY => {
                let mut cursor = array.walk();
                array
                    .named_children(&mut cursor)
                    .map(|element| match self.value(element) {
                        // `[k]=v`: the value is `v`.
                        Value::Text(text) => match text
                            .strip_prefix('[')
                            .and_then(|keyed| keyed.split_once("]="))
                        {
                            Some((_, value)) => Value::Text(value.to_string()),
                            None => Value::Text(text),
                        },
                        unknown @ Value::Unknown(_) => unknown,
                    })
                    .collect()
            }
            // An assignment in `for (( ))` whose value is the next one
            // (`x=y=0`) holds what that one gives, read here as only known
            // when it runs, and written as the start of the next one (`y=…`):
            // kept as the rest of the chain at each, a chain at the length
            // limit copied the square of its length.
            Some(inner) if inner.kind() == kinds::VARIABLE_ASSIGNMENT => {
                let next = inner
                    .child_by_field_name("name")
                    .map_or("", |name| unit::text(&name, self.source));
                vec![Value::Unknown(format!("{next}=…"))]
            }
            // The grammar may end a word early, before a backslash it reads
            // apart (`x=a[\$\(rm\ x\)]`): what the shell reads is more.
            Some(value) if !self.ends_word(value) => {
                vec![Value::Unknown(unit::text(&value, self.source).to_string())]
            }
            Some(value) => {
                let found = self.value(value);
                self.note_made(&name, value, &found, appends);
                vec![found]
            }
        };
        for value in found {
            let value = if appends {
                Self::appended(&self.split.variables.values.texts(&name), value)
            } else {
                value
            };
            self.record(node, &name, value);
        }
    }

    /// Note that `node`, a word that gives `name` the value `value`, is made
    /// of other variables when `value` is only known when it runs because it
    /// expands them (`y=$x`, `z="$y/id_rsa"`): a command that expands `name`
    /// is read with the values the line gives those variables.
    /// With `append`, for `name+=…`, what each text it held, or none, comes
    /// to with this added.
    fn note_made(&mut self, name: &str, node: Node<'_>, value: &Value, append: bool) {
        if !matches!(value, Value::Unknown(_))
            || !matches!(
                node.kind(),
                kinds::SIMPLE_EXPANSION
                    | kinds::EXPANSION
                    | kinds::STRING
                    | kinds::CONCATENATION
                    | kinds::WORD
            )
        {
            return;
        }
        let arg = self.arg(node);
        self.split.variables.values.add_made(name, &arg, append);
    }

    /// Whether the word `node` ends where the shell ends it: at the end of
    /// the line, or before a blank or an operator.
    fn ends_word(&self, node: Node<'_>) -> bool {
        self.source
            .get(node.end_byte()..)
            .and_then(|rest| rest.chars().next())
            .is_none_or(|next| {
                next.is_whitespace()
                    || matches!(next, ';' | '&' | '|' | '(' | ')' | '<' | '>' | '`')
            })
    }

    /// `name+=value`: the value is what it held, then this. Pieces may join
    /// into a `$(` none of them holds (`x='$'; x+='(cmd)'`), so a `$` or a
    /// backtick in any piece makes it only known when it runs.
    fn appended((texts, unknown): &(Vec<String>, bool), value: Value) -> Value {
        let Value::Text(added) = value else {
            return value;
        };
        let joined: String = texts
            .iter()
            .map(String::as_str)
            .chain([added.as_str()])
            .collect();
        if *unknown || joined.contains(['$', '`']) {
            Value::Unknown(joined)
        } else {
            Value::Text(joined)
        }
    }

    /// The value `node`, the right side of an assignment, gives: its text,
    /// with an arithmetic expansion and a parameter that is always a number
    /// (`$?`, `$#`, `${#a[@]}`, `$RANDOM`) taken as a number, or only known
    /// when it runs when anything else in it expands. An unquoted backslash
    /// before a `$` or a backtick is only known when it runs too.
    fn value(&self, node: Node<'_>) -> Value {
        let written = unit::text(&node, self.source);
        if self.is_number(node) {
            return Value::Text("0".to_string());
        }
        // `$'…'` is the text its escapes make, a newline or a tab among them.
        if node.kind() == kinds::ANSI_C_STRING {
            return crate::brace::ansi_text(written)
                .map_or_else(|| Value::Unknown(written.to_string()), Value::Text);
        }
        // Any other node is a value only known when it runs, whatever it
        // holds, so it is not walked: an assignment in `for (( ))` gives
        // the next one as its value (`x=x=…=0`), and walked from each, a
        // chain at the length limit took seconds.
        if !matches!(
            node.kind(),
            kinds::ARITHMETIC_EXPANSION
                | kinds::RAW_STRING
                | kinds::STRING
                | kinds::CONCATENATION
                | kinds::WORD
                | kinds::NUMBER
        ) {
            return Value::Unknown(written.to_string());
        }
        let mut expands = false;
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if at.kind() == kinds::ARITHMETIC_EXPANSION || self.is_number(at) {
                continue;
            }
            expands |= EXPANDING.contains(&at.kind());
            let mut cursor = at.walk();
            stack.extend(at.named_children(&mut cursor));
        }
        if expands {
            // A value that expands the home directory and nothing else is the
            // path it spells.
            if self.expands_only_home(node) {
                if let Arg::Known(text) = self.arg(node) {
                    return Value::Text(text);
                }
            }
            return Value::Unknown(written.to_string());
        }
        // The grammar may read a word with such a backslash apart
        // (`a[\$\(rm\ x\)]`), so its text is not what the shell reads.
        let escaped = matches!(node.kind(), kinds::WORD | kinds::CONCATENATION)
            && (written.contains("\\$") || written.contains("\\`"));
        if escaped {
            return Value::Unknown(written.to_string());
        }
        match node.kind() {
            kinds::ARITHMETIC_EXPANSION => Value::Text("0".to_string()),
            kinds::RAW_STRING
            | kinds::STRING
            | kinds::CONCATENATION
            | kinds::WORD
            | kinds::NUMBER => match self.arg(node) {
                Arg::Known(text) => Value::Text(text),
                Arg::Template { text, .. } => Value::Text(text.replace(OPAQUE, "0")),
                Arg::Unknown(_) | Arg::Input | Arg::Null => Value::Unknown(written.to_string()),
            },
            _ => Value::Unknown(written.to_string()),
        }
    }

    /// Whether the only expansions in `node` are the home directory's
    /// variable, `$HOME` or `${HOME}`, which the guard reads as `~` while the
    /// line does not set it.
    fn expands_only_home(&self, node: Node<'_>) -> bool {
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if EXPANDING.contains(&at.kind()) {
                if !matches!(at.kind(), kinds::SIMPLE_EXPANSION | kinds::EXPANSION)
                    || !matches!(unit::text(&at, self.source), "$HOME" | "${HOME}")
                {
                    return false;
                }
                continue;
            }
            let mut cursor = at.walk();
            stack.extend(at.named_children(&mut cursor));
        }
        !self.split.reassigned("HOME")
    }

    /// Whether `node` is a parameter whose value is always a number, alone or
    /// alone in double quotes: `$?`, `$#`, `$$`, `$!`, a length (`${#x}`,
    /// `${#a[@]}`), or a counter such as `$RANDOM` that the line names
    /// nowhere but in a read of it.
    fn is_number(&self, node: Node<'_>) -> bool {
        let node = match node.kind() {
            kinds::STRING if node.named_child_count() == 1 => match node.named_child(0) {
                Some(inner) => inner,
                None => return false,
            },
            _ => node,
        };
        if !matches!(node.kind(), kinds::SIMPLE_EXPANSION | kinds::EXPANSION) {
            return false;
        }
        let text = unit::text(&node, self.source);
        let Some(inner) = text
            .strip_prefix("${")
            .and_then(|inner| inner.strip_suffix('}'))
            .or_else(|| text.strip_prefix('$'))
        else {
            return false;
        };
        NUMBERS.contains(&inner)
            || text.starts_with("${#")
                && inner[1..].bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'[' | b']' | b'@' | b'*')
                })
            || self.only_read(inner)
    }

    /// Whether `name`, one of the [`COUNTERS`], is named by the line only
    /// where it reads it (`$name`, `${name}`): not where it unsets, declares
    /// or sets it. Each counter is looked for in the line once, however many
    /// assignments ask: a search of the line for each made the work grow with
    /// the square of a line of assignments of `$RANDOM`.
    fn only_read(&self, name: &str) -> bool {
        let Some(at) = COUNTERS.iter().position(|counter| *counter == name) else {
            return false;
        };
        self.counters.get_or_init(|| {
            COUNTERS.map(|counter| {
                let all = self.source.matches(counter).count();
                let read = self.source.matches(&format!("${counter}")).count()
                    + self.source.matches(&format!("${{{counter}}}")).count();
                all == read
            })
        })[at]
    }

    /// `for x in a b c`: each word, or a value only known when it runs for a
    /// word that expands or matches names (`*.txt`), and for a loop over the
    /// arguments (`for x; do`). A range of numbers (`{1..5}`) is numbers.
    fn note_loop(&mut self, node: Node<'_>) {
        let Some(name) = node.child_by_field_name("variable") else {
            return;
        };
        let name = unit::text(&name, self.source).to_string();
        let mut cursor = node.walk();
        let words: Vec<Node<'_>> = node.children_by_field_name("value", &mut cursor).collect();
        if words.is_empty() {
            let written = unit::text(&node, self.source).to_string();
            self.record(node, &name, Value::Unknown(written));
        }
        for word in words {
            let value = if word.kind() == kinds::BRACE_EXPRESSION {
                let mut cursor = word.walk();
                let numbers = word
                    .named_children(&mut cursor)
                    .all(|part| part.kind() == kinds::NUMBER);
                if numbers {
                    Value::Text("0".to_string())
                } else {
                    Value::Unknown(unit::text(&word, self.source).to_string())
                }
            } else {
                match self.value(word) {
                    Value::Text(text)
                        if word.kind() != kinds::RAW_STRING && text.contains(['*', '?', '[']) =>
                    {
                        Value::Unknown(text)
                    }
                    value => value,
                }
            };
            self.note_made(&name, word, &value, false);
            self.record(node, &name, value);
        }
    }

    /// `declare -i n`, `local -A m`, `declare -n r=…`: the attributes of the
    /// variables named, and a quoted assignment (`export "x=…"`), which the
    /// grammar reads as a string.
    fn note_declaration(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let program = node
            .child(0)
            .map_or("", |keyword| unit::text(&keyword, self.source));
        let attributes = Attributes::of(
            program,
            children.iter().map(|child| unit::text(child, self.source)),
        );
        for child in children {
            match child.kind() {
                kinds::VARIABLE_ASSIGNMENT | kinds::VARIABLE_NAME => {
                    let name = child.child_by_field_name("name").unwrap_or(child);
                    let name = self.assigned_name(name);
                    self.attribute(&name, attributes);
                }
                _ => {
                    let arg = self.arg(child);
                    self.declared_word(child, &arg, attributes);
                }
            }
        }
    }

    /// Give `name` the attributes `attributes` say.
    fn attribute(&mut self, name: &str, attributes: Attributes) {
        if attributes.integer {
            self.split.variables.values.integer(name);
        }
        if attributes.associative {
            self.split.variables.values.associative(name);
        }
        if attributes.reference {
            self.split.variables.values.reference(name);
        }
    }

    /// A word `declare` reads that is not a plain assignment to the grammar:
    /// `"x=…"`, or every word of a `declare` behind `builtin` or `command`.
    fn declared_word(&mut self, node: Node<'_>, arg: &Arg, attributes: Attributes) {
        if let Some(name) = arg.known().filter(|word| !word.starts_with(['-', '+'])) {
            let name = name.split('[').next().unwrap_or_default().to_string();
            if !name.contains('=') {
                self.attribute(&name, attributes);
            }
        }
        let Some((name, value)) = startup::word(arg) else {
            return;
        };
        let name = name.split('[').next().unwrap_or_default().to_string();
        let value = match value {
            Arg::Known(text) => Value::Text(text),
            other => {
                self.split.variables.values.add_made(&name, &other, false);
                Value::Unknown(other.text().to_string())
            }
        };
        self.attribute(&name, attributes);
        self.record(node, &name, value);
    }

    /// The program `command` runs once `builtin` and `command` are taken off
    /// and its name is read as the shell reads it (`\let`, `'let'`), and the
    /// words it is given. `None` when the name is only known when it runs, or
    /// for `command -v`, which only says what the program is.
    fn program<'t>(&self, command: Node<'t>) -> Option<(String, Vec<Node<'t>>)> {
        let name = command.child_by_field_name("name")?;
        let mut program = self.arg(name).known()?.to_string();
        let mut cursor = command.walk();
        let args: Vec<Node<'t>> = command
            .children_by_field_name("argument", &mut cursor)
            .collect();
        let mut at = 0;
        while matches!(program.as_str(), "builtin" | "command") {
            if program == "command" {
                while let Some(flag) = args
                    .get(at)
                    .map(|arg| self.arg(*arg))
                    .filter(|arg| arg.known().is_some_and(|word| word.starts_with('-')))
                {
                    if flag.text().contains(['v', 'V']) {
                        return None;
                    }
                    at += 1;
                }
            }
            program = self.arg(*args.get(at)?).known()?.to_string();
            at += 1;
        }
        Some((program, args.get(at..).unwrap_or_default().to_vec()))
    }

    /// The names `program`, one of [`SETTERS`], sets from its words `args`,
    /// as written: `read x`, `mapfile x`, `printf -v x …`, `getopts o x`.
    fn set_names(&self, program: &str, args: &[Node<'_>]) -> Vec<String> {
        let words: Vec<String> = args
            .iter()
            .map(|arg| match self.arg(*arg) {
                Arg::Known(text) => text,
                _ => unit::text(arg, self.source).to_string(),
            })
            .collect();
        match program {
            "read" | "mapfile" | "readarray" => words
                .into_iter()
                .filter(|word| !word.starts_with('-'))
                .collect(),
            "printf" => words
                .iter()
                .enumerate()
                .filter_map(|(at, word)| match word.as_str() {
                    "-v" => words.get(at + 1).cloned(),
                    _ => word
                        .strip_prefix("-v")
                        .filter(|name| !name.is_empty())
                        .map(str::to_string),
                })
                .collect(),
            "getopts" => words.get(1).cloned().into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// A command that sets variables: `read x` and the other [`SETTERS`]
    /// give a value only known when it runs; `declare` behind `builtin` or
    /// `command` declares as `declare` does; `set -- a b` and a call of a
    /// function the line defines give the positional parameters; `shift`
    /// moves them.
    fn note_command(&mut self, node: Node<'_>) {
        let Some((program, args)) = self.program(node) else {
            return;
        };
        let written = unit::text(&node, self.source).to_string();
        if SETTERS.contains(&program.as_str()) {
            // What `printf -v NAME` puts in the variable, when the line
            // writes it out, is a value besides the one only known when it
            // runs (the variable may be an integer, which reads it as an
            // expression).
            if program == "printf" {
                let words: Vec<Arg> = args.iter().map(|arg| self.arg(*arg)).collect();
                if let Some((variable, from)) = super::printf_variable(&words) {
                    if let (Some(name), Arg::Known(text)) = (
                        variable.known(),
                        super::printf_value(words.get(from..).unwrap_or_default()),
                    ) {
                        let name = name.split('[').next().unwrap_or_default().to_string();
                        self.record(node, &name, Value::Text(text));
                    }
                }
            }
            for name in self.set_names(&program, &args) {
                let name = name.split('[').next().unwrap_or_default().to_string();
                self.record(node, &name, Value::Unknown(written.clone()));
            }
        } else if DECLARERS.contains(&program.as_str()) {
            let words: Vec<Arg> = args.iter().map(|arg| self.arg(*arg)).collect();
            let attributes = Attributes::of(&program, words.iter().filter_map(Arg::known));
            for word in &words {
                self.declared_word(node, word, attributes);
            }
        } else if program == "shift" {
            self.split.variables.values.shifted = true;
        } else if program == "set" {
            let mut at = 0;
            let mut given = false;
            while let Some(arg) = args.get(at) {
                let word = self.arg(*arg);
                let word = word.known().unwrap_or_default();
                if word == "--" || word == "-" {
                    at += 1;
                    given = true;
                    break;
                }
                if word.len() > 1 && word.starts_with(['-', '+']) {
                    at += if word.contains('o') { 2 } else { 1 };
                    continue;
                }
                given = true;
                break;
            }
            if given {
                self.positional(node, args.get(at..).unwrap_or_default());
            }
        } else if self.functions.contains(&program) {
            self.positional(node, &args);
        }
    }

    /// The positional parameters `words` give, from `$1` on, each also under
    /// [`values::POSITIONAL`] for `$@` and `$*`.
    fn positional(&mut self, node: Node<'_>, words: &[Node<'_>]) {
        for (at, word) in words.iter().enumerate() {
            let value = self.value(*word);
            self.record(node, &(at + 1).to_string(), value.clone());
            self.record(node, values::POSITIONAL, value);
        }
    }

    /// `${x:-w}`, `${x-w}`, `${x:=w}`, `${x=w}`, `${x:+w}` and `${x+w}` come
    /// to `w` where the variable has no value (or has one), and in an agent's
    /// shell it usually has none. The word is kept as a value of the
    /// expansion as it is written, which a word that expands it is read with.
    /// A word that is another such expansion is read as that one is, and one
    /// that holds code is only known when it runs, so it is not kept.
    fn note_alternative(&mut self, node: Node<'_>) {
        let mut at = node;
        loop {
            let site = unit::text(&at, self.source);
            if values::defaulted(site).is_none_or(|form| !form.word) {
                return;
            }
            let Some(word) = at.named_child(1) else {
                return;
            };
            if word.kind() == kinds::EXPANSION {
                at = word;
                continue;
            }
            // The grammar reads a word with a blank as more nodes, so the
            // text is the word when nothing in it is quoted or expanded.
            let written = unit::text(&word, self.source);
            let value = if written.contains(['\'', '"', '\\', '$', '`']) {
                self.value(word)
            } else {
                Value::Text(written.to_string())
            };
            let key = unit::text(&node, self.source).to_string();
            self.note_made(&key, word, &value, false);
            self.record(node, &key, value);
            return;
        }
    }

    /// `${x:=v}` and `${x=v}` set `x` to `v` when it has no value: a word
    /// written out plainly, or a value only known when it runs.
    fn note_default(&mut self, node: Node<'_>) {
        let Some((name, rest)) = Self::parts(unit::text(&node, self.source)) else {
            return;
        };
        if name.bang || name.special {
            return;
        }
        let Some(word) = rest.strip_prefix(":=").or_else(|| rest.strip_prefix('=')) else {
            return;
        };
        let value = if word.contains(['\'', '"', '\\', '$', '`']) {
            Value::Unknown(word.to_string())
        } else {
            Value::Text(word.to_string())
        };
        self.record(node, name.name, value);
    }
}
