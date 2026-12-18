//! Focused tests for the shared temporary-directory helper (review F01).
//!
//! Every collision is modelled inside a parent directory created by the test
//! itself. The pre-existing entries are synthetic data owned by that test.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "these tests create synthetic fixture entries and fail by panicking"
)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::rc::Rc;

use common::{TempDir, TEMP_DIR_ATTEMPTS};

fn write(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).expect("write fixture file");
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    fs::metadata(path)
        .expect("fixture metadata")
        .permissions()
        .mode()
        & 0o7777
}

#[cfg(not(unix))]
fn mode(path: &Path) -> u32 {
    u32::from(
        fs::metadata(path)
            .expect("fixture metadata")
            .permissions()
            .readonly(),
    )
}

#[cfg(unix)]
fn set_mode(path: &Path, bits: u32) {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(bits)).expect("set fixture mode");
}

fn collision_entries(collision: &Path) -> Vec<(Vec<u8>, u32)> {
    ["unrelated", "sentinel.txt"]
        .iter()
        .map(|name| {
            let path = collision.join(name);
            (fs::read(&path).expect("read colliding entry"), mode(&path))
        })
        .collect()
}

#[test]
fn a_preferred_name_collision_is_untouched_and_a_fresh_name_is_used() {
    let parent = TempDir::new("f01-collision");
    let collision = parent.path().join("preferred");
    fs::create_dir(&collision).expect("pre-existing directory");
    write(&collision.join("unrelated"), b"unrelated bytes");
    write(&collision.join("sentinel.txt"), b"pre-existing sentinel");
    let parent_file = parent.path().join("unrelated");
    write(&parent_file, b"parent bytes");
    #[cfg(unix)]
    {
        set_mode(&collision.join("unrelated"), 0o640);
        set_mode(&collision.join("sentinel.txt"), 0o600);
        set_mode(&collision, 0o750);
    }
    let directory_mode = mode(&collision);
    let before = collision_entries(&collision);

    let fresh = TempDir::create_in(parent.path(), "preferred").expect("fallback name");
    assert_eq!(fresh.path(), parent.path().join("preferred-1"));
    assert!(fresh.path().is_dir());
    let fresh_path = fresh.path().to_path_buf();

    // While the fresh directory exists, the colliding entries are unchanged.
    assert_eq!(collision_entries(&collision), before);
    assert_eq!(mode(&collision), directory_mode);

    drop(fresh);
    assert!(!fresh_path.exists(), "the fresh directory was not cleaned");
    assert!(collision.is_dir(), "the colliding directory was removed");
    assert_eq!(collision_entries(&collision), before);
    assert_eq!(mode(&collision), directory_mode);
    assert_eq!(
        fs::read(&parent_file).expect("read parent file"),
        b"parent bytes"
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_at_the_preferred_name_is_neither_followed_nor_removed() {
    use std::os::unix::fs::symlink;

    let parent = TempDir::new("f01-symlink-parent");
    let target = TempDir::new("f01-symlink-target");
    write(&target.path().join("sentinel.txt"), b"target sentinel");
    let target_mode = mode(target.path());
    let sentinel_mode = mode(&target.path().join("sentinel.txt"));
    let link = parent.path().join("preferred");
    symlink(target.path(), &link).expect("create collision symlink");

    let fresh = TempDir::create_in(parent.path(), "preferred").expect("fallback name");
    assert_eq!(fresh.path(), parent.path().join("preferred-1"));
    assert_ne!(fresh.path(), link.as_path());
    write(&fresh.path().join("fresh.txt"), b"new directory only");
    let fresh_path = fresh.path().to_path_buf();
    drop(fresh);

    assert!(!fresh_path.exists(), "the fresh directory was not cleaned");
    assert!(
        fs::symlink_metadata(&link)
            .expect("symlink metadata")
            .file_type()
            .is_symlink(),
        "the colliding symlink was removed"
    );
    assert_eq!(fs::read_link(&link).expect("read symlink"), target.path());
    assert_eq!(
        fs::read(target.path().join("sentinel.txt")).expect("read target sentinel"),
        b"target sentinel"
    );
    assert_eq!(mode(&target.path().join("sentinel.txt")), sentinel_mode);
    assert_eq!(mode(target.path()), target_mode);
    assert_eq!(
        fs::read_dir(target.path())
            .expect("read target directory")
            .count(),
        1,
        "a write went through the colliding symlink"
    );
}

#[test]
fn a_directory_created_before_an_early_return_is_cleaned_up() {
    let parent = TempDir::new("f01-unwind");
    let observed = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&observed);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let directory = TempDir::create_in(parent.path(), "early").expect("create directory");
        write(&directory.path().join("file.txt"), b"data");
        *slot.borrow_mut() = Some(directory.path().to_path_buf());
        panic!("simulated early test return");
    }));
    assert!(result.is_err(), "the simulated early return did not unwind");
    let path = observed
        .borrow()
        .clone()
        .expect("the created path was recorded");
    assert!(
        !path.exists(),
        "the directory created before unwinding was not cleaned up"
    );
}

#[test]
fn collision_retries_are_bounded_and_leave_every_taken_name_alone() {
    let parent = TempDir::new("f01-exhaust");
    let names: Vec<String> = (0..TEMP_DIR_ATTEMPTS)
        .map(|attempt| {
            if attempt == 0 {
                "taken".to_owned()
            } else {
                format!("taken-{attempt}")
            }
        })
        .collect();
    for name in &names {
        fs::create_dir(parent.path().join(name)).expect("occupy candidate name");
    }

    let error =
        TempDir::create_in(parent.path(), "taken").expect_err("all candidate names are taken");
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    for name in &names {
        assert!(
            parent.path().join(name).is_dir(),
            "taken candidate {name} was removed"
        );
    }
}

#[test]
fn a_non_collision_creation_error_is_returned_without_cleanup() {
    let parent = TempDir::new("f01-errors");
    let missing = parent.path().join("missing");
    let error =
        TempDir::create_in(&missing, "preferred").expect_err("the parent directory does not exist");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!missing.exists());
}

#[test]
fn parallel_and_repeated_creation_yield_distinct_directories() {
    let handles: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                (0..8)
                    .map(|_| TempDir::new("f01-parallel"))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let directories: Vec<TempDir> = handles
        .into_iter()
        .flat_map(|handle| handle.join().expect("join creator thread"))
        .collect();
    let paths: BTreeSet<_> = directories
        .iter()
        .map(|directory| directory.path().to_path_buf())
        .collect();
    assert_eq!(paths.len(), directories.len(), "duplicate directory path");
    assert!(paths.iter().all(|path| path.is_dir()));
    drop(directories);
    for path in &paths {
        assert!(
            !path.exists(),
            "leaked temporary directory {}",
            path.display()
        );
    }
}

#[test]
fn concurrent_creators_with_one_preferred_name_get_distinct_directories() {
    let parent = TempDir::new("f01-same-name");
    let handles: Vec<_> = (0..16)
        .map(|_| {
            let root = parent.path().to_path_buf();
            std::thread::spawn(move || TempDir::create_in(&root, "shared").expect("create"))
        })
        .collect();
    let directories: Vec<TempDir> = handles
        .into_iter()
        .map(|handle| handle.join().expect("join creator thread"))
        .collect();
    let paths: BTreeSet<_> = directories
        .iter()
        .map(|directory| directory.path().to_path_buf())
        .collect();
    assert_eq!(
        paths.len(),
        directories.len(),
        "concurrent creators reused a preferred name"
    );
    assert!(paths.iter().all(|path| path.is_dir()));
    drop(directories);
    for path in &paths {
        assert!(
            !path.exists(),
            "leaked temporary directory {}",
            path.display()
        );
    }
}
