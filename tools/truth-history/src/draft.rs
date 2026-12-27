//! The protected host signs first. Read the entire draft before changing it.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    Create,
    Inspect,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == if !repository || !clean { Lookup::Reject }
        else if absent { Lookup::Create }
        else if id > 0 { Lookup::Inspect } else { Lookup::Reject },
    r == Lookup::Create ==> repository && clean && absent,
))]
pub fn lookup(repository: bool, clean: bool, absent: bool, id: u64) -> Lookup {
    if !repository || !clean {
        Lookup::Reject
    } else if absent {
        Lookup::Create
    } else if id > 0 {
        Lookup::Inspect
    } else {
        Lookup::Reject
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    Resume,
    Public,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == if expected == 0 || id != expected || !tag { Release::Reject }
        else if draft == Some(true) { Release::Resume }
        else if draft == Some(false) { Release::Public }
        else { Release::Reject }
))]
pub fn release(expected: u64, id: u64, tag: bool, draft: Option<bool>) -> Release {
    if expected == 0 || id != expected || !tag {
        return Release::Reject;
    }
    match draft {
        Some(true) => Release::Resume,
        Some(false) => Release::Public,
        None => Release::Reject,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Keep,
    Upload,
    ReplaceStarter,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == if count == 0 {Slot::Upload}
        else if count != 1 {Slot::Reject}
        else if starter {Slot::ReplaceStarter}
        else if uploaded && exact {Slot::Keep}
        else {Slot::Reject},
))]
pub fn slot(count: usize, starter: bool, uploaded: bool, exact: bool) -> Slot {
    match count {
        0 => Slot::Upload,
        1 if starter => Slot::ReplaceStarter,
        1 if uploaded && exact => Slot::Keep,
        _ => Slot::Reject,
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (unique && archive != Slot::Reject && record != Slot::Reject)
))]
pub fn ready(unique: bool, archive: Slot, record: Slot) -> bool {
    unique && !matches!(archive, Slot::Reject) && !matches!(record, Slot::Reject)
}

#[cfg_attr(verus_keep_ghost, verus_spec(needed => ensures
    needed == (archive != Slot::Reject && record != Slot::Reject &&
        (archive != Slot::Keep || record != Slot::Keep))
))]
pub fn needs_upload(archive: Slot, record: Slot) -> bool {
    ready(true, archive, record) && !matches!((archive, record), (Slot::Keep, Slot::Keep))
}

#[cfg(not(verus_keep_ghost))]
pub use mirror::*;

#[cfg(not(verus_keep_ghost))]
mod mirror {
    use super::*;
    use crate::{
        network::{execute, github_object, Reply, Result, System, Transport},
        oci::{self, Build},
        pins,
        reader::{PENDING, RECORD, REPOSITORY},
        report,
    };
    use serde_json::Value;
    use std::{collections::HashSet, env, path::Path, process::Command, time::Duration};

    const QUERY:&str="query=query($owner:String!,$name:String!,$tag:String!){repository(owner:$owner,name:$name){nameWithOwner release(tagName:$tag){databaseId}}}";
    const WRITE: Duration = Duration::from_secs(180);
    const UPLOAD: Duration = Duration::from_secs(3600);

    enum Remote {
        Absent,
        Published,
        Draft(Vec<Value>),
    }

    // verus-boundary a5b9fe5ee19395137e25fdab165bea4590fa54a3d5a90232d0def21bbaa2ce14 Read the GraphQL repository and REST release, decoding explicit null, ID and draft fields for lookup and release.
    fn resolve(io: &impl Transport, tag: &str) -> Result<Remote> {
        let (owner, name) = REPOSITORY.split_once('/').unwrap();
        let data = github_object(
            io,
            &[
                "api",
                "graphql",
                "--include",
                "-f",
                QUERY,
                "-f",
                &format!("owner={owner}"),
                "-f",
                &format!("name={name}"),
                "-f",
                &format!("tag={tag}"),
            ],
        )?;
        let repo = &data["data"]["repository"];
        let clean = data
            .get("errors")
            .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty));
        let row = repo.get("release").ok_or("unknown draft visibility")?;
        let id = row["databaseId"].as_u64().unwrap_or_default();
        match lookup(
            repo["nameWithOwner"] == REPOSITORY,
            clean,
            row.is_null(),
            id,
        ) {
            Lookup::Reject => Err("cannot confirm the Truth release repository and id".into()),
            Lookup::Create => Ok(Remote::Absent),
            Lookup::Inspect => {
                let mut metadata = github_object(
                    io,
                    &[
                        "api",
                        "--include",
                        &format!("repos/{REPOSITORY}/releases/{id}"),
                    ],
                )?;
                match release(
                    id,
                    metadata["id"].as_u64().unwrap_or_default(),
                    metadata["tag_name"] == tag,
                    metadata["draft"].as_bool(),
                ) {
                    Release::Reject => Err("unexpected Truth release metadata".into()),
                    Release::Public => Ok(Remote::Published),
                    Release::Resume => Ok(Remote::Draft(serde_json::from_value(
                        metadata["assets"].take(),
                    )?)),
                }
            }
        }
    }

    // verus-boundary 2d5d29ad31c39c9d37697793b4b848c952690f3855a65410ceb3ae1d2cd29756 Extract asset state, name count and published measurements for slot.
    fn classify(rows: &[Value], name: &str, size: u64, digest: &str) -> Slot {
        let mut matching = rows.iter().filter(|a| a["name"] == name);
        let first = matching.next();
        let row = first.unwrap_or(&Value::Null);
        slot(
            usize::from(first.is_some()) + matching.count(),
            row["state"] == "starter",
            row["state"] == "uploaded",
            report::measured(
                size,
                row["size"].as_u64().unwrap_or_default(),
                row["digest"] == digest,
            ),
        )
    }

    // verus-boundary e26bb31a9ede30d327373816e71acd33d52fcb7151b2f6525d8a61a3259140c0 Read the local pair, decode draft metadata and issue the writes selected by ready, slot and needs_upload.
    pub fn publish(
        io: &impl Transport,
        dir: &Path,
        build: Build<'_>,
        reference: &str,
        mut invoke: impl FnMut(&mut Command, Duration) -> Result<Reply>,
    ) -> Result<()> {
        reference
            .strip_prefix(&format!("ghcr.io/{REPOSITORY}/truth-release@"))
            .filter(|digest| pins::digest(digest))
            .ok_or("invalid Truth OCI reference")?;
        let issued = oci::issued(dir, &build)?;
        let tag = format!("truth-release-{}", &issued.id[7..]);
        let draft = resolve(io, &tag)?;
        let rows = match &draft {
            Remote::Published => return Ok(()),
            Remote::Draft(assets) => assets.as_slice(),
            Remote::Absent => &[],
        };
        let mut names = HashSet::new();
        let unique = rows
            .iter()
            .all(|r| r["name"].as_str().is_some_and(|n| names.insert(n)));
        let archive = format!("{tag}.tar.gz");
        let tar = classify(
            rows,
            &archive,
            issued.size,
            &format!("sha256:{}", issued.digest),
        );
        let json = classify(
            rows,
            RECORD,
            issued.record_size,
            &format!("sha256:{}", build.record),
        );
        if !ready(unique, tar, json) {
            return Err("conflicting Truth draft assets".into());
        }
        let notes = format!(
            "Truth bundle for {}. OCI: {reference}.\n\n{PENDING}",
            build.source
        );
        let mut write = |args: &[&str], timeout| -> Result<()> {
            let reply = invoke(
                Command::new("gh")
                    .arg("release")
                    .args(args)
                    .args(["--repo", REPOSITORY]),
                timeout,
            )?;
            if !oci::succeeded(reply.code) {
                return Err(format!("Truth draft {} failed", args[0]).into());
            }
            Ok(())
        };
        if matches!(draft, Remote::Absent) {
            write(
                &[
                    "create",
                    &tag,
                    "--draft",
                    "--title",
                    &format!("Truth release {}", &issued.id[7..]),
                    "--notes",
                    &notes,
                ],
                WRITE,
            )?;
        }
        let mut upload = vec!["upload", tag.as_str()];
        let paths = [dir.join(&archive), dir.join(RECORD)];
        for ((name, action), path) in [(archive.as_str(), tar), (RECORD, json)]
            .into_iter()
            .zip(&paths)
        {
            match action {
                Slot::Keep => continue,
                Slot::ReplaceStarter => write(&["delete-asset", &tag, name, "--yes"], WRITE)?,
                Slot::Upload => {}
                Slot::Reject => return Err("rejected draft asset".into()),
            }
            upload.push(path.to_str().ok_or("non-UTF8 Truth asset path")?);
        }
        if needs_upload(tar, json) {
            write(&upload, UPLOAD)?;
        }
        write(
            &[
                "edit",
                &tag,
                "--target",
                "dev",
                "--notes",
                &notes,
                "--draft=false",
                "--latest=false",
            ],
            WRITE,
        )
    }

    // verus-boundary 552e6b552a2241c7c179b46827883b070995fc6ebb71aba0294c66ec28506f4f Read the signing job environment and local asset directory.
    pub fn run(dir: &str) -> Result<()> {
        let build = Build {
            source: &env::var("GENERATION")?,
            producer: &env::var("TRUTH_TOOLS_COMMIT")?,
            record: &env::var("RECORD_SHA")?,
        };
        publish(
            &System,
            Path::new(dir),
            build,
            &env::var("REFERENCE")?,
            execute,
        )
    }
}
