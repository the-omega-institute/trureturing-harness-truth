//! Read the pinned index once. Only fetch shards that contribute changed ZIPs.
use crate::{identifier, network::Result, report};
use flate2::read::MultiGzDecoder;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::Path;

#[derive(Deserialize)]
pub struct Target {
    pub key: String,
    shard: String,
    #[serde(rename = "report_inputs")]
    _inputs: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
struct Shard {
    version: String,
    asset: String,
    key: String,
    artifact_kind: String,
    members: Vec<String>,
    bytes: u64,
    sha256: String,
}

#[derive(Deserialize)]
pub struct Index {
    schema: String,
    kind: String,
    source: String,
    version: String,
    compiler_version: String,
    pub mathlib: String,
    pub targets: BTreeMap<String, Target>,
    shards: BTreeMap<String, Shard>,
}

// verus-boundary f7e45550c74ff0596ffa88b91a054acde2ac4dfb591ff6997c78b1f6280a7051 Split the publisher's tag at its literal separators and inspect its two digit fields.
fn shard_tag(version: &str) -> bool {
    let Some((hash, suffix)) = version
        .strip_prefix("lean-modules-")
        .and_then(|s| s.split_once("-report"))
    else {
        return false;
    };
    identifier(hash.as_bytes(), 40)
        && (suffix.is_empty()
            || suffix
                .strip_prefix("-part-")
                .is_some_and(|p| report::part(p.as_bytes())))
}

// verus-boundary 59287583ab1633004cd6ea5507a7f131bbc10c4998bcd3d5054500861912efdc Decode the Report wire fields and project map membership and equality into the index, shard, member and coverage checks.
pub fn parse(bytes: &[u8], commit: &str) -> Result<Index> {
    let index: Index = serde_json::from_slice(bytes)?;
    let compiler = format!("lean-modules-{commit}");
    if !report::index(
        index.schema == "lean-module-shards-v1",
        index.kind == "report",
        index.source == commit && identifier(commit.as_bytes(), 40),
        index.version == format!("{compiler}-report"),
        index.compiler_version == compiler,
        index.targets.len(),
    ) {
        return Err("invalid published report index".into());
    }
    let mut seen = BTreeSet::new();
    for (owner, shard) in &index.shards {
        if !report::shard(
            shard_tag(&shard.version),
            shard.artifact_kind == "report",
            shard.asset == shard.key,
            shard.asset.ends_with("-report"),
            !shard.asset.contains(['/', '\\', '\0']),
        ) {
            return Err(format!("invalid report shard coordinate for {owner}").into());
        }
        for name in &shard.members {
            let row = index.targets.get(name).ok_or("unknown shard member")?;
            if !report::member(
                row.shard == *owner,
                identifier(row.key.as_bytes(), 64),
                report::module_name(name.as_bytes()),
                !seen.insert(name),
            ) {
                return Err(format!("invalid report member {name}").into());
            }
        }
    }
    let present: Vec<_> = index.targets.keys().map(|n| seen.contains(n)).collect();
    if !report::complete(&present) {
        return Err("incomplete report index".into());
    }
    Ok(index)
}

// verus-boundary 2d6f321622036b18b039a452045f5eb1bb5ee34429cf060abfeac529db489459 Stream gzip and tar entries without extracting archive paths. Materialize only publisher names approved by select.
fn copy(path: &Path, wanted: &BTreeMap<String, &str>, output: &Path) -> Result<()> {
    let mut archive = tar::Archive::new(MultiGzDecoder::new(BufReader::new(File::open(path)?)));
    let mut copied = BTreeSet::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let name = entry.path_bytes();
        let key = std::str::from_utf8(&name)?;
        let target = wanted.get(key);
        match report::select(
            target.is_some(),
            entry.header().entry_type().is_file(),
            copied.contains(key),
        ) {
            report::Copy::Ignore => continue,
            report::Copy::Reject => {
                return Err(format!("invalid or duplicate report ZIP {key}").into())
            }
            report::Copy::Extract => {
                let module = target.ok_or("report entry is absent")?;
                copied.insert(key.to_owned());
                let mut out = File::create_new(output.join(format!("{module}.zip")))?;
                io::copy(&mut entry, &mut out)?;
            }
        }
    }
    let present: Vec<_> = wanted.keys().map(|k| copied.contains(k)).collect();
    if !report::complete(&present) {
        return Err("missing report ZIP".into());
    }
    Ok(())
}

// verus-boundary 9a7a349d3c22998c1d1e619870c7f234b3ebd0c6413b168944f3d4ff9aa997c8 Read the selected assets into scratch storage, compare measured sizes and hashes, and expose only complete module directories.
pub fn extract(
    index: &Index,
    reused: &BTreeSet<&str>,
    work: &Path,
    destination: &Path,
    mut fetch: impl FnMut(&str, &str, &Path) -> Result<()>,
) -> Result<usize> {
    let dir = destination.parent().ok_or("missing module parent")?;
    fs::create_dir_all(dir)?;
    let staging = tempfile::tempdir_in(dir)?;
    let path = work.join("shard");
    let mut count = 0;
    for shard in index.shards.values() {
        let wanted: BTreeMap<_, _> = shard
            .members
            .iter()
            .filter(|name| report::changed(reused.contains(name.as_str())))
            .map(|m| (format!("lean-inspector/modules/{m}.zip"), m.as_str()))
            .collect();
        if wanted.is_empty() {
            continue;
        }
        fetch(&shard.version, &shard.asset, &path)?;
        let (size, sha) = crate::downloads::measure(&path)?;
        if !report::measured(size, shard.bytes, sha == shard.sha256) {
            return Err(format!("report shard differs from index: {}", shard.asset).into());
        }
        copy(&path, &wanted, staging.path())?;
        fs::remove_file(&path)?;
        count += 1;
    }
    fs::rename(staging.path(), destination)?;
    Ok(count)
}
