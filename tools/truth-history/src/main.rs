#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

mod assembly;
#[cfg(test)]
mod assembly_tests;
#[cfg(not(verus_keep_ghost))]
mod canonical;
#[cfg(not(verus_keep_ghost))]
mod downloads;
mod draft;
#[cfg(test)]
mod draft_tests;
mod generation;
#[cfg(not(verus_keep_ghost))]
mod handoff;
#[cfg(not(verus_keep_ghost))]
mod inspector;
mod latest;
#[cfg(test)]
mod latest_tests;
#[cfg(not(verus_keep_ghost))]
mod network;
mod oci;
#[cfg(test)]
mod oci_tests;
#[cfg(not(verus_keep_ghost))]
mod pins;
#[cfg(not(verus_keep_ghost))]
mod planner;
#[cfg(test)]
mod planner_tests;
mod public;
#[cfg(test)]
mod public_tests;
#[cfg(not(verus_keep_ghost))]
mod reader;
mod report;
#[cfg(test)]
mod report_tests;
#[cfg(not(verus_keep_ghost))]
mod shards;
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

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
enum Relation {
    Unknown,
    Ahead,
    Other,
    Invalid,
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
struct Fact {
    exact: bool,
    pending: bool,
    relation: Relation,
}

#[derive(PartialEq, Eq, Debug)]
enum Action {
    Existing(usize),
    Read,
    Compare(usize),
    Reuse(usize),
    Reject,
    Cold,
}

// Each observation is in publication order. The I/O driver may only request
// the next record or comparison named here. No comparison before end of input.
#[cfg_attr(verus_keep_ghost, verus_spec(a => ensures
    match a {
        Action::Existing(i) => i < rows.len() && rows@[i as int].exact &&
            (forall |j:int| 0 <= j < i ==> !(#[trigger] rows@[j]).exact),
        _ => forall|j:int| 0<=j<rows.len() ==> !(#[trigger] rows@[j]).exact,
    },
    match a {
        Action::Existing(_) => true,
        Action::Read => !complete,
        Action::Cold => complete && (!builder || (forall|j:int| 0<=j<rows.len() ==>
            (#[trigger] rows@[j]).pending || rows@[j].relation == Relation::Other)),
        Action::Compare(i) | Action::Reuse(i) => complete && builder && i < rows.len()
            && !rows@[i as int].pending
            && (forall |j:int| 0<=j<i ==> (#[trigger] rows@[j]).pending || rows@[j].relation == Relation::Other)
            && rows@[i as int].relation == (if a == Action::Compare(i) { Relation::Unknown } else { Relation::Ahead }),
        Action::Reject => complete && builder && (exists |j:int| 0<=j<rows.len() &&
            !(#[trigger] rows@[j]).pending && rows@[j].relation == Relation::Invalid)
    },
))]
fn choose(rows: &[Fact], complete: bool, builder: bool) -> Action {
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i<=rows.len(), forall|j:int| 0<=j<i ==> !(#[trigger] rows@[j]).exact,
        decreases rows.len()-i,
    ))]
    while i < rows.len() {
        if rows[i].exact {
            return Action::Existing(i);
        }
        i += 1;
    }
    if !complete {
        return Action::Read;
    }
    if !builder {
        return Action::Cold;
    }
    i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant complete, builder, i<=rows.len(),
            forall|j:int| 0<=j<rows.len() ==> !(#[trigger] rows@[j]).exact,
            forall|j:int| 0<=j<i ==> (#[trigger] rows@[j]).pending || rows@[j].relation == Relation::Other,
        decreases rows.len()-i,
    ))]
    while i < rows.len() {
        if !rows[i].pending {
            match rows[i].relation {
                Relation::Unknown => return Action::Compare(i),
                Relation::Ahead => return Action::Reuse(i),
                Relation::Invalid => return Action::Reject,
                Relation::Other => (),
            }
        }
        i += 1;
    }
    Action::Cold
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == if ahead { Relation::Ahead } else if behind || diverged { Relation::Other } else { Relation::Invalid }
))]
fn relation(ahead: bool, behind: bool, diverged: bool) -> Relation {
    if ahead {
        Relation::Ahead
    } else if behind || diverged {
        Relation::Other
    } else {
        Relation::Invalid
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (limited && attempt<3 && delay<=remaining)
))]
fn retry(limited: bool, attempt: usize, delay: u64, remaining: u64) -> bool {
    limited && attempt < 3 && delay <= remaining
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
