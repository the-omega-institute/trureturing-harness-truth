//! Bind the subject given to the host signer to the admitted local assets.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    Push,
    Inspect,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (actual.len() == expected.len() &&
        forall|j:int| 0 <= j < actual.len() ==> actual@[j] == expected@[j])
))]
pub fn same_bytes(actual: &[u8], expected: &[u8]) -> bool {
    if actual.len() != expected.len() {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= actual.len(), actual.len() == expected.len(),
            forall|j:int| 0 <= j < i ==> actual@[j] == expected@[j],
        decreases actual.len() - i,
    ))]
    while i < actual.len() {
        if actual[i] != expected[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == if status == 0 { Lookup::Inspect }
         else if status == 1 && empty && absent && !pushed { Lookup::Push }
         else { Lookup::Reject },
    r == Lookup::Push ==> !pushed && status == 1 && empty && absent,
))]
pub fn lookup(status: i32, empty: bool, absent: bool, pushed: bool) -> Lookup {
    match status {
        0 => Lookup::Inspect,
        1 if empty && absent && !pushed => Lookup::Push,
        _ => Lookup::Reject,
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (digest && size > 0)
))]
pub fn descriptor_valid(digest: bool, size: u64) -> bool {
    digest && size > 0
}

// A public mirror carries the immutable digest. A tag lookup also supplies the descriptor size.
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (digest && (declared == None || declared == Some(size)))
))]
pub fn manifest_identity(digest: bool, size: u64, declared: Option<u64>) -> bool {
    digest && (declared.is_none() || declared == Some(size))
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (status == Some(0i32))
))]
pub fn succeeded(status: Option<i32>) -> bool {
    matches!(status, Some(0))
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (record && commit && producer && reference && size > 0)
))]
pub fn admitted(record: bool, commit: bool, producer: bool, reference: bool, size: u64) -> bool {
    record && commit && producer && reference && size > 0
}

pub struct Manifest {
    pub kind: bool,
    pub revision: bool,
    pub source: bool,
    pub release: bool,
    pub media: bool,
    pub title: bool,
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (identity && layer && m.kind && m.revision && m.source && m.release && m.media && m.title)
))]
pub fn subject(identity: bool, layer: bool, m: &Manifest) -> bool {
    identity && layer && m.kind && m.revision && m.source && m.release && m.media && m.title
}

#[cfg(not(verus_keep_ghost))]
pub use registry::*;

#[cfg(not(verus_keep_ghost))]
mod registry {
    use super::*;
    use crate::{
        asset, canonical, coordinate, downloads, identifier,
        network::{execute, Reply, Result},
        pins,
        reader::{Publication, RECORD, REPOSITORY},
    };
    use serde_json::Value;
    use std::{env, fs, io::Write, path::Path, process::Command, time::Duration};

    const MEDIA: &str = "application/vnd.theomega.truth-release.bundle.v1";
    const READ: Duration = Duration::from_secs(180);
    const UPLOAD: Duration = Duration::from_secs(3600);
    const REV: &str = "org.opencontainers.image.revision";
    const SOURCE: &str = "org.opencontainers.image.source";
    const RELEASE: &str = "org.theomega.truth-release.release-digest";
    const TITLE: &str = "org.opencontainers.image.title";

    pub struct Build<'a> {
        pub source: &'a str,
        pub producer: &'a str,
        pub record: &'a str,
    }

    // verus-boundary fad9c6b573e6a4db5700b39399fc6d0e79e4a1117176d5e57871aed7f6820366 Decode a registry or record JSON object with duplicate field detection at all nesting levels.
    pub fn document(bytes: &[u8]) -> Result<Value> {
        canonical::checked_fields(bytes)?;
        Ok(serde_json::from_slice(bytes)?)
    }

    pub struct Issued {
        pub id: String,
        pub size: u64,
        pub digest: String,
        pub record_size: u64,
    }

    // verus-boundary d23302cb4d4b8dbbe42bf7ff7defc457b55a7cd89b42283c3c4806d103c74307 Read the publication record and stream the archive digest for coordinate and admitted.
    pub fn issued(dir: &Path, build: &Build<'_>) -> Result<Issued> {
        let bytes = fs::read(dir.join(RECORD))?;
        let data = document(&bytes)?;
        let publication: Publication = serde_json::from_slice(&bytes)?;
        let id = &publication.release_digest;
        if !coordinate(
            publication.schema == "truth-release-publication.v1",
            pins::digest(id),
            identifier(publication.source_commit.as_bytes(), 40),
        ) {
            return Err("invalid issued release coordinates".into());
        }
        let hash = &id[7..];
        let name = format!("truth-release-{hash}.tar.gz");
        let (size, digest) = downloads::measure(&dir.join(&name))?;
        if !admitted(
            pins::hash(&bytes) == format!("sha256:{}", build.record),
            publication.source_commit == build.source,
            identifier(build.producer.as_bytes(), 40) && data["producer_commit"] == build.producer,
            data["bundle_ref"] == *id,
            size,
        ) {
            return Err("assets disagree with the admitted build".into());
        }
        Ok(Issued {
            id: publication.release_digest,
            size,
            digest,
            record_size: bytes.len() as u64,
        })
    }

    // verus-boundary 879c431848028618d4aaa8d1ec8357f3b3ea20b0511a971a54012a7832f81865 Stream the archive hash, exchange ORAS commands and decode fields for admitted, lookup, measured, asset and subject before writing Actions output.
    pub fn publish(
        dir: &Path,
        build: Build<'_>,
        mut invoke: impl FnMut(&mut Command, Duration) -> Result<Reply>,
        mut out: impl Write,
    ) -> Result<()> {
        let issued = issued(dir, &build)?;
        let id = &issued.id;
        let hash = &id[7..];
        let name = format!("truth-release-{hash}.tar.gz");
        let size = issued.size;
        let digest = issued.digest;
        let registry = format!("ghcr.io/{REPOSITORY}/truth-release");
        let tag = format!("{registry}:release-{hash}");
        // ORAS 1.3.0 wraps the registry's 404 with both the raw and resolved reference.
        let missing =
            format!("Error response from registry: failed to find \"{tag}\": {tag}: not found");
        let source = format!("https://github.com/{REPOSITORY}/commit/{}", build.source);
        let layer_type = format!("{MEDIA}+tar+gzip");
        let mut call = |args: &[&str], timeout| {
            invoke(Command::new("oras").current_dir(dir).args(args), timeout)
        };
        let mut pushed = false;
        let descriptor = loop {
            let reply = call(&["manifest", "fetch", "--descriptor", &tag], READ)?;
            let diagnostic = reply.stderr.strip_suffix(b"\n").unwrap_or(&reply.stderr);
            match lookup(
                reply.code.unwrap_or(-1),
                reply.stdout.is_empty(),
                same_bytes(diagnostic, missing.as_bytes()),
                pushed,
            ) {
                Lookup::Inspect => break document(&reply.stdout)?,
                Lookup::Reject => return Err("cannot resolve the Truth release manifest".into()),
                Lookup::Push => {
                    let push = call(
                        &[
                            "push",
                            &tag,
                            "--artifact-type",
                            MEDIA,
                            "--annotation",
                            &format!("{SOURCE}={source}"),
                            "--annotation",
                            &format!("{REV}={}", build.source),
                            "--annotation",
                            &format!("{RELEASE}={id}"),
                            &format!("{name}:{layer_type}"),
                        ],
                        UPLOAD,
                    )?;
                    if !succeeded(push.code) {
                        return Err("Truth archive upload failed".into());
                    }
                    pushed = true;
                }
            }
        };
        let key = descriptor["digest"].as_str().ok_or("missing OCI digest")?;
        let declared = descriptor["size"]
            .as_u64()
            .ok_or("missing OCI descriptor size")?;
        if !descriptor_valid(pins::digest(key), declared) {
            return Err("invalid OCI descriptor".into());
        }
        let reference = format!("{registry}@{key}");
        let raw = call(&["manifest", "fetch", "--output", "-", &reference], READ)?;
        if !succeeded(raw.code) {
            return Err("cannot read the immutable Truth manifest".into());
        }
        check_manifest(
            &raw.stdout,
            key,
            Some(declared),
            &Layer {
                source: build.source,
                id,
                name: &name,
                size,
                digest: &format!("sha256:{digest}"),
            },
        )?;
        out.write_all(format!("digest={key}\nreference={reference}\n").as_bytes())?;
        Ok(out.flush()?)
    }

    pub struct Layer<'a> {
        pub source: &'a str,
        pub id: &'a str,
        pub name: &'a str,
        pub size: u64,
        pub digest: &'a str,
    }

    // verus-boundary 3b95897f7e41ce477219b421cd5f3237fcc3e3468898d535f4ad96192d45d5d9 Extract OCI layer metadata, release annotations and measured digest for subject, manifest_identity and asset.
    pub fn check_manifest(
        bytes: &[u8],
        key: &str,
        declared: Option<u64>,
        expected: &Layer<'_>,
    ) -> Result<()> {
        let manifest = document(bytes)?;
        let layers = manifest["layers"].as_array().ok_or("missing layers")?;
        let layer = layers.first().ok_or("empty layer list")?;
        let annotations = &manifest["annotations"];
        let m = Manifest {
            kind: manifest["artifactType"] == MEDIA,
            revision: annotations[REV] == expected.source,
            source: annotations[SOURCE]
                == format!("https://github.com/{REPOSITORY}/commit/{}", expected.source),
            release: annotations[RELEASE] == expected.id,
            media: layer["mediaType"] == format!("{MEDIA}+tar+gzip"),
            title: layer["annotations"][TITLE] == expected.name,
        };
        if !subject(
            manifest_identity(pins::hash(bytes) == key, bytes.len() as u64, declared),
            asset(
                layers.len(),
                expected.size,
                layer["size"].as_u64().ok_or("missing layer size")?,
                layer["digest"] == expected.digest,
            ),
            &m,
        ) {
            return Err("OCI manifest differs from the admitted Truth archive".into());
        }
        Ok(())
    }

    // verus-boundary 76d62d94224a942d3a3977d3c0fe5ee9ceadb111cbafc97b77fc2992ff3b3665 Read the workflow environment and open the Actions output file for appending.
    pub fn run(assets: &str) -> Result<()> {
        let build = Build {
            source: &env::var("GENERATION")?,
            producer: &env::var("TRUTH_TOOLS_COMMIT")?,
            record: &env::var("RECORD_SHA")?,
        };
        let out = fs::OpenOptions::new()
            .append(true)
            .open(env::var("GITHUB_OUTPUT")?)?;
        publish(Path::new(assets), build, execute, out)
    }
}
