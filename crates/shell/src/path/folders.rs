// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Tilde user-home expansion (`~alice/path`) spelling helper.

use super::stack_name;

/// `~alice/.ssh/id_rsa` as the paths it can be (`/home/alice`, `/Users/alice`,
/// `/root`, `/var/root`, or `C:\Users\alice` on Windows). `None` for any other
/// word or a bash directory stack entry (`~-`, `~+1`).
pub(crate) fn user_homes(text: &str, windows: bool) -> Option<Vec<String>> {
    let user = text.strip_prefix('~')?;
    let (name, rest) = user.split_once('/').unwrap_or((user, ""));
    if name.is_empty()
        || stack_name(name)
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    {
        return None;
    }
    let folders = if windows {
        vec![format!("C:\\Users\\{name}")]
    } else {
        let mut folders = vec![format!("/home/{name}"), format!("/Users/{name}")];
        if name == "root" {
            folders.extend(["/root".to_string(), "/var/root".to_string()]);
        }
        folders
    };
    Some(
        folders
            .into_iter()
            .map(|folder| format!("{folder}/{rest}"))
            .collect(),
    )
}
