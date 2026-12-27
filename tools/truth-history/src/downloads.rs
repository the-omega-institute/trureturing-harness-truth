//! Download current Report inputs and stage a predecessor only after admission.
use crate::{
    asset, coordinate, identifier,
    network::{Result, System, Transport},
    reader::{Publication, Release, RECORD, REPOSITORY},
    report,
    shards::{self, Index},
};
use flate2::read::MultiGzDecoder;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
    time::Duration,
};

const RAW: &str = "raw-lean-report.json";
const BLUEPRINT: &str = "blueprint-index.v1.json";
const MEMBERS: [&str; 8] = [
    RECORD,
    RAW,
    BLUEPRINT,
    "release-manifest.v1.json",
    "source-snapshot.v1.json",
    "truth-graph.v1.json",
    "truth-export.v1.json",
    "SHA256SUMS",
];
const SAFE: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

pub trait Source {
    fn fetch(&self, version: &str, name: &str, to: &Path, optional: bool) -> Result<bool>;
    fn prepare_index(&self, source: &str, producer: Option<&str>) -> Result<()>;
}

pub struct Public<T> {
    pub transport: T,
    pub producer: String,
}
impl<T: Transport> Source for Public<T> {
    // verus-boundary 702fb55dfbcd54490643ae443ca8ce6f7532e128f99ec0a105243c29c0ddb9fe Invoke Git on the validated prior commit and pass observed process results to tree, probe and succeeded.
    fn prepare_index(&self, source: &str, producer: Option<&str>) -> Result<()> {
        use report::{Probe, Tree};
        match report::tree(
            identifier(source.as_bytes(), 40),
            identifier(self.producer.as_bytes(), 40),
            producer == Some(self.producer.as_str()),
        ) {
            Tree::Skip => return Ok(()),
            Tree::Reject => return Err("invalid source or producer for Blueprint reuse".into()),
            Tree::Probe => (),
        }
        let tree = format!("{source}^{{tree}}");
        let mut fetched = false;
        loop {
            let result =
                self.transport
                    .read("git", &["cat-file", "-e", &tree], Duration::from_secs(120))?;
            match report::probe(result.code, fetched) {
                Probe::Ready => return Ok(()),
                Probe::Reject => return Err("cannot read the selected predecessor tree".into()),
                Probe::Fetch => {
                    let reply = self.transport.read(
                        "git",
                        &[
                            "fetch",
                            "--no-tags",
                            "--depth=1",
                            "--filter=blob:none",
                            "origin",
                            source,
                        ],
                        Duration::from_secs(900),
                    )?;
                    if !crate::oci::succeeded(reply.code) {
                        return Err("cannot fetch the selected predecessor tree".into());
                    }
                    fetched = true;
                }
            }
        }
    }
    // verus-boundary c27699e45b8d3862049c715e50f6f72fe44729278604978effbbce3c0d953404 Stream the requested public asset and supply the curl and HTTP statuses to downloaded.
    fn fetch(&self, version: &str, name: &str, to: &Path, optional: bool) -> Result<bool> {
        let url = format!(
            "https://github.com/{REPOSITORY}/releases/download/{}/{}",
            utf8_percent_encode(version, SAFE),
            utf8_percent_encode(name, SAFE)
        );
        let out = to.to_str().ok_or("non-UTF-8 output path")?;
        let r = self.transport.read(
            "curl",
            &[
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--retry",
                "3",
                "--speed-limit",
                "1",
                "--speed-time",
                "120",
                "--output",
                out,
                "--write-out",
                "%{http_code}",
                "--",
                &url,
            ],
            Duration::from_secs(4 * 60 * 60),
        )?;
        match report::downloaded(
            r.code == Some(0),
            optional,
            r.code == Some(22),
            r.stdout == b"404",
        ) {
            report::Download::Accept => Ok(true),
            report::Download::Cold => Ok(false),
            report::Download::Reject => Err(format!(
                "asset download failed for {version}/{name} (exit {:?})",
                r.code
            )
            .into()),
        }
    }
}

// verus-boundary a036a6063e04c5bb1e76c5126c9c21bc83faf68a2c0b3a32a2756689c317c53e Measure compressed files on disk without buffering the full asset in memory.
pub fn measure(path: &Path) -> Result<(u64, String)> {
    let mut digest = Sha256::new();
    let size = io::copy(&mut File::open(path)?, &mut digest)?;
    Ok((size, format!("{:x}", digest.finalize())))
}

// verus-boundary c48d00cce5b5485c5e50d45b2af2162f0959b5356323755ebeffaf5d4c6bf509 Read asset metadata for the shared release digest and size check.
fn verify(path: &Path, name: &str, release: &Release) -> Result<()> {
    let mut matches = release.assets.nodes.iter().filter(|a| a.name == name);
    let meta = matches.next().ok_or("missing publication asset")?;
    let (length, hash) = measure(path)?;
    if !asset(
        1 + matches.count(),
        length,
        meta.size,
        meta.digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            == Some(hash.as_str()),
    ) {
        return Err(format!("asset differs from published digest or size: {name}").into());
    }
    Ok(())
}

// verus-boundary 5fb9a05808bd126447d81cc268e86fa5855cc75e9db88b2152e89a80b1772724 Decode only the eight published names. Copy the three consumed files to fixed paths and record exact membership.
fn unpack(path: &Path, dir: &Path) -> Result<bool> {
    let mut archive = tar::Archive::new(MultiGzDecoder::new(BufReader::new(File::open(path)?)));
    let mut seen = [false; 8];
    for item in archive.entries()? {
        let mut entry = item?;
        let key = entry.path_bytes();
        let name = key.strip_prefix(b"./").unwrap_or(&key);
        let Some(i) = MEMBERS.iter().position(|s| s.as_bytes() == name) else {
            continue;
        };
        if report::select(true, entry.header().entry_type().is_file(), seen[i])
            != report::Copy::Extract
        {
            return Err("duplicate or nonregular prior bundle file".into());
        }
        seen[i] = true;
        if matches!(MEMBERS[i], RECORD | RAW | BLUEPRINT) {
            io::copy(&mut entry, &mut File::create_new(dir.join(MEMBERS[i]))?)?;
        }
    }
    Ok(report::complete(&seen))
}

// verus-boundary 47511dcb86e7246414990594aa9016860118aafa97cfd559ceacaa7381ead77c Read the source checkout's Inspector pin for the wire contract shared with the Lean assembly command.
pub fn wire(pin: &Path) -> Result<()> {
    let profile: toml::Table = toml::from_str(&fs::read_to_string(pin)?)?;
    let inspector = profile
        .get("tools")
        .and_then(|v| v.get("http:trureturing-lean-report"));
    let version = inspector
        .and_then(|v| v.get("version"))
        .and_then(|v| v.as_str());
    let directory = inspector
        .and_then(|v| v.get("bin_path"))
        .and_then(|v| v.as_str());
    // Both protected builders run on Linux ARM64. Identify the source-selected
    // codec by its release digest even when qualifying the builder on macOS.
    let checksum = inspector
        .and_then(|v| v.get("platforms"))
        .and_then(|v| v.get("linux-arm64"))
        .and_then(|v| v.get("checksum"))
        .and_then(|v| v.as_str());
    if !report::codec(
        directory == Some("tools/lean-inspector"),
        version == Some("0.1.0-alpha.1"),
        checksum == Some("sha256:3cd04fce82e39ebd6cf18726b31381bb13596a5a6bc3edf7f365ac4a38367080"),
    ) {
        return Err("unsupported source Inspector report encoding".into());
    }
    Ok(())
}

// verus-boundary 3e4100eb1631b11bd8ec2a15f7c6ddf2fe7a748e02c5d88f5c41f34fcc542d06 Probe the exact prefix and suffix of the source-selected v4 envelope. Leave row parsing to Lean deposit.
fn compatible(path: &Path) -> Result<bool> {
    const PREFIX: &[u8] = br#"{"modules": ["#;
    const SUFFIX: &[u8] = b"], \"schema\": \"stratalint-raw-lean-report-v4\"}\n";
    let mut input = File::open(path)?;
    if input.metadata()?.len() < (PREFIX.len() + SUFFIX.len()) as u64 {
        return Ok(false);
    }
    let mut first = [0; PREFIX.len()];
    let mut last = [0; SUFFIX.len()];
    input.read_exact(&mut first)?;
    input.seek(SeekFrom::End(-(SUFFIX.len() as i64)))?;
    input.read_exact(&mut last)?;
    Ok(first == PREFIX && last == SUFFIX)
}

// verus-boundary 253a26364b03108656cd782665646e2dbbf0c14765119619571bcd0d51ec6f50 Decode the two publication records, read the prior bundle and pass metadata to base, tree and reusable.
fn prior<'a>(
    src: &impl Source,
    release: &Release,
    index: &'a Index,
    work: &Path,
) -> Result<Option<BTreeSet<&'a str>>> {
    let tag = &release.tag;
    let hash = tag
        .strip_prefix("truth-release-")
        .filter(|s| identifier(s.as_bytes(), 64))
        .ok_or("invalid Truth release tag")?;
    let record = work.join(RECORD);
    src.fetch(tag, RECORD, &record, false)?;
    verify(&record, RECORD, release)?;
    let bytes = fs::read(record)?;
    let p: Publication = serde_json::from_slice(&bytes)?;
    let commit = &p.source_commit;
    if !coordinate(
        p.schema == "truth-release-publication.v1",
        p.release_digest.strip_prefix("sha256:") == Some(hash),
        identifier(commit.as_bytes(), 40) && commit == &release.source_commit,
    ) {
        return Err("predecessor publication coordinate differs".into());
    }
    let prev = work.join("previous.json");
    if !src.fetch(
        &format!("lean-modules-{commit}-report"),
        "index.json",
        &prev,
        true,
    )? {
        return Ok(None);
    }
    let old = shards::parse(&fs::read(prev)?, commit)?;
    let same = old.mathlib == index.mathlib;
    if report::base(same, None, None, false) != report::Base::Bundle {
        return Ok(None);
    }
    let name = format!("{tag}.tar.gz");
    let archive = work.join("prior.tar.gz");
    src.fetch(tag, &name, &archive, false)?;
    verify(&archive, &name, release)?;
    let dir = work.join("bundle");
    fs::create_dir(&dir)?;
    let complete = unpack(&archive, &dir)?;
    if report::base(same, Some(complete), None, false) != report::Base::Compare {
        return Ok(None);
    }
    let outer = crate::oci::document(&bytes)?;
    let inner = crate::oci::document(&fs::read(dir.join(RECORD))?)?;
    let matches = outer == inner;
    match report::base(
        same,
        Some(complete),
        Some(matches),
        matches && compatible(&dir.join(RAW))?,
    ) {
        report::Base::Cold => return Ok(None),
        report::Base::Reuse => (),
        _ => return Err("publication and previous bundle disagree".into()),
    }
    src.prepare_index(commit, outer["producer_commit"].as_str())?;
    let reused: BTreeSet<_> = index
        .targets
        .iter()
        .filter_map(|(name, row)| {
            let old = old.targets.get(name);
            report::reusable(old.is_some(), old.is_some_and(|prev| prev.key == row.key))
                .then_some(name.as_str())
        })
        .collect();
    fs::write(dir.join("reuse.json"), serde_json::to_vec(&reused)?)?;
    Ok(Some(reused))
}

// verus-boundary e2589493327fe372dead284a1ad54f5ca6000cd2055f2211988218e5a5af2223 Read the pinned index and selection, issue downloads, and commit the inventory only after all outputs were staged.
pub fn read(
    src: &impl Source,
    commit: &str,
    digest: &str,
    selection: &Path,
    base: &Path,
    inventory: &Path,
    modules: &Path,
) -> Result<()> {
    if !identifier(commit.as_bytes(), 40)
        || !digest
            .strip_prefix("sha256:")
            .is_some_and(|h| identifier(h.as_bytes(), 64))
    {
        return Err("invalid pinned Report input".into());
    }
    if base.try_exists()? || inventory.try_exists()? || modules.try_exists()? {
        return Err("Report output already exists".into());
    }
    let scratch = tempfile::tempdir_in(base.parent().ok_or("no base directory")?)?;
    let work = scratch.path();
    let file = work.join("index.json");
    let version = format!("lean-modules-{commit}-report");
    src.fetch(&version, "index.json", &file, false)?;
    let bytes = fs::read(file)?;
    if !report::pinned(
        identifier(commit.as_bytes(), 40),
        format!("sha256:{:x}", Sha256::digest(&bytes)) == digest,
    ) {
        return Err("Report index differs from generation pin".into());
    }
    let index = shards::parse(&bytes, commit)?;
    let selected: Option<Release> = serde_json::from_slice(&fs::read(selection)?)?;
    let previous = match selected {
        Some(r) => prior(src, &r, &index, work)?,
        None => None,
    };
    let empty = BTreeSet::new();
    let reused = previous.as_ref().unwrap_or(&empty);
    let plan = work.join("inventory.json");
    let names: Vec<_> = index.targets.keys().collect();
    fs::write(&plan, serde_json::to_vec(&names)?)?;
    let count = shards::extract(&index, reused, work, modules, |v, n, p| {
        src.fetch(v, n, p, false).map(|_| ())
    })?;
    if previous.is_some() {
        if let Err(error) = fs::rename(work.join("bundle"), base) {
            fs::remove_dir_all(modules)?;
            return Err(error.into());
        }
    }
    if let Err(error) = fs::rename(plan, inventory) {
        fs::remove_dir_all(modules)?;
        if previous.is_some() {
            fs::rename(base, work.join("bundle"))?;
        }
        return Err(error.into());
    }
    println!(
        "TRUTH_RELEASE_REPORTS reused={} downloaded_shards={count} release={version}",
        reused.len()
    );
    Ok(())
}

// verus-boundary 4f67301c82166a6d7daf4ca95c06094f38e07464f7290d1909ea4832083bcc89 Read the pinned producer, paths and source-selected Inspector profile from the workflow.
pub fn run(args: &[String]) -> Result<()> {
    let [commit, digest, selection, base, inventory, modules] = args else {
        return Err(
            "expected reports SOURCE INDEX_DIGEST SELECTION PREVIOUS_DIR INVENTORY MODULE_DIR"
                .into(),
        );
    };
    wire(Path::new(".config/mise/conf.d/lean-inspector.toml"))?;
    read(
        &Public {
            transport: System,
            producer: std::env::var("TRUTH_TOOLS_COMMIT")?,
        },
        commit,
        digest,
        Path::new(selection),
        Path::new(base),
        Path::new(inventory),
        Path::new(modules),
    )
}
