// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Building the units of one cmd command: its name, arguments and the
//! splits of what it runs.

use std::ops::Range;

use tree_sitter::Node;

use super::{
    blank_after_join, expand_variables, is_built_in, parts, raw_arguments, span, uncaret, Reading,
    Walker, DELIMITERS,
};
use crate::cmd::kinds;
use crate::powershell::native;
use crate::source_text;
use crate::unit::{Arg, Stage, Unit};
use crate::{launch, unit, Problem, Shell};

impl Walker<'_> {
    /// A command as the program its first word names. A `call`, `if` or
    /// `for` read here is one [`Self::statement`] did not read as the
    /// statement it is, spelled in a way it does not know (`call^,rd`): what
    /// it runs cannot be read. A `call` of a label (`call:sub`) runs no
    /// program.
    #[inline(never)]
    pub(super) fn command(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let Some((word, after)) = parts(node, self.source) else {
            return;
        };
        // A caret and a line break before white space after the first word:
        // cmd escapes the white space, and how it then reads the word is not
        // known (`r^<LF> d` may be `rd`, `r` or `r d`).
        if word
            .last()
            .is_some_and(|last| blank_after_join(self.source, last.end_byte()))
        {
            self.split.problem(Problem::Unknown);
        }
        let (args, spans) = self.args(&after);
        let mut readings = self.word(&word);
        // `rem` read as a command's word (`rem.`, `rem/`, `rem,`, `r^em`):
        // what follows it is skipped, as a comment's text is, with the line a
        // caret and a line break join to it (see [`Self::joined_line`]).
        if readings.iter().any(|reading| {
            reading
                .program
                .known()
                .is_some_and(|program| program.eq_ignore_ascii_case("rem"))
        }) {
            if let Some(range) = span(&word) {
                let skipped = source_text::slice(self.source, range.end..node.end_byte());
                self.joined_after(node, skipped, level);
            }
        }
        // `call.bat`, `for.exe`: the built-in cmd may read before the dot.
        let mut called = Vec::new();
        readings.retain(|reading| {
            if !reading.before_dot {
                return true;
            }
            match reading
                .program
                .known()
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("call") => match self.called(reading) {
                    Some(more) => {
                        called.extend(more);
                        false
                    }
                    None => true,
                },
                Some("for") => !self.bad_for(reading, &args),
                _ => true,
            }
        });
        readings.extend(called);
        let statement = readings.iter().any(|reading| {
            let name = reading.program.known().map(str::to_ascii_lowercase);
            match name.as_deref() {
                Some("if" | "for") => true,
                Some("call") => !reading
                    .first
                    .first()
                    .and_then(|(first, _)| first.known())
                    .is_some_and(|first| first.starts_with(':')),
                _ => false,
            }
        });
        if statement {
            self.split.problem(Problem::Opaque);
        }
        let mut units = Vec::new();
        for reading in readings {
            let raw = raw_arguments(&reading, &after).and_then(|range| self.source.get(range));
            let mut unit = self.unit(reading, args.clone(), spans.clone(), &after, stage);
            if let Some(raw) = raw {
                self.own_split(&mut unit, raw);
            }
            units.push(unit);
        }
        launch::add_readings(self.split, units, self.depth);
    }

    /// What a `call` that cmd may read before a `.`, `\` or `:` of its
    /// word runs (`call.bat x`): the program the rest of the word names,
    /// read with the character that ends the built-in's name (`.bat`, or
    /// `\..\Windows\System32\shutdown.exe`, a path) and without it, as
    /// `echo.` drops it (`bat`, or a built-in: `call.rd /s /q C:\x` runs
    /// `rd`). `None` when the rest is not known or is that character alone.
    pub(super) fn called(&self, reading: &Reading) -> Option<Vec<Reading>> {
        let (first, span) = reading.first.first()?;
        first.known()?;
        let word = self.source.get(span.clone())?;
        let mut chars = word.char_indices();
        chars.next();
        let (at, _) = chars.next()?;
        let mut readings = self.path(word, span.start);
        readings.extend(self.name(&word[at..], span.start + at));
        Some(readings)
    }

    /// Whether a `for` that cmd may read before a `.`, `\` or `:` of its
    /// word (`for.exe`) is one it refuses: the word after the name, read
    /// with the character that ends the name or without it, starts neither
    /// a loop variable (`%`) nor an option (`/`), so cmd reports a syntax
    /// error and runs nothing for it. The rest of the word must be one
    /// piece the line shows whole: a word with a part only known when it
    /// runs, or quoted or expanded apart (`for.;%i in (1) do …`), may start a
    /// loop variable after the delimiters, and so keeps the built-in reading.
    pub(super) fn bad_for(&self, reading: &Reading, args: &[Arg]) -> bool {
        let [(first, _)] = reading.first.as_slice() else {
            return false;
        };
        let Some(first) = first.known() else {
            return false;
        };
        let dropped = first.get(1..).unwrap_or_default();
        let next = if dropped.trim_start_matches(DELIMITERS).is_empty() {
            match args.first() {
                Some(arg) => arg.known(),
                None => Some(""),
            }
        } else {
            Some(dropped.trim_start_matches(DELIMITERS))
        };
        let starts_loop = |text: &str| text.starts_with(['%', '/', '^', '!']);
        next.is_some_and(|next| !starts_loop(next)) && !starts_loop(first)
    }

    /// The arguments of a program that splits its own command line, as
    /// it reads them: cmd hands every program it starts, all but its own
    /// built-in commands, the text after its name as written, carets outside
    /// quotes and variables apart (`raw`), and the program splits it. A
    /// program does so by the C runtime's rules, where `\"` is a quote and a
    /// quote does not end a word (`bash -c "echo \"hi\"; rm -rf ~"` hands
    /// bash `echo "hi"; rm -rf ~`), and so does a runner or a wrapper that
    /// starts another (`uv run bash -c …`, `wsl …`, `git submodule foreach
    /// …`). `start` hands the program it starts the same text, after a title
    /// in quotes. `cmd` runs the text after `/c` as it is, quotes and all
    /// (`cmd /c bash -c "rm -rf ~"`), by its own rule for the quotes around
    /// it. A word with a variable that is only known when it runs is unknown.
    pub(super) fn own_split(&self, unit: &mut Unit, raw: &str) {
        let Some(key) = unit.key() else {
            return;
        };
        let Some(program) = unit.program.known() else {
            return;
        };
        let start = program.eq_ignore_ascii_case("start");
        if is_built_in(program) && !start {
            return;
        }
        let text = uncaret(raw);
        // Each word, and the text it was written as: a word only known when
        // it runs keeps its quotes (`docker rm -f "%IDS%"` is one name).
        let words = if key == "cmd" {
            native::words("cmd", &[], &text)
                .into_iter()
                .map(|word| (word.clone(), word))
                .collect()
        } else {
            let mut words = native::argv_written(&text);
            // `start "title" program …`: the title is no argument (see
            // `Self::unit`).
            if start && text.trim_start().starts_with('"') && words.len() >= 2 {
                words.remove(0);
            }
            words
        };
        unit.args = words
            .into_iter()
            .map(|(word, written)| {
                expand_variables(&word, self.split).map_or(Arg::Unknown(written), Arg::Known)
            })
            .collect();
    }

    /// The unit of `reading`, the program and what is left of its word, and
    /// then `args`, the arguments after the word, made of the grammar's
    /// `pieces`; `spans` are where each argument is in the source.
    pub(super) fn unit(
        &self,
        reading: Reading,
        mut args: Vec<Arg>,
        mut spans: Vec<Range<usize>>,
        pieces: &[Node<'_>],
        stage: Option<Stage>,
    ) -> Unit {
        let Reading { program, first, .. } = reading;
        // `start "title" program …`: cmd takes a first quoted argument as
        // the window's title, which the values here no longer show.
        let title = first.is_empty()
            && pieces
                .first()
                .is_some_and(|first| first.kind() == kinds::STRING);
        for (at, (first, span)) in first.into_iter().enumerate() {
            args.insert(at, first);
            spans.insert(at, span);
        }
        let key = program
            .known()
            .map(|program| unit::key(program, Shell::Cmd));
        if matches!(key.as_deref(), Some("cd" | "chdir" | "pushd")) {
            self.one_folder(&mut args, &spans);
        }
        if program
            .known()
            .is_some_and(|program| program.eq_ignore_ascii_case("start"))
            && args.len() >= 2
            && title
        {
            args.remove(0);
        }
        let mut unit = Unit::new(Shell::Cmd, program, args, stage);
        if self.input {
            unit.stdin = Some(Arg::Unknown("<input>".to_string()));
        }
        unit
    }
}
