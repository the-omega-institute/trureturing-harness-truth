use super::{network::*, reader::*};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Default)]
struct Mock {
    pages: Mutex<Vec<Value>>,
    records: Vec<(String, Vec<u8>)>,
    comparisons: Mutex<Vec<String>>,
    queries: Mutex<usize>,
    calls: Mutex<Vec<String>>,
    sleeps: Mutex<Vec<u64>>,
    limits: usize,
    fail: bool,
}

impl Transport for Mock {
    fn read(&self, program: &str, argv: &[&str], timeout: Duration) -> Result<Reply> {
        assert_eq!(timeout, Duration::from_secs(120));
        let mut status = 0;
        let mut body = Vec::new();
        match program {
            "curl" => {
                assert_eq!(
                    &argv[..argv.len() - 1],
                    [
                        "--fail",
                        "--location",
                        "--silent",
                        "--show-error",
                        "--retry",
                        "3",
                        "--"
                    ]
                );
                let url = argv.last().unwrap();
                let suffix = url
                    .strip_prefix(
                        "https://github.com/the-omega-institute/trureturing/releases/download/",
                    )
                    .unwrap();
                let tag = suffix
                    .strip_suffix("/truth-release-publication.v1.json")
                    .unwrap();
                self.calls.lock().unwrap().push(tag.to_owned());
                body = self
                    .records
                    .iter()
                    .find(|(t, _)| t == tag)
                    .unwrap()
                    .1
                    .clone();
            }
            "gh" if argv.starts_with(&["api", "graphql", "--include"]) => {
                let mut q = self.queries.lock().unwrap();
                *q += 1;
                assert!(
                    argv.contains(&"owner=the-omega-institute")
                        && argv.contains(&"name=trureturing")
                );
                if *q <= self.limits {
                    body.extend_from_slice(
                        b"HTTP/2 429 Too Many Requests\r\nRetry-After: 1\r\n\r\n{}",
                    );
                    status = 1;
                } else {
                    let page = self.pages.lock().unwrap().remove(0);
                    body = serde_json::to_vec(&json!({"data":{"repository":{"releases":page}}}))
                        .unwrap();
                }
            }
            "gh" => {
                assert_eq!(&argv[..2], ["api", "--include"]);
                let path = argv[2]
                    .strip_prefix("repos/the-omega-institute/trureturing/compare/")
                    .unwrap();
                self.comparisons.lock().unwrap().push(path.to_owned());
                if self.fail {
                    return Err("unavailable".into());
                }
                body = serde_json::to_vec(
                    &json!({"status":if path.starts_with('a'){"ahead"}else{"diverged"}}),
                )
                .unwrap();
            }
            _ => panic!("unexpected executable"),
        }
        Ok(Reply {
            code: Some(status),
            stdout: body,
            stderr: Vec::new(),
        })
    }
    fn pause(&self, seconds: u64) {
        self.sleeps.lock().unwrap().push(seconds)
    }
}

fn page(rows: Vec<Value>, next: bool) -> Value {
    json!({"nodes":rows,"pageInfo":{"hasNextPage":next,"endCursor":"cursor"}})
}

fn fixture() -> Mock {
    let mut mock = Mock::default();
    let mut rows = Vec::new();
    for c in ["b", "c", "a", "e"] {
        let tag = if c == "a" {
            CUTOVER.to_string()
        } else {
            format!("truth-release-{}", c.repeat(64))
        };
        let record=serde_json::to_vec(&json!({"schema":"truth-release-publication.v1","source_commit":c.repeat(40),"release_digest":format!("sha256:{}",&tag[14..])})).unwrap();
        rows.push(json!({"tagName":tag,"publishedAt":format!("2026-01-0{}T00:00:00Z",4-rows.len()),"isDraft":false,"isPrerelease":false,
            "description":if c=="b"{"<!-- truth-public-admission-pending -->"}else{""},
            "releaseAssets":{"nodes":[{"name":"truth-release-publication.v1.json","size":record.len(),"digest":format!("sha256:{:x}",Sha256::digest(&record))}]}}));
        mock.records.push((tag, record));
    }
    let second = rows.split_off(2);
    *mock.pages.lock().unwrap() = vec![page(rows, true), page(second, false)];
    mock
}

#[test]
fn latest_eligible_ancestor_and_no_archival_record() {
    let m = fixture();
    let prev = select(&m, &"d".repeat(40), true).unwrap();
    assert!(matches!(prev,Selection::Previous(r) if r.source_commit=="a".repeat(40)));
    let requests = m.comparisons.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with('c') && requests[1].starts_with('a'));
    assert_eq!(m.calls.lock().unwrap().len(), 3);
}
#[test]
fn exact_match_even_pending_beats_ancestor() {
    for id in ["b", "a"] {
        let m = Mock {
            fail: true,
            ..fixture()
        };
        assert!(matches!(
            select(&m, &id.repeat(40), true).unwrap(),
            Selection::Existing(_)
        ));
        assert!(m.comparisons.lock().unwrap().is_empty());
    }
}
#[test]
fn retry_never_compares_and_builder_fails_closed() {
    let retry = Mock {
        fail: true,
        ..fixture()
    };
    assert!(matches!(
        select(&retry, &"d".repeat(40), false).unwrap(),
        Selection::None
    ));
    assert!(retry.comparisons.lock().unwrap().is_empty());
    assert!(select(
        &Mock {
            fail: true,
            ..fixture()
        },
        &"d".repeat(40),
        true
    )
    .is_err());
}
#[test]
fn corrupt_evidence_rejected_before_reuse() {
    for build in [false, true] {
        let mut m = fixture();
        m.records[0].1.push(0);
        assert!(select(&m, &"b".repeat(40), build).is_err());
        assert!(m.comparisons.lock().unwrap().is_empty());
    }
}
#[test]
fn no_cutover_or_cursor_cycle_stops_before_download() {
    for flag in [false, true] {
        let m = fixture();
        m.pages.lock().unwrap()[1] = page(vec![], flag);
        assert!(history(&m).is_err());
        assert!(m.calls.lock().unwrap().is_empty());
    }
}
#[test]
fn bounded_retry_and_ordered_history() {
    let m = Mock {
        limits: 1,
        ..fixture()
    };
    let h = history(&m).unwrap();
    assert_eq!(
        h.iter()
            .map(|r| r.source_commit.chars().next().unwrap())
            .collect::<String>(),
        "bca"
    );
    assert_eq!(*m.sleeps.lock().unwrap(), [1]);
    let stop = Mock {
        limits: 5,
        ..fixture()
    };
    assert!(history(&stop).is_err());
    assert_eq!(*stop.queries.lock().unwrap(), 4);
}

#[test]
fn wrong_source_format_does_no_io() {
    let m = fixture();
    assert!(select(&m, "dev", true).is_err());
    assert_eq!(*m.queries.lock().unwrap(), 0);
}

#[test]
fn metadata_filtered_before_records_and_pending_only_is_cold() {
    let m = fixture();
    {
        let mut pages = m.pages.lock().unwrap();
        pages[0]["nodes"][0]["isDraft"] = json!(true);
        pages[0]["nodes"][1]["isPrerelease"] = json!(true);
        pages[1]["nodes"][0]["description"] = json!("<!-- truth-public-admission-pending -->");
    }
    assert!(matches!(
        select(&m, &"d".repeat(40), true).unwrap(),
        Selection::None
    ));
    assert_eq!(m.calls.lock().unwrap().as_slice(), [CUTOVER]);
    assert!(m.comparisons.lock().unwrap().is_empty());
}

#[test]
fn published_tag_does_not_override_bad_record_even_with_a_matching_digest() {
    for (field, bad) in [
        ("schema", "unknown"),
        ("source_commit", "dev"),
        ("release_digest", "sha256:wrong"),
    ] {
        let mut m = fixture();
        let bytes = &mut m.records[0].1;
        let mut record: Value = serde_json::from_slice(bytes).unwrap();
        record[field] = json!(bad);
        *bytes = serde_json::to_vec(&record).unwrap();
        {
            let mut pages = m.pages.lock().unwrap();
            let asset = &mut pages[0]["nodes"][0]["releaseAssets"]["nodes"][0];
            asset["size"] = json!(bytes.len());
            asset["digest"] = json!(format!("sha256:{:x}", Sha256::digest(bytes)));
        }
        assert!(select(&m, &"b".repeat(40), false).is_err());
    }
}
#[test]
fn duplicate_asset_fails_and_clean_retry_is_accepted() {
    let m = fixture();
    {
        let mut pages = m.pages.lock().unwrap();
        let list = pages[0]["nodes"][0]["releaseAssets"]["nodes"]
            .as_array_mut()
            .unwrap();
        list.push(list[0].clone());
    }
    assert!(history(&m).is_err());
    let rows = serde_json::to_value(history(&fixture()).unwrap()).unwrap();
    assert_eq!(
        rows[0],
        json!({"tagName":format!("truth-release-{}","b".repeat(64)),"source_commit":"b".repeat(40),"pending":true})
    );
}
#[test]
fn exact_record_ends_the_scan_before_an_unrelated_older_failure() {
    let mut m = fixture();
    m.records[1].1.clear();
    assert!(matches!(
        select(&m, &"b".repeat(40), false).unwrap(),
        Selection::Existing(_)
    ));
}

#[test]
fn flush_failure_is_a_failed_handoff() {
    struct Full;
    impl std::io::Write for Full {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("full"))
        }
    }
    let data = history(&fixture()).unwrap();
    assert!(write_history(Full, &data).is_err());
    let mut out = Vec::new();
    write_history(&mut out, &data).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&out).unwrap(),
        serde_json::to_value(data).unwrap()
    );
}

#[test]
fn limit_retries_only_within_budget() {
    struct Response(&'static [u8], Mutex<Vec<u64>>);
    impl Transport for Response {
        fn read(&self, program: &str, args: &[&str], timeout: Duration) -> Result<Reply> {
            assert_eq!(
                (program, args, timeout),
                (
                    "gh",
                    ["api", "graphql", "--include"].as_slice(),
                    Duration::from_secs(120)
                )
            );
            Ok(Reply {
                code: Some(1),
                stdout: self.0.to_vec(),
                stderr: vec![],
            })
        }
        fn pause(&self, s: u64) {
            self.1.lock().unwrap().push(s)
        }
    }
    for (bytes, expected) in [
        (
            b"HTTP/2 403 Forbidden\r\nRetry-After: 3\r\n\r\n{}".as_slice(),
            vec![3, 3, 3],
        ),
        (
            b"HTTP/2 200 OK\n\n{\"errors\":[{\"type\":\"RATE_LIMITED\"}]}",
            vec![60, 120, 240],
        ),
        (b"HTTP/2 403 Forbidden\n\n{}", vec![]),
        (
            b"HTTP/2 429 Too Many Requests\nRetry-After: 4000\n\n{}",
            vec![],
        ),
    ] {
        let io = Response(bytes, Mutex::default());
        assert!(github(&io, &["api", "graphql", "--include"]).is_err());
        assert_eq!(*io.1.lock().unwrap(), expected);
    }
}

#[test]
fn all_workers_join_and_keep_publication_order_on_timeout_and_recovery() {
    struct Parallel {
        inner: Mock,
        first: Mutex<bool>,
        ready: std::sync::Condvar,
        completed: Mutex<Vec<String>>,
        timeout: bool,
    }
    impl Transport for Parallel {
        fn read(&self, p: &str, a: &[&str], wait: Duration) -> Result<Reply> {
            let reply = self.inner.read(p, a, wait)?;
            if p == "curl" {
                let source = serde_json::from_slice::<Value>(&reply.stdout)?["source_commit"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                if source.starts_with('b') {
                    let (guard, _) = self
                        .ready
                        .wait_timeout_while(
                            self.first.lock().unwrap(),
                            Duration::from_secs(2),
                            |v| !*v,
                        )
                        .unwrap();
                    assert!(*guard);
                }
                self.completed.lock().unwrap().push(source.clone());
                if source.starts_with('a') {
                    *self.first.lock().unwrap() = true;
                    self.ready.notify_all();
                }
                if source.starts_with('c') && self.timeout {
                    return Err("curl read timed out".into());
                }
            }
            Ok(reply)
        }
        fn pause(&self, _: u64) {
            panic!("unexpected retry")
        }
    }
    for timeout in [true, false] {
        let mut inner = fixture();
        for c in ["1", "2", "3"] {
            let tag = format!("truth-release-{}", c.repeat(64));
            let record=serde_json::to_vec(&json!({"schema":"truth-release-publication.v1","source_commit":c.repeat(40),"release_digest":format!("sha256:{}",c.repeat(64))})).unwrap();
            inner.pages.lock().unwrap()[0]["nodes"].as_array_mut().unwrap().push(json!({"tagName":tag,"publishedAt":"2026-01-03T00:00:00Z","isDraft":false,"isPrerelease":false,"description":null,"releaseAssets":{"nodes":[{"name":"truth-release-publication.v1.json","size":record.len(),"digest":format!("sha256:{:x}",Sha256::digest(&record))}]}}));
            inner.records.push((tag, record));
        }
        let io = Parallel {
            inner,
            first: Mutex::new(false),
            ready: std::sync::Condvar::new(),
            completed: Mutex::default(),
            timeout,
        };
        let result = history(&io);
        let done = io.completed.lock().unwrap();
        assert_eq!(done.len(), 6);
        assert!(!done[0].starts_with('b'));
        if timeout {
            assert!(result.is_err())
        } else {
            assert_eq!(
                result
                    .unwrap()
                    .iter()
                    .map(|r| r.source_commit.chars().next().unwrap())
                    .collect::<String>(),
                "bc123a"
            );
        }
    }
}
