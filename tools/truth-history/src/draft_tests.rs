use crate::{
    draft,
    network::{Reply, Result, Transport},
    oci::Build,
    pins,
    reader::{RECORD, REPOSITORY},
};
use serde_json::{json, Value};
use std::{collections::VecDeque, fs, sync::Mutex, time::Duration};
use tempfile::TempDir;

const SOURCE: &str = "3333333333333333333333333333333333333333";
const PRODUCER: &str = "4444444444444444444444444444444444444444";

struct Fixture {
    dir: TempDir,
    tag: String,
    reference: String,
    record: String,
    rows: Vec<Value>,
}

struct Reads<'a> {
    f: &'a Fixture,
    queue: Mutex<VecDeque<(bool, Reply)>>,
}

impl Transport for Reads<'_> {
    fn read(&self, program: &str, args: &[&str], timeout: Duration) -> Result<Reply> {
        assert_eq!(program, "gh");
        assert_eq!(timeout, Duration::from_secs(120));
        let (graphql, response) = self
            .queue
            .lock()
            .unwrap()
            .pop_front()
            .expect("extra API read");
        if graphql {
            assert_eq!(&args[..4], ["api", "graphql", "--include", "-f"]);
            assert!(args[4].contains("release(tagName:$tag){databaseId}"));
            assert_eq!(
                &args[5..],
                [
                    "-f",
                    "owner=the-omega-institute",
                    "-f",
                    "name=trureturing",
                    "-f",
                    &format!("tag={}", self.f.tag)
                ]
            );
        } else {
            assert_eq!(
                args,
                [
                    "api",
                    "--include",
                    &format!("repos/{REPOSITORY}/releases/19")
                ]
            );
        }
        Ok(response)
    }
    fn pause(&self, seconds: u64) {
        assert!((1..=240).contains(&seconds));
    }
}

fn response(value: Value) -> Reply {
    Reply {
        code: Some(0),
        stdout: serde_json::to_vec(&value).unwrap(),
        stderr: vec![],
    }
}
fn graph(release: Value) -> Value {
    json!({"data":{"repository":{"nameWithOwner":REPOSITORY,"release":release}}})
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let hash = "a".repeat(64);
        let id = format!("sha256:{hash}");
        let tag = format!("truth-release-{hash}");
        let archive = format!("{tag}.tar.gz");
        let reference = format!(
            "ghcr.io/{REPOSITORY}/truth-release@sha256:{}",
            "f".repeat(64)
        );
        let record=serde_json::to_vec(&json!({"schema":"truth-release-publication.v1","source_commit":SOURCE,"producer_commit":PRODUCER,"release_digest":id,"bundle_ref":id})).unwrap();
        fs::write(dir.path().join(RECORD), &record).unwrap();
        fs::write(dir.path().join(&archive), b"data").unwrap();
        let rows = vec![
            json!({"name":archive,"state":"uploaded","size":4,"digest":pins::hash(b"data")}),
            json!({"name":RECORD,"state":"uploaded","size":record.len(),"digest":pins::hash(&record)}),
        ];
        Self {
            dir,
            tag,
            reference,
            record: pins::hash(&record)[7..].to_string(),
            rows,
        }
    }
    fn draft(&self) -> Value {
        json!({"tag_name":self.tag,"id":19,"draft":true,"target_commitish":SOURCE,"assets":self.rows})
    }
    fn run(&self, reads: Vec<(bool, Reply)>, writes: &[&str], fail: Option<&str>, success: bool) {
        let io = Reads {
            f: self,
            queue: Mutex::new(reads.into()),
        };
        let mut expected = writes.iter();
        let notes = format!(
            "Truth bundle for {SOURCE}. OCI: {}.\n\n<!-- truth-public-admission-pending -->",
            self.reference
        );
        let build = Build {
            source: SOURCE,
            producer: PRODUCER,
            record: &self.record,
        };
        let archive = format!("{}.tar.gz", self.tag);
        let paths = [self.dir.path().join(&archive), self.dir.path().join(RECORD)];
        let result = draft::publish(
            &io,
            self.dir.path(),
            build,
            &self.reference,
            |command, timeout| {
                assert_eq!(command.get_program(), "gh");
                let op = *expected.next().expect("unexpected write");
                let args: Vec<_> = command.get_args().map(|a| a.to_str().unwrap()).collect();
                let upload = op.starts_with("upload");
                assert_eq!(
                    timeout,
                    Duration::from_secs(if upload { 3600 } else { 180 })
                );
                assert_eq!(
                    &args[..3],
                    [
                        "release",
                        if upload {
                            "upload"
                        } else if op == "delete-record" {
                            "delete-asset"
                        } else {
                            op
                        },
                        &self.tag
                    ]
                );
                assert_eq!(&args[args.len() - 2..], ["--repo", REPOSITORY]);
                let rest = &args[3..args.len() - 2];
                match op {
                    "create" => assert_eq!(
                        rest,
                        [
                            "--draft",
                            "--title",
                            &format!("Truth release {}", "a".repeat(64)),
                            "--notes",
                            &notes
                        ]
                    ),
                    "delete-asset" => assert_eq!(rest, [&archive, "--yes"]),
                    "delete-record" => assert_eq!(rest, [RECORD, "--yes"]),
                    "upload" => assert_eq!(rest, paths.each_ref().map(|p| p.to_str().unwrap())),
                    "upload-archive" => assert_eq!(rest, [paths[0].to_str().unwrap()]),
                    "upload-record" => assert_eq!(rest, [paths[1].to_str().unwrap()]),
                    "edit" => assert_eq!(
                        rest,
                        [
                            "--target",
                            "dev",
                            "--notes",
                            &notes,
                            "--draft=false",
                            "--latest=false"
                        ]
                    ),
                    _ => unreachable!(),
                }
                if Some(op) == fail {
                    if upload {
                        return Err("upload timed out".into());
                    }
                    return Ok(Reply {
                        code: Some(1),
                        stdout: vec![],
                        stderr: b"denied".to_vec(),
                    });
                }
                Ok(response(Value::Null))
            },
        );
        assert!(
            expected.next().is_none() && io.queue.lock().unwrap().is_empty(),
            "{result:?}"
        );
        assert_eq!(result.is_ok(), success, "{result:?}");
    }
}

fn found(rest: Value) -> Vec<(bool, Reply)> {
    vec![
        (true, response(graph(json!({"databaseId":19})))),
        (false, response(rest)),
    ]
}

#[test]
fn only_exact_absence_creates_and_public_is_read_only() {
    let f = Fixture::new();
    let missing = || vec![(true, response(graph(Value::Null)))];
    f.run(missing(), &["create", "upload", "edit"], None, true);
    f.run(missing(), &["create"], Some("create"), false);
    f.run(missing(), &["create", "upload"], Some("upload"), false);
    let mut rest = f.draft();
    rest["draft"] = json!(false);
    f.run(found(rest), &[], None, true);
    for data in [
        json!({}),
        json!({"data":{"repository":{"nameWithOwner":REPOSITORY}}}),
        json!({"data":{"repository":{"nameWithOwner":"other","release":null}}}),
        graph(json!({"databaseId":true})),
        graph(json!({"databaseId":0})),
        json!({"data":graph(Value::Null)["data"],"errors":[{"type":"FORBIDDEN"}]}),
    ] {
        f.run(vec![(true, response(data))], &[], None, false)
    }
}

#[test]
fn inspect_both_names_before_removing_a_starter() {
    let f = Fixture::new();
    let mut rest = f.draft();
    rest["assets"][0]["state"] = json!("starter");
    let writes = ["delete-asset", "upload-archive", "edit"];
    f.run(found(rest.clone()), &writes, None, true);
    f.run(
        found(rest.clone()),
        &writes[..1],
        Some("delete-asset"),
        false,
    );
    f.run(
        found(rest.clone()),
        &writes[..2],
        Some("upload-archive"),
        false,
    );
    for (path, value) in [
        ("/assets/1/digest", json!("wrong")),
        ("/assets/1/size", json!(999)),
        ("/assets/1/state", json!("failed")),
        ("/id", json!(20)),
        ("/tag_name", json!("other")),
        ("/draft", json!("false")),
        ("/assets", Value::Null),
    ] {
        let mut bad = rest.clone();
        *bad.pointer_mut(path).unwrap() = value;
        f.run(found(bad), &[], None, false);
    }
    rest["assets"]
        .as_array_mut()
        .unwrap()
        .push(f.rows[0].clone());
    f.run(found(rest), &[], None, false);
}

#[test]
fn duplicate_fields_cannot_authorize_draft_writes() {
    let f = Fixture::new();
    let mut missing = response(graph(Value::Null));
    missing.stdout = String::from_utf8(missing.stdout)
        .unwrap()
        .replace(
            r#""release":null"#,
            r#""release":{"databaseId":19},"release":null"#,
        )
        .into_bytes();
    f.run(vec![(true, missing)], &[], None, false);

    let mut rest = f.draft();
    rest["assets"][0]["digest"] = json!("conflict");
    let mut reads = found(rest);
    reads[1].1.stdout = std::str::from_utf8(&reads[1].1.stdout)
        .unwrap()
        .replacen(
            r#""state":"uploaded""#,
            r#""state":"uploaded","st\u0061te":"starter""#,
            1,
        )
        .into_bytes();
    f.run(reads, &[], None, false);
}

#[test]
fn resume_after_the_second_starter_delete_fails() {
    let f = Fixture::new();
    let mut rest = f.draft();
    rest["assets"][0]["state"] = json!("starter");
    rest["assets"][1]["state"] = json!("starter");
    f.run(
        found(rest.clone()),
        &["delete-asset", "delete-record"],
        Some("delete-record"),
        false,
    );
    rest["assets"].as_array_mut().unwrap().remove(0);
    f.run(
        found(rest),
        &["delete-record", "upload", "edit"],
        None,
        true,
    );
}

#[test]
fn lost_replies_recover_by_reading_the_draft_before_writing() {
    let f = Fixture::new();
    let mut rest = f.draft();
    rest["assets"].as_array_mut().unwrap().pop();
    f.run(found(rest), &["upload-record", "edit"], None, true);
    f.run(found(f.draft()), &["edit"], Some("edit"), false);
    f.run(found(f.draft()), &["edit"], None, true);
    let mut public = f.draft();
    public["draft"] = json!(false);
    f.run(found(public), &[], None, true);
}

#[test]
fn retry_reads_but_never_repeat_a_write() {
    let f = Fixture::new();
    let exhausted =
        || response(json!({"data":graph(Value::Null)["data"],"errors":[{"type":"RATE_LIMITED"}]}));
    let mut reads = found(f.draft());
    reads.insert(0, (true, exhausted()));
    reads.insert(
        2,
        (
            false,
            Reply {
                code: Some(1),
                stdout: b"HTTP/2.0 429 Too Many Requests\r\nRetry-After: 1\r\n\r\n".to_vec(),
                stderr: vec![],
            },
        ),
    );
    f.run(reads, &["edit"], None, true);
    f.run(
        (0..4).map(|_| (true, exhausted())).collect(),
        &[],
        None,
        false,
    );
    f.run(
        vec![(
            true,
            Reply {
                code: Some(1),
                stdout: vec![],
                stderr: b"forbidden (HTTP 403)".to_vec(),
            },
        )],
        &[],
        None,
        false,
    );
}

#[test]
fn require_the_exact_signed_reference_and_record_before_reads() {
    let mut f = Fixture::new();
    f.reference.push('x');
    f.run(vec![], &[], None, false);
    f.reference.pop();
    f.record = "0".repeat(64);
    f.run(vec![], &[], None, false);
}
