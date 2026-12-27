//! Read the two consumed members of an Inspector module. Materials stay opaque.
use crate::{assembly, canonical, identifier, network::Result};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::BTreeSet,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};

const RAW: &str = "raw-lean-report.json";
const ORIGIN: &str = "raw-lean-report.json.provenance.json";
const MATERIALS: &str = "raw-lean-report.json.materials.zip";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Module<'a> {
    schema: String,
    #[serde(borrow)]
    modules: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Origin<'a> {
    module: String,
    report_sha256: String,
    inspector_executable_sha256: String,
    producer_sources_sha256: String,
    #[serde(borrow)]
    input_projection: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Projection<'a> {
    schema: String,
    module: String,
    #[serde(borrow)]
    inputs: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    r#type: String,
    owner: String,
    name: String,
}

// verus-boundary 86c701cc7a7d31b9ba8e08370586ad1c8a06178a5602807d554366e6a3b78a10 Serde structs also accept positional arrays. Require the actual object wire shape at every level.
fn object<'a, T: Deserialize<'a>>(raw: &'a RawValue) -> Result<T> {
    if !raw.get().starts_with('{') {
        return Err("expected an Inspector JSON object".into());
    }
    Ok(serde_json::from_str(raw.get())?)
}

// verus-boundary 367fdcee037c201d2b6e8d214cf4962f256df468b4214b7839e86c816615068a Decode strict Inspector record fields. Observe membership, module identity and projection uniqueness for the verified admission decisions.
pub fn decode(name: &str, raw: &[u8], origin: &[u8], out: &mut dyn Write) -> Result<()> {
    let module: Module = object(serde_json::from_slice(raw)?)?;
    let row = *module.modules.first().ok_or("no module row")?;
    let mut fields = canonical::fields(row)?;
    let identity: String =
        serde_json::from_str(fields.remove("module").ok_or("missing module")?.get())?;
    for key in ["source_path", "source_sha256", "imports", "declarations"] {
        fields
            .remove(key)
            .ok_or_else(|| format!("missing Inspector field {key}"))?;
    }
    for key in [
        "information_registration_errors",
        "information_templates",
        "utility_refutation",
    ] {
        fields.remove(key);
    }
    let provenance: Origin = object(serde_json::from_slice(origin)?)?;
    let projection: Projection = object(provenance.input_projection)?;
    let mut names = BTreeSet::new();
    let mut entries = Vec::new();
    for input in projection.inputs {
        let item: Entry = object(input)?;
        let kind = item.r#type.strip_prefix("LeanInformationAudit.Contract.");
        entries.push(assembly::input(
            matches!(
                kind,
                Some("Registration" | "TemplateEnrollment" | "RootCatalog" | "Seal")
            ),
            item.owner == name,
            !item.name.is_empty(),
            names.insert(item.name),
        ));
    }
    // The published shard is authenticated before extraction. The Inspector
    // check_origin(..., check_report=False) contract checks digest syntax here.
    let hashes = [
        &provenance.report_sha256,
        &provenance.producer_sources_sha256,
        &provenance.inspector_executable_sha256,
    ]
    .map(|h| identifier(h.as_bytes(), 64));
    if !assembly::admitted(
        module.schema == "stratalint-raw-lean-report-v4",
        module.modules.len() == 1,
        identity == name && fields.is_empty(),
        provenance.module == name,
        projection.schema == "stratalint-judge-input-projection-v1" && projection.module == name,
        crate::report::complete(&hashes),
        crate::report::complete(&entries),
    ) {
        return Err(format!("invalid Inspector row or provenance for {name}").into());
    }
    canonical::write(row, out)?;
    Ok(out.write_all(b"\n")?)
}

// verus-boundary 072b7821b3432910b695d7ca6675d257ecea899d5f35a08f7fe3310e40aeb9b1 Read the central directory count before name lookup can collapse duplicate entries. Check type and encryption even for the unopened materials.
pub fn stream(path: &Path, name: &str, out: &mut dyn Write) -> Result<()> {
    let mut file = BufReader::new(File::open(path)?);
    // The pinned Inspector emits a single-disk, comment-free ZIP. Check the
    // number of *bytes* occupied by the three headers too. zip indexes by name
    // and stops after the declared count, even if another record follows.
    use std::os::unix::fs::FileExt;
    let end_at = file.seek(SeekFrom::End(-22))?;
    let mut end = [0u8; 22];
    file.read_exact(&mut end)?;
    if !end.starts_with(b"PK\x05\x06") || end[20..] != [0, 0] || end[8..10] != end[10..12] {
        return Err("invalid Inspector ZIP directory".into());
    }
    let count = u16::from_le_bytes([end[10], end[11]]);
    let size = u32::from_le_bytes(end[12..16].try_into()?) as u64;
    let directory = file.get_ref().try_clone()?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut cursor = zip.central_directory_start();
    let start = cursor;
    let unique = zip.len();
    let mut entries = Vec::new();
    for key in [RAW, ORIGIN, MATERIALS] {
        let i = zip
            .index_for_name(key)
            .ok_or("missing Inspector ZIP member")?;
        let member = zip.by_index_raw(i)?;
        entries.push((member.central_header_start(), key, member.encrypted()));
    }
    entries.sort_unstable();
    for (offset, key, encrypted) in entries {
        let mut h = [0; 46];
        directory.read_exact_at(&mut h, offset)?;
        let short = |i: usize| u16::from_le_bytes([h[i], h[i + 1]]);
        let length = usize::from(short(28));
        let mut raw_name = vec![0; length];
        directory.read_exact_at(&mut raw_name, offset + 46)?;
        let exact = offset == cursor && h.starts_with(b"PK\x01\x02") && raw_name == key.as_bytes();
        // Inspector reads the high file attributes even for non-Unix creators.
        let kind = u32::from(short(40)) & 0o170000;
        if !assembly::member(count, unique, exact, encrypted, kind) {
            return Err(format!("invalid Inspector ZIP member {key}").into());
        }
        cursor += 46 + length as u64 + u64::from(short(30)) + u64::from(short(32));
    }
    // Large materials can make the publisher emit the ZIP64 end and locator.
    let mut magic = [0; 4];
    directory.read_exact_at(&mut magic, cursor)?;
    if !assembly::directory(
        cursor - start,
        size,
        end_at.checked_sub(cursor),
        magic == *b"PK\x06\x06",
    ) {
        return Err("unexpected Inspector central directory extent".into());
    }
    let mut raw = Vec::new();
    let mut origin = Vec::new();
    zip.by_name(RAW)?.read_to_end(&mut raw)?;
    zip.by_name(ORIGIN)?.read_to_end(&mut origin)?;
    decode(name, &raw, &origin, out)
}
