#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
mod network;
#[cfg(not(verus_keep_ghost))]
mod reader;
#[cfg(test)]
mod tests;

// Tags have a fixed prefix. Commit and release identifiers use lowercase hex.
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (bytes.len() == width &&
        forall|i:int| 0 <= i < bytes.len() ==>
        (48 <= #[trigger] bytes@[i] <= 57 || 97 <= bytes@[i] <= 102))
))]
fn identifier(bytes: &[u8], width: usize) -> bool {
    if bytes.len() != width {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i<=bytes.len(),
            forall|j:int| 0<=j<i ==> (48 <= #[trigger] bytes@[j] <= 57 || 97 <= bytes@[j] <= 102),
        decreases bytes.len()-i,
    ))]
    while i < bytes.len() {
        match bytes[i] {
            b'0'..=b'9' | b'a'..=b'f' => {}
            _ => return false,
        }
        i += 1;
    }
    true
}

#[cfg_attr(verus_keep_ghost, verus_spec(keep => ensures
    keep == (!draft && !preview && tag)
))]
fn stable(draft: bool, preview: bool, tag: bool) -> bool {
    !draft && !preview && tag
}

// The first occurrence of the cutover is included. A missing one is an error.
#[cfg_attr(verus_keep_ghost, verus_spec(n => ensures
    n <= marks.len(),
    n == 0 <==> (forall|i:int| 0 <= i < marks.len() ==> !(#[trigger] marks@[i])),
    n > 0 ==> marks@[n-1],
    forall|i:int| 0 <= i < n-1 ==> !(#[trigger] marks@[i]),
))]
fn bounded_len(marks: &[bool]) -> usize {
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i<=marks.len(), forall|j:int| 0<=j<i ==> !(#[trigger] marks@[j]),
        decreases marks.len()-i,
    ))]
    while i < marks.len() {
        if marks[i] {
            return i + 1;
        }
        i += 1;
    }
    0
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (count==1 && length==declared && digest)
))]
fn asset(count: usize, length: u64, declared: u64, digest: bool) -> bool {
    count == 1 && length == declared && digest
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (schema && release && source)
))]
fn coordinate(schema: bool, release: bool, source: bool) -> bool {
    schema && release && source
}

#[derive(PartialEq, Eq, Debug)]
enum Scan {
    Covered,
    Save,
    Skip,
}

// Scan the entire eligible interval for an exact match before asking GitHub
// for ancestry. A pending record is evidence of coverage, never a row source.
#[cfg_attr(verus_keep_ghost, verus_spec(step => ensures
    (step==Scan::Covered) == exact,
    (step==Scan::Save) == (!exact && builder && !pending),
    (step==Scan::Skip) == (!exact && (!builder || pending))
))]
fn scan(exact: bool, builder: bool, pending: bool) -> Scan {
    if exact {
        Scan::Covered
    } else if builder && !pending {
        Scan::Save
    } else {
        Scan::Skip
    }
}

#[derive(PartialEq, Eq, Debug)]
enum Ancestor {
    Reuse,
    Older,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(step => ensures
    (step==Ancestor::Reuse) == ahead,
    (step==Ancestor::Older) == (!ahead && (behind || diverged)),
    (step==Ancestor::Reject) == (!ahead && !behind && !diverged)
))]
fn ancestor(ahead: bool, behind: bool, diverged: bool) -> Ancestor {
    if ahead {
        Ancestor::Reuse
    } else if behind || diverged {
        Ancestor::Older
    } else {
        Ancestor::Reject
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (limited && attempt<3 && delay<=remaining)
))]
fn retry(limited: bool, attempt: usize, delay: u64, remaining: u64) -> bool {
    limited && attempt < 3 && delay <= remaining
}

// Start comparison only after the search for an exact hit finishes.
#[derive(PartialEq, Eq, Debug)]
enum Lookup {
    Existing,
    Compare,
    NoMatch,
}
#[cfg_attr(verus_keep_ghost, verus_spec(next => ensures
    (next == Lookup::Existing) == covered,
    (next == Lookup::Compare) == (!covered && builder && count > 0),
    (next == Lookup::NoMatch) == (!covered && (!builder || count == 0))
))]
fn lookup(covered: bool, builder: bool, count: usize) -> Lookup {
    if covered {
        Lookup::Existing
    } else if builder && count != 0 {
        Lookup::Compare
    } else {
        Lookup::NoMatch
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(limited => ensures
    limited == (graphql || too_many || (forbidden && (exhausted || after || diagnostic)))
))]
fn throttled(
    graphql: bool,
    too_many: bool,
    forbidden: bool,
    exhausted: bool,
    after: bool,
    diagnostic: bool,
) -> bool {
    graphql || too_many || (forbidden && (exhausted || after || diagnostic))
}

#[cfg(not(verus_keep_ghost))]
// verus-boundary c7d736671cd3a21b8095978d3cad52d21b7bbf55b9283c2ba71a45095f74835c Return process failure and write the diagnostic to stderr.
fn main() {
    if let Err(err) = reader::run() {
        eprintln!("Truth history lookup failed. {err}");
        std::process::exit(1);
    }
}
