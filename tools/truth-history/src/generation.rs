//! Decisions for the Report owner and the independent Truth run.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    Select,
    Read,
    CheckJobs,
    Reject,
}

// The presence of an unrelated artifact also precludes selecting again.
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == if attempt == 0 { Retry::Reject }
         else if attempt == 1 { Retry::Select }
         else if matches == 1 && total > 0 { Retry::Read }
         else if total == 0 && matches == 0 { Retry::CheckJobs }
         else { Retry::Reject }
))]
pub fn retry(attempt: u64, total: usize, matches: usize) -> Retry {
    if attempt == 0 {
        Retry::Reject
    } else if attempt == 1 {
        Retry::Select
    } else if matches == 1 && total > 0 {
        Retry::Read
    } else if total == 0 && matches == 0 {
        Retry::CheckJobs
    } else {
        Retry::Reject
    }
}

#[derive(Debug)]
pub struct Prior {
    pub attempt: u64,
    pub failed_or_cancelled: bool,
    pub one_skipped_save: bool,
}

// Rows are sorted but not deduplicated. Require an exact witness for every attempt.
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (attempt > 1 && jobs.len() + 1 == attempt &&
        forall|i:int| 0 <= i < jobs.len() ==> (
            (#[trigger] jobs@[i]).attempt == i + 1 &&
            jobs@[i].failed_or_cancelled && jobs@[i].one_skipped_save))
))]
pub fn before_upload(attempt: u64, jobs: &[Prior]) -> bool {
    if attempt <= 1 || jobs.len() as u64 != attempt - 1 {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= jobs.len(), jobs.len() + 1 == attempt,
            forall|j:int| 0 <= j < i ==> ((#[trigger] jobs@[j]).attempt == j + 1 &&
                jobs@[j].failed_or_cancelled && jobs@[j].one_skipped_save),
        decreases jobs.len() - i,
    ))]
    while i < jobs.len() {
        if jobs[i].attempt != i as u64 + 1
            || !jobs[i].failed_or_cancelled
            || !jobs[i].one_skipped_save
        {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (host && protected && owner && automatic && success &&
        ids.0 > 0 && ids.0 == ids.1 && ids.2 > 0 && ids.3 > 0)
))]
pub fn authorized(
    host: bool,
    protected: bool,
    owner: bool,
    automatic: bool,
    success: bool,
    ids: (u64, u64, u64, u64),
) -> bool {
    let (report, observed, run, attempt) = ids;
    host && protected
        && owner
        && automatic
        && success
        && report > 0
        && report == observed
        && run > 0
        && attempt > 0
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (unique && live && dev && owner > 0 && owner == observed &&
        id > 0 && 0 < size <= 16384)
))]
pub fn artifact(
    unique: bool,
    live: bool,
    dev: bool,
    owner: u64,
    observed: u64,
    id: u64,
    size: u64,
) -> bool {
    unique && live && dev && owner > 0 && owner == observed && id > 0 && size > 0 && size <= 16384
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (count == 1 && named && regular && 0 < length <= 4096)
))]
pub fn document(count: usize, named: bool, regular: bool, length: u64) -> bool {
    count == 1 && named && regular && length > 0 && length <= 4096
}

// Newest first. The first owner selection bounds the drain. The first mirror
// determines whether Latest must be recovered before any new release.
#[cfg_attr(verus_keep_ghost, verus_spec(n => ensures
    n <= marks.len(), forall|i:int| 0<=i<n ==> !(#[trigger] marks@[i]),
    n < marks.len() ==> marks@[n as int],
))]
pub fn first(marks: &[bool]) -> usize {
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i<=marks.len(), forall|j:int| 0<=j<i ==> !(#[trigger] marks@[j]),
        decreases marks.len()-i,
    ))]
    while i < marks.len() {
        if marks[i] {
            return i;
        }
        i += 1;
    }
    i
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Empty,
    Recover(usize),
    Drain(usize),
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(p => ensures
    p == if newest >= count || owner > count { Plan::Reject }
        else if owner == count { Plan::Empty }
        else if newest >= owner && !latest { Plan::Recover(newest) }
        else { Plan::Drain(owner) }
))]
pub fn plan(count: usize, owner: usize, newest: usize, latest: bool) -> Plan {
    if newest >= count || owner > count {
        Plan::Reject
    } else if owner == count {
        Plan::Empty
    } else if newest >= owner && !latest {
        Plan::Recover(newest)
    } else {
        Plan::Drain(owner)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Skip,
    Inspect,
    Include,
    Reject,
}

// Consume the bounded slice oldest first. None means the index has not been read.
#[cfg_attr(verus_keep_ghost, verus_spec(step => ensures
    step == if admitted { Step::Skip }
        else if available && published.is_none() { Step::Inspect }
        else if available && published == Some(true) { Step::Include }
        else if required { Step::Reject }
        else { Step::Skip }
))]
pub fn step(admitted: bool, available: bool, required: bool, published: Option<bool>) -> Step {
    if admitted {
        Step::Skip
    } else if available && published.is_none() {
        Step::Inspect
    } else if available && published == Some(true) {
        Step::Include
    } else if required {
        Step::Reject
    } else {
        Step::Skip
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (count <= 2 && !duplicate && valid.len() == count &&
        forall|i:int| 0<=i<valid.len() ==> #[trigger] valid@[i])
))]
pub fn batch(count: usize, duplicate: bool, valid: &[bool]) -> bool {
    count <= 2 && !duplicate && valid.len() == count && super::report::complete(valid)
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (origin.0 && origin.1 && origin.2 && uploaded && measured && bound &&
        (receipt == Some(true) || (receipt.is_none() && (evidence.0 || evidence.1))))
))]
pub fn publication(
    origin: (bool, bool, bool),
    uploaded: bool,
    measured: bool,
    bound: bool,
    receipt: Option<bool>,
    evidence: (bool, bool),
) -> bool {
    let (label, marker) = evidence;
    origin.0
        && origin.1
        && origin.2
        && uploaded
        && measured
        && bound
        && (receipt == Some(true) || (receipt.is_none() && (label || marker)))
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (advertised && length > 0 && length <= 134217728 && digest)
))]
pub fn uploaded(advertised: bool, length: u64, digest: bool) -> bool {
    advertised && length > 0 && length <= 134217728 && digest
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (valid && (in_chain || predates_cutover))
))]
pub fn owner(valid: bool, in_chain: bool, predates_cutover: bool) -> bool {
    valid && (in_chain || predates_cutover)
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (owner && source && schema && version && compiler && kind)
))]
pub fn coordinate(
    owner: bool,
    source: bool,
    schema: bool,
    version: bool,
    compiler: bool,
    kind: bool,
) -> bool {
    owner && source && schema && version && compiler && kind
}

// The chain is newest first. Visit exactly the selected suffix in reverse,
// stopping as soon as the two sequential builder slots have been filled.
#[cfg_attr(verus_keep_ghost, verus_spec(pos => ensures
    pos == if end > start && filled < 2 { Some((end - 1) as usize) } else { None },
    pos matches Some(i) ==> start <= i < end && i + 1 == end
))]
pub fn next(start: usize, end: usize, filled: usize) -> Option<usize> {
    if end > start && filled < 2 {
        Some(end - 1)
    } else {
        None
    }
}

// The older build always precedes the main build. No single generation
// should ever be sent to both jobs.
#[cfg_attr(verus_keep_ghost, verus_spec(pair => ensures
    pair == if count==2 { (Some(0usize),Some(1usize)) }
        else if count==1 { (None,Some(0usize)) } else { (None,None) }
))]
pub fn slots(count: usize) -> (Option<usize>, Option<usize>) {
    match count {
        2 => (Some(0), Some(1)),
        1 => (None, Some(0)),
        _ => (None, None),
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(n => ensures
    n == if !protected { None } else if same { Some(1u64) }
        else if ancestor && ahead>0 && ahead<u64::MAX { Some((ahead+1) as u64) }
        else { None }
))]
pub fn depth(protected: bool, same: bool, ancestor: bool, ahead: u64) -> Option<u64> {
    if !protected {
        None
    } else if same {
        Some(1)
    } else if ancestor && ahead > 0 && ahead < u64::MAX {
        Some(ahead + 1)
    } else {
        None
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures ok == (tip && end)))]
pub fn endpoints(tip: bool, end: bool) -> bool {
    tip && end
}

#[derive(Debug, PartialEq, Eq)]
pub enum Page {
    Done,
    Read(u64),
    Reject,
}

// Only the immediate successor can be requested. Zero encodes a malformed next link.
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == if current == 0 { Page::Reject }
         else if count == 0 { Page::Done }
         else if count == 1 && next as int == current as int + 1 { Page::Read(next) }
         else { Page::Reject }
))]
pub fn page(current: u64, count: usize, next: u64) -> Page {
    if current == 0 {
        Page::Reject
    } else if count == 0 {
        Page::Done
    } else if count == 1 && current < u64::MAX && next == current + 1 {
        Page::Read(next)
    } else {
        Page::Reject
    }
}
