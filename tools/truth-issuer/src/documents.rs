#[cfg(not(verus_keep_ghost))]
pub(crate) use codec::*;

#[cfg(not(verus_keep_ghost))]
mod codec {
    use crate::*;
    use report::Report;
    use source::Source;
    use std::collections::{BTreeMap, BTreeSet};

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct Manifest {
        schema: String,
        version: u32,
        entry_count: usize,
        entries: Vec<Entry>,
        total_sha256: String,
    }
    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Entry {
        path: String,
        gid: String,
        sha256: String,
    }

    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Edge {
        Dependency(String),
        Narrative(String, Option<String>),
        Anchor(String, Option<String>),
    }
    impl Edge {
        // verus-boundary 6225fcc5dcec94bcab048353ba5f46e8817964f08d1ba0d62f29ba29ba959ded Decode typed relation objects from Scribe JSON.
        fn parse(value: &Value) -> Result<Self> {
            let to = &value["target"];
            match string(&value["type"])? {
                "Dependency" => Ok(Self::Dependency(string(to)?.into())),
                "NarrativeReference" => Ok(Self::Narrative(
                    string(&to["documentGid"])?.into(),
                    match string(&to["type"])? {
                        "Document" => None,
                        "Describe" => Some(string(&to["describeId"])?.into()),
                        _ => return Err("invalid narrative target".into()),
                    },
                )),
                "TruthAnchor" => Ok(Self::Anchor(
                    string(to)?.into(),
                    serde_json::from_value(value["describeId"].clone())?,
                )),
                _ => Err("unknown document edge".into()),
            }
        }
        // verus-boundary 83ef02cc27d7f77ffaa41cf3d504bef67c246ff516138382cd80195f8eb0f02f Translate document relations into the selected writer wire format.
        fn fact(self, source: &str, r: &Report) -> Result<Value> {
            Ok(match self {
                Self::Dependency(target) => {
                    json!({"kind":"dependency","source":source,"target":target})
                }
                Self::Narrative(target, id) => {
                    json!({"kind":"narrative","source":source,"target":target,"describe":id})
                }
                Self::Anchor(target, id) => {
                    let (module, _) = target.rsplit_once('.').ok_or("invalid anchor target")?;
                    json!({"kind":"anchor","source":source,"target":target,"describe":id,
                    "formal":format!("{module}.lean"),"resolved":r.resolve(&target).is_some()})
                }
            })
        }
    }

    // Decode only relation-bearing fields. Opaque formula ASTs can be much
    // deeper than a consumer's JSON recursion budget.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Definition {
        schema: String,
        version: u32,
        source_path: String,
        document: Document,
    }
    #[derive(Deserialize)]
    struct Document {
        #[serde(rename = "type")]
        tag: String,
        header: Header,
        content: Vec<Block>,
        edges: Vec<Value>,
    }
    #[derive(Deserialize)]
    struct Header {
        gid: String,
    }
    #[derive(Deserialize)]
    struct Block {
        #[serde(rename = "type")]
        tag: String,
        id: Option<String>,
        construction: Option<Construction>,
        #[serde(default)]
        content: Option<Box<serde_json::value::RawValue>>,
    }
    #[derive(Deserialize)]
    struct Inline {
        #[serde(rename = "type")]
        tag: String,
        value: Option<Box<serde_json::value::RawValue>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Construction {
        #[serde(rename = "type")]
        tag: String,
        kind: Option<String>,
        role: Option<String>,
        handle: Option<String>,
        statement_source: Option<Statement>,
    }
    #[derive(Deserialize, Serialize)]
    struct Statement {
        #[serde(rename = "type")]
        tag: String,
    }
    #[derive(Default)]
    struct Facts {
        documents: BTreeMap<String, String>,
        nodes: Vec<Value>,
        describes: Vec<Value>,
        edges: Vec<Value>,
    }
    // verus-boundary 22022a061c85893a17106a4d8ccfaaa909f1390c3d98cde7b5d7fc605ddc423c Read nested Scribe block variants while skipping opaque formula bodies.
    fn collect(
        blocks: &[Block],
        gid: &str,
        r: &Report,
        edges: &mut BTreeSet<Edge>,
        describes: &mut Vec<Value>,
    ) -> Result<()> {
        for block in blocks {
            let raw = block
                .content
                .as_deref()
                .map(serde_json::value::RawValue::get)
                .unwrap_or("[]");
            match block.tag.as_str() {
                "Paragraph" => {
                    for inline in serde_json::from_str::<Vec<Inline>>(raw)? {
                        if inline.tag == "GidReference" {
                            let dest: String =
                                serde_json::from_str(inline.value.ok_or("missing GID")?.get())?;
                            if ["D5/B/", "D5/E/", "D5/C/", "D5/L/", "D5/P/"]
                                .iter()
                                .any(|p| dest.starts_with(p))
                            {
                                continue;
                            }
                            if dest
                                .rsplit('/')
                                .next()
                                .is_some_and(|name| name.contains('.'))
                            {
                                edges.insert(Edge::Anchor(dest, None));
                            } else {
                                edges.insert(Edge::Narrative(dest, None));
                            }
                        }
                    }
                }
                "Section" => collect(
                    &serde_json::from_str::<Vec<Block>>(raw)?,
                    gid,
                    r,
                    edges,
                    describes,
                )?,
                "Describe" => {
                    let id = block.id.as_deref().ok_or("missing describe ID")?;
                    let c = block
                        .construction
                        .as_ref()
                        .ok_or("missing describe construction")?;
                    let mut lean = None;
                    let kind = match c.tag.as_str() {
                        "AuthoredFormula" => c.kind.as_deref().ok_or("missing kind")?,
                        "ReportDerived" | "DeclarationRemark" => {
                            let target = c.handle.as_deref().ok_or("missing handle")?;
                            edges.insert(Edge::Anchor(target.into(), Some(id.into())));
                            if let Some(k) = r.resolve(target) {
                                lean = Some(target);
                                if c.tag == "DeclarationRemark" {
                                    "Remark"
                                } else {
                                    c.role.as_deref().unwrap_or(match k {
                                        "theorem" => "Theorem",
                                        "def" => "Definition",
                                        _ => "unresolved",
                                    })
                                }
                            } else {
                                "unresolved"
                            }
                        }
                        _ => return Err("unsupported Describe source".into()),
                    };
                    ensure(
                        matches!(
                            kind,
                            "Definition"
                                | "Theorem"
                                | "Proposition"
                                | "Lemma"
                                | "Example"
                                | "Remark"
                                | "unresolved"
                        ),
                        "unknown Describe kind",
                    )?;
                    let formula = if c
                        .statement_source
                        .as_ref()
                        .is_some_and(|s| s.tag == "LeanDerived")
                    {
                        "lean-derived"
                    } else {
                        "hand-authored"
                    };
                    describes.push(json!({"describe_id":id,"document_gid":gid,"formula_provenance":formula,
                    "kind":kind.to_ascii_lowercase(),"lean_declaration_gid":lean,"repo_path":format!("Blueprint/{gid}.md")}));
                    collect(
                        &serde_json::from_str::<Vec<Block>>(raw)?,
                        gid,
                        r,
                        edges,
                        describes,
                    )?;
                }
                _ => {}
            }
        }
        Ok(())
    }
    impl Facts {
        // verus-boundary b3b296ec4ac5b20a3e16a5b9fa63c1ea1ded13daad8bc639200dc12147ae8eb7 Combine explicit edges with GIDs and report imports in the Scribe protocol.
        fn add(&mut self, gid: &str, doc: &Document, r: &Report) -> Result<()> {
            ensure(
                doc.tag == "ScribeDocument" && doc.header.gid == gid,
                "unexpected document identity",
            )?;
            let path = &self.documents[gid];
            self.nodes
                .push(json!({"gid":gid,"receipt":"receipt-free","repo_path":path}));
            let mut edges = BTreeSet::new();
            for e in &doc.edges {
                edges.insert(Edge::parse(e)?);
            }
            collect(&doc.content, gid, r, &mut edges, &mut self.describes)?;
            edges.remove(&Edge::Narrative(gid.to_owned(), None));
            if let Some(imports) = r.imports.get(&format!("{gid}.lean")) {
                for import in imports {
                    let target = import.replace('.', "/");
                    if target != gid && self.documents.contains_key(&target) {
                        edges.insert(Edge::Dependency(target));
                    }
                }
            }
            for edge in edges {
                self.edges.push(edge.fact(gid, r)?);
            }
            Ok(())
        }

        // verus-boundary 6bde12620ca5c0f9364258e273454fe25e4c89415b8ef18855f43a127d1d341c Exchange document facts and reconstruct the response using the bound projection.
        fn project(mut self, r: &Report, writer: &Path) -> Result<(Value, Value, usize)> {
            self.nodes
                .sort_by(|a, b| a["repo_path"].as_str().cmp(&b["repo_path"].as_str()));
            self.describes.sort_by(|a, b| {
                a["repo_path"]
                    .as_str()
                    .cmp(&b["repo_path"].as_str())
                    .then_with(|| a["describe_id"].as_str().cmp(&b["describe_id"].as_str()))
            });
            let describes: Vec<_> = self
                .describes
                .iter()
                .map(|d| {
                    json!([
                        d["document_gid"],
                        d["describe_id"],
                        d["lean_declaration_gid"]
                    ])
                })
                .collect();
            let count = self.edges.len();
            let result = project(
                writer,
                "documents",
                &json!({"documents":self.documents,"describes":describes,
            "formal":r.states.keys().collect::<Vec<_>>(),"edges":self.edges}),
            )?;
            let unresolved = serde_json::from_value(result["unresolved"].clone())?;
            let dep = array(&result["dependencies"])?;
            let narr = array(&result["narratives"])?;
            let anchors = array(&result["anchors"])?;
            ensure(
                policy::relations(
                    count,
                    dep.len() + narr.len() + anchors.len(),
                    unresolved,
                    true,
                ),
                "incomplete document selection",
            )?;
            let mut dependencies = Vec::new();
            for pair in dep {
                ensure(array(pair)?.len() == 2, "invalid dependency")?;
                dependencies
                    .push(json!({"dependency":string(&pair[0])?,"dependent":string(&pair[1])?}));
            }
            let mut references = Vec::new();
            for pair in narr {
                ensure(array(pair)?.len() == 2, "invalid reference")?;
                references.push(json!({"source":string(&pair[0])?,"target":string(&pair[1])?}));
            }
            let mut joins = Vec::new();
            for a in anchors {
                ensure(
                    array(a)?.len() == 5
                        && self
                            .documents
                            .get(string(&a[1])?)
                            .is_some_and(|p| a[0] == *p)
                        && r.states.contains_key(string(&a[4])?)
                        && r.resolve(string(&a[3])?).is_some(),
                    "invalid truth anchor",
                )?;
                joins.push(
                    json!({"document_repo_path":a[0],"document_gid":a[1],"describe_id":a[2],
               "lean_declaration_gid":a[3],"formal_truth_repo_path":a[4]}),
                );
            }
            Ok((
                json!({"document_nodes":self.nodes,"describe_nodes":self.describes,
            "document_edges":{"dependency":dependencies,"narrative_reference":references}}),
                json!({"truth_anchors":joins}),
                unresolved,
            ))
        }
    }

    // verus-boundary 18e47e5f95522a806857ed572d0923365d30e2341814ba697d8e8ae479ef566a Stream ZIP members through the manifest and resource identity codecs.
    pub fn read(
        s: &Source,
        r: &Report,
        writer: &Path,
        path: &Path,
    ) -> Result<(Value, Value, usize)> {
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(File::open(path)?))?;
        let manifest: Manifest = serde_json::from_reader(zip.by_name("manifest.json")?)?;
        let sources = s
            .hashes
            .keys()
            .filter(|p| p.starts_with("Blueprint/") && p.ends_with(".scribe.cs"))
            .count();
        let projections = s
            .hashes
            .keys()
            .filter(|p| p.starts_with("Blueprint/") && p.ends_with(".md"))
            .count();
        ensure(
            manifest.schema == "trureturing.scribe.resource-pack"
                && manifest.version == 3
                && manifest.entries.len() == manifest.entry_count
                && policy::inventory(
                    zip.len() - 1,
                    manifest.entries.len(),
                    sources,
                    projections,
                    hex(&serde_json::to_vec(&manifest.entries)?) == manifest.total_sha256,
                ),
            "inconsistent Scribe resource inventory",
        )?;
        let mut facts = Facts::default();
        let mut previous = "";
        for e in &manifest.entries {
            let projection = format!("Blueprint/{}.md", e.gid);
            ensure(
                policy::resource(
                    !facts.documents.contains_key(&e.gid),
                    e.path.as_str() > previous,
                    s.hashes.contains_key(&projection),
                    e.path == format!("{}.scribe.json", e.gid),
                    s.hashes
                        .contains_key(&format!("Blueprint/{}.scribe.cs", e.gid)),
                ),
                "invalid document inventory",
            )?;
            facts.documents.insert(e.gid.clone(), projection);
            previous = &e.path;
        }
        let mut data = Vec::new();
        for e in &manifest.entries {
            data.clear();
            zip.by_name(&e.path)?.read_to_end(&mut data)?;
            ensure(hex(&data) == e.sha256, "corrupt Scribe definition")?;
            let item: Definition =
                serde_json::from_slice(&data).map_err(|err| format!("{}: {err}", e.path))?;
            ensure(
                item.schema == "trureturing.scribe.document-definition"
                    && item.version == 2
                    && item.source_path == format!("Blueprint/{}.scribe.cs", e.gid),
                "misdirected Scribe definition",
            )?;
            facts.add(&e.gid, &item.document, r)?;
        }
        facts.project(r, writer)
    }
}
