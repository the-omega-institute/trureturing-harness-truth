use crate::{
    latest::{advance, edit, promote, Edit, Order, Recovery},
    network::{Reply, Result, Transport},
    pins,
    reader::{CUTOVER, PENDING, RECORD, REPOSITORY},
};
use serde_json::{json, Value};
use std::{fs, sync::Mutex, time::Duration};

const SOURCE: &str = "1111111111111111111111111111111111111111";
const OLD: &str = "2222222222222222222222222222222222222222";
const OTHER: &str = "3333333333333333333333333333333333333333";
const REGISTRY: &str = "ghcr.io/the-omega-institute/trureturing/truth-release";
const MEDIA: &str = "application/vnd.theomega.truth-release.bundle.v1";
const SIGNER: &str = "4444444444444444444444444444444444444444";

struct State {
    candidate: Value,
    latest: Value,
    writes: Vec<Vec<String>>,
    reads: usize,
    pauses: Vec<u64>,
    proof: usize,
}

struct Run {
    dir: tempfile::TempDir,
    tag: String,
    reference: String,
    manifest: Value,
    old: Vec<u8>,
    state: Mutex<State>,
    dev: &'static str,
    relation: &'static str,
    deny: bool,
    lost: bool,
    throttled: bool,
    bad_signature: bool,
    ambiguous: bool,
    history: Vec<(String, String)>,
}

fn record(tag: &str, source: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({"schema":"truth-release-publication.v1","source_commit":source,"release_digest":format!("sha256:{}",&tag[14..]),"producer_commit":OTHER,"source_tree":SIGNER})).unwrap()
}
fn asset(name: &str, bytes: &[u8]) -> Value {
    json!({"state":"uploaded","name":name,"size":bytes.len(),"digest":pins::hash(bytes)})
}
fn release(tag: &str, id: u64, bytes: &[u8], reference: &str) -> Value {
    json!({"tag_name":tag,"id":id,"draft":false,"prerelease":false,"published_at":"2026-12-23T00:00:00Z",
      "body":format!("OCI: {reference}.\n\n{PENDING}"),"assets":[asset(RECORD, bytes),asset(&format!("{tag}.tar.gz"),b"archive")]})
}

impl Run {
    fn new(prior: &str) -> Self {
        let tag = format!("truth-release-{}", "a".repeat(64));
        let reference = format!("{REGISTRY}@{}", pins::hash(b"candidate"));
        let dir = tempfile::tempdir().unwrap();
        let bytes = record(&tag, SOURCE);
        fs::write(dir.path().join(RECORD), &bytes).unwrap();
        fs::write(dir.path().join(format!("{tag}.tar.gz")), b"archive").unwrap();
        let candidate = release(&tag, 12, &bytes, &reference);
        let old = record(CUTOVER, prior);
        let layer = asset(&format!("{CUTOVER}.tar.gz"), b"archive");
        let manifest = json!({"artifactType":MEDIA,"annotations":{
            "org.opencontainers.image.source":format!("https://github.com/{REPOSITORY}/commit/{prior}"),
            "org.opencontainers.image.revision":prior,"org.theomega.truth-release.release-digest":format!("sha256:{}",&CUTOVER[14..])},
            "layers":[{"mediaType":format!("{MEDIA}+tar+gzip"),"annotations":{"org.opencontainers.image.title":layer["name"]},"size":layer["size"],"digest":layer["digest"]}]});
        let latest = release(
            CUTOVER,
            9,
            &old,
            &format!("{REGISTRY}@{}", pins::hash(manifest.to_string().as_bytes())),
        );
        let state = Mutex::new(State {
            candidate,
            latest,
            writes: vec![],
            reads: 0,
            pauses: vec![],
            proof: 0,
        });
        let history = vec![(tag.clone(), SOURCE.into()), (CUTOVER.into(), prior.into())];
        Self {
            dir,
            tag,
            reference,
            manifest,
            old,
            state,
            history,
            dev: "ahead",
            relation: "ahead",
            deny: false,
            lost: false,
            throttled: false,
            bad_signature: false,
            ambiguous: false,
        }
    }
    fn check(&self, expected: bool, writes: usize) {
        let result = promote(self, self.dir.path(), &self.tag, SOURCE, &self.reference);
        assert_eq!(result.is_ok(), expected, "{result:?}");
        assert_eq!(self.state.lock().unwrap().writes.len(), writes);
    }
    fn other_product(&mut self) {
        self.state.get_mut().unwrap().latest = json!({"tag_name":"lean-modules-example-report","id":77,"draft":false,"prerelease":false,"published_at":"2026-12-24T00:00:00Z"});
    }
}

impl Transport for Run {
    fn pause(&self, delay: u64) {
        self.state.lock().unwrap().pauses.push(delay);
    }
    fn read(&self, program: &str, args: &[&str], _: Duration) -> Result<Reply> {
        let mut s = self.state.lock().unwrap();
        let mut code = 0;
        let digest = pins::hash(self.manifest.to_string().as_bytes());
        let bytes = match (program, args) {
            ("gh", ["api", "--include", p])
                if *p == format!("repos/{REPOSITORY}/releases/tags/{}", self.tag) =>
            {
                s.candidate.to_string().into_bytes()
            }
            ("gh", ["api", "--include", p])
                if *p == format!("repos/{REPOSITORY}/releases/latest") =>
            {
                s.reads += 1;
                if s.reads == 2 && self.throttled {
                    code = 1;
                    b"HTTP/2 429 Too Many Requests\r\nRetry-After: 2\r\n\r\n{}".to_vec()
                } else if s.reads == 2 && self.lost {
                    return Err("missing readback".into());
                } else {
                    s.latest.to_string().into_bytes()
                }
            }
            ("gh", ["api", "--include", p]) if p.contains("/compare/") => {
                let value = if *p == format!("repos/{REPOSITORY}/compare/{SOURCE}...dev?per_page=1")
                {
                    self.dev
                } else {
                    assert_eq!(
                        *p,
                        format!("repos/{REPOSITORY}/compare/{OLD}...{SOURCE}?per_page=1")
                    );
                    self.relation
                };
                json!({"status":value}).to_string().into_bytes()
            }
            (
                "gh",
                ["api", p, "--method", "PATCH", "-f", "target_commitish=dev", "-f", body, rest @ ..],
            ) => {
                assert_eq!(*p, format!("repos/{REPOSITORY}/releases/12"));
                assert_eq!(*body, format!("body=OCI: {}", self.reference));
                assert!(matches!(
                    rest,
                    [] | ["-f", "make_latest=true"] | ["-f", "make_latest=false"]
                ));
                s.writes.push(args.iter().map(|a| a.to_string()).collect());
                if self.deny {
                    code = 1;
                    b"HTTP/2 429 Too Many Requests\r\nRetry-After: 2\r\n\r\n{}".to_vec()
                } else {
                    s.candidate["body"] = json!(body.strip_prefix("body=").unwrap());
                    if rest != ["-f", "make_latest=false"] {
                        s.latest = s.candidate.clone();
                    }
                    s.candidate.to_string().into_bytes()
                }
            }
            ("curl", ["--disable", .., "--output", dst, url]) => {
                assert_eq!(
                    *url,
                    format!("https://github.com/{REPOSITORY}/releases/download/{CUTOVER}/{RECORD}")
                );
                fs::write(dst, &self.old)?;
                vec![]
            }
            ("oras", ["manifest", "fetch", "--output", "-", name]) => {
                assert_eq!(*name, format!("{REGISTRY}@{digest}"));
                self.manifest.to_string().into_bytes()
            }
            ("gh", ["attestation", "verify", reference, ..]) => {
                assert_eq!(*reference, format!("oci://{REGISTRY}@{digest}"));
                s.proof += 1;
                if self.bad_signature {
                    code = 1;
                }
                json!([{"verificationResult":{"signature":{"certificate":{"buildSignerDigest":SIGNER}},
                  "statement":{"subject":[{"name":REGISTRY,"digest":{"sha256":&digest[7..]}}]}}}]).to_string().into_bytes()
            }
            ("gh", ["api", "--include", "-H", _, p]) => {
                assert!(p.ends_with(&format!("?ref={SIGNER}")));
                format!("env:\n  TRUTH_TOOLS_COMMIT: {OTHER}\njobs:\n  build:\n    steps:\n      - name: Truth\n        uses: actions/checkout@v7\n        with:\n          repository: the-omega-institute/trureturing-harness-truth\n          ref: ${{{{ env.TRUTH_TOOLS_COMMIT }}}}\n").into_bytes()
            }
            ("gh", ["api", "graphql", "--include", ..]) => {
                let rows:Vec<_>=self.history.iter().enumerate().map(|(i,(tag,src))|{
                    json!({"tagName":tag,"isDraft":false,"isPrerelease":false,"description":PENDING,
                    "publishedAt":format!("2026-12-{}T00:00:00Z",24-i),
                    "releaseAssets":{"nodes":[asset(RECORD,&record(tag,src))]}})
                }).collect();
                let raw=json!({"data":{"repository":{"releases":{"nodes":rows,"pageInfo":{"hasNextPage":false}}}}}).to_string();
                if self.ambiguous {
                    raw.replacen(r#""isDraft":false"#, r#""isDraft":false,"isDraft":true"#, 1)
                        .into_bytes()
                } else {
                    raw.into_bytes()
                }
            }
            ("curl", ["--fail", .., url]) => {
                let (tag, src) = self
                    .history
                    .iter()
                    .find(|(tag, _)| url.ends_with(&format!("/{tag}/{RECORD}")))
                    .unwrap();
                record(tag, src)
            }
            _ => panic!("unexpected call {program} {args:?}"),
        };
        Ok(Reply {
            code: Some(code),
            stdout: bytes,
            stderr: vec![],
        })
    }
}
#[test]
fn edit_once_then_read_only_even_after_a_lost_response() {
    for lost in [false, true] {
        let mut t = Run::new(OLD);
        t.lost = lost;
        t.throttled = !lost;
        t.check(!lost, 1);
        {
            let s = t.state.get_mut().unwrap();
            assert_eq!(s.latest["tag_name"], t.tag);
            assert_eq!(s.proof, 1);
            assert_eq!(s.writes[0].last().unwrap(), "make_latest=true");
            if !lost {
                assert_eq!(s.pauses, [2]);
                assert_eq!(s.reads, 3);
            }
            assert!(!s.candidate["body"].as_str().unwrap().contains(PENDING));
        }
        t.check(true, 1);
    }
}

#[test]
fn rate_limited_edit_is_never_retried_inside_an_invocation() {
    let mut t = Run::new(OLD);
    t.deny = true;
    t.check(false, 1);
    let state = t.state.get_mut().unwrap();
    assert!(state.pauses.is_empty());
    assert_eq!(state.latest["id"], 9);
    assert!(state.candidate["body"].as_str().unwrap().contains(PENDING));
    t.deny = false;
    t.check(true, 2);
}

#[test]
fn preserve_newer_or_equal_source_and_finish_pending_same_release_once() {
    for prior in [SOURCE, OLD] {
        let mut t = Run::new(prior);
        t.relation = "behind";
        t.check(true, 1);
        t.check(true, 1);
        let s = t.state.get_mut().unwrap();
        assert_eq!(s.latest["id"], 9);
        assert_eq!(s.writes[0].last().unwrap(), "make_latest=false");
    }
    let mut t = Run::new(OLD);
    let s = t.state.get_mut().unwrap();
    s.latest = s.candidate.clone();
    t.dev = "identical";
    t.check(true, 1);
    t.check(true, 1);
    let s = t.state.get_mut().unwrap();
    assert!(!s.writes[0].iter().any(|v| v.starts_with("make_latest")));
    assert_eq!(s.proof, 0);
}

#[test]
fn reject_tampering_missing_rows_identity_conflicts_and_off_dev() {
    for i in 0..18 {
        let mut t = Run::new(OLD);
        let s = t.state.get_mut().unwrap();
        match i {
            0 => s.candidate["draft"] = json!(true),
            1 => s.candidate["tag_name"] = json!(CUTOVER),
            2 => s.candidate["assets"][1]["size"] = json!(999),
            3 => s.candidate["assets"][0]["state"] = json!("starter"),
            4 => {
                s.candidate["assets"].as_array_mut().unwrap().pop();
            }
            5 => {
                let row = s.candidate["assets"][0].clone();
                s.candidate["assets"].as_array_mut().unwrap().push(row);
            }
            6 => s.candidate["body"] = json!(format!("OCI: {REGISTRY}@{}", pins::hash(b"changed"))),
            7 => fs::write(t.dir.path().join(format!("{}.tar.gz", t.tag)), b"changed").unwrap(),
            8 => s.latest["id"] = json!(12),
            9 => t.relation = "diverged",
            10 => t.dev = "behind",
            11 => t.bad_signature = true,
            12 => s.latest["assets"][1]["digest"] = json!(pins::hash(b"other")),
            13 => {
                s.latest = s.candidate.clone();
                s.latest["assets"][0]["size"] = json!(3);
            }
            14 => {
                s.latest = s.candidate.clone();
                s.latest["body"] = json!("changed");
            }
            15 => s.latest["tag_name"] = json!("truth-release-broken"),
            16 => s.latest["tag_name"] = json!(t.tag),
            _ => {
                t.old = record(CUTOVER, OTHER);
                s.latest["assets"][0] = asset(RECORD, &t.old);
            }
        }
        t.check(false, 0);
    }
}

#[test]
fn ambiguous_history_cannot_hide_a_newer_release() {
    let mut t = Run::new(OLD);
    t.other_product();
    t.history.insert(
        0,
        (format!("truth-release-{}", "b".repeat(64)), SOURCE.into()),
    );
    t.ambiguous = true;
    t.check(false, 0);
    t.ambiguous = false;
    t.check(false, 0);
    t.history.remove(0);
    t.check(true, 1);
}

#[test]
fn only_the_verified_leading_candidate_can_reclaim_another_products_latest() {
    for i in 0..7 {
        let mut t = Run::new(OLD);
        t.other_product();
        let same = (
            format!("truth-release-{}", "e".repeat(64)),
            SOURCE.to_owned(),
        );
        match i {
            0 => t.history.insert(1, same),
            1 => t.history.insert(0, same),
            2 => t.relation = "behind",
            3 => t.relation = "diverged",
            4 => {
                t.history.remove(0);
            }
            5 => t.history[0].1 = OTHER.into(),
            _ => {
                t.history.pop();
            }
        }
        t.check(i == 0, usize::from(i == 0));
        if i == 0 {
            t.check(true, 1);
        }
    }
    assert_eq!(
        advance(Recovery::Found, true, true, Order::Equal),
        Recovery::Reject
    );
    assert_eq!(edit(Order::Invalid, false, false), Edit::Reject);
}
