//! Decisions for the source-bound Report stream, shared by Rust and Verus.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    Reuse,
    Changed,
    Reject,
}

// Process the sorted inventory once. A requested row skipped by this cursor
// can never be supplied by a later name. Do not open a ZIP for reused rows.
#[cfg_attr(verus_keep_ghost, verus_spec(step => ensures
    (step == Row::Reuse) == (valid && increasing && equal && !behind),
    (step == Row::Changed) == (valid && increasing && !equal && !behind),
    (step == Row::Reject) == (!valid || !increasing || behind)
))]
pub fn next(valid: bool, increasing: bool, equal: bool, behind: bool) -> Row {
    if !valid || !increasing || behind {
        Row::Reject
    } else if equal {
        Row::Reuse
    } else {
        Row::Changed
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (total > 0 && used == requested && used <= total)
))]
pub fn plan(total: usize, used: usize, requested: usize) -> bool {
    total > 0 && used == requested && used <= total
}

// A name-indexed ZIP reader can hide duplicate central-directory entries.
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (count == 3 && unique == 3 && exact && !encrypted &&
        (kind == 0 || kind == 32768))
))]
pub fn member(count: u16, unique: usize, exact: bool, encrypted: bool, kind: u32) -> bool {
    count == 3 && unique == 3 && exact && !encrypted && (kind == 0 || kind == 32768)
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (kind && owner && named && fresh)
))]
pub fn input(kind: bool, owner: bool, named: bool, fresh: bool) -> bool {
    kind && owner && named && fresh
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (schema && single && identity && origin && projection && hashes && entries)
))]
pub fn admitted(
    schema: bool,
    single: bool,
    identity: bool,
    origin: bool,
    projection: bool,
    hashes: bool,
    entries: bool,
) -> bool {
    schema && single && identity && origin && projection && hashes && entries
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (sent && success && installed)
))]
pub fn finished(sent: bool, success: bool, installed: bool) -> bool {
    sent && success && installed
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (actual == declared && (gap == Some(0) || (gap == Some(76) && zip64)))
))]
pub fn directory(actual: u64, declared: u64, gap: Option<u64>, zip64: bool) -> bool {
    actual == declared && (gap == Some(0) || (gap == Some(76) && zip64))
}
