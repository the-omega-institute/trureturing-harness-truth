#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verifier::external)]
mod io;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Report,
    Profile,
    Clean,
    Make,
    Issue,
    Exit(i32),
}

use Step::*;

// Every publication is bound to a Report generation and the selected readers.
// A cold build still has a base path, even when there is no predecessor.
#[cfg_attr(verus_keep_ghost, verus_spec(step => ensures
    step == if assembler && inspector && inventory && base { Report } else { Exit(1) }
))]
fn first(assembler: bool, inspector: bool, inventory: bool, base: bool) -> Step {
    if assembler && inspector && inventory && base {
        Report
    } else {
        Exit(1)
    }
}

// A missing profile or a modified Scribe input must stop the job before Make.
#[cfg_attr(verus_keep_ghost, verus_spec(next => ensures
    code != 0 ==> next == Exit(code),
    code == 0 ==> next == match step {
        Report => Profile,
        Profile => if ready { Clean } else { Exit(1) },
        Clean => if ready { Make } else { Exit(1) },
        Make => Issue,
        Issue => Exit(0),
        Exit(status) => Exit(status),
    },
))]
fn advance(step: Step, code: i32, ready: bool) -> Step {
    if code != 0 {
        return Exit(code);
    }
    match step {
        Report => Profile,
        Profile if !ready => Exit(1),
        Clean if !ready => Exit(1),
        Profile => Clean,
        Clean => Make,
        Make => Issue,
        Issue => Exit(0),
        Exit(status) => Exit(status),
    }
}

#[cfg_attr(verus_keep_ghost, verifier::external)]
// verus-boundary 1bb2155fe8c3b357b38c36474477d6938627e1dcaeb880b4a2b2d2643bcb7d08 Report operating system errors and return the driver status to the caller.
fn main() {
    std::process::exit(io::run().unwrap_or_else(|error| {
        eprintln!("Truth build: {error}");
        1
    }));
}
