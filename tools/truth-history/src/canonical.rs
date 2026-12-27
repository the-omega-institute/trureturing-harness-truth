//! Inspector canonical JSON. Keep unbounded integer tokens out of f64.
use crate::network::Result;
use serde::de::{Deserializer, Error, MapAccess, Visitor};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, fmt, io::Write};

struct Unique;
impl<'de> Visitor<'de> for Unique {
    type Value = BTreeMap<String, &'de RawValue>;

    // verus-boundary 02b06fa87845b37572090ee6ec8f215e05705d393e10618c819af926238cf7f9 Describe the JSON object accepted by Serde.
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON object")
    }

    // verus-boundary 3a5317c1944d0a1a96941f7711e21d5c98c1c81a6706257fdce85a2a750394e9 Decode keys before checking duplicates and preserve each JSON value as its original slice.
    fn visit_map<M: MapAccess<'de>>(
        self,
        mut map: M,
    ) -> std::result::Result<Self::Value, M::Error> {
        let mut fields = BTreeMap::new();
        while let Some((key, value)) = map.next_entry()? {
            if fields.insert(key, value).is_some() {
                return Err(M::Error::custom("duplicate JSON key"));
            }
        }
        Ok(fields)
    }
}

// verus-boundary b7a43ff23f0e97628ed80e4e6295f72fbb1dbdc3ded5f85b7bf6f2116e94c570 Decode an object with Serde and retain borrowed slices until the row has been written.
pub fn fields(raw: &RawValue) -> Result<BTreeMap<String, &RawValue>> {
    Ok(serde_json::Deserializer::from_str(raw.get()).deserialize_map(Unique)?)
}

// verus-boundary 0175b3785f3ffe8228282bd7dbbe43172d132aec5bf59dd077b0fd777f3e8c79 Serde escapes JSON controls. The source Inspector additionally escapes supplementary scalars as uppercase UTF-16 pairs.
fn string(value: &str, out: &mut dyn Write) -> Result<()> {
    let quoted = serde_json::to_string(value)?;
    let mut start = 0;
    for (i, c) in quoted.char_indices() {
        if c.len_utf16() == 2 {
            out.write_all(&quoted.as_bytes()[start..i])?;
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(out, "\\u{unit:04X}")?;
            }
            start = i + c.len_utf8();
        }
    }
    Ok(out.write_all(&quoted.as_bytes()[start..])?)
}

// verus-boundary 84d7e2785df86df38881b2cc79d571e9aacf1f0176c446e3807188a91833bef6 Serialize one parsed JSON value using the source Inspector separators and lexical key ordering. Only opaque template values can contain floats.
pub fn write(raw: &RawValue, out: &mut dyn Write) -> Result<()> {
    let text = raw.get();
    match text.as_bytes()[0] {
        b'{' => {
            out.write_all(b"{")?;
            for (i, (name, value)) in fields(raw)?.into_iter().enumerate() {
                if i != 0 {
                    out.write_all(b", ")?;
                }
                string(&name, out)?;
                out.write_all(b": ")?;
                write(value, out)?;
            }
            out.write_all(b"}")?;
        }
        b'[' => {
            let items: Vec<&RawValue> = serde_json::from_str(text)?;
            out.write_all(b"[")?;
            for (i, item) in items.into_iter().enumerate() {
                if i != 0 {
                    out.write_all(b", ")?;
                }
                write(item, out)?;
            }
            out.write_all(b"]")?;
        }
        b'"' => string(&serde_json::from_str::<String>(text)?, out)?,
        b'-' | b'0'..=b'9' if text.contains(['.', 'e', 'E']) => {
            let number: f64 = serde_json::from_str(text)?;
            let token = format!("{number:?}");
            if let Some((mantissa, exponent)) = token.split_once('e') {
                write!(out, "{mantissa}e{:+03}", exponent.parse::<i32>()?)?;
            } else {
                out.write_all(token.as_bytes())?;
            }
        }
        _ => out.write_all(if text == "-0" { b"0" } else { text.as_bytes() })?,
    }
    Ok(())
}

// verus-boundary 85c835220e2ae3b42079709b0012e412c8ab802f670feb89780a8095f564b762 Reject positional arrays before passing a JSON object to the derived Serde decoder.
pub fn object<'a, T: serde::Deserialize<'a>>(raw: &'a RawValue) -> Result<T> {
    if !raw.get().starts_with('{') {
        return Err("expected a JSON object".into());
    }
    Ok(serde_json::from_str(raw.get())?)
}

// Validate all levels before a typed map or an ignored field can hide a duplicate.
// Keep the work list on the heap when reading nested module input projections.
// verus-boundary 5cd71870235157e3859b364e4cc513200beae038b6a859c49916391b72922e57 Walk raw object and array values using Serde and the duplicate-checking map visitor.
pub fn checked_fields(data: &[u8]) -> Result<BTreeMap<String, &RawValue>> {
    let root = fields(serde_json::from_slice(data)?)?;
    let mut pending: Vec<_> = root.values().copied().collect();
    while let Some(raw) = pending.pop() {
        match raw.get().as_bytes()[0] {
            b'{' => pending.extend(fields(raw)?.into_values()),
            b'[' => pending.extend(serde_json::from_str::<Vec<&RawValue>>(raw.get())?),
            _ => {}
        }
    }
    Ok(root)
}
