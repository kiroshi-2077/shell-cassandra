//! The lists of names the Ruby reader knows: programs, file utilities and calls with no effect.

/// The calls of `Kernel` and `Process` that start a program as `system`
/// does: a line a shell reads when it is one string, a program and its
/// arguments when it is more.
pub(super) const RUNS: [&str; 3] = ["system", "exec", "spawn"];

/// The calls of `Open3` that start a program as `spawn` does.
pub(super) const OPEN3: [&str; 6] = [
    "capture2",
    "capture2e",
    "capture3",
    "popen2",
    "popen2e",
    "popen3",
];

/// The calls of `Open3` that start each command they are given.
pub(super) const PIPELINES: [&str; 5] = [
    "pipeline",
    "pipeline_r",
    "pipeline_w",
    "pipeline_rw",
    "pipeline_start",
];

/// The calls of `FileUtils` that delete what their first argument names.
pub(super) const FILEUTILS_REMOVE: [&str; 12] = [
    "rm",
    "rm_f",
    "rm_r",
    "rm_rf",
    "rmtree",
    "remove",
    "remove_dir",
    "remove_entry",
    "remove_entry_secure",
    "remove_file",
    "rmdir",
    "safe_unlink",
];

/// The calls of `FileUtils` that make what their first argument names.
pub(super) const FILEUTILS_MAKE: [&str; 5] = ["touch", "mkdir", "mkdir_p", "makedirs", "mkpath"];

/// The calls of `FileUtils` that copy their first argument to their second.
pub(super) const FILEUTILS_COPY: [&str; 7] = [
    "cp",
    "copy",
    "cp_r",
    "copy_file",
    "copy_entry",
    "install",
    "cp_lr",
];

/// The calls of `FileUtils` that link their second argument to their first.
pub(super) const FILEUTILS_LINK: [&str; 6] = ["ln", "link", "ln_s", "symlink", "ln_sf", "ln_sr"];

/// The calls that run Ruby code given as a string.
pub(super) const EVALS: [&str; 4] = ["eval", "instance_eval", "class_eval", "module_eval"];

/// The calls that load code from a file the reader does not read.
pub(super) const LOADS: [&str; 4] = ["require", "require_relative", "load", "autoload"];

/// The calls that call or define a method by a name, or reach into an
/// object, so that what runs is no call the reader names.
pub(super) const INDIRECT: [&str; 18] = [
    "send",
    "__send__",
    "public_send",
    "method",
    "public_method",
    "instance_method",
    "define_method",
    "define_singleton_method",
    "const_get",
    "const_set",
    "instance_variable_get",
    "instance_variable_set",
    "class_variable_get",
    "class_variable_set",
    "alias_method",
    "remove_method",
    "undef_method",
    "set_trace_func",
];

/// The receivers whose every call reaches into the interpreter or the
/// machine.
pub(super) const INDIRECT_RECEIVERS: [&str; 5] =
    ["ObjectSpace", "Fiddle", "TracePoint", "RubyVM", "DL"];

/// The calls with no row that only print or stop: a path given to one is no
/// path a file is opened at.
pub(super) const HARMLESS: [&str; 12] = [
    "puts", "print", "p", "pp", "printf", "sprintf", "format", "warn", "raise", "fail", "abort",
    "exit",
];

/// The calls of `File`, `Dir` and `Pathname` that work out a path, or ask
/// what is at one, and open nothing: a path given to one is no file read.
pub(super) const NAMES_ONLY: [&str; 27] = [
    "join",
    "expand_path",
    "absolute_path",
    "absolute_path?",
    "basename",
    "dirname",
    "extname",
    "split",
    "exist?",
    "file?",
    "directory?",
    "symlink?",
    "readable?",
    "writable?",
    "executable?",
    "size",
    "size?",
    "zero?",
    "empty?",
    "mtime",
    "atime",
    "ctime",
    "ftype",
    "fnmatch",
    "fnmatch?",
    "home",
    "pwd",
];

/// The names that make a program the code starts run more than the code
/// says: `trap` with a string runs it as code.
pub(super) const TRAP_WORDS: [&str; 6] = [
    "IGNORE",
    "SIG_IGN",
    "DEFAULT",
    "SIG_DFL",
    "EXIT",
    "SYSTEM_DEFAULT",
];

/// The most links of a chain of `Pathname` joins (`p / "a" / "b"`) the
/// reader works out: past it, the path is one it does not know.
pub(super) const MAX_PATH_CHAIN: usize = 16;

/// Whether `name` is a call of `FileUtils` that acts on files.
pub(super) fn is_fileutils(name: &str) -> bool {
    FILEUTILS_REMOVE.contains(&name)
        || FILEUTILS_MAKE.contains(&name)
        || FILEUTILS_COPY.contains(&name)
        || FILEUTILS_LINK.contains(&name)
        || matches!(
            name,
            "mv" | "move" | "chmod" | "chmod_R" | "chown" | "chown_R" | "cd" | "chdir"
        )
}

/// The most rounds of finding the names a fetch reaches: a name set from
/// another that holds a fetch fetches too, and each round adds the names set
/// from the ones found before it.
pub(super) const MAX_FETCH_ROUNDS: usize = 4;

/// The calls on `ENV` that only read it.
pub(super) const READS_ENVIRONMENT: [&str; 17] = [
    "[]", "fetch", "key?", "has_key?", "include?", "keys", "values", "to_h", "each", "map",
    "select", "filter", "reject", "empty?", "size", "length", "dig",
];
