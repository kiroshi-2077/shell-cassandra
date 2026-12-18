//! The cmdlets that run a script block, the properties that take one, and
//! the names around them, as tables.

use crate::powershell::kinds;

/// How a cmdlet takes the script block it runs by position.
#[derive(Clone, Copy)]
pub(super) enum Positional {
    /// One block among the arguments no parameter takes: the others may be
    /// a computer or a name.
    One,
    /// Every argument after the first may be one more block
    /// (`ForEach-Object { begin } { process } { end }`); a plain word is a
    /// member name.
    Every,
    /// Only the first argument no parameter takes can be a block; a plain
    /// word there is another parameter's value (`Where-Object Name -eq x`).
    First,
}

/// A cmdlet that runs a script block it is given.
pub(super) struct Cmdlet {
    pub(super) name: &'static str,
    /// The parameters that take a script block; a prefix names one.
    pub(super) blocks: &'static [&'static str],
    /// The other parameters that take a value, so the value is not
    /// mistaken for a block given by position.
    pub(super) values: &'static [&'static str],
    pub(super) positional: Option<Positional>,
    /// The parameters a block can also be given by position, in the order
    /// their positions run, each with the names that bind it (`-Command` is
    /// an alias of `-ScriptBlock`). A positional argument takes the first
    /// of them no name has bound, so `Start-Job -ScriptBlock { … } $init`
    /// hands `$init` to `-InitializationScript`. Empty: the block is the
    /// only one by position.
    pub(super) slots: &'static [&'static [&'static str]],
    /// Whether one block parameter is all there is to give a block to: a
    /// splat (`@p`) beside a block written out cannot add another.
    pub(super) lone: bool,
    /// The parameters that give the cmdlet what to run, or do, in place of a
    /// block (`-FilePath`, `-MemberName`). Given none of them, no block and no
    /// argument, it takes its block from `$PSDefaultParameterValues`, or
    /// fails. `None`: it runs without a block (`Set-PSBreakpoint`).
    pub(super) instead: Option<&'static [&'static str]>,
}

/// The cmdlets whose script blocks the guard reads. The ones that register
/// an event action are read with the events (`Register-ObjectEvent` and the
/// like), each for its own parameter order.
pub(super) const CMDLETS: [Cmdlet; 13] = [
    Cmdlet {
        name: "invoke-command",
        blocks: &["scriptblock", "command"],
        values: &[
            "computername",
            "session",
            "argumentlist",
            "credential",
            "port",
            "configurationname",
            "filepath",
            "throttlelimit",
            "jobname",
            "sessionoption",
            "authentication",
            "inputobject",
            "hostname",
            "username",
            "keyfilepath",
            "vmname",
            "containerid",
            "applicationname",
            "connectionuri",
            "certificatethumbprint",
        ],
        positional: Some(Positional::One),
        slots: &[],
        lone: true,
        instead: Some(&["filepath"]),
    },
    Cmdlet {
        name: "foreach-object",
        blocks: &["process", "begin", "end", "parallel", "remainingscripts"],
        values: &[
            "membername",
            "argumentlist",
            "inputobject",
            "throttlelimit",
            "timeoutseconds",
        ],
        positional: Some(Positional::Every),
        slots: &[],
        lone: false,
        instead: Some(&["membername"]),
    },
    Cmdlet {
        name: "start-job",
        blocks: &["scriptblock", "command", "initializationscript"],
        values: &[
            "name",
            "argumentlist",
            "credential",
            "workingdirectory",
            "filepath",
            "inputobject",
            "psversion",
            "authentication",
            "definitionname",
            "definitionpath",
            "type",
            "literalpath",
        ],
        positional: Some(Positional::One),
        slots: &[&["scriptblock", "command"], &["initializationscript"]],
        lone: false,
        instead: Some(&[
            "filepath",
            "literalpath",
            "definitionname",
            "definitionpath",
        ]),
    },
    Cmdlet {
        name: "start-threadjob",
        blocks: &["scriptblock", "initializationscript"],
        values: &[
            "name",
            "filepath",
            "argumentlist",
            "inputobject",
            "throttlelimit",
            "streaminghost",
            "psversion",
        ],
        positional: Some(Positional::One),
        slots: &[&["scriptblock"]],
        lone: false,
        instead: Some(&["filepath"]),
    },
    Cmdlet {
        name: "register-scheduledjob",
        blocks: &["scriptblock", "initializationscript"],
        values: &[
            "name",
            "filepath",
            "argumentlist",
            "credential",
            "trigger",
            "scheduledjoboption",
            "maxresultcount",
            "runevery",
        ],
        positional: Some(Positional::One),
        // The name comes first, then the block.
        slots: &[&["name"], &["scriptblock"]],
        lone: false,
        instead: Some(&["filepath"]),
    },
    Cmdlet {
        name: "set-psbreakpoint",
        blocks: &["action"],
        values: &[
            "script", "line", "column", "command", "variable", "mode", "runspace",
        ],
        positional: None,
        slots: &[],
        lone: true,
        instead: None,
    },
    Cmdlet {
        name: "new-module",
        blocks: &["scriptblock"],
        values: &["name", "function", "cmdlet", "argumentlist"],
        positional: Some(Positional::One),
        slots: &[],
        lone: true,
        instead: Some(&[]),
    },
    Cmdlet {
        name: "measure-command",
        blocks: &["expression"],
        values: &["inputobject"],
        positional: Some(Positional::One),
        slots: &[],
        lone: true,
        instead: Some(&[]),
    },
    // The filter runs on every item: `-FilterScript` is the first parameter
    // by position, and a word there is the `-Property` of the comparison form.
    Cmdlet {
        name: "where-object",
        blocks: &["filterscript"],
        values: &["inputobject", "property", "value"],
        positional: Some(Positional::First),
        slots: &[],
        lone: true,
        instead: Some(&["property"]),
    },
    // `-Expression` is the second parameter by position, after `-Name`. The
    // `-Command` it can be given instead runs a command by name, which the
    // guard does not read either.
    Cmdlet {
        name: "trace-command",
        blocks: &["expression", "command"],
        values: &[
            "name",
            "argumentlist",
            "filepath",
            "option",
            "listeneroption",
            "inputobject",
        ],
        positional: Some(Positional::One),
        slots: &[&["name"], &["expression", "command"]],
        lone: false,
        instead: Some(&[]),
    },
    // The completer runs whenever the command's arguments are completed.
    Cmdlet {
        name: "register-argumentcompleter",
        blocks: &["scriptblock"],
        values: &["commandname", "parametername"],
        positional: None,
        slots: &[],
        lone: true,
        instead: Some(&[]),
    },
    // The handler runs when its key is pressed; the key comes first by
    // position, then the block.
    Cmdlet {
        name: "set-psreadlinekeyhandler",
        blocks: &["scriptblock"],
        values: &[
            "chord",
            "key",
            "function",
            "briefdescription",
            "description",
            "vimode",
        ],
        positional: Some(Positional::One),
        slots: &[&["chord", "key"], &["scriptblock"]],
        lone: true,
        instead: Some(&["function"]),
    },
    Cmdlet {
        name: "use-transaction",
        blocks: &["transactedscript"],
        values: &[],
        positional: Some(Positional::One),
        slots: &[],
        lone: true,
        instead: Some(&[]),
    },
];

/// A cmdlet that takes a property it reads from each item, which may be a
/// script block or a table that holds one (a calculated property,
/// `@{n='x';e={ … }}`), and runs it on each item.
pub(super) struct Properties {
    pub(super) names: &'static [&'static str],
    /// The parameters that take such a property; a prefix names one.
    pub(super) properties: &'static [&'static str],
    /// The other parameters that take a value.
    pub(super) values: &'static [&'static str],
    /// Whether the property is also given by position, first: any other
    /// argument by position is a value of another parameter, or no
    /// parameter's, which the cmdlet fails on.
    pub(super) positional: bool,
}

/// The cmdlets that run a block given as a property.
pub(super) const PROPERTIES: [Properties; 11] = [
    Properties {
        names: &["sort-object", "sort"],
        properties: &["property"],
        values: &["top", "bottom", "culture", "inputobject"],
        positional: true,
    },
    Properties {
        names: &["group-object", "group"],
        properties: &["property"],
        values: &["culture", "inputobject"],
        positional: true,
    },
    Properties {
        names: &["select-object", "select"],
        properties: &["property"],
        values: &[
            "first",
            "last",
            "skip",
            "skiplast",
            "index",
            "skipindex",
            "excludeproperty",
            "expandproperty",
            "inputobject",
        ],
        positional: true,
    },
    Properties {
        names: &["format-table", "ft"],
        properties: &["property", "groupby"],
        values: &["view", "expand", "inputobject"],
        positional: true,
    },
    Properties {
        names: &["format-list", "fl"],
        properties: &["property", "groupby"],
        values: &["view", "expand", "inputobject"],
        positional: true,
    },
    Properties {
        names: &["format-wide", "fw"],
        properties: &["property", "groupby"],
        values: &["view", "expand", "column", "inputobject"],
        positional: true,
    },
    Properties {
        names: &["format-custom", "fc"],
        properties: &["property", "groupby"],
        values: &["view", "expand", "depth", "inputobject"],
        positional: true,
    },
    Properties {
        names: &["measure-object", "measure"],
        properties: &["property"],
        values: &["inputobject"],
        positional: true,
    },
    // The objects come first by position; the property only by name.
    Properties {
        names: &["compare-object", "compare", "diff"],
        properties: &["property"],
        values: &[
            "referenceobject",
            "differenceobject",
            "syncwindow",
            "culture",
        ],
        positional: false,
    },
    Properties {
        names: &["convertto-html"],
        properties: &["property"],
        values: &[
            "head",
            "title",
            "body",
            "cssuri",
            "as",
            "precontent",
            "postcontent",
            "charset",
            "meta",
            "inputobject",
        ],
        positional: true,
    },
    Properties {
        names: &["join-string"],
        properties: &["property"],
        values: &[
            "separator",
            "outputprefix",
            "outputsuffix",
            "formatstring",
            "inputobject",
        ],
        positional: true,
    },
];

/// The member types `Add-Member` and `Update-TypeData` add that run no
/// script of their own; any other (`ScriptMethod`, `ScriptProperty`, a number
/// or a value only known when it runs) may run its value as a block.
pub(super) const PLAIN_MEMBERS: [&str; 8] = [
    "noteproperty",
    "aliasproperty",
    "codeproperty",
    "codemethod",
    "propertyset",
    "memberset",
    "property",
    "method",
];

/// The parameters every cmdlet here takes a value for, and which are never a
/// block: the common parameters with their aliases, and `-Args`, the alias of
/// `-ArgumentList`. A prefix names one.
pub(crate) const SHARED_VALUES: [&str; 21] = [
    "erroraction",
    "ea",
    "errorvariable",
    "ev",
    "outvariable",
    "ov",
    "outbuffer",
    "ob",
    "pipelinevariable",
    "pv",
    "warningaction",
    "wa",
    "warningvariable",
    "wv",
    "informationaction",
    "infa",
    "informationvariable",
    "iv",
    "progressaction",
    "proga",
    "args",
];

/// The properties of `$ExecutionContext.InvokeCommand` that hold a block
/// PowerShell runs when a command is looked up or is not found, or when the
/// location changes. Each has a `set_` method that does the same.
pub(crate) const HOOKS: [&str; 4] = [
    "commandnotfoundaction",
    "precommandlookupaction",
    "postcommandlookupaction",
    "locationchangedaction",
];

/// The nodes the grammar wraps an expression in, each holding one thing when
/// nothing is applied to it.
pub(crate) const WRAPPERS: [&str; 19] = [
    kinds::PIPELINE,
    kinds::PIPELINE_CHAIN,
    kinds::LOGICAL_EXPRESSION,
    kinds::BITWISE_EXPRESSION,
    kinds::COMPARISON_EXPRESSION,
    kinds::ADDITIVE_EXPRESSION,
    kinds::MULTIPLICATIVE_EXPRESSION,
    kinds::FORMAT_EXPRESSION,
    kinds::RANGE_EXPRESSION,
    kinds::ARRAY_LITERAL_EXPRESSION,
    kinds::UNARY_EXPRESSION,
    kinds::ARGUMENT_EXPRESSION,
    kinds::LOGICAL_ARGUMENT_EXPRESSION,
    kinds::BITWISE_ARGUMENT_EXPRESSION,
    kinds::COMPARISON_ARGUMENT_EXPRESSION,
    kinds::ADDITIVE_ARGUMENT_EXPRESSION,
    kinds::MULTIPLICATIVE_ARGUMENT_EXPRESSION,
    kinds::FORMAT_ARGUMENT_EXPRESSION,
    kinds::RANGE_ARGUMENT_EXPRESSION,
];
