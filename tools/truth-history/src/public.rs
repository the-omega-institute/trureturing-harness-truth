//! Public release verification for both generation slots. No release writes.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (correct_tag && draft == Some(false) && preview == Some(false) && published)
))]
pub fn stable_release(
    correct_tag: bool,
    draft: Option<bool>,
    preview: Option<bool>,
    published: bool,
) -> bool {
    correct_tag && draft == Some(false) && preview == Some(false) && published
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (count == 1 && uploaded && size > 0 && digest)
))]
pub fn listed(count: usize, uploaded: bool, size: u64, digest: bool) -> bool {
    count == 1 && uploaded && size > 0 && digest
}

#[cfg_attr(verus_keep_ghost, verus_spec(retry => ensures
    retry == (status == Some(92i32) && !http1)
))]
pub fn fallback(status: Option<i32>, http1: bool) -> bool {
    status == Some(92) && !http1
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (source && commit && tree)
))]
pub fn pinned(source: bool, commit: bool, tree: bool) -> bool {
    source && commit && tree
}

#[derive(Debug, PartialEq, Eq)]
pub enum Producer {
    Reject,
    Other,
    Match,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Producer::Reject) == !(count == 1 && literal && checkouts > 0 && bound),
    (r == Producer::Other) == (count == 1 && literal && checkouts > 0 && bound && !matches),
    (r == Producer::Match) == (count == 1 && literal && checkouts > 0 && bound && matches),
))]
pub fn certified(
    count: usize,
    literal: bool,
    checkouts: usize,
    bound: bool,
    matches: bool,
) -> Producer {
    if count != 1 || !literal || checkouts == 0 || !bound {
        Producer::Reject
    } else if matches {
        Producer::Match
    } else {
        Producer::Other
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Signer {
    Unrelated,
    Reject,
    Inspect,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Signer::Unrelated) == !subject,
    (r == Signer::Reject) == (subject && !revision),
    (r == Signer::Inspect) == (subject && revision),
))]
pub fn signer(subject: bool, revision: bool) -> Signer {
    if !subject {
        Signer::Unrelated
    } else if !revision {
        Signer::Reject
    } else {
        Signer::Inspect
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (!found && regular && size == expected)
))]
pub fn member(found: bool, regular: bool, size: u64, expected: u64) -> bool {
    !found && regular && size == expected
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (count == 1)
))]
pub fn sole(count: usize) -> bool {
    count == 1
}

#[cfg(not(verus_keep_ghost))]
pub use mirror::*;

#[cfg(not(verus_keep_ghost))]
mod mirror {
    use super::*;
    use crate::{
        coordinate, downloads, identifier,
        network::{github_object, request, Result, System, Transport},
        oci, pins,
        reader::{Publication, RECORD, REPOSITORY},
        report,
    };
    use flate2::read::MultiGzDecoder;
    use serde_json::{json, value::RawValue, Value};
    use std::{
        collections::BTreeSet,
        env, fs,
        io::{BufReader, Read, Write},
        path::Path,
        time::Duration,
    };

    pub(crate) const REGISTRY: &str = "ghcr.io/the-omega-institute/trureturing/truth-release";
    const WORKFLOW: &str = ".github/workflows/truth-release-publish.yml";
    const READ: Duration = Duration::from_secs(180);

    // verus-boundary ccf8eaea3ab64c532cd502b0f02058a7de1aa12970b9255aa696ee1c4183e71c Build the GitHub release or commit resource path for the checked object reader.
    pub(crate) fn get(io: &impl Transport, path: &str) -> Result<Value> {
        github_object(
            io,
            &["api", "--include", &format!("repos/{REPOSITORY}/{path}")],
        )
    }

    // verus-boundary 20475be215fdddb082651d6c38809c965a23a5a47432edb4f9600b8908c6e872 Extract the fixed tag prefix and pass the remaining bytes to identifier.
    pub(crate) fn release_id(tag: &str) -> Result<String> {
        let hash = tag
            .strip_prefix("truth-release-")
            .filter(|s| identifier(s.as_bytes(), 64))
            .ok_or("invalid Truth tag")?;
        Ok(format!("sha256:{hash}"))
    }

    pub(crate) struct Asset<'a> {
        pub size: u64,
        pub digest: &'a str,
    }

    // verus-boundary 16986f1e6a7ac938dca47454e462b0a11cd5203ebd3eeee44e111ec17cf89284 Read matching asset names, state, size and digest fields for listed.
    pub(crate) fn metadata<'a>(release: &'a Value, name: &str) -> Result<Asset<'a>> {
        let mut rows = release["assets"]
            .as_array()
            .ok_or("missing public assets")?
            .iter()
            .filter(|v| v["name"] == name);
        let row = rows
            .next()
            .ok_or_else(|| format!("missing public asset {name}"))?;
        let size = row["size"].as_u64().unwrap_or_default();
        let digest = row["digest"].as_str().unwrap_or_default();
        if !listed(
            1 + rows.count(),
            row["state"] == "uploaded",
            size,
            pins::digest(digest),
        ) {
            return Err(format!("invalid public asset {name}").into());
        }
        Ok(Asset { size, digest })
    }

    // verus-boundary 0a82c970c152d79db039196add8a83034e1fb70ff08e88e0a2d0888c29bbd53a Execute HTTPS downloads with fallback and measure the file for measured.
    fn fetch(
        io: &impl Transport,
        tag: &str,
        name: &str,
        dir: &Path,
        expected: &Asset<'_>,
    ) -> Result<()> {
        let path = dir.join(name);
        let url = format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{name}");
        let out = path.to_str().ok_or("non-UTF8 mirror path")?;
        let mut http1 = false;
        loop {
            let mut args = vec![
                "--disable",
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--retry",
                "3",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
            ];
            if http1 {
                args.push("--http1.1");
            }
            args.extend(["--output", out, &url]);
            let reply = io.read("curl", &args, Duration::from_secs(3600))?;
            if fallback(reply.code, http1) {
                http1 = true;
                continue;
            }
            if !oci::succeeded(reply.code) {
                return Err(
                    format!("public download of {name} failed (curl {:?})", reply.code).into(),
                );
            }
            break;
        }
        let (size, hash) = downloads::measure(&path)?;
        if !report::measured(
            size,
            expected.size,
            expected.digest == format!("sha256:{hash}"),
        ) {
            return Err(format!("public asset differs from release metadata: {name}").into());
        }
        Ok(())
    }

    // verus-boundary 6172cca69b1e606e6c07edaed1ab4afce51bbce4fe1d2c338bc5a5663d010986 Read the certified workflow text, extract literal assignments and checkout references for certified.
    fn literal_producer(io: &impl Transport, revision: &str, producer: &str) -> Result<Producer> {
        let path = format!("repos/{REPOSITORY}/contents/{WORKFLOW}?ref={revision}");
        let raw = request(
            io,
            &[
                "api",
                "--include",
                "-H",
                "Accept: application/vnd.github.raw+json",
                &path,
            ],
            false,
        )?
        .ok_or("missing certified workflow")?;
        let workflow = std::str::from_utf8(&raw)?;
        // Recognize the literal env and checkout layout used by the signing workflow.
        // A nested assignment would shadow the authenticated top-level pin.
        let lines: Vec<_> = workflow.lines().collect();
        let count = lines
            .iter()
            .filter(|l| l.trim_start().starts_with("TRUTH_TOOLS_COMMIT:"))
            .count();
        let pin = lines
            .windows(2)
            .find_map(|pair| {
                if pair[0] == "env:" {
                    pair[1].strip_prefix("  TRUTH_TOOLS_COMMIT: ")
                } else {
                    None
                }
            })
            .unwrap_or_default();
        let mut checkouts = 0;
        let mut bound = true;
        for (i, line) in lines.iter().enumerate() {
            if line.trim() == "repository: the-omega-institute/trureturing-harness-truth" {
                checkouts += 1;
                bound &= i >= 2
                    && lines[i - 2].trim().starts_with("uses: actions/checkout@")
                    && lines[i - 1].trim() == "with:"
                    && lines
                        .get(i + 1)
                        .is_some_and(|l| l.trim() == "ref: ${{ env.TRUTH_TOOLS_COMMIT }}");
            }
        }
        Ok(certified(
            count,
            identifier(pin.as_bytes(), 40),
            checkouts,
            bound,
            pin == producer,
        ))
    }

    // verus-boundary 812586531f162649947872a4722cea7dd6d6556c215b590bfc2e20ade277a57b Invoke gh attestation verify for the protected dev workflow, decode subjects and read the certificate revision for literal_producer.
    fn signature(io: &impl Transport, reference: &str, digest: &str, producer: &str) -> Result<()> {
        let reply = io.read(
            "gh",
            &[
                "attestation",
                "verify",
                &format!("oci://{reference}"),
                "--repo",
                REPOSITORY,
                "--source-ref",
                "refs/heads/dev",
                "--cert-identity",
                &format!("https://github.com/{REPOSITORY}/{WORKFLOW}@refs/heads/dev"),
                "--format",
                "json",
            ],
            READ,
        )?;
        if !oci::succeeded(reply.code) {
            return Err("GitHub attestation verification failed".into());
        }
        let subject = json!({"name":REGISTRY,"digest":{"sha256":&digest[7..]}});
        let entries: Vec<&RawValue> = serde_json::from_slice(&reply.stdout)?;
        for entry in entries {
            let data = oci::document(entry.get().as_bytes())?;
            let result = &data["verificationResult"];
            let matches = result["statement"]["subject"]
                .as_array()
                .is_some_and(|s| s.contains(&subject));
            let revision = result["signature"]["certificate"]["buildSignerDigest"]
                .as_str()
                .unwrap_or_default();
            match signer(matches, identifier(revision.as_bytes(), 40)) {
                Signer::Unrelated => continue,
                Signer::Reject => return Err("invalid signing revision".into()),
                Signer::Inspect => match literal_producer(io, revision, producer)? {
                    Producer::Reject => {
                        return Err("unrecognized certified producer selection".into())
                    }
                    Producer::Other => continue,
                    Producer::Match => return Ok(()),
                },
            }
        }
        Err("no matching Truth subject and certified producer".into())
    }

    // verus-boundary 2719f137af3feac120235ade0f09c4bf16aa8f2712df6e694236d95a817dadb8 Collect distinct, validated OCI digests from release notes and apply sole.
    pub(crate) fn reference(body: &str) -> Result<&str> {
        let prefix = format!("{REGISTRY}@");
        let mut digests = BTreeSet::new();
        for part in body.split(&prefix).skip(1) {
            let Some(digest) = part.get(..71) else {
                continue;
            };
            if pins::digest(digest)
                && !matches!(part.as_bytes().get(71), Some(b'0'..=b'9' | b'a'..=b'f'))
            {
                digests.insert(digest);
            }
        }
        if !sole(digests.len()) {
            return Err("expected one immutable Truth manifest".into());
        }
        Ok(*digests.first().unwrap())
    }

    struct Public {
        pub tag: String,
        pub source: String,
        pub producer: String,
        pub reference: String,
        pub record: Vec<u8>,
    }

    // verus-boundary 7f5db94b66a4ee654b655f9e521477a474a8616afa8355e5bd6c61a63d2facbb Read the release, record, Git tree and immutable OCI objects. Decode metadata for stable_release, coordinate, pinned and check_manifest.
    fn inspect(
        io: &impl Transport,
        release: &Value,
        tag: &str,
        dir: &Path,
        expected: Option<&str>,
    ) -> Result<Public> {
        let id = release_id(tag)?;
        if !stable_release(
            release["tag_name"] == tag,
            release["draft"].as_bool(),
            release["prerelease"].as_bool(),
            release["published_at"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
        ) {
            return Err("expected a published stable Truth release".into());
        }
        let archive = format!("{tag}.tar.gz");
        let record = metadata(release, RECORD)?;
        let layer = metadata(release, &archive)?;
        fetch(io, tag, RECORD, dir, &record)?;
        let bytes = fs::read(dir.join(RECORD))?;
        let data = oci::document(&bytes)?;
        let p: Publication = serde_json::from_slice(&bytes)?;
        let source = p.source_commit;
        let producer = data["producer_commit"].as_str().ok_or("missing producer")?;
        let tree = data["source_tree"].as_str().ok_or("missing tree")?;
        if !coordinate(
            p.schema == "truth-release-publication.v1",
            p.release_digest == id,
            identifier(source.as_bytes(), 40),
        ) || !identifier(producer.as_bytes(), 40)
            || !identifier(tree.as_bytes(), 40)
        {
            return Err("invalid public Truth record".into());
        }
        if let Some(expected) = expected {
            let commit = get(io, &format!("git/commits/{source}"))?;
            if !pinned(
                source == expected,
                commit["sha"] == source,
                commit["tree"]["sha"] == tree,
            ) {
                return Err("mirror differs from the pinned source or tree".into());
            }
            fetch(io, tag, &archive, dir, &layer)?;
        }
        let key = reference(
            release["body"]
                .as_str()
                .ok_or("missing Truth release body")?,
        )?;
        let reference = format!("{REGISTRY}@{key}");
        let raw = io.read(
            "oras",
            &["manifest", "fetch", "--output", "-", &reference],
            READ,
        )?;
        if !oci::succeeded(raw.code) {
            return Err("cannot fetch public Truth manifest".into());
        }
        oci::check_manifest(
            &raw.stdout,
            key,
            None,
            &oci::Layer {
                source: &source,
                id: &id,
                name: &archive,
                size: layer.size,
                digest: layer.digest,
            },
        )?;
        signature(io, &reference, key, producer)?;
        Ok(Public {
            tag: tag.into(),
            source,
            producer: producer.into(),
            reference,
            record: bytes,
        })
    }

    // The current Latest needs its attested layer metadata and record for
    // ordering. Only the candidate goes through full download and admission.
    // verus-boundary 884b01e6a09203048a8775dc3634aacdc36132f4e70ed9b1ee10e284a3503e84 Create a private directory for the current Latest record and return the source from inspect.
    pub(crate) fn latest_source(io: &impl Transport, release: &Value, tag: &str) -> Result<String> {
        let temp = tempfile::tempdir()?;
        Ok(inspect(io, release, tag, temp.path(), None)?.source)
    }

    // verus-boundary 54755c23e105198384d33c469d190dec39bef253f8a1b9bd3d61d0c177a8b05c Stream gzip and tar framing, pass record type, size and bytes to member and same_bytes and check stream termination.
    fn record_digest(path: &Path, expected: &[u8]) -> Result<String> {
        let mut tar = tar::Archive::new(MultiGzDecoder::new(BufReader::new(fs::File::open(path)?)));
        let mut found = false;
        for item in tar.entries()? {
            let mut file = item?;
            let path = file.path_bytes();
            if path.strip_prefix(b"./").unwrap_or(&path) != RECORD.as_bytes() {
                continue;
            }
            if !member(
                found,
                file.header().entry_type().is_file(),
                file.size(),
                expected.len() as u64,
            ) {
                return Err("invalid publication record in Truth archive".into());
            }
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            if !oci::same_bytes(&bytes, expected) {
                return Err("publication record differs from attested archive".into());
            }
            found = true;
        }
        if !found {
            return Err("missing publication record in Truth archive".into());
        }
        let mut decoder = tar.into_inner();
        let mut buf = [0; 8192];
        loop {
            let n = decoder.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if buf[..n].iter().any(|&b| b != 0) {
                return Err("trailing Truth archive content".into());
            }
        }
        Ok(pins::hash(expected)[7..].to_owned())
    }

    // verus-boundary c7a2b254673290a069ccbc025a209ba820fd07ce3aa48631bc49cae1aa5114d8 Read the published pair and append the measured, attested coordinates to the workflow output.
    pub fn verify(
        io: &impl Transport,
        tag: &str,
        source: &str,
        dir: &Path,
        mut output: impl Write,
    ) -> Result<()> {
        release_id(tag)?;
        let release = get(io, &format!("releases/tags/{tag}"))?;
        let public = inspect(io, &release, tag, dir, Some(source))?;
        let hash = record_digest(&dir.join(format!("{tag}.tar.gz")), &public.record)?;
        writeln!(
            output,
            "tag={}\nsource={}\nproducer={}\nreference={}\nrecord_sha256={hash}",
            public.tag, public.source, public.producer, public.reference
        )?;
        Ok(output.flush()?)
    }

    // verus-boundary bedc9da3719ea72e824c200c026bb0d7ee1eda41b7b4516281d2eded96ea4aa3 Read the selected or freshly issued tag and create the private public asset directory and workflow output handle.
    pub fn run(directory: &str) -> Result<()> {
        let mut tag = env::var("MIRROR_TAG")?;
        if tag.is_empty() {
            let root = std::path::PathBuf::from(
                env::var_os("RUNNER_TEMP").ok_or("missing runner directory")?,
            );
            let bytes = fs::read(root.join("truth-assets").join(RECORD))?;
            let data = oci::document(&bytes)?;
            let id = data["release_digest"]
                .as_str()
                .filter(|s| pins::digest(s))
                .ok_or("missing issued digest")?;
            tag = format!("truth-release-{}", &id[7..]);
        }
        let dir = Path::new(directory);
        fs::create_dir(dir)?;
        let out = fs::OpenOptions::new()
            .append(true)
            .open(env::var("GITHUB_OUTPUT")?)?;
        verify(&System, &tag, &env::var("PINNED_SOURCE")?, dir, out)
    }
}
