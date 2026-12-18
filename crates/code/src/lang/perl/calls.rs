// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What each Perl call does to files.

use tree_sitter::Node;

use crate::analysis::{kill, mode, named_path, shorten};
use crate::lang::scripting::ScriptReader;
use crate::parse::Arg;
use crate::Act;

use super::shape::Shape;
use super::tables::{is_file_test, COPY, LISTS, MOVE, PATH_MAKE, PATH_REMOVE, POSIX_PURE, PURE};
use super::Reader;

/// What `$_` stands for when a call is given no argument.
const TOPIC: &str = "$_";

/// Where `utime` takes its files: after the access and modification times.
const UTIME_FILES_AT: usize = 2;

/// Whether the reader knew a call's name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Handled {
    Yes,
    No,
}

impl Reader<'_, '_> {
    /// A call: what its name does, and what it does with its arguments.
    pub(super) fn call(&mut self, call: &Shape<'_>) {
        if call.dynamic || call.name.starts_with("CORE::GLOBAL::") {
            self.unread(call.node);
            return;
        }
        if self.perform(call) == Handled::No {
            self.unread(call.node);
        }
    }

    /// Does what the call's name stands for, and says whether it knew it.
    fn perform(&mut self, call: &Shape<'_>) -> Handled {
        let base = call.base();
        let args = call.args.as_slice();
        let bare = call.qualified().is_none();
        if !bare && !self.module_function(call) {
            return Handled::No;
        }
        match base {
            "unlink" => self.unlink(args),
            "rmdir" => self.act_on_first(args, Act::Remove),
            "mkdir" => self.act_on_first(args, Act::Write),
            "truncate" => self.write_at(args, 0, false),
            "utime" => self.write_at(args, UTIME_FILES_AT, true),
            "rmtree" | "remove_tree" => self.tree_paths(args, Act::Remove),
            "mkpath" | "make_path" => self.tree_paths(args, Act::Write),
            "open" => self.open(call),
            "sysopen" => self.sysopen(call),
            "copy" | "cp" | "syscopy" => self.copy(args),
            "move" | "mv" | "rename" => self.move_files(args),
            "link" | "symlink" => self.link_files(args),
            "chmod" => self.chmod_files(args),
            "chown" => self.chown_files(args),
            "chdir" => self.chdir(args),
            "system" | "exec" => self.spawn(call),
            "readpipe" => self.readpipe(args),
            "open2" | "open3" => self.open_pipes(call, base == "open2"),
            "kill" => self.kill_pids(args),
            "delete" => self.delete(args),
            "eval" | "do" => {}
            list if LISTS.contains(&list) => self.list_dir(args, list == "opendir"),
            _ if bare
                && (PURE.contains(&base) || POSIX_PURE.contains(&base) || is_file_test(base)) => {}
            _ if !bare && call.qualified() == Some("POSIX") && POSIX_PURE.contains(&base) => {}
            _ if self.declared.contains(base) => {}
            _ => return Handled::No,
        }
        Handled::Yes
    }

    /// `unlink`: every argument is removed, and `$_` when there are none.
    fn unlink(&mut self, args: &[Node<'_>]) {
        if args.is_empty() {
            self.act(Act::Remove(Arg::Unknown(TOPIC.to_string())));
        }
        for at in 0..args.len() {
            self.each(args, at, false, Act::Remove);
        }
    }

    /// `rmdir` and `mkdir`: the first argument only, and `$_` when there is none.
    fn act_on_first(&mut self, args: &[Node<'_>], act: fn(Arg) -> Act) {
        if args.is_empty() {
            self.act(act(Arg::Unknown(TOPIC.to_string())));
        }
        self.each(&args[..args.len().min(1)], 0, false, act);
    }

    /// `truncate` and `utime`: the file at `at` is written, and with `many` the
    /// ones after it.
    fn write_at(&mut self, args: &[Node<'_>], at: usize, many: bool) {
        // A file handle (`truncate FH, 0`) is no path.
        let given = args.get(at).filter(|arg| arg.kind() != "bareword");
        if let Some(given) = given {
            for path in self.paths(*given, false) {
                self.act(Act::Write(path));
            }
        }
        for arg in args.iter().skip(at + 1).filter(|_| many) {
            for path in self.paths(*arg, false) {
                self.act(Act::Write(path));
            }
        }
    }

    /// `rename FROM, TO`: each source moves to the target; a handle is no file.
    fn move_files(&mut self, args: &[Node<'_>]) {
        if let (Some(from), Some(to)) = (args.first(), args.get(1)) {
            if !self.handle(*from) && !self.handle(*to) {
                let target = self.arg(*to);
                for source in self.paths(*from, false) {
                    self.act(Act::Move {
                        from: source,
                        to: target.clone(),
                    });
                }
            }
        }
    }

    /// `link` and `symlink`: the first argument is the target.
    fn link_files(&mut self, args: &[Node<'_>]) {
        if let (Some(target), Some(link)) = (args.first(), args.get(1)) {
            let target = self.arg(*target);
            let link = self.arg(*link);
            self.act(Act::Link { target, link });
        }
    }

    /// `chmod MODE, FILES`.
    fn chmod_files(&mut self, args: &[Node<'_>]) {
        if let Some(given) = args.first() {
            let given_mode = self.mode_of(*given);
            for arg in args.iter().skip(1) {
                for path in self.paths(*arg, false) {
                    self.act(Act::Chmod {
                        path,
                        mode: given_mode.clone(),
                    });
                }
            }
        }
    }

    /// `chown USER, GROUP, FILES`.
    fn chown_files(&mut self, args: &[Node<'_>]) {
        for arg in args.iter().skip(2) {
            for path in self.paths(*arg, false) {
                self.act(Act::Chown(path));
            }
        }
    }

    /// `chdir`: to the given directory, or home when there is none.
    fn chdir(&mut self, args: &[Node<'_>]) {
        let to = match args.first() {
            Some(dir) => self.arg(*dir),
            None => Arg::Known("~".to_string()),
        };
        self.act(Act::Chdir(to));
    }

    /// `readpipe`: the command is a script, `$_` when there is none.
    fn readpipe(&mut self, args: &[Node<'_>]) {
        let script = match args.first() {
            Some(command) => self.arg(*command),
            None => Arg::Unknown(TOPIC.to_string()),
        };
        self.act(Act::Script(script));
    }

    /// `open2` and `open3`: the command follows two or three handles.
    fn open_pipes(&mut self, call: &Shape<'_>, two: bool) {
        let handles = if two { 2 } else { 3 };
        let words: Vec<Node<'_>> = call.args.iter().skip(handles).copied().collect();
        self.command(&words, call.node);
    }

    /// `kill SIGNAL, PIDS`: signal zero only tests that a process exists.
    fn kill_pids(&mut self, args: &[Node<'_>]) {
        let signal_zero = args
            .first()
            .is_some_and(|signal| self.text(*signal).trim() == "0");
        if signal_zero {
            return;
        }
        for pid in args.iter().skip(1) {
            let literal = self.parts(*pid, 1).value();
            let text = literal.unwrap_or_else(|| self.text(*pid).to_string());
            self.act(kill(&text));
        }
    }

    /// `delete $ENV{...}` changes the environment.
    fn delete(&mut self, args: &[Node<'_>]) {
        if args.first().is_some_and(|first| self.is_env(*first)) {
            self.act(Act::Environment);
        }
    }

    /// `opendir` and `glob`: a literal path is one the code lists. `opendir`
    /// takes it after its handle.
    fn list_dir(&mut self, args: &[Node<'_>], after_handle: bool) {
        if let Some(arg) = args.get(usize::from(after_handle)) {
            let parts = self.parts(*arg, 1);
            let found = parts.value().as_deref().and_then(named_path);
            if let Some(found) = found {
                self.act(Act::Opaque(found));
            }
        }
    }

    /// Whether a qualified name is a function of a module the reader has rows
    /// for (`File::Path::rmtree`, `IPC::Open3::open3`).
    pub(super) fn module_function(&self, call: &Shape<'_>) -> bool {
        let base = call.base();
        match call.qualified() {
            Some("File::Path") => PATH_REMOVE.contains(&base) || PATH_MAKE.contains(&base),
            Some("File::Copy") => COPY.contains(&base) || MOVE.contains(&base),
            Some("IPC::Open2") => base == "open2",
            Some("IPC::Open3") => base == "open3",
            _ => false,
        }
    }

    /// The arguments of `rmtree` and `mkpath`: paths, lists of them and
    /// arrays of them, with the numbers and the options hash that may follow
    /// left out.
    pub(super) fn tree_paths(&mut self, args: &[Node<'_>], act: fn(Arg) -> Act) {
        for (at, arg) in args.iter().enumerate() {
            if arg.kind() == "number" || (at > 0 && arg.kind() == "anonymous_hash_expression") {
                continue;
            }
            for path in self.paths(*arg, false) {
                self.act(act(path));
            }
        }
    }

    /// Whether `node` is a file handle, not a path: a bareword, a glob or a
    /// reference to one.
    pub(super) fn handle(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "bareword" | "glob" | "filehandle" => true,
            "refgen_expression" => node
                .named_child(0)
                .is_some_and(|inner| matches!(inner.kind(), "glob" | "scalar")),
            _ => false,
        }
    }

    /// `copy(FROM, TO)`: the source is read, the target is written; a handle
    /// is no file.
    pub(super) fn copy(&mut self, args: &[Node<'_>]) {
        if let Some(from) = args.first().filter(|from| !self.handle(**from)) {
            for source in self.paths(*from, true) {
                self.act(Act::Read(source));
            }
        }
        if let Some(to) = args.get(1).filter(|to| !self.handle(**to)) {
            let target = self.arg(*to);
            self.act(Act::Write(target));
        }
    }

    /// The mode `chmod` is given: octal for a number literal.
    pub(super) fn mode_of(&mut self, node: Node<'_>) -> Arg {
        let text = self.text(node).to_string();
        if node.kind() == "number" {
            if let Some(octal) = mode(&text) {
                return Arg::Known(octal);
            }
        }
        Arg::Unknown(shorten(&text))
    }
}
