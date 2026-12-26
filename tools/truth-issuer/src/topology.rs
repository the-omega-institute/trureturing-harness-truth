#[cfg(not(verus_keep_ghost))]
pub(crate) use codec::*;

#[cfg(not(verus_keep_ghost))]
mod codec {
    use crate::*;
    use report::Report;
    use source::Source;
    use std::collections::{BTreeSet, HashMap};

    // Only the Lean header contributes imports. Stop before any term syntax.
    // verus-boundary 6a9047fb6055a62a6c7b63043e43b7e6c97bbd28ccaffa0f600b4f53f4c6537f Tokenize Lean module headers including comments and quoted identifiers.
    fn token<'a>(s: &mut &'a str) -> Result<&'a str> {
        loop {
            *s = s.trim_start();
            if s.starts_with("--") {
                *s = s.split_once('\n').map_or("", |x| x.1);
            } else if let Some(rest) = s.strip_prefix("/-") {
                let mut depth = 1;
                *s = rest;
                while depth > 0 {
                    if let Some(rest) = s.strip_prefix("/-") {
                        depth += 1;
                        *s = rest;
                    } else if let Some(rest) = s.strip_prefix("-/") {
                        depth -= 1;
                        *s = rest;
                    } else {
                        let c = s.chars().next().ok_or("unterminated Lean comment")?;
                        *s = &s[c.len_utf8()..];
                    }
                }
            } else {
                break;
            }
        }
        let input = *s;
        while let Some(c) = s.chars().next() {
            if c == '«' {
                *s = s.split_once('»').ok_or("unclosed Lean name")?.1;
            } else if c.is_alphanumeric()
                || matches!(c, '_' | '.' | '\'' | '?' | '!')
                || (!c.is_ascii() && !c.is_whitespace())
            {
                *s = &s[c.len_utf8()..];
            } else {
                break;
            }
        }
        Ok(&input[..input.len() - s.len()])
    }
    // verus-boundary 45cd13af6f8b3299593f4a4734ab35531f1a50f9646ac4f261146991cd863281 Decode import declarations from the immutable Lean source header.
    pub(crate) fn imports(mut s: &str) -> Result<BTreeSet<String>> {
        let mut names = BTreeSet::new();
        let mut t = token(&mut s)?;
        if t == "module" {
            t = token(&mut s)?;
        }
        if t == "prelude" {
            t = token(&mut s)?;
        }
        loop {
            if t == "public" {
                t = token(&mut s)?;
            }
            if t == "meta" {
                t = token(&mut s)?;
            }
            if t != "import" {
                return Ok(names);
            }
            t = token(&mut s)?;
            if t == "all" {
                t = token(&mut s)?;
            }
            ensure(!t.is_empty(), "missing Lean import")?;
            let mut name = String::new();
            while let Some((head, rest)) = t.split_once('«') {
                let (part, tail) = rest.split_once('»').ok_or("unclosed Lean name")?;
                name.push_str(head);
                if part.starts_with(|c: char| c == '_' || c.is_alphabetic())
                    && part
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '\''))
                {
                    name.push_str(part);
                } else {
                    name.push('«');
                    name.push_str(part);
                    name.push('»');
                }
                t = tail;
            }
            name.push_str(t);
            names.insert(name);
            t = token(&mut s)?;
        }
    }
    // verus-boundary b1a0335ff5b4c695016d8b51488d7c7b6fb81b0e570154f845bcf373cd733697 Feed a signed little-endian count to the SHA-256 implementation.
    fn number(hash: &mut Sha256, n: usize) -> Result<()> {
        hash.update(i32::try_from(n)?.to_le_bytes());
        Ok(())
    }
    // verus-boundary bf651a0865e30b43df017f9b1fe7b1da1ccd9355720297631ff758af7e6d2d8e Frame a UTF-8 field for the graph root measurement.
    fn put(hash: &mut Sha256, s: &str) -> Result<()> {
        number(hash, s.len())?;
        hash.update(s.as_bytes());
        Ok(())
    }
    // verus-boundary d14593d24f123cece9572de3138a381977d2df963848ee4ea3055e8875b18a7f Exchange topology rows and encode the public graph and frozen import file.
    pub fn assemble(s: &Source, r: &Report, writer: &Path, tmp: &Path) -> Result<(Value, String)> {
        let mut paths: Vec<_> = r.states.keys().map(String::as_str).collect();
        paths.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        let modules: Vec<_> = paths
            .iter()
            .map(|p| p.trim_end_matches(".lean").replace('/', "."))
            .collect();
        let lookup: HashMap<_, _> = modules.iter().zip(&paths).collect();
        let rows: Vec<_> = paths
            .iter()
            .zip(&modules)
            .map(|(&path, module)| json!({"path":path,"module":module,"imports":r.imports[path]}))
            .collect();
        let response = project(writer, "topology", &json!(rows))?;
        let depths = array(&response["depths"])?;
        ensure(
            depths.len() == paths.len(),
            "topology does not cover managed sources",
        )?;
        let mut hash = Sha256::new();
        put(&mut hash, "stratalint.truth-dag.v1")?;
        number(&mut hash, paths.len())?;
        let mut counts = [0usize; 3];
        let mut nodes = Vec::new();
        let mut frozen_edges = Vec::new();
        for (i, &path) in paths.iter().enumerate() {
            let gid = (path != "Trureturing.lean").then(|| path.trim_end_matches(".lean"));
            let state = r.states[path] as usize;
            counts[state] += 1;
            put(&mut hash, path)?;
            if let Some(g) = gid {
                put(&mut hash, g)?;
            } else {
                hash.update((-1i32).to_le_bytes());
            }
            number(&mut hash, state)?;
            put(&mut hash, &modules[i])?;
            ensure(
                depths[i].as_u64().is_some_and(|d| d < paths.len() as u64),
                "invalid depth",
            )?;
            nodes.push(json!({"repo_path":path,"gid":gid,"state":(["closed","open","tail"][state]),"module_name":modules[i],"depth":depths[i]}));
            for import in imports(s.get(path)?)? {
                if let Some(dep) = lookup.get(&import) {
                    frozen_edges.push(json!({"dependency":dep,"dependent":path}));
                }
            }
        }
        let mut edges = Vec::new();
        let connections: Vec<(usize, usize)> = serde_json::from_value(response["edges"].clone())?;
        number(&mut hash, connections.len())?;
        for (i, j) in connections {
            let a = paths.get(i).ok_or("unknown dependency")?;
            let b = paths.get(j).ok_or("unknown dependent")?;
            ensure(
                depths[i].as_u64() < depths[j].as_u64(),
                "inconsistent topology depth",
            )?;
            put(&mut hash, a)?;
            put(&mut hash, b)?;
            edges.push(json!({"dependency":a,"dependent":b}));
        }
        let mut blockers = Vec::new();
        let missing: Vec<(usize, String)> = serde_json::from_value(response["blockers"].clone())?;
        number(&mut hash, missing.len())?;
        for (i, name) in missing {
            let path = paths.get(i).ok_or("unknown blocked module")?;
            put(&mut hash, path)?;
            put(&mut hash, &name)?;
            blockers.push(json!({"dependent":path,"dependency_module":name}));
        }
        fs::write(
            tmp.join("frozen-imports.json"),
            serde_json::to_vec(&json!({"truth":{"nodes":nodes,"edges":frozen_edges}}))?,
        )?;
        let truth = json!({"nodes":nodes,"edges":edges,"open_blockers":blockers,
        "state_counts":{"closed":counts[0],"open":counts[1],"tail":counts[2],"semantic":0}});
        Ok((truth, format!("{:x}", hash.finalize())))
    }
}
