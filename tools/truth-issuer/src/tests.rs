use super::*;

#[test]
fn report_claim_requires_all_observations() {
    for m in 0..16 {
        assert_eq!(
            policy::module(m & 1 != 0, m & 2 != 0, m & 4 != 0, m & 8 != 0),
            m == 15
        );
    }
}
#[test]
fn complete_source_coverage() {
    assert!(policy::coverage(4, 4, 4, 3, 3));
    for (a, b, c, d, e) in [
        (0, 0, 0, 0, 0),
        (3, 2, 3, 2, 2),
        (3, 3, 2, 2, 2),
        (3, 3, 3, 2, 1),
        (3, 3, 3, 4, 4),
    ] {
        assert!(!policy::coverage(a, b, c, d, e));
    }
    assert!(source::report("Reg/Check.lean"));
    assert!(!source::managed("Reg/Check.lean"));
    assert!(source::managed("Trureturing.lean"));
    assert!(!source::report("docs/D5/Claim.lean"));
}
#[test]
fn state_evidence_is_specific() {
    assert!(policy::evidence(0, false, false));
    assert!(!policy::evidence(1, false, true));
    assert!(policy::evidence(1, true, false));
    assert!(policy::evidence(2, false, true));
    assert!(!policy::evidence(2, true, false));
    assert!(!policy::evidence(3, true, true));
}
#[test]
fn source_headers_ignore_body_and_comments() {
    let header="module\nprelude\n/- a /- nested -/ b -/ public meta import all D5.«A»\nimport D5.A\n-- import D5.No\nimport D5.B\ndef quotation := \"import D5.No\"";
    assert_eq!(
        topology::imports(header)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["D5.A", "D5.B"]
    );
    assert!(topology::imports("import /- incomplete").is_err());
    assert!(topology::imports("import").is_err());
}
#[test]
fn invalid_frozen_measurement_does_not_poison_retry() {
    let record=format!("{{\"statement_id\":\"sha256:{}\",\"declarations\":[{{\"declaration_name_key\":\"ns(n0,2:\\u03B1)\",\"kind\":\"theorem\",\"axioms\":[\"propext\"]}}]}}\n","1".repeat(64));
    let valid = |text: &str| source::frozen_record("D5/A.lean.json", text.as_bytes()).is_ok();
    assert!(valid(&record));
    for invalid in [
        record.replace("2:", "1:"),
        record.replace("propext", "sorryAx"),
        record.replace("theorem", "unknown"),
        record.trim_end().to_string(),
        record.replace("\n", " \n"),
    ] {
        assert!(!valid(&invalid));
    }
    assert!(valid(&record));
}
#[test]
fn document_claims_are_not_interchangeable() {
    assert!(policy::inventory(1, 1, 1, 1, true));
    assert!(!policy::inventory(1, 1, 1, 1, false));
    assert!(!policy::inventory(1, 1, 1, 2, true));
    assert!(!policy::target(2, false, true));
    assert!(!policy::target(1, true, true));
    assert!(policy::target(1, false, true));
    assert!(!policy::relations(3, 2, 1, false));
    assert!(!policy::relations(0, usize::MAX, 1, true));
    assert!(policy::relations(3, 2, 1, true));
}
#[test]
fn recursive_globs_include_direct_children() {
    assert!(index::matches("Blueprint/D5/**/*.md", "Blueprint/D5/A.md"));
    assert!(index::matches(
        "Blueprint/D5/**/*.md",
        "Blueprint/D5/Sub/A.md"
    ));
    assert!(!index::matches(
        "Blueprint/D5/*.md",
        "Blueprint/D5/Sub/A.md"
    ));
    assert!(!index::matches(
        "Blueprint/D5/**/*.md",
        "Blueprint/D50/Sub/A.md"
    ));
}
#[test]
fn publication_coordinates_must_all_match() {
    for m in 0..32 {
        assert_eq!(
            policy::publication(m & 1 != 0, m & 2 != 0, m & 4 != 0, m & 8 != 0, m & 16 != 0),
            m == 31
        );
    }
}
#[test]
fn claim_and_result_must_bind_the_same_header() {
    let header="/- GID: D5/Proof\n   generality: I\n   mirror-B: none\n   mirror-E: none\n   anchors: []\n   utility: kind=checker; basis=refutes=gid:D5/Proof.a; result=D5/Proof.b; claim=D5/Proof.a\n   digest: proof -/\n-- D5/Proof.c";
    assert!(report::refutes(header, "D5/Proof.a", "D5/Proof.b"));
    assert!(!report::refutes(header, "D5/Proof.a", "D5/Proof.a"));
    assert!(!report::refutes(header, "D5/Proof.a", "D5/Proof.c"));
    assert!(!report::refutes(header, "D5/Proof.b", "D5/Proof.a"));
}
#[test]
fn first_segment_may_have_a_wildcard() {
    let p = "Blue*print/D5/S0/**/*.scribe.cs";
    assert!(index::candidate(p) && index::matches(p, "Blueprint/D5/S0/A.scribe.cs"));
}
#[test]
fn child_failure_stops_issuance_and_new_attempt_recovers() {
    use policy::Stage::*;
    let steps = [
        Source, Report, Topology, Documents, Export, Graph, Index, Snapshot, Bundle,
    ];
    for failure in 0..=steps.len() {
        let mut sequence = issuer::Sequence(Source);
        for (i, stage) in steps.iter().enumerate() {
            let result = sequence.perform(*stage, || ensure(i != failure, "child failed"));
            if i == failure {
                assert!(result.is_err());
                assert_eq!(sequence.0, Rejected);
                assert!(sequence
                    .perform(Bundle, || -> Result<()> { panic!("must not publish") })
                    .is_err());
                break;
            }
            result.unwrap();
        }
        assert_eq!(
            sequence.0,
            if failure == steps.len() {
                Complete
            } else {
                Rejected
            }
        );
    }
}
