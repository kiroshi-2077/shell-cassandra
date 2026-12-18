//! The lists of names the Perl reader knows: pure functions, file modules and handle methods.

/// The built-ins that only work on values (and the handles the code opened),
/// and name no file: a path given to one is no path a file is opened at.
pub(super) const PURE: &[&str] = &[
    "print",
    "say",
    "printf",
    "sprintf",
    "length",
    "join",
    "split",
    "uc",
    "lc",
    "ucfirst",
    "lcfirst",
    "fc",
    "push",
    "pop",
    "shift",
    "unshift",
    "splice",
    "keys",
    "values",
    "each",
    "exists",
    "defined",
    "scalar",
    "abs",
    "int",
    "sqrt",
    "sin",
    "cos",
    "atan2",
    "exp",
    "log",
    "hex",
    "oct",
    "rand",
    "srand",
    "chomp",
    "chop",
    "chr",
    "ord",
    "substr",
    "index",
    "rindex",
    "reverse",
    "wantarray",
    "die",
    "warn",
    "exit",
    "time",
    "times",
    "localtime",
    "gmtime",
    "sleep",
    "alarm",
    "ref",
    "bless",
    "pack",
    "unpack",
    "quotemeta",
    "pos",
    "study",
    "vec",
    "lock",
    "caller",
    "wait",
    "waitpid",
    "fork",
    "getppid",
    "getpwuid",
    "getpwnam",
    "getlogin",
    "close",
    "closedir",
    "binmode",
    "eof",
    "read",
    "sysread",
    "syswrite",
    "seek",
    "sysseek",
    "tell",
    "telldir",
    "seekdir",
    "rewinddir",
    "readdir",
    "fileno",
    "getc",
    "readline",
    "flock",
    "select",
    "umask",
    "pipe",
    "stat",
    "lstat",
    "readlink",
    "delete",
    "undef",
    "local",
    "not",
    "return",
    "last",
    "next",
    "redo",
    "lcfirst",
    "sprintf",
    "prototype",
    "formline",
    "chained",
    "utf8::decode",
    "utf8::encode",
    "utf8::upgrade",
    "utf8::downgrade",
    "utf8::is_utf8",
    "sort",
    "map",
    "grep",
    "wait",
    "__PACKAGE__",
    "__FILE__",
    "__LINE__",
    "__SUB__",
    "exists",
];

/// The calls the reader finds a path read in only by what is at it: a path
/// given to one is a path the code lists, an `Opaque` act where it names a
/// place.
pub(super) const LISTS: [&str; 2] = ["opendir", "glob"];

/// The functions of `POSIX` that only work on values: `use POSIX qw(floor)`
/// is read, a `use POSIX` that imports everything is not.
pub(super) const POSIX_PURE: [&str; 6] = ["floor", "ceil", "fmod", "pow", "strftime", "mktime"];

/// The functions of `File::Path` that remove what their first arguments
/// name.
pub(super) const PATH_REMOVE: [&str; 2] = ["rmtree", "remove_tree"];

/// The functions of `File::Path` that make what their first arguments name.
pub(super) const PATH_MAKE: [&str; 2] = ["mkpath", "make_path"];

/// The functions of `File::Copy` that copy their first argument to their
/// second.
pub(super) const COPY: [&str; 3] = ["copy", "cp", "syscopy"];

/// The functions of `File::Copy` that move their first argument to their
/// second.
pub(super) const MOVE: [&str; 2] = ["move", "mv"];

/// The methods of `File::Spec` that work a path out and open nothing.
pub(super) const SPEC_METHODS: [&str; 13] = [
    "catfile",
    "catdir",
    "tmpdir",
    "curdir",
    "rootdir",
    "updir",
    "canonpath",
    "splitdir",
    "splitpath",
    "catpath",
    "file_name_is_absolute",
    "abs2rel",
    "rel2abs",
];

/// The methods of a file handle (`IO::Handle`, which Perl loads when one is
/// called) that only work on the handle the code opened.
pub(super) const HANDLE_METHODS: [&str; 14] = [
    "autoflush",
    "binmode",
    "close",
    "eof",
    "fileno",
    "flush",
    "getline",
    "getlines",
    "print",
    "printf",
    "say",
    "opened",
    "input_line_number",
    "isa",
];

/// The signals a `%SIG` entry may be set to by name.
pub(super) const SIGNAL_WORDS: [&str; 2] = ["IGNORE", "DEFAULT"];

/// The most links of a chain of `.` joins the reader works out: past it, the
/// path is one it does not know.
pub(super) const MAX_ITEMS: usize = 64 * 1024;

/// Whether `name` is a file test (`-e`, `-d`).
pub(super) fn is_file_test(name: &str) -> bool {
    name.len() == 2 && name.starts_with('-')
}
