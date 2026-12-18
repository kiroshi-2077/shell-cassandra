//! Reading the first word and the arguments of a cmd command into the
//! programs and paths they name.

use std::ops::Range;

use tree_sitter::Node;

use super::{
    expand, find_unquoted, is_built_in, is_drive, names_program, span, touches, Reading, Walker,
    DELIMITERS,
};
use crate::cmd::kinds;
use crate::source_text;
use crate::unit;
use crate::unit::Arg;

impl Walker<'_> {
    /// How cmd reads a command's first word, made of the touching `pieces`:
    /// each program it may name, with what is left of the word as its first
    /// arguments.
    ///
    /// cmd ends the name at the first `,`, `;` or `=` outside quotes, as it
    /// does at a space, and skips them before the name: `shutdown,/s` is
    /// `shutdown /s`. The name is then read by [`Self::name`].
    pub(super) fn word(&self, pieces: &[Node<'_>]) -> Vec<Reading> {
        let Some(range) = span(pieces) else {
            return vec![Reading::program(Arg::Unknown(String::new()))];
        };
        let whole = source_text::slice(self.source, range.clone());
        let raw = whole.trim_start_matches(DELIMITERS);
        let start = range.start + (whole.len() - raw.len());
        if raw.is_empty() {
            return vec![Reading::program(Arg::Unknown(whole.to_string()))];
        }
        let (name, rest) = match find_unquoted(raw, |c| DELIMITERS.contains(&c)) {
            Some(end) => {
                let after = raw[end..].trim_start_matches(DELIMITERS);
                let from = start + (raw.len() - after.len());
                let rest = (!after.is_empty()).then(|| (self.known(after), from..range.end));
                (&raw[..end], rest)
            }
            None => (raw, None),
        };
        let mut readings = self.name(name, start);
        if let Some(rest) = rest {
            for reading in &mut readings {
                reading.first.push(rest.clone());
            }
        }
        readings
    }

    /// How cmd reads a command's name, `raw`, which is at `start` in the
    /// source.
    ///
    /// A name in quotes is a program's path. Otherwise cmd looks for one
    /// of its built-in commands at the start of the name, with the carets
    /// taken off (`r^d` is `rd`): the whole name, or the part before the
    /// first `+`, `/`, `[`, `]` or `(` (`rd/s`, `echo(x`), or the part
    /// before the first `.`, `\` or `:` (`echo.x`, `cd..`, `cd\x`). The
    /// rest of the name is the built-in's first argument; `echo` drops the
    /// one character after its name. In the last case cmd runs the file the
    /// name names instead when there is one, which only the disk can say: a
    /// name that names a program (`dir.bat`,
    /// `echo\..\..\Windows\System32\shutdown.exe`) is read both ways. A name
    /// that starts with no built-in is the path of a program (see
    /// [`Self::path`]).
    pub(super) fn name(&self, raw: &str, start: usize) -> Vec<Reading> {
        if raw.contains('"') {
            return self.path(raw, start);
        }
        // Each character as cmd reads it, carets taken off, and where it is
        // in `raw`.
        let mut chars = Vec::new();
        let mut iter = raw.char_indices();
        while let Some((at, c)) = iter.next() {
            if c == '^' {
                // A caret before a line break joins the next line, and
                // escapes the first character of it.
                let mut next = iter.next();
                if matches!(next, Some((_, '\r'))) {
                    next = iter.next();
                }
                if matches!(next, Some((_, '\n'))) {
                    next = iter.next();
                }
                if let Some(next) = next {
                    chars.push(next);
                }
            } else {
                chars.push((at, c));
            }
        }
        let text: String = chars.iter().map(|(_, c)| *c).collect();
        let prefix = |end: usize| -> String { chars[..end].iter().map(|(_, c)| *c).collect() };
        let find = |set: &[char]| chars.iter().position(|(_, c)| set.contains(c));
        let built_in = if is_built_in(&text) {
            Some((chars.len(), false))
        } else {
            find(&['+', '/', '[', ']', ',', ';', '=', '('])
                .filter(|end| is_built_in(&prefix(*end)))
                .map(|end| (end, false))
                .or_else(|| {
                    find(&['.', '\\', ':'])
                        .filter(|end| is_built_in(&prefix(*end)))
                        .map(|end| (end, true))
                })
        };
        let Some((end, maybe_file)) = built_in else {
            return self.path(raw, start);
        };
        let name = prefix(end);
        // `echo.x` says `x`.
        let skip = usize::from(name.eq_ignore_ascii_case("echo"));
        let first = chars
            .get(end + skip)
            .map(|(at, _)| (self.known(&raw[*at..]), start + at..start + raw.len()));
        let mut readings = vec![Reading {
            program: Arg::Known(name),
            first: first.into_iter().collect(),
            before_dot: maybe_file,
        }];
        if maybe_file {
            readings.extend(
                self.path(raw, start)
                    .into_iter()
                    .filter(|reading| reading.program.known().is_some_and(names_program)),
            );
        }
        readings
    }

    /// The programs a name that starts with no built-in, `raw` at `start`
    /// in the source, may run: a path, with the variables put in and the
    /// quotes taken off, judged by its last part (`C:\Windows\System32\cmd.exe`
    /// is `cmd`). A `/` outside the quotes ends the name (`cmd/c`,
    /// `"C:\x\cmd.exe"/c`) and starts the first argument, unless it follows
    /// a drive (`C:/Windows/System32/shutdown.exe` is `shutdown`). After a
    /// folder in a name with no quotes (`C:\Windows/System32/shutdown.exe`)
    /// it may be either, so both are read. A bare drive (`D:`) is the
    /// program `D` given `:`, as the grammar reads it.
    pub(super) fn path(&self, raw: &str, start: usize) -> Vec<Reading> {
        let end = start + raw.len();
        let whole = self.known(raw);
        if let Some(drive) = whole.known().filter(|text| is_drive(text)) {
            return vec![Reading {
                program: Arg::Known(drive[..1].to_string()),
                first: vec![(Arg::Known(":".to_string()), end.saturating_sub(1)..end)],
                before_dot: false,
            }];
        }
        let whole = Reading::program(whole);
        let Some(at) = find_unquoted(raw, |c| c == '/').filter(|at| *at > 0) else {
            return vec![whole];
        };
        let before = self.known(&raw[..at]);
        if before.known().is_some_and(is_drive) {
            return vec![whole];
        }
        let folder = !raw[..at].contains('"')
            && (raw[..at].contains(['\\', ':'])
                || before
                    .known()
                    .is_some_and(|text| text.contains(['\\', ':'])));
        let cut = Reading {
            program: before,
            first: vec![(self.known(&raw[at..]), start + at..end)],
            before_dot: false,
        };
        if folder {
            vec![cut, whole]
        } else {
            vec![cut]
        }
    }

    /// `text` with the quotes taken off and the variables that name a known
    /// place put in, or only known when it runs.
    pub(super) fn known(&self, text: &str) -> Arg {
        expand(&text.replace('"', ""), self.split)
            .map_or_else(|| Arg::Unknown(text.to_string()), Arg::Known)
    }

    /// The arguments of a list. cmd splits arguments at spaces only, so the
    /// pieces the grammar gives that touch (`%USERPROFILE%` and `\x`) are
    /// one argument.
    pub(super) fn args(&self, pieces: &[Node<'_>]) -> (Vec<Arg>, Vec<Range<usize>>) {
        let mut args = Vec::new();
        let mut spans = Vec::new();
        let mut group: Vec<Node<'_>> = Vec::new();
        for &piece in pieces {
            if group
                .last()
                .is_some_and(|last| !touches(self.source, last.end_byte(), piece.start_byte()))
            {
                args.push(self.value(&group));
                spans.extend(span(&group));
                group.clear();
            }
            group.push(piece);
        }
        if !group.is_empty() {
            args.push(self.value(&group));
            spans.extend(span(&group));
        }
        (args, spans)
    }

    /// The operands of a cmd `cd` (`chdir`, `pushd`) written with more than
    /// one word (`cd My Folder`) as the one folder cmd reads: the words
    /// joined as written, the spaces between them kept and none after the
    /// last. A word known only when it runs, or a later `/d`, which cmd may
    /// read as the switch, leaves the folder known only when it runs. The
    /// operands are the `args` from the first that is no switch; `spans` are
    /// where each is in the source.
    pub(super) fn one_folder(&self, args: &mut Vec<Arg>, spans: &[Range<usize>]) {
        let first = args
            .iter()
            .position(|arg| !arg.known().is_some_and(unit::is_switch));
        let Some(first) = first.filter(|first| first + 1 < args.len()) else {
            return;
        };
        let (Some(start), Some(end)) = (spans.get(first), spans.last()) else {
            return;
        };
        let written = source_text::slice(self.source, start.start..end.end).to_string();
        let mut joined = Some(String::new());
        for (at, arg) in args.iter().enumerate().skip(first) {
            let gap = at
                .checked_sub(1)
                .filter(|before| *before >= first)
                .and_then(|before| {
                    self.source
                        .get(spans.get(before)?.end..spans.get(at)?.start)
                })
                .unwrap_or_default();
            joined = match (joined, arg.known()) {
                (Some(mut text), Some(word))
                    if !(at > first && word.eq_ignore_ascii_case("/d")) =>
                {
                    text.push_str(gap);
                    text.push_str(word);
                    Some(text)
                }
                _ => None,
            };
        }
        args.truncate(first);
        args.push(joined.map_or_else(|| Arg::Unknown(written), Arg::Known));
    }

    /// One argument made of touching pieces.
    pub(super) fn value(&self, pieces: &[Node<'_>]) -> Arg {
        let source = match (pieces.first(), pieces.last()) {
            (Some(first), Some(last)) => {
                source_text::slice(self.source, first.start_byte()..last.end_byte())
            }
            _ => "",
        };
        let mut value = String::new();
        for piece in pieces {
            let text = unit::text(piece, self.source);
            let text = match piece.kind() {
                kinds::STRING => text
                    .strip_prefix('"')
                    .map_or(text, |inner| inner.strip_suffix('"').unwrap_or(inner)),
                kinds::COMMAND_NAME
                | kinds::COMMAND_OPTION
                | kinds::ARGUMENT_VALUE
                | kinds::VARIABLE_REFERENCE
                | kinds::REDIRECT_TARGET => text,
                _ => return Arg::Unknown(source.to_string()),
            };
            match expand(text, self.split) {
                Some(text) => value.push_str(&text),
                None => return Arg::Unknown(source.to_string()),
            }
        }
        Arg::Known(value)
    }

    /// A redirect's target with its quotes taken off, as cmd takes them off
    /// before it opens the file: `< "C:\Users\me\.ssh\id_rsa"` reads the
    /// file the unquoted word names.
    pub(super) fn quoted_value(&self, target: Node<'_>) -> Arg {
        // The grammar ends the target at a space inside the quotes; cmd ends it
        // at the closing quote.
        let rest = source_text::slice(self.source, target.start_byte()..);
        let source = match rest.strip_prefix('"').and_then(|inner| inner.find('"')) {
            Some(close) => &rest[..close + 2],
            None => unit::text(&target, self.source),
        };
        let unquoted = source.replace('"', "");
        match expand(&unquoted, self.split) {
            Some(text) => Arg::Known(text),
            None => Arg::Unknown(source.to_string()),
        }
    }
}
