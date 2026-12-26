#[cfg(not(verus_keep_ghost))]
pub(crate) use codec::*;

#[cfg(not(verus_keep_ghost))]
mod codec {
    use crate::*;
    use source::Source;
    use std::collections::{BTreeMap, HashSet};

    #[derive(Deserialize)]
    struct Map {
        #[serde(default)]
        include: Vec<String>,
        files: Vec<Rule>,
    }
    #[derive(Deserialize, Serialize)]
    struct Rule {
        pattern: String,
        kind: String,
        produced_by: String,
        consumed_by: Vec<String>,
        verified_by: Vec<String>,
        artifact_id: String,
        runtime_disposition: String,
        #[serde(default, skip_serializing)]
        exclude: Vec<String>,
    }

    // verus-boundary c3438805da33832aee5ebeefde00a75781003f3ae8addc47d0238170bc8a5a89 Interpret FILEMAP path glob syntax on UTF-8 paths.
    pub(crate) fn matches(pattern: &str, path: &str) -> bool {
        let Some((prefix, rest)) = pattern.split_once('*') else {
            return pattern == path;
        };
        let Some(tail) = path.strip_prefix(prefix) else {
            return false;
        };
        if let Some(rest) = rest.strip_prefix("*/") {
            return matches(rest, tail)
                || tail
                    .match_indices('/')
                    .any(|(i, _)| matches(rest, &tail[i + 1..]));
        }
        let (cross, suffix) = rest.strip_prefix('*').map_or((false, rest), |s| (true, s));
        let end = if cross {
            tail.len()
        } else {
            tail.find('/').unwrap_or(tail.len())
        };
        if !suffix.contains('*') {
            return tail
                .strip_suffix(suffix)
                .is_some_and(|before| before.len() <= end);
        }
        (0..=end).any(|i| tail.is_char_boundary(i) && matches(suffix, &tail[i..]))
    }
    // verus-boundary 4a5d4c924403eb82246ef226867f11093b836eeea315454f810e401718b6fac8 Read the literal prefix of a FILEMAP pattern before decoding its wildcards.
    pub(crate) fn candidate(p: &str) -> bool {
        let prefix = p.split_once('*').map_or(p, |v| v.0);
        prefix.starts_with("Blueprint/") || "Blueprint/".starts_with(prefix)
    }
    // verus-boundary de96caf6147d173b546ad8d264aa07f9bb12d7fc56d929c37a8e8cae039acb48 Decode immutable FILEMAP TOML and declared metadata fragments.
    fn rules(s: &Source) -> Result<Vec<Rule>> {
        let mut map: Map = toml::from_str(s.get("Meta/FILEMAP.toml")?)?;
        for name in &map.include {
            ensure(
                !name.contains('/') && name.starts_with("FILEMAP.") && name.ends_with(".toml"),
                "unexpected FILEMAP include",
            )?;
            let part: Map = toml::from_str(s.get(&format!("Meta/{name}"))?)?;
            ensure(part.include.is_empty(), "nested FILEMAP")?;
            map.files.extend(part.files);
        }
        map.files.retain(|r| candidate(&r.pattern));
        Ok(map.files)
    }

    // verus-boundary 2f6bd35d0e84f818741d51d9358a1195dd5a01ecfa428c53ba99fe2a52b68f85 Collect matching TOML records for the production classification decision.
    fn classify<'a>(rules: &'a [Rule], path: &str) -> Result<&'a Rule> {
        let mut found = rules
            .iter()
            .filter(|r| matches(&r.pattern, path) && !r.exclude.iter().any(|x| matches(x, path)));
        let rule = found
            .next()
            .ok_or_else(|| format!("no FILEMAP metadata for {path}"))?;
        ensure(
            policy::classification(
                1 + usize::from(found.next().is_some()),
                rule.exclude.iter().any(|x| matches(x, path)),
            ),
            "ambiguous Blueprint metadata",
        )?;
        Ok(rule)
    }

    #[derive(Default)]
    struct Base {
        entries: BTreeMap<String, Value>,
        changed: HashSet<String>,
    }
    // verus-boundary 1ba03a8fba59989b3b9bd48cea7f217ec3c90699e4395fa0dc473a119d8a4efd Read a previous publication, Git diff and the native reuse plan.
    fn base(s: &Source, writer: &Path, producer: &str) -> Result<Base> {
        let Some(dir) = std::env::var_os("TRUTH_RELEASE_BASE")
            .map(PathBuf::from)
            .filter(|d| d.join("reuse.json").is_file())
        else {
            return Ok(Base::default());
        };
        let record: Value =
            serde_json::from_slice(&fs::read(dir.join("truth-release-publication.v1.json"))?)?;
        if record["producer_commit"] != producer {
            return Ok(Base::default());
        }
        let prior = string(&record["source_commit"])?;
        ensure(source::id(prior, 40), "bad prior source")?;
        let out = Command::new("git")
            .args([
                "diff",
                "--no-ext-diff",
                "--no-renames",
                "--name-only",
                "-z",
                prior,
                &s.commit,
                "--",
            ])
            .output()?;
        if !out.status.success() {
            return Ok(Base::default());
        }
        let names: Vec<_> = std::str::from_utf8(&out.stdout)?
            .split_terminator('\0')
            .collect();
        let plan: Value = serde_json::from_slice(&request(
            writer,
            "index-reuse",
            &serde_json::to_vec(&names)?,
        )?)?;
        if plan["mode"] == "rebuild" {
            return Ok(Base::default());
        }
        let changed: HashSet<String> = serde_json::from_value(plan["affected"].clone())?;
        ensure(
            plan["mode"]
                == if changed.is_empty() {
                    "reuse"
                } else {
                    "entries"
                },
            "inconsistent reuse plan",
        )?;
        let mut index: Value =
            serde_json::from_slice(&fs::read(dir.join("blueprint-index.v1.json"))?)?;
        ensure(
            index["schema"] == "blueprint-index.v1",
            "invalid prior index",
        )?;
        let mut entries = BTreeMap::new();
        for item in index["entries"]
            .as_array_mut()
            .ok_or("missing prior entries")?
        {
            let gid = string(&item["gid"])?.to_owned();
            ensure(
                entries.insert(gid, item.take()).is_none(),
                "duplicate prior entry",
            )?;
        }
        Ok(Base { entries, changed })
    }

    // verus-boundary ab0f43db6bf94cc89655a2fd52f41dd2f507e430c2231ce3e4b7f0568278974c Serialize the qualified Blueprint entries using measured Git hashes.
    pub fn build(s: &Source, writer: &Path, producer: &str) -> Result<Vec<u8>> {
        let mut prior = base(s, writer, producer)?;
        let mut entries = BTreeMap::new();
        let mut metadata = None;
        for (path, hash) in &s.hashes {
            let Some(gid) = path
                .strip_prefix("Blueprint/")
                .and_then(|p| p.strip_suffix(".scribe.cs"))
            else {
                continue;
            };
            let projection = format!("Blueprint/{gid}.md");
            let a = json!({"path":path,"sha256":format!("sha256:{hash}")});
            let b = json!({"path":projection,"sha256":format!("sha256:{}",s.hashes.get(&projection).ok_or("missing projection")?)});
            if let Some(entry) = prior.entries.remove(gid).filter(|e| {
                policy::reuse(
                    e["gid"] == gid,
                    prior.changed.contains(gid),
                    e["source"] == a,
                    e["projection"] == b,
                )
            }) {
                entries.insert(gid, entry);
                continue;
            }
            if metadata.is_none() {
                metadata = Some(rules(s)?);
            }
            let map = metadata.as_deref().ok_or("missing FILEMAP")?;
            entries.insert(
                gid,
                json!({"gid":gid,"source":a,"projection":b,
            "filemap":{"source":classify(map,path)?,"projection":classify(map,&projection)?}}),
            );
        }
        let body = json!({"schema":"blueprint-index.v1","entries":entries.into_values().collect::<Vec<_>>()});
        // Preserve the spacing used by the index reader and the previous incremental base.
        let mut fmt = IndexFormat;
        let mut bytes = Vec::new();
        body.serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes, &mut fmt,
        ))?;
        bytes.push(b'\n');
        Ok(bytes)
    }
    struct IndexFormat;
    impl serde_json::ser::Formatter for &mut IndexFormat {
        // verus-boundary 2e4220e5b87ff683b1bba3a2e9f9fa6329ef8e2b1bb22ab89f7b7d7fd2e4af96 Emit the JSON array separator used by the index reader.
        fn begin_array_value<W: Write + ?Sized>(
            &mut self,
            w: &mut W,
            first: bool,
        ) -> std::io::Result<()> {
            if first {
                Ok(())
            } else {
                w.write_all(b", ")
            }
        }
        // verus-boundary ba4e3bede0579f4e34d348261b0875d5a4b78cc9f99ad2304221ec38bd891f58 Emit the JSON property separator used by the index reader.
        fn begin_object_key<W: Write + ?Sized>(
            &mut self,
            w: &mut W,
            first: bool,
        ) -> std::io::Result<()> {
            if first {
                Ok(())
            } else {
                w.write_all(b", ")
            }
        }
        // verus-boundary 369da0a663fceb1e12886b92867505fc68de5d63c44d91d2d1a61a2b552dff99 Emit the JSON value separator used by the index reader.
        fn begin_object_value<W: Write + ?Sized>(&mut self, w: &mut W) -> std::io::Result<()> {
            w.write_all(b": ")
        }
    }
}
