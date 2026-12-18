// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Minimal option tables and helpers shared by download/fetch operand extractors.

use crate::unit::{option_values, Arg, Unit};
use crate::Shell;

/// `curl`'s short options that take a value.
pub(crate) const CURL_VALUES: &str = "AbcCDeEKmoPQrtuUwxXyYz";

/// `wget`'s short options that take a value.
pub(crate) const WGET_VALUES: &str = "oOaAiBTtwQPUDIlReX";

/// The program a bare `curl` or `wget` in PowerShell may be besides
/// `Invoke-WebRequest`, whose alias it is in Windows PowerShell.
pub(crate) fn native_web(unit: &Unit, key: &str) -> Option<&'static str> {
    if unit.shell != Shell::PowerShell || key != "invoke-webrequest" {
        return None;
    }
    match crate::unit::key(unit.program.known()?, Shell::Cmd).as_str() {
        "curl" => Some("curl"),
        "wget" => Some("wget"),
        _ => None,
    }
}

/// The wgetrc commands `wget -e` (`--execute`) runs: normalized name and value after `=`.
pub(crate) fn wget_commands(args: &[Arg]) -> Vec<(String, String)> {
    let args = &crate::detect::transfers::expanded("wget", args);
    option_values(args, "e", &["execute"], WGET_VALUES)
        .iter()
        .filter_map(Arg::known)
        .map(|command| {
            let (name, value) = command.split_once('=').unwrap_or((command, ""));
            let name: String = name
                .chars()
                .filter(|c| !matches!(c, '_' | '-') && !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            (name, value.trim().to_string())
        })
        .collect()
}
