#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

// An optional suffix is either absent or a canonical decimal part >= 2.
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (digits.len() > 0 && digits@[0] != 48 &&
       (digits.len() != 1 || digits@[0] >= 50) &&
       forall|i:int| 0 <= i < digits.len() ==> 48 <= #[trigger] digits@[i] <= 57)
))]
pub fn part(digits: &[u8]) -> bool {
    if digits.is_empty() || digits[0] == b'0' || (digits.len() == 1 && digits[0] < b'2') {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= digits.len(),
          forall|j:int| 0 <= j < i ==> 48 <= #[trigger] digits@[j] <= 57,
        decreases digits.len()-i,
    ))]
    while i < digits.len() {
        if digits[i] < b'0' || digits[i] > b'9' {
            return false;
        }
        i += 1;
    }
    true
}

// Module names are used as ZIP basenames. No empty segments or path separators.
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (name.len() > 0 &&
       forall|i:int| 0 <= i < name.len() ==> (
          #[trigger] name@[i] != 0 && name@[i] != 47 && name@[i] != 92 &&
          (name@[i] == 46 ==> (0 < i && i+1 < name.len() && name@[i-1] != 46))))
))]
pub fn module_name(name: &[u8]) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= name.len(),
          forall|j:int| 0 <= j < i ==> (
             #[trigger] name@[j] != 0 && name@[j] != 47 && name@[j] != 92 &&
             (name@[j] == 46 ==> (0 < j && j+1 < name.len() && name@[j-1] != 46))),
        decreases name.len()-i,
    ))]
    while i < name.len() {
        if name[i] == 0
            || name[i] == b'/'
            || name[i] == b'\\'
            || (name[i] == b'.' && (i == 0 || i + 1 == name.len() || name[i - 1] == b'.'))
        {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (schema && kind && source && version && compiler && count > 0)
))]
pub fn index(
    schema: bool,
    kind: bool,
    source: bool,
    version: bool,
    compiler: bool,
    count: usize,
) -> bool {
    schema && kind && source && version && compiler && count > 0
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (version && kind && matches_key && suffix && basename)
))]
pub fn shard(version: bool, kind: bool, matches_key: bool, suffix: bool, basename: bool) -> bool {
    version && kind && matches_key && suffix && basename
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (owner && key && name && !seen)
))]
pub fn member(owner: bool, key: bool, name: bool, seen: bool) -> bool {
    owner && key && name && !seen
}

// The reader appends one observation for each target in the authoritative index.
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (forall|i:int| 0 <= i < found.len() ==> #[trigger] found@[i])
))]
pub fn complete(found: &[bool]) -> bool {
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i<=found.len(), forall|j:int| 0<=j<i ==> #[trigger] found@[j],
        decreases found.len()-i,
    ))]
    while i < found.len() {
        if !found[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[derive(PartialEq, Eq, Debug)]
pub enum Copy {
    Ignore,
    Extract,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(a => ensures
    (a == Copy::Ignore) == !wanted,
    (a == Copy::Extract) == (wanted && regular && !seen),
    (a == Copy::Reject) == (wanted && (!regular || seen))
))]
pub fn select(wanted: bool, regular: bool, seen: bool) -> Copy {
    if !wanted {
        Copy::Ignore
    } else if regular && !seen {
        Copy::Extract
    } else {
        Copy::Reject
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (target && matching_key)
))]
pub fn reusable(target: bool, matching_key: bool) -> bool {
    target && matching_key
}

#[derive(PartialEq, Eq, Debug)]
pub enum Download {
    Accept,
    Cold,
    Reject,
}
#[cfg_attr(verus_keep_ghost, verus_spec(a => ensures
    (a == Download::Accept) == success,
    (a == Download::Cold) == (!success && optional && http_error && missing),
    (a == Download::Reject) == (!success && !(optional && http_error && missing))
))]
pub fn downloaded(success: bool, optional: bool, http_error: bool, missing: bool) -> Download {
    if success {
        Download::Accept
    } else if optional && http_error && missing {
        Download::Cold
    } else {
        Download::Reject
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (directory && version && pinned)
))]
pub fn codec(directory: bool, version: bool, pinned: bool) -> bool {
    directory && version && pinned
}

#[derive(PartialEq, Eq, Debug)]
pub enum Base {
    Cold,
    Bundle,
    Compare,
    Reuse,
    Reject,
}

// Stop before any further I/O on a cold predecessor. An inconsistent
// coordinate is a failed publication even when the report is incompatible.
#[cfg_attr(verus_keep_ghost, verus_spec(a => ensures
    (a == Base::Bundle) == (same && complete.is_none()),
    (a == Base::Compare) == (same && complete == Some(true) && record.is_none()),
    (a == Base::Reject) == (same && complete == Some(true) && record == Some(false)),
    (a == Base::Reuse) == (same && complete == Some(true) && record == Some(true) && encoding),
    (a == Base::Cold) == (!same || complete == Some(false) ||
       (complete == Some(true) && record == Some(true) && !encoding))
))]
pub fn base(same: bool, complete: Option<bool>, record: Option<bool>, encoding: bool) -> Base {
    match (same, complete, record, encoding) {
        (false, _, _, _) | (_, Some(false), _, _) => Base::Cold,
        (_, None, _, _) => Base::Bundle,
        (_, _, None, _) => Base::Compare,
        (_, _, Some(false), _) => Base::Reject,
        (_, _, Some(true), true) => Base::Reuse,
        _ => Base::Cold,
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (current && declared)
))]
pub fn pinned(current: bool, declared: bool) -> bool {
    current && declared
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (size == expected && digest)
))]
pub fn measured(size: u64, expected: u64, digest: bool) -> bool {
    size == expected && digest
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == !reused
))]
pub fn changed(reused: bool) -> bool {
    !reused
}

// Only a compatible Report base reaches this decision. Blueprint reuse
// depends on producer identity even if no Report rows were reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tree {
    Skip,
    Probe,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Tree::Reject) == (!valid_source || !valid_pin),
    (r == Tree::Probe) == (valid_source && valid_pin && same),
    (r == Tree::Skip) == (valid_source && valid_pin && !same),
))]
pub fn tree(valid_source: bool, valid_pin: bool, same: bool) -> Tree {
    if !valid_source || !valid_pin {
        Tree::Reject
    } else if same {
        Tree::Probe
    } else {
        Tree::Skip
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    Ready,
    Fetch,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Probe::Ready) == (code == Some(0i32)),
    (r == Probe::Fetch) == (!fetched && (code == Some(1i32) || code == Some(128i32))),
    (r == Probe::Reject) == (code != Some(0i32) && (fetched || (code != Some(1i32) && code != Some(128i32)))),
))]
pub fn probe(code: Option<i32>, fetched: bool) -> Probe {
    if code == Some(0) {
        Probe::Ready
    } else if !fetched && (code == Some(1) || code == Some(128)) {
        Probe::Fetch
    } else {
        Probe::Reject
    }
}
