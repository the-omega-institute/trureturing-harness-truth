//! Package only the eight files issued for this release. All paths are private
//! to the build. The public asset directory appears in a single rename.
use crate::*;
use flate2::{write::GzEncoder, Compression};
use std::io::{self, BufReader, BufWriter};
use tar::{Builder, Header};

pub const RECORD: &str = "truth-release-publication.v1.json";
const SUMS: &str = "SHA256SUMS";
const MANIFEST: &str = "release-manifest.v1.json";
const MEMBERS: [(&str, Option<&str>); 8] = [
    (SUMS, None),
    ("blueprint-index.v1.json", Some("blueprint_index")),
    ("raw-lean-report.json", Some("raw_lean_report")),
    (MANIFEST, None),
    ("source-snapshot.v1.json", Some("source_snapshot")),
    ("truth-export.v1.json", Some("truth_export")),
    ("truth-graph.v1.json", Some("truth_graph")),
    (RECORD, None),
];

// verus-boundary 516a42a7011ef667148d63aa674611d194ff53df1b05db9fa19c23da37961983 Stream a fixed tar header and measure the bytes consumed by tar. Supply remaining length and EOF to packaged.
pub(super) fn append(
    tar: &mut Builder<impl Write>,
    name: &str,
    size: u64,
    input: impl Read,
) -> Result<String> {
    let mut header = Header::new_ustar();
    header.set_path(name)?;
    header.set_size(size);
    header.set_mode(0o644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_cksum();
    let mut stream = Measured(input.take(size), Sha256::new());
    tar.append(&header, &mut stream)?;
    let eof = stream.0.get_mut().read(&mut [0])? == 0;
    ensure(
        policy::packaged(stream.0.limit(), eof),
        "bundle member length changed",
    )?;
    Ok(format!("{:x}", stream.1.finalize()))
}

// verus-boundary dfb1ee8abe3992512f0ccb6bfa670fd278b19f937727ac135a8b2a6479d2bb25 Encode the archive, parse metadata and feed manifest and archive_identity the measurements before finishing gzip.
pub(super) fn archive(bundle: &Path, release: &str, record: &[u8], out: impl Write) -> Result<()> {
    let mut tar = Builder::new(GzEncoder::new(out, Compression::new(6)));
    let mut sums = String::new();
    let mut stored = String::new();
    let mut inner = String::new();
    let mut artifacts = json!({});
    let mut manifest = Vec::new();
    for (name, role) in MEMBERS {
        if name == MANIFEST {
            manifest = fs::read(bundle.join(name))?;
            append(&mut tar, name, manifest.len() as u64, manifest.as_slice())?;
            continue;
        }
        let f = File::open(bundle.join(name))?;
        let hash = append(&mut tar, name, f.metadata()?.len(), BufReader::new(f))?;
        if let Some(key) = role {
            sums.push_str(&format!("{hash}  {name}\n"));
            artifacts[key] = json!({"file":name,"sha256":format!("sha256:{hash}")});
        } else if name == SUMS {
            stored = hash;
        } else {
            inner = hash;
        }
    }
    let m: Value = serde_json::from_slice(&manifest)?;
    let r: Value = serde_json::from_slice(record)?;
    ensure(
        policy::manifest(
            m["schema"] == "truth-release-scheduled",
            m["source"]["source_commit"] == r["source_commit"],
            m["source"]["source_tree"] == r["source_tree"],
            m["producer"]["package_commit"] == r["producer_commit"],
            m["sha256sums_digest"] == format!("sha256:{release}"),
            m["artifacts"] == artifacts,
        ),
        "manifest and issued files disagree",
    )?;
    ensure(
        policy::archive_identity(
            stored == release,
            hex(sums.as_bytes()) == release,
            inner == hex(record),
        ),
        "bundle changed after issuance",
    )?;
    tar.into_inner()?.finish()?.flush()?;
    Ok(())
}

// verus-boundary 7ef5d7d9fd690d3675fcf5e53688497d1ce011838e2f42023d28dc56c19b9b1f Observe directory entries for bundle_inventory and rename the two staged files together after successful I/O.
pub fn publish(bundle: &Path, assets: &Path, digest: &str, record: &[u8]) -> Result<()> {
    let release = digest
        .strip_prefix("sha256:")
        .ok_or("missing release digest")?;
    ensure(source::id(release, 64), "invalid release digest")?;
    let entries = fs::read_dir(bundle)?.collect::<io::Result<Vec<_>>>()?;
    let mut regular = [false; MEMBERS.len()];
    for entry in &entries {
        if let Some(i) = MEMBERS
            .iter()
            .position(|(name, _)| entry.file_name() == *name)
        {
            regular[i] = entry.file_type()?.is_file();
        }
    }
    ensure(
        policy::bundle_inventory(entries.len(), &regular),
        "unexpected bundle inventory",
    )?;
    ensure(!assets.try_exists()?, "asset directory already exists")?;
    let parent = assets.parent().ok_or("missing asset parent")?;
    fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".truth-")
        .tempdir_in(parent)?;
    let name = format!("truth-release-{release}.tar.gz");
    let output = File::create_new(stage.path().join(name))?;
    archive(bundle, release, record, BufWriter::new(output))?;
    File::create_new(stage.path().join(RECORD))?.write_all(record)?;
    fs::rename(stage.path(), assets)?;
    Ok(())
}
