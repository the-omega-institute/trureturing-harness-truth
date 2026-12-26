#[cfg(not(verus_keep_ghost))]
pub(crate) use codec::*;

#[cfg(not(verus_keep_ghost))]
mod codec {
    use crate::*;
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, BufWriter};

    pub struct Source {
        pub commit: String,
        pub tree: String,
        pub time: String,
        pub hashes: BTreeMap<String, String>,
        pub text: BTreeMap<String, String>,
    }

    // verus-boundary ddb891e725a84f1f0b7b776b5f07198842ae83ab945d8096de311c980b8002a2 Decode the managed Lean path convention.
    pub fn managed(path: &str) -> bool {
        path == "Trureturing.lean" || path.starts_with("D5/") && path.ends_with(".lean")
    }
    // verus-boundary 5708038d5602822b472cf8a695e93a0d915cad2139550bba7dc7494eabad210c Decode the additional Reg module path convention.
    pub fn report(path: &str) -> bool {
        managed(path) || path.starts_with("Reg/") && path.ends_with(".lean")
    }

    // verus-boundary 336d5e79148ffc88e6a4370e3d1964777f957710740d8c941c7cc68ff5569816 Borrow the Git or SHA text for the verified byte predicate.
    pub fn id(value: &str, n: usize) -> bool {
        policy::hexadecimal(value.as_bytes(), n)
    }

    // verus-boundary f352625f95357a8842072c04e5c2fd0705b1517818b76c329aaa302a2c75140d Collect Git stdout and inherit its diagnostics.
    fn git(args: &[&str]) -> Result<Vec<u8>> {
        let out = Command::new("git")
            .args(args)
            .stderr(Stdio::inherit())
            .output()?;
        ensure(out.status.success(), "git source read failed")?;
        Ok(out.stdout)
    }

    impl Source {
        // verus-boundary d14535252624bf169a855a4a76df39576438029c33e5d6c98ba423c866ad6eb6 Read Git object identifiers and supervise the batch reader.
        pub fn read(tmp: &Path) -> Result<Self> {
            let identity = String::from_utf8(git(&["show", "-s", "--format=%H %T %cI", "HEAD"])?)?;
            let mut words = identity.split_whitespace();
            let mut source = Self {
                commit: words.next().ok_or("missing HEAD")?.into(),
                tree: words.next().ok_or("missing tree")?.into(),
                time: words.next().ok_or("missing commit time")?.into(),
                hashes: BTreeMap::new(),
                text: BTreeMap::new(),
            };
            ensure(
                id(&source.commit, 40) && id(&source.tree, 40) && words.next().is_none(),
                "invalid source identity",
            )?;
            let tree = git(&["ls-tree", "--full-tree", "-rz", &source.tree])?;
            let mut entries = Vec::new();
            let input = tmp.join("blob-ids");
            let mut feed = BufWriter::new(File::create_new(&input)?);
            for row in std::str::from_utf8(&tree)?.split_terminator('\0') {
                let (header, path) = row.split_once('\t').ok_or("invalid Git row")?;
                let (mode, oid) = header.split_once(" blob ").ok_or("expected source blob")?;
                ensure(
                    matches!(mode, "100644" | "100755" | "120000")
                        && id(oid, 40)
                        && path.split('/').all(|s| !matches!(s, "" | "." | "..")),
                    "invalid Git path or mode",
                )?;
                writeln!(feed, "{oid}")?;
                entries.push((oid, path));
            }
            feed.flush()?;
            let mut child = Command::new("git")
                .args(["cat-file", "--batch"])
                .stdin(File::open(input)?)
                .stdout(Stdio::piped())
                .spawn()?;
            let frozen = tmp.join("frozen");
            fs::create_dir(&frozen)?;
            let mut output = BufReader::new(child.stdout.take().ok_or("missing Git stream")?);
            let result = source.blobs(&mut output, &entries, &frozen);
            drop(output);
            let status = child.wait()?;
            result?;
            ensure(status.success(), "incomplete source materialization")?;
            Ok(source)
        }

        // verus-boundary 60ed7f3cf09723dc838ac90a9c50f4a1914ae4a46b97cc4076c09633d0e06b52 Decode Git batch headers, measure raw blobs and materialize immutable frozen files.
        fn blobs(
            &mut self,
            stream: &mut impl BufRead,
            entries: &[(&str, &str)],
            frozen: &Path,
        ) -> Result<()> {
            let mut header = String::new();
            let mut data = Vec::new();
            for &(oid, path) in entries {
                header.clear();
                stream.read_line(&mut header)?;
                let (name, len) = header
                    .trim_end()
                    .split_once(" blob ")
                    .ok_or("invalid Git blob header")?;
                ensure(name == oid, "Git object order changed")?;
                data.resize(len.parse::<usize>()?, 0);
                stream.read_exact(&mut data)?;
                let mut lf = [0];
                stream.read_exact(&mut lf)?;
                ensure(
                    lf == [10] && self.hashes.insert(path.into(), hex(&data)).is_none(),
                    "unexpected blob framing",
                )?;
                if let Some(relative) = path.strip_prefix("Golden/Frozen/state/") {
                    frozen_record(relative, &data).map_err(|e| format!("{path}: {e}"))?;
                    let dest = frozen.join(relative);
                    fs::create_dir_all(dest.parent().ok_or("missing parent")?)?;
                    File::create_new(dest)?.write_all(&data)?;
                } else if report(path)
                    || matches!(
                        path,
                        "lean-toolchain" | "lake-manifest.json" | "D5/X_Assumptions/REGISTRY.md"
                    )
                    || path.starts_with("Meta/FILEMAP") && path.ends_with(".toml")
                {
                    self.text
                        .insert(path.into(), std::str::from_utf8(&data)?.to_string());
                }
            }
            ensure(stream.fill_buf()?.is_empty(), "extra Git objects")
        }
        // verus-boundary 351a732fd6b3da4e3396076aac456525d6e8c9bf8e2931083b8627888e0c34b1 Read a UTF-8 field from the immutable file inventory.
        pub fn get(&self, path: &str) -> Result<&str> {
            self.text
                .get(path)
                .map(String::as_str)
                .ok_or_else(|| format!("source missing: {path}").into())
        }
    }

    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Frozen {
        statement_id: String,
        declarations: Vec<Annotation>,
    }

    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Annotation {
        declaration_name_key: String,
        kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        libraries: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        axioms: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        strict_omega: Option<Measurement>,
    }
    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Measurement {
        declaration_name_key: String,
        kind: String,
        statement_type_address: String,
        official_statement_type_address: String,
        libraries: Vec<String>,
        axioms: Vec<String>,
    }

    // verus-boundary 4f43b45b7a397873538c085f3fda48ef8ab6ab8b53231c8080f6c112a8f65266 Decode the Lean standard axiom vocabulary and ordinal ordering.
    fn admitted(values: &[String]) -> bool {
        ordered(values)
            && values
                .iter()
                .all(|x| matches!(x.as_str(), "Classical.choice" | "propext" | "Quot.sound"))
    }

    // Name components are nested, and the length of a string atom is in UTF-8 bytes.
    // verus-boundary c59c17b9149920a19cb0a9f80cdf2ea92b8ef039a8c6848cfe47aef5628f3c69 Decode length-delimited UTF-8 components from a Lean name key.
    fn lean_key(mut key: &str) -> Option<()> {
        let mut components = Vec::new();
        while key.starts_with("ns(") || key.starts_with("nn(") {
            if components.len() == 256 {
                return None;
            }
            components.push(key.starts_with("ns("));
            key = &key[3..];
        }
        if components.is_empty() {
            return None;
        }
        key = key.strip_prefix("n0")?;
        for atom in components.into_iter().rev() {
            key = key.strip_prefix(',')?;
            let end = key.find(|c: char| !c.is_ascii_digit())?;
            let (digits, tail) = key.split_at(end);
            if digits.is_empty() || digits.len() > 1 && digits.starts_with('0') {
                return None;
            }
            key = if atom {
                tail.strip_prefix(':')?
                    .get(digits.parse::<usize>().ok()?..)?
            } else {
                tail
            };
            key = key.strip_prefix(')')?;
        }
        key.is_empty().then_some(())
    }

    // verus-boundary d81165f3694ec4ccd54586bc600fe5f7a3cc598c01c1d70ac109fb291db19dd7 Observe ordinal UTF-16 ordering in external string arrays.
    pub fn ordered(values: &[String]) -> bool {
        values
            .iter()
            .all(|v| !v.trim().is_empty() && !v.chars().any(char::is_control))
            && values
                .windows(2)
                .all(|w| w[0].encode_utf16().cmp(w[1].encode_utf16()).is_lt())
    }
    struct FrozenWire;
    impl serde_json::ser::Formatter for FrozenWire {
        // verus-boundary 8ddc1507c852435cb3c86825da7352e9d77791469839608703c9d33b64968759 Encode a frozen JSON string fragment using the writer's uppercase UTF-16 escapes.
        fn write_string_fragment<W: Write + ?Sized>(
            &mut self,
            w: &mut W,
            text: &str,
        ) -> std::io::Result<()> {
            for x in text.encode_utf16() {
                if (32..=126).contains(&x) && !b"&'<>+\x60".contains(&(x as u8)) {
                    w.write_all(&[x as u8])?;
                } else {
                    write!(w, "\\u{x:04X}")?;
                }
            }
            Ok(())
        }
        // verus-boundary 6d80386385e9b2ebc381a2768fb35e2cf4e32e60e0a0c73e260e0b0625590f7f Emit a quoted character in the frozen record wire format.
        fn write_char_escape<W: Write + ?Sized>(
            &mut self,
            w: &mut W,
            e: serde_json::ser::CharEscape,
        ) -> std::io::Result<()> {
            if matches!(e, serde_json::ser::CharEscape::Quote) {
                w.write_all(br"\u0022")
            } else {
                serde_json::ser::CompactFormatter.write_char_escape(w, e)
            }
        }
    }
    // verus-boundary adff0a5ffb556e0d2159cd4a07191c242122b0c06ef698c05a3b5114b7e695a8 Decode each frozen record and its optional paired declaration measurements.
    pub(crate) fn frozen_record(path: &str, data: &[u8]) -> Result<()> {
        let path = path.strip_suffix(".json").ok_or("invalid frozen path")?;
        let line = data.strip_suffix(b"\n").ok_or("frozen record missing LF")?;
        ensure(
            managed(path) && !line.contains(&10) && !line.contains(&13),
            "invalid frozen module record",
        )?;
        let f: Frozen = serde_json::from_slice(line)?;
        let mut encoded = Vec::new();
        f.serialize(&mut serde_json::Serializer::with_formatter(
            &mut encoded,
            FrozenWire,
        ))?;
        ensure(encoded == line, "noncanonical frozen record")?;
        ensure(
            f.statement_id
                .strip_prefix("sha256:")
                .is_some_and(|s| id(s, 64)),
            "invalid statement",
        )?;
        let mut previous = None;
        for d in &f.declarations {
            let key = (&d.declaration_name_key, &d.kind);
            ensure(
                previous.is_none_or(|(name, kind): (&String, &String)| {
                    name.encode_utf16()
                        .cmp(key.0.encode_utf16())
                        .then_with(|| kind.cmp(key.1))
                        .is_lt()
                }),
                "unsorted declarations",
            )?;
            previous = Some(key);
            let paired = d.strict_omega.as_ref().is_some_and(|m| {
                m.declaration_name_key == d.declaration_name_key
                    && m.kind == d.kind
                    && ordered(&m.libraries)
                    && admitted(&m.axioms)
                    && [
                        &m.statement_type_address,
                        &m.official_statement_type_address,
                    ]
                    .iter()
                    .all(|s| s.strip_prefix("sha256:").is_some_and(|v| id(v, 64)))
            });
            ensure(
                policy::annotation(
                    matches!(
                        d.kind.as_str(),
                        "def"
                            | "theorem"
                            | "axiom"
                            | "inductive"
                            | "constructor"
                            | "recursor"
                            | "opaque"
                            | "quotient"
                    ),
                    lean_key(&d.declaration_name_key).is_some(),
                    d.libraries.as_deref().is_none_or(ordered)
                        && d.axioms
                            .as_deref()
                            .is_none_or(|a| admitted(a) && (a.len() != 3 || d.libraries.is_some())),
                    d.strict_omega.is_some(),
                    d.libraries.is_some() && d.axioms.is_some(),
                    paired,
                ),
                "invalid frozen declaration",
            )?;
        }
        Ok(())
    }
}
