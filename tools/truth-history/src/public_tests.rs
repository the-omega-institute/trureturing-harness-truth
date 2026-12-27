use crate::{
    network::{Reply, Result, Transport},
    pins, public,
    reader::{RECORD, REPOSITORY},
};
use flate2::{write::GzEncoder, Compression};
use serde_json::{json, Value};
use std::{fs, sync::Mutex, time::Duration};

const SOURCE: &str = "1111111111111111111111111111111111111111";
const PRODUCER: &str = "2222222222222222222222222222222222222222";
const SIGNER: &str = "3333333333333333333333333333333333333333";
const TREE: &str = "4444444444444444444444444444444444444444";
const REGISTRY: &str = "ghcr.io/the-omega-institute/trureturing/truth-release";
const WORKFLOW: &str = ".github/workflows/truth-release-publish.yml";
const MEDIA: &str = "application/vnd.theomega.truth-release.bundle.v1";

struct Trial {
    tag: String,
    files: [Vec<u8>; 2],
    release: Value,
    manifest: Value,
    tree: Value,
    proof: Value,
    workflow: String,
    first_workflow: Option<String>,
    throttle: bool,
    curl: Vec<i32>,
    fail_signature: bool,
    calls: Mutex<Vec<String>>,
}

fn archive(records: &[(&str, &[u8], tar::EntryType)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for &(name, bytes, kind) in records {
        let mut h = tar::Header::new_gnu();
        h.set_size(bytes.len() as u64);
        h.set_entry_type(kind);
        h.set_cksum();
        tar.append_data(&mut h, name, bytes).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

impl Trial {
    fn new() -> Self {
        let hash = "a".repeat(64);
        let tag = format!("truth-release-{hash}");
        let id = format!("sha256:{hash}");
        let record=json!({"schema":"truth-release-publication.v1","release_digest":id,"bundle_ref":id,"source_commit":SOURCE,"source_tree":TREE,"producer_commit":PRODUCER}).to_string().into_bytes();
        let tar = archive(&[(RECORD, &record, tar::EntryType::Regular)]);
        let mut t=Self{
            tag:tag.clone(),
            files:[record,tar],
            tree:json!({"sha":SOURCE,"tree":{"sha":TREE}}),
            release:json!({"tag_name":tag,"draft":false,"prerelease":false,"published_at":"2026-12-01T00:00:00Z"}),
            manifest:json!({"artifactType":MEDIA,"annotations":{
                "org.opencontainers.image.source":format!("https://github.com/{REPOSITORY}/commit/{SOURCE}"),
                "org.opencontainers.image.revision":SOURCE,"org.theomega.truth-release.release-digest":id},
                "layers":[{"mediaType":format!("{MEDIA}+tar+gzip"),"annotations":{"org.opencontainers.image.title":format!("{tag}.tar.gz")}}]}),
            workflow:format!("env:\n  TRUTH_TOOLS_COMMIT: {PRODUCER}\njobs:\n  publish:\n    steps:\n      - name: Truth\n        uses: actions/checkout@v7\n        with:\n          repository: the-omega-institute/trureturing-harness-truth\n          ref: ${{{{ env.TRUTH_TOOLS_COMMIT }}}}\n"),
            first_workflow: None, throttle: false,
            proof:json!([{"verificationResult":{"signature":{"certificate":{"buildSignerDigest":SIGNER}},"statement":{}}}]),
            curl:vec![],fail_signature:false,calls:Mutex::default()
        };
        t.bind();
        t
    }

    fn bind(&mut self) {
        let names = [RECORD.to_owned(), format!("{}.tar.gz", self.tag)];
        let rows:Vec<_>=self.files.iter().zip(names).map(|(bytes,name)|json!({"name":name,"digest":pins::hash(bytes),"size":bytes.len(),"state":"uploaded"})).collect();
        self.release["assets"] = json!(rows);
        for key in ["digest", "size"] {
            self.manifest["layers"][0][key] = rows[1][key].clone();
        }
        self.sign();
    }

    fn sign(&mut self) {
        let digest = pins::hash(self.manifest.to_string().as_bytes());
        self.release["body"] = json!(format!("OCI: {REGISTRY}@{digest}."));
        self.proof[0]["verificationResult"]["statement"]["subject"] =
            json!([{"name":REGISTRY,"digest":{"sha256":&digest[7..]}}]);
    }

    fn check(&self, ok: bool) -> Vec<String> {
        let temp = tempfile::tempdir().unwrap();
        let mut out = Vec::new();
        let result = public::verify(self, &self.tag, SOURCE, temp.path(), &mut out);
        assert_eq!(result.is_ok(), ok, "{result:?}");
        if ok {
            let digest = pins::hash(self.manifest.to_string().as_bytes());
            let record = pins::hash(&self.files[0]);
            assert_eq!(String::from_utf8(out).unwrap(),format!("tag={}\nsource={SOURCE}\nproducer={PRODUCER}\nreference={REGISTRY}@{digest}\nrecord_sha256={}\n",self.tag,&record[7..]));
        } else {
            assert!(out.is_empty());
        }
        std::mem::take(&mut self.calls.lock().unwrap())
    }
}

impl Transport for Trial {
    fn pause(&self, seconds: u64) {
        assert!(self.throttle);
        assert_eq!(seconds, 900);
        self.calls.lock().unwrap().push("pause".into());
    }
    fn read(&self, program: &str, args: &[&str], _: Duration) -> Result<Reply> {
        let mut calls = self.calls.lock().unwrap();
        let mut code = 0;
        let stdout = match (program, args) {
            ("gh", ["api", "--include", path]) if path.ends_with(&self.tag) => {
                assert_eq!(
                    *path,
                    format!("repos/{REPOSITORY}/releases/tags/{}", self.tag)
                );
                calls.push("release".into());
                self.release.to_string().into_bytes()
            }
            ("gh", ["api", "--include", path]) => {
                assert_eq!(*path, format!("repos/{REPOSITORY}/git/commits/{SOURCE}"));
                calls.push("commit".into());
                self.tree.to_string().into_bytes()
            }
            ("curl", _) => {
                assert_eq!(args[0], "--disable");
                for pair in [
                    ["--proto", "=https"],
                    ["--proto-redir", "=https"],
                    ["--retry", "3"],
                ] {
                    assert!(args.windows(2).any(|p| p == pair));
                }
                let idx = calls.iter().filter(|c| c.starts_with("curl")).count();
                let url = args.last().unwrap();
                let k = usize::from(!url.ends_with(RECORD));
                let name = if k == 0 {
                    RECORD.to_owned()
                } else {
                    format!("{}.tar.gz", self.tag)
                };
                assert_eq!(
                    *url,
                    format!(
                        "https://github.com/{REPOSITORY}/releases/download/{}/{name}",
                        self.tag
                    )
                );
                calls.push(
                    if args.contains(&"--http1.1") {
                        "curl1"
                    } else {
                        "curl"
                    }
                    .into(),
                );
                code = *self.curl.get(idx).unwrap_or(&0);
                if code == 0 {
                    fs::write(args[args.len() - 2], &self.files[k])?;
                }
                Vec::new()
            }
            ("oras", ["manifest", "fetch", "--output", "-", reference]) => {
                assert!(reference.starts_with(&format!("{REGISTRY}@sha256:")));
                calls.push("manifest".into());
                self.manifest.to_string().into_bytes()
            }
            ("gh", ["attestation", ..]) => {
                let digest = pins::hash(self.manifest.to_string().as_bytes());
                assert_eq!(
                    args,
                    [
                        "attestation",
                        "verify",
                        &format!("oci://{REGISTRY}@{digest}"),
                        "--repo",
                        REPOSITORY,
                        "--source-ref",
                        "refs/heads/dev",
                        "--cert-identity",
                        &format!("https://github.com/{REPOSITORY}/{WORKFLOW}@refs/heads/dev"),
                        "--format",
                        "json"
                    ]
                );
                calls.push("proof".into());
                if self.fail_signature {
                    code = 1;
                }
                self.proof.to_string().into_bytes()
            }
            ("gh", ["api", "--include", "-H", "Accept: application/vnd.github.raw+json", path]) => {
                if let Some(first) = &self.first_workflow {
                    if *path == format!("repos/{REPOSITORY}/contents/{WORKFLOW}?ref={TREE}") {
                        calls.push("first".into());
                        return Ok(Reply {
                            code: Some(0),
                            stdout: first.as_bytes().to_vec(),
                            stderr: vec![],
                        });
                    }
                }
                assert_eq!(
                    *path,
                    format!("repos/{REPOSITORY}/contents/{WORKFLOW}?ref={SIGNER}")
                );
                calls.push("workflow".into());
                if self.throttle && !calls.iter().any(|c| c == "pause") {
                    code = 1;
                    b"HTTP/2 403 Forbidden\r\nRetry-After: 900\r\n\r\n{}".to_vec()
                } else {
                    format!(
                        "HTTP/2 200 OK\r\nContent-Type: application/vnd.github.raw+json\r\n\r\n{}",
                        self.workflow
                    )
                    .into_bytes()
                }
            }
            _ => panic!("unexpected command {program} {args:?}"),
        };
        Ok(Reply {
            code: Some(code),
            stdout,
            stderr: vec![],
        })
    }
}

#[test]
fn certified_workflow_honors_the_server_retry_window() {
    let mut t = Trial::new();
    t.throttle = true;
    assert!(t
        .check(true)
        .ends_with(&["workflow".into(), "pause".into(), "workflow".into()]));
}

#[test]
fn malformed_first_producer_cannot_be_rescued_by_a_second_signature() {
    let mut t = Trial::new();
    let mut first = t.proof[0].clone();
    first["verificationResult"]["signature"]["certificate"]["buildSignerDigest"] = json!(TREE);
    t.proof.as_array_mut().unwrap().insert(0, first);
    for workflow in [
        t.workflow.replace(PRODUCER, "dynamic"),
        t.workflow.replace("ref:", "other:"),
        t.workflow.replace("env:", "other:"),
        t.workflow.replace("trureturing-harness-truth", "another"),
        format!("{}        TRUTH_TOOLS_COMMIT: {TREE}\n", t.workflow),
        t.workflow.repeat(2),
    ] {
        t.first_workflow = Some(workflow);
        assert_eq!(t.check(false).last().unwrap(), "first");
    }
    t.first_workflow = Some(t.workflow.replace(PRODUCER, SIGNER));
    assert!(t
        .check(true)
        .ends_with(&["first".into(), "workflow".into()]));
}

#[test]
fn read_both_files_before_reporting_the_verified_subject() {
    let mut t = Trial::new();
    t.release["assets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"other"}));
    assert_eq!(
        t.check(true),
        ["release", "curl", "commit", "curl", "manifest", "proof", "workflow"]
    );
    t.curl = vec![92, 0, 92, 0];
    assert_eq!(
        t.check(true),
        ["release", "curl", "curl1", "commit", "curl", "curl1", "manifest", "proof", "workflow"]
    );
    t.curl = vec![92, 92];
    assert_eq!(t.check(false), ["release", "curl", "curl1"]);
    t.curl = vec![22];
    assert_eq!(t.check(false), ["release", "curl"]);
}

#[test]
fn missing_or_conflicting_rows_stop_before_transport() {
    for (field, value) in [
        ("/draft", json!(true)),
        ("/prerelease", json!(true)),
        ("/published_at", Value::Null),
        ("/tag_name", json!("wrong")),
        ("/assets/0/state", json!("starter")),
        ("/assets/1/state", Value::Null),
        ("/assets/0/size", json!("12")),
        ("/assets/1/digest", json!("bad")),
    ] {
        let mut t = Trial::new();
        *t.release.pointer_mut(field).unwrap() = value;
        assert_eq!(t.check(false), ["release"]);
    }
    for k in 0..2 {
        let mut t = Trial::new();
        let rows = t.release["assets"].as_array_mut().unwrap();
        rows.push(rows[k].clone());
        assert_eq!(t.check(false), ["release"]);
        let mut t = Trial::new();
        t.release["assets"].as_array_mut().unwrap().remove(k);
        assert_eq!(t.check(false), ["release"]);
        let mut t = Trial::new();
        t.files[k][0] ^= 1;
        assert_eq!(t.check(false).last().unwrap(), "curl");
    }
}

#[test]
fn tree_layer_subject_and_certified_literal_are_all_required() {
    let mut t = Trial::new();
    t.tree["tree"]["sha"] = json!(SIGNER);
    assert_eq!(t.check(false).last().unwrap(), "commit");
    let mut t = Trial::new();
    t.manifest["layers"][0]["digest"] = json!(pins::hash(b"other"));
    t.sign();
    assert_eq!(t.check(false).last().unwrap(), "manifest");
    let mut t = Trial::new();
    t.manifest["annotations"]["unused"] = json!(true);
    assert_eq!(t.check(false).last().unwrap(), "manifest");
    let mut t = Trial::new();
    t.fail_signature = true;
    assert_eq!(t.check(false).last().unwrap(), "proof");
    t.fail_signature = false;
    t.check(true);
    let mut t = Trial::new();
    t.proof[0]["verificationResult"]["statement"]["subject"][0]["name"] = json!("other");
    assert_eq!(t.check(false).last().unwrap(), "proof");
    let mut t = Trial::new();
    for workflow in [
        t.workflow.replace(PRODUCER, SIGNER),
        t.workflow.replace("ref:", "other:"),
        t.workflow.repeat(2),
    ] {
        t.workflow = workflow;
        assert_eq!(t.check(false).last().unwrap(), "workflow");
    }
}

#[test]
fn ambiguous_references_and_invalid_signers_fail_without_outputs() {
    let mut t = Trial::new();
    let original = t.release["body"].clone();
    for body in [
        String::new(),
        format!("{original} {REGISTRY}@{}", pins::hash(b"other")),
    ] {
        t.release["body"] = json!(body);
        assert_eq!(t.check(false).last().unwrap(), "curl");
    }
    t.release["body"] = original;
    t.proof[0]["verificationResult"]["signature"]["certificate"]["buildSignerDigest"] =
        json!("dev");
    assert_eq!(t.check(false).last().unwrap(), "proof");
    t.proof[0]["verificationResult"]["signature"]["certificate"]["buildSignerDigest"] =
        json!(SIGNER);
    t.proof.as_array_mut().unwrap().insert(
        0,
        json!({"verificationResult":{"statement":{"subject":[]}}}),
    );
    t.check(true);
}

#[test]
fn publication_record_must_be_unique_regular_and_equal() {
    use tar::EntryType::{Regular, Symlink};
    let mut t = Trial::new();
    let record = t.files[0].clone();
    let mut wrong = record.clone();
    wrong[0] ^= 1;
    for bytes in [
        archive(&[("other", &record, Regular)]),
        archive(&[(RECORD, &record, Regular), (RECORD, &record, Regular)]),
        archive(&[(RECORD, &record, Symlink)]),
        archive(&[(RECORD, &wrong, Regular)]),
        archive(&[(RECORD, &record[..12], Regular)]),
        [
            archive(&[(RECORD, &record, Regular)]),
            archive(&[(RECORD, &record, Regular)]),
        ]
        .concat(),
    ] {
        t.files[1] = bytes;
        t.bind();
        assert_eq!(t.check(false).last().unwrap(), "workflow");
    }
    t.files[1] = archive(&[(RECORD, &record, Regular)]);
    t.bind();
    t.check(true);
}
