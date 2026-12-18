// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The .NET calls a line makes (`[IO.File]::ReadAllText`, `WebClient`
//! methods, archive and secret calls) and the rules each is judged by.

use tree_sitter::Node;

use super::blocks;
use super::{variable_name, Walker};
use crate::powershell::kinds;
use crate::startup;
use crate::unit::{self, Arg, Stage, Unit};
use crate::zipopt::Names;
use crate::{Problem, Shell};

/// The .NET methods that read a file they are given by name: `[IO.File]`'s
/// reads and opens.
const READS_FILE: [&str; 11] = [
    "readalltext",
    "readalllines",
    "readallbytes",
    "readlines",
    "openread",
    "opentext",
    "readalltextasync",
    "readalllinesasync",
    "readallbytesasync",
    "readlinesasync",
    "openreadasync",
];

/// The .NET methods that make a request of an address they are given:
/// `Net.WebClient`'s downloads and opens, and `HttpClient`'s gets and
/// deletes. The address can carry a secret (`https://x/?k=$k`).
const REQUESTS: [&str; 22] = [
    "downloadstring",
    "downloadstringasync",
    "downloadstringtaskasync",
    "downloaddata",
    "downloaddataasync",
    "downloaddatataskasync",
    "downloadfile",
    "downloadfileasync",
    "downloadfiletaskasync",
    "openread",
    "openreadasync",
    "openreadtaskasync",
    "openwrite",
    "openwriteasync",
    "openwritetaskasync",
    "getasync",
    "getstringasync",
    "getbytearrayasync",
    "getstreamasync",
    "getfromjsonasync",
    "deleteasync",
    "deletefromjsonasync",
];

/// The methods that write what they are given to a stream: on a network
/// stream (see [`Walker::is_stream`]), they send it.
const WRITES: [&str; 5] = [
    "write",
    "writeasync",
    "writebyte",
    "writeline",
    "writelineasync",
];

/// The .NET methods that upload a file they are given by name:
/// `Net.WebClient`'s `UploadFile`.
const UPLOADS_FILE: [&str; 3] = ["uploadfile", "uploadfileasync", "uploadfiletaskasync"];

/// The .NET methods that send data they are given: `Net.WebClient`'s
/// uploads, `HttpClient`'s posts, a socket's or a mail client's sends.
const UPLOADS_DATA: [&str; 15] = [
    "uploaddata",
    "uploaddataasync",
    "uploaddatataskasync",
    "uploadstring",
    "uploadstringasync",
    "uploadstringtaskasync",
    "uploadvalues",
    "uploadvaluesasync",
    "uploadvaluestaskasync",
    "postasync",
    "putasync",
    "patchasync",
    "sendasync",
    "send",
    "sendmailasync",
];

/// The id in `[System.Diagnostics.Process]::GetProcessById(1234)`, when the
/// text is exactly that call (or the same with the namespace left out) and
/// the id is written out in digits.
pub(super) fn process_by_id(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let id = [
        "[system.diagnostics.process]::getprocessbyid(",
        "[diagnostics.process]::getprocessbyid(",
        "[process]::getprocessbyid(",
    ]
    .iter()
    .find_map(|call| lower.strip_prefix(call))?
    .strip_suffix(')')?;
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| id.to_string())
}

/// The arguments of a method call, each unwrapped from the chain of one-child
/// nodes the grammar wraps it in; `children` are the call's parts.
fn argument_nodes<'a>(children: &[Node<'a>]) -> Vec<Node<'a>> {
    let Some(list) = children
        .iter()
        .find(|child| child.kind() == kinds::ARGUMENT_LIST)
        .and_then(|list| list.named_child(0))
    else {
        return Vec::new();
    };
    let mut cursor = list.walk();
    list.named_children(&mut cursor)
        .map(|mut argument| {
            while argument.kind().ends_with("argument_expression")
                && argument.named_child_count() == 1
            {
                match argument.named_child(0) {
                    Some(inner) => argument = inner,
                    None => break,
                }
            }
            argument
        })
        .collect()
}

/// Whether a type literal (`[IO.Compression.ZipFile]`) names the type whose
/// full name, lower case, is `full`: the name written is all of it, or its
/// end after a dot (`[ZipFile]` under `using namespace`), so neither
/// `[Evil.MyZipFile]` nor `[Evil.ZipFile]` is `ZipFile`.
fn names_type(literal: Node<'_>, source: &str, full: &str) -> bool {
    let written = unit::text(&literal, source)
        .trim_matches(['[', ']'])
        .trim()
        .to_ascii_lowercase();
    !written.is_empty()
        && full
            .strip_suffix(written.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Whether a .NET method touches files, the registry, permissions, environment
/// variables, processes, or dynamic code, by its lower-case name: `object` is
/// the lower-case text it is called on, and `file_like` whether that is a type
/// that touches the file system, registry or network. Also used by
/// `ForEach-Object` when given a method name.
pub(super) fn has_dotnet_effect(method: &str, object: &str, file_like: bool) -> bool {
    match method {
        "invoke"
        | "invokereturnasis"
        | "invokewithcontext"
        | "begininvoke"
        | "invokeasync"
        | "delete"
        | "moveto"
        | "deletesubkey"
        | "deletesubkeytree"
        | "deletevalue"
        | "writealltext"
        | "writeallbytes"
        | "writealllines"
        | "appendalltext"
        | "appendalllines"
        | "createtext"
        | "appendtext"
        | "appendallbytes"
        | "downloadfile"
        | "setenvironmentvariable" => true,
        "move" | "copy" | "open" | "openwrite" | "create" | "createnew" | "opentext"
        | "replace" | "setaccesscontrol" => file_like,
        "start" => object.contains("process"),
        _ => false,
    }
}

/// Whether a type touches the file system, registry or network: only then is
/// a generic method (`Copy`, `Open`, `Replace`) a file write, not a string or
/// list method.
fn file_like(object: &str) -> bool {
    [
        "file",
        "directory",
        "io.",
        "path",
        "registrykey",
        "webclient",
        "stream",
    ]
    .iter()
    .any(|kind| object.contains(kind))
}

impl Walker<'_> {
    /// Whether `node` opens a network stream: it calls `GetStream()`
    /// somewhere (`$tcp.GetStream()`, `[Net.Security.SslStream]::new(
    /// $tcp.GetStream())`), short of an assignment nested in it, which is
    /// read on its own.
    pub(super) fn opens_stream(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node_until(node, |inner| {
            if found || (inner.id() != node.id() && inner.kind() == kinds::ASSIGNMENT_EXPRESSION) {
                return false;
            }
            if inner.kind() == kinds::MEMBER_NAME {
                found = unit::text(&inner, self.source).eq_ignore_ascii_case("getstream");
            }
            !found
        });
        found
    }

    /// Whether the object of a method call is a network stream: one opened
    /// in it, or a variable set from one.
    fn is_stream(&self, object: Node<'_>) -> bool {
        if object.kind() == kinds::VARIABLE {
            return variable_name(unit::text(&object, self.source))
                .is_some_and(|name| self.streams.contains(&name));
        }
        self.opens_stream(object)
    }

    /// The arguments a method call is given, as the guard reads each;
    /// `children` are the call's parts.
    fn call_arguments(&self, children: &[Node<'_>]) -> Vec<Arg> {
        argument_nodes(children)
            .into_iter()
            .map(|argument| self.expr(argument))
            .collect()
    }

    /// A .NET call that reads a secret or sends what it is given: it is
    /// judged as the cmdlet that does the same. A read of a file
    /// (`[IO.File]::ReadAllText('.env')`, a reader or stream opened on it,
    /// `[IO.StreamReader]::new('.env')`) is a `Get-Content` of it, a read of
    /// the environment (`[Environment]::GetEnvironmentVariables()`) a
    /// `Get-ChildItem env:`, an upload (`$wc.UploadFile(url, f)`,
    /// `$wc.UploadString(url, $b)`, `$client.PostAsync(url, $content)`, a
    /// `Write` on a network stream) an `Invoke-RestMethod` that posts each
    /// argument, a file for `UploadFile` and a body for the others, and a
    /// request (`$wc.DownloadString(url)`, `$client.GetAsync(url)`,
    /// `[Net.WebRequest]::Create(url)`) an `Invoke-WebRequest` of its
    /// arguments, whose address can carry a secret.
    fn secret_call(&mut self, method: &str, children: &[Node<'_>], stage: Option<Stage>) {
        let unit = |program: &str, args: Vec<Arg>| {
            Unit::new(
                Shell::PowerShell,
                Arg::Known(program.to_string()),
                args,
                stage,
            )
        };
        let known = |text: &str| Arg::Known(text.to_string());
        // The type a static method is called on (`[IO.File]`), as written.
        let type_name = children
            .first()
            .filter(|object| object.kind() == kinds::TYPE_LITERAL)
            .map(|object| {
                unit::text(object, self.source)
                    .trim_matches(['[', ']'])
                    .to_ascii_lowercase()
            })
            .unwrap_or_default();
        let opens_file = method == "new"
            && ["streamreader", "filestream", "fileinfo"]
                .iter()
                .any(|kind| type_name.ends_with(kind));
        let mut arguments = self.call_arguments(children);
        if READS_FILE.contains(&method) || opens_file {
            if let Some(path) = arguments.first() {
                self.split.push(unit("Get-Content", vec![path.clone()]));
            }
            // `$wc.OpenRead(url)` is also a request.
            if !method.starts_with("openread") || type_name.ends_with("file") {
                return;
            }
        }
        let requests = !arguments.is_empty()
            && (REQUESTS.contains(&method)
                || (matches!(method, "create" | "createhttp" | "createdefault")
                    && type_name.ends_with("webrequest")));
        let parameter = if UPLOADS_FILE.contains(&method) {
            Some("-InFile")
        } else if UPLOADS_DATA.contains(&method)
            || (WRITES.contains(&method) && children.first().is_some_and(|o| self.is_stream(*o)))
        {
            Some("-Body")
        } else {
            None
        };
        match method {
            // One variable is what `Get-ChildItem env:NAME` lists; a name
            // only known when it runs may be any of them.
            "getenvironmentvariables" | "getenvironmentvariable" => {
                let name = arguments
                    .first()
                    .and_then(Arg::known)
                    .filter(|_| method == "getenvironmentvariable");
                let drive = format!("env:{}", name.unwrap_or_default());
                self.split
                    .push(unit("Get-ChildItem", vec![Arg::Known(drive)]));
            }
            _ if requests => {
                self.split
                    .push(unit("Invoke-WebRequest", std::mem::take(&mut arguments)));
            }
            _ => {
                if let Some(parameter) = parameter {
                    let mut args = vec![known("-Method"), known("Post")];
                    for argument in arguments {
                        args.push(known(parameter));
                        args.push(argument);
                    }
                    self.split.push(unit("Invoke-RestMethod", args));
                }
            }
        }
    }

    /// A .NET call that unpacks an archive into a folder
    /// (`[IO.Compression.ZipFile]::ExtractToDirectory('x.zip', $HOME)`,
    /// `[Formats.Tar.TarFile]::ExtractToDirectory(…)`,
    /// `$zip.ExtractToDirectory(dir)`) is judged as `Expand-Archive` into that
    /// folder, and one that unpacks an entry into a file
    /// (`$entry.ExtractToFile(path)`,
    /// `[IO.Compression.ZipFileExtensions]::ExtractToFile($e, path)`) as
    /// `Out-File` of that file: the second argument of a static call (`::`),
    /// which takes the archive or the entry first, and the first of one
    /// called on it (`.`). The operator, not the object, tells them apart, as
    /// a type may be held in a variable (`$t::ExtractToDirectory(…)`) or in
    /// parentheses; when it cannot be read, both of the first two arguments
    /// are judged.
    fn unpack_call(
        &mut self,
        node: Node<'_>,
        method: &str,
        children: &[Node<'_>],
        stage: Option<Stage>,
    ) {
        let (program, parameter) = match method {
            "extracttodirectory" | "extracttodirectoryasync" => {
                ("Expand-Archive", "-DestinationPath")
            }
            "extracttofile" | "extracttofileasync" => ("Out-File", "-FilePath"),
            _ => return,
        };
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| matches!(child.kind(), kinds::DOUBLE_COLON | kinds::DOT))
            .map(|child| child.kind());
        let arguments = self.call_arguments(children);
        let targets: Vec<Arg> = match operator {
            Some("::") => arguments.into_iter().skip(1).take(1).collect(),
            Some(_) => arguments.into_iter().take(1).collect(),
            None => arguments.into_iter().take(2).collect(),
        };
        for target in targets {
            let unit = Unit::new(
                Shell::PowerShell,
                Arg::Known(program.to_string()),
                vec![Arg::Known(parameter.to_string()), target],
                stage,
            );
            self.split.push(unit);
        }
    }

    /// A .NET call that writes an archive is judged as `Compress-Archive`
    /// to it: `CreateFromDirectory`
    /// (`[IO.Compression.ZipFile]::CreateFromDirectory('src', 'x.zip')`,
    /// `[Formats.Tar.TarFile]::CreateFromDirectory(…)`) reads the folder its
    /// first argument names and writes its second, and `ZipFile.Open`
    /// (`[IO.Compression.ZipFile]::Open('x.zip', 'Create')`, on that type or
    /// one only known when it runs) its first, unless its mode is written
    /// out as `Read` (`'Read'`, `0`, `[IO.Compression.ZipArchiveMode]::Read`).
    /// `ZipFile.Open` also reads the archive in every mode, as `Get-Content`
    /// of it. Whether the call is an `Open` of `ZipFile` written out, judged
    /// so, is returned: it is then no other open of a file.
    fn archive_call(
        &mut self,
        node: Node<'_>,
        method: &str,
        children: &[Node<'_>],
        stage: Option<Stage>,
    ) -> bool {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| matches!(child.kind(), kinds::DOUBLE_COLON | kinds::DOT))
            .map(|child| child.kind());
        let arguments = argument_nodes(children);
        // `[IO.Compression.ZipFile]::Open(…)` is no other open of a file; a
        // type only known when it runs may be it, or another.
        let mut judged = false;
        // The folder it reads, if the line shows which argument it is.
        let mut source = None;
        // The archive `Open` reads, in every mode.
        let mut read = None;
        let targets: Vec<Node<'_>> = match method {
            "createfromdirectory" | "createfromdirectoryasync" => match operator {
                Some(_) => {
                    source = arguments.first().copied();
                    arguments.into_iter().skip(1).take(1).collect()
                }
                None => arguments.into_iter().take(2).collect(),
            },
            "open" | "openasync" if operator == Some("::") && !arguments.is_empty() => {
                let Some(object) = children.first().map(|object| blocks::unwrap(*object)) else {
                    return false;
                };
                let literal = object.kind() == kinds::TYPE_LITERAL;
                if literal && !names_type(object, self.source, "system.io.compression.zipfile") {
                    return false;
                }
                judged = literal;
                read = arguments.first().copied();
                if arguments.get(1).is_some_and(|mode| self.reads_only(*mode)) {
                    Vec::new()
                } else {
                    arguments.into_iter().take(1).collect()
                }
            }
            _ => return false,
        };
        let push = |walker: &mut Self, program: &str, args: Vec<Arg>| {
            let unit = Unit::new(
                Shell::PowerShell,
                Arg::Known(program.to_string()),
                args,
                stage,
            );
            walker.split.push(unit);
        };
        if let Some(archive) = read {
            let archive = self.expr(archive);
            push(self, "Get-Content", vec![archive]);
        }
        for target in &targets {
            let mut args = Vec::new();
            if let Some(folder) = source {
                args.push(Arg::Known("-Path".to_string()));
                args.push(self.expr(folder));
            }
            args.push(Arg::Known("-DestinationPath".to_string()));
            args.push(self.expr(*target));
            push(self, "Compress-Archive", args);
        }
        judged
    }

    /// Whether `mode`, the mode given to `ZipFile.Open`, is written out as
    /// `Read`: the text `'Read'` in any case, `0`, or
    /// `[IO.Compression.ZipArchiveMode]::Read`.
    fn reads_only(&self, mode: Node<'_>) -> bool {
        let mode = blocks::unwrap(mode);
        if mode.kind() == kinds::MEMBER_ACCESS {
            let mut cursor = mode.walk();
            let parts: Vec<Node<'_>> = mode.named_children(&mut cursor).collect();
            return match parts.as_slice() {
                [object, member] => {
                    object.kind() == kinds::TYPE_LITERAL
                        && names_type(*object, self.source, "system.io.compression.ziparchivemode")
                        && member.kind() == kinds::MEMBER_NAME
                        && unit::text(member, self.source).eq_ignore_ascii_case("read")
                }
                _ => false,
            };
        }
        self.expr(mode)
            .known()
            .is_some_and(|text| text.trim().eq_ignore_ascii_case("read") || text.trim() == "0")
    }

    /// A .NET method call that changes files or the system
    /// (`[IO.Directory]::Delete(…)`, `(Get-Item ~).Delete()`): its arguments
    /// are expressions the guard does not resolve, so the call is risky
    /// wherever it points. A call that reads a secret or sends is judged as
    /// the cmdlet that does the same (see [`Self::secret_call`]).
    pub(super) fn dotnet(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let Some(member) = children
            .iter()
            .find(|child| child.kind() == kinds::MEMBER_NAME)
        else {
            return;
        };
        // A name only known when it runs (`.$m(…)`, `."Invoke$x"(…)`,
        // `.($m)(…)`) may be any method, `InvokeScript` and `Delete` among
        // them: the call is risky wherever it points.
        let Some(method) = blocks::called(*member, self.source) else {
            self.split.problem(Problem::Unknown);
            return;
        };
        self.secret_call(&method, &children, stage);
        self.unpack_call(node, &method, &children, stage);
        let archived = self.archive_call(node, &method, &children, stage);
        self.unread_members(&method, &children);
        let object = children
            .first()
            .map(|object| unit::text(object, self.source).to_ascii_lowercase())
            .unwrap_or_default();
        blocks::hook_call(self.split, &method, &children);
        if self.location_call(&method, &object, node, &children) {
            return;
        }
        // A method that stops a process, called on it (`.Kill()`). The
        // array's `.ForEach('Kill')` is a line the grammar does not read.
        if blocks::stops_process(&method) {
            self.stop_call(node, &children);
            return;
        }
        // Code built from text, or run from it: the guard reads the text
        // when it is written out, and the call is risky wherever it points.
        if matches!(
            method.as_str(),
            "newscriptblock" | "invokescript" | "expandstring"
        ) || (method == "create"
            && (object.contains("scriptblock") || self.unknown_type(node, &children)))
        {
            self.built_code_call(&children);
            return;
        }
        if method == "setenvironmentvariable" {
            self.set_environment_call(node, &children);
        }
        if !archived && has_dotnet_effect(&method, &object, file_like(&object)) {
            self.split.problem(Problem::Unknown);
        }
    }

    /// Say what a call reaches that is only known when it runs: a member of
    /// the session, a hook named as text, or a block `.Where` or `.ForEach`
    /// is given.
    fn unread_members(&mut self, method: &str, children: &[Node<'_>]) {
        // A member of the session reached by a way the guard cannot name
        // (`$ExecutionContext.InvokeCommand.psobject.…`) may be a hook or a
        // method that runs code.
        if children
            .first()
            .is_some_and(|object| self.variables.reaches_session(*object, self.source))
        {
            self.split.problem(Problem::Unknown);
        }
        // `$x.GetType().GetProperty('CommandNotFoundAction').SetValue($x, $b)`:
        // a hook named as text, on any object.
        if children
            .first()
            .is_some_and(|object| self.names_hook(*object))
            && !blocks::any_argument(children, blocks::written)
        {
            self.split.problem(Problem::Unknown);
        }
        // `.Where($b)` and `.ForEach($b)` run a block on each item.
        if matches!(method, "where" | "foreach")
            && blocks::first_argument(children)
                .is_some_and(|first| !self.variables.inert(first, self.source))
        {
            self.split.problem(Problem::Unknown);
        }
    }

    /// `$t::Create(…)`: whether the type is only known when it runs, and may
    /// be `[scriptblock]`.
    fn unknown_type(&self, node: Node<'_>, children: &[Node<'_>]) -> bool {
        let mut cursor = node.walk();
        node.children(&mut cursor)
            .any(|child| child.kind() == kinds::DOUBLE_COLON)
            && children
                .first()
                .is_some_and(|object| blocks::unwrap(*object).kind() != kinds::TYPE_LITERAL)
    }

    /// A call that builds code from text or runs it: its text is read when
    /// it is written out.
    fn built_code_call(&mut self, children: &[Node<'_>]) {
        self.split.problem(Problem::Unknown);
        // Code built from a download runs what it downloads.
        if children
            .iter()
            .find(|child| child.kind() == kinds::ARGUMENT_LIST)
            .is_some_and(|list| self.downloads(*list))
        {
            self.split.problem(Problem::Opaque);
        }
        if let Some(Arg::Known(code)) = blocks::first_string(children).map(|n| self.string(n)) {
            unit::script(self.split, &code, Shell::PowerShell, self.depth + 1);
        }
    }

    /// `[Environment]::SetEnvironmentVariable('TF_CLI_ARGS', …)`: a name
    /// terraform reads as arguments, or one only known when it runs, set to
    /// a value the guard does not read.
    fn set_environment_call(&mut self, node: Node<'_>, children: &[Node<'_>]) {
        let named = blocks::first_string(children).map(|name| self.string(name));
        if let Some(Arg::Known(name)) = &named {
            let value = Arg::Unknown(unit::text(&node, self.source).to_string());
            if name.eq_ignore_ascii_case("NODE_OPTIONS") {
                self.split.program_env.node_options.push(value.clone());
            }
            startup::environment(self.split, Some(name), value.clone(), self.depth);
            let sure = self.split.sure();
            self.split
                .program_env
                .zip_env
                .set(name, &value, Names::Folded, sure);
        } else {
            // A name only known when it runs may be `BASH_ENV`.
            startup::environment(
                self.split,
                None,
                Arg::Unknown(unit::text(&node, self.source).to_string()),
                self.depth,
            );
        }
        let name = match named {
            Some(Arg::Known(name)) => unit::argument_variable(&name),
            _ => Some("TF_CLI_ARGS".to_string()),
        };
        if let Some(name) = name {
            self.split.note_argument_variable(
                name,
                Arg::Unknown(unit::text(&node, self.source).to_string()),
            );
        }
    }
}
