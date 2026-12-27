use crate::{assembly, downloads, handoff, inspector, network::Result};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

const RAW: &str = "raw-lean-report.json";
const ROW: &str = r#"{"schema":"stratalint-raw-lean-report-v4","modules":[{"module":"A","imports":[],"declarations":[{"z":"🦀","a":1844674407370955161600}],"source_path":"A.lean","source_sha256":"source","information_templates":[-0,1e-6]}]}"#;
const EXPECT: &str = r#"{"declarations": [{"a": 1844674407370955161600, "z": "\uD83E\uDD80"}], "imports": [], "information_templates": [0, 1e-06], "module": "A", "source_path": "A.lean", "source_sha256": "source"}"#;

fn origin() -> Value {
    json!({"module":"A","report_sha256":"a".repeat(64),"producer_sources_sha256":"b".repeat(64),
        "inspector_executable_sha256":"c".repeat(64),
        "input_projection":{"module":"A","schema":"stratalint-judge-input-projection-v1",
        "inputs":[{"owner":"A","name":"n","type":"LeanInformationAudit.Contract.Seal"}]}})
}

fn archive(dir: &Path, keys: &[&str]) {
    let mut zip = ZipWriter::new(fs::File::create(dir.join("A.zip")).unwrap());
    for suffix in keys {
        zip.start_file(
            format!("{RAW}{suffix}"),
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
        let data = match *suffix {
            "" => ROW.to_owned(),
            ".provenance.json" => origin().to_string(),
            _ => "opaque".to_owned(),
        };
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

const KEYS: [&str; 3] = ["", ".materials.zip", ".provenance.json"];

#[test]
fn inspector_identity_nested_duplicates_and_canonical_wire() {
    let valid = origin().to_string();
    let mut out = Vec::new();
    inspector::decode("A", ROW.as_bytes(), valid.as_bytes(), &mut out).unwrap();
    assert_eq!(out, format!("{EXPECT}\n").into_bytes());
    assert!(inspector::decode("B", ROW.as_bytes(), valid.as_bytes(), &mut io::sink()).is_err());
    for bad in [
        ROW.replace("v4", "v3"),
        ROW.replace("imports", "unknown"),
        ROW.replace("\"module\":", "\"module\":\"A\",\"module\":"),
        ROW.replace("\"z\":", r#""\u007a":0,"z":"#),
        ROW.replace("}]}", "},{}]}"),
        ROW.replace("\"source_sha256\"", "\"unexpected\""),
    ] {
        assert!(
            inspector::decode("A", bad.as_bytes(), valid.as_bytes(), &mut io::sink()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn origin_requires_all_fields_and_a_closed_projection() {
    let bad = |data: &str| {
        assert!(inspector::decode("A", ROW.as_bytes(), data.as_bytes(), &mut io::sink()).is_err())
    };
    for key in [
        "module",
        "input_projection",
        "report_sha256",
        "producer_sources_sha256",
        "inspector_executable_sha256",
    ] {
        let mut a = origin();
        a.as_object_mut().unwrap().remove(key);
        bad(&a.to_string());
    }
    for (field, value) in [
        ("/module", "B"),
        ("/report_sha256", "a"),
        ("/producer_sources_sha256", &"B".repeat(64)),
        ("/inspector_executable_sha256", ""),
        ("/input_projection/module", "B"),
        ("/input_projection/schema", "unknown"),
        ("/input_projection/inputs/0/type", "Other.Seal"),
        ("/input_projection/inputs/0/name", ""),
        ("/input_projection/inputs/0/owner", "B"),
    ] {
        let mut a = origin();
        *a.pointer_mut(field).unwrap() = json!(value);
        bad(&a.to_string());
    }
    let mut a = origin();
    let items = a["input_projection"]["inputs"].as_array_mut().unwrap();
    items.push(items[0].clone());
    bad(&a.to_string());
    bad(&origin()
        .to_string()
        .replace("\"owner\":", "\"owner\":\"A\",\"owner\":"));
}

#[test]
fn zip_requires_three_regular_unique_unencrypted_members() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("A.zip");
    let read = || inspector::stream(&path, "A", &mut io::sink());
    for keys in [
        &KEYS[..2],
        &["", ".extra", ".provenance.json"],
        &["", ".materials.zip", ".provenance.json", ".other"],
    ] {
        archive(d.path(), keys);
        assert!(read().is_err());
    }
    archive(d.path(), &KEYS);
    read().unwrap();
    // Mutate central records in a real ZIP. A second central reference to the
    // first file is invisible in the library's filename map.
    let bytes = fs::read(&path).unwrap();
    let end = bytes.len() - 22;
    let headers: Vec<_> = bytes
        .windows(4)
        .enumerate()
        .filter_map(|(i, w)| (w == b"PK\x01\x02").then_some(i))
        .collect();
    let mut duplicate = bytes.clone();
    let record = &bytes[headers[0]..headers[1]];
    let length = (end - headers[0] + record.len()) as u32;
    duplicate[end + 8] = 4;
    duplicate[end + 10] = 4;
    duplicate[end + 12..end + 16].copy_from_slice(&length.to_le_bytes());
    duplicate.splice(end..end, record.iter().copied());
    assert_eq!(
        zip::ZipArchive::new(io::Cursor::new(&duplicate))
            .unwrap()
            .len(),
        3
    );
    let mut hidden = duplicate.clone();
    let n = hidden.len();
    hidden[n - 14] = 3;
    hidden[n - 12] = 3;
    fs::write(&path, hidden).unwrap();
    let hidden_rejected = read().is_err();
    let mut dos = bytes.clone();
    dos[headers[1] + 5] = 0;
    dos[headers[1] + 41] = 0xa1;
    fs::write(&path, dos).unwrap();
    let dos_rejected = read().is_err();
    assert_eq!((hidden_rejected, dos_rejected), (true, true));
    fs::write(&path, duplicate).unwrap();
    assert!(read().is_err());
    for offset in [headers[1] + 8, headers[1] + 41] {
        let mut invalid = bytes.clone();
        invalid[offset] = if offset == headers[1] + 8 { 1 } else { 0xa1 };
        fs::write(&path, invalid).unwrap();
        assert!(read().is_err());
    }
    fs::write(&path, bytes).unwrap();
    read().unwrap();
}

#[test]
fn unsupported_source_codec_cannot_enter_the_reader() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("source.toml");
    let good = r#"[tools."http:trureturing-lean-report"]
version="0.1.0-alpha.1"
bin_path="tools/lean-inspector"
platforms.linux-arm64.checksum="sha256:3cd04fce82e39ebd6cf18726b31381bb13596a5a6bc3edf7f365ac4a38367080"
"#;
    for part in [
        "0.1.0-alpha.1",
        "tools/lean-inspector",
        "linux-arm64",
        "3cd04fce",
    ] {
        fs::write(&path, good.replace(part, "unknown")).unwrap();
        assert!(downloads::wire(&path).is_err());
    }
    fs::write(&path, good).unwrap();
    downloads::wire(&path).unwrap();
}

#[test]
fn invalid_or_out_of_order_rows_stop_before_spawn() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let inventory = d.join("names");
    for (names, reuse) in [
        (json!([]), json!([])),
        (json!(["A", "A"]), json!([])),
        (json!(["B", "A"]), json!([])),
        (json!(["A/../B"]), json!([])),
        (json!(["A"]), json!(["Z"])),
        (json!(["A", "B"]), json!(["A", "A"])),
        (json!(["B"]), json!(["A"])),
        (json!({"A":"A.lean"}), json!([])),
    ] {
        fs::write(&inventory, names.to_string()).unwrap();
        fs::write(d.join("reuse.json"), reuse.to_string()).unwrap();
        assert!(
            handoff::assemble(d, &d.join("out"), d, &inventory, d, |_, _, _| panic!(
                "must not start Lean"
            ))
            .is_err()
        );
    }
}

#[test]
fn cold_partial_zero_and_full_reuse_stream_only_the_changed_rows() -> Result<()> {
    for (names, reuse, changed) in [
        (json!(["A"]), None, true),
        (json!(["A"]), Some(json!([])), true),
        (json!(["A", "B"]), Some(json!(["B"])), true),
        (json!(["A", "B"]), Some(json!(["B", "A"])), false),
    ] {
        let dir = tempfile::tempdir()?;
        let d = dir.path();
        let out = d.join("out");
        fs::write(d.join("names"), names.to_string())?;
        if let Some(wanted) = &reuse {
            fs::write(d.join("reuse.json"), wanted.to_string())?;
        }
        if changed {
            archive(d, &KEYS);
        }
        let exe = d.join("deposit");
        handoff::assemble(
            &exe,
            &out,
            d,
            &d.join("names"),
            d,
            |program, [mode, path, prior], feed| {
                assert_eq!(program, exe);
                assert_eq!(mode, Path::new("assemble-publication-report"));
                assert_eq!(prior, d.join(RAW));
                assert_ne!(path, out);
                let mut stream = Vec::new();
                feed(&mut stream)?;
                let text = String::from_utf8(stream)?;
                let (header, rows) = text.split_once('\n').unwrap();
                let plan: Value = serde_json::from_str(header)?;
                assert_eq!(plan["modules"], names);
                assert_eq!(
                    plan["reuse"],
                    if !changed {
                        json!(["A", "B"])
                    } else {
                        reuse.unwrap_or(json!([]))
                    }
                );
                assert_eq!(
                    rows,
                    if changed {
                        format!("{EXPECT}\n")
                    } else {
                        String::new()
                    }
                );
                fs::write(path, b"ok")?;
                Ok(true)
            },
        )?;
        assert_eq!(fs::read(out)?, b"ok");
    }
    Ok(())
}

#[test]
fn missing_rows_broken_pipe_and_failed_child_leave_no_output_and_allow_retry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let d = dir.path();
    let out = d.join("out");
    fs::write(d.join("names"), br#"["A"]"#)?;
    struct Broken(bool);
    impl Write for Broken {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.0 {
                return Ok(bytes.len());
            }
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    for mode in [
        "missing",
        "pipe",
        "flush",
        "exit",
        "no-file",
        "no-feed",
        "ok",
        "already-present",
    ] {
        if mode == "pipe" {
            archive(d, &KEYS);
        }
        let result = handoff::assemble(d, &out, d, &d.join("names"), d, |_, [_, path, _], feed| {
            if mode == "pipe" {
                feed(&mut Broken(false))?;
            } else if mode == "flush" {
                feed(&mut Broken(true))?;
            }
            if mode != "no-feed" {
                feed(&mut io::sink())?;
            }
            if mode != "no-file" {
                fs::write(path, mode)?;
            }
            Ok(mode != "exit")
        });
        assert_eq!(result.is_ok(), mode == "ok");
        if matches!(mode, "ok" | "already-present") {
            assert_eq!(fs::read(&out)?, b"ok");
        } else {
            assert!(!out.exists());
        }
    }
    assert!(!assembly::finished(false, true, true));
    Ok(())
}
