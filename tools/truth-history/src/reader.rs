use super::network::{github, Result, System, Transport};
use super::{
    asset, bounded_len, choose, coordinate, identifier, relation, stable, Action, Fact, Relation,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{env, fs, io::Write, thread, time::Duration};

pub const CUTOVER: &str =
    "truth-release-b816f24b3df9d435e423276681801851a04962ddbbdcddaa775c219f564eb937";
pub(crate) const RECORD: &str = "truth-release-publication.v1.json";
pub(crate) const PENDING: &str = "<!-- truth-public-admission-pending -->";
pub(crate) const REPOSITORY: &str = "the-omega-institute/trureturing";
const QUERY:&str="query=query($owner:String!, $name:String!, $endCursor:String) {
repository(owner:$owner,name:$name) { releases(first:100,after:$endCursor) {
nodes {tagName publishedAt isPrerelease isDraft description releaseAssets(first:4){nodes{name size digest}}}
pageInfo {hasNextPage endCursor}
}}}";

#[derive(Deserialize, Serialize)]
pub(crate) struct Asset {
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) digest: Option<String>,
}
#[derive(Deserialize, Serialize)]
pub(crate) struct Assets {
    pub(crate) nodes: Vec<Asset>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    tag_name: String,
    published_at: Option<String>,
    is_prerelease: bool,
    is_draft: bool,
    description: Option<String>,
    release_assets: Assets,
}

#[derive(Deserialize, Serialize)]
pub struct Release {
    #[serde(rename = "tagName")]
    pub(crate) tag: String,
    pub source_commit: String,
    #[serde(skip)]
    pending: bool,
    #[serde(rename = "releaseAssets")]
    pub(crate) assets: Assets,
}

#[derive(Deserialize)]
pub(crate) struct Publication {
    pub(crate) schema: String,
    pub(crate) release_digest: String,
    pub(crate) source_commit: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    nodes: Vec<Row>,
    page_info: PageInfo,
}

// verus-boundary de6cc6590607b0ad598b789ff37dbfcbfa302e3e8ef84c27065d6fe47f5d6a23 Read paged GraphQL JSON and sort publication timestamps before bounded_len.
fn list(io: &impl Transport) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    let mut cursors = std::collections::HashSet::new();
    let mut cursor: Option<String> = None;
    let (owner, name) = REPOSITORY.split_once('/').unwrap();
    let owner = format!("owner={owner}");
    let name = format!("name={name}");
    loop {
        let mut args = vec![
            "api",
            "graphql",
            "--include",
            "-f",
            QUERY,
            "-f",
            &owner,
            "-f",
            &name,
        ];
        if let Some(c) = &cursor {
            args.extend(["-f", c]);
        }
        let mut data = github(io, &args)?;
        let page: Page = serde_json::from_value(data["data"]["repository"]["releases"].take())?;
        for r in page.nodes {
            let valid = r
                .tag_name
                .strip_prefix("truth-release-")
                .is_some_and(|d| identifier(d.as_bytes(), 64));
            if stable(r.is_draft, r.is_prerelease, valid) {
                if r.published_at.is_none() {
                    return Err("missing Truth publication time".into());
                }
                rows.push(r)
            }
        }
        if !page.page_info.has_next_page {
            break;
        }
        let next = page
            .page_info
            .end_cursor
            .filter(|s| !s.is_empty() && cursors.insert(s.clone()))
            .ok_or("invalid public Truth release cursor")?;
        cursor = Some(format!("endCursor={next}"));
    }
    rows.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    let n = bounded_len(
        &rows
            .iter()
            .map(|r| r.tag_name == CUTOVER)
            .collect::<Vec<_>>(),
    );
    if n == 0 {
        return Err("missing Truth publication at the Report cutover".into());
    }
    rows.truncate(n);
    Ok(rows)
}

// verus-boundary b583f00ab849bdc50530250faf274065f0d6081cb0b02c7dcea6ddbae3157efe Measure the record bytes and decode JSON for asset and coordinate.
fn fetch(io: &impl Transport, row: Row) -> Result<Release> {
    let url = format!(
        "https://github.com/{REPOSITORY}/releases/download/{}/{RECORD}",
        row.tag_name
    );
    let response = io.read(
        "curl",
        &[
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--retry",
            "3",
            "--",
            &url,
        ],
        Duration::from_secs(120),
    )?;
    if response.code != Some(0) {
        return Err(format!("cannot read {}", row.tag_name).into());
    }
    let bytes = response.stdout;
    let matching: Vec<_> = row
        .release_assets
        .nodes
        .iter()
        .filter(|a| a.name == RECORD)
        .collect();
    let meta = matching.first().ok_or("missing publication record")?;
    let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
    if !asset(
        matching.len(),
        bytes.len() as u64,
        meta.size,
        meta.digest.as_ref() == Some(&digest),
    ) {
        return Err(format!(
            "publication differs from published digest or size for {}",
            row.tag_name
        )
        .into());
    }
    let p: Publication = serde_json::from_slice(&bytes)?;
    if !coordinate(
        p.schema == "truth-release-publication.v1",
        p.release_digest.strip_prefix("sha256:") == row.tag_name.strip_prefix("truth-release-"),
        identifier(p.source_commit.as_bytes(), 40),
    ) {
        return Err("publication record disagrees with the release tag".into());
    }
    Ok(Release {
        tag: row.tag_name,
        source_commit: p.source_commit,
        pending: row
            .description
            .as_deref()
            .is_some_and(|s| s.contains(PENDING)),
        assets: row.release_assets,
    })
}

// Join every worker, consume replies in publication order and stop on an
// exact match. Never let a speculative later failure mask a verified hit.
// verus-boundary 5ffed46296f7842723585c819c8ea374e738b01f2b500519bf92f2551801d307 Join concurrent downloads and deliver the records in publication order.
fn visit(io: &impl Transport, mut consume: impl FnMut(Release) -> bool) -> Result<()> {
    let mut rows = list(io)?.into_iter();
    while rows.len() > 0 {
        let stop = thread::scope(|scope| -> Result<bool> {
            let workers: Vec<_> = rows
                .by_ref()
                .take(6)
                .map(|row| scope.spawn(move || fetch(io, row)))
                .collect();
            for worker in workers {
                if !consume(worker.join().map_err(|_| "publication reader failed")??) {
                    return Ok(true);
                }
            }
            Ok(false)
        })?;
        if stop {
            break;
        }
    }
    Ok(())
}

#[derive(Serialize)]
pub struct MirrorEntry {
    #[serde(rename = "tagName")]
    pub(crate) tag: String,
    pub source_commit: String,
    pub(crate) pending: bool,
}

// verus-boundary 533ce166e998189f480d90a7e8875e1018825bcfc2f33b5a462d1d41d631b0b7 Project verified rows to the mirror JSON fields.
pub fn history(io: &impl Transport) -> Result<Vec<MirrorEntry>> {
    let mut rows = Vec::new();
    visit(io, |r| {
        rows.push(MirrorEntry {
            tag: r.tag,
            source_commit: r.source_commit,
            pending: r.pending,
        });
        true
    })?;
    Ok(rows)
}

pub enum Selection {
    Existing(String),
    Previous(Release),
    None,
}
// verus-boundary a1ac46405a1699939ff1ae7a28bd7892f102aeeb2332e0d66b18230de682fc3e Feed downloaded rows to choose and issue only the comparison it requests.
pub fn select(io: &impl Transport, source: &str, builder: bool) -> Result<Selection> {
    if !identifier(source.as_bytes(), 40) {
        return Err("invalid pinned Truth source".into());
    }
    let mut rows = Vec::new();
    let mut facts = Vec::new();
    visit(io, |r| {
        facts.push(Fact {
            exact: r.source_commit == source,
            pending: r.pending,
            relation: Relation::Unknown,
        });
        rows.push(r);
        choose(&facts, false, builder) == Action::Read
    })?;
    loop {
        match choose(&facts, true, builder) {
            Action::Existing(i) => return Ok(Selection::Existing(rows.swap_remove(i).tag)),
            Action::Cold => return Ok(Selection::None),
            Action::Reuse(i) => return Ok(Selection::Previous(rows.swap_remove(i))),
            Action::Reject => return Err("unexpected GitHub comparison status".into()),
            Action::Read => return Err("incomplete publication history".into()),
            Action::Compare(i) => {
                let path = format!(
                    "repos/{REPOSITORY}/compare/{}...{source}?per_page=1",
                    rows[i].source_commit
                );
                let data = github(io, &["api", "--include", &path])?;
                let s = &data["status"];
                facts[i].relation = relation(s == "ahead", s == "behind", s == "diverged");
            }
        }
    }
}

// verus-boundary cb48c615ff95f089dfdbf0c414ff70d6f13f4f4585d68cf68419c1e2493782a4 Serialize the mirror projection and propagate the last write or flush error.
pub fn write_history(mut output: impl Write, rows: &[MirrorEntry]) -> Result<()> {
    serde_json::to_writer(&mut output, rows)?;
    output.flush()?;
    Ok(())
}

// verus-boundary 7129a9dbd82488253cf1c7e6f96847003189cc39b05e24c5ed235e46dabf142b Decode arguments and write the selected file or workflow output.
pub fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, assets] if cmd == "oci" => crate::oci::run(assets)?,
        [cmd, assets] if cmd == "publish" => crate::draft::run(assets)?,
        [cmd, rest @ ..] if cmd == "reports" => crate::downloads::run(rest)?,
        [cmd, rest @ ..] if cmd == "assemble" => crate::handoff::run(rest)?,
        [cmd, dir] if cmd == "verify" => crate::public::run(dir)?,
        [cmd] if cmd == "generations" => crate::planner::run()?,
        [cmd] if cmd == "history" => write_history(std::io::stdout().lock(), &history(&System)?)?,
        [cmd, source, files @ ..] if cmd == "select" && files.len() <= 1 => {
            let result = select(&System, source, !files.is_empty())?;
            if let Some(path) = files.first() {
                let previous = match &result {
                    Selection::Previous(r) => Some(r),
                    _ => None,
                };
                fs::write(path, serde_json::to_vec(&previous)?)?;
            }
            if let Selection::Existing(tag) = result {
                let mut output = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(env::var("GITHUB_OUTPUT")?)?;
                writeln!(output, "existing={tag}")?;
            }
        }
        _ => return Err(
            "expected assemble, reports, generations, history, verify PUBLIC_DIR, oci ASSETS, publish ASSETS or select SOURCE [FILE]"
                .into(),
        ),
    }
    Ok(())
}
