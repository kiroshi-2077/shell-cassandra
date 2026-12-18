// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The one reader of a program's options: an [`OptionSpec`] says how the
//! program reads them, [`OptionArgs`] answers what an argument list gives.
//!
//! Every question about options goes through it: whether a flag is given,
//! the values of an option, where the first operand is, and what the
//! operands are. A word only known when it runs may be an option or an
//! operand, so [`OptionArgs`] keeps it apart: [`OptionArgs::unknown_words`]
//! lists it, and [`OptionArgs::values`] reads an option attached to it as
//! an unknown value. [`OptionArgs::flag`] and [`OptionArgs::last_value`] do
//! not read it, so a caller that needs "certainly absent" asks for it.

use super::args::{long_named, unknown_attached, unknown_joined};
use super::Arg;

/// How a program reads its options. The default is GNU `getopt_long`:
/// short flags bundle, `--` ends the options, and options may follow
/// operands.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OptionSpec<'a> {
    /// The short options that take a value: the rest of the word, or the next
    /// word, whatever it looks like.
    short_values: &'a str,
    /// The short options that take a value unless the next word is itself a
    /// known option: such a word is looked at, not passed over.
    looked_at: &'a str,
    /// The long options that take a value, written without `--`: the next
    /// word, or what follows `=`.
    long_values: &'a [&'a str],
    /// Words, as written, that take the next word as their value, whatever
    /// they start with (`-n`, `--interval`, `/f`).
    value_words: &'a [&'a str],
    /// Whether short flags bundle (`-rf`). Off, a word with one dash is one
    /// option, named by all of it.
    bundled: bool,
    /// Every long option of the program, when it reads one by any prefix of
    /// its name that no other starts with, as GNU programs do. Empty, a long
    /// option is read as written.
    abbreviable: &'a [&'a str],
    /// Whether `--` ends the options.
    dashes_end: bool,
    /// Whether options may follow operands. Off, the first operand ends them.
    permuted: bool,
}

impl Default for OptionSpec<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> OptionSpec<'a> {
    /// A program that reads its options as GNU `getopt_long` does, none of
    /// them taking a value.
    pub(crate) const fn new() -> Self {
        Self {
            short_values: "",
            looked_at: "",
            long_values: &[],
            value_words: &[],
            bundled: true,
            abbreviable: &[],
            dashes_end: true,
            permuted: true,
        }
    }

    /// The short options that take a value.
    pub(crate) const fn shorts(mut self, letters: &'a str) -> Self {
        self.short_values = letters;
        self
    }

    /// The short options that take a value unless the next word is a known
    /// option.
    pub(crate) const fn looking_at(mut self, letters: &'a str) -> Self {
        self.looked_at = letters;
        self
    }

    /// The long options that take a value, without their `--`.
    pub(crate) const fn longs(mut self, names: &'a [&'a str]) -> Self {
        self.long_values = names;
        self
    }

    /// The words, as written, that take the next word as their value.
    pub(crate) const fn words(mut self, words: &'a [&'a str]) -> Self {
        self.value_words = words;
        self
    }

    /// The long options of the program, which it reads by any unique prefix
    /// of their names.
    pub(crate) const fn abbreviable(mut self, all: &'a [&'a str]) -> Self {
        self.abbreviable = all;
        self
    }

    /// A program whose word with one dash is one option, never a bundle.
    pub(crate) const fn unbundled(mut self) -> Self {
        self.bundled = false;
        self
    }

    /// A program, or a caller wary enough, that reads an option past a `--`.
    pub(crate) const fn past_dashes(mut self) -> Self {
        self.dashes_end = false;
        self
    }

    /// A program whose first operand ends its options (a wrapper, whose
    /// operand is the program it runs).
    pub(crate) const fn until_operand(mut self) -> Self {
        self.permuted = false;
        self
    }

    /// The spec of a wrapper that takes `values` (words, as written) with a
    /// value and reads every other word that starts with a dash as one
    /// option.
    pub(crate) const fn wrapper(values: &'a [&'a str]) -> Self {
        Self::new().words(values).unbundled().until_operand()
    }

    /// The spec of a program that reads short letters in a bundle as
    /// `getopt` does, and stops at its first operand.
    pub(crate) const fn getopt(short: &'a str, long: &'a [&'a str]) -> Self {
        Self::new().shorts(short).longs(long).until_operand()
    }
}

impl OptionSpec<'_> {
    /// Whether the long option `name`, as written, takes a value.
    fn takes_long(&self, name: &str) -> bool {
        if self.abbreviable.is_empty() {
            return self.long_values.contains(&name);
        }
        long_named(name, self.abbreviable).is_some_and(|full| self.long_values.contains(&full))
    }
}

/// What an option is called in the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Name<'a> {
    /// A short option, a letter of a bundle.
    Short(char),
    /// A long option, without its `--`.
    Long(&'a str),
    /// A word taken whole: a single-dash word of a program that does not
    /// bundle, or one of the spec's value words.
    Word(&'a str),
}

/// Where an option's value is.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Value<'a> {
    /// In the same word: `-Kfile`, `--name=file`.
    Attached(&'a str),
    /// In the next word.
    Next(&'a Arg),
}

impl Value<'_> {
    pub(crate) fn arg(self) -> Arg {
        match self {
            Value::Attached(text) => Arg::Known(text.to_string()),
            Value::Next(arg) => arg.clone(),
        }
    }
}

/// One option as given.
#[derive(Debug, Clone, Copy)]
struct Given<'a> {
    name: Name<'a>,
    value: Option<Value<'a>>,
}

/// One word that is not an operand, in the order of the line.
#[derive(Debug)]
enum Item<'a> {
    /// A known option.
    Option(Given<'a>),
    /// A word only known when it runs, which may be an option.
    Maybe(&'a Arg),
}

/// An argument list read by an [`OptionSpec`].
#[derive(Debug)]
pub(crate) struct OptionArgs<'a, 's> {
    args: &'a [Arg],
    spec: OptionSpec<'s>,
    items: Vec<Item<'a>>,
    /// The indexes of the words that are operands, in order. Words only
    /// known when it runs are among them: they may be operands too.
    operands: Vec<usize>,
    /// The indexes of the words only known when it runs, before an end of
    /// the options.
    unknown: Vec<usize>,
    /// The index of the `--` that ended the options.
    dashes: Option<usize>,
}

/// The reading of one argument list: the loop state of [`OptionArgs::read`].
struct Reader<'a, 's> {
    parsed: OptionArgs<'a, 's>,
    at: usize,
}

impl<'a, 's> OptionArgs<'a, 's> {
    /// The options and operands of `args`, read as `spec` says.
    pub(crate) fn read(args: &'a [Arg], spec: OptionSpec<'s>) -> Self {
        let mut reader = Reader {
            parsed: Self {
                args,
                spec,
                items: Vec::new(),
                operands: Vec::new(),
                unknown: Vec::new(),
                dashes: None,
            },
            at: 0,
        };
        while reader.at < args.len() {
            if !reader.step() {
                break;
            }
        }
        reader.parsed
    }

    /// The index of the first operand, or the program a wrapper runs.
    pub(crate) fn first_operand(&self) -> Option<usize> {
        self.operands.first().copied()
    }

    /// The operands, in order.
    pub(crate) fn operands(&self) -> impl Iterator<Item = &'a Arg> + '_ {
        let args = self.args;
        self.operands.iter().map(move |at| &args[*at])
    }

    /// The words only known when it runs that stand among the options: each
    /// may be an option, so no answer of "absent" is certain while there is
    /// one.
    #[cfg(test)]
    pub(crate) fn unknown_words(&self) -> impl Iterator<Item = &'a Arg> + '_ {
        let args = self.args;
        self.unknown.iter().map(move |at| &args[*at])
    }

    /// Whether the option is certainly given: the short `short` (alone, in a
    /// bundle, or as the start of a value is not read), or `--long` (also
    /// `--long=value`).
    pub(crate) fn flag(&self, short: Option<char>, long: Option<&str>) -> bool {
        self.items.iter().any(|item| match item {
            Item::Option(given) => match given.name {
                Name::Short(letter) => short == Some(letter),
                Name::Long(name) => long == Some(name),
                Name::Word(text) => word_is(text, short, long),
            },
            Item::Maybe(_) => false,
        })
    }

    /// The values of the options `short` and `long` name, in order: the
    /// word after the option, or the text attached to it. A value attached
    /// to a word only known when it runs (`--long=$X`, `-K$X`) is that
    /// word's text after the option, only known when it runs too. A valued
    /// option with no word after it has none.
    pub(crate) fn values(&self, short: &str, long: &[&str]) -> Vec<Arg> {
        let valued = format!("{}{}", self.spec.short_values, self.spec.looked_at);
        let mut values = Vec::new();
        for item in &self.items {
            match item {
                Item::Option(given) => {
                    if given.name.is_one_of(short, long) {
                        values.extend(given.value.map(Value::arg));
                    }
                }
                Item::Maybe(arg) => {
                    values.extend(unknown_joined(arg, |name| {
                        name.strip_prefix("--")
                            .is_some_and(|name| long.contains(&name))
                    }));
                    values.extend(unknown_attached(arg, |c| short.contains(c), &valued));
                }
            }
        }
        values
    }

    /// The value of the first of `words` given as an option, read whole as
    /// written (`/F`): the word after it.
    #[cfg(test)]
    pub(crate) fn first_word_value(&self, words: &[&str]) -> Option<Arg> {
        self.items.iter().find_map(|item| match item {
            Item::Option(Given {
                name: Name::Word(text),
                value,
            }) if words.contains(text) => value.map(Value::arg),
            _ => None,
        })
    }

    #[cfg(test)]
    pub(crate) fn last_value(&self, short: &str, long: &[&str]) -> Option<Arg> {
        self.items
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::Option(given) if given.name.is_one_of(short, long) => Some(given.value),
                _ => None,
            })
            .flatten()
            .map(Value::arg)
    }
}

/// Whether the word `text`, as written, is the option `short` or `--long`.
fn word_is(text: &str, short: Option<char>, long: Option<&str>) -> bool {
    if let Some(name) = text.strip_prefix("--") {
        return long == Some(name);
    }
    let mut letters = text.strip_prefix('-').unwrap_or("").chars();
    letters.next().is_some_and(|c| Some(c) == short) && letters.next().is_none()
}

impl Name<'_> {
    /// Whether it is one of the short letters or long names.
    fn is_one_of(self, short: &str, long: &[&str]) -> bool {
        match self {
            Name::Short(letter) => short.contains(letter),
            Name::Long(name) => long.contains(&name),
            Name::Word(text) => {
                let mut letters = short.chars();
                letters.any(|letter| word_is(text, Some(letter), None))
                    || long.iter().any(|name| word_is(text, None, Some(name)))
            }
        }
    }
}

impl<'a> Reader<'a, '_> {
    /// Reads the word at `at`. `false` when the options end there.
    fn step(&mut self) -> bool {
        let at = self.at;
        let args = self.parsed.args;
        let spec = self.parsed.spec;
        self.at += 1;
        let Some(text) = args[at].known() else {
            self.parsed.unknown.push(at);
            self.parsed.items.push(Item::Maybe(&args[at]));
            self.parsed.operands.push(at);
            return spec.permuted || self.operands_from(at + 1);
        };
        if text == "--" && spec.dashes_end {
            self.parsed.dashes = Some(at);
            self.parsed.operands.extend(at + 1..args.len());
            return false;
        }
        if spec.value_words.contains(&text) {
            let value = self.next_value();
            self.push_given(Name::Word(text), value);
        } else if let Some(name) = text.strip_prefix("--") {
            self.long(name);
        } else if text.len() > 1 && text.starts_with('-') {
            self.short(&text[1..], text);
        } else {
            self.parsed.operands.push(at);
            return spec.permuted || self.operands_from(at + 1);
        }
        true
    }

    /// Every word from `from` is an operand: the options ended.
    fn operands_from(&mut self, from: usize) -> bool {
        self.parsed.operands.extend(from..self.parsed.args.len());
        false
    }

    fn push_given(&mut self, name: Name<'a>, value: Option<Value<'a>>) {
        self.parsed.items.push(Item::Option(Given { name, value }));
    }

    /// The next word as a value, passing over it.
    fn next_value(&mut self) -> Option<Value<'a>> {
        let next = self.parsed.args.get(self.at);
        self.at += 1;
        next.map(Value::Next)
    }

    fn long(&mut self, option: &'a str) {
        let (name, attached) = option
            .split_once('=')
            .map_or((option, None), |(name, value)| (name, Some(value)));
        let value = match attached {
            Some(value) => Some(Value::Attached(value)),
            None if self.parsed.spec.takes_long(name) => self.next_value(),
            None => None,
        };
        self.push_given(Name::Long(name), value);
    }

    fn short(&mut self, bundle: &'a str, whole: &'a str) {
        let spec = self.parsed.spec;
        if !spec.bundled {
            self.push_given(Name::Word(whole), None);
            return;
        }
        for (index, letter) in bundle.char_indices() {
            let rest = &bundle[index + letter.len_utf8()..];
            if spec.short_values.contains(letter) {
                let value = if rest.is_empty() {
                    self.next_value()
                } else {
                    Some(Value::Attached(rest))
                };
                self.push_given(Name::Short(letter), value);
                return;
            }
            if spec.looked_at.contains(letter) {
                let value = if rest.is_empty() && !self.next_looks_like_option() {
                    self.next_value()
                } else {
                    (!rest.is_empty()).then_some(Value::Attached(rest))
                };
                self.push_given(Name::Short(letter), value);
                return;
            }
            self.push_given(Name::Short(letter), None);
        }
    }

    /// Whether the next word is a known option, which a value is not taken
    /// from.
    fn next_looks_like_option(&self) -> bool {
        self.parsed
            .args
            .get(self.at)
            .and_then(Arg::known)
            .is_some_and(|next| next.len() >= 2 && next.starts_with('-'))
    }
}

/// Whether a POSIX-style option is given: `short` in any bundle (`-rf`), or
/// `--long` (also as `--long=value`). Options end at `--`.
pub(crate) fn has_flag(args: &[Arg], short: Option<char>, long: Option<&str>) -> bool {
    OptionArgs::read(args, OptionSpec::new()).flag(short, long)
}

/// The values a POSIX-style option is given, in order: `--long value` and
/// `--long=value` for each of `long`, and each of `short` alone (`-K f`),
/// with its value attached (`-Kf`) or at the end of a cluster of flags
/// (`-sK f`, `-sSKf`). `valued` holds the letters of the program that take
/// a value, so a cluster is read to its first one: a letter after it is
/// that option's value. Options end at `--`. A value attached to a word only
/// known when it runs (`--long=$X`, `-K$X`) is that word's text after the
/// option, only known when it runs too.
pub(crate) fn option_values(args: &[Arg], short: &str, long: &[&str], valued: &str) -> Vec<Arg> {
    let spec = OptionSpec::new()
        .shorts(short)
        .looking_at(valued)
        .longs(long);
    OptionArgs::read(args, spec).values(short, long)
}

/// The index of the first argument after a wrapper's options; `values`
/// names the words that take the next argument as their value. Every other
/// word of two or more characters that starts with a dash is one option.
pub(crate) fn after_options(args: &[Arg], values: &[&str]) -> Option<usize> {
    OptionArgs::read(args, OptionSpec::wrapper(values)).first_operand()
}

/// [`after_options`] for a program that reads its options as `getopt`
/// does: short letters in a bundle, where a letter of `short` takes the rest
/// of the bundle or, at its end, the next word (`-fo log`); a long option of
/// `long` takes the next word unless its value follows `=`.
pub(crate) fn after_getopt(args: &[Arg], short: &str, long: &[&str]) -> Option<usize> {
    OptionArgs::read(args, OptionSpec::getopt(short, long)).first_operand()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(words: &[&str]) -> Vec<Arg> {
        words.iter().map(|w| Arg::Known((*w).to_string())).collect()
    }

    fn texts(values: Vec<Arg>) -> Vec<String> {
        values.iter().map(|v| v.text().to_string()).collect()
    }

    #[test]
    fn a_flag_is_found_alone_in_a_bundle_and_as_a_long_option() {
        let args = known(&["-xrf", "--force=1", "a"]);
        assert!(has_flag(&args, Some('r'), None));
        assert!(has_flag(&args, None, Some("force")));
        assert!(!has_flag(&args, Some('a'), Some("forc")));
    }

    #[test]
    fn a_flag_after_two_dashes_is_an_operand() {
        let args = known(&["--", "-r"]);
        assert!(!has_flag(&args, Some('r'), None));
        let parsed = OptionArgs::read(&args, OptionSpec::new());
        assert_eq!(parsed.first_operand(), Some(1));
    }

    #[test]
    fn a_letter_after_a_valued_one_is_its_value_not_a_flag() {
        let args = known(&["-ofr", "x"]);
        let spec = OptionSpec::new().shorts("o");
        let parsed = OptionArgs::read(&args, spec);
        assert!(!parsed.flag(Some('r'), None));
        assert_eq!(texts(parsed.values("o", &[])), ["fr"]);
    }

    #[test]
    fn values_are_read_attached_apart_and_after_equals() {
        let args = known(&["-Ka", "-K", "b", "--cfg=c", "--cfg", "d", "-xKe", "-sKz"]);
        let values = option_values(&args, "K", &["cfg"], "s");
        assert_eq!(texts(values), ["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn a_value_is_not_taken_from_a_word_that_may_be_an_option_unless_asked() {
        let args = known(&["-s", "-K", "f"]);
        assert_eq!(texts(option_values(&args, "K", &[], "s")), ["f"]);
        let spec = OptionSpec::new().shorts("sK");
        assert!(OptionArgs::read(&args, spec).values("K", &[]).is_empty());
    }

    #[test]
    fn a_word_only_known_when_it_runs_gives_an_unknown_value() {
        let args = vec![Arg::Unknown("--cfg=$X".into()), Arg::Unknown("-K$Y".into())];
        let parsed = OptionArgs::read(&args, OptionSpec::new().shorts("K"));
        assert_eq!(parsed.unknown_words().count(), 2);
        let values = parsed.values("K", &["cfg"]);
        assert_eq!(values.len(), 2);
        assert!(values.iter().all(Arg::is_unknown));
        assert!(!parsed.flag(Some('r'), Some("cfg")));
    }

    #[test]
    fn a_wrapper_stops_at_its_first_operand() {
        let args = known(&["-n", "5", "-x", "sleep", "-q"]);
        assert_eq!(after_options(&args, &["-n"]), Some(3));
        assert_eq!(after_options(&args, &[]), Some(1));
        assert_eq!(after_options(&known(&["-x", "--", "ls"]), &[]), Some(2));
        assert_eq!(after_options(&known(&["-x", "--"]), &[]), None);
        assert_eq!(after_options(&known(&["-n"]), &["-n"]), None);
    }

    #[test]
    fn a_word_only_known_when_it_runs_is_the_first_operand_of_a_wrapper() {
        let args = vec![Arg::Known("-x".into()), Arg::Unknown("$P".into())];
        assert_eq!(after_options(&args, &[]), Some(1));
    }

    #[test]
    fn getopt_reads_a_bundle_to_its_first_valued_letter() {
        let spec = OptionSpec::getopt("ab", &["name"]);
        let at = |words: &[&str]| OptionArgs::read(&known(words), spec).first_operand();
        assert_eq!(at(&["-ca", "x", "cmd"]), Some(2));
        assert_eq!(at(&["-cax", "cmd"]), Some(1));
        assert_eq!(at(&["--name", "x", "cmd"]), Some(2));
        assert_eq!(at(&["--name=x", "cmd"]), Some(1));
    }

    #[test]
    fn the_last_value_replaces_an_earlier_one() {
        let args = known(&["-b", "one", "-qb", "two", "--", "-b", "three"]);
        let parsed = OptionArgs::read(&args, OptionSpec::new().shorts("b"));
        assert_eq!(parsed.last_value("b", &[]), Some(Arg::Known("two".into())));
        assert_eq!(
            parsed.values("b", &[]).first(),
            Some(&Arg::Known("one".into()))
        );
        let args = known(&["-b", "one", "-b"]);
        let parsed = OptionArgs::read(&args, OptionSpec::new().shorts("b"));
        assert_eq!(parsed.last_value("b", &[]), None);
    }

    #[test]
    fn value_words_are_read_whole_and_past_two_dashes_when_asked() {
        let args = known(&["--", "/F", "file"]);
        let spec = OptionSpec::new().words(&["/F"]).unbundled().past_dashes();
        let parsed = OptionArgs::read(&args, spec);
        assert_eq!(
            parsed.first_word_value(&["/F"]),
            Some(Arg::Known("file".into()))
        );
        assert_eq!(parsed.operands().count(), 0);
    }

    #[test]
    fn operands_are_the_words_that_are_not_options_or_their_values() {
        let args = known(&["a", "-o", "v", "b", "--", "-c"]);
        let parsed = OptionArgs::read(&args, OptionSpec::new().shorts("o"));
        let operands: Vec<_> = parsed.operands().map(Arg::text).collect();
        assert_eq!(operands, ["a", "b", "-c"]);
    }
}
