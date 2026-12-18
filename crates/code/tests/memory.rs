// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The costliest shapes at the length limit, read within 256 MB of peak
//! memory (the bar `MAX_LEN` was chosen for, with a quarter of a second and
//! no stack abort on a thread of 1 MiB). The workspace forbids `unsafe`, so
//! no counting allocator is written here; the peak is the process's own
//! high-water mark of resident memory, which the kernel keeps for everything
//! it holds, tree-sitter's allocations too: `VmHWM` of `/proc/self/status`,
//! where the system has one (Linux, where CI runs `just timing`). Where it
//! has none the test says so and passes: the counts that hold what takes the
//! memory are in `parse_budget.rs` (`names`) and `argument_lists.rs`, which
//! run in every build.
//!
//! `VmHWM` is the peak of the whole process, so before each shape the test
//! writes `5` to `/proc/self/clear_refs`, which resets it to the memory held
//! then: each row is the peak of its own shape. Where that write is refused,
//! each row is an upper bound (the peak of every shape so far).
//!
//! A shape that took 546 MB (a long name read thousands of times, each read
//! a copy of the name) or 1.1 GB (128 lists that each held every word of a
//! call) fails here; held by the budget they take some 40 MB.

#![allow(
    clippy::disallowed_methods,
    reason = "the reader keeps no file; only this test reads the peak of its own process's memory"
)]

mod common;

/// The most memory, in kilobytes, the readings may bring the process to.
const MOST_KB: usize = 256 * 1000;

/// The kilobytes of the peak the text of `/proc/self/status` says.
fn peak_kb(status: &str) -> Option<usize> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.trim().strip_suffix("kB"))
        .and_then(|number| number.trim().parse().ok())
}

#[test]
fn peak_kb_reads_the_line_the_kernel_writes() {
    let status = "Name:\tmemory\nVmPeak:\t  900000 kB\nVmHWM:\t   12345 kB\nVmRSS:\t   10000 kB\n";
    assert_eq!(peak_kb(status), Some(12_345));
    assert_eq!(peak_kb("Name:\tmemory\n"), None);
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "memory: `just timing` runs it in an optimized build"
)]
#[allow(
    clippy::disallowed_types,
    reason = "the readings run on a thread of 1 MiB, as a caller's may"
)]
#[allow(
    clippy::disallowed_macros,
    reason = "a memory test prints each row's peak, for the timing job's log"
)]
fn the_costliest_shapes_at_the_length_limit_stay_within_256_mb() {
    use shell_cassandra_code::{read, understand, MAX_LEN};
    let Some(before) = std::fs::read_to_string("/proc/self/status")
        .ok()
        .as_deref()
        .and_then(peak_kb)
    else {
        println!("memory: skipped, this system has no /proc/self/status");
        return;
    };
    let mut shapes = common::shapes::costly(MAX_LEN);
    // The shapes the reader's own tests read at the limit: brackets nested to
    // the most the scan lets through, line after line (180 MB at the limit
    // before names were held to a bound), and a long name read many times
    // with a plain statement between.
    let nested = format!("x = {}a{}\n", "(".repeat(399), ")".repeat(399));
    for language in [
        shell_cassandra_code::Language::Python,
        shell_cassandra_code::Language::JavaScript,
    ] {
        shapes.push((
            "brackets nested deep, line after line".to_string(),
            language,
            common::shapes::fit("", &nested, "", MAX_LEN),
        ));
    }
    // Perl: the shapes its scanner reads by walking back or to the end.
    for (what, head, unit) in [
        ("`=` in a call, on one line", "", "foo(1) = 3; "),
        ("`=` in a call, line after line", "", "foo(1) = 3;\n"),
        ("a heredoc's body", "print <<A;\n", "plain text\n"),
        ("a pod that never ends", "=pod\n", "plain text\n"),
        ("plain calls", "", "foo(1, 2);\n"),
    ] {
        shapes.push((
            what.to_string(),
            shell_cassandra_code::Language::Perl,
            common::shapes::fit(head, unit, "", MAX_LEN),
        ));
    }
    shapes.push((
        "a long name read many times, with a plain statement between".to_string(),
        shell_cassandra_code::Language::JavaScript,
        common::shapes::fit(
            &format!("x = {}\n", "a".repeat(MAX_LEN / 2)),
            "x=1;x;",
            "",
            MAX_LEN,
        ),
    ));
    for (what, language, code) in shapes {
        let at = format!("{what}, {language:?}, {} bytes", code.len());
        // Reset the peak to what the process holds now (Linux, `5`).
        let _ = std::fs::write("/proc/self/clear_refs", "5");
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let _ = read(language, &code);
                let _ = understand(language, &code);
            })
            .unwrap()
            .join()
            .unwrap();
        let peak = std::fs::read_to_string("/proc/self/status")
            .ok()
            .as_deref()
            .and_then(peak_kb)
            .unwrap_or(before);
        println!(
            "memory: {:5.1}% {peak} kB of {MOST_KB} kB: {at}",
            f64::from(u32::try_from(peak).unwrap_or(u32::MAX)) * 100.0
                / f64::from(u32::try_from(MOST_KB).unwrap_or(u32::MAX))
        );
        assert!(peak <= MOST_KB, "{at}: peak {peak} kB");
    }
}
