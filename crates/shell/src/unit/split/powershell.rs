//! What the walk knows of a PowerShell line: its location stacks, aliases,
//! default parameter values and drives.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::unit::split::LocationStacks;

/// What the walk knows of a PowerShell line: its location stacks, aliases,
/// default parameter values and drives.
#[derive(Debug, Default)]
pub(crate) struct PowerShellState {
    /// The folders PowerShell's `Push-Location` saved (see [`LocationStacks`]).
    pub(in crate::unit) stacks: LocationStacks,
    /// How many times the line has saved or taken a folder of a location
    /// stack, or picked the stack: an action that runs later and does
    /// either leaves every stack unknown.
    pub(in crate::unit) stack_steps: usize,
    /// The aliases and functions a PowerShell line sets, which a command of
    /// that name may run (see [`crate::powershell::Aliases`]).
    pub(crate) aliases: crate::powershell::Aliases,
    /// The default parameter values of the PowerShell session the walk is
    /// in (see [`crate::powershell::Defaults`]): text `Invoke-Expression`
    /// runs in the same session takes them, and adds its own, while a script
    /// a new process runs (`powershell -c`) starts with none.
    pub(crate) defaults: crate::powershell::Defaults,
    /// Whether the line sets `$PSDefaultParameterValues`, or may: by an
    /// assignment to it or to one of its entries, an entry added by its
    /// method (`.Add(key, value)`), or a cmdlet that sets a variable by its
    /// name (`Set-Variable PSDefaultParameterValues @{…}`). A cmdlet it runs
    /// may then take a parameter the line does not write for it
    /// (`'Stop-EC2Instance:Terminate'`).
    pub(crate) sets_defaults: bool,
    /// Whether the line makes a PowerShell drive (`New-PSDrive`, `ndr`,
    /// `mount`) anywhere, before or after a `cd` in its text: a single letter
    /// in a `cd` may be one of another provider, not a disk.
    pub(in crate::unit) psdrive: bool,
    /// The drives the line makes with `New-PSDrive`, for the paths on them.
    pub(crate) drives: Vec<crate::path::Made>,
    /// The characters a backtick `u{…}` made in a PowerShell string that are
    /// a space that is not an ASCII one, a dash or a typographic quote: as a
    /// path or an argument each is the text it holds, but a script that holds
    /// one is not. Noted while a string is read, which only borrows the
    /// walker.
    pub(in crate::unit) splitting: RefCell<Vec<char>>,
    /// The PowerShell double-quoted strings whose expansions are only known
    /// when they run, by their source, with the text each holds where every
    /// expansion stands as `${}` (see [`Split::template`]). `None` for a
    /// string that holds a `$` or a backtick that is no expansion, which a
    /// reader of the text would take for one. Noted while a string is read,
    /// as `splitting` is.
    pub(in crate::unit) templates: RefCell<HashMap<String, Option<(String, bool)>>>,
}
