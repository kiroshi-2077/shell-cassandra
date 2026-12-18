// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Case-file test runner for `absolute.cases` and `opened.cases`.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "test runner reads tests/cases/*.cases"
)]

#[path = "cases.rs"]
pub mod format;

use std::collections::BTreeMap;

use format::{Record, Word};
use shell_cassandra_core::{Flavour, Paths, Resolver, Spelling};

pub fn posix() -> Paths {
    Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
}

pub fn macos() -> Paths {
    Paths::new("/Users/me/dev/repo", "/Users/me", ["/Users/me/dev/repo"])
}

pub fn windows() -> Paths {
    Paths::new(
        r"C:\Users\me\dev\repo",
        r"C:\Users\me",
        [r"C:\Users\me\dev\repo"],
    )
}

pub fn check(name: &str) {
    let records = match format::read(name) {
        Ok(records) => records,
        Err(errors) => {
            assert!(errors.is_empty(), "\n{}\n", errors.join("\n"));
            return;
        }
    };
    let mut failures = Vec::new();
    for record in records {
        if let Err(why) = check_record(&record) {
            failures.push(format!("{}: {why}", record.at));
        }
    }
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

fn check_record(record: &Record) -> Result<(), String> {
    let Some(text) = record.text.as_deref() else {
        return Ok(());
    };
    let mut words = record.words.iter();
    let Some(Word::Bare(head)) = words.next() else {
        return Err("missing flavour".to_string());
    };
    let (flavour_name, machine) = head
        .split_once('@')
        .map_or((head.as_str(), None), |(f, m)| (f, Some(m)));
    let flavour = match flavour_name {
        "posix" => Flavour::Posix,
        "windows" => Flavour::Windows,
        other => return Err(format!("unknown flavour {other}")),
    };
    let paths = match machine {
        Some("posix") => posix(),
        Some("macos") => macos(),
        Some("windows") => windows(),
        None if flavour == Flavour::Posix => posix(),
        None => windows(),
        Some(other) => return Err(format!("unknown paths {other}")),
    };
    let mut home = false;
    let mut expect = BTreeMap::new();
    for word in words {
        match word {
            Word::Bare(flag) if flag == "home" => home = true,
            Word::Field(key, value) if matches!(key.as_str(), "absolute" | "opened") => {
                expect.insert(key.as_str(), value.clone());
            }
            other => return Err(format!("unsupported token {other:?}")),
        }
    }
    let spelling = if home {
        Spelling::Home(text)
    } else {
        Spelling::Plain(text)
    };
    let resolver = Resolver::new(&paths);
    for (ask, want) in expect {
        let got = match ask {
            "absolute" => resolver
                .absolute(spelling, flavour)
                .map_or_else(|| "none".to_string(), |p| p.to_string_lossy().into_owned()),
            "opened" => resolver
                .opened(spelling, flavour)
                .map_or_else(|| "none".to_string(), |p| p.to_string_lossy().into_owned()),
            other => return Err(format!("unexpected ask {other}")),
        };
        if got != want {
            return Err(format!("{ask} for `{text}`: want `{want}`, got `{got}`"));
        }
    }
    Ok(())
}
