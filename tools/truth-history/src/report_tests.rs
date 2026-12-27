use super::{
    downloads::{self, Source},
    network::Result,
    reader::RECORD,
    report, shards,
};
use flate2::{write::GzEncoder, Compression};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const ASSET: &str = "fixture-report";
const A: &str = "lean-inspector/modules/A.zip";
const B: &str = "lean-inspector/modules/N.B.zip";
const RAW: &str = "raw-lean-report.json";
const WIRE: &[u8] =
    b"{\"modules\": [{\"module\": \"A\"}], \"schema\": \"stratalint-raw-lean-report-v4\"}\n";

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn commit(c: char) -> String {
    c.to_string().repeat(40)
}
fn version(c: char) -> String {
    format!("lean-modules-{}-report", commit(c))
}
fn inherited() -> String {
    version('c') + "-part-2"
}
fn tar(rows: &[(&str, &[u8])]) -> Vec<u8> {
    let mut ar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (path, b) in rows {
        let mut h = tar::Header::new_gnu();
        h.set_size(b.len() as u64);
        h.set_mode(0o600);
        h.set_cksum();
        ar.append_data(&mut h, path, *b).unwrap();
    }
    ar.into_inner().unwrap().finish().unwrap()
}

fn index(owner: char, shard: &[u8]) -> Value {
    json!({"schema":"lean-module-shards-v1","kind":"report","source":commit(owner),"version":version(owner),
        "compiler_version":format!("lean-modules-{}",commit(owner)),"mathlib":"math",
        "targets":{"A":{"key":hash(b"A"),"shard":"first","report_inputs":[]},
          "N.B":{"key":hash(b"B"),"shard":"first","report_inputs":[]}},
        "shards":{"first":{"key":ASSET,"asset":ASSET,"members":["A","N.B"],"artifact_kind":"report",
          "version":inherited(),"bytes":shard.len(),"sha256":hash(shard)}}})
}

#[derive(Default)]
struct Store {
    files: BTreeMap<(String, String), Vec<u8>>,
    reads: RefCell<Vec<(String, String)>>,
    fail_previous: bool,
}
impl Source for Store {
    fn fetch(&self, v: &str, n: &str, to: &Path, optional: bool) -> Result<bool> {
        let key = (v.to_string(), n.to_string());
        self.reads.borrow_mut().push(key.clone());
        if self.fail_previous && v == version('a') {
            return Err("503".into());
        }
        match self.files.get(&key) {
            Some(b) => {
                fs::write(to, b)?;
                Ok(true)
            }
            None if optional => Ok(false),
            None => Err("unexpected asset".into()),
        }
    }
}
impl Store {
    fn fixture(shard: Vec<u8>) -> Self {
        let mut s = Self::default();
        s.files.insert(
            (version('b'), "index.json".into()),
            index('b', &shard).to_string().into_bytes(),
        );
        s.files.insert((inherited(), ASSET.into()), shard);
        s
    }
    fn bundle(&mut self, raw: &[u8], full: bool, conflict: bool) -> Value {
        let id = hash(b"prior");
        let tag = format!("truth-release-{id}");
        let record = json!({"schema":"truth-release-publication.v1","source_commit":commit('a'),
                           "release_digest":format!("sha256:{id}")})
        .to_string();
        let mut rows = vec![
            (
                RECORD,
                if conflict {
                    b"{}".as_slice()
                } else {
                    record.as_bytes()
                },
            ),
            (RAW, raw),
        ];
        for key in [
            "release-manifest.v1.json",
            "source-snapshot.v1.json",
            "truth-graph.v1.json",
            "truth-export.v1.json",
            "blueprint-index.v1.json",
        ] {
            rows.push((key, b"{}"))
        }
        if full {
            rows.push(("SHA256SUMS", b"sums"));
        }
        let bytes = tar(&rows);
        let name = format!("{tag}.tar.gz");
        let metadata = |name: &str, b: &[u8]| json!({"name":name,"size":b.len(),"digest":format!("sha256:{}",hash(b))});
        let assets = [metadata(RECORD, record.as_bytes()), metadata(&name, &bytes)];
        self.files
            .insert((tag.clone(), RECORD.into()), record.into_bytes());
        self.files.insert((tag.clone(), name), bytes);
        json!({"source_commit":commit('a'),"tagName":tag,"releaseAssets":{"nodes":assets}})
    }
    fn old(&mut self, index: Value) {
        self.files.insert(
            (version('a'), "index.json".into()),
            index.to_string().into_bytes(),
        );
    }
    fn read(&self, root: &Path, sel: &Value) -> Result<()> {
        let pin = hash(&self.files[&(version('b'), "index.json".into())]);
        self.read_pin(root, sel, &format!("sha256:{pin}"))
    }
    fn read_pin(&self, root: &Path, sel: &Value, pin: &str) -> Result<()> {
        let f = root.join("selection");
        fs::write(&f, sel.to_string())?;
        downloads::read(
            self,
            &commit('b'),
            pin,
            &f,
            &root.join("base"),
            &root.join("inventory"),
            &root.join("modules"),
        )
    }
}

fn fixture() -> Store {
    Store::fixture(tar(&[
        (A, b"first"),
        (B, b"second"),
        ("lean-inspector/modules/Other.zip", b"other"),
    ]))
}
fn names(root: &Path, file: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(file)).unwrap()).unwrap()
}
fn untouched(dir: &Path) {
    for p in ["inventory", "base", "modules"] {
        assert!(!dir.join(p).exists())
    }
}

#[test]
fn cold_reads_the_original_split_coordinate_and_only_owned_members() {
    let d = tempfile::tempdir().unwrap();
    let s = fixture();
    s.read(d.path(), &Value::Null).unwrap();
    assert_eq!(names(d.path(), "inventory"), json!(["A", "N.B"]));
    assert_eq!(
        fs::read(d.path().join("modules/N.B.zip")).unwrap(),
        b"second"
    );
    assert_eq!(fs::read_dir(d.path().join("modules")).unwrap().count(), 2);
    assert_eq!(
        s.reads.into_inner(),
        vec![
            (version('b'), "index.json".into()),
            (inherited(), ASSET.into())
        ]
    );
    assert!(!d.path().join("base").exists());
}

#[test]
fn downloads_require_index_digest_and_verified_shard_before_exposing_files() {
    let d = tempfile::tempdir().unwrap();
    let s = fixture();
    assert!(s
        .read_pin(
            d.path(),
            &Value::Null,
            &format!("sha256:{}", "0".repeat(64))
        )
        .is_err());
    untouched(d.path());
    for data in [tar(&[(A, b"a")]), tar(&[(A, b"a"), (A, b"a"), (B, b"b")])] {
        assert!(Store::fixture(data).read(d.path(), &Value::Null).is_err());
        untouched(d.path());
    }
    let mut s = fixture();
    s.files.get_mut(&(inherited(), ASSET.into())).unwrap()[0] ^= 1;
    assert!(s.read(d.path(), &Value::Null).is_err());
    untouched(d.path());
    fixture().read(d.path(), &Value::Null).unwrap();
}

#[test]
fn malformed_index_owner_coverage_version_or_keys_do_not_schedule_assets() {
    for (path, value) in [
        ("/version", json!(version('a'))),
        ("/source", json!(commit('a'))),
        ("/shards/first/members", json!(["A", "A", "N.B"])),
        ("/shards/first/members", json!(["N.B"])),
        ("/shards/first/asset", json!("../invalid-report")),
        ("/shards/first/version", json!(version('b') + "-part-01")),
        ("/targets/A/shard", json!("not-first")),
        ("/targets/A/key", json!("abc")),
    ] {
        let mut v = index('b', b"");
        *v.pointer_mut(path).unwrap() = value;
        assert!(
            shards::parse(v.to_string().as_bytes(), &commit('b')).is_err(),
            "{path}"
        );
    }
    for name in ["", "a.", "a..b", ".a", "a/b", "a\\b", "a\0b"] {
        assert!(!report::module_name(name.as_bytes()))
    }
    assert!(report::module_name("Ω.Report".as_bytes()));
    assert!(report::part(b"10"));
}

#[test]
fn absent_old_index_is_cold_and_transport_failure_is_retryable() {
    use report::{downloaded, Download};
    assert_eq!(downloaded(false, true, true, true), Download::Cold);
    for (optional, http, missing) in [
        (false, true, true),
        (true, false, true),
        (true, true, false),
    ] {
        assert_eq!(downloaded(false, optional, http, missing), Download::Reject);
    }
    let d = tempfile::tempdir().unwrap();
    let mut s = fixture();
    let r = s.bundle(WIRE, true, false);
    s.fail_previous = true;
    assert!(s.read(d.path(), &r).is_err());
    untouched(d.path());
    s.fail_previous = false;
    s.read(d.path(), &r).unwrap();
    assert!(!d.path().join("base").exists());
}
#[test]
fn compatible_base_survives_zero_reused_rows_and_full_reuse_fetches_no_zip() {
    for count in 0..=2 {
        let d = tempfile::tempdir().unwrap();
        let mut s = fixture();
        let r = s.bundle(WIRE, true, false);
        let mut prev = index('a', b"");
        if count < 2 {
            prev["targets"]["N.B"]["key"] = json!(hash(b"X"));
        }
        if count == 0 {
            prev["targets"]["A"]["key"] = json!(hash(b"Y"));
        }
        s.old(prev);
        s.read(d.path(), &r).unwrap();
        assert_eq!(
            names(d.path(), "base/reuse.json"),
            json!(&["A", "N.B"][..count])
        );
        assert_eq!(fs::read_dir(d.path().join("base")).unwrap().count(), 4);
        assert_eq!(
            fs::read_dir(d.path().join("modules")).unwrap().count(),
            2 - count
        );
        assert_eq!(
            s.reads.borrow().iter().any(|(v, _)| v == &inherited()),
            count != 2
        );
    }
}

#[test]
fn incompatible_incomplete_and_divergent_predecessors_have_distinct_outcomes() {
    for case in 0..5 {
        let mut s = fixture();
        let mut r = s.bundle(if case == 1 { b"old" } else { WIRE }, case != 2, case == 3);
        let mut prev = index('a', b"");
        if case == 0 {
            prev["mathlib"] = json!("different");
        }
        if case == 4 {
            r["source_commit"] = json!(commit('d'));
        }
        s.old(prev);
        let d = tempfile::tempdir().unwrap();
        let result = s.read(d.path(), &r);
        if case < 3 {
            result.unwrap();
            assert!(!d.path().join("base").exists());
            assert_eq!(fs::read_dir(d.path().join("modules")).unwrap().count(), 2);
        } else {
            assert!(result.is_err());
            untouched(d.path());
        }
    }
}
