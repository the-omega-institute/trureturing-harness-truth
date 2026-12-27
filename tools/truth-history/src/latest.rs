//! Select the only permitted post-admission edit. Keep the proof and executable decisions together.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Order {
    Ahead,
    Equal,
    Behind,
    Invalid,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Order::Ahead) == ahead,
    (r == Order::Equal) == (!ahead && identical),
    (r == Order::Behind) == (!ahead && !identical && behind),
    (r == Order::Invalid) == (!ahead && !identical && !behind),
))]
pub fn order(ahead: bool, identical: bool, behind: bool) -> Order {
    if ahead {
        Order::Ahead
    } else if identical {
        Order::Equal
    } else if behind {
        Order::Behind
    } else {
        Order::Invalid
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (dev == Order::Ahead || dev == Order::Equal)
))]
pub fn on_dev(dev: Order) -> bool {
    matches!(dev, Order::Ahead | Order::Equal)
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (schema && tag && source && reference && record && archive)
))]
pub fn unchanged(
    schema: bool,
    tag: bool,
    source: bool,
    reference: bool,
    record: bool,
    archive: bool,
) -> bool {
    schema && tag && source && reference && record && archive
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Target {
    Same,
    Truth,
    Recover,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Target::Same) == (same_id && same_tag),
    (r == Target::Truth) == (!same_id && !same_tag && truth),
    (r == Target::Recover) == (!same_id && !same_tag && !truth && !reserved),
    (r == Target::Reject) == (same_id != same_tag || (!same_id && !same_tag && !truth && reserved)),
))]
pub fn target(same_id: bool, same_tag: bool, truth: bool, reserved: bool) -> Target {
    if same_id != same_tag {
        Target::Reject
    } else if same_id {
        Target::Same
    } else if truth {
        Target::Truth
    } else if reserved {
        Target::Reject
    } else {
        Target::Recover
    }
}

// Rows are verified and ordered newest first. The exact admitted pair must
// occur once and precede every other release of the same source.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Recovery {
    Missing,
    Found,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Recovery::Missing) == (prior == Recovery::Missing && !tag && !source && relation == Order::Ahead),
    (r == Recovery::Found) == ((prior == Recovery::Missing && tag && source)
        || (prior == Recovery::Found && !tag && (source || relation == Order::Ahead))),
    prior == Recovery::Reject ==> r == Recovery::Reject,
))]
pub fn advance(prior: Recovery, tag: bool, source: bool, relation: Order) -> Recovery {
    if tag {
        if source && matches!(prior, Recovery::Missing) {
            Recovery::Found
        } else {
            Recovery::Reject
        }
    } else if source {
        if matches!(prior, Recovery::Found) {
            Recovery::Found
        } else {
            Recovery::Reject
        }
    } else if matches!(relation, Order::Ahead) {
        prior
    } else {
        Recovery::Reject
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Order::Ahead) == (state == Recovery::Found),
    (r == Order::Invalid) == (state != Recovery::Found),
))]
pub fn recovered(state: Recovery) -> Order {
    if matches!(state, Recovery::Found) {
        Order::Ahead
    } else {
        Order::Invalid
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Edit {
    Promote,
    Keep,
    Clear,
    Skip,
    Reject,
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    (r == Edit::Promote) == (!same && relation == Order::Ahead),
    (r == Edit::Keep) == (!same && pending && (relation == Order::Equal || relation == Order::Behind)),
    (r == Edit::Clear) == (same && pending && relation == Order::Equal),
    (r == Edit::Skip) == (!pending && (relation == Order::Equal || (!same && relation == Order::Behind))),
    (r == Edit::Reject) == (relation == Order::Invalid || (same && relation != Order::Equal)),
))]
pub fn edit(relation: Order, same: bool, pending: bool) -> Edit {
    match relation {
        Order::Invalid => Edit::Reject,
        Order::Ahead if !same => Edit::Promote,
        Order::Equal if same && pending => Edit::Clear,
        Order::Equal if !same && pending => Edit::Keep,
        Order::Behind if !same && pending => Edit::Keep,
        Order::Equal => Edit::Skip,
        Order::Behind if !same => Edit::Skip,
        _ => Edit::Reject,
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == (candidate > 0 && candidate == id && tag && body)
))]
pub fn confirmed(candidate: u64, id: u64, tag: bool, body: bool) -> bool {
    candidate > 0 && candidate == id && tag && body
}

#[cfg(not(verus_keep_ghost))]
pub use delivery::*;

#[cfg(not(verus_keep_ghost))]
mod delivery {
    use super::*;
    use crate::{
        downloads, identifier,
        network::{Result, System, Transport},
        oci, pins, public,
        reader::{history, Publication, PENDING, RECORD, REPOSITORY},
        report,
    };
    use serde_json::Value;
    use std::{env, fs, path::Path, time::Duration};

    // verus-boundary 2197863da750b1a6444bedf77e147fba956203af7229dd5148a3214fdb0050fb Read the GitHub comparison status and pass its fields to order.
    fn compare(io: &impl Transport, base: &str, head: &str) -> Result<Order> {
        if base == head {
            return Ok(Order::Equal);
        }
        let data = public::get(io, &format!("compare/{base}...{head}?per_page=1"))?;
        let status = &data["status"];
        Ok(order(
            status == "ahead",
            status == "identical",
            status == "behind",
        ))
    }

    // verus-boundary 1d44a3ddb3ccdab59a8c16ec4260e2a3e643a100ab024cc68d7d7da6660dc908 Stream verified rows in publication order and obtain comparisons for advance.
    fn recover(io: &impl Transport, tag: &str, source: &str) -> Result<Order> {
        let mut state = Recovery::Missing;
        for row in history(io)? {
            let exact = row.tag == tag;
            let same = row.source_commit == source;
            let relation = if exact || same {
                Order::Equal
            } else {
                compare(io, &row.source_commit, source)?
            };
            state = advance(state, exact, same, relation);
            if state == Recovery::Reject {
                break;
            }
        }
        Ok(recovered(state))
    }

    // verus-boundary 2684edaab4aec81f164c74073da265d520ae4610c827ab0f388f159556cb195b Read the admitted files and public asset metadata and pass the measured facts to unchanged.
    fn check_pair(
        release: &Value,
        dir: &Path,
        tag: &str,
        source: &str,
        reference: &str,
    ) -> Result<()> {
        let id = public::release_id(tag)?;
        let bytes = fs::read(dir.join(RECORD))?;
        crate::canonical::checked_fields(&bytes)?;
        let record: Publication = serde_json::from_slice(&bytes)?;
        let name = format!("{tag}.tar.gz");
        let rec = public::metadata(release, RECORD)?;
        let layer = public::metadata(release, &name)?;
        let (len, hash) = downloads::measure(&dir.join(&name))?;
        let digest = public::reference(release["body"].as_str().ok_or("missing candidate body")?)?;
        if !unchanged(
            record.schema == "truth-release-publication.v1",
            record.release_digest == id,
            record.source_commit == source,
            reference == format!("{}@{digest}", public::REGISTRY),
            report::measured(
                bytes.len() as u64,
                rec.size,
                pins::hash(&bytes) == rec.digest,
            ),
            report::measured(len, layer.size, format!("sha256:{hash}") == layer.digest),
        ) {
            return Err("Truth assets or coordinates changed after admission".into());
        }
        Ok(())
    }

    // verus-boundary c224ae48d81d96d7174f8224755793f247263a749be0990c894d1f4df9f431e0 Read the release ID, tag and publication fields for stable_release.
    fn identity<'a>(release: &'a Value, expected: Option<&str>) -> Result<(u64, &'a str)> {
        let id = release["id"]
            .as_u64()
            .filter(|id| *id > 0)
            .ok_or("invalid release ID")?;
        let tag = release["tag_name"]
            .as_str()
            .filter(|t| !t.is_empty())
            .ok_or("missing release tag")?;
        if !public::stable_release(
            expected.is_none_or(|v| v == tag),
            release["draft"].as_bool(),
            release["prerelease"].as_bool(),
            release["published_at"]
                .as_str()
                .is_some_and(|v| !v.is_empty()),
        ) {
            return Err("expected a published stable release".into());
        }
        Ok((id, tag))
    }

    // Writes have no retry loop. Any subsequent invocation must read the release again.
    // verus-boundary 4a1a9cf4fee0fb169524781a6e4d4b344891e05e3972a35a090ffbcc3bc35b8f Read the observed releases, execute the edit chosen by the verified policy once and decode the readback.
    pub fn promote(
        io: &impl Transport,
        dir: &Path,
        tag: &str,
        source: &str,
        reference: &str,
    ) -> Result<()> {
        public::release_id(tag)?;
        if !identifier(source.as_bytes(), 40) {
            return Err("invalid admitted source".into());
        }
        let candidate = public::get(io, &format!("releases/tags/{tag}"))?;
        let (id, _) = identity(&candidate, Some(tag))?;
        check_pair(&candidate, dir, tag, source, reference)?;
        if !on_dev(compare(io, source, "dev")?) {
            return Err("candidate source outside dev".into());
        }
        let latest = public::get(io, "releases/latest")?;
        let (prior, other) = identity(&latest, None)?;
        let kind = target(
            id == prior,
            tag == other,
            public::release_id(other).is_ok(),
            other.starts_with("truth-release-"),
        );
        let relation = match kind {
            Target::Reject => return Err("inconsistent Latest release identity".into()),
            Target::Same => {
                // Avoid a second local archive read. Only the matched public
                // rows must be unchanged. Download counters can differ.
                for name in [RECORD, &format!("{tag}.tar.gz")] {
                    let before = public::metadata(&candidate, name)?;
                    let now = public::metadata(&latest, name)?;
                    if !report::measured(now.size, before.size, now.digest == before.digest) {
                        return Err("candidate asset changed during admission".into());
                    }
                }
                if candidate["body"] != latest["body"] {
                    return Err("candidate changed during admission".into());
                }
                Order::Equal
            }
            Target::Recover => recover(io, tag, source)?,
            Target::Truth => {
                let current = public::latest_source(io, &latest, other)?;
                compare(io, &current, source)?
            }
        };
        let pending = candidate["body"]
            .as_str()
            .is_some_and(|s| s.contains(PENDING));
        let action = edit(relation, kind == Target::Same, pending);
        let body = format!("OCI: {reference}");
        let field = format!("body={body}");
        let resource = format!("repos/{REPOSITORY}/releases/{id}");
        let mut args = vec![
            "api",
            &resource,
            "--method",
            "PATCH",
            "-f",
            "target_commitish=dev",
            "-f",
            &field,
        ];
        let expected = match action {
            Edit::Promote => {
                args.extend(["-f", "make_latest=true"]);
                (id, tag)
            }
            Edit::Keep => {
                args.extend(["-f", "make_latest=false"]);
                (prior, other)
            }
            Edit::Clear => (id, tag),
            Edit::Skip => return Ok(()),
            Edit::Reject => {
                return Err("cannot advance Latest from this publication history".into())
            }
        };
        let response = io.read("gh", &args, Duration::from_secs(180))?;
        if !oci::succeeded(response.code) {
            return Err("release edit failed".into());
        }
        let saved = oci::document(&response.stdout)?;
        let (saved_id, saved_tag) = identity(&saved, None)?;
        if !confirmed(id, saved_id, saved_tag == tag, saved["body"] == body) {
            return Err("release edit was not confirmed".into());
        }
        let readback = public::get(io, "releases/latest")?;
        let (latest_id, latest_tag) = identity(&readback, None)?;
        if !confirmed(
            expected.0,
            latest_id,
            latest_tag == expected.1,
            latest_id != id || readback["body"] == body,
        ) {
            return Err("Latest changed after the release edit".into());
        }
        Ok(())
    }

    // verus-boundary a9c25a510f60f86da02adcbef1df1faea6b49e388449dafb71ec87c18a50746c Read the admitted mirror coordinates and asset directory supplied by the two jobs.
    pub fn run(directory: &str) -> Result<()> {
        promote(
            &System,
            Path::new(directory),
            &env::var("MIRROR_TAG")?,
            &env::var("SOURCE")?,
            &env::var("REFERENCE")?,
        )
    }
}
