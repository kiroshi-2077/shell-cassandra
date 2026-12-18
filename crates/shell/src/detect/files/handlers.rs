// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The handlers of the arms of the files table that take more than a few lines: the programs that delete, move, copy, link and write files.

use super::cmd_commands::{builtin, sdelete, valued, written, ROBOCOPY_LOGS};
use super::copy_tools::{fetched, leaves};
use super::copy_tools::{remote, rsync_operands};
use super::items::{
    content_params, dedup, from_pipe, is_splat, item_path, narrowed, one_name, MAX_ITEM_TEXT,
};
use super::items::{free, item_paths, named_lists, splatted};
use super::outputs::saved_to;
use super::outputs::{outfiles, unread_wget_command};
use super::sed::sed_files;
use crate::detect::{
    dd_outputs, downloads_to, formats_from_files, logged_to, or_here, sources_and_destination,
    Checker, CONTENTS, COPY_VALUED,
};
use crate::launch::{find_outputs, find_targets, find_unread_primary};
use crate::powershell::{Param, Params, EXPORT_CLIXML, EXPORT_CSV};
use crate::unit::{
    could_be, flagged, has_flag, has_switch, may_be_option, operands, operands_clustered, plain,
    switch_value, unread_option, Arg, Flagged, Unit,
};

impl Checker<'_> {
    /// `sdelete`: delete what it is given, or wipe a drive's free space.
    ///
    /// Sysinternals' secure delete overwrites what it deletes, and
    /// with `-z` or `-c` the free space of a drive.
    pub(super) fn secure_delete(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let (targets, free) = sdelete(args);
        if free {
            self.record_unbounded(crate::OpKind::Write, "overwrites a drive's free space");
        } else {
            self.delete(unit, &targets);
        }
    }

    /// `find` with `-delete`: delete what the search finds.
    ///
    /// An argument only known when it runs that may be the option
    /// that deletes (`-delete`, `--delete`, `/MIR`) or edits in place
    /// (`-i`) is taken as given, and the finding says it may: one
    /// that may split into words, one that starts with `-`, and in
    /// find's expression any that is not a test's value.
    pub(super) fn find_deletes(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let flagged = Flagged::written(args.iter().any(|arg| arg.known() == Some("-delete")))
            .or_unread(unread_option(args, shell) || find_unread_primary(args));
        self.flagged(flagged, |checker| {
            let found = find_targets(args);
            checker.delete(unit, &found.iter().collect::<Vec<_>>());
        });
        // `-fprint FILE` and its kin write the file as `>` would,
        // and `-fprintf FILE FORMAT` writes any text it is given.
        for file in find_outputs(args) {
            self.write(shell, unit.dir.as_deref(), file);
        }
    }

    /// cmd's `del` and `erase`: delete the files named.
    pub(super) fn cmd_delete(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let targets = builtin(key, args);
        let search = has_switch(args, "s");
        for target in &targets {
            self.with_ops_recursive(search, |checker| {
                checker.delete(unit, &[target.as_ref()]);
            });
        }
    }

    /// `Remove-Item`: delete the items its parameters or the pipeline name.
    pub(super) fn remove_item(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let params = Params::read(args);
        let mut targets: Vec<&Arg> = params
            .values(&["path", "literalpath"])
            .into_iter()
            .flat_map(|value| unit.list(value).unwrap_or_else(|| vec![value]))
            .collect();
        targets.extend(free(unit, &params));
        if targets.is_empty() && from_pipe(unit) {
            self.delete(unit, &[&Arg::Input]);
        } else {
            let targets = narrowed(unit, &params, dedup(targets));
            let recurse = params
                .named
                .iter()
                .any(|(name, _)| "recurse".starts_with(name.as_str()));
            let direct: Vec<&Arg> = targets.iter().map(AsRef::as_ref).collect();
            self.with_ops_recursive(recurse, |checker| {
                checker.delete(unit, &direct);
            });
        }
    }

    /// `mv`: move what is named away, and write where it lands.
    pub(super) fn move_files(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let (sources, destination) = sources_and_destination(args, &["-S", "--suffix"], shell);
        self.move_from(unit, &sources);
        if let Some(destination) = destination {
            self.copy_to(
                shell,
                unit.dir.as_deref(),
                &leaves(unit, &sources),
                &destination,
                false,
            );
        }
    }

    /// `cp` and `install`: write where each source lands.
    pub(super) fn copy_files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // `install -d DIR…` (`--directory`) creates the directories and copies
        // nothing. Its options are install's, and a short bundle may hold the
        // value-taking ones (`-dm 755`).
        if key == "install" && has_flag(args, Some('d'), Some("directory")) {
            for target in operands_clustered(
                args,
                "gmoSt",
                &[
                    "group",
                    "mode",
                    "owner",
                    "suffix",
                    "target-directory",
                    "strip-program",
                ],
                &[
                    "directory",
                    "group",
                    "mode",
                    "owner",
                    "suffix",
                    "target-directory",
                    "strip-program",
                    "backup",
                    "compare",
                    "context",
                    "debug",
                    "no-target-directory",
                    "preserve-context",
                    "preserve-timestamps",
                    "strip",
                    "unprivileged",
                    "verbose",
                    "help",
                    "version",
                ],
            ) {
                self.make_folder(shell, unit.dir.as_deref(), target);
            }
            return;
        }
        let recursive = key == "cp"
            && (has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, Some('a'), Some("archive")));
        if let (sources, Some(destination)) = sources_and_destination(args, &COPY_VALUED, shell) {
            let leaves = leaves(unit, &sources);
            self.copy_to(shell, unit.dir.as_deref(), &leaves, &destination, recursive);
        }
    }

    /// `ln`: reach each target through the link, and write the link.
    pub(super) fn link_files(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // A link reaches its target through a name inside the
        // workspace, so a later write or delete of the link lands on
        // whatever it points at.
        let (sources, destination) = sources_and_destination(args, &["-S", "--suffix"], shell);
        for source in &sources {
            self.links_to(shell, unit.dir.as_deref(), source);
        }
        if let Some(destination) = destination {
            self.copy_to(
                shell,
                unit.dir.as_deref(),
                &leaves(unit, &sources),
                &destination,
                false,
            );
        }
    }

    /// cmd's `copy`, `xcopy` and `move`: write where each source lands.
    pub(super) fn cmd_copy(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // `xcopy /exclude:list.txt` names a file of strings to skip,
        // which it reads: no operand.
        let kept = args
            .iter()
            .filter(|arg| key != "xcopy" || !valued(arg, &["exclude"]));
        let operands = builtin(key, kept);
        let mut operands: Vec<&Arg> = operands.iter().map(AsRef::as_ref).collect();
        if key == "move" && operands.len() >= 2 {
            self.move_from(unit, &operands[..operands.len() - 1]);
        }
        // `copy` and `xcopy` given only a source copy it into the
        // folder the line is in.
        let here = Arg::Known(".".to_string());
        if key != "move" && operands.len() == 1 {
            operands.push(&here);
        }
        if operands.len() >= 2 {
            if let Some(destination) = operands.last() {
                let recursive = key == "xcopy" && (has_switch(args, "s") || has_switch(args, "e"));
                let sources = &operands[..operands.len() - 1];
                let leaves = leaves(unit, sources);
                self.copy_to(shell, unit.dir.as_deref(), &leaves, destination, recursive);
            }
        }
    }

    /// `robocopy`: copy folders, and write the log and job files it names.
    pub(super) fn robocopy(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // A log or a job file it writes, and a job file it reads, are
        // switches with a value, not folders or files to copy.
        // A value known only when it runs (`/LOG:%X%`) is a write to
        // a place known only then.
        for arg in args {
            let Some(text) = written(arg) else {
                continue;
            };
            let text = text.as_ref();
            let known = arg.known().is_some();
            let file = |value: String| {
                if known {
                    Arg::Known(value)
                } else {
                    Arg::Unknown(value)
                }
            };
            if let Some(value) = switch_value(text, &ROBOCOPY_LOGS) {
                let log = file(value.to_string());
                self.write(shell, unit.dir.as_deref(), &log);
            }
            if let Some(value) = switch_value(text, &["save"]) {
                let job = file(format!("{value}.rcj"));
                self.write(shell, unit.dir.as_deref(), &job);
            }
        }
        // A job file holds folders and switches of its own, which the
        // guard never sees.
        self.flags.unknown |= args.iter().any(|arg| valued(arg, &["job"]));
        let operands: Vec<&Arg> = plain(args)
            .into_iter()
            .filter(|arg| !valued(arg, &ROBOCOPY_LOGS) && !valued(arg, &["save", "job"]))
            .collect();
        if let Some(destination) = operands.get(1) {
            let flagged = Flagged::written(has_switch(args, "mir") || has_switch(args, "purge"))
                .or_unread(unread_option(args, shell));
            self.flagged(flagged, |checker| {
                checker.delete(unit, &[destination]);
            });
            // `/MOV` and `/MOVE` delete each file of the first folder
            // once it is copied.
            if has_switch(args, "mov") || has_switch(args, "move") {
                self.move_from(unit, &operands[..1]);
            }
            // What it names after the two folders is what it copies;
            // with none, every file of the first.
            let named: Vec<String> = leaves(unit, &operands[2..])
                .into_iter()
                .filter(|leaf| *leaf != CONTENTS)
                .collect();
            let leaves = if named.is_empty() {
                vec!["*".to_string()]
            } else {
                named
            };
            let recursive =
                has_switch(args, "e") || has_switch(args, "s") || has_switch(args, "mir");
            self.copy_to(shell, unit.dir.as_deref(), &leaves, destination, recursive);
        }
    }

    /// `rsync`: write and delete what it copies, here or on another machine.
    pub(super) fn rsync(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // A dry run only prints what it would do: nothing is written or
        // deleted. Its source reads are recorded by the read pass, so the
        // unit stays handled.
        if has_flag(args, Some('n'), Some("dry-run")) {
            return;
        }
        let operands = rsync_operands(args);
        // `--remove-source-files` deletes each file it has sent, on
        // this machine or on the one a source is on.
        if operands.len() >= 2
            && args.iter().any(|arg| {
                matches!(
                    arg.known(),
                    Some("--remove-source-files" | "--remove-sent-files")
                )
            })
        {
            let sources = &operands[..operands.len() - 1];
            let here: Vec<_> = sources
                .iter()
                .copied()
                .filter(|source| !remote(source))
                .collect();
            self.delete(unit, &here);
        }
        if operands.len() >= 2 {
            if let Some(destination) = operands.last().filter(|destination| !remote(destination)) {
                let flagged = Flagged::written(args.iter().any(|arg| {
                    arg.known()
                        .is_some_and(|text| text.starts_with("--delete") || text == "--del")
                }))
                .or_unread(may_be_option(args, shell, |start| {
                    could_be(start, None, Some("delete"))
                        || start.starts_with("--delete")
                        || start == "--del"
                }));
                self.flagged(flagged, |checker| {
                    checker.delete(unit, &[destination]);
                });
                let recursive = has_flag(args, Some('r'), Some("recursive"))
                    || has_flag(args, Some('a'), Some("archive"));
                let sources = &operands[..operands.len() - 1];
                // In rsync a trailing `/` on a source copies what it holds,
                // not the folder itself (`rsync -a src/ dst/` writes dst/…,
                // not dst/src). `cp`/`mv` do not share that rule.
                let leaves: Vec<String> = sources
                    .iter()
                    .flat_map(|source| match source.known() {
                        Some(text) if text.ends_with('/') => vec![CONTENTS.to_string()],
                        _ => leaves(unit, std::slice::from_ref(source)),
                    })
                    .collect();
                self.copy_to(shell, unit.dir.as_deref(), &leaves, destination, recursive);
            }
        }
    }

    /// `Rename-Item`: write the new name in each source's folder.
    ///
    /// Renaming: the new name is a name in the source's folder, and
    /// that is where the file lands.
    pub(super) fn rename_item(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // `-NewName` (and what abbreviates it) is read as `-Name`,
        // which takes a value: the shared list of value parameters
        // is not changed for one cmdlet's own.
        let renamed_args: Vec<Arg> = args
            .iter()
            .map(|arg| {
                let named = arg.known().and_then(|text| text.strip_prefix('-'));
                let (name, colon) = match named {
                    Some(name) => match name.strip_suffix(':') {
                        Some(name) => (name, ":"),
                        None => (name, ""),
                    },
                    None => return arg.clone(),
                };
                if name.len() >= 2 && "newname".starts_with(&name.to_ascii_lowercase()) {
                    Arg::Known(format!("-Name{colon}"))
                } else {
                    arg.clone()
                }
            })
            .collect();
        let params = Params::read(&renamed_args);
        // Every path and positional is the item or the new name; a
        // new name made at run time (`$name`, `($a + 'x')`) after
        // the first positional is not a place of the item, unless the
        // guard cannot tell which is which: a bare `-n` (read as a
        // switch, it leaves its value among the positionals), a
        // `--`, or a splat (`@p` may bind `-Path` or `-NewName`).
        let doubtful = params
            .named
            .iter()
            .any(|(name, value)| value.is_none() && "newname".starts_with(name.as_str()))
            || params.ended
            || splatted(args);
        // What is renamed away is judged as the items the cmdlet
        // works on: a path, else what the stage before lists.
        let mut paths = params.values(&["path", "literalpath"]);
        paths.extend(
            params
                .positional
                .iter()
                .copied()
                .enumerate()
                // The second positional is `-NewName`, not another item: it
                // is the Write `renamed_to` records, never a MoveSource.
                .filter(|(at, _arg)| *at == 0 || doubtful)
                .map(|(_, arg)| arg),
        );
        let items = self.listed_paths(unit, paths);
        self.move_from(unit, &items.iter().collect::<Vec<_>>());
        let mut sources = params.values(&["path", "literalpath"]);
        let mut positional = params.positional.iter().copied();
        if sources.is_empty() {
            sources.extend(positional.next());
        }
        if sources.is_empty() && from_pipe(unit) {
            sources.push(&Arg::Input);
        }
        let name = params
            .values(&["name"])
            .first()
            .copied()
            .or_else(|| positional.next());
        self.renamed_to(unit, &sources, name);
        // The new name is a name, not a path; one that holds a
        // separator is also a place the item is moved to.
        if let Some(name) = name.filter(|name| {
            name.known()
                .is_some_and(|name| name.contains(['\\', '/', ':']))
        }) {
            self.write(shell, unit.dir.as_deref(), name);
        }
    }

    /// `Clear-Item` and `Set-Item`: write the items they name.
    ///
    /// A registry key or an item of another provider: judged by where
    /// its path lands, as `Remove-Item` is.
    pub(super) fn item_content(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let params = Params::read(args);
        // `Set-Item Env:JAVA_HOME 'C:\Program Files\Java'`: on the
        // session's own drives the place after the item is its value,
        // as `-Value` is, and no path.
        let items = item_paths(unit, &params, &["path", "literalpath"]);
        let session = key == "set-item"
            && !items.is_empty()
            && items
                .iter()
                .all(|item| self.resolver.is_session(unit.dir.as_deref(), item, shell));
        let targets = if session {
            self.listed_paths(unit, items)
        } else {
            self.list_items(unit, &params)
        };
        for target in targets {
            self.write(shell, unit.dir.as_deref(), &target);
        }
    }

    /// `mkdir`, `touch` and `mkfifo`: create the files and folders named.
    ///
    /// Creating a file or folder beyond the workspace: `touch
    /// ~/.hushlogin` changes what login does.
    pub(super) fn make_files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // Each program's own options. `touch -m` changes only the mtime (it
        // is `mkdir -m MODE` that takes a value), and a bundle ends in the
        // letter that takes its value (`mkdir -pm 700 d`, `touch -md DATE f`).
        let targets: Vec<&Arg> = match key {
            "mkdir" => operands_clustered(
                args,
                "m",
                &["mode"],
                &["mode", "parents", "verbose", "context", "help", "version"],
            ),
            "mkfifo" => operands_clustered(
                args,
                "m",
                &["mode"],
                &["mode", "context", "help", "version"],
            ),
            "touch" => operands_clustered(
                args,
                "drt",
                &["date", "reference", "time"],
                &[
                    "date",
                    "reference",
                    "time",
                    "no-create",
                    "no-dereference",
                    "help",
                    "version",
                ],
            ),
            _ => operands(
                args,
                &["-m", "--mode", "-r", "--reference", "-d", "--date", "-t"],
            ),
        };
        for target in targets {
            if key == "mkdir" {
                self.make_folder(shell, unit.dir.as_deref(), target);
            } else {
                self.write(shell, unit.dir.as_deref(), target);
            }
        }
    }

    /// `sed`: edit the files `-i` names, and run what its script runs.
    pub(super) fn sed_edits(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let flagged = flagged(args, shell, Some('i'), Some("in-place"));
        self.flagged(flagged, |checker| {
            for file in sed_files(args) {
                checker.write(shell, unit.dir.as_deref(), file);
            }
        });
        // The commands of the script that run a program or write a
        // file; one it cannot split or read is not read.
        let script_args = self.sed_script_args(shell, args);
        let acts = crate::sed::read(&script_args);
        self.flags.unknown |=
            acts.runs.is_some() || acts.script_file.is_some() || acts.unread.is_some();
        for file in &acts.writes {
            self.write(shell, unit.dir.as_deref(), file);
        }
    }

    /// The cmdlets that write content into items or make them, such as `Set-Content` and `New-Item`.
    pub(super) fn write_content(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let params = Params::cmdlet(args, content_params(key));
        let mut targets: Vec<Arg> = if key == "new-item" {
            // Only `-Path` is positional, so with no `-Path` named
            // every positional is judged (an extra one only makes
            // the command fail).
            let mut folders = named_lists(unit, &params, &["path"]);
            if folders.is_empty() {
                folders = free(unit, &params);
            }
            folders.extend(unit.args.iter().filter(|arg| is_splat(arg)));
            let folders = dedup(folders);
            if folders.is_empty() && from_pipe(unit) {
                self.listed_paths(unit, Vec::new())
            } else {
                folders.into_iter().cloned().collect()
            }
        } else {
            let files = item_paths(unit, &params, &["path", "literalpath", "filepath"]);
            // `Out-File` and `Tee-Object` take no path from the
            // pipeline: what they are handed is what they write.
            if matches!(key, "out-file" | "tee-object") {
                files.into_iter().cloned().collect()
            } else {
                self.listed_paths(unit, files)
            }
        };
        if key == "new-item" {
            // With `-Name` the path is optional: no path, or a `$null`
            // one, makes the item in the folder the line is in.
            targets = targets.iter().map(or_here).collect();
            if targets.is_empty() {
                targets.push(Arg::Known(".".to_string()));
            }
            // The item is `Path\Name`, with any `..` in the name
            // applied, so a device path is never the item itself.
            // `-Name` is one name: a list given to it is joined
            // into one, with a space between the items.
            // Every path with a long name is more text than the line
            // holds: past that, the item is a path only known when
            // it runs.
            if let Some(name) = params.values(&["name"]).first() {
                let name = one_name(unit, name);
                targets = if targets.len().saturating_mul(name.text().len()) > MAX_ITEM_TEXT {
                    vec![Arg::Unknown(name.text().to_string())]
                } else {
                    targets.iter().map(|path| item_path(path, &name)).collect()
                };
            }
        }
        let kind = params.values(&["itemtype"]);
        let kind = kind.first().and_then(|kind| kind.known());
        // `New-Item -ItemType Directory` makes a folder, not a file.
        let folder = key == "new-item"
            && kind.is_some_and(|kind| kind.to_ascii_lowercase().starts_with('d'));
        for target in &targets {
            if folder {
                self.make_folder(shell, unit.dir.as_deref(), target);
            } else {
                self.write(shell, unit.dir.as_deref(), target);
            }
        }
        // A link reaches what it names, as `ln` does. A type only
        // known when it runs may be a link's. With no `-Value`, the
        // target is what the stage before hands on.
        let link = params.values(&["itemtype"]).first().is_some_and(|kind| {
            kind.known().is_none_or(|kind| {
                let kind = kind.to_ascii_lowercase();
                ["s", "h", "j"].iter().any(|first| kind.starts_with(first))
            })
        });
        if key == "new-item" && link {
            let values = params.values(&["value"]);
            let handed = if values.is_empty() && from_pipe(unit) {
                self.listed_paths(unit, Vec::new())
            } else {
                values.into_iter().cloned().collect()
            };
            for value in &handed {
                self.links_to(shell, unit.dir.as_deref(), value);
            }
        }
    }

    /// The cmdlets that write the properties of an item, such as `Set-ItemProperty`.
    pub(super) fn set_item_property(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let params = Params::read_property(args);
        let mut targets = params.values(&["path", "literalpath"]);
        // The first positional and every known one are judged; every
        // positional when the guard cannot tell which is the path: a
        // bare named parameter that may take a value (`-n`, read as
        // a switch, leaves its value among the positionals), a `--`
        // or a splat (`@p` may bind `-Path`).
        let doubtful = params.unclear() || params.ended || splatted(args);
        targets.extend(
            params
                .positional
                .iter()
                .copied()
                .enumerate()
                .filter(|(at, arg)| *at == 0 || doubtful || arg.known().is_some())
                .map(|(_, arg)| arg),
        );
        // With no path, the items the stage before hands on.
        for target in self.listed_paths(unit, targets) {
            self.write(shell, unit.dir.as_deref(), &target);
        }
    }

    /// `dd`: write the files its operands name.
    pub(super) fn dd_writes(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in dd_outputs(args, shell) {
            self.write(shell, unit.dir.as_deref(), &file);
        }
    }

    /// `curl` and `wget`: write the files they save, log and read options from.
    ///
    /// In PowerShell the key is `curl` only for the program itself
    /// (`curl.exe`): a bare `curl` is `Invoke-WebRequest`.
    pub(super) fn download_files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in downloads_to(key, args) {
            self.write(shell, unit.dir.as_deref(), &file);
        }
        // And the files they log to and keep state in: curl's
        // `-D` and `-c`, wget's `-o` and `-a`.
        for file in logged_to(key, args, shell) {
            self.write(shell, unit.dir.as_deref(), &file);
        }
        // curl's `-K` and wget's `--config` hold options the line
        // does not show: a file to upload, one to write, a URL. So
        // does a file a variable names in front of it (`WGETRC`,
        // `CURL_HOME`'s `.curlrc`), and a wgetrc command `-e` runs
        // that the guard does not read. A `-w @FILE` format is read
        // from a file, as options are.
        self.flags.unknown |= !crate::detect::secrets::option_files(key, args).is_empty()
            || !formats_from_files(key, args).is_empty()
            || (key == "wget"
                && (crate::detect::transfers::plugin_option(args).is_some()
                    || unread_wget_command(args).is_some()));
    }

    /// `split` and `csplit`: write the pieces of a file.
    ///
    /// The pieces `split` and `csplit` cut a file into are written
    /// by the prefix and a suffix.
    pub(super) fn split_files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for name in crate::launch::pieces_names(key, args) {
            self.write(shell, unit.dir.as_deref(), &name);
        }
    }

    /// `scp`, `sftp`, `rclone` and the cloud copiers: write where a copy lands here.
    ///
    /// A copy from another machine writes where it lands on this one,
    /// as `cp` and `rsync` do.
    pub(super) fn remote_copies(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in outfiles(key, args) {
            self.write(shell, unit.dir.as_deref(), &file);
        }
        if let Some(copy) = fetched(key, args) {
            let sources: Vec<&Arg> = copy.sources.iter().collect();
            let leaves = leaves(unit, &sources);
            self.copy_to_each(
                shell,
                unit.dir.as_deref(),
                &leaves,
                &copy.destinations,
                copy.recursive,
            );
        }
    }

    /// `aria2c`, `http`, `xh` and the BITS tools: write the files they save.
    pub(super) fn other_downloads(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in saved_to(key, args) {
            self.write(shell, unit.dir.as_deref(), &file);
        }
        // aria2c's `--conf-path` and `-i` hold options the line does
        // not show (the lines of the second may carry options of
        // their own), and so does the configuration file it reads
        // from the folder a variable names in front of it.
        if key == "aria2c" {
            self.flags.unknown |= !crate::detect::transfers::aria2c_option_files(args).is_empty();
        }
    }

    /// `Export-Csv` and `Export-Clixml`: write the file they name.
    pub(super) fn export_files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let own: &[Param] = if key == "export-csv" {
            &EXPORT_CSV
        } else {
            &EXPORT_CLIXML
        };
        let params = Params::cmdlet(args, own);
        for file in item_paths(unit, &params, &["path", "literalpath"]) {
            self.write(shell, unit.dir.as_deref(), file);
        }
    }

    /// Programs that write a file their line names, as `sort -o` does.
    ///
    /// The file or folder a few programs write that their line names:
    /// `sort -o` (Windows' `sort /o`: in PowerShell a bare `sort` is
    /// `Sort-Object`, only `sort.exe` is the program), a copy out of a
    /// bucket or a pod.
    pub(super) fn named_outputs(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in crate::detect::saves::saved_files(key, args, shell) {
            self.write(shell, unit.dir.as_deref(), &file);
        }
    }
}
