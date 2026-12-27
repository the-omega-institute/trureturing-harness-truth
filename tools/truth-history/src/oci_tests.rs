use crate::{
    network::{Reply, Result},
    oci::{publish, Build},
    pins,
    reader::RECORD,
};
use serde_json::{json, Value};
use std::{fs, time::Duration};
use tempfile::TempDir;

const REGISTRY: &str = "ghcr.io/the-omega-institute/trureturing/truth-release";
const MEDIA: &str = "application/vnd.theomega.truth-release.bundle.v1";
const SOURCE: &str = "1111111111111111111111111111111111111111";
const PRODUCER: &str = "2222222222222222222222222222222222222222";
const ARCHIVE: &[u8] = b"compressed data";

struct Assets {
    dir: TempDir,
    tag: String,
    name: String,
    record: String,
    manifest: Value,
}

enum Op {
    Describe,
    Fetch(String),
    Push,
}
type Step = (Op, Result<Reply>);

fn reply(code: Option<i32>, stdout: &[u8], stderr: &str) -> Result<Reply> {
    Ok(Reply {
        code,
        stdout: stdout.to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    })
}

fn ok(bytes: &[u8]) -> Result<Reply> {
    reply(Some(0), bytes, "")
}

fn descriptor(key: &str, size: usize) -> Step {
    (
        Op::Describe,
        ok(json!({"digest":key,"size":size}).to_string().as_bytes()),
    )
}

fn read(raw: &[u8]) -> Vec<Step> {
    let key = pins::hash(raw);
    vec![descriptor(&key, raw.len()), (Op::Fetch(key), ok(raw))]
}

impl Assets {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let label = "a".repeat(64);
        let id = format!("sha256:{label}");
        let name = format!("truth-release-{label}.tar.gz");
        let tag = format!("{REGISTRY}:release-{label}");
        let record = json!({"schema":"truth-release-publication.v1","producer_commit":PRODUCER,
                "source_commit":SOURCE,"release_digest":id,"bundle_ref":id})
        .to_string();
        fs::write(dir.path().join(RECORD), &record).unwrap();
        fs::write(dir.path().join(&name), ARCHIVE).unwrap();
        let manifest = json!({
            "artifactType":MEDIA,
            "annotations":{
                "org.opencontainers.image.source":format!("https://github.com/the-omega-institute/trureturing/commit/{SOURCE}"),
                "org.opencontainers.image.revision":SOURCE,
                "org.theomega.truth-release.release-digest":id
            },
            "layers":[{"digest":pins::hash(ARCHIVE),"size":ARCHIVE.len(),
                "mediaType":format!("{MEDIA}+tar+gzip"),
                "annotations":{"org.opencontainers.image.title":name}}]
        });
        Self {
            dir,
            tag,
            name,
            record: pins::hash(record.as_bytes())[7..].to_string(),
            manifest,
        }
    }

    fn missing(&self) -> Step {
        (
            Op::Describe,
            reply(
                Some(1),
                b"",
                &format!(
                    "Error response from registry: failed to find \"{}\": {}: not found\n",
                    self.tag, self.tag
                ),
            ),
        )
    }

    fn check(&self, steps: Vec<Step>, accept: bool) {
        let mut expected = steps.into_iter();
        let mut out = Vec::new();
        let result = publish(
            self.dir.path(),
            Build {
                source: SOURCE,
                producer: PRODUCER,
                record: &self.record,
            },
            |cmd, timeout| {
                assert_eq!(cmd.get_program(), "oras");
                assert_eq!(cmd.get_current_dir(), Some(self.dir.path()));
                let (op, response) = expected.next().expect("unexpected command");
                let upload = matches!(op, Op::Push);
                let check_args = |args: &[&str]| {
                    assert_eq!(cmd.get_args().collect::<Vec<_>>(), args);
                };
                match op {
                    Op::Describe=>check_args(&["manifest","fetch","--descriptor",&self.tag]),
                    Op::Fetch(ref key)=>check_args(&["manifest","fetch","--output","-",&format!("{REGISTRY}@{key}")]),
                    Op::Push=>check_args(&["push",&self.tag,"--artifact-type",MEDIA,
                        "--annotation",&format!("org.opencontainers.image.source=https://github.com/the-omega-institute/trureturing/commit/{SOURCE}"),
                        "--annotation",&format!("org.opencontainers.image.revision={SOURCE}"),
                        "--annotation",&format!("org.theomega.truth-release.release-digest=sha256:{}","a".repeat(64)),
                        &format!("{}:{MEDIA}+tar+gzip",self.name)]),
                }
                assert_eq!(
                    timeout,
                    Duration::from_secs(if upload { 3600 } else { 180 })
                );
                response
            },
            &mut out,
        );
        assert!(
            expected.next().is_none(),
            "incomplete command sequence: {result:?}"
        );
        assert_eq!(result.is_ok(), accept, "{result:?}");
        if accept {
            let key = pins::hash(self.manifest.to_string().as_bytes());
            assert_eq!(
                out,
                format!("digest={key}\nreference={REGISTRY}@{key}\n").as_bytes()
            );
        } else {
            assert!(out.is_empty());
        }
    }
}

#[test]
fn publish_once_and_recover_from_a_lost_push_response() {
    let a = Assets::new();
    let raw = a.manifest.to_string();
    let mut steps = vec![a.missing(), (Op::Push, ok(b"pushed"))];
    steps.extend(read(raw.as_bytes()));
    a.check(steps, true);
    a.check(vec![a.missing(), (Op::Push, ok(b"")), a.missing()], false);
    a.check(
        vec![a.missing(), (Op::Push, reply(Some(1), b"", "denied"))],
        false,
    );
    a.check(
        vec![a.missing(), (Op::Push, Err("timed out".into()))],
        false,
    );
    a.check(read(raw.as_bytes()), true);
}

#[test]
fn failed_lookup_does_not_authorize_an_upload() {
    let a = Assets::new();
    let detail = String::from_utf8(a.missing().1.unwrap().stderr).unwrap();
    for res in [
        Err("timed out".into()),
        reply(None, b"", &detail),
        reply(Some(2), b"", &detail),
        reply(Some(1), b"partial", &detail),
        reply(Some(1), b"", "forbidden: MANIFEST_UNKNOWN"),
        reply(Some(1), b"", &detail.replace(&a.tag, "other")),
        reply(Some(1), b"", &format!("permission denied\n{detail}")),
        reply(Some(1), b"", &format!("timeout: {}: not found", a.tag)),
        ok(b"{}"),
    ] {
        a.check(vec![(Op::Describe, res)], false);
    }
}

#[test]
fn descriptor_must_name_the_exact_manifest() {
    let a = Assets::new();
    let raw = a.manifest.to_string();
    let key = pins::hash(raw.as_bytes());
    for (hash, size) in [
        (key.as_str(), 0),
        ("sha256:xyz", raw.len()),
        ("sha256:1\nref=x", 1),
    ] {
        a.check(vec![descriptor(hash, size)], false);
    }
    for (hash, size, response) in [
        (key.clone(), raw.len() + 1, ok(raw.as_bytes())),
        (pins::hash(b"other"), raw.len(), ok(raw.as_bytes())),
        (
            key.clone(),
            raw.len(),
            reply(Some(1), raw.as_bytes(), "failed"),
        ),
        (key.clone(), raw.len(), Err("timeout".into())),
    ] {
        a.check(
            vec![descriptor(&hash, size), (Op::Fetch(hash), response)],
            false,
        );
    }
    // Each object would otherwise pass a last-key-wins decoder.
    let duplicate_size = format!(r#"{{"size":0,"digest":"{key}","size":{}}}"#, raw.len());
    a.check(vec![(Op::Describe, ok(duplicate_size.as_bytes()))], false);
    let duplicate_digest = raw.replacen(r#""digest":"#, r#""digest":"wrong","digest":"#, 1);
    a.check(read(duplicate_digest.as_bytes()), false);
    a.check(read(raw.as_bytes()), true);
}

#[test]
fn reject_substitutions_even_with_consistent_descriptor() {
    let a = Assets::new();
    for path in [
        "/artifactType",
        "/annotations/org.opencontainers.image.source",
        "/annotations/org.opencontainers.image.revision",
        "/annotations/org.theomega.truth-release.release-digest",
        "/layers/0/digest",
        "/layers/0/mediaType",
        "/layers/0/annotations/org.opencontainers.image.title",
    ] {
        let mut m = a.manifest.clone();
        *m.pointer_mut(path).unwrap() = json!("other");
        a.check(read(m.to_string().as_bytes()), false);
    }
    let l = &a.manifest["layers"][0];
    let mut wrong_size = l.clone();
    wrong_size["size"] = json!(ARCHIVE.len() + 1);
    for layers in [json!([]), json!([l, l]), json!([wrong_size])] {
        let mut m = a.manifest.clone();
        m["layers"] = layers;
        a.check(read(m.to_string().as_bytes()), false);
    }
    let archive = a.dir.path().join(&a.name);
    fs::write(&archive, b"compressed date").unwrap();
    a.check(read(a.manifest.to_string().as_bytes()), false);
    fs::write(&archive, []).unwrap();
    a.check(vec![], false);
    fs::remove_file(&archive).unwrap();
    a.check(vec![], false);
    fs::write(&archive, ARCHIVE).unwrap();
    a.check(read(a.manifest.to_string().as_bytes()), true);
}

#[test]
fn reject_foreign_publication_before_any_oras_call() {
    let mut a = Assets::new();
    let path = a.dir.path().join(RECORD);
    let original: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    a.record = "0".repeat(64);
    a.check(vec![], false);
    for field in [
        "producer_commit",
        "source_commit",
        "bundle_ref",
        "release_digest",
        "schema",
    ] {
        let mut record = original.clone();
        record[field] = json!("b".repeat(40));
        let raw = record.to_string();
        fs::write(&path, &raw).unwrap();
        a.record = pins::hash(raw.as_bytes())[7..].to_string();
        a.check(vec![], false);
    }
}
