use crate::{
    generation as gate,
    network::{Reply, Result, Transport},
    pins,
    planner::{self, Row},
    reader::{MirrorEntry, REPOSITORY},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Write},
    time::Duration,
};
use zip::{write::SimpleFileOptions, ZipWriter};

#[derive(Default)]
struct Api(BTreeMap<String, Vec<u8>>);
impl Api {
    fn set(&mut self, key: &str, value: Value) {
        self.0
            .insert(key.to_string(), serde_json::to_vec(&value).unwrap());
    }
    fn pin(&mut self, run: u64, name: &str, member: &str, raw: &[u8]) {
        let zip = archive(member, raw);
        let id = self.0.len() + 100;
        let filter = if member == "selection.json" {
            format!("name={name}&")
        } else {
            String::new()
        };
        self.set(&format!("actions/runs/{run}/artifacts?{filter}per_page=100"),
            json!({"artifacts":[{"name":name,"expired":false,"id":id,
            "workflow_run":{"id":run,"head_branch":"dev"},"digest":pins::hash(&zip),"size_in_bytes":zip.len()}]}));
        self.0.insert(format!("actions/artifacts/{id}/zip"), zip);
    }
    fn new(sources: &[&str]) -> Self {
        let mut api = Self::default();
        let refs:Vec<_>=sources.iter().map(|s|json!({"ref":format!("refs/tags/lean-modules-{s}-report"),"object":{"sha":s,"type":"commit"}})).collect();
        api.set(
            "git/matching-refs/tags/lean-modules-?per_page=100",
            json!(refs),
        );
        api.set(
            "git/matching-refs/heads/lean-modules-published-report",
            json!([]),
        );
        api
    }
    fn release(&mut self, s: &str, id: u64, rev: u64, proof: &str) -> Row {
        let v = format!("lean-modules-{s}-report");
        let data = json!({"schema":"lean-module-shards-v1","kind":"report","source":s,"version":v,"compiler_version":format!("lean-modules-{s}"),"revision":rev});
        let bytes = serde_json::to_vec(&data).unwrap();
        let index = pins::hash(&bytes);
        let mut assets = vec![
            json!({"name":"index.json","id":id,"digest":index,"size":bytes.len(),"state":"uploaded","label":if proof=="label"{"verified-report-index"}else{""}}),
        ];
        if matches!(proof, "receipt" | "wrong") {
            let evidence = serde_json::to_vec(&json!({"index_digest":index,"version":v})).unwrap();
            assets.push(json!({"name":"published.json","state":"uploaded","size":evidence.len(),"digest":if proof=="wrong"{pins::hash(b"wrong")}else{pins::hash(&evidence)}}));
        }
        self.set(
            &format!("releases/tags/{v}"),
            json!({"tag_name":v,"draft":false,"prerelease":false,"assets":assets}),
        );
        self.set(&format!("releases/assets/{id}"), data);
        Row {
            source: s.to_owned(),
            index,
        }
    }
}
impl Transport for Api {
    fn read(&self, program: &str, argv: &[&str], timeout: Duration) -> Result<Reply> {
        assert_eq!(timeout, Duration::from_secs(120));
        assert_eq!(program, "gh");
        let key = argv
            .last()
            .unwrap()
            .strip_prefix(&format!("repos/{REPOSITORY}/"))
            .unwrap();
        let flags = &argv[..argv.len() - 1];
        if key.starts_with("releases/assets/") {
            assert_eq!(
                flags,
                ["api", "--include", "-H", "Accept: application/octet-stream"]
            );
        } else {
            assert_eq!(flags, ["api", "--include"]);
        }
        let body = self
            .0
            .get(key)
            .unwrap_or_else(|| panic!("unexpected read {key}"));
        Ok(Reply {
            code: Some(i32::from(body.starts_with(b"HTTP/2 403"))),
            stdout: body.clone(),
            stderr: vec![],
        })
    }
    fn pause(&self, _: u64) {
        panic!("unexpected retry")
    }
}
fn archive(name: &str, body: &[u8]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(vec![]));
    w.start_file(name, SimpleFileOptions::default()).unwrap();
    w.write_all(body).unwrap();
    w.finish().unwrap().into_inner()
}
fn mirror(s: &str, pending: bool) -> MirrorEntry {
    MirrorEntry {
        source_commit: s.to_owned(),
        pending,
        tag: format!("truth-{s}"),
    }
}

#[test]
fn restrict_generation_intake_to_the_completed_automatic_owner() {
    let mut event = json!({"action":"completed","workflow_run":{"id":7,"event":"schedule","head_branch":"dev","head_repository":{"full_name":REPOSITORY},"path":".github/workflows/report-release-publish.yml","display_title":"Report Release Publish","conclusion":"success"}});
    let run = |e: &Value, n| planner::origin(e, REPOSITORY, true, 5, 1, n);
    run(&event, 7).unwrap();
    assert!(run(&event, 8).is_err());
    assert!(planner::origin(&event, REPOSITORY, false, 5, 1, 7).is_err());
    for (k, value) in [
        ("event", "workflow_dispatch"),
        ("head_branch", "main"),
        ("path", "other"),
        ("display_title", "Report worker"),
        ("conclusion", "cancelled"),
    ] {
        let mut bad = event.clone();
        bad["workflow_run"][k] = json!(value);
        assert!(run(&bad, 7).is_err());
    }
    event["workflow_run"]["event"] = json!("workflow_run");
    run(&event, 7).unwrap();
    event["workflow_run"]["head_repository"]["full_name"] = json!("other");
    assert!(run(&event, 7).is_err());
}
#[test]
fn empty_report_owner_and_saved_empty_batch_have_different_uploads() {
    let mut api = Api::default();
    for name in ["report-pin-backlog-7", "report-pin-current-7"] {
        api.pin(
            7,
            name,
            "selection.json",
            br#"{"source":"","parent_run":null}"#,
        );
    }
    assert!(planner::select(&api, 7).unwrap().is_empty());
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("out");
    fs::write(&out, []).unwrap();
    planner::write(&[], true, d.path(), &out).unwrap();
    let raw = fs::read(d.path().join("pin/sources.json")).unwrap();
    api.pin(5, "generation-pin-5", "sources.json", &raw);
    let old = pins::existing(&api, 5, 2).unwrap().unwrap();
    assert_eq!(old, raw);
    let batch = planner::resume(&api, &old).unwrap();
    planner::write(&batch, false, d.path(), &out).unwrap();
    assert_eq!(
        fs::read_to_string(&out).unwrap(),
        ["true", "false"]
            .map(|v| format!("source=\nsource_index=\nolder=\nolder_index=\nupload={v}\n"))
            .concat()
    );
    assert!(planner::write(&[], true, d.path(), &out).is_err());
}
#[test]
fn reject_duplicate_fields_large_members_wrong_artifacts_and_lost_attempts() {
    let mut api = Api::default();
    api.pin(
        7,
        "report-pin-current-7",
        "selection.json",
        br#"{"source":"","source":""}"#,
    );
    assert!(pins::phase(&api, 7, "current").is_err());
    assert!(pins::document(&archive("other", b"[]"), "sources.json").is_err());
    assert!(pins::document(&archive("sources.json", &vec![1; 4097]), "sources.json").is_err());
    let mut zip = archive("sources.json", b"[]");
    let n = zip.len();
    zip.insert(n - 22, 0);
    assert!(pins::document(&zip, "sources.json").is_err());
    assert!(pins::existing(&api, 5, 1).unwrap().is_none());
    let path = "actions/runs/5/artifacts?per_page=100";
    for row in [
        json!({"name":"other"}),
        json!({"name":"generation-pin-5","expired":true}),
    ] {
        api.set(path, json!({"artifacts":[row]}));
        assert!(pins::existing(&api, 5, 2).is_err());
    }
    api.set(path, json!({"artifacts":[]}));
    let j = |a: u64, s: &str| json!({"name":"pin","run_attempt":a,"conclusion":"failure","steps":[{"name":"Save Truth generations","conclusion":s}]});
    for (attempts, ok) in [
        (vec![], false),
        (vec![j(1, "skipped")], false),
        (vec![j(1, "skipped"), j(1, "skipped")], false),
        (vec![j(1, "skipped"), j(2, "success")], false),
        (vec![j(2, "skipped"), j(1, "skipped")], true),
    ] {
        api.set(
            "actions/runs/5/jobs?filter=all&per_page=100",
            json!({"jobs":attempts}),
        );
        assert_eq!(pins::existing(&api, 5, 3).is_ok(), ok);
    }
}
#[test]
fn same_source_replacement_rejects_the_entire_pin_before_any_output() {
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    let mut api = Api::new(&[&a, &b]);
    let rows = [
        api.release(&a, 1, 1, "label"),
        api.release(&b, 2, 1, "receipt"),
    ];
    let saved = serde_json::to_vec(&rows).unwrap();
    assert_eq!(planner::resume(&api, &saved).unwrap(), rows);
    let text = planner::output(&rows, false);
    assert!(text.starts_with(&format!(
        "source={b}\nsource_index={}\nolder={a}\nolder_index={}\n",
        rows[1].index, rows[0].index
    )));
    let new = api.release(&b, 2, 2, "label");
    assert_ne!(new.index, rows[1].index);
    assert!(planner::resume(&api, &saved)
        .unwrap_err()
        .to_string()
        .contains("pinned digest"));
    api.release(&b, 2, 1, "wrong");
    assert!(planner::resume(&api, &saved).is_err());
    api.release(&b, 2, 1, "label");
    assert_eq!(planner::resume(&api, &saved).unwrap(), rows);
    let dup = serde_json::to_vec(&[&rows[0], &rows[0]]).unwrap();
    assert!(planner::resume(&api, &dup).is_err());
    api.0.insert("releases/assets/2".into(), b"{}".to_vec());
    assert!(planner::resume(&api, &saved).is_err());
}
#[test]
fn drain_earliest_two_gaps_resume_partial_publication_and_recover_latest() {
    let (a, b, c, z) = (
        "a".repeat(40),
        "b".repeat(40),
        "c".repeat(40),
        "0".repeat(40),
    );
    let mut api = Api::new(&[&a, &b, &c]);
    let x = api.release(&a, 1, 1, "label");
    let y = api.release(&b, 2, 1, "receipt");
    let w = api.release(&c, 3, 1, "label");
    let chain = [c.clone(), b.clone(), a.clone(), z.clone()];
    let take = |m: &[MirrorEntry], limit: &str, latest: &str| {
        planner::drain(
            &api,
            &chain,
            m,
            &[limit.to_owned()].into(),
            &format!("truth-{latest}"),
        )
        .unwrap()
    };
    assert_eq!(take(&[mirror(&z, false)], &c, &z), [x.clone(), y.clone()]);
    assert_eq!(
        take(&[mirror(&a, false), mirror(&z, false)], &c, &a),
        [y.clone(), w]
    );
    let partial = [mirror(&a, true), mirror(&b, false), mirror(&z, false)];
    assert_eq!(take(&partial, &b, &b), std::slice::from_ref(&x));
    assert_eq!(take(&partial, &c, &z), [y]);
    assert_eq!(take(&partial, &a, &b), [x]);
    assert!(take(&partial, &"f".repeat(40), &b).is_empty());
}
#[test]
fn absent_index_is_fatal_for_the_owner_and_staged_sources_do_not_fill_gaps() {
    let (a, b, z) = ("a".repeat(40), "b".repeat(40), "0".repeat(40));
    let mut api = Api::new(&[&a, &b]);
    let x = api.release(&a, 1, 1, "staged");
    let y = api.release(&b, 2, 1, "label");
    let chain = [b.clone(), a.clone(), z.clone()];
    let records = [mirror(&z, false)];
    let select = |api: &Api, owner: &str| {
        planner::drain(
            api,
            &chain,
            &records,
            &[owner.to_owned()].into(),
            &format!("truth-{z}"),
        )
    };
    assert!(select(&api, &a).is_err());
    assert_eq!(select(&api, &b).unwrap(), [y]);
    api.set(
        "git/matching-refs/heads/lean-modules-published-report",
        json!([{"ref":"refs/heads/lean-modules-published-report","object":{"sha":a}}]),
    );
    assert_eq!(select(&api, &a).unwrap(), [x]);
    assert!(!gate::owner(true, false, false));
}

#[test]
fn history_requires_a_protected_tip_and_the_actual_first_parent_walk() {
    struct History {
        tip: String,
        base: String,
        include_base: bool,
    }
    impl Transport for History {
        fn read(&self, program: &str, argv: &[&str], timeout: Duration) -> Result<Reply> {
            let data = match (program, argv) {
                ("gh", ["api", "--include", path]) if path.ends_with("/branches/dev") => {
                    json!({"protected":true,"commit":{"sha":self.tip}}).to_string()
                }
                ("gh", ["api", "--include", path])
                    if path.ends_with(&format!(
                        "/compare/{}...{}?per_page=1",
                        self.base, self.tip
                    )) =>
                {
                    json!({"ahead_by":2,"merge_base_commit":{"sha":self.base}}).to_string()
                }
                ("git", ["init", "--bare", "--quiet", _]) => {
                    assert_eq!(timeout.as_secs(), 30);
                    String::new()
                }
                (
                    "git",
                    ["-C", _, "fetch", "--quiet", "--no-tags", "--filter=tree:0", "--depth=3", url, tip],
                ) => {
                    assert_eq!(timeout.as_secs(), 300);
                    assert_eq!(*url, format!("https://github.com/{REPOSITORY}.git"));
                    assert_eq!(*tip, self.tip);
                    String::new()
                }
                ("git", ["-C", _, "rev-list", "--first-parent", tip]) => {
                    assert_eq!(timeout.as_secs(), 60);
                    assert_eq!(*tip, self.tip);
                    if self.include_base {
                        format!("{}\n{}\n", self.tip, self.base)
                    } else {
                        self.tip.clone()
                    }
                }
                _ => panic!("unexpected history read {program} {argv:?}"),
            };
            Ok(Reply {
                code: Some(0),
                stdout: data.into_bytes(),
                stderr: vec![],
            })
        }
        fn pause(&self, _: u64) {
            panic!()
        }
    }
    let mut h = History {
        tip: "a".repeat(40),
        base: "b".repeat(40),
        include_base: false,
    };
    assert!(planner::chain(&h, &h.base).is_err());
    h.include_base = true;
    assert_eq!(
        planner::chain(&h, &h.base).unwrap(),
        [h.tip.clone(), h.base.clone()]
    );
    let mut api = Api::default();
    api.set(
        "branches/dev",
        json!({"protected":false,"commit":{"sha":h.tip}}),
    );
    assert!(planner::chain(&api, &h.tip).is_err());
    api.set(
        "branches/dev",
        json!({"protected":true,"commit":{"sha":h.tip}}),
    );
    assert_eq!(planner::chain(&api, &h.tip).unwrap(), [h.tip]);
}

#[test]
fn positional_rows_cannot_replace_objects_in_the_saved_batch() {
    let source = "a".repeat(40);
    let mut api = Api::new(&[&source]);
    let row = api.release(&source, 1, 1, "label");
    let positional = serde_json::to_vec(&json!([[source, row.index]])).unwrap();
    assert!(planner::resume(&api, &positional).is_err());
    planner::resume(&api, &serde_json::to_vec(&[row]).unwrap()).unwrap();
}

#[test]
fn duplicate_nested_fields_fail_even_with_matching_release_metadata() {
    let s = "a".repeat(40);
    let mut api = Api::new(&[&s]);
    let row = api.release(&s, 1, 1, "label");
    let mut data = api.0["releases/assets/1"].clone();
    assert_eq!(data.pop(), Some(b'}'));
    data.extend_from_slice(br#","targets":{"X":{"inputs":[{"a":1,"\u0061":2}]}}}"#);
    let mut release: Value =
        serde_json::from_slice(&api.0[&format!("releases/tags/lean-modules-{s}-report")]).unwrap();
    release["assets"][0]["size"] = json!(data.len());
    release["assets"][0]["digest"] = json!(pins::hash(&data));
    api.set(&format!("releases/tags/lean-modules-{s}-report"), release);
    let saved = serde_json::to_vec(&[Row {
        source: s.clone(),
        index: pins::hash(&data),
    }])
    .unwrap();
    api.0.insert("releases/assets/1".into(), data);
    assert!(planner::resume(&api, &saved).is_err());
    api.release(&s, 1, 1, "label");
    planner::resume(&api, &serde_json::to_vec(&[row]).unwrap()).unwrap();
}

#[test]
fn missing_optional_release_is_distinct_from_a_denied_or_failed_read() {
    struct Error(u16);
    impl Transport for Error {
        fn read(&self, program: &str, args: &[&str], timeout: Duration) -> Result<Reply> {
            assert_eq!(program, "gh");
            assert_eq!(timeout, Duration::from_secs(120));
            assert_eq!(&args[..2], ["api", "--include"]);
            Ok(Reply {
                code: Some(1),
                stdout: format!("HTTP/2 {} Error\r\n\r\n{{}}", self.0).into_bytes(),
                stderr: b"request failed".to_vec(),
            })
        }
        fn pause(&self, _: u64) {
            panic!("unexpected retry")
        }
    }
    let a = "a".repeat(40);
    for status in [403, 404, 500] {
        let transport = Error(status);
        let r = planner::Reports {
            io: &transport,
            refs: [(a.clone(), json!({"sha":a,"type":"commit"}))].into(),
            marker: None,
        };
        let found = r.published(&a, None);
        if status == 404 {
            assert_eq!(found.unwrap(), None);
        } else {
            assert!(found.is_err());
        }
        assert!(pins::get(&transport, "branches/dev").is_err());
    }
}

#[test]
fn one_quota_reset_retries_only_the_limited_page() {
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};
    #[derive(Default)]
    struct Pages(Mutex<usize>, Mutex<Vec<u64>>);
    impl Transport for Pages {
        fn read(&self, program: &str, argv: &[&str], _: Duration) -> Result<Reply> {
            let mut n = self.0.lock().unwrap();
            let page = if *n == 0 { "" } else { "&page=2" };
            let path =
                format!("repos/{REPOSITORY}/actions/runs/7/jobs?filter=all&per_page=100{page}");
            assert_eq!(program, "gh");
            assert_eq!(argv, ["api", "--include", &path]);
            let reset = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + 900;
            let data = match *n {
                0 => "HTTP/2 200 OK\r\nLink: <https://api.github.com/repositories/1/jobs?page=2&filter=all>; rel=\"next\"\r\n\r\n{\"jobs\":[1]}".to_string(),
                1 => format!("HTTP/2 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {reset}\r\n\r\n{{}}"),
                2 => "HTTP/2 200 OK\nLink: <https://api.github.com/repositories/1/jobs?page=1>; rel=\"prev\"\n\n{\"jobs\":[2]}".to_owned(),
                _ => panic!("unexpected read"),
            };
            *n += 1;
            Ok(Reply {
                code: Some(i32::from(*n == 2)),
                stdout: data.into_bytes(),
                stderr: vec![],
            })
        }
        fn pause(&self, s: u64) {
            self.1.lock().unwrap().push(s)
        }
    }
    let io = Pages::default();
    let rows = pins::pages(
        &io,
        "actions/runs/7/jobs?filter=all&per_page=100",
        Some("jobs"),
    )
    .unwrap();
    assert_eq!(rows, [json!(1), json!(2)]);
    assert!(matches!(io.1.lock().unwrap().as_slice(), [895..=901]));
}

#[test]
fn never_accept_a_partial_or_repeated_selection() {
    let path = "actions/runs/5/artifacts?per_page=100";
    let mut api = Api::default();
    api.pin(5, "generation-pin-5", "sources.json", b"[]");
    let row = api.0[path].clone();
    let next = format!("{path}&page=2");
    api.0.insert(next.clone(), row.clone());
    let page = |n| {
        [
            format!(
                "HTTP/2 200 OK\r\nLink: <https://api.github.com/r?page={n}>; rel=\"next\"\r\n\r\n"
            )
            .into_bytes(),
            row.clone(),
        ]
        .concat()
    };
    api.0.insert(path.into(), page(2));
    assert!(pins::existing(&api, 5, 2).is_err());
    api.0
        .insert(next.clone(), b"HTTP/2 403 Forbidden\n\n{}".to_vec());
    assert!(pins::existing(&api, 5, 2)
        .unwrap_err()
        .to_string()
        .contains("403"));
    api.0.insert(next, page(2));
    assert!(pins::existing(&api, 5, 2).is_err());
    api.0.insert(path.into(), page(3));
    assert!(pins::existing(&api, 5, 2).is_err());
}

#[test]
fn keep_binary_headers_separate_from_the_artifact() {
    let mut api = Api::default();
    let path = "actions/artifacts/11/zip";
    api.0.insert(
        path.into(),
        b"HTTP/2 200 OK\n\nPK\x03\x04\r\n\r\n\xff".to_vec(),
    );
    assert_eq!(
        pins::bytes(&api, path, false).unwrap(),
        b"PK\x03\x04\r\n\r\n\xff"
    );
}
