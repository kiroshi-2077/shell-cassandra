// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! How a cmdlet's parameters are read: the switches and the parameters that
//! take a value, the tables that bind each cmdlet's names and positions, and
//! the arguments they bind.

use tree_sitter::Node;

use super::blocks;
use super::words::attach_colon;
use super::Walker;
use crate::powershell::kinds;
use crate::unit::{self, Arg};

/// Switch parameters (they take no value) that the rules meet.
const SWITCHES: [&str; 17] = [
    "recurse",
    "force",
    "whatif",
    "confirm",
    "verbose",
    "debug",
    "passthru",
    "nonewline",
    "append",
    "noclobber",
    "wait",
    "container",
    "nonewwindow",
    "asjob",
    "usebasicparsing",
    "noprofile",
    "nologo",
];

/// Parameters that take a value, which a prefix also names.
pub(super) const VALUES: [&str; 46] = [
    "path",
    "literalpath",
    "destination",
    "destinationpath",
    "filepath",
    "argumentlist",
    "verb",
    "value",
    "filter",
    "include",
    "exclude",
    "encoding",
    "name",
    "id",
    "command",
    "scriptblock",
    "executionpolicy",
    "scope",
    "computername",
    "credential",
    "uri",
    "outfile",
    "workingdirectory",
    "itemtype",
    "stream",
    "width",
    // The common parameters and their aliases: a value is never an operand.
    "erroraction",
    "ea",
    "warningaction",
    "wa",
    "informationaction",
    "infa",
    "errorvariable",
    "ev",
    "warningvariable",
    "wv",
    "informationvariable",
    "iv",
    "outvariable",
    "ov",
    "outbuffer",
    "ob",
    "pipelinevariable",
    "pv",
    "progressaction",
    "proga",
];

/// The value parameters of a listing (`Get-ChildItem`, `Get-Item`) alone.
const LISTING_VALUES: [&str; 2] = ["attributes", "depth"];

/// Value parameters of the readers (`Get-Content`, `Select-String`, and the
/// listing cmdlets) whose values are counts, delimiters or contexts, never
/// paths. They are kept out of [`VALUES`] because that list is pinned, and
/// read here so their value is never left among the positional path operands.
const READER_VALUES: [&str; 10] = [
    "totalcount",
    "head",
    "first",
    "tail",
    "last",
    "readcount",
    "delimiter",
    "context",
    "maxcount",
    "culture",
];

/// Whether `name` (lower case, without `-` or a trailing `:`) is one of the
/// reader value parameters above.
pub(super) fn is_reader_value(name: &str) -> bool {
    READER_VALUES.contains(&name)
}

/// The value parameters of the `-ItemProperty` cmdlets alone.
const PROPERTY_VALUES: [&str; 3] = ["type", "propertytype", "newname"];

/// A cmdlet's arguments read as PowerShell reads them.
#[derive(Debug, Default)]
pub(crate) struct Params<'a> {
    /// Each parameter given (lower case, without `-`), with its value.
    pub(crate) named: Vec<(String, Option<&'a Arg>)>,
    /// The arguments no parameter takes. A `--` ends the parameters: it is
    /// not one of them, and every argument after it is one.
    pub(crate) positional: Vec<&'a Arg>,
    /// Whether a `--` ended the parameters.
    pub(crate) ended: bool,
    /// Whether [`Params::cmdlet`] was given a name that is none of the
    /// cmdlet's parameters, which takes no value: the argument after it
    /// may be that parameter's value, or the next positional.
    pub(crate) unbound: bool,
}

impl<'a> Params<'a> {
    pub(crate) fn read(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &[])
    }

    /// `Get-ChildItem`'s arguments: its switch aliases that a prefix of a
    /// value parameter would swallow the folder for (`-s`, the alias of
    /// `-Recurse`, reads as a prefix of `-Scope`; `-ar`, the alias of
    /// `-ReadOnly`, of `-ArgumentList`; `-Name` and its prefixes are
    /// `Get-ChildItem`'s switch, not the item's `-Name`; `-File` is its
    /// switch, while for `Tee-Object`, `Out-File` or `Start-Process` its
    /// prefixes are the value parameters `-FilePath` and `-Filter`) are read
    /// as switches,
    /// and `-Attributes` and `-Depth` take a value.
    pub(crate) fn read_listing(args: &'a [Arg]) -> Self {
        Self::read_with(
            args,
            &["s", "ar", "n", "na", "nam", "name", "file"],
            &LISTING_VALUES,
        )
    }

    /// The arguments of `Get-Item`, which lists with the value parameters of
    /// a listing but has none of its switch aliases.
    pub(crate) fn read_item_listing(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &LISTING_VALUES)
    }

    /// The arguments of an `-ItemProperty` cmdlet, whose `-Type` (an alias of
    /// `-PropertyType`), `-PropertyType` and `-NewName` (`Rename-ItemProperty`'s)
    /// take a value.
    pub(crate) fn read_property(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &PROPERTY_VALUES)
    }

    /// Reads `args`, with the parameters named in `switches` (lower case,
    /// exactly) read as switches though a prefix of a value parameter, and
    /// those in `own` read as taking a value: a cmdlet's own value
    /// parameters are not added to the shared list, where one would swallow
    /// the path of every other cmdlet (`Remove-Item -Depth ~ -Recurse`).
    fn read_with(args: &'a [Arg], switches: &[&str], own: &[&str]) -> Self {
        let mut params = Self::default();
        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            if params.end(arg, &mut iter) {
                continue;
            }
            let Some(name) = parameter(arg) else {
                params.positional.push(arg);
                continue;
            };
            let colon = name.ends_with(':');
            let name = name.trim_end_matches(':').to_ascii_lowercase();
            // `-LP` and `-PSPath` (and what abbreviates the second) are
            // aliases of `-LiteralPath`: the item cmdlets read them so.
            let name = if name == "lp" || (name.len() > 1 && "pspath".starts_with(&name)) {
                "literalpath".to_string()
            } else {
                name
            };
            // A value is taken only by a parameter that names a value one
            // and no switch: an unknown or ambiguous one (`-rf` to a native
            // `rm`, `-f`) leaves the next argument where a rule sees it.
            // The common parameters take one too (`-ErrorAction 0`), or its
            // value would be read as the path; `-Args` is left out, as it
            // is a cmdlet's own.
            let fulls = || {
                VALUES
                    .iter()
                    .chain(READER_VALUES.iter())
                    .chain(own.iter())
                    .chain(blocks::SHARED_VALUES.iter().filter(|full| **full != "args"))
            };
            let takes_value = colon
                || (!switches.contains(&name.as_str())
                    && (fulls().any(|full| *full == name)
                        || (fulls().any(|full| full.starts_with(&name))
                            && !SWITCHES.iter().any(|full| full.starts_with(&name)))));
            let value = if takes_value
                && iter
                    .peek()
                    .is_some_and(|next| parameter(next).is_none() || colon)
            {
                iter.next()
            } else {
                None
            };
            params.named.push((name, value));
        }
        params
    }

    /// Whether `arg` is the `--` that ends the parameters: if so, it and
    /// every argument after it are taken, the rest as positionals.
    pub(super) fn end(
        &mut self,
        arg: &'a Arg,
        rest: &mut std::iter::Peekable<std::slice::Iter<'a, Arg>>,
    ) -> bool {
        if arg.known() != Some("--") {
            return false;
        }
        self.ended = true;
        self.positional.extend(rest);
        true
    }

    /// Whether a parameter was given with no value that may be a value
    /// parameter: a bare `-n` (`-Name`, read as a switch as it also starts
    /// `-NoNewline`) leaves its value among the positionals.
    pub(crate) fn unclear(&self) -> bool {
        let names = |fulls: &[&str], name: &str| fulls.iter().any(|full| full.starts_with(name));
        self.named.iter().any(|(name, value)| {
            let switch = names(&SWITCHES, name) && !names(&VALUES, name);
            value.is_none() && !name.is_empty() && !switch
        })
    }

    /// One cmdlet's arguments, read by its own parameters: each name given
    /// is resolved to the parameter it names (its name or alias, or a prefix
    /// of one), and only a parameter that takes a value takes the next
    /// argument. A name that fits several is read as the first of them in
    /// `own`, then the common parameters, so a cmdlet's own parameters win
    /// and what the cmdlet might take as a value is not left for a rule to
    /// see as something else. A name that fits none takes no value.
    pub(crate) fn cmdlet(args: &'a [Arg], own: &[Param]) -> Self {
        Self::bind(args, own, false)
    }

    /// `Start-Process`'s arguments (see [`START_PROCESS`]), read as
    /// [`Params::cmdlet`] reads them, but a parameter that takes a value
    /// takes the next argument whatever it is: a quoted string that starts
    /// with a dash (`-ArgumentList '-c x'`) is its value, and a parameter
    /// there is an error that stops the command.
    pub(crate) fn start_process(args: &'a [Arg]) -> Self {
        Self::bind(args, &START_PROCESS, true)
    }

    fn bind(args: &'a [Arg], own: &[Param], strict: bool) -> Self {
        let mut params = Self::default();
        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            if params.end(arg, &mut iter) {
                continue;
            }
            let Some(name) = parameter(arg) else {
                params.positional.push(arg);
                continue;
            };
            let colon = name.ends_with(':');
            let typed = name.trim_end_matches(':').to_ascii_lowercase();
            let found = Param::resolve(&typed, own);
            params.unbound |= found.is_none();
            let takes_value = colon || found.is_some_and(|param| param.value);
            let value = if takes_value
                && iter
                    .peek()
                    .is_some_and(|next| parameter(next).is_none() || colon || strict)
            {
                iter.next()
            } else {
                None
            };
            let name = found.map_or(typed, |param| param.name.to_string());
            params.named.push((name, value));
        }
        params
    }

    /// Whether any of the parameters `fulls` was given, by a name that
    /// [`Params::cmdlet`] resolved to it.
    pub(crate) fn has(&self, fulls: &[&str]) -> bool {
        self.named
            .iter()
            .any(|(name, _)| fulls.contains(&name.as_str()))
    }

    /// The values of the parameters that abbreviate one of `fulls`.
    pub(crate) fn values(&self, fulls: &[&str]) -> Vec<&'a Arg> {
        self.named
            .iter()
            .filter(|(name, _)| fulls.iter().any(|full| full.starts_with(name.as_str())))
            .filter_map(|(_, value)| *value)
            .collect()
    }
}

/// A cmdlet's parameter, for [`Params::cmdlet`].
pub(crate) struct Param {
    /// Its name, in lower case.
    pub(crate) name: &'static str,
    /// The other names it answers to.
    pub(crate) aliases: &'static [&'static str],
    /// Whether it takes a value, or is a switch.
    pub(crate) value: bool,
}

impl Param {
    pub(crate) const fn value(name: &'static str, aliases: &'static [&'static str]) -> Self {
        Self {
            name,
            aliases,
            value: true,
        }
    }

    pub(crate) const fn switch(name: &'static str, aliases: &'static [&'static str]) -> Self {
        Self {
            name,
            aliases,
            value: false,
        }
    }

    /// Whether `typed` is a prefix of the parameter's name or an alias.
    pub(super) fn starts_with(&self, typed: &str) -> bool {
        self.name.starts_with(typed) || self.aliases.iter().any(|alias| alias.starts_with(typed))
    }

    /// The parameter `typed` names: an exact name or alias first, then a
    /// prefix of one, the first that fits.
    pub(super) fn resolve<'p>(typed: &str, own: &'p [Param]) -> Option<&'p Param> {
        if typed.is_empty() {
            return None;
        }
        let all = || own.iter().chain(COMMON.iter());
        all()
            .find(|param| param.name == typed || param.aliases.contains(&typed))
            .or_else(|| all().find(|param| param.starts_with(typed)))
    }
}

/// The parameters of `Set-Alias` and `New-Alias`, whose name and value are
/// also taken by position, in that order.
pub(super) const SET_ALIAS: [Param; 9] = [
    Param::value("name", &[]),
    Param::value("value", &[]),
    Param::value("description", &[]),
    Param::value("option", &[]),
    Param::value("scope", &[]),
    Param::switch("passthru", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Item`, whose path and value are also taken by
/// position, in that order.
pub(super) const SET_ITEM: [Param; 11] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("value", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::switch("force", &[]),
    Param::switch("passthru", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Content` and `Add-Content`, whose path and value
/// are also taken by position, in that order. `-Fil` and `-Fi` are
/// `-Filter`: neither has a `-FilePath`.
pub(crate) const SET_CONTENT: [Param; 15] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("value", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::value("encoding", &[]),
    Param::value("stream", &[]),
    Param::switch("passthru", &[]),
    Param::switch("force", &[]),
    Param::switch("nonewline", &[]),
    Param::switch("asbytestream", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Clear-Content`, whose path is also taken by position.
pub(crate) const CLEAR_CONTENT: [Param; 10] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::value("stream", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Out-File`, whose file and encoding are also taken by
/// position, in that order.
pub(crate) const OUT_FILE: [Param; 11] = [
    Param::value("filepath", &["path"]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("encoding", &[]),
    Param::value("width", &[]),
    Param::value("inputobject", &[]),
    Param::switch("append", &[]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("nonewline", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Export-Csv`, whose file and delimiter are also taken
/// by position, in that order.
pub(crate) const EXPORT_CSV: [Param; 16] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("encoding", &[]),
    Param::value("delimiter", &[]),
    Param::value("quotefields", &["qf"]),
    Param::value("usequotes", &["uq"]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("append", &[]),
    Param::switch("useculture", &[]),
    Param::switch("includetypeinformation", &["iti"]),
    Param::switch("notypeinformation", &["nti"]),
    Param::switch("noheader", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Export-Clixml`, whose file is also taken by position.
pub(crate) const EXPORT_CLIXML: [Param; 9] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("depth", &[]),
    Param::value("encoding", &[]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Tee-Object`, whose file is also taken by position.
pub(crate) const TEE_OBJECT: [Param; 6] = [
    Param::value("filepath", &["path"]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("encoding", &[]),
    Param::value("variable", &[]),
    Param::value("inputobject", &[]),
    Param::switch("append", &[]),
];

/// The parameters of `New-Item`, whose path is also taken by position.
/// `-Target` is `-Value`, what a link points at.
pub(crate) const NEW_ITEM: [Param; 8] = [
    Param::value("path", &[]),
    Param::value("name", &[]),
    Param::value("itemtype", &["type"]),
    Param::value("value", &["target"]),
    Param::value("credential", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `ForEach-Object`, whose process blocks, or member
/// name and its arguments, are also taken by position. `-Args` is
/// `-ArgumentList`.
pub(crate) const FOREACH_OBJECT: [Param; 14] = [
    Param::value("membername", &[]),
    Param::value("argumentlist", &["args"]),
    Param::value("process", &[]),
    Param::value("begin", &[]),
    Param::value("end", &[]),
    Param::value("remainingscripts", &[]),
    Param::value("inputobject", &[]),
    Param::value("parallel", &[]),
    Param::value("throttlelimit", &[]),
    Param::value("timeoutseconds", &[]),
    Param::switch("asjob", &[]),
    Param::switch("usenewrunspace", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Acl`, whose path and ACL are also taken by
/// position, in that order.
pub(crate) const SET_ACL: [Param; 14] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("aclobject", &[]),
    Param::value("securitydescriptor", &["sddl"]),
    Param::value("centralaccesspolicy", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::switch("clearcentralaccesspolicy", &[]),
    Param::switch("passthru", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
    Param::switch("usetransaction", &["usetx"]),
];

/// The two parameters a cmdlet takes first and second by position (`Set-Alias
/// NAME VALUE`), each given as the names that bind it (`-Path` or
/// `-LiteralPath`), as PowerShell binds them: each named one takes its
/// value, and the arguments no parameter takes fill the ones left, in order.
pub(super) fn by_position<'a>(
    params: &Params<'a>,
    first: &[&str],
    second: &[&str],
) -> (Option<&'a Arg>, Option<&'a Arg>) {
    let mut free = params.positional.iter().copied();
    let mut take = |fulls: &[&str]| {
        if params.has(fulls) {
            params
                .named
                .iter()
                .find(|(name, _)| fulls.contains(&name.as_str()))
                .and_then(|(_, value)| *value)
        } else {
            free.next()
        }
    };
    let first = take(first);
    (first, take(second))
}

/// A command's arguments as [`Walker::bound_args`] reads them.
#[derive(Debug, Default)]
pub(super) struct Bound {
    /// Each argument, a list as one only known when it runs.
    pub(super) args: Vec<Arg>,
    /// For each argument, the items of the list it is, when it is one.
    pub(super) lists: Vec<Option<Vec<Arg>>>,
    /// Where a bare `--` ended the parameters, when one did.
    pub(super) end: Option<usize>,
}

impl Bound {
    /// The arguments read by a cmdlet's parameters `own`, those after `--`
    /// taken by position.
    pub(super) fn params(&self, own: &[Param]) -> Params<'_> {
        let end = self.end.unwrap_or(self.args.len());
        let (named, after) = self.args.split_at(end);
        let mut params = Params::cmdlet(named, own);
        params.positional.extend(after);
        params
    }

    /// The items of `arg`, one of the arguments: those of the list it is, or
    /// itself.
    pub(super) fn items<'a>(&'a self, arg: &'a Arg) -> Vec<&'a Arg> {
        self.args
            .iter()
            .position(|other| std::ptr::eq(other, arg))
            .and_then(|at| self.lists.get(at))
            .and_then(Option::as_ref)
            .map_or_else(|| vec![arg], |items| items.iter().collect())
    }
}

/// `Start-Process`'s parameters: every one that takes a value takes it, so
/// none is left where the program is read from (`-WindowStyle Hidden cmd`).
pub(crate) const START_PROCESS: [Param; 17] = [
    Param::value("filepath", &["pspath", "path"]),
    Param::value("argumentlist", &["args"]),
    Param::value("credential", &["runas"]),
    Param::value("workingdirectory", &[]),
    Param::value("verb", &[]),
    Param::value("windowstyle", &[]),
    Param::value("redirectstandardoutput", &["rso"]),
    Param::value("redirectstandarderror", &["rse"]),
    Param::value("redirectstandardinput", &["rsi"]),
    Param::value("environment", &[]),
    Param::switch("loaduserprofile", &["lup"]),
    Param::switch("nonewwindow", &["nnw"]),
    Param::switch("passthru", &[]),
    Param::switch("wait", &[]),
    Param::switch("usenewenvironment", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `New-PSDrive`. `-Name`, `-PSProvider` and `-Root` are
/// also taken by position, in that order.
pub(super) const NEW_PSDRIVE: [Param; 9] = [
    Param::value("name", &[]),
    Param::value("psprovider", &[]),
    Param::value("root", &[]),
    Param::value("description", &[]),
    Param::value("scope", &[]),
    Param::value("credential", &[]),
    Param::switch("persist", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters every cmdlet takes.
pub(super) const COMMON: [Param; 12] = [
    Param::switch("verbose", &["vb"]),
    Param::switch("debug", &["db"]),
    Param::value("erroraction", &["ea"]),
    Param::value("warningaction", &["wa"]),
    Param::value("informationaction", &["infa", "ia"]),
    Param::value("progressaction", &["proga"]),
    Param::value("errorvariable", &["ev"]),
    Param::value("warningvariable", &["wv"]),
    Param::value("informationvariable", &["iv"]),
    Param::value("outvariable", &["ov"]),
    Param::value("outbuffer", &["ob"]),
    Param::value("pipelinevariable", &["pv"]),
];

/// A parameter's name with its `-`, when `arg` is one. A word with white
/// space in it is a string, never a parameter (`'-c "x"'`).
pub(super) fn parameter(arg: &Arg) -> Option<&str> {
    let text = arg.known()?;
    let name = text.strip_prefix('-')?;
    (name.starts_with(|c: char| c.is_ascii_alphabetic()) && !name.contains(char::is_whitespace))
        .then_some(name)
}

impl Walker<'_> {
    /// The arguments of a command as `Set-Alias`, `New-Alias` and `Set-Item`
    /// bind them: a list (`-Option ReadOnly,AllScope`, `'a','b'`) is one
    /// argument, which holds its items, and a bare `--` ends the parameters,
    /// so every argument after it is taken by position.
    pub(super) fn bound_args(&self, command: Node<'_>) -> Bound {
        let mut bound = Bound::default();
        let Some(elements) = command.child_by_field_name("command_elements") else {
            return bound;
        };
        // Whether a `,` came last, so the next argument is one more item of
        // the list before it; and whether that one is a parameter's name.
        let mut comma = false;
        let mut after_parameter = false;
        let mut cursor = elements.walk();
        for element in elements.children(&mut cursor) {
            let source = unit::text(&element, self.source);
            match element.kind() {
                kinds::COMMA => {
                    comma = true;
                    continue;
                }
                kinds::COMMAND_ARGUMENT_SEP => {
                    if source.contains(':') {
                        attach_colon(&mut bound.args);
                    }
                    continue;
                }
                kinds::REDIRECTION | kinds::COMMENT => continue,
                _ if !element.is_named() => continue,
                kinds::COMMAND_PARAMETER if source == "--" && bound.end.is_none() => {
                    bound.end = Some(bound.args.len());
                    comma = false;
                    after_parameter = false;
                    continue;
                }
                _ => {}
            }
            let items = if element.kind() == kinds::ARRAY_LITERAL_EXPRESSION
                && element.named_child_count() > 1
            {
                let mut items = element.walk();
                element
                    .named_children(&mut items)
                    .map(|item| self.expr(item))
                    .collect()
            } else {
                vec![self.expr(element)]
            };
            let parameter = element.kind() == kinds::COMMAND_PARAMETER;
            let joins = comma && !after_parameter && !parameter;
            match (joins, bound.args.last_mut(), bound.lists.last_mut()) {
                (true, Some(last), Some(list)) => {
                    let mut joined = list.take().unwrap_or_else(|| vec![last.clone()]);
                    joined.extend(items);
                    *last = Arg::Unknown(format!("{},{source}", last.text()));
                    *list = Some(joined);
                }
                _ => {
                    if items.len() > 1 {
                        bound.args.push(Arg::Unknown(source.to_string()));
                        bound.lists.push(Some(items));
                    } else {
                        bound.args.extend(items);
                        bound.lists.push(None);
                    }
                }
            }
            comma = false;
            after_parameter = parameter;
        }
        bound
    }
}

#[cfg(test)]
mod tests {
    use super::VALUES;

    /// The parameters the option readers take a value for. A name added to
    /// the shared list swallows the argument after it, which can be the target
    /// of a delete (`Remove-Item -Depth ~ -Recurse`), so a cmdlet's own value
    /// parameters belong to its reader (`Get-ChildItem -Depth` is a listing
    /// parameter), and this list changes only with a test of the new name.
    const PINNED: [&str; 46] = [
        "path",
        "literalpath",
        "destination",
        "destinationpath",
        "filepath",
        "argumentlist",
        "verb",
        "value",
        "filter",
        "include",
        "exclude",
        "encoding",
        "name",
        "id",
        "command",
        "scriptblock",
        "executionpolicy",
        "scope",
        "computername",
        "credential",
        "uri",
        "outfile",
        "workingdirectory",
        "itemtype",
        "stream",
        "width",
        // The common parameters and their aliases: a value is never an operand.
        "erroraction",
        "ea",
        "warningaction",
        "wa",
        "informationaction",
        "infa",
        "errorvariable",
        "ev",
        "warningvariable",
        "wv",
        "informationvariable",
        "iv",
        "outvariable",
        "ov",
        "outbuffer",
        "ob",
        "pipelinevariable",
        "pv",
        "progressaction",
        "proga",
    ];

    #[test]
    fn the_shared_value_parameters_are_the_pinned_list() {
        assert_eq!(VALUES, PINNED);
    }
}
