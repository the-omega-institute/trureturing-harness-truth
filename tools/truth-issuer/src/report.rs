#[cfg(not(verus_keep_ghost))]
pub(crate) use codec::*;

#[cfg(not(verus_keep_ghost))]
mod codec {
    use crate::*;
    use serde::de::{self, SeqAccess, Visitor};
    use source::{managed, Source};
    use std::collections::{BTreeMap, HashMap};
    use std::io::{BufReader, BufWriter};
    use std::process::Child;

    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Declaration {
        name: String,
        name_key: String,
        kind: String,
        statement_id: String,
        type_sha256: String,
        axioms: Vec<String>,
        #[serde(skip_serializing, rename = "include_in_statement")]
        _include: bool,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Row {
        module: String,
        source_path: String,
        source_sha256: String,
        imports: Vec<String>,
        declarations: Vec<Declaration>,
        #[serde(default)]
        information_registration_errors: Vec<String>,
        #[serde(rename = "information_templates")]
        _templates: Option<de::IgnoredAny>,
        utility_refutation: Option<Value>,
    }
    #[derive(Serialize)]
    struct Closure<'a> {
        path: &'a str,
        present: bool,
        read: bool,
        report: Material<'a>,
    }
    #[derive(Serialize)]
    struct Material<'a> {
        imports: &'a [String],
        declarations: &'a [Declaration],
    }
    #[derive(Serialize)]
    struct State<'a> {
        path: &'a str,
        source: &'a str,
        declarations: Vec<StateFact<'a>>,
    }
    #[derive(Serialize)]
    struct StateFact<'a> {
        name_key: &'a str,
        kind: &'a str,
        statement_id: &'a str,
        axioms: &'a [String],
        include_in_statement: bool,
    }

    #[derive(Default)]
    pub struct Report {
        pub imports: BTreeMap<String, Vec<String>>,
        pub states: BTreeMap<String, u8>,
        pub sha: String,
        // Only the terminal name in a specific module may resolve a document anchor.
        catalog: HashMap<String, HashMap<String, Option<String>>>,
    }
    impl Report {
        // verus-boundary 86df5689ffb3757719e2ec63c83138b512c55b999d155490e4d3fb63fe5b2193 Look up terminal names in the module catalog to obtain target observations.
        pub fn resolve(&self, target: &str) -> Option<&str> {
            let (gid, name) = target.rsplit_once('.')?;
            let decl = self.catalog.get(&format!("{gid}.lean"))?.get(name)?;
            if policy::target(
                usize::from(decl.is_some()),
                decl.is_none(),
                self.states.contains_key(&format!("{gid}.lean")),
            ) {
                decl.as_deref()
            } else {
                None
            }
        }
    }

    // verus-boundary d702347a6daf6421831ee17618cc853eaed9bdf4f4a58cf972517d32dab96e7e Extract utility fields from the Lean header for the refutation binding.
    pub(crate) fn refutes(text: &str, claim: &str, result: &str) -> bool {
        let mut lines = text.lines();
        let fields = [
            "/- GID: ",
            "   generality: ",
            "   mirror-B: ",
            "   mirror-E: ",
            "   anchors: ",
        ];
        if fields
            .iter()
            .any(|p| !lines.next().is_some_and(|l| l.starts_with(p)))
        {
            return false;
        }
        let Some(utility) = lines.next().and_then(|l| l.strip_prefix("   utility: ")) else {
            return false;
        };
        if !lines
            .next()
            .is_some_and(|l| l.starts_with("   digest: ") && l.ends_with(" -/"))
        {
            return false;
        }
        let parts: Vec<_> = utility.split("; ").collect();
        if !(4..=6).contains(&parts.len()) {
            return false;
        }
        let optional = &parts[2..parts.len() - 2];
        let layout = match optional {
            [] => true,
            [one] => one.starts_with("instance=") || one.starts_with("premises="),
            [a, b] => a.starts_with("instance=") && b.starts_with("premises="),
            _ => false,
        };
        policy::refutation(
            layout
                && matches!(
                    parts[0],
                    "kind=bounded-enumeration"
                        | "kind=checker"
                        | "kind=numeric-reduction"
                        | "kind=certified-instance"
                ),
            parts[1]
                .strip_prefix("basis=refutes=")
                .is_some_and(|v| !v.is_empty()),
            parts[parts.len() - 1].strip_prefix("claim=") == Some(claim),
            parts[parts.len() - 2].strip_prefix("result=") == Some(result),
        )
    }
    struct Rows<'a> {
        source: &'a Source,
        report: &'a mut Report,
        check: &'a mut dyn Write,
        project: &'a mut dyn Write,
        paths: &'a mut Vec<String>,
    }
    impl Rows<'_> {
        // verus-boundary d27ed8e3b5de16cde9200f63c08ff50c1869fde02cfc90b84338a64a02aef3b5 Decode report facts and stream each admitted row to both Lean protocols.
        fn consume(&mut self, r: Row, previous: &str) -> Result<String> {
            let path = &r.source_path;
            let bytes = self.source.get(path)?;
            let gid = path.strip_suffix(".lean").ok_or("non-Lean module")?;
            ensure(
                policy::module(
                    previous.encode_utf16().cmp(r.module.encode_utf16()).is_lt(),
                    source::report(path) && r.module == gid.replace('/', "."),
                    r.source_sha256 == format!("sha256:{}", self.source.hashes[path]),
                    !self.report.imports.contains_key(path),
                ),
                &format!("report disagrees with source {path}"),
            )?;
            ensure(
                source::ordered(&r.imports) && source::ordered(&r.information_registration_errors),
                "invalid import or error order",
            )?;
            if let Some(fact) = r.utility_refutation {
                let claim = fact["claim_source_path"]
                    .as_str()
                    .ok_or("missing refutation source")?;
                let gid = string(&fact["claim_gid"])?;
                let result = string(&fact["result_gid"])?;
                ensure(
                    gid.rsplit_once('.')
                        .is_some_and(|(g, _)| claim == format!("{g}.lean"))
                        && fact["is_closed_negation"].is_boolean()
                        && refutes(bytes, gid, result)
                        && self.source.hashes.get(claim).is_some_and(|hash| {
                            fact["claim_source_sha256"] == format!("sha256:{hash}")
                        }),
                    "refutation source mismatch",
                )?;
            }
            let mut catalog = HashMap::new();
            let mut last = "";
            for d in &r.declarations {
                ensure(
                    last.encode_utf16().cmp(d.name_key.encode_utf16()).is_lt()
                        && source::ordered(&d.axioms)
                        && matches!(
                            d.kind.as_str(),
                            "def"
                                | "theorem"
                                | "axiom"
                                | "opaque"
                                | "quotient"
                                | "constructor"
                                | "recursor"
                                | "inductive"
                        ),
                    "invalid declaration sequence",
                )?;
                last = &d.name_key;
                let local = d
                    .name
                    .rsplit('.')
                    .next()
                    .ok_or("missing declaration name")?;
                catalog
                    .entry(local.to_string())
                    .and_modify(|v| *v = None)
                    .or_insert_with(|| {
                        (!d.axioms.iter().any(|a| a == "sorryAx")).then(|| d.kind.clone())
                    });
            }
            serde_json::to_writer(
                &mut self.check,
                &Closure {
                    path,
                    present: true,
                    read: true,
                    report: Material {
                        imports: &r.imports,
                        declarations: &r.declarations,
                    },
                },
            )?;
            self.check.write_all(b"\n")?;
            if managed(path) {
                let facts = r
                    .declarations
                    .iter()
                    .map(|d| StateFact {
                        name_key: &d.name_key,
                        kind: &d.kind,
                        statement_id: &d.statement_id,
                        axioms: &d.axioms,
                        include_in_statement: false,
                    })
                    .collect();
                serde_json::to_writer(
                    &mut self.project,
                    &State {
                        path,
                        source: bytes,
                        declarations: facts,
                    },
                )?;
                self.project.write_all(b"\n")?;
                self.paths.push(path.clone());
                self.report.catalog.insert(path.clone(), catalog);
            }
            self.report.imports.insert(path.clone(), r.imports);
            Ok(r.module)
        }
    }
    impl<'de> Visitor<'de> for Rows<'_> {
        type Value = ();
        // verus-boundary d2e6730a24c7c454c0fac51c379142fbf9b36ddb2dadf8d676987f3e31e7c6de Supply the serde diagnostic for the expected sequence.
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("array of Lean modules")
        }
        // verus-boundary 3437376a5f8b348c7c6364cef9c5b6c115f5ae65e897640a51bdd2ee5292fe0f Drive the serde streaming visitor for raw report rows.
        fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> std::result::Result<(), A::Error> {
            let mut previous = String::new();
            while let Some(row) = seq.next_element::<Row>()? {
                previous = self.consume(row, &previous).map_err(de::Error::custom)?;
            }
            Ok(())
        }
    }
    struct Measured(File, Sha256);
    impl Read for Measured {
        // verus-boundary 74a2a798fbd346ae24922cf5ae3f48e9226b34e424f1d1f6ceebc7f609f5935d Feed only bytes returned by the file reader to SHA-256.
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(buf)?;
            self.1.update(&buf[..n]);
            Ok(n)
        }
    }
    // verus-boundary 7f16d0ee573d2f90d9fd02f41187d2c574d5f1730a3f988524c145d57c4ecee7 Decode the published report framing while measuring its bytes.
    fn stream(rows: Rows<'_>, raw: &File) -> Result<String> {
        use serde::Deserializer;
        let mut data =
            BufReader::with_capacity(256 * 1024, Measured(raw.try_clone()?, Sha256::new()));
        let mut prefix = [0; 12];
        data.read_exact(&mut prefix)?;
        ensure(&prefix == b"{\"modules\": ", "wrong report header")?;
        let mut decoder = serde_json::Deserializer::from_reader(&mut data);
        decoder.deserialize_seq(rows)?;
        let mut suffix = String::new();
        (&mut data).take(60).read_to_string(&mut suffix)?;
        ensure(
            suffix == ", \"schema\": \"stratalint-raw-lean-report-v4\"}\n",
            "wrong report framing",
        )?;
        Ok(format!("sha256:{:x}", data.into_inner().1.finalize()))
    }
    // verus-boundary 9871b2718d494f279e9fff8a5acd6dfc62b20b7a254663d32248b7c7facae833 Create the process pipes and private receipt file.
    fn open(bin: &Path, op: &str, tmp: &Path) -> Result<Child> {
        Ok(Command::new(bin)
            .arg(op)
            .stdin(Stdio::piped())
            .stdout(File::create_new(tmp.join(op))?)
            .spawn()?)
    }
    // verus-boundary f303868de02af007dbe205c2370df8043dcd9466817c841bf0a9e5cced387b73 Extract case and registration observations from Lean text and registry files.
    fn evidence(state: u8, path: &str, s: &Source, imports: &[String]) -> Result<()> {
        let text = s.get(path)?;
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let case = text.match_indices("D5-T").any(|(i, _)| {
            let raw = text.as_bytes();
            (i == 0 || !word(raw[i - 1]))
                && raw
                    .get(i + 4..i + 8)
                    .is_some_and(|n| n.iter().all(u8::is_ascii_digit))
                && raw.get(i + 8).is_none_or(|&b| !word(b))
        });
        let prefix = "D5/X_Assumptions/";
        let assumption = imports.iter().any(|m| m.starts_with("D5.X_Assumptions."))
            || text.match_indices(prefix).any(|(i, _)| {
                (i == 0 || !word(text.as_bytes()[i - 1]))
                    && text
                        .as_bytes()
                        .get(i + prefix.len())
                        .is_some_and(|&b| word(b) || b"/.-".contains(&b))
            })
            || path.starts_with(prefix)
                && s.text
                    .get("D5/X_Assumptions/REGISTRY.md")
                    .is_some_and(|v| v.contains(path.trim_end_matches(".lean")));
        ensure(
            policy::evidence(state, case, assumption),
            &format!("missing evidence for {path}"),
        )
    }
    // verus-boundary 409657616c346909ec5b6152b1da7bcb143bc4444f50626554fddbf6eaa77155 Drive both Lean processes and decode their ordered receipts.
    pub fn read(s: &Source, tmp: &Path, bin: &Path, raw: &File) -> Result<Report> {
        let mut check = open(bin, "check-publication-closure", tmp)?;
        let mut project = match open(bin, "project-frozen", tmp) {
            Ok(p) => p,
            Err(e) => {
                drop(check.stdin.take());
                check.wait()?;
                return Err(e);
            }
        };
        let mut paths = Vec::new();
        let mut report = Report::default();
        let streamed = (|| -> Result<String> {
            let mut a = BufWriter::new(check.stdin.take().ok_or("missing closure stream")?);
            let mut b = BufWriter::new(project.stdin.take().ok_or("missing state stream")?);
            let digest = stream(
                Rows {
                    source: s,
                    report: &mut report,
                    check: &mut a,
                    project: &mut b,
                    paths: &mut paths,
                },
                raw,
            )?;
            a.flush()?;
            b.flush()?;
            Ok(digest)
        })();
        let first = check.wait();
        let second = project.wait();
        report.sha = streamed?;
        ensure(
            first?.success() && second?.success(),
            "Lean publication check failed",
        )?;
        let expected = s.text.keys().filter(|p| source::report(p)).count();
        let managed = s.text.keys().filter(|p| managed(p)).count();
        let receipt = fs::read_to_string(tmp.join("check-publication-closure"))?;
        let accepted = if receipt == format!("accepted {expected}\n") {
            expected
        } else {
            0
        };
        let states: Vec<Value> =
            serde_json::from_reader(BufReader::new(File::open(tmp.join("project-frozen"))?))?;
        ensure(
            policy::coverage(
                expected,
                report.imports.len(),
                accepted,
                managed,
                states.len(),
            ) && paths.len() == managed,
            "incomplete report or Lean receipt",
        )?;
        for (path, state) in paths.into_iter().zip(states) {
            ensure(state["path"] == path, "misdirected state")?;
            let kind = match state["state"].as_str() {
                Some("Closed") => 0,
                Some("Open") => 1,
                Some("Tail") => 2,
                _ => return Err("unknown module state".into()),
            };
            if kind != 0 {
                evidence(kind, &path, s, &report.imports[&path])?;
            }
            report.states.insert(path, kind);
        }
        Ok(report)
    }
}
