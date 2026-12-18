// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! `Resolver::is_own_name`: whether a name is the user whose home directory
//! the caller gave, without regard to case on a Mac and on Windows only.

mod common;

use common::cases::{macos, posix, windows};
use shell_cassandra_core::{Paths, Resolver};

fn own(paths: &Paths, name: &str) -> bool {
    Resolver::new(paths).is_own_name(name)
}

#[test]
fn a_name_is_the_users_when_it_is_the_name_of_the_home_directory() {
    assert!(own(&posix(), "me"));
    assert!(!own(&posix(), "ME"));
    assert!(!own(&posix(), "you"));
    assert!(!own(&posix(), ""));
    assert!(own(&macos(), "me"));
    assert!(own(&macos(), "ME"));
    assert!(!own(&macos(), "you"));
    assert!(own(&windows(), "me"));
    assert!(own(&windows(), "ME"));
    assert!(!own(&windows(), "you"));
}

#[test]
fn a_home_with_no_name_is_nobody() {
    let root = Paths::new("/x", "/", ["/x"]);
    assert!(!own(&root, "me"));
    assert!(!own(&root, ""));
}
