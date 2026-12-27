//! Read the two Report selections and recover only the original Truth attempt.
use crate::{
    generation as gate, identifier,
    network::{github, request, response, Result, Transport},
    reader::REPOSITORY,
    report,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use zip::ZipArchive;

// verus-boundary 586030495e31416f8576562013dff5f50651a5f01c816c4d35f0a0d65d0bd0bc Use SHA-256 to measure the delivered bytes.
pub fn hash(raw: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(raw))
}

// verus-boundary 1476c4c1f860976c99e654fc4249d0807ce857c3b05821a0469965f0b4043607 Strip the protocol prefix and pass the hexadecimal bytes to identifier.
pub fn digest(s: &str) -> bool {
    s.strip_prefix("sha256:")
        .is_some_and(|v| identifier(v.as_bytes(), 64))
}

// verus-boundary 88b8328d4f8c1454b9a86ebcdb268084bcc8c6792d3582664611dd59e6321b2a Format the repository REST path for the GitHub transport.
pub fn get(io: &impl Transport, path: &str) -> Result<Value> {
    github(
        io,
        &["api", "--include", &format!("repos/{REPOSITORY}/{path}")],
    )
}

// GitHub returns repository-ID URLs. Read only the page number, never a new target.
// verus-boundary b3a1290f6c72bdd92d27011b21ca0da46982490161e8e50512fa6d58792d7b33 Decode Link fields and supply successor count and page number to page. Never forward a Link target.
fn continuation(headers: &str, page: u64) -> Result<gate::Page> {
    let mut count = 0;
    let mut next = 0;
    for (name, field) in headers.lines().filter_map(|line| line.split_once(':')) {
        if !name.eq_ignore_ascii_case("link") {
            continue;
        }
        for link in field.split(',') {
            let (url, rel) = link.trim().split_once(';').ok_or("invalid GitHub Link")?;
            match rel.trim() {
                "rel=\"prev\"" | "rel=\"first\"" | "rel=\"last\"" => continue,
                "rel=\"next\"" => (),
                _ => return Err("invalid GitHub link relation".into()),
            }
            count += 1;
            let query = url
                .trim()
                .strip_prefix('<')
                .and_then(|u| u.strip_suffix('>'))
                .and_then(|u| u.split_once('?'))
                .ok_or("invalid next page link")?
                .1;
            let mut values = query.split('&').filter_map(|p| p.strip_prefix("page="));
            next = values.next().ok_or("missing next page")?.parse()?;
            if values.next().is_some() {
                return Err("ambiguous page number".into());
            }
        }
    }
    Ok(gate::page(page, count, next))
}

// verus-boundary 69b5ed35ffe07f9f5eca2d0c0b0729420939a732595d7b98599579ad6af0f8bf Fetch and decode collection members at each page selected by page, preserving the original endpoint and query.
pub fn pages(io: &impl Transport, path: &str, key: Option<&str>) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    let mut page = 1;
    let base = format!("repos/{REPOSITORY}/{path}");
    let mut target = base.clone();
    loop {
        let (headers, body) =
            response(io, &["api", "--include", &target], false)?.ok_or("missing GitHub page")?;
        let value: Value = serde_json::from_slice(&body)?;
        let items = key.map_or(&value, |k| &value[k]);
        rows.extend_from_slice(items.as_array().ok_or("invalid GitHub page")?);
        match continuation(&headers, page)? {
            gate::Page::Done => return Ok(rows),
            gate::Page::Reject => return Err("nonconsecutive GitHub pagination".into()),
            gate::Page::Read(n) => {
                page = n;
                target = format!("{base}&page={n}");
            }
        }
    }
}

// verus-boundary b2ab4f41a1e1b92937e3ee46c4b13aa3f55bd436e6b2e75ff6e1967af95137b1 Request header-bearing GitHub artifact and release downloads and return the payload after response framing.
pub fn bytes(io: &impl Transport, path: &str, release: bool) -> Result<Vec<u8>> {
    let url = format!("repos/{REPOSITORY}/{path}");
    let args: &[&str] = if release {
        &[
            "api",
            "--include",
            "-H",
            "Accept: application/octet-stream",
            &url,
        ]
    } else {
        &["api", "--include", &url]
    };
    request(io, args, false)?.ok_or_else(|| "missing GitHub artifact".into())
}

// verus-boundary fb8b3dbeed93f81a5d5466b5b903707a9e7147cc7360c6bb2f5a7b97edd83d70 Decode ZIP footer and central header bytes before the ZIP library indexes names. Supply size, type and membership to document and bound decompression.
pub fn document(raw: &[u8], member: &str) -> Result<Vec<u8>> {
    // ZipArchive indexes by name. Independently check there is only one
    // central header and no other record hidden after its name.
    let end = raw
        .get(raw.len().checked_sub(22).ok_or("short pin ZIP")?..)
        .ok_or("bad ZIP footer")?;
    if &end[..12] != b"PK\x05\x06\x00\x00\x00\x00\x01\x00\x01\x00" || end[20..] != [0, 0] {
        return Err("expected a single pin document".into());
    }
    let u32at = |at: usize| u32::from_le_bytes(end[at..at + 4].try_into().unwrap()) as usize;
    let offset = u32at(16);
    let size = u32at(12);
    let dir = raw
        .get(offset..raw.len() - 22)
        .filter(|d| d.len() >= 46 && d.len() == size && d.starts_with(b"PK\x01\x02"))
        .ok_or("bad pin directory")?;
    let length = |i: usize| u16::from_le_bytes([dir[i], dir[i + 1]]) as usize;
    if 46 + length(28) + length(30) + length(32) != size {
        return Err("extra pin directory record".into());
    }
    let mut zip = ZipArchive::new(Cursor::new(raw))?;
    let count = zip.len();
    let entry = zip.by_index(0)?;
    let mode = entry.unix_mode().unwrap_or(0) & 0o170000;
    let len = entry.size();
    if !gate::document(
        count,
        entry.name_raw() == member.as_bytes(),
        entry.is_file() && !entry.encrypted() && matches!(mode, 0 | 0o100000),
        len,
    ) {
        return Err("unexpected pin document".into());
    }
    let mut buf = Vec::new();
    entry.take(4097).read_to_end(&mut buf)?;
    if buf.len() as u64 != len {
        return Err("pin length mismatch".into());
    }
    Ok(buf)
}

// verus-boundary 52f6b149fc81c517b22e3e318470d7345e8f8b6a2fbf00ba8884d913341e8a63 Decode Actions artifact attributes and feed artifact and measured before reading the ZIP.
fn download(io: &impl Transport, owner: u64, rows: &[&Value], member: &str) -> Result<Vec<u8>> {
    let row = rows.first().ok_or("missing pin")?;
    let id = row["id"].as_u64().unwrap_or(0);
    let length = row["size_in_bytes"].as_u64().unwrap_or(0);
    let run = &row["workflow_run"];
    if !gate::artifact(
        rows.len() == 1,
        row["expired"] == false,
        run["head_branch"] == "dev",
        owner,
        run["id"].as_u64().unwrap_or(0),
        id,
        length,
    ) {
        return Err("invalid, ambiguous or expired pin".into());
    }
    let raw = bytes(io, &format!("actions/artifacts/{id}/zip"), false)?;
    if !report::measured(raw.len() as u64, length, row["digest"] == hash(&raw)) {
        return Err("pin digest mismatch".into());
    }
    document(&raw, member)
}

// verus-boundary f0b757b14932d949ac8bd6d7597d6678cb4f09941a0d125c72bf351239c36e54 Locate the named Actions artifact and decode only the unique Report source field.
pub fn phase(io: &impl Transport, owner: u64, phase: &str) -> Result<String> {
    let name = format!("report-pin-{phase}-{owner}");
    let path = format!("actions/runs/{owner}/artifacts?name={name}&per_page=100");
    let rows = pages(io, &path, Some("artifacts"))?;
    let found: Vec<_> = rows.iter().filter(|r| r["name"] == name).collect();
    let raw = download(io, owner, &found, "selection.json")?;
    let fields = crate::canonical::checked_fields(&raw)?;
    let source: String =
        serde_json::from_str(fields.get("source").ok_or("missing Report source")?.get())?;
    if !source.is_empty() && !identifier(source.as_bytes(), 40) {
        return Err("invalid Report owner selection".into());
    }
    Ok(source)
}

// verus-boundary ea291a8f318484cde8609dc38b324d8c6236944dfdc73a628bfc5c4fb08d24db Project GitHub job and step results in attempt order for before_upload.
fn prior(io: &impl Transport, run: u64, attempt: u64) -> Result<bool> {
    let path = format!("actions/runs/{run}/jobs?filter=all&per_page=100");
    let mut prior = vec![];
    for j in pages(io, &path, Some("jobs"))? {
        if j["name"] != "pin" {
            continue;
        }
        let n = j["run_attempt"].as_u64().ok_or("missing job attempt")?;
        if n >= attempt {
            continue;
        }
        let saves: Vec<_> = j["steps"]
            .as_array()
            .ok_or("missing job steps")?
            .iter()
            .filter(|s| s["name"] == "Save Truth generations")
            .collect();
        prior.push(gate::Prior {
            attempt: n,
            failed_or_cancelled: j["conclusion"] == "failure" || j["conclusion"] == "cancelled",
            one_skipped_save: saves.len() == 1 && saves[0]["conclusion"] == "skipped",
        });
    }
    prior.sort_by_key(|j| j.attempt);
    Ok(gate::before_upload(attempt, &prior))
}

// verus-boundary d0553458e5e0ba7ec3490371a4d0a55063092833e6dba5de3bab03ed818076c4 Supply artifact counts to retry and fetch the authorized original document or job observations.
pub fn existing(io: &impl Transport, run: u64, attempt: u64) -> Result<Option<Vec<u8>>> {
    if gate::retry(attempt, 0, 0) == gate::Retry::Select {
        return Ok(None);
    }
    let name = format!("generation-pin-{run}");
    let rows = pages(
        io,
        &format!("actions/runs/{run}/artifacts?per_page=100"),
        Some("artifacts"),
    )?;
    let found: Vec<_> = rows.iter().filter(|r| r["name"] == name).collect();
    match gate::retry(attempt, rows.len(), found.len()) {
        gate::Retry::Read => Ok(Some(download(io, run, &found, "sources.json")?)),
        gate::Retry::CheckJobs if prior(io, run, attempt)? => Ok(None),
        _ => Err("missing or ambiguous original Truth batch".into()),
    }
}
