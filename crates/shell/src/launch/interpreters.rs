// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Shells and interpreters given a script, inline code, or their input:
//! which is which, and the perl in-place edits read like `sed -i`.

use super::wrappers::{runner, runner_in, running, running_package, DELETERS};
use super::{after_options, after_options_by, is_stdin, join, Launch, Word};
use crate::fish::{self};
use crate::inline;
use crate::unit::{Arg, Reads};

mod clusters;
mod fish_code;
mod javascript;
mod names;
mod options;
mod perl;
mod rake;
mod ruby_tools;
mod shells;

pub(crate) use crate::program::{
    is_gem, is_interpreter, is_ipython, is_jruby, is_node, is_py_launcher, is_python, is_ruby,
    is_shell, is_ts_node, loads_ruby_libraries, ShellFamily,
};
use clusters::bash_long;
pub(crate) use clusters::{cluster, long_option};
pub(crate) use fish_code::fish_codes;
pub(super) use fish_code::UNREAD_FISH;
use fish_code::{fish, fish_option, fish_valued};
use javascript::fetched;
pub(super) use javascript::{bun, deno, reads_input};
pub(crate) use javascript::{BUN_VALUES, DENO_VALUES};
use names::py_lists;
pub(crate) use names::{own_args, py_picks_three};
use options::{bundle_has_code, RUNS_GIVEN};
pub(crate) use options::{code_options, options, ruby_tail};
pub(crate) use perl::perl_edits;
pub(super) use rake::{rails, rake};
pub(crate) use rake::{rails_or_rake, template_from};
use ruby_tools::ruby_script;
use shells::generic_script;
pub(super) use shells::{shell, trap, trap_inherited};

/// Whether an interpreter is handed an input: something piped into it, or a
/// file redirected onto it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    /// It is handed one.
    Handed,
    /// It is not.
    Nothing,
}

impl Input {
    /// `Handed` when `handed`.
    pub(super) fn of(handed: bool) -> Self {
        if handed {
            Self::Handed
        } else {
            Self::Nothing
        }
    }
}

/// An interpreter runs code the guard does not read when it is given code inline
/// or reads it from its input; a script file or a module is its own
/// business. The flags that carry inline code differ per interpreter, so a
/// bundle (`-le`, `-Sc`) is read letter by letter: `-E` is code for perl
/// but an encoding for ruby. Where the script is, is read with the
/// interpreter's own table of the options that take a value ([`options`]):
/// `perl -I lib` has no script, so it reads its input. `posix` is whether the
/// line is a POSIX shell's and `input` whether the interpreter is handed an
/// input (something piped into it, a file redirected onto it): a line with
/// nothing to run reads its input always under a POSIX shell, and under cmd
/// and PowerShell only when it is handed one.
pub(super) fn interpreter(key: &str, args: &[Arg], posix: bool, input: Input) -> Launch {
    let input = input == Input::Handed;
    let console = posix || input;
    // `py -0` lists the Pythons it knows; `py -3 …` runs Python 3 with the
    // rest.
    if is_py_launcher(key) && py_lists(args) {
        return Launch::Itself;
    }
    let args = own_args(key, args);
    let (short, long) = code_options(key);
    let read = options(key, args);
    // `ruby -S NAME …` runs the program NAME of `PATH` with the rest.
    if read.searches {
        if let Some(at) = read.script.filter(|_| is_ruby(key)) {
            // A name that is a path (`-S ~/x.rb`, `-S /dev/stdin`) is run as
            // the file it names, as `ruby PATH` runs it: it is judged as a
            // script below. Only a plain name is a program of `PATH`.
            // A name that starts with a dash is no program of `PATH`.
            if args[at].known().is_some_and(|name| name.starts_with('-')) {
                return Launch::Reads(Reads::Interpreter);
            }
            let plain = args[at].known().is_some_and(|name| {
                name != "-" && !name.contains(['/', '\\']) && crate::path::drive_of(name).is_none()
            });
            if plain {
                // Options that load code or move it are not read.
                if read.loads {
                    return Launch::Reads(Reads::Interpreter);
                }
                return Launch::Runs(at);
            }
        }
    }
    // CPython's words after the script or the module are its own
    // arguments, not the interpreter's: `python3 -m zipfile -c a.zip src`
    // makes an archive. Its table names every option that takes a value,
    // and it refuses one it does not know. Not so for the others that read
    // python's options: IPython reads its own options after the file (`-c`
    // there runs code), and PyPy has long options the table does not know
    // that take a value (`--jit off`), so every word of theirs is read.
    let cpython = key.starts_with("python") || is_py_launcher(key);
    let end = read
        .script
        .or(read.module.as_ref().map(|(_, own)| *own))
        .filter(|_| cpython && !read.unsure)
        .unwrap_or(args.len());
    let code = args.get(..end).unwrap_or(args).iter().any(|arg| {
        arg.known()
            .is_some_and(|text| match text.strip_prefix('-') {
                Some(bundle) if !bundle.is_empty() && !bundle.starts_with('-') => {
                    // A letter that takes the rest of the word as its value
                    // (`-Itest`, `-rbenchmark`) ends the bundle.
                    bundle_has_code(key, bundle, short)
                }
                _ => long.contains(&text),
            })
    });
    // Code in a `data:` URL that node loads first runs, and is not read.
    let code = code || (is_node(key) && inline::loads_foreign_code(args));
    // `ipython --InteractiveShellApp.exec_lines=… x.py` runs code first.
    let code = code || read.runs_code;
    let file = read.script.is_some() || read.module.is_some();
    let stdin = args.iter().any(|arg| arg.known().is_some_and(is_stdin));
    // Inline Python, JavaScript, Ruby and Perl are read, not left to the caller.
    if let (Some(language), Some(source)) = (inline::language(key), inline::code(key, args)) {
        return Launch::Inline(language, source);
    }
    // `perl -pi -e 's/a/b/' FILE` is an in-place edit like `sed -i`: its
    // files are judged as writes instead.
    if key == "perl" && perl_edits(args).is_some() {
        return Launch::Itself;
    }
    // `python3 --version` prints and exits: it reads no input.
    if !code && !stdin && !file && inline::prints(key, args) {
        return Launch::Itself;
    }
    if code || stdin {
        return Launch::Reads(Reads::Interpreter);
    }
    // `python3 -m timeit CODE` runs the code it is given, `-m pdb` what it
    // reads; a module only known when it runs may be any.
    if let Some((module, _)) = &read.module {
        match module.known() {
            Some(name) if RUNS_GIVEN.contains(&name) => return Launch::Reads(Reads::Interpreter),
            Some(_) => {}
            None => return Launch::Unread(module.clone()),
        }
    }
    if let Some(script) = read.script.map(|at| &args[at]) {
        // `python3 "$F"`, `python3 <(curl …)`: a script only known when it
        // runs, or a download. What `xargs` hands on is the files a listing
        // names.
        if script.known().is_none() && *script != Arg::Input {
            return Launch::Unread(script.clone());
        }
        // `node --stack-size 100 <<'JS'`: an option node passes to V8 may
        // take the word, and node its code from the input.
        if read.unsure && input {
            return Launch::Reads(Reads::Interpreter);
        }
    }
    // Nothing to run reads the input (the REPL) where there is one to read,
    // and so does `-i` once the script has run.
    if (!file || read.interactive) && console {
        Launch::Reads(Reads::Interpreter)
    } else {
        Launch::Itself
    }
}
