// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Reads code of another language and says what it is certain to do:
//! [`read`] and [`understand`].
//!
//! A shell line can hand an interpreter code (`python3 -c`, `node -e`, `ruby
//! -e`), and an agent can write a script or run a snippet directly. The code
//! does what the shell commands that do the same would do, so what matters
//! to a guard is which files it deletes, writes, reads and moves, and what it
//! runs. This crate reads Python, JavaScript (Node, Bun and Deno), Ruby and
//! Perl (behind its `ruby` and `perl` features, on by default) with their own tree-sitter
//! grammars and answers two questions of a piece of code:
//!
//! - **What is it certain to do?** [`read`] gives the [`Act`]s the code
//!   makes, in the order it makes them: a delete, a write, a read, a move, a
//!   program started, an environment changed, each with the paths it names.
//!   What the reader cannot follow comes out as an [`Act::Unread`] and the
//!   other acts of code it does not run as written (a call it has no row
//!   for, code loaded from the network), never left out.
//! - **Does it understand the code?** [`understand`] holds the code to a
//!   strict allow-list: a few plain statements whose every call, name and
//!   import is on a short list that only computes. Code outside it is
//!   [`Understanding::NotUnderstood`], and a caller must not take "no acts"
//!   for "does nothing" for such code. The acts are kept whatever the code
//!   looks like; that it is understood is what makes finding none safe.
//!
//! The reader judges nothing. Whether a delete of a path is risky is the
//! caller's, which turns an act into what it already judges: a delete is
//! `rm -rf PATH`, a write a write to that path, a command line a script a
//! shell reads. It does no I/O and reads no environment: a path is the text
//! the code gives, never what is on disk, and the same code gives the same
//! answer on every machine. Code it cannot read is not understood, never
//! understood by default, and nothing it is given makes it panic or run past
//! its limits (see [`MAX_DEPTH`], [`MAX_TREE_DEPTH`] and [`MAX_LEN`]).
//!
//! ```
//! use shell_cassandra_code::{read, understand, Act, Arg, Language, Understanding};
//!
//! // A snippet that computes is understood, and does nothing to a file.
//! let code = "print(1 + 1)";
//! assert!(read(Language::Python, code).acts.is_empty());
//! assert_eq!(
//!     understand(Language::Python, code),
//!     Understanding::Understood { imports: true },
//! );
//!
//! // A delete is an act with the path it names, kept whatever the code is.
//! let code = "import shutil\nshutil.rmtree('/home/me')";
//! let reading = read(Language::Python, code);
//! assert!(matches!(&reading.acts[..], [Act::Remove(Arg::Known(path))] if path == "/home/me"));
//! assert_eq!(understand(Language::Python, code), Understanding::NotUnderstood);
//!
//! // A name only known when the code runs is an argument it does not know.
//! let reading = read(Language::JavaScript, "require('fs').rmSync(process.argv[1])");
//! assert!(matches!(&reading.acts[..], [Act::Remove(Arg::Unknown(_))]));
//! ```

mod analysis;
mod lang;
mod parse;
mod scan;
mod strict;
#[cfg(feature = "__testing")]
#[doc(hidden)]
pub mod testing;

pub use self::analysis::literals::{is_data_url, is_foreign_module};
pub use self::parse::{Arg, Budget, MAX_DEPTH, MAX_LEN, MAX_TREE_DEPTH};

/// The languages whose code is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// Python, as the reference interpreter reads it.
    Python,
    /// JavaScript, as Node, Bun and Deno read it.
    JavaScript,
    /// Ruby, as the reference interpreter (`CRuby`) reads it. Read only with
    /// the crate's `ruby` feature (on by default): without it, Ruby code is
    /// not read (an [`Act::Unread`] alone, not understood, not taken to
    /// parse).
    Ruby,
    /// Perl, as `perl` 5 reads it. Read only with the crate's `perl` feature
    /// (on by default): without it, Perl code is not read (an
    /// [`Act::Unread`] alone, not understood, not taken to parse). With it,
    /// [`read`] finds the acts it is certain to do and [`understand`] accepts
    /// only a small subset read directly from the text.
    Perl,
}

/// What reading code found, in the order the code gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// `rm -rf PATH`: a file or a whole tree goes.
    Remove(Arg),
    /// Writes into a file, makes one, or truncates it.
    Write(Arg),
    /// Reads a file (`open(path)`, `readFileSync(path)`, the source of a
    /// copy): judged as `cat PATH` is, so a key it names is a read of one.
    Read(Arg),
    /// Reads a folder and everything under it (`TarFile.add`, the folder
    /// `shutil.make_archive` packs): judged as `grep -r` is, so a folder that
    /// holds a key, or the home directory, is a read of one.
    ReadTree(Arg),
    /// A path handed to a call the reader does not know: it may read it,
    /// write it or delete it, so the caller cannot take the code for
    /// understood, unless the path is a key, which is judged as `cat PATH` is.
    Opaque(Arg),
    /// `mv FROM TO`.
    Move {
        /// What moves.
        from: Arg,
        /// Where it goes.
        to: Arg,
    },
    /// `ln TARGET LINK`.
    Link {
        /// What the link points to.
        target: Arg,
        /// The link itself.
        link: Arg,
    },
    /// `chmod MODE PATH`; `mode` is in octal where the code gives a number.
    Chmod {
        /// The path whose permissions change.
        path: Arg,
        /// The mode it is given.
        mode: Arg,
    },
    /// `chown OWNER PATH`.
    Chown(Arg),
    /// The process moves to another directory: the paths after it are read
    /// from there.
    Chdir(Arg),
    /// What a call that starts a program does, run from the directory its
    /// `cwd` option names: judged as if the code had moved there first, and
    /// back where it was after.
    In(Arg, Vec<Act>),
    /// A command line a shell runs: `os.system`, `child_process.exec`.
    Script(Arg),
    /// A program and its arguments, run without a shell: the program first.
    Program(Vec<Arg>),
    /// Code the code runs from a literal (`exec("…")`), to be read in its own
    /// language.
    Code(Language, String),
    /// Something the reader cannot follow, as a short piece of the code.
    Unread(String),
    /// Code loaded from the network (`import … from 'https://…'`): it is
    /// downloaded and run, and not read.
    Downloaded(String),
    /// Code loaded from a file outside the workspace (`require('/tmp/x.js')`,
    /// `fork('../x.js')`), which is not the workspace's own and is not read.
    Loads(String),
    /// A write to the environment of the process itself (`os.environ[...] =`,
    /// `os.putenv`, `process.env.X =`): a program the code starts after it
    /// is given the variable.
    Environment,
    /// What a call that starts a program does, given an environment the code
    /// sets: it may hold a variable that loads code (`PYTHONPATH`,
    /// `NODE_OPTIONS`), so the caller cannot take the program for the one it
    /// reads.
    Started(Vec<Act>),
}

/// Everything one piece of code does.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// What the code does, in the order it does it.
    pub acts: Vec<Act>,
    /// Whether the code nests too deeply to read in full.
    pub deep: bool,
}

impl Reading {
    pub(crate) fn unread(&mut self, code: &str) {
        self.acts.push(Act::Unread(analysis::shorten(code)));
    }

    pub(crate) fn only_unread(code: &str) -> Self {
        let mut reading = Self::default();
        reading.unread(code);
        reading
    }

    pub(crate) fn unread_if_stopped(&mut self, budget: &Budget, code: &str) {
        if budget.is_spent() && !self.acts.iter().any(|act| matches!(act, Act::Unread(_))) {
            self.unread(code);
        }
    }
}

/// Read `code` in `language`: what it does to files and what it runs.
///
/// What the reader finds is kept wherever the code comes from and however it
/// is written; that it found nothing says nothing of whether the code does
/// nothing (see [`understand`]). Code with a syntax error is not read
/// through it: the reading is an [`Act::Unread`] alone (the interpreter
/// raises before it runs a thing), and so is code the reader stops on, past
/// the work its [`Budget`] allows. Each call makes a budget of its own and
/// parses the code again: a caller that asks more than one question of the
/// same code asks them through one [`Budget`].
#[must_use]
pub fn read(language: Language, code: &str) -> Reading {
    Budget::new(code.len()).read(language, code)
}

impl Budget {
    /// [`read`] `code` in `language`, within what is left of this budget.
    #[must_use]
    pub fn read(&self, language: Language, code: &str) -> Reading {
        let mut reading = lang::read(language, code, self);
        reading.acts = analysis::mark_environment(std::mem::take(&mut reading.acts));
        reading
    }

    /// [`understand`] `code` in `language`, within what is left of this
    /// budget: code whose reading is stopped is not understood.
    #[must_use]
    pub fn understand(&self, language: Language, code: &str) -> Understanding {
        strict::understand(language, code, self)
    }

    /// [`understand_python2`] `code`, within what is left of this budget.
    #[must_use]
    pub fn understand_python2(&self, code: &str) -> Understanding {
        strict::understand_python2(code, self)
    }

    /// [`parses`]: whether `code` in `language` parses whole, within what is
    /// left of this budget.
    #[must_use]
    pub fn parses(&self, language: Language, code: &str) -> bool {
        lang::parses(language, code, self)
    }
}

/// Whether `code` in `language` parses whole: its grammar reads it with no
/// error, as [`read`] reads it (Python with its line ends as the interpreter
/// reads them, JavaScript with a hashbang line ended where the language ends
/// it). Code that does not parse is not read through its error: [`read`]
/// gives an [`Act::Unread`] alone; a caller that tells such code from code
/// it parses but does not follow asks this. Code whose parse is stopped,
/// past the work the grammar may do for it (see [`Budget`] and the crate's
/// design page), is not said to parse either: it is code not read.
#[must_use]
pub fn parses(language: Language, code: &str) -> bool {
    Budget::new(code.len()).parses(language, code)
}

/// Why the reader does not parse `code` in `language` at all, in words, when
/// it is code the grammar reads otherwise than the language does, or past
/// what the grammar's scanner keeps: a heredoc's word it cannot hold, an
/// embedded document it ends elsewhere, an escape the language reads longer,
/// more literals and heredocs than it holds (Ruby), or, in JavaScript and
/// Ruby, a space or blank past ASCII where the grammar's scanner may ask the
/// host's C library about it (or a character past ASCII where it asks of a
/// letter or a digit), which the libraries class differently. Code that is
/// stopped for the work its parse would take, or that nests too deeply, has
/// none, and is told by [`Budget`] being spent.
#[must_use]
pub fn refusal(language: Language, code: &str) -> Option<&'static str> {
    lang::refusal(language, code)
}

/// Whether the code is read whole (see [`understand`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Understanding {
    /// Something in the code is outside the allow-list: it does not parse,
    /// holds no statement, or has a function, a loop, a call or an import the
    /// reader has no row for.
    NotUnderstood,
    /// The code is a few plain statements that compute, and its only acts are
    /// the ones [`read`] gives.
    Understood {
        /// Whether the code may load a module, which looks in the folder the
        /// code runs in first: all Python code does, with or without an
        /// `import` (an uncaught exception imports `traceback`), so it is
        /// understood only when that folder is the caller's own. JavaScript
        /// that is understood has no import at all.
        imports: bool,
    },
}

/// Whether `code` is read whole: nothing in it is outside the allow-list.
///
/// The code is held to a strict subset, for Python, JavaScript and Ruby alike
/// (Ruby is held to more, and Perl, whose lexer reads a `/`, a `<` or a `{` by
/// what comes before it, to a smaller one read from the text; see the crate's
/// design page):
///
/// - it parses, and holds at least one statement;
/// - its statements are expression statements, assignments to a plain name
///   and `if`/`else`, so the code runs straight through;
/// - its calls are on a short list that only computes (`print`, `len`, `str`,
///   `time.time`, `console.log`, `Math.max`, the methods of a string or a
///   list), or `open` in Python, which the reader judges by its path and
///   mode;
/// - its imports are the modules built into the interpreter binary (`sys`,
///   `errno`, `itertools`, `time`) in Python 3, and `sys` and `errno` alone
///   in Python 2 (see [`understand_python2`]), which no file in the folder
///   the code runs in can stand in for, and it has no import, `require` or
///   `eval` in JavaScript;
/// - it names nothing that is not a name it set, a call on the list or a
///   module on the list that it imported, and sets none of those;
/// - it reaches into nothing: no attribute that starts with an underscore,
///   and in JavaScript no member other than `length` and the methods on the
///   list.
///
/// The list is an allow-list of what the grammar may hold, never a list of
/// what is known to be dangerous: code with anything else in it is
/// [`Understanding::NotUnderstood`] because the reader has no row for what it
/// does, whatever [`read`] found in it.
#[must_use]
pub fn understand(language: Language, code: &str) -> Understanding {
    Budget::new(code.len()).understand(language, code)
}

/// Whether `code` that Python 2 runs is read whole: the same subset as
/// [`understand`] for [`Language::Python`], but with only `sys` and `errno` to
/// import. `time` and `itertools` are shared files of Python 2's
/// `lib-dynload`, which the import path reaches after the folder the code runs
/// in, and `builtins` is no built-in module there (it is `__builtin__`), so a
/// file of that name in the folder would run.
#[must_use]
pub fn understand_python2(code: &str) -> Understanding {
    Budget::new(code.len()).understand_python2(code)
}

/// Whether Python, when it reads `code` as bytes (from its input, or the
/// bytes literal given to `exec`, `eval` or `compile`), honours a coding
/// declaration that decodes it to other text than the reader sees: it
/// always reads the text as UTF-8. UTF-8 itself, and the ASCII-compatible
/// encodings for a text that is all ASCII, read the same. Such code is not
/// read: a caller that hands Python code its input does not take it for
/// understood.
#[must_use]
pub fn declares_other_encoding(code: &str) -> bool {
    lang::python::declares_other_encoding(code)
}

/// The README's example, compiled and run with the doctests so it cannot
/// drift from the code. Only rustdoc's doctest pass reads the file, so
/// building this crate never needs the README.
#[cfg(doctest)]
#[allow(
    clippy::disallowed_macros,
    reason = "the README include is read by rustdoc's doctest pass only"
)]
#[doc = include_str!("../README.md")]
mod readme {}
