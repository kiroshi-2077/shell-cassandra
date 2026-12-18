//! What the walk knows of cmd: the drive it is on and whether command
//! extensions are on.

/// What the walk knows of cmd: the drive it is on and whether command
/// extensions are on.
#[derive(Debug, Default)]
pub(crate) struct CmdState {
    /// In cmd, the drive the line is on, upper case: where it started, then
    /// where a drive switch, `cd /d` or `pushd` took it. `None` when it is
    /// on no drive or is only known when it runs.
    pub(in crate::unit) current: Option<char>,
    /// Whether `drive` is only a guess: the move that put the line there
    /// (`cd /d`, `pushd`, `D:`) may not have run.
    pub(in crate::unit) guess: bool,
    /// The drive the home directory is on.
    pub(in crate::unit) home: Option<char>,
    /// Whether the line may start a cmd that has command extensions off
    /// (`cmd /e:off`), where the variables cmd defines itself are not
    /// defined.
    pub(crate) extensions_off: bool,
}
