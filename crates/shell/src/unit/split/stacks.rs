//! PowerShell's location stacks, as the line leaves them.

use crate::unit::locations::Dir;

/// PowerShell's location stacks as the line leaves them: `Push-Location`
/// saves where the line is on a stack, and `Pop-Location` goes back to the
/// last folder saved there. Only a step the line is certain to take, in
/// order, is kept: one in a branch, a loop, a function body, the right side
/// of `&&` or `||`, an action that runs later or behind a wrapper may or may
/// not run, or run again, so after it every stack holds what is only known
/// when it runs. A stack the line did not fill held what the session had
/// before the line, which the line does not show.
#[derive(Debug, Clone, Default)]
pub(crate) struct LocationStacks {
    /// Each stack the line saved a folder on, by name in lower case, with
    /// the folders saved, the last on top.
    pub(super) stacks: Vec<(String, Vec<Saved>)>,
    /// The stack `Push-Location` and `Pop-Location` use when not given one,
    /// which `Set-Location -StackName` picks.
    pub(super) default: Stack,
    /// Whether a step the line may or may not have taken came before: no
    /// stack can be read then.
    pub(super) lost: bool,
}

/// The stack the location cmdlets use when not given one.
#[derive(Debug, Clone, Default)]
pub(crate) enum Stack {
    /// The session's own, named `default`.
    #[default]
    Session,
    /// One the line picked, by name in lower case.
    Named(String),
    /// One only known when it runs.
    Unknown,
}

/// Where the line was when `Push-Location` saved it, which a `Pop-Location`
/// goes back to.
#[derive(Debug, Clone)]
pub(crate) struct Saved {
    pub(super) dir: Dir,
    pub(super) dir_code: bool,
    pub(super) elsewhere: Vec<Dir>,
    pub(super) stayed: Vec<Dir>,
}
