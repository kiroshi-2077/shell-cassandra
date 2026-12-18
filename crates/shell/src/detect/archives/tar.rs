// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What `tar` is asked to do: its mode, the folders it unpacks into, the files it packs and the
//! commands it runs.

use super::long_option;
use super::zip::readable;
use crate::path::within;
use crate::unit::{could_be, may_be_option, may_split, option_start, Arg, Flagged};
use crate::Shell;

/// What a `tar` line does, as far as its arguments show.
pub(super) struct Tar {
    /// Whether it extracts to the disk: `-x`, `--extract`, `--get` and no
    /// other mode and no `-O`; or a mode only known when it runs that no mode
    /// letter rules out.
    pub(super) unpacks: bool,
    /// Whether `--remove-files` is given to a mode that makes or adds to an
    /// archive (`-c`, `-r`, `-u`), or to one only known when it runs that
    /// no mode letter rules out: `Unread` when only an argument only known
    /// when it runs may be `--remove-files` (`$OPTS`, `"--$X"`).
    pub(super) removes: Flagged,
    /// Whether `-P` (`--absolute-names`) keeps the paths stored in the
    /// archive as they are, absolute and with their `..`.
    pub(super) absolute: bool,
    /// The folders `-C`, `--directory` and `--one-top-level` name, in order.
    pub(super) folders: Vec<Arg>,
    /// The files and folders it is asked to pack, each as seen from where
    /// the line runs (a member after `-C dir` is under `dir`). The value of
    /// an option that may split into words when it runs (`-f $A`) is one
    /// too: a word after the first is a member.
    pub(super) members: Vec<Arg>,
    /// The commands it runs through a shell (see [`commands`]).
    pub(super) commands: Vec<Arg>,
    /// The archives it writes: the files `-f` (`--file`) names, when the
    /// mode makes, adds to or rewrites an archive (`-c`, `-r`, `-u`, `-A`,
    /// `--delete`), or is only known when it runs and no mode letter rules
    /// that out.
    pub(super) written: Vec<Arg>,
    /// The archives it reads: the files `-f` (`--file`) names when the mode
    /// reads an existing archive (`-x`, `-t`, `-r`, `-u`, `-A`, `--delete`,
    /// or unknown mode; empty on pure `-c`).
    pub(super) read_archives: Vec<Arg>,
    /// Whether it writes them only with a mode only known when it runs.
    pub(super) may_write: bool,
}

impl Tar {
    /// The folders `tar` unpacks into: `-C dir` (`-Cdir`, `--directory dir`,
    /// `--directory=dir`, wherever it stands), or the working directory.
    pub(super) fn unpacks_into(mut self) -> Option<Vec<Arg>> {
        if !self.unpacks {
            return None;
        }
        if self.folders.is_empty() {
            self.folders.push(Arg::Known(".".to_string()));
        }
        Some(self.folders)
    }

    /// The members `--remove-files` deletes after packing them, and
    /// whether only an argument that may be it does.
    pub(super) fn removed(self) -> (Vec<Arg>, bool) {
        match self.removes {
            Flagged::Absent => (Vec::new(), false),
            Flagged::Unread => (self.members, true),
            Flagged::Written => (self.members, false),
        }
    }
}

/// The long options of `tar` that take a value, which stands in the next
/// argument when it is not attached with `=`. The ones that name members
/// are read apart, and the one-letter forms are in [`tar`].
const TAR_LONG_VALUES: &[&str] = &[
    "after-date",
    "blocking-factor",
    "checkpoint-action",
    "exclude",
    "exclude-from",
    "exclude-ignore",
    "exclude-ignore-recursive",
    "exclude-tag",
    "exclude-tag-all",
    "exclude-tag-under",
    "format",
    "group",
    "group-map",
    "hole-detection",
    "index-file",
    "info-script",
    "label",
    "level",
    "listed-incremental",
    "mode",
    "mtime",
    "new-volume-script",
    "newer",
    "newer-mtime",
    "owner",
    "owner-map",
    "pax-option",
    "quote-chars",
    "quoting-style",
    "record-size",
    "rmt-command",
    "rsh-command",
    "sort",
    "sparse-version",
    "starting-file",
    "strip-components",
    "suffix",
    "tape-length",
    "to-command",
    "transform",
    "use-compress-program",
    "volno-file",
    "warning",
    "xattrs-exclude",
    "xattrs-include",
    "xform",
    "include",
    "options",
    "newer-than",
    "newer-mtime-than",
    "gid",
    "gname",
    "uid",
    "uname",
    "passphrase",
];

/// Long options of `tar` that take none, and that a name could stand for as
/// well as for one that takes a value (`--sparse`, `--checkpoint[=N]`,
/// `--xattrs`; `--inc` is `--incremental` in GNU tar and `--include` in
/// bsdtar; `--mod` is `--mode` in GNU tar, which takes a value, and the only
/// prefix of `--modification-time` in bsdtar, which takes none). A name that
/// may be one of them is read as the flag, which takes no argument: the next
/// one is then a member, the riskier reading.
const TAR_LONG_FLAGS: [&str; 5] = [
    "sparse",
    "checkpoint",
    "xattrs",
    "incremental",
    "modification-time",
];

/// The longest folder, in bytes, that a chain of `-C` is followed to. Each
/// `-C` is joined to the one before it, so a longer chain is a path only
/// known when it runs; that bounds the cost of reading a long line of them.
const TAR_FOLDER_LIMIT: usize = 512;

/// Where `-C folder` moves the members that follow, from where `under` had
/// moved them.
fn moved(under: Option<&Arg>, folder: &Arg, shell: Shell) -> Arg {
    match within(under, folder, shell) {
        Arg::Known(text) if text.len() > TAR_FOLDER_LIMIT => Arg::Unknown(text),
        folder => folder,
    }
}

/// The value of an option, taken as a member when it may split into words
/// when it runs (see [`may_split`]): `-f $A`, with `A='x.tar /etc'`, packs
/// `/etc`. Whether it was.
fn split_member(value: &Arg, under: Option<&Arg>, shell: Shell, members: &mut Vec<Arg>) -> bool {
    let splits = may_split(value, shell);
    if splits {
        members.push(within(under, value, shell));
    }
    splits
}

/// What `tar` is asked to do. A mode that only the line's run shows (`tar
/// "$mode" -f x.tar`) counts as extracting, and as packing. `key` is the
/// program's name: `-I` is a command to GNU tar and a list of members to
/// bsdtar, and `tar` may be either.
pub(super) fn tar(args: &[Arg], shell: Shell, key: &str) -> Tar {
    let mut read = TarRead {
        shell,
        key,
        extract: false,
        other_mode: false,
        pack: false,
        to_stdout: false,
        removes_files: false,
        absolute: false,
        unknown: false,
        folders: Vec::new(),
        under: None,
        members: Vec::new(),
        commands: Vec::new(),
        rewrites: false,
        archives: Vec::new(),
    };
    let mut iter = args.iter().enumerate();
    while let Some((at, arg)) = iter.next() {
        let Some(text) = arg.known() else {
            // `--file="$OUT"`: an option whose value is only known when it
            // runs is that option, not a member, and not the mode.
            // Its value may still split into words (`--file=$A`), a member
            // among them.
            if let Some((name, value)) = unknown_long(arg) {
                read.split(&value);
                read.long(name, Some(value), &mut iter);
                continue;
            }
            read.unknown |= arg.is_unknown();
            // One that starts as an option (`"--$X"`) is no member, unless
            // it may split into words (`-cf$A`).
            if option_start(arg, shell).is_none() || may_split(arg, shell) {
                read.members.push(within(read.under.as_ref(), arg, shell));
            }
            continue;
        };
        if text == "--" {
            let under = read.under.clone();
            read.members.extend(
                iter.by_ref()
                    .map(|(_, arg)| within(under.as_ref(), arg, shell)),
            );
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((name, value)) => (name, Some(Arg::Known(value.to_string()))),
                None => (long, None),
            };
            read.long(name, attached, &mut iter);
            continue;
        }
        // The first argument may be a bundle without a dash: `tar xzf x.tgz`,
        // whose valued letters take the arguments after it, in order.
        let old_style = at == 0 && !text.starts_with('-');
        if !old_style && !text.starts_with('-') {
            read.members.push(within(read.under.as_ref(), arg, shell));
            continue;
        }
        let letters = text.strip_prefix('-').unwrap_or(text);
        if !old_style && letters.is_empty() {
            continue;
        }
        read.short(letters, old_style, &mut iter);
    }
    // With no mode read, an argument that is only known when it runs may be
    // `-x`, or `-c`.
    let mode_unknown = read.unknown && !read.other_mode && !read.extract;
    let removes = if read.pack || mode_unknown {
        Flagged::written(read.removes_files).or_unread(may_be_option(args, shell, |start| {
            could_be(start, None, Some("remove-files"))
        }))
    } else {
        Flagged::Absent
    };
    let may_write = mode_unknown && !read.pack && !read.rewrites;
    let reads_archive = !read.pack || read.rewrites || mode_unknown;
    let writes_archive = read.pack || read.rewrites || mode_unknown;
    let (written, read_archives) = match (writes_archive, reads_archive) {
        (true, true) => (read.archives.clone(), read.archives),
        (true, false) => (read.archives, Vec::new()),
        (false, true) => (Vec::new(), read.archives),
        (false, false) => (Vec::new(), Vec::new()),
    };
    Tar {
        unpacks: (read.extract || mode_unknown) && !read.other_mode && !read.to_stdout,
        removes,
        absolute: read.absolute,
        folders: read.folders,
        members: if read.pack || mode_unknown {
            read.members
        } else {
            Vec::new()
        },
        commands: read.commands,
        written,
        read_archives,
        may_write,
    }
}

/// The state of [`tar`] while it reads the arguments.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one thing an argument of tar may say, read in any order"
)]
pub(super) struct TarRead<'a> {
    pub(super) shell: Shell,
    pub(super) key: &'a str,
    pub(super) extract: bool,
    pub(super) other_mode: bool,
    pack: bool,
    to_stdout: bool,
    removes_files: bool,
    pub(super) absolute: bool,
    /// An argument only known when it runs, which may hold the mode.
    pub(super) unknown: bool,
    pub(super) folders: Vec<Arg>,
    /// Where `-C` moved the members that follow: relative to the line's own
    /// folder, and to the `-C` before it.
    under: Option<Arg>,
    pub(super) members: Vec<Arg>,
    pub(super) commands: Vec<Arg>,
    /// Whether the mode rewrites an archive it is given: `-A`
    /// (`--catenate`, `--concatenate`), `--delete`.
    rewrites: bool,
    /// The files `-f` (`--file`) names, in order.
    pub(super) archives: Vec<Arg>,
}

/// The modes of `tar` that pack or unpack, each with the fewest letters of
/// a prefix no other long option of GNU tar or bsdtar starts with (`--ex`
/// may be `--exclude`), and whether it extracts.
const TAR_MODES: [(&str, usize, bool); 5] = [
    ("create", 2, false),
    ("append", 2, false),
    ("update", 2, false),
    ("extract", 3, true),
    ("get", 2, true),
];

/// The long options of `tar` whose value is a command it runs through a
/// shell: a filter for each member, a compressor, a script at the end of a
/// volume, and the remote shell for an archive on another machine.
const TAR_COMMANDS: [&str; 5] = [
    "to-command",
    "use-compress-program",
    "info-script",
    "new-volume-script",
    "rsh-command",
];

impl TarRead<'_> {
    /// The value of an option, taken as a member when it may split into
    /// words when it runs (see [`split_member`]), which may then hold the
    /// mode.
    pub(super) fn split(&mut self, value: &Arg) {
        self.unknown |= split_member(value, self.under.as_ref(), self.shell, &mut self.members);
    }

    /// The long option `name`, with the value attached with `=` if any;
    /// one that takes a value and has none attached takes the next argument.
    pub(super) fn long<'b>(
        &mut self,
        name: &str,
        attached: Option<Arg>,
        iter: &mut impl Iterator<Item = (usize, &'b Arg)>,
    ) {
        // Each option may be written as a prefix of it, of at least three
        // letters (`--ext`, `--dir`), as the programs take the unique one.
        let is = |full: &str| long_option(name, full, 3);
        // A name that may be a flag (`--checkpoint`) takes no value of its
        // own: the next argument is then a member, the riskier reading.
        let flag = TAR_LONG_FLAGS.iter().any(|flag| is(flag));
        let mut value = |attached: Option<Arg>| match attached {
            Some(value) => Some(value),
            None => iter.next().map(|(_, value)| value.clone()),
        };
        if let Some((_, _, extracts)) = TAR_MODES
            .iter()
            .find(|(full, least, _)| long_option(name, full, *least))
        {
            if *extracts {
                self.extract = true;
            } else {
                self.other_mode = true;
                self.pack = true;
            }
        } else if ["list", "diff", "compare"].iter().any(|mode| is(mode)) {
            self.other_mode = true;
        } else if is("delete") || is("catenate") || is("concatenate") {
            self.other_mode = true;
            self.rewrites = true;
        } else if is("file") {
            if let Some(archive) = value(attached) {
                self.split(&archive);
                self.archives.push(archive);
            }
        } else if long_option(name, "to-stdout", 4) {
            self.to_stdout = true;
        } else if is("remove-files") {
            self.removes_files = true;
        } else if is("absolute-names") || is("absolute-paths") {
            self.absolute = true;
        } else if long_option(name, "one-top-level", 7) {
            self.folders.extend(attached);
        } else if is("directory") || name == "cd" {
            // `--cd` is bsdtar's other name for `-C`.
            if let Some(folder) = value(attached) {
                self.split(&folder);
                self.under = Some(moved(self.under.as_ref(), &folder, self.shell));
                self.folders.push(folder);
            }
        } else if is("add-file") {
            // A member, named as the value of the option.
            if let Some(member) = value(attached) {
                self.members
                    .push(within(self.under.as_ref(), &member, self.shell));
            }
        } else if long_option(name, "files-from", 5) {
            // The members are in a file the line does not show.
            if let Some(list) = value(attached) {
                self.split(&list);
            }
            self.members.push(from_list());
        } else if (attached.is_some() || !flag) && TAR_COMMANDS.iter().any(|full| is(full)) {
            if let Some(command) = value(attached) {
                self.split(&command);
                self.commands.push(command);
            }
        } else if (attached.is_some() || !flag) && is("checkpoint-action") {
            if let Some(action) = value(attached) {
                self.split(&action);
                self.commands.extend(checkpoint_command(&action));
            }
        } else if attached.is_none() && !flag && TAR_LONG_VALUES.iter().any(|full| is(full)) {
            if let Some((_, value)) = iter.next() {
                self.split(value);
            }
        }
    }

    /// A bundle of one-letter options; `old_style` when it is the first
    /// argument, written without a dash, whose valued letters take the
    /// arguments after it in order.
    pub(super) fn short<'b>(
        &mut self,
        letters: &str,
        old_style: bool,
        iter: &mut (impl Iterator<Item = (usize, &'b Arg)> + Clone),
    ) {
        // Short options that take a value, whose bundle ends with it.
        const VALUES: &str = "CfbILKNTXFgHV";
        for (position, letter) in letters.char_indices() {
            let rest = &letters[position + letter.len_utf8()..];
            if matches!(letter, 'H' | 'L') {
                // A format or a tape length to GNU tar, a flag to bsdtar.
                // GNU tar refuses a value that is an option or holds a `C`,
                // which no format or length does, so then the next word, or
                // the rest of the bundle, is read as bsdtar reads it.
                let attached = !old_style && !rest.is_empty();
                if attached && !rest.contains('C') {
                    break;
                }
                let option = iter
                    .clone()
                    .next()
                    .and_then(|(_, next)| next.known())
                    .is_some_and(|next| next.starts_with('-'));
                if !attached && !option {
                    iter.next();
                }
                continue;
            }
            if VALUES.contains(letter) {
                let value = if !old_style && !rest.is_empty() {
                    Some(Arg::Known(rest.to_string()))
                } else {
                    iter.next().map(|(_, value)| value.clone())
                };
                if let Some(value) = &value {
                    self.split(value);
                }
                match (letter, value) {
                    ('C', Some(folder)) => {
                        self.under = Some(moved(self.under.as_ref(), &folder, self.shell));
                        self.folders.push(folder);
                    }
                    // The members are in a file the line does not show.
                    ('T', _) => self.members.push(from_list()),
                    // A compressor to GNU tar, the file of members to
                    // bsdtar; `tar` may be either, unless the value names a
                    // compressor (`-I zstd`, `-I 'xz -9'`).
                    ('I', value) => {
                        let compressor = value.as_ref().is_some_and(names_compressor);
                        if self.key != "gtar" && !compressor {
                            self.members.push(from_list());
                        }
                        if self.key != "bsdtar" {
                            self.commands.extend(value);
                        }
                    }
                    // The script GNU tar runs at the end of each volume.
                    ('F', value) => self.commands.extend(value),
                    ('f', Some(archive)) => self.archives.push(archive),
                    _ => {}
                }
                if !old_style {
                    break;
                }
                continue;
            }
            match letter {
                'x' => self.extract = true,
                'c' | 'r' | 'u' => {
                    self.other_mode = true;
                    self.pack = true;
                }
                't' | 'd' => self.other_mode = true,
                'A' => {
                    self.other_mode = true;
                    self.rewrites = true;
                }
                'O' => self.to_stdout = true,
                'P' => self.absolute = true,
                _ => {}
            }
        }
    }
}

/// Whether `value`, given to `tar -I`, is a command that runs a compressor
/// (`zstd`, `xz -9`, `/usr/bin/pigz`): GNU tar's reading, and not a file of
/// members bsdtar would read.
fn names_compressor(value: &Arg) -> bool {
    const COMPRESSORS: [&str; 18] = [
        "brotli", "bzip2", "bzip3", "compress", "gzip", "lbzip2", "lrzip", "lz4", "lzip", "lzma",
        "lzop", "pbzip2", "pigz", "pixz", "plzip", "xz", "zstd", "pzstd",
    ];
    let Some(text) = value.known() else {
        return false;
    };
    let program = text.split_whitespace().next().unwrap_or_default();
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    COMPRESSORS.contains(&name)
}

/// Members read from a list the line does not show.
pub(super) fn from_list() -> Arg {
    Arg::Unknown("<files from a list>".to_string())
}

/// An argument only known when it runs that starts as a long option with
/// a value (`--file="$OUT"`), with its name and its value.
pub(super) fn unknown_long(arg: &Arg) -> Option<(&str, Arg)> {
    let (name, _) = readable(arg).strip_prefix("--")?.split_once('=')?;
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    // The value as written, for the reason.
    let value = arg
        .text()
        .split_once('=')
        .map_or(arg.text(), |(_, value)| value);
    plain.then(|| (name, Arg::Unknown(value.to_string())))
}

/// The command `--checkpoint-action` runs: the one after `exec=`. A value
/// only known when it runs may be one, unless it starts with the name of
/// an action that runs nothing.
fn checkpoint_command(value: &Arg) -> Option<Arg> {
    const HARMLESS: [&str; 8] = [
        "bell", "dot", ".", "echo", "sleep", "totals", "ttyout", "wait",
    ];
    if let Some(text) = value.known() {
        return text
            .strip_prefix("exec=")
            .map(|command| Arg::Known(command.to_string()));
    }
    let start = readable(value).trim_start_matches(['"', '\'']);
    let harmless = HARMLESS.iter().any(|action| {
        start
            .strip_prefix(action)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
    });
    (!harmless).then(|| Arg::Unknown(value.text().to_string()))
}
