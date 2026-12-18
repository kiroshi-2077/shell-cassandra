// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What a call to a JavaScript name does, and the modules and globals that tell which.

use crate::analysis::FileOp;

/// What a call to a qualified name does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A call that acts on a path or two, and does nothing else with them.
    File(FileOp),
    /// The first argument is written, made or truncated.
    Write,
    /// The second argument is written.
    Copy,
    Chmod,
    /// `process.kill(pid, signal)` and `Deno.kill(pid, signal)`.
    Kill,
    /// `fs.openSync(path, flags)`.
    Open,
    /// `fs.readFileSync(path, options)`, `fs.createReadStream(path, options)`
    /// and the class `fs.ReadStream` it makes: reads, unless a `flag` opens the file for writing (`w`
    /// truncates it).
    ReadFile,
    /// `Deno.open(path, options)`.
    DenoOpen,
    /// `Bun.write(path, data)`: the path may be `Bun.file(path)`.
    BunWrite,
    /// `Bun.file(path)`: a handle on a file, which `.text()`, `.stream()` and
    /// the rest read, and is a copy's source when handed to `Bun.write`.
    BunFile,
    /// Runs a command line.
    Script,
    /// `spawn(command, args, options)` and its kin.
    Spawn,
    /// `child_process.fork(module, args, options)`: runs node on a module.
    Fork,
    /// `new Deno.Command(command, { args })`.
    DenoCommand,
    /// `Bun.spawn(argv)`, `Deno.run({ cmd })`.
    Argv,
    /// `shell.rm('-rf', path)`: the shell command of the same name.
    Shelljs,
    /// Code or a program the reader cannot follow.
    Unread,
    Eval,
    Require,
}

/// The module `name` names, once Node's spellings are one: `node:fs`,
/// `fs/promises`, and `fs-extra`, which has `fs`'s calls too.
pub(super) fn module(name: &str) -> String {
    let name = name.strip_prefix("node:").unwrap_or(name);
    match name {
        "fs/promises" => "fs.promises".to_string(),
        "path/posix" => "path".to_string(),
        "bun" => "Bun".to_string(),
        _ => name.to_string(),
    }
}

pub(super) fn kind(name: &str) -> Option<Kind> {
    if let Some(kind) = whole(name) {
        return Some(kind);
    }
    // `fs`, its `promises` and `fs-extra` share the names of their calls,
    // with and without `Sync`.
    let (extra, call) = match name.strip_prefix("fs-extra.") {
        Some(call) => (true, call),
        None => (false, name.strip_prefix("fs.")?),
    };
    let call = call.strip_prefix("promises.").unwrap_or(call);
    let call = call.strip_suffix("Sync").unwrap_or(call);
    Some(match (extra, call) {
        (true, "remove" | "emptyDir") => Kind::File(FileOp::Remove),
        (
            true,
            "outputFile" | "ensureFile" | "ensureDir" | "mkdirs" | "mkdirp" | "outputJson"
            | "writeJson" | "createFile",
        ) => Kind::Write,
        (true, "copy") => Kind::Copy,
        (true, "move") => Kind::File(FileOp::Move),
        (_, "rm" | "unlink" | "rmdir") => Kind::File(FileOp::Remove),
        (
            _,
            "writeFile" | "appendFile" | "createWriteStream" | "WriteStream" | "truncate" | "mkdir"
            | "mkdtemp",
        ) => Kind::Write,
        (_, "copyFile" | "cp") => Kind::Copy,
        (_, "rename") => Kind::File(FileOp::Move),
        (_, "symlink" | "link") => Kind::File(FileOp::Link),
        (_, "chmod" | "lchmod") => Kind::Chmod,
        (_, "chown" | "lchown") => Kind::File(FileOp::Chown),
        (_, "open") => Kind::Open,
        (_, "readFile" | "createReadStream" | "ReadStream") => Kind::ReadFile,
        (true, "readJson" | "readJSON") => Kind::ReadFile,
        _ => return None,
    })
}

/// The calls known by their whole name.
pub(super) fn whole(name: &str) -> Option<Kind> {
    Some(match name {
        "rimraf" | "rimraf.sync" | "rimraf.rimraf" | "rimraf.rimrafSync" | "Deno.remove"
        | "Deno.removeSync" => Kind::File(FileOp::Remove),
        "Deno.writeTextFile"
        | "Deno.writeTextFileSync"
        | "Deno.writeFile"
        | "Deno.writeFileSync"
        | "Deno.truncate"
        | "Deno.truncateSync"
        | "Deno.mkdir"
        | "Deno.mkdirSync"
        | "Deno.create"
        | "Deno.createSync" => Kind::Write,
        "Deno.copyFile" | "Deno.copyFileSync" => Kind::Copy,
        "Deno.rename" | "Deno.renameSync" => Kind::File(FileOp::Move),
        "Deno.symlink" | "Deno.symlinkSync" | "Deno.link" | "Deno.linkSync" => Kind::File(FileOp::Link),
        "Deno.chmod" | "Deno.chmodSync" => Kind::Chmod,
        "Deno.chown" | "Deno.chownSync" => Kind::File(FileOp::Chown),
        "Deno.chdir" | "process.chdir" => Kind::File(FileOp::Chdir),
        "process.kill" | "Deno.kill" => Kind::Kill,
        "Deno.open" | "Deno.openSync" => Kind::DenoOpen,
        "Deno.readTextFile" | "Deno.readTextFileSync" | "Deno.readFile" | "Deno.readFileSync" => {
            Kind::ReadFile
        }
        "Deno.run" | "Bun.spawn" | "Bun.spawnSync" => Kind::Argv,
        "Deno.Command" => Kind::DenoCommand,
        "Bun.write" => Kind::BunWrite,
        "Bun.file" => Kind::BunFile,
        "Bun.$"
        | "zx.$"
        | "child_process.exec"
        | "child_process.execSync"
        | "shelljs.exec"
        | "execa.execaCommand"
        | "execa.execaCommandSync"
        // The older names of the two, and `$` (also `$.sync`, its alias
        // `$.s`, and as a tagged template, which is a call with the template
        // as its argument).
        | "execa.command"
        | "execa.commandSync"
        | "execa.$"
        | "execa.$.sync"
        | "execa.$.s" => Kind::Script,
        "child_process.spawn"
        | "child_process.spawnSync"
        | "child_process.execFile"
        | "child_process.execFileSync"
        | "cross-spawn"
        | "cross-spawn.default"
        | "cross-spawn.spawn"
        | "cross-spawn.sync"
        | "execa"
        | "execa.execa"
        | "execa.execaSync"
        | "execa.sync" => Kind::Spawn,
        "child_process.fork" => Kind::Fork,
        "shelljs.rm" | "shelljs.mv" | "shelljs.cp" | "shelljs.ln" | "shelljs.chmod"
        | "shelljs.mkdir" | "shelljs.touch" => Kind::Shelljs,
        "eval" => Kind::Eval,
        "Function"
        | "vm.runInThisContext"
        | "vm.runInNewContext"
        | "vm.runInContext"
        | "vm.Script"
        | "vm.compileFunction"
        | "process.binding"
        | "process.dlopen"
        | "process.mainModule"
        | "process.execve"
        | "Bun.$.cwd"
        | "zx.$.cwd"
        | "zx.cd"
        | "require.main"
        | "worker_threads.Worker"
        // Read code from the input (`repl`), or run what a string or a worker
        // is told to (`inspector`, `cluster`).
        | "repl.start"
        | "repl.REPLServer"
        | "inspector.Session"
        | "inspector.promises.Session"
        | "inspector/promises.Session"
        | "cluster.fork"
        | "cluster.setupPrimary"
        | "cluster.setupMaster"
        | "cluster.settings"
        | "Deno.dlopen"
        | "Deno.core" => Kind::Unread,
        // The system's store of secrets, which is no file the reader names.
        name if name.starts_with("keytar.") => Kind::Unread,
        "require" | "process.getBuiltinModule" | "import.meta.require" => Kind::Require,
        // The members of `child_process` the reader does not read start a
        // program or a process (`ChildProcess`, `_forkChild`).
        name if name.starts_with("child_process.") => Kind::Unread,
        // So are the members of `module` that load or run code (`_compile`,
        // `register`, `runMain`, `_load`, `require`, `createRequire`): only
        // its plain data is not.
        name if name.strip_prefix("module.").is_some_and(|member| {
            let member = member.split('.').next().unwrap_or_default();
            !MODULE_DATA.contains(&member)
        }) =>
        {
            Kind::Unread
        }
        _ => return None,
    })
}

/// The members of `module` that are plain data.
pub(super) const MODULE_DATA: [&str; 6] =
    ["exports", "paths", "filename", "id", "children", "loaded"];

/// The objects a computed name looked up on cannot be followed.
pub(super) const ROOTS: [&str; 11] = [
    "module",
    "fs",
    "fs.promises",
    "child_process",
    "process",
    "Deno",
    "Bun",
    "globalThis",
    "global",
    "vm",
    "os",
];

/// The builtin classes whose members, and whose `prototype`'s, the reader
/// models: an assignment to one changes the calls it follows for every value.
pub(super) const BUILTIN_CLASSES: [&str; 24] = [
    "String",
    "Array",
    "Object",
    "Number",
    "Boolean",
    "Symbol",
    "BigInt",
    "Function",
    "Date",
    "RegExp",
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "Promise",
    "JSON",
    "Math",
    "Reflect",
    "Buffer",
    "URL",
    "Error",
    "Uint8Array",
    "Intl",
    "TextDecoder",
];

/// What `globalThis`, `global` and `window` are named, once the reader
/// has put them back: a member of it is the name alone (`globalThis.require`
/// is `require`).
pub(super) const GLOBAL: &str = "globalThis";

/// `this`, which is the global object in `node -e` and is taken for it
/// where a member of it is named; it is not one of [`ROOTS`], so a `this[key]`
/// of a class is not a lookup the reader cannot follow.
pub(super) const THIS: &str = "this";

/// What a name stands for in code that has bound nothing: itself, and the
/// global object under its other names.
pub(super) fn fresh(name: &str) -> String {
    if matches!(name, "global" | "window") {
        GLOBAL.to_string()
    } else {
        name.to_string()
    }
}

/// The names the global object holds itself under.
pub(super) const GLOBALS: [&str; 3] = ["globalThis", "global", "window"];

/// `object.property` as a name: a member of the global object is the name
/// alone (and the global object's own names are the global object again,
/// `global.global.require`), and a `default` is the object it is the default
/// of: the default export of a module is the module (`import * as ns from
/// 'fs'; ns.default.rmSync`).
pub(super) fn member(object: &str, property: &str) -> String {
    if object == GLOBAL || object == THIS {
        if GLOBALS.contains(&property) {
            return GLOBAL.to_string();
        }
        return property.to_string();
    }
    if property == "default" {
        return object.to_string();
    }
    format!("{object}.{property}")
}

/// The methods only the file system, `child_process` and their kin have: a
/// call to one that the reader could not tell is such a call is a delete, a
/// write or a command it cannot follow.
pub(super) const DISTINCT: [&str; 29] = [
    "rmSync",
    "rmdirSync",
    "unlinkSync",
    "writeFileSync",
    "appendFileSync",
    "truncateSync",
    "mkdirSync",
    "mkdtempSync",
    "copyFileSync",
    "cpSync",
    "renameSync",
    "symlinkSync",
    "linkSync",
    "chmodSync",
    "lchmodSync",
    "chownSync",
    "lchownSync",
    "openSync",
    "createWriteStream",
    "WriteStream",
    "execSync",
    "execFileSync",
    "spawnSync",
    "execaCommandSync",
    "rimrafSync",
    "removeSync",
    "outputFileSync",
    "emptyDirSync",
    "writeJsonSync",
];

/// Whether `property` of `module`, a module that is itself a function that
/// starts a program (`cross-spawn`, `execa`, `$` of execa), is a member the
/// reader reads as the call it is. Any other member of such a function
/// (`call`, `apply`, `bind`, or a name it does not know) hands the program
/// on to a call the reader does not see.
pub(super) fn readable_member(module: &str, property: &str) -> bool {
    let members: &[&str] = match module {
        "cross-spawn" | "cross-spawn.default" => &["spawn", "sync", "default"],
        "execa" => &[
            "execa",
            "execaSync",
            "execaCommand",
            "execaCommandSync",
            "command",
            "commandSync",
            "sync",
            "$",
            "default",
        ],
        "execa.$" => &["sync", "s"],
        _ => return true,
    };
    members.contains(&property)
}
