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
    ok == (diagnostic.len() == expected.len() &&
        forall|j:int| 0 <= j < diagnostic.len() ==> diagnostic@[j] == expected@[j])
))]
pub fn missing_tag(diagnostic: &[u8], expected: &[u8]) -> bool {
    if diagnostic.len() != expected.len() {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= diagnostic.len(), diagnostic.len() == expected.len(),
            forall|j:int| 0 <= j < i ==> diagnostic@[j] == expected@[j],
        decreases diagnostic.len() - i,
    ))]
    while i < diagnostic.len() {
        if diagnostic[i] != expected[i] {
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
        report,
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

    // verus-boundary e3da82fe5fe06b731113692145ec40dcea40bc122657fcac4c5ab1538d89371b Decode a registry or record JSON object with duplicate field detection at all nesting levels.
    fn document(bytes: &[u8]) -> Result<Value> {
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

    // verus-boundary a92a384826eae377530dd12d340c3ce54a1396b41a8cbfed34ad26839c76bde2 Stream the archive hash, exchange ORAS commands and decode fields for admitted, lookup, measured, asset and subject before writing Actions output.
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
                missing_tag(diagnostic, missing.as_bytes()),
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
        let manifest = document(&raw.stdout)?;
        let layers = manifest["layers"].as_array().ok_or("missing layers")?;
        let layer = layers.first().ok_or("empty layer list")?;
        let annotations = &manifest["annotations"];
        let m = Manifest {
            kind: manifest["artifactType"] == MEDIA,
            revision: annotations[REV] == build.source,
            source: annotations[SOURCE] == source,
            release: annotations[RELEASE] == *id,
            media: layer["mediaType"] == layer_type,
            title: layer["annotations"][TITLE] == name,
        };
        if !subject(
            report::measured(
                raw.stdout.len() as u64,
                declared,
                pins::hash(&raw.stdout) == key,
            ),
            asset(
                layers.len(),
                size,
                layer["size"].as_u64().ok_or("missing layer size")?,
                layer["digest"] == format!("sha256:{digest}"),
            ),
            &m,
        ) {
            return Err("OCI manifest differs from the admitted Truth archive".into());
        }
        out.write_all(format!("digest={key}\nreference={reference}\n").as_bytes())?;
        Ok(out.flush()?)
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
