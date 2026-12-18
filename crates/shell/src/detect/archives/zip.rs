// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What `zip` and `unzip` are asked to do: the archive, the members and the files `-m` removes.

use super::{git_reached, long_option, may_be_switch, Recursion};
use crate::path::within;
use crate::unit::{could_be, may_be_option, may_split, Arg};
use crate::Shell;

/// The folder `unzip` unpacks into: `-d dir` (`-ddir`, in a bundle such as
/// `-od dir`), or the working directory. Listing, testing and unpacking to
/// the screen write nothing.
pub(super) fn unzip(args: &[Arg]) -> Option<Vec<Arg>> {
    let mut folders = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        let Some(letters) = text.strip_prefix('-').filter(|letters| !letters.is_empty()) else {
            continue;
        };
        for (at, letter) in letters.char_indices() {
            match letter {
                'd' | 'P' => {
                    let rest = &letters[at + 1..];
                    let value = if rest.is_empty() {
                        iter.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    if letter == 'd' {
                        folders.extend(value);
                    }
                    break;
                }
                'l' | 'v' | 't' | 'Z' | 'p' | 'c' | 'z' => return None,
                _ => {}
            }
        }
    }
    if folders.is_empty() {
        folders.push(Arg::Known(".".to_string()));
    }
    Some(folders)
}

/// The archive file `unzip` reads: its first positional operand (skipping `-d`/`-P` values).
pub(super) fn unzip_archive(args: &[Arg]) -> Option<Arg> {
    let mut after_double_dash = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if after_double_dash {
            return Some(arg.clone());
        }
        let Some(text) = arg.known() else {
            return Some(arg.clone());
        };
        if text == "--" {
            after_double_dash = true;
            continue;
        }
        let Some(letters) = text.strip_prefix('-').filter(|letters| !letters.is_empty()) else {
            return Some(arg.clone());
        };
        for (at, letter) in letters.char_indices() {
            if matches!(letter, 'd' | 'P') {
                if letters[at + 1..].is_empty() {
                    iter.next();
                }
                break;
            }
        }
    }
    None
}

/// What the arguments of `zip` after the archive's name stand for, while
/// they are read.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ZipList {
    /// Files that stay out (`-x`, `--exclude`).
    Exclude,
    /// Patterns that choose among the files (`-i`, `--include`).
    Include,
}

/// The long options of `zip` that take a value in the next argument.
const ZIP_LONG_VALUES: &[&str] = &[
    "temp-path",
    "suffixes",
    "from-date",
    "before-date",
    "output-file",
    "password",
    "split-size",
    "compression-method",
    "unzip-command",
    "dot-size",
    "logfile-path",
    "unicode",
];

/// What a `zip` line does, as far as its arguments show.
pub(super) struct Zip {
    /// Whether `-m` (`--move`) asks it to delete what it adds.
    pub(super) moves: bool,
    /// Whether an argument only known when it runs may be `-m` (see
    /// [`may_be_option`]).
    pub(super) unread: bool,
    /// The files it adds: see [`zip`].
    pub(super) members: Vec<Arg>,
    /// Whether it matches its names in every folder below the working
    /// directory: every name with `-R` (`--recurse-patterns`), a pattern with
    /// `-r` (`--recurse-paths`); or an argument only known when it runs may
    /// ask it to.
    pub(super) recurses: Recursion,
    /// The commands `-TT` (`--unzip-command`) gives it to test the archive.
    pub(super) commands: Vec<Arg>,
    /// The archives it writes: its first operand, and the one `-O`
    /// (`--output-file`) names; none when it only shows what an archive
    /// holds (`-sf`, `--show-files`).
    pub(super) written: Vec<Arg>,
}

impl Zip {
    /// The files `-m` deletes after adding them, and whether only an
    /// argument that may be it does.
    pub(super) fn removed(self, shell: Shell) -> (Vec<Arg>, bool) {
        if self.moves || self.unread {
            let mut members = self.members;
            let git = git_reached(&members, self.recurses, shell, false);
            members.extend(git);
            (members, !self.moves)
        } else {
            (Vec::new(), false)
        }
    }
}

/// What `zip` is asked to do. Its members are the operands after the
/// archive's name, and the names it reads from its input (`-@`). The
/// patterns that follow a bare `-x` stay, up to a lone `@`; those that
/// follow a bare `-i` only choose among the files under each operand, and
/// stand in for them when none is given. With no operand and no pattern,
/// `-u`, `-f` and `-FS` take the files the archive lists, which are under
/// the working directory (`*`). `-xpat` and `--exclude=pat` are one value
/// and open no list. An argument that only a run can show, inside a list,
/// may end it (it may start with `-` or be `@`), so the list is closed
/// after it. The value of an option that may split into words when it runs
/// is a member too (see [`may_split`]).
pub(super) fn zip(args: &[Arg], shell: Shell) -> Zip {
    let unread = may_be_option(args, shell, |start| {
        could_be(start, Some('m'), Some("move"))
    });
    let recurses = if may_be_option(args, shell, |start| {
        could_be(start, Some('R'), Some("recurse-patterns"))
    }) {
        Recursion::Every
    } else if may_be_option(args, shell, |start| {
        could_be(start, Some('r'), Some("recurse-paths"))
    }) {
        Recursion::Patterns
    } else {
        Recursion::None
    };
    let mut reader = ZipReader::new(args, shell, recurses);
    reader.read();
    reader.finish(unread)
}

/// How an option letter of `zip` takes its value.
#[derive(Default)]
struct Takes {
    /// The value stands in the next argument.
    separate: bool,
    /// The value is the rest of this argument.
    inside: bool,
}

/// Where the names `zip` works on come from, besides its operands.
#[derive(Default)]
struct Sources {
    /// `-@` (`--names-stdin`): the names are read from its input.
    from_input: bool,
    /// `-u`, `-f` or `-FS`: the archive's own entries, with no names given.
    listed: bool,
    /// `-sf` (`--show-files`): it only shows what an archive holds.
    shows: bool,
}

/// The state of reading the arguments of `zip`.
struct ZipReader<'a> {
    shell: Shell,
    args: std::slice::Iter<'a, Arg>,
    recurses: Recursion,
    moves: bool,
    /// The values of the options that may split into words when it runs.
    split: Vec<Arg>,
    sources: Sources,
    positional: Vec<Arg>,
    included: Vec<Arg>,
    commands: Vec<Arg>,
    outputs: Vec<Arg>,
    list: Option<ZipList>,
    options_done: bool,
}

impl<'a> ZipReader<'a> {
    fn new(args: &'a [Arg], shell: Shell, recurses: Recursion) -> Self {
        Self {
            shell,
            args: args.iter(),
            recurses,
            moves: false,
            split: Vec::new(),
            sources: Sources::default(),
            positional: Vec::new(),
            included: Vec::new(),
            commands: Vec::new(),
            outputs: Vec::new(),
            list: None,
            options_done: false,
        }
    }

    /// Read every argument, an option or an operand.
    fn read(&mut self) {
        while let Some(arg) = self.args.next() {
            let option = arg
                .known()
                .filter(|text| !self.options_done && text.starts_with('-') && text.len() > 1);
            match option {
                Some(text) => self.option(text),
                None => self.operand(arg),
            }
        }
    }

    /// An argument that is no option: an operand, or a name in a list.
    fn operand(&mut self, arg: &Arg) {
        // A lone `@` ends a list and is no operand.
        if self.list.is_some() && arg.known() == Some("@") {
            self.list = None;
            return;
        }
        match self.list {
            Some(ZipList::Exclude) => {}
            Some(ZipList::Include) => self.included.push(arg.clone()),
            None => self.positional.push(arg.clone()),
        }
        // An argument only known when it runs may start with `-` or be
        // a lone `@`, which end the list: the names after it are
        // operands again.
        if self.list.is_some() && may_be_switch(arg) {
            self.list = None;
        }
    }

    /// An option, long or a bundle of short ones, or the `--` that ends them.
    fn option(&mut self, text: &str) {
        self.list = None;
        if text == "--" {
            self.options_done = true;
        } else if let Some(long) = text.strip_prefix("--") {
            self.long_option(long);
        } else {
            self.short_options(&text[1..]);
        }
    }

    /// The next argument, taken as the value of an option.
    fn value(&mut self, attached: Option<&str>) -> Option<Arg> {
        match attached {
            Some(value) => Some(Arg::Known(value.to_string())),
            None => self.args.next().cloned(),
        }
    }

    /// A long option, `long` without its dashes.
    fn long_option(&mut self, long: &str) {
        let (name, attached) = match long.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (long, None),
        };
        let is = |full: &str| long_option(name, full, 3);
        if is("move") {
            self.moves = true;
        } else if is("recurse-patterns") {
            self.recurses = Recursion::Every;
        } else if is("recurse-paths") {
            self.recurses = self.recurses.max(Recursion::Patterns);
        } else if is("names-stdin") {
            self.sources.from_input = true;
        } else if is("update") || is("freshen") || is("filesync") {
            self.sources.listed = true;
        } else if is("exclude") {
            // `--exclude=pat` is the one pattern; a list starts only
            // when nothing is attached.
            self.list = attached.is_none().then_some(ZipList::Exclude);
        } else if is("include") {
            self.list = attached.is_none().then_some(ZipList::Include);
        } else if is("unzip-command") {
            let command = self.value(attached);
            self.commands.extend(command);
        } else if is("output-file") {
            let archive = self.value(attached);
            self.outputs.extend(archive);
        } else if is("show-files") {
            self.sources.shows = true;
        } else if attached.is_none() && ZIP_LONG_VALUES.iter().any(|full| is(full)) {
            let value = self
                .args
                .next()
                .filter(|value| may_split(value, self.shell));
            self.split.extend(value.cloned());
        }
    }

    /// A bundle of short options, `letters` without its dash.
    fn short_options(&mut self, letters: &str) {
        self.sources.shows |= letters == "sf";
        let mut before = None;
        for (at, letter) in letters.char_indices() {
            let rest = &letters[at + letter.len_utf8()..];
            // `-db`, `-sb`, `-ws` and `-li` are flags, not letters with a
            // value or a list.
            let flag = matches!(
                (before, letter),
                (Some('d' | 's'), 'b') | (Some('w'), 's') | (Some('l'), 'i')
            );
            let after_f = before == Some('F');
            before = Some(letter);
            if flag {
                continue;
            }
            let takes = self.letter(letter, rest, after_f);
            if takes.separate {
                let value = self.args.next();
                self.split
                    .extend(value.filter(|value| may_split(value, self.shell)).cloned());
                match letter {
                    'T' => self.commands.extend(value.cloned()),
                    'O' => self.outputs.extend(value.cloned()),
                    _ => {}
                }
            } else if letter == 'O' {
                self.outputs.push(Arg::Known(rest.to_string()));
            }
            if takes.separate || takes.inside || matches!(letter, 'b' | 'O' | 'P' | 'Z' | 't') {
                break;
            }
        }
    }

    /// What one option letter does, with `rest` the bundle after it and
    /// `after_f` whether `F` came before it, and how it takes a value. A
    /// value stands in the next argument when nothing follows the option's
    /// name, and is the rest of this one when something does; either way it
    /// ends the bundle.
    fn letter(&mut self, letter: char, rest: &str, after_f: bool) -> Takes {
        let mut takes = Takes::default();
        match letter {
            'm' => self.moves = true,
            'R' => self.recurses = Recursion::Every,
            'r' => self.recurses = self.recurses.max(Recursion::Patterns),
            '@' => self.sources.from_input = true,
            'u' | 'f' => self.sources.listed = true,
            'S' if after_f => self.sources.listed = true,
            // Bare, they open a list; with something after the letter
            // (`-xpat`, `-x=pat`) that is the one value, and it ends the
            // bundle.
            'x' | 'i' => {
                self.list = rest.is_empty().then_some(if letter == 'x' {
                    ZipList::Exclude
                } else {
                    ZipList::Include
                });
                takes.inside = !rest.is_empty();
            }
            'b' | 'O' | 'P' | 'Z' => takes.separate = rest.is_empty(),
            // `-t date` and `-tt date`.
            't' => takes.separate = rest.is_empty() || rest == "t",
            // `-TT command`, `-TTcommand` and `-TT=command`: the
            // command that tests the archive.
            'T' => {
                takes.separate = rest == "T";
                takes.inside = rest.starts_with('T') && !takes.separate;
                if takes.inside {
                    let command = &rest[1..];
                    let command = command.strip_prefix('=').unwrap_or(command);
                    self.commands.push(Arg::Known(command.to_string()));
                }
            }
            // `-s size` and `-s100m` (`-sf` and its kin are flags).
            's' => {
                takes.separate = rest.is_empty();
                takes.inside = rest.starts_with(|c: char| c.is_ascii_digit());
            }
            // `-n suffixes` and `-n.mp3` (`-nw` is a flag).
            'n' => {
                takes.separate = rest.is_empty();
                takes.inside = !rest.is_empty() && !rest.starts_with('w');
            }
            // `-UN warn`, `-UN=warn` and `-UNwarn`: the Unicode option,
            // whose value is a word that ends in a letter that is an
            // option of its own.
            'U' => {
                if let Some(after) = rest.strip_prefix('N') {
                    takes.separate = after.is_empty();
                    takes.inside = !after.is_empty();
                }
            }
            // `-ds size` and `-ds10m`, `-lf file` and `-lfout`.
            'd' | 'l' => {
                let name = if letter == 'd' { 's' } else { 'f' };
                if let Some(after) = rest.strip_prefix(name) {
                    takes.separate = after.is_empty();
                    takes.inside = !after.is_empty();
                }
            }
            _ => {}
        }
        takes
    }

    /// What the arguments came to: the archive written, and the members.
    fn finish(mut self, unread: bool) -> Zip {
        // The archive it writes is its first operand, unless it only shows
        // one.
        let mut written: Vec<Arg> = self.positional.first().cloned().into_iter().collect();
        written.extend(self.outputs);
        if self.sources.shows {
            written.clear();
        }
        // The first operand is the archive, unless it is not known which it
        // is.
        let skip = usize::from(
            self.positional
                .first()
                .is_some_and(|first| first.known().is_some()),
        );
        let operands: Vec<Arg> = self.positional.split_off(skip.min(self.positional.len()));
        let mut members = members_of(operands, self.included, self.shell);
        if members.is_empty() && self.sources.listed && !self.sources.from_input {
            members.push(Arg::Known("*".to_string()));
        }
        if self.sources.from_input {
            members.push(Arg::Unknown("<names read from input>".to_string()));
        }
        members.extend(self.split);
        Zip {
            moves: self.moves,
            unread,
            members,
            recurses: self.recurses,
            commands: self.commands,
            written,
        }
    }
}

/// The files `zip` adds: the `operands`, or what the patterns of `-i`
/// pick under each.
fn members_of(operands: Vec<Arg>, included: Vec<Arg>, shell: Shell) -> Vec<Arg> {
    if operands.is_empty() {
        included
    } else if included.is_empty() || !pairs_fit(&operands, &included) {
        // Past the bound each operand stands for all it holds, which is no
        // less than the patterns pick under it.
        operands
    } else {
        // Each pattern picks files under each operand.
        operands
            .iter()
            .flat_map(|operand| {
                included
                    .iter()
                    .map(move |pattern| within(Some(operand), pattern, shell))
            })
            .collect()
    }
}

/// The most pairs of an operand and a pattern of `zip -i` judged one by
/// one, and the most bytes they come to: each pair is a path, so a line of
/// many of both would make a number of paths that grows as their product.
const ZIP_PAIRS_LIMIT: usize = 1024;

const ZIP_PAIRS_BYTES: usize = 256 * 1024;

/// Whether every operand can be joined to every pattern within
/// [`ZIP_PAIRS_LIMIT`] and [`ZIP_PAIRS_BYTES`].
fn pairs_fit(operands: &[Arg], patterns: &[Arg]) -> bool {
    let bytes = |args: &[Arg]| args.iter().map(|arg| arg.text().len()).sum::<usize>();
    let pairs = operands.len().saturating_mul(patterns.len());
    let joined = bytes(operands)
        .saturating_mul(patterns.len())
        .saturating_add(bytes(patterns).saturating_mul(operands.len()));
    pairs <= ZIP_PAIRS_LIMIT && joined <= ZIP_PAIRS_BYTES
}

/// What can be read of the start of an argument, as far as it is text: the
/// value of one that is known, and the text as written of one only known
/// when it runs (`-p"$PASS"` starts with `-p`).
pub(super) fn readable(arg: &Arg) -> &str {
    match arg {
        Arg::Known(text) | Arg::Unknown(text) | Arg::Template { text, .. } => text,
        Arg::Input | Arg::Null => "",
    }
}
