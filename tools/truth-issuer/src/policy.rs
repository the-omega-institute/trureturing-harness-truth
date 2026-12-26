//! Production admission decisions. The values are observations from Git, the
//! fixed readers and the streaming codecs. No archive verification is involved.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (before && path && source && unique)
))]
pub fn module(before: bool, path: bool, source: bool, unique: bool) -> bool {
    before && path && source && unique
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (expected > 0 && expected == reported && reported == accepted && managed > 0 && managed == projected && managed <= expected)
))]
pub fn coverage(
    expected: usize,
    reported: usize,
    accepted: usize,
    managed: usize,
    projected: usize,
) -> bool {
    expected != 0
        && expected == reported
        && accepted == reported
        && managed > 0
        && projected == managed
        && managed <= expected
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (state == 0 || (state == 1 && case_id) || (state == 2 && assumption))
))]
pub fn evidence(state: u8, case_id: bool, assumption: bool) -> bool {
    match state {
        0 => true,
        1 => case_id,
        2 => assumption,
        _ => false,
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (files > 0 && files == entries && files == sources && files == projections && digest)
))]
pub fn inventory(
    files: usize,
    entries: usize,
    sources: usize,
    projections: usize,
    digest: bool,
) -> bool {
    files > 0 && files == entries && files == sources && files == projections && digest
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (matches == 1 && !sorry && formal)
))]
pub fn target(matches: usize, sorry: bool, formal: bool) -> bool {
    formal && !sorry && matches == 1
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (returned as int + skipped as int == facts as int && bound)
))]
pub fn relations(facts: usize, returned: usize, skipped: usize, bound: bool) -> bool {
    bound && returned <= facts && facts - returned == skipped
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (source && tree && producer && sums && reference)
))]
pub fn publication(source: bool, tree: bool, producer: bool, sums: bool, reference: bool) -> bool {
    source && tree && producer && sums && reference
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (kind && canonical && measurements && (strict ==> (measured && paired)))
))]
pub fn annotation(
    kind: bool,
    canonical: bool,
    measurements: bool,
    strict: bool,
    measured: bool,
    paired: bool,
) -> bool {
    kind && canonical && measurements && (!strict || (measured && paired))
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (matches == 1 && !excluded)
))]
pub fn classification(matches: usize, excluded: bool) -> bool {
    matches == 1 && !excluded
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (previous && before && covered && named && present)
))]
pub fn resource(previous: bool, before: bool, covered: bool, named: bool, present: bool) -> bool {
    previous && before && covered && named && present
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (identity && (!changed && source && projection))
))]
pub fn reuse(identity: bool, changed: bool, source: bool, projection: bool) -> bool {
    identity && !changed && source && projection
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (source && tree && paths == expected && paths <= total)
))]
pub fn export(source: bool, tree: bool, paths: usize, expected: usize, total: usize) -> bool {
    source && tree && paths == expected && paths <= total
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (source && graph && report && declarations && empty && producer)
))]
pub fn snapshot(
    source: bool,
    graph: bool,
    report: bool,
    declarations: bool,
    empty: bool,
    producer: bool,
) -> bool {
    source && graph && report && declarations && empty && producer
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (len == data.len() && forall |i:int| 0 <= i < data.len() ==>
        (48 <= #[trigger] data@[i] <= 57 || 97 <= data@[i] <= 102))
))]
pub fn hexadecimal(data: &[u8], len: usize) -> bool {
    if data.len() != len {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i<=data.len(),
            forall |j:int| 0 <= j < i ==> (48 <= #[trigger] data@[j] <= 57 || 97 <= data@[j] <= 102),
        decreases data.len()-i,
    ))]
    while i < data.len() {
        let c = data[i];
        if !(48 <= c && c <= 57 || 97 <= c && c <= 102) {
            return false;
        }
        i += 1;
    }
    true
}
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (layout && refutes && claim && result)
))]
pub fn refutation(layout: bool, refutes: bool, claim: bool, result: bool) -> bool {
    layout && refutes && claim && result
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Source,
    Report,
    Topology,
    Documents,
    Export,
    Graph,
    Index,
    Snapshot,
    Bundle,
    Complete,
    Rejected,
}

#[cfg_attr(verus_keep_ghost, verus_spec(next => ensures
    next == (if !ok {Stage::Rejected} else {match stage {
      Stage::Source=>Stage::Report,Stage::Report=>Stage::Topology,Stage::Topology=>Stage::Documents,
      Stage::Documents=>Stage::Export,Stage::Export=>Stage::Graph,Stage::Graph=>Stage::Index,
      Stage::Index=>Stage::Snapshot,Stage::Snapshot=>Stage::Bundle,Stage::Bundle=>Stage::Complete,
      Stage::Complete=>Stage::Complete,Stage::Rejected=>Stage::Rejected
    }}),
    next == Stage::Complete ==> ok && (stage == Stage::Bundle || stage == Stage::Complete),
    next == Stage::Bundle ==> ok && stage==Stage::Snapshot
))]
pub fn after(stage: Stage, ok: bool) -> Stage {
    use Stage::*;
    if !ok {
        return Rejected;
    }
    match stage {
        Source => Report,
        Report => Topology,
        Topology => Documents,
        Documents => Export,
        Export => Graph,
        Graph => Index,
        Index => Snapshot,
        Snapshot => Bundle,
        Bundle | Complete => Complete,
        Rejected => Rejected,
    }
}
#[cfg_attr(verus_keep_ghost, verus_spec(allowed => ensures
    allowed == (current == requested && current != Stage::Rejected && current != Stage::Complete)
))]
pub fn ready(current: Stage, requested: Stage) -> bool {
    use Stage::*;
    matches!(
        (current, requested),
        (Source, Source)
            | (Report, Report)
            | (Topology, Topology)
            | (Documents, Documents)
            | (Export, Export)
            | (Graph, Graph)
            | (Index, Index)
            | (Snapshot, Snapshot)
            | (Bundle, Bundle)
    )
}
