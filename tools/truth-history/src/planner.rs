//! Advance through confirmed Report generations without skipping an older gap.
use crate::{
    generation::{self as gate, Plan, Step},
    identifier,
    network::{request, Result, System, Transport},
    pins::{self, get, hash},
    reader::{history, MirrorEntry, REPOSITORY},
    report,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Write,
    path::Path,
    time::Duration,
};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub source: String,
    pub index: String,
}

// verus-boundary 42fc997e30baba57ae6c0ca5ca05cdf15661277e3d1c186277ee52d7ad58fde6 Read the workflow_run envelope and pass exact route, conclusion and run fields to authorized.
pub fn origin(
    event: &Value,
    repo: &str,
    protected: bool,
    run: u64,
    attempt: u64,
    owner: u64,
) -> Result<()> {
    let r = &event["workflow_run"];
    if !gate::authorized(
        repo == REPOSITORY && r["head_repository"]["full_name"] == REPOSITORY,
        protected && r["head_branch"] == "dev",
        r["path"] == ".github/workflows/report-release-publish.yml"
            && r["display_title"] == "Report Release Publish",
        r["event"] == "schedule" || r["event"] == "workflow_run",
        r["conclusion"] == "success" && event["action"] == "completed",
        (owner, r["id"].as_u64().unwrap_or(0), run, attempt),
    ) {
        return Err("expected a successful automatic Report owner on protected dev".into());
    }
    Ok(())
}

// verus-boundary a699f0aeeb0d06b242e27a82b2b59e3ada63c411912de861b0fa660374639eba Extract the JSON string and invoke identifier on its bytes.
fn oid(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| identifier(s.as_bytes(), 40))
        .ok_or_else(|| "invalid source commit".into())
}

// verus-boundary f1bb4ab400424f721cc6cb8dd231633fd52d0b1917e40bb1830961ffe391dbae Execute Git through the bounded transport and propagate process failures.
fn git(io: &impl Transport, argv: &[&str], timeout: u64) -> Result<Vec<u8>> {
    let reply = io.read("git", argv, Duration::from_secs(timeout))?;
    if reply.code != Some(0) {
        return Err("could not read protected dev history".into());
    }
    Ok(reply.stdout)
}

// verus-boundary 2e0f466dddee4f5687fd450ecd176a4191a1ac224d092b3720a7c104c4e4b2d9 Read branch protection and comparison metadata for depth. Fetch and parse the first-parent walk for endpoints.
pub(super) fn chain(io: &impl Transport, base: &str) -> Result<Vec<String>> {
    let dev = get(io, "branches/dev")?;
    let protected = dev["protected"] == true;
    let tip = oid(&dev["commit"]["sha"])?;
    let compare = if protected && tip != base {
        get(io, &format!("compare/{base}...{tip}?per_page=1"))?
    } else {
        Value::Null
    };
    let count = gate::depth(
        protected,
        tip == base,
        compare["merge_base_commit"]["sha"] == base,
        compare["ahead_by"].as_u64().unwrap_or(0),
    )
    .ok_or("cutover must belong to protected dev")?;
    if count == 1 {
        return Ok(vec![base.to_owned()]);
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().to_str().ok_or("invalid history directory")?;
    git(io, &["init", "--bare", "--quiet", path], 30)?;
    git(
        io,
        &[
            "-C",
            path,
            "fetch",
            "--quiet",
            "--no-tags",
            "--filter=tree:0",
            &format!("--depth={count}"),
            &format!("https://github.com/{REPOSITORY}.git"),
            tip,
        ],
        300,
    )?;
    let raw = git(io, &["-C", path, "rev-list", "--first-parent", tip], 60)?;
    let mut rows = vec![];
    for s in std::str::from_utf8(&raw)?.lines() {
        if !identifier(s.as_bytes(), 40) {
            return Err("invalid first parent".into());
        }
        rows.push(s.to_owned());
        if s == base {
            break;
        }
    }
    if !gate::endpoints(
        rows.first().map(String::as_str) == Some(tip),
        rows.last().map(String::as_str) == Some(base),
    ) {
        return Err("cutover missing from protected first parents".into());
    }
    Ok(rows)
}

pub struct Reports<'a, T> {
    pub io: &'a T,
    pub refs: BTreeMap<String, Value>,
    pub marker: Option<String>,
}

// verus-boundary bae8d9ea512209b05cc2e98cf544308a8b8fd50e991e25f175131d81f6f5d247 Read GitHub upload metadata and check the published size and digest with uploaded.
fn asset<'a>(items: &'a BTreeMap<&str, &Value>, name: &str) -> Result<Option<&'a Value>> {
    let Some(&a) = items.get(name) else {
        return Ok(None);
    };
    if a["state"] == "starter" && a["size"] == 0 {
        return Ok(None);
    }
    if !gate::uploaded(
        a["state"] == "uploaded",
        a["size"].as_u64().unwrap_or(0),
        a["digest"].as_str().is_some_and(pins::digest),
    ) {
        return Err(format!("invalid metadata for {name}").into());
    }
    Ok(Some(a))
}

impl<'a, T: Transport> Reports<'a, T> {
    // verus-boundary 85170ededf3e0c11b60061f8b0de781cd2e2e5eb58e4622f4bbfa1e0f67a6bab Parse release and marker ref listings into unique GitHub coordinates.
    pub fn load(io: &'a T) -> Result<Self> {
        let mut refs = BTreeMap::new();
        for r in pins::pages(
            io,
            "git/matching-refs/tags/lean-modules-?per_page=100",
            None,
        )? {
            let Some(s) = r["ref"]
                .as_str()
                .and_then(|v| v.strip_prefix("refs/tags/lean-modules-"))
                .and_then(|v| v.strip_suffix("-report"))
                .filter(|s| identifier(s.as_bytes(), 40))
            else {
                continue;
            };
            if refs.insert(s.to_owned(), r["object"].clone()).is_some() {
                return Err("ambiguous Report ref".into());
            }
        }
        let mut marker = None;
        let list = get(io, "git/matching-refs/heads/lean-modules-published-report")?;
        for r in list.as_array().ok_or("invalid Report marker response")? {
            if r["ref"] == "refs/heads/lean-modules-published-report"
                && marker
                    .replace(oid(&r["object"]["sha"])?.to_owned())
                    .is_some()
            {
                return Err("ambiguous Report marker".into());
            }
        }
        Ok(Self { io, refs, marker })
    }

    // verus-boundary d55562e846a7b97fc992c506f49fe9bcf7166dd40fbab4b12d24b3d3906bc7cc Read release metadata and index bytes. Recompute pin and receipt digests for measured, coordinate and publication.
    pub fn published(&self, source: &str, expected: Option<&str>) -> Result<Option<Row>> {
        let Some(r) = self.refs.get(source) else {
            return Ok(None);
        };
        let direct = r["type"] == "commit" && r["sha"] == source;
        if !direct {
            return Err("Report tag has another source".into());
        }
        let version = format!("lean-modules-{source}-report");
        let url = format!("repos/{REPOSITORY}/releases/tags/{version}");
        let Some(raw) = request(self.io, &["api", "--include", &url], true)? else {
            return Ok(None);
        };
        let release: Value = serde_json::from_slice(&raw)?;
        let matching = release["tag_name"] == version;
        if !matching {
            return Err("unexpected Report release tag".into());
        }
        let stable = release["draft"] == false && release["prerelease"] == false;
        if !stable {
            return Ok(None);
        }
        let mut items = BTreeMap::new();
        for a in release["assets"]
            .as_array()
            .ok_or("missing Report assets")?
        {
            if items
                .insert(a["name"].as_str().ok_or("unnamed Report asset")?, a)
                .is_some()
            {
                return Err("duplicate Report asset".into());
            }
        }
        let Some(index) = asset(&items, "index.json")? else {
            return Ok(None);
        };
        let digest = index["digest"].as_str().ok_or("missing index digest")?;
        let receipt = if let Some(a) = asset(&items, "published.json")? {
            let proof = serde_json::to_vec(&json!({"index_digest":digest,"version":version}))?;
            Some(report::measured(
                proof.len() as u64,
                a["size"].as_u64().unwrap_or(0),
                a["digest"] == hash(&proof),
            ))
        } else {
            None
        };
        let label = index["label"] == "verified-report-index";
        let marker = self.marker.as_deref() == Some(source);
        if receipt.is_none() && !label && !marker {
            return Ok(None);
        }
        let id = index["id"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("missing Report asset id")?;
        let data = pins::bytes(self.io, &format!("releases/assets/{id}"), true)?;
        let measured = report::measured(
            data.len() as u64,
            index["size"].as_u64().unwrap_or(0),
            hash(&data) == digest,
        );
        let fields = crate::canonical::checked_fields(&data)?;
        let field = |name: &str| -> Result<String> {
            Ok(serde_json::from_str(
                fields.get(name).ok_or("missing Report coordinate")?.get(),
            )?)
        };
        let bound = gate::coordinate(
            expected.is_none_or(|d| d == digest),
            field("source")? == source,
            field("schema")? == "lean-module-shards-v1",
            field("version")? == version,
            field("compiler_version")? == format!("lean-modules-{source}"),
            field("kind")? == "report",
        );
        if !gate::publication(
            (direct, matching, stable),
            index["state"] == "uploaded",
            measured,
            bound,
            receipt,
            (label, marker),
        ) {
            return Err("Report publication or pinned digest changed".into());
        }
        Ok(Some(Row {
            source: source.to_owned(),
            index: digest.to_owned(),
        }))
    }
}

// verus-boundary 172be2711e6c89891a74eda5c2e88736f7e5ffe766391bdeb6db1bf74cd15736 Index mirror and owner observations. Supply them to first, plan, next and step and fetch only requested indexes.
pub fn drain(
    io: &impl Transport,
    chain: &[String],
    records: &[MirrorEntry],
    owners: &BTreeSet<String>,
    latest: &str,
) -> Result<Vec<Row>> {
    let owner = gate::first(&chain.iter().map(|s| owners.contains(s)).collect::<Vec<_>>());
    let mirrored: BTreeSet<_> = records.iter().map(|r| &r.source_commit).collect();
    let admitted: BTreeSet<_> = records
        .iter()
        .filter(|r| !r.pending)
        .map(|r| &r.source_commit)
        .collect();
    let newest = gate::first(
        &chain
            .iter()
            .map(|s| mirrored.contains(s))
            .collect::<Vec<_>>(),
    );
    let current = records
        .iter()
        .any(|r| r.tag == latest && chain.get(newest) == Some(&r.source_commit));
    let (start, mut end, recovery) = match gate::plan(chain.len(), owner, newest, current) {
        Plan::Empty => return Ok(vec![]),
        Plan::Reject => return Err("no Truth cutover on protected dev".into()),
        Plan::Recover(i) => (i, i + 1, true),
        Plan::Drain(i) => (i, chain.len(), false),
    };
    let reports = Reports::load(io)?;
    let mut selected = vec![];
    while let Some(i) = gate::next(start, end, selected.len()) {
        end = i;
        let s = &chain[i];
        let ready = !recovery && admitted.contains(s);
        let known = reports.refs.contains_key(s);
        let required = recovery || owners.contains(s);
        let next = gate::step(ready, known, required, None);
        let row = if next == Step::Inspect {
            reports.published(s, None)?
        } else {
            None
        };
        match gate::step(ready, known, required, Some(row.is_some())) {
            Step::Skip => continue,
            Step::Include => selected.push(row.ok_or("incomplete Report selection")?),
            Step::Reject | Step::Inspect => return Err("missing confirmed Report index".into()),
        }
    }
    Ok(selected)
}

// verus-boundary 82a123df905f6ab65020a31fca7bc3ce7693b9023d3236b3e03a7debf7b0e93f Fetch both owner documents and verified history. Pass observed first-parent membership and comparison to owner.
pub fn select(io: &impl Transport, owner: u64) -> Result<Vec<Row>> {
    let mut owners = BTreeSet::new();
    for phase in ["backlog", "current"] {
        let s = pins::phase(io, owner, phase)?;
        if !s.is_empty() {
            owners.insert(s);
        }
    }
    if owners.is_empty() {
        return Ok(vec![]);
    }
    let records = history(io)?;
    let base = &records.last().ok_or("missing Truth cutover")?.source_commit;
    let commits = chain(io, base)?;
    for source in &owners {
        let contained = commits.contains(source);
        let older = !contained
            && get(io, &format!("compare/{source}...{base}?per_page=1"))?["status"] == "ahead";
        if !gate::owner(identifier(source.as_bytes(), 40), contained, older) {
            return Err("Report source outside protected first parents".into());
        }
    }
    if !commits.iter().any(|s| owners.contains(s)) {
        return Ok(vec![]);
    }
    let latest = get(io, "releases/latest")?;
    drain(
        io,
        &commits,
        &records,
        &owners,
        latest["tag_name"].as_str().ok_or("missing Latest")?,
    )
}

// verus-boundary 67523bbde1fff5ba7a6ea0d26b8b85971b566245ce918519f9061af7113579ac Deserialize saved rows, feed shape facts to batch and resolve the original digest for every publication.
pub fn resume(io: &impl Transport, raw: &[u8]) -> Result<Vec<Row>> {
    let items: Vec<&serde_json::value::RawValue> = serde_json::from_slice(raw)?;
    let rows: Vec<Row> = items
        .into_iter()
        .map(crate::canonical::object)
        .collect::<Result<_>>()?;
    let valid: Vec<_> = rows
        .iter()
        .map(|r| identifier(r.source.as_bytes(), 40) && pins::digest(&r.index))
        .collect();
    if !gate::batch(
        rows.len(),
        rows.len() == 2 && rows[0].source == rows[1].source,
        &valid,
    ) {
        return Err("invalid pinned Truth generations".into());
    }
    if !rows.is_empty() {
        let reports = Reports::load(io)?;
        for r in &rows {
            reports
                .published(&r.source, Some(&r.index))?
                .ok_or("pinned Report is no longer published")?;
        }
    }
    Ok(rows)
}

// verus-boundary 15b794fbf1355233bfc508e6ba0d97fd486ee6a898a2120bb8fdb3673df461ba Format workflow fields for the two positions returned by slots.
pub fn output(rows: &[Row], save: bool) -> String {
    let (first, last) = gate::slots(rows.len());
    let newest = last.map(|i| &rows[i]);
    let older = first.map(|i| &rows[i]);
    format!(
        "source={}\nsource_index={}\nolder={}\nolder_index={}\nupload={}\n",
        newest.map_or("", |r| &r.source),
        newest.map_or("", |r| &r.index),
        older.map_or("", |r| &r.source),
        older.map_or("", |r| &r.index),
        save
    )
}

// verus-boundary 93f7bb7154f46c54042cc56a42cdf9a85573d4a6c80b23520c773475ffc40519 Persist the complete selection without replacing an existing pin and flush Actions outputs.
pub fn write(rows: &[Row], save: bool, root: &Path, output_path: &Path) -> Result<()> {
    if save {
        let dir = root.join("pin");
        fs::create_dir(&dir)?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(&mut file, rows)?;
        file.write_all(b"\n")?;
        file.flush()?;
        file.persist_noclobber(dir.join("sources.json"))?;
    }
    let mut stream = fs::OpenOptions::new().append(true).open(output_path)?;
    stream.write_all(output(rows, save).as_bytes())?;
    Ok(stream.flush()?)
}

// verus-boundary 9318eddfaddf33fe301a0098d6192a9717e5cd50ab4a95a8d7afb2187fde39dc Read the Actions environment and exchange the saved artifact and output files.
pub fn run() -> Result<()> {
    let run = env::var("GITHUB_RUN_ID")?.parse()?;
    let attempt = env::var("GITHUB_RUN_ATTEMPT")?.parse()?;
    let owner = env::var("REPORT_RUN")?.parse()?;
    let event = serde_json::from_slice(&fs::read(env::var("GITHUB_EVENT_PATH")?)?)?;
    origin(
        &event,
        &env::var("GITHUB_REPOSITORY")?,
        env::var("GITHUB_REF")? == "refs/heads/dev"
            && env::var("GITHUB_REF_PROTECTED")? == "true"
            && env::var("GITHUB_EVENT_NAME")? == "workflow_run",
        run,
        attempt,
        owner,
    )?;
    let saved = pins::existing(&System, run, attempt)?;
    let selected = match &saved {
        Some(raw) => resume(&System, raw)?,
        None => select(&System, owner)?,
    };
    write(
        &selected,
        saved.is_none(),
        Path::new(&env::var("RUNNER_TEMP")?),
        Path::new(&env::var("GITHUB_OUTPUT")?),
    )
}
