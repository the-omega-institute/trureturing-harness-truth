#[cfg(not(verus_keep_ghost))]
pub(crate) use codec::*;

#[cfg(not(verus_keep_ghost))]
mod codec {
    use crate::*;
    use report::Report;
    use serde_json::value::RawValue;
    use source::Source;
    use std::collections::{BTreeMap, BTreeSet};

    #[derive(Deserialize)]
    struct Export<'a> {
        #[serde(borrow)]
        nodes: Vec<Node<'a>>,
        source_commit: String,
        source_tree: String,
        schema: String,
        schema_version: u32,
    }
    #[derive(Deserialize)]
    struct Node<'a> {
        repo_path: String,
        #[serde(borrow)]
        declarations: &'a RawValue,
    }

    // verus-boundary 4aa08869e41355286c391bd48fcbe1dd7b949b1f673918e658fbc4d1426964d3 Translate Git content observations to the pinned graph digest command.
    fn content(source: &Source, docs: &Value, writer: &Path) -> Result<String> {
        let mut generated = BTreeSet::from([
            "Generated/FILEMAP.md",
            "tools/Generated/scribe-emissions.v1.json",
        ]);
        for doc in array(&docs["document_nodes"])? {
            ensure(
                generated.insert(string(&doc["repo_path"])?),
                "duplicate generated document",
            )?;
        }
        let rows: Vec<_> = source
            .hashes
            .iter()
            .map(|(p, h)| (p, generated.contains(p.as_str()), h))
            .collect();
        let data = request(writer, "graph-digest", &serde_json::to_vec(&rows)?)?;
        let hash = String::from_utf8(data)?;
        ensure(
            hash.strip_prefix("sha256:")
                .is_some_and(|s| source::id(s, 64)),
            "invalid source digest",
        )?;
        Ok(hash)
    }

    // verus-boundary 972ac58c31d52735c5a5af8175e775719ded06e3e282961367bdf4cc9e4c1104 Stream the declaration export into the marker command and decode its response.
    fn graph(
        source: &Source,
        r: &Report,
        writer: &Path,
        raw: &[u8],
        value: &Value,
    ) -> Result<Vec<u8>> {
        let export: Export = serde_json::from_slice(raw)?;
        ensure(
            export.schema == "stratalint.truth-export"
                && export.schema_version == 2
                && policy::export(
                    export.source_commit == source.commit,
                    export.source_tree == source.tree,
                    export.nodes.len(),
                    r.states.values().filter(|&&x| x == 0).count(),
                    r.states.len(),
                ),
            "wrong export source",
        )?;
        let mut by_path = BTreeMap::new();
        for n in export.nodes {
            ensure(
                r.states.get(&n.repo_path) == Some(&0)
                    && by_path.insert(n.repo_path, n.declarations).is_none(),
                "unexpected or duplicate export node",
            )?;
        }
        ensure(
            by_path.len() == r.states.values().filter(|&&s| s == 0).count(),
            "incomplete export",
        )?;
        let graph = serde_json::to_vec(value)?;
        let bytes = pipe(Command::new(writer).arg("graph"), Stdio::piped(), |w| {
            let mut w = std::io::BufWriter::new(w);
            w.write_all(b"{\"graph\":")?;
            w.write_all(&graph)?;
            w.write_all(b",\"declarations\":")?;
            serde_json::to_writer(&mut w, &by_path)?;
            w.write_all(b",\"reused\":{}}")?;
            w.flush()?;
            Ok(())
        })?;
        let mut returned: Value = serde_json::from_slice(&bytes)?;
        for node in returned["truth"]["nodes"]
            .as_array_mut()
            .ok_or("no nodes")?
        {
            let obj = node.as_object_mut().ok_or("invalid graph node")?;
            obj.remove("omega_only_axiom_free_declarations");
            obj.remove("strict_omega_declarations");
        }
        ensure(&returned == value, "graph writer changed the projection")?;
        Ok(bytes)
    }

    // verus-boundary a44e5c133eb13c60ae065c482c946b259ada25bc155acce63c86d3ae0037145f Frame the five payload streams for the writer and read the publication record.
    fn issue(
        tmp: &Path,
        s: &Source,
        writer: &Path,
        producer: &str,
        payloads: [&[u8]; 4],
    ) -> Result<String> {
        let bundle = tmp.join("bundle");
        let mut report = File::open(tmp.join("raw-lean-report.json"))?;
        let mut lengths: Vec<_> = payloads.iter().map(|v| v.len() as u64).collect();
        lengths.push(report.metadata()?.len());
        let header = json!({"source_commit":s.commit,"source_tree":s.tree,"producer_commit":producer,
        "protected":true,"checks":[],"produced_at":s.time,"lengths":lengths});
        pipe(
            Command::new(writer).arg("bundle").arg(&bundle),
            Stdio::inherit(),
            |w| {
                serde_json::to_writer(&mut *w, &header)?;
                w.write_all(b"\n")?;
                for data in payloads {
                    w.write_all(data)?;
                }
                std::io::copy(&mut report, w)?;
                Ok(())
            },
        )?;
        let result: Value =
            serde_json::from_slice(&fs::read(bundle.join("truth-release-publication.v1.json"))?)?;
        let digest = digest(&fs::read(bundle.join("SHA256SUMS"))?);
        ensure(
            result["schema"] == "truth-release-publication.v1"
                && policy::publication(
                    result["source_commit"] == s.commit,
                    result["source_tree"] == s.tree,
                    result["producer_commit"] == producer,
                    result["release_digest"] == digest,
                    result["bundle_ref"] == digest,
                ),
            "publication record does not match inputs",
        )?;
        Ok(digest)
    }

    // verus-boundary a58f86bab956eb5118043e3bd7023e859f706eb9d340455c944c64b8fe495798 Run the selected subprocesses with private paths and bind their returned payloads.
    pub fn run(tmp: &Path, producer: &str, writer: &Path, reader: &Path) -> Result<()> {
        ensure(
            source::id(producer, 40) && writer.is_absolute() && reader.is_absolute(),
            "invalid producer or writer selection",
        )?;
        let source = Source::read(tmp)?;
        let r = report::read(&source, tmp, reader)?;
        let (truth, root) = topology::assemble(&source, &r, writer, tmp)?;
        let (docs, joins, missed) = documents::read(
            &source,
            &r,
            writer,
            Path::new("Generated/scribe-release/scribe-resources.zip"),
        )?;
        let content = content(&source, &docs, writer)?;
        let model = json!({"schema":"stratalint.truth-graph.v1","schema_version":1,"truth":truth,"documents":docs,"joins":joins,
        "deferred_layers":["digestion"],"provenance":{"dependency_granularity":"module-import","lean_report_digest":r.sha,
        "snapshot":{"content_digest":content,"materializer":"repository-snapshot-v1"},"truth_root_sha256":root}});
        let export = tmp.join("export.json");
        ensure(
            Command::new(writer)
                .arg(tmp.join("frozen"))
                .arg(tmp.join("frozen-imports.json"))
                .arg(tmp.join("raw-lean-report.json"))
                .arg(&source.commit)
                .arg(&source.tree)
                .arg(&export)
                .status()?
                .success(),
            "declaration export failed",
        )?;
        let data = fs::read(export)?;
        let marked = graph(&source, &r, writer, &data, &model)?;
        let index = index::build(&source, writer, producer)?;
        let inputs = json!({
        "source_repo":"the-omega-institute/trureturing","source_commit":source.commit,"source_tree":source.tree,
        "producer_package_commit":producer,"toolchain":source.get("lean-toolchain")?,"manifest":source.get("lake-manifest.json")?,
        "truth_graph_sha256":digest(&marked),"raw_lean_report_sha256":r.sha,
        "dag_md_sha256":digest(b""),"declarations_sha256":digest(&data)});
        let snapshot = request(writer, "snapshot", &serde_json::to_vec(&inputs)?)?;
        let observed: Value = serde_json::from_slice(&snapshot)?;
        ensure(
            policy::snapshot(
                observed["schema"] == "source-snapshot"
                    && ["source_repo", "source_commit", "source_tree"]
                        .iter()
                        .all(|&k| observed[k] == inputs[k]),
                observed["truth_graph_sha256"] == inputs["truth_graph_sha256"],
                observed["raw_lean_report_sha256"] == inputs["raw_lean_report_sha256"],
                observed["declarations_sha256"] == inputs["declarations_sha256"],
                observed["dag_md_sha256"] == inputs["dag_md_sha256"],
                observed["producer_package_commit"] == inputs["producer_package_commit"],
            ),
            "misdirected source snapshot",
        )?;
        let release = issue(
            tmp,
            &source,
            writer,
            producer,
            [&snapshot, &marked, &data, &index],
        )?;
        println!("TRUTH_RELEASE release_digest={release} source_commit={} unresolved_references={missed} out={}",source.commit,tmp.join("bundle").display());
        Ok(())
    }
}
