#[cfg(not(verus_keep_ghost))]
pub(crate) use codec::*;

#[cfg(not(verus_keep_ghost))]
mod codec {
    use crate::*;
    use policy::Stage;
    use report::Report;
    use std::io::Seek;
    pub(crate) struct Sequence(pub Stage);
    impl Sequence {
        // verus-boundary c8e754f090af51a6e762ac0198069269f72ddb4cdc6362df7a0a06ccb66671ee Execute the selected I/O operation and supply its Result to the verified transition.
        pub(crate) fn perform<T>(
            &mut self,
            step: Stage,
            f: impl FnOnce() -> Result<T>,
        ) -> Result<T> {
            ensure(policy::ready(self.0, step), "unexpected issuance step")?;
            let observed = f();
            self.0 = policy::after(step, observed.is_ok());
            observed
        }
    }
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

    // verus-boundary 38b9a3e78f7fe573373dfeebea782ca6fd28fdcedd339003bb37cad34448ebf4 Frame the five payload streams for the writer and read the publication record.
    fn issue(
        tmp: &Path,
        s: &Source,
        writer: &Path,
        producer: &str,
        payloads: [&[u8]; 4],
        report: &mut File,
    ) -> Result<(String, Vec<u8>)> {
        let bundle = tmp.join("bundle");
        report.rewind()?;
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
                std::io::copy(report, w)?;
                Ok(())
            },
        )?;
        let record = fs::read(bundle.join(package::RECORD))?;
        let result: Value = serde_json::from_slice(&record)?;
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
        Ok((digest, record))
    }

    // verus-boundary 1b57370d0d6d526cfeca103ca304758da937991bf5e15f1e6ee34cb24db2bbac Append the SHA-256 of the packaged publication record to the selected output after may_emit.
    pub(crate) fn receipt(stage: Stage, record: &[u8], output: Option<&Path>) -> Result<()> {
        ensure(
            policy::may_emit(stage, record.len()),
            "incomplete publication",
        )?;
        if let Some(path) = output {
            let mut file = fs::OpenOptions::new().append(true).open(path)?;
            file.write_all(format!("record_sha256={}\n", hex(record)).as_bytes())?;
            file.flush()?;
        }
        Ok(())
    }

    // verus-boundary aa8da288fc9cd946c817eeb92c5225809e222c59ce7af59948fa71857b7dd147 Run selected subprocesses without the output binding and pass observed package completion to receipt.
    pub fn run(
        tmp: &Path,
        producer: &str,
        writer: &Path,
        reader: &Path,
        assets: &Path,
    ) -> Result<()> {
        // Keep the output path away from Git, the Lean reader and the exporter.
        let output = std::env::var_os("GITHUB_OUTPUT").map(PathBuf::from);
        std::env::remove_var("GITHUB_OUTPUT");
        ensure(
            source::id(producer, 40) && writer.is_absolute() && reader.is_absolute(),
            "invalid producer or writer selection",
        )?;
        let mut seq = Sequence(Stage::Source);
        let mut raw = File::open(tmp.join("raw-lean-report.json"))?;
        let source = seq.perform(Stage::Source, || Source::read(tmp))?;
        let r = seq.perform(Stage::Report, || report::read(&source, tmp, reader, &raw))?;
        let (truth, root) = seq.perform(Stage::Topology, || {
            topology::assemble(&source, &r, writer, tmp)
        })?;
        let (docs, joins, missed) = seq.perform(Stage::Documents, || {
            documents::read(
                &source,
                &r,
                writer,
                Path::new("Generated/scribe-release/scribe-resources.zip"),
            )
        })?;
        let content = content(&source, &docs, writer)?;
        let model = json!({"schema":"stratalint.truth-graph.v1","schema_version":1,"truth":truth,"documents":docs,"joins":joins,
        "deferred_layers":["digestion"],"provenance":{"dependency_granularity":"module-import","lean_report_digest":r.sha,
        "snapshot":{"content_digest":content,"materializer":"repository-snapshot-v1"},"truth_root_sha256":root}});
        let export = tmp.join("export.json");
        raw.rewind()?;
        seq.perform(Stage::Export, || {
            ensure(
                Command::new(writer)
                    .arg(tmp.join("frozen"))
                    .arg(tmp.join("frozen-imports.json"))
                    .arg("-")
                    .stdin(raw.try_clone()?)
                    .arg(&source.commit)
                    .arg(&source.tree)
                    .arg(&export)
                    .status()?
                    .success(),
                "declaration export failed",
            )
        })?;
        let data = fs::read(export)?;
        let marked = seq.perform(Stage::Graph, || graph(&source, &r, writer, &data, &model))?;
        let index = seq.perform(Stage::Index, || index::build(&source, writer, producer))?;
        let inputs = json!({
        "source_repo":"the-omega-institute/trureturing","source_commit":source.commit,"source_tree":source.tree,
        "producer_package_commit":producer,"toolchain":source.get("lean-toolchain")?,"manifest":source.get("lake-manifest.json")?,
        "truth_graph_sha256":digest(&marked),"raw_lean_report_sha256":r.sha,
        "dag_md_sha256":digest(b""),"declarations_sha256":digest(&data)});
        let snapshot = seq.perform(Stage::Snapshot, || {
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
            Ok(snapshot)
        })?;
        let (release, record) = seq.perform(Stage::Bundle, || {
            issue(
                tmp,
                &source,
                writer,
                producer,
                [&snapshot, &marked, &data, &index],
                &mut raw,
            )
        })?;
        seq.perform(Stage::Package, || {
            package::publish(&tmp.join("bundle"), assets, &release, &record)
        })?;
        receipt(seq.0, &record, output.as_deref())?;
        println!("TRUTH_RELEASE release_digest={release} source_commit={} unresolved_references={missed} out={}",source.commit,assets.display());
        Ok(())
    }
}
