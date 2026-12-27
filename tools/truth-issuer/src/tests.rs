use super::*;

const PAYLOADS: [&str; 5] = [
    "blueprint-index.v1.json",
    "raw-lean-report.json",
    "source-snapshot.v1.json",
    "truth-export.v1.json",
    "truth-graph.v1.json",
];
const MANIFEST: &str = "release-manifest.v1.json";
const RECORD: &str = "truth-release-publication.v1.json";

fn release(dir: &Path) -> (String, Vec<u8>) {
    fs::create_dir(dir).unwrap();
    let mut sums = String::new();
    let mut artifacts = json!({});
    for (name, role) in PAYLOADS.into_iter().zip([
        "blueprint_index",
        "raw_lean_report",
        "source_snapshot",
        "truth_export",
        "truth_graph",
    ]) {
        let data = name.repeat(1024);
        artifacts[role] = json!({"file":name,"sha256":digest(data.as_bytes())});
        fs::write(dir.join(name), &data).unwrap();
        sums.push_str(&format!("{}  {name}\n", hex(data.as_bytes())));
    }
    let id = digest(sums.as_bytes());
    let record = serde_json::to_vec(
        &json!({"release_digest":id,"source_commit":"a","source_tree":"b","producer_commit":"c"}),
    )
    .unwrap();
    fs::write(dir.join("SHA256SUMS"), sums).unwrap();
    let manifest = json!({"schema":"truth-release-scheduled","artifacts":artifacts,"sha256sums_digest":id,
        "source":{"source_commit":"a","source_tree":"b"},"producer":{"package_commit":"c"}});
    fs::write(dir.join(MANIFEST), serde_json::to_vec(&manifest).unwrap()).unwrap();
    fs::write(dir.join(RECORD), &record).unwrap();
    (id, record)
}

#[test]
fn emit_only_the_completed_pair_and_propagate_output_failure() {
    use policy::Stage;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("bundle");
    let (id, record) = release(&dir);
    let assets = root.path().join("assets");
    let output = root.path().join("output");
    fs::write(&output, b"previous=keep\n").unwrap();
    let mut seq = issuer::Sequence(Stage::Package);
    assert!(issuer::receipt(seq.0, &record, Some(&output)).is_err());
    assert!(seq
        .perform(Stage::Package, || package::publish(
            &dir, &assets, "bad", &record
        ))
        .is_err());
    assert!(issuer::receipt(seq.0, &record, Some(&output)).is_err());
    assert_eq!(fs::read(&output).unwrap(), b"previous=keep\n");
    let mut seq = issuer::Sequence(Stage::Package);
    seq.perform(Stage::Package, || {
        package::publish(&dir, &assets, &id, &record)
    })
    .unwrap();
    assert!(issuer::receipt(seq.0, &[], Some(&output)).is_err());
    assert!(issuer::receipt(seq.0, &record, Some(&dir)).is_err());
    issuer::receipt(seq.0, &record, Some(&output)).unwrap();
    let published = fs::read(assets.join(package::RECORD)).unwrap();
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        format!(
            "previous=keep\nrecord_sha256={:x}\n",
            Sha256::digest(published)
        )
    );
}

#[test]
fn publish_exactly_two_assets_and_repeat_the_same_bytes() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("bundle");
    let (id, record) = release(&dir);
    let name = format!("truth-release-{}.tar.gz", &id[7..]);
    let mut copies = Vec::new();
    for attempt in ["first", "retry"] {
        let out = root.path().join(attempt);
        package::publish(&dir, &out, &id, &record).unwrap();
        assert_eq!(fs::read_dir(&out).unwrap().count(), 2);
        assert_eq!(fs::read(out.join(RECORD)).unwrap(), record);
        copies.push(fs::read(out.join(&name)).unwrap());
        assert!(package::publish(&dir, &out, &id, &record).is_err());
        assert_eq!(fs::read(out.join(&name)).unwrap(), copies[0]);
    }
    assert_eq!(copies[0], copies[1]);
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(copies[0].as_slice()));
    let mut names = vec![];
    for item in ar.entries().unwrap() {
        let mut member = item.unwrap();
        let header = member.header();
        assert!(header.entry_type().is_file());
        assert_eq!(header.mtime().unwrap(), 0);
        let path = member.path().unwrap().into_owned();
        let mut data = Vec::new();
        member.read_to_end(&mut data).unwrap();
        assert_eq!(data, fs::read(dir.join(&path)).unwrap());
        names.push(path);
    }
    let mut expected = PAYLOADS.map(PathBuf::from).to_vec();
    expected.extend(["SHA256SUMS", MANIFEST, RECORD].map(PathBuf::from));
    expected.sort();
    assert_eq!(names, expected);
}

#[test]
fn missing_extra_nonregular_and_changed_members_leave_no_handoff() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("bundle");
    let out = root.path().join("assets");
    let (id, record) = release(&dir);
    let reject = || {
        assert!(package::publish(&dir, &out, &id, &record).is_err());
        assert!(!out.exists());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    };
    for name in PAYLOADS.into_iter().chain([RECORD, MANIFEST, "SHA256SUMS"]) {
        let path = dir.join(name);
        let previous = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        reject();
        std::os::unix::fs::symlink(dir.join(MANIFEST), &path).unwrap();
        reject();
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"altered").unwrap();
        reject();
        fs::write(path, previous).unwrap();
    }
    let extra = dir.join("unexpected");
    let manifest = dir.join(MANIFEST);
    let valid = fs::read(&manifest).unwrap();
    for pointer in [
        "/schema",
        "/sha256sums_digest",
        "/source/source_commit",
        "/source/source_tree",
        "/producer/package_commit",
        "/artifacts/raw_lean_report/sha256",
    ] {
        let mut v: Value = serde_json::from_slice(&valid).unwrap();
        *v.pointer_mut(pointer).unwrap() = json!("other");
        fs::write(&manifest, serde_json::to_vec(&v).unwrap()).unwrap();
        reject();
    }
    fs::write(manifest, valid).unwrap();
    fs::write(&extra, b"unexpected").unwrap();
    reject();
    fs::remove_file(extra).unwrap();
    assert!(package::publish(&dir, &out, "sha256:../wrong", &record).is_err());
    package::publish(&dir, &out, &id, &record).unwrap();
}

#[test]
fn changed_stream_length_and_output_errors_are_fatal() {
    for size in [2, 4] {
        assert!(package::append(
            &mut tar::Builder::new(Vec::new()),
            "item",
            size,
            &b"abc"[..]
        )
        .is_err());
    }
    struct Sink {
        left: usize,
        fail_flush: bool,
    }
    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let written = bytes.len().min(self.left);
            self.left -= written;
            Ok(written)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            if self.fail_flush {
                Err(std::io::Error::other("flush failed"))
            } else {
                Ok(())
            }
        }
    }
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("bundle");
    let (id, record) = release(&dir);
    let write =
        |left, fail_flush| package::archive(&dir, &id[7..], &record, Sink { left, fail_flush });
    for left in [0, 27] {
        let err = write(left, false).unwrap_err();
        assert_eq!(
            err.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::WriteZero
        );
    }
    assert_eq!(
        write(usize::MAX, true).unwrap_err().to_string(),
        "flush failed"
    );
    write(usize::MAX, false).unwrap();
}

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
    assert!(!policy::relations(3, 2, 0));
    assert!(!policy::relations(0, usize::MAX, 1));
    assert!(policy::relations(3, 2, 1));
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
        Source, Report, Topology, Documents, Export, Graph, Index, Snapshot, Bundle, Package,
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
