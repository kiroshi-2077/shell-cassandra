//! The wrappers that run the program after their own options and nothing
//! else (`nice`, `timeout`, `taskset`, `firejail`, ...), as a table: each has
//! the options that take a value, and `timeout 5 cmd` and its like have an
//! operand before the program.

use super::sudo::SUDO_VALUES;
use super::{after_options, runs, Launch};
use crate::unit::Arg;
use crate::Shell;

/// A wrapper that runs the program after its own options.
pub(super) struct SimpleWrapper {
    /// The names it goes by.
    names: &'static [&'static str],
    /// The options that take the next argument; any other starts no value.
    values: &'static [&'static str],
    /// How many operands stand between its options and the program: the
    /// duration of `timeout`, the mask of `taskset`, the root of `chroot`.
    operands: usize,
    /// Whether cmd is left out: a Unix tool runs from a POSIX shell or from
    /// PowerShell (which runs it on Linux and macOS), never from cmd.
    unix_only: bool,
}

impl SimpleWrapper {
    /// A Unix tool with the options `values`, which take a value.
    const fn unix(names: &'static [&'static str], values: &'static [&'static str]) -> Self {
        Self {
            names,
            values,
            operands: 0,
            unix_only: true,
        }
    }

    /// The same wrapper, run from cmd too.
    const fn in_every_shell(mut self) -> Self {
        self.unix_only = false;
        self
    }

    /// The same wrapper, with `operands` words before the program.
    const fn then_operands(mut self, operands: usize) -> Self {
        self.operands = operands;
        self
    }

    /// The wrapper called `key` in a line of `shell`, if it is one of these.
    pub(super) fn named(key: &str, shell: Shell) -> Option<&'static Self> {
        SIMPLE_WRAPPERS.iter().find(|wrapper| {
            wrapper.names.contains(&key) && !(wrapper.unix_only && shell == Shell::Cmd)
        })
    }

    /// What the wrapper runs, given its `args`.
    pub(super) fn launch(&self, args: &[Arg]) -> Launch {
        runs(
            args,
            after_options(args, self.values).map(|program| program + self.operands),
        )
    }
}

/// Every wrapper of the table, one entry each. No name stands in two.
const SIMPLE_WRAPPERS: &[SimpleWrapper] = &[
    SimpleWrapper::unix(&["doas", "pkexec"], SUDO_VALUES).in_every_shell(),
    SimpleWrapper::unix(
        &["systemd-run"],
        &[
            "-u",
            "-p",
            "-E",
            "-M",
            "-H",
            "--unit",
            "--property",
            "--setenv",
            "--machine",
            "--host",
            "--description",
            "--slice",
            "--uid",
            "--gid",
            "--nice",
            "--working-directory",
            "--on-active",
            "--on-boot",
            "--on-startup",
            "--on-unit-active",
            "--on-unit-inactive",
            "--on-calendar",
            "--timer-property",
            "--path-property",
            "--socket-property",
            "--service-type",
        ],
    ),
    SimpleWrapper::unix(&["nice"], &["-n", "--adjustment"]),
    SimpleWrapper::unix(
        &["ionice"],
        &["-c", "-n", "-p", "-t", "--class", "--classdata"],
    ),
    // Git Bash's `winpty` runs the program after its options in a console of
    // its own.
    SimpleWrapper::unix(&["nohup", "builtin", "unbuffer", "setsid", "winpty"], &[]),
    SimpleWrapper::unix(
        &["timeout", "gtimeout"],
        &["-s", "-k", "--signal", "--kill-after"],
    )
    .then_operands(1),
    SimpleWrapper::unix(&["stdbuf"], &["-i", "-o", "-e"]),
    SimpleWrapper::unix(&["caffeinate"], &["-t", "-w"]),
    SimpleWrapper::unix(&["chroot"], &[]).then_operands(1),
    // `busybox rm …` runs its applet: the applet is the program. So does
    // `toybox`.
    SimpleWrapper::unix(&["busybox", "toybox"], &[]),
    SimpleWrapper::unix(&["taskset"], &["-c", "--cpu-list"]).then_operands(1),
    SimpleWrapper::unix(
        &["chrt"],
        &[
            "-T",
            "--sched-runtime",
            "-P",
            "--sched-period",
            "-D",
            "--sched-deadline",
        ],
    )
    .then_operands(1),
    SimpleWrapper::unix(&["setarch", "arch"], &[]),
    SimpleWrapper::unix(
        &["unshare"],
        &[
            "--map-user",
            "--map-group",
            "-S",
            "--setuid",
            "-G",
            "--setgid",
            "--wd",
            "--propagation",
        ],
    ),
    SimpleWrapper::unix(&["prlimit"], &[]),
    // Sandboxes and fakers that run the program after their options:
    // firejail's options are written with `=`, fakeroot's take a value apart.
    SimpleWrapper::unix(&["firejail"], &[]),
    SimpleWrapper::unix(&["fakeroot"], &["-l", "--lib", "--faked", "-s", "-i", "-b"]),
    SimpleWrapper::unix(&["xcrun"], &["--sdk", "-sdk", "--toolchain", "-toolchain"]),
    SimpleWrapper::unix(&["screen"], &["-S", "-p", "-t", "-c", "-s", "-e", "-T"]),
];
