//! The names of the automatic variables, the cmdlets that set variables and
//! the stores they write to.

/// The variables PowerShell sets itself, or that hold the session's state:
/// what the line assigns to them may not be what they hold when used.
pub(super) const AUTOMATIC: [&str; 44] = [
    "_",
    "$",
    "?",
    "^",
    "args",
    "consolefilename",
    "enabledexperimentalfeatures",
    "error",
    "event",
    "eventargs",
    "eventsubscriber",
    "executioncontext",
    "false",
    "foreach",
    "home",
    "host",
    "input",
    "iscoreclr",
    "islinux",
    "ismacos",
    "iswindows",
    "lastexitcode",
    "matches",
    "myinvocation",
    "nestedpromptlevel",
    "null",
    "pid",
    "profile",
    "psboundparameters",
    "pscmdlet",
    "pscommandpath",
    "psculture",
    "psdebugcontext",
    "psdefaultparametervalues",
    "pshome",
    "psitem",
    "psscriptroot",
    "pssenderinfo",
    "psuiculture",
    "psversiontable",
    "pwd",
    "sender",
    "shellid",
    "this",
];

/// The commands that set a variable by its name, or run text as code that
/// may set one, or give a command another name (`Set-Alias x Set-Variable`):
/// on a line with one, no variable is read.
pub(super) const SETTERS: [&str; 20] = [
    "set-variable",
    "set",
    "sv",
    "new-variable",
    "nv",
    "clear-variable",
    "clv",
    "remove-variable",
    "rv",
    "get-variable",
    "gv",
    "invoke-expression",
    "set-alias",
    "new-alias",
    "import-alias",
    "remove-alias",
    "new-psdrive",
    // `Tee-Object -Variable sb`, `tee -var sb`.
    "tee-object",
    // `-BindingVariable sb`.
    "import-localizeddata",
    // Changes a list it is given in place.
    "update-list",
];

/// The cmdlets that change an item or its content, on any drive: on the
/// `Variable:` drive they set a variable (`Set-Item Variable:sb $x`,
/// `Rename-Item Variable:x sb`). One whose path is not written out, or is
/// piped to it, may name that drive.
pub(super) const ITEM_SETTERS: [&str; 7] = [
    "set-item",
    "new-item",
    "rename-item",
    "copy-item",
    "move-item",
    "set-content",
    "add-content",
];

/// The members that set a variable by its name or reach the variables of a
/// scope (`$ExecutionContext.SessionState.PSVariable.Set('sb', $x)`,
/// `(Get-PSCallStack)[0].GetFrameVariables()`,
/// `$Host.Runspace.SessionStateProxy.SetVariable('sb', $x)`), or set the
/// value of what holds one (`(Get-Variable sb).set_Value($x)`, and by
/// reflection `SetValue`): on a line that names one, no variable is read.
/// So does a line that sets a member named `Value`.
pub(super) const VARIABLE_MEMBERS: [&str; 5] = [
    "psvariable",
    "getframevariables",
    "setvariable",
    "set_value",
    "setvalue",
];

/// The members that lead to the state of the session from wherever they are
/// reached (`$ExecutionContext.InvokeCommand`, `$PSCmdlet.SessionState`,
/// `$Host.Runspace.SessionStateProxy`): its hooks, variables and commands.
pub(super) const SESSION_MEMBERS: [&str; 3] =
    ["invokecommand", "sessionstate", "sessionstateproxy"];

/// The common parameters that store a command's output or errors in a
/// variable they name (`-OutVariable sb`), with their aliases.
pub(super) const STORES: [&str; 5] = [
    "outvariable",
    "errorvariable",
    "warningvariable",
    "informationvariable",
    "pipelinevariable",
];
pub(super) const STORE_ALIASES: [&str; 5] = ["ov", "ev", "wv", "iv", "pv"];

/// How deep a value is read for text and blocks: a table in a table in a
/// list. A deeper one is only known when it runs.
pub(super) const MAX_DEPTH: usize = 16;

/// How many entries a table written out may have for a splat of it to bind
/// them (see [`table`]): a splat that binds parameters holds a handful, and
/// a line that splats a big table many times must not bind each entry each
/// time.
pub(super) const MAX_SPLATTED: usize = 16;
