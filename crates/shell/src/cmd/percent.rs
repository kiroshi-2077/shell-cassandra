//! How cmd reads a command line before it splits it: the first phase puts the
//! value of each `%name%` in, and only then does cmd read the quotes, the
//! carets and the operators of what is left. A variable whose value is only
//! known when the line runs may hold any of them, and where a pair of `%`
//! starts depends on which names are defined.

/// What cmd's first phase leaves of a text, as far as the text says.
pub(super) struct Phase {
    /// The first of the characters searched for outside every `%…%`,
    /// wherever the quotes and carets are.
    pub(super) first: Option<usize>,
    /// The first of them outside double quotes and not escaped with a `^`.
    pub(super) unquoted: Option<usize>,
    /// Where each `"` a `^` escapes is: cmd takes it for a character and
    /// opens no quoted text with it.
    pub(super) escaped: Vec<usize>,
    /// Where each `\r` and `\n` a `^` joins to the next line is: cmd reads
    /// the line as one.
    pub(super) joined: Vec<usize>,
    /// Whether a `^` joins a line to the next and a line break comes right
    /// after it: the caret escapes that one, and how cmd reads the word it is
    /// in is not known.
    pub(super) escaped_break: bool,
    /// Whether the text may be read another way: a `%…%` whose value may hold
    /// a quote, a caret or an operator, or whose being defined changes where
    /// the next pair starts, or a `^` before a value that may be nothing.
    pub(super) uncertain: bool,
    /// Whether the text reads another way where command extensions are off,
    /// which no line shows (the registry sets them): a `^` before a part of
    /// a variable cmd defines itself that is nothing, then a quote, a caret,
    /// an operator or a line break. The text is then also read with those
    /// variables not defined (`read` with `dynamic` false).
    pub(super) extensions: bool,
}

/// What stands where a `%…%` was, or a character that was not in one.
#[derive(Clone, Copy)]
enum Item {
    /// A character of the text, at this byte, and whether a part that is
    /// nothing was right before it: it leaves no item, so a `^` before it
    /// escapes the character after it.
    Char(char, usize, bool),
    /// The value of a variable, one character of no consequence.
    Value,
    /// A value that may be nothing (`%X:~0,2%`).
    Maybe,
}

/// How cmd reads the text between two `%`, as the name of a variable.
enum Name {
    /// `%%`: no variable has no name.
    Empty,
    /// A word with white space in it, which no variable is named: cmd leaves
    /// the text as it is.
    Not,
    /// `%NAME%`: a value that is one or more characters of no consequence.
    Plain,
    /// A name with a quote, a caret or an operator in it, which a variable
    /// may be named, and which cmd then puts the value of in.
    Odd,
    /// `%NAME:~1,2%`, `%NAME:a=b%`: a part of a value, which may be nothing,
    /// and nothing when it is `:~N,0` of a variable cmd defines itself.
    Part { nothing: bool },
    /// A value that holds a quote or an operator: `%CMDCMDLINE%`, which is
    /// the line cmd was started with, or a replacement that brings one in
    /// (`%NAME:a=" & rd x %`).
    Brings,
}

/// The characters that change how cmd splits a line after its first phase.
const SPECIAL: [char; 6] = ['"', '^', '&', '|', '<', '>'];

/// The variables cmd defines itself, whose value is made when it is read, so
/// their `:~N,0` is nothing. With command extensions off (`cmd /e:off`) they
/// are not defined, and an ordinary variable may not be either: a name no
/// variable has stays in a command line as it is.
const DYNAMIC: [&str; 7] = [
    "cd",
    "date",
    "time",
    "random",
    "errorlevel",
    "cmdextversion",
    "highestnumanodenumber",
];

/// Whether `line`, as written, may start a cmd that has command extensions
/// off: `/e:` followed by anything but `on`, or `/y` (the switch of a launch,
/// which the line may hold for another program too). The line is any
/// shell's.
pub(crate) fn extensions_off(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.iter().enumerate().any(|(at, &b)| {
        b == b'/'
            && match bytes.get(at + 1).map(u8::to_ascii_lowercase) {
                Some(b'e') => {
                    bytes.get(at + 2) == Some(&b':')
                        && !bytes
                            .get(at + 3..at + 5)
                            .is_some_and(|on| on.eq_ignore_ascii_case(b"on"))
                }
                Some(b'y') => !bytes.get(at + 2).is_some_and(u8::is_ascii_alphanumeric),
                _ => false,
            }
    })
}

/// How `inner`, the text between a `%` and the next, reads. `dynamic` is
/// whether the variables cmd defines itself are defined (extensions on).
fn name(inner: &str, dynamic: bool) -> Name {
    if inner.is_empty() {
        return Name::Empty;
    }
    let (word, part) = match inner.split_once(':') {
        Some((word, part)) => (word, Some(part)),
        None => (inner, None),
    };
    if word.is_empty() || word.contains(char::is_whitespace) {
        return Name::Not;
    }
    if word.eq_ignore_ascii_case("cmdcmdline") {
        return Name::Brings;
    }
    match part {
        None if word.contains(SPECIAL) => Name::Odd,
        None => Name::Plain,
        Some(part) if word.contains(SPECIAL) || part.contains(SPECIAL) => Name::Brings,
        Some(part) => Name::Part {
            nothing: dynamic
                && zero_length(part)
                && DYNAMIC.iter().any(|name| name.eq_ignore_ascii_case(word)),
        },
    }
}

/// Whether `part`, what follows the `:` of a variable, is `~N,0`: a number
/// from where it starts and a length of nothing. Only a number cmd is sure to
/// read as one counts: `0`, or digits with no sign and no zero before them
/// after an optional `-` (`+0`, `08` and `-0` are read another way, or not).
fn zero_length(part: &str) -> bool {
    let Some((start, length)) = part.strip_prefix('~').and_then(|rest| rest.split_once(',')) else {
        return false;
    };
    let digits = start.strip_prefix('-').unwrap_or(start);
    let number = start == "0"
        || (digits
            .bytes()
            .next()
            .is_some_and(|first| (b'1'..=b'9').contains(&first))
            && digits.bytes().all(|b| b.is_ascii_digit()));
    number && length == "0"
}

/// Read `text` as cmd does on a command line: each `%name%` that is a
/// variable put in, then the carets, the quotes and the operators of what is
/// left, looking for `found`.
///
/// A `%` that closes a name no variable has is left in the text and starts
/// the next pair (`%%CD%` is a `%` and the value of `CD`), and a name with
/// white space in it is taken for one no variable has. Whether any other
/// name is defined is not known, and a pair that is not one starts the next
/// where the `%` that closed it is: the text is read with each pair taken
/// for a variable, and `uncertain` is true when another way would read a
/// quote, a caret or an operator that this one does not. `dynamic` is whether
/// the variables cmd defines itself are (see [`DYNAMIC`]).
pub(super) fn read(text: &str, found: &[char], dynamic: bool) -> Phase {
    let marks: Vec<usize> = text.match_indices('%').map(|(at, _)| at).collect();
    // Whichever `%` starts a pair, a name that brings a quote or an
    // operator in may be the one.
    let mut uncertain = marks
        .windows(2)
        .any(|pair| matches!(name(&text[pair[0] + 1..pair[1]], dynamic), Name::Brings));
    let mut items = Vec::with_capacity(text.len());
    // Whether a part that is nothing was just read, and no item has come
    // after it: the next one, a character, is marked.
    let mut gap = false;
    let chars = |items: &mut Vec<Item>, gap: &mut bool, from: usize, to: usize| {
        for (at, c) in text[from..to].char_indices() {
            items.push(Item::Char(c, from + at, std::mem::take(gap)));
        }
    };
    let mut at = 0;
    let mut next = 0;
    while let Some(&open) = marks.get(next) {
        chars(&mut items, &mut gap, at, open);
        at = open + 1;
        next += 1;
        let kind = marks
            .get(next)
            .map_or(Name::Empty, |close| name(&text[open + 1..*close], dynamic));
        match kind {
            // This `%` is a character, and the one that closed it starts the
            // next pair.
            Name::Empty | Name::Not => {
                items.push(Item::Char('%', open, std::mem::take(&mut gap)));
            }
            kind => {
                match kind {
                    Name::Odd => {
                        uncertain = true;
                        items.push(Item::Value);
                        gap = false;
                    }
                    Name::Part { nothing: false } => {
                        items.push(Item::Maybe);
                        gap = false;
                    }
                    Name::Part { nothing: true } => gap = true,
                    _ => {
                        items.push(Item::Value);
                        gap = false;
                    }
                }
                at = marks[next] + 1;
                next += 1;
            }
        }
    }
    chars(&mut items, &mut gap, at, text.len());
    let mut phase = scan(&items, found);
    phase.uncertain |= uncertain;
    phase
}

/// Read `items` for the carets, the quotes and `found`.
fn scan(items: &[Item], found: &[char]) -> Phase {
    let mut phase = Phase {
        first: None,
        unquoted: None,
        escaped: Vec::new(),
        joined: Vec::new(),
        escaped_break: false,
        uncertain: false,
        extensions: false,
    };
    let mut quoted = false;
    let mut at = 0;
    let special = |item: Option<&Item>| match item {
        Some(Item::Char(c, ..)) => SPECIAL.contains(c) || matches!(c, '\r' | '\n'),
        _ => false,
    };
    while let Some(item) = items.get(at) {
        at += 1;
        let Item::Char(c, offset, _) = *item else {
            continue;
        };
        if found.contains(&c) {
            phase.first.get_or_insert(offset);
        }
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '^' => {
                // A caret before a line break, `\r\n` or `\n`, joins the next
                // line, and escapes the first character of it.
                let first = at;
                let before = phase.joined.len();
                for line_break in ['\r', '\n'] {
                    if let Some(Item::Char(c, offset, _)) = items.get(at) {
                        if *c == line_break {
                            phase.joined.push(*offset);
                            at += 1;
                        }
                    }
                }
                phase.escaped_break |= phase.joined.len() > before
                    && matches!(items.get(at), Some(Item::Char('\r' | '\n', ..)));
                // A part that is nothing right after the caret, or after the
                // line break it joins, and then a quote, a caret, an operator
                // or a line break: cmd reads them as written only where the
                // variable is defined, which command extensions off (the
                // registry sets them, no line shows it) make not so.
                for place in [first, at] {
                    if matches!(items.get(place), Some(Item::Char(_, _, true)))
                        && special(items.get(place))
                    {
                        phase.uncertain = true;
                        phase.extensions = true;
                    }
                }
                match items.get(at) {
                    Some(Item::Char('"', quote, _)) => phase.escaped.push(*quote),
                    Some(Item::Char(escaped, offset, _)) if found.contains(escaped) => {
                        phase.first.get_or_insert(*offset);
                    }
                    // The caret escapes a value that may be nothing, or, if
                    // that is, the next one, and so on to the character
                    // after them.
                    Some(Item::Maybe) => {
                        let rest = &items[at..];
                        let run = rest
                            .iter()
                            .take_while(|item| matches!(item, Item::Maybe))
                            .count();
                        phase.uncertain |= special(rest.get(run));
                    }
                    _ => {}
                }
                at += 1;
            }
            _ if found.contains(&c) => {
                phase.unquoted.get_or_insert(offset);
            }
            _ => {}
        }
    }
    phase
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_of_nothing_is_the_only_part_that_is_nothing() {
        assert!(zero_length("~0,0"));
        assert!(zero_length("~-3,0"));
        assert!(zero_length("~12,0"));
        // A sign, a zero before the number and a length that is not just `0`
        // are read another way, or not known to be read as nothing.
        assert!(!zero_length("~+0,0"));
        assert!(!zero_length("~08,0"));
        assert!(!zero_length("~00,0"));
        assert!(!zero_length("~-0,0"));
        assert!(!zero_length("~+3,0"));
        assert!(!zero_length("~0,00"));
        assert!(!zero_length("~0,1"));
        assert!(!zero_length("~0"));
        assert!(!zero_length("~,0"));
        assert!(!zero_length("a=b"));
    }

    #[test]
    fn a_name_is_read_by_what_it_may_bring() {
        assert!(matches!(name("", true), Name::Empty));
        assert!(matches!(name("a b", true), Name::Not));
        assert!(matches!(name(":x", true), Name::Not));
        assert!(matches!(name("CD", true), Name::Plain));
        assert!(matches!(name("a\"b", true), Name::Odd));
        assert!(matches!(name("CMDCMDLINE", true), Name::Brings));
        assert!(matches!(name("CD:\"=", true), Name::Brings));
        assert!(matches!(name("X:a=&", true), Name::Brings));
        assert!(matches!(
            name("CD:~0,0", true),
            Name::Part { nothing: true }
        ));
        assert!(matches!(
            name("cd:~0,0", true),
            Name::Part { nothing: true }
        ));
        assert!(matches!(
            name("NOPE:~0,0", true),
            Name::Part { nothing: false }
        ));
        assert!(matches!(
            name("CD:~0,2", true),
            Name::Part { nothing: false }
        ));
    }

    #[test]
    fn an_ordinary_variable_may_not_be_defined_and_a_dynamic_one_is_not_with_extensions_off() {
        for ordinary in ["PATH", "HOMEDRIVE", "USERPROFILE", "TEMP", "COMSPEC", "OS"] {
            assert!(matches!(
                name(&format!("{ordinary}:~0,0"), true),
                Name::Part { nothing: false }
            ));
        }
        assert!(matches!(
            name("CD:~0,0", false),
            Name::Part { nothing: false }
        ));
    }

    #[test]
    fn a_percent_that_closes_no_variable_starts_the_next_pair() {
        let phase = read("%%CD%&", &['&'], true);
        assert_eq!(phase.unquoted, Some(5));
        assert!(!phase.uncertain);
    }

    #[test]
    fn a_caret_escapes_the_character_after_a_value_that_is_nothing() {
        let phase = read("^%CD:~0,0%\"", &[], true);
        assert_eq!(phase.escaped, vec![10]);
        // Where extensions are off the caret escapes the `%`, which no line
        // shows: the text is read that way too.
        assert!(phase.uncertain && phase.extensions);
        let phase = read("^%CD:~0,0%x", &[], true);
        assert_eq!(phase.escaped, Vec::<usize>::new());
        assert!(!phase.uncertain && !phase.extensions);
    }

    #[test]
    fn a_caret_before_values_that_may_be_nothing_may_escape_what_follows_them() {
        for text in [
            "^%CD:~999,1%\"",
            "^%CD:~999,1%%CD:~999,1%\"",
            "^%CD:~999,1%%CD:~999,1%%CD:~999,1%&",
            "^%HOMEDRIVE:~0,0%\"",
            "^%CD:~+0,0%\"",
            "^%CD:~999,1%%CD:~0,0%\"",
        ] {
            assert!(read(text, &[], true).uncertain, "{text}");
        }
        for text in ["^%CD:~999,1%x", "^%CD:~999,1%%CD:~999,1%x", "^%CD:~999,1%"] {
            assert!(!read(text, &[], true).uncertain, "{text}");
        }
    }

    #[test]
    fn the_variables_cmd_defines_are_nothing_only_with_extensions_on() {
        // Defined, the part is nothing, and the text is read the other way
        // too; not defined, it may be, and the text is read both ways.
        let on = read("^%CD:~0,0%\"", &[], true);
        assert!(on.uncertain && on.extensions);
        let off = read("^%CD:~0,0%\"", &[], false);
        assert!(off.uncertain && !off.extensions);
    }

    #[test]
    fn extensions_are_off_where_a_launch_says_so() {
        for line in [
            "cmd /e:off /c echo",
            "cmd /E:OFF /c echo",
            "cmd /c /e:of echo",
            "cmd /y /c echo",
            "cmd /Y",
            // Any `/y` counts, a `copy /y` too: it only changes what a line
            // that holds a variable cmd defines itself is judged as.
            "copy /y a b",
        ] {
            assert!(extensions_off(line), "{line}");
        }
        for line in [
            "cmd /e:on /c echo",
            "cmd /E:ON /c echo",
            "cmd /c echo",
            "copy a b /yes",
            "echo e:off",
        ] {
            assert!(!extensions_off(line), "{line}");
        }
    }

    #[test]
    fn a_caret_and_a_line_break_before_another_line_break_escape_it() {
        assert!(read("r^\n\nd", &[], true).escaped_break);
        assert!(read("r^\r\n\r\nd", &[], true).escaped_break);
        assert!(!read("r^\nd", &[], true).escaped_break);
        assert!(!read("r^\r\nd", &[], true).escaped_break);
        assert!(!read("r^^\n\nd", &[], true).escaped_break);
        assert!(!read("r^\n", &[], true).escaped_break);
    }
}
