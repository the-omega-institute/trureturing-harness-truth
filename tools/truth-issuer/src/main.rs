#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
mod documents;
mod index;
mod issuer;
mod policy;
mod protocol;
mod report;
mod source;
#[cfg(test)]
mod tests;
mod topology;
#[cfg(not(verus_keep_ghost))]
use adapters::*;
#[cfg(not(verus_keep_ghost))]
mod adapters {
    use super::*;
    pub(super) use protocol::*;
    pub(super) use serde::{Deserialize, Serialize};
    pub(super) use serde_json::{json, Value};
    pub(super) use sha2::{Digest, Sha256};
    pub(super) use std::fs::{self, File};
    pub(super) use std::io::{Read, Write};
    pub(super) use std::path::{Path, PathBuf};
    pub(super) use std::process::{Command, Stdio};

    pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    // verus-boundary cfd2cfb912b347c228415d835e6c4c77476fa9de61be99fd08f81400751371f3 Map an unsuccessful protocol observation to a Rust error.
    pub(super) fn ensure(ok: bool, message: &str) -> Result<()> {
        if !ok {
            return Err(message.to_owned().into());
        }
        Ok(())
    }
    // verus-boundary 36a7a2adbdf10f953ccd642740df9361dd5d95989f160415a7bc724a2b53941d Call the SHA-256 implementation on the supplied bytes.
    pub(super) fn hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }
    // verus-boundary 5c42319945bf7ee220b2b90c021a1ddd78b34330512efad28527e8cd826c2394 Format the measured digest with the wire prefix.
    pub(super) fn digest(bytes: &[u8]) -> String {
        format!("sha256:{}", hex(bytes))
    }
    // verus-boundary 05086315c3ebc189847cc2e164b683efe6ab5c88560af131debf03f74456788b Decode OS arguments and the selected executable paths.
    pub(super) fn run() -> Result<()> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let [tmp, producer] = args.as_slice() else {
            return Err("expected temporary directory and producer commit".into());
        };
        let writer = PathBuf::from(
            std::env::var_os("TRUTH_RELEASE_NATIVE_EXPORTER").ok_or("missing exporter")?,
        );
        let reader = PathBuf::from(
            std::env::var_os("TRUTH_RELEASE_NATIVE_CLOSURE")
                .ok_or("missing Lean closure reader")?,
        );
        issuer::run(
            Path::new(tmp),
            producer.to_str().ok_or("invalid producer")?,
            &writer,
            &reader,
        )
    }
}
#[cfg(not(verus_keep_ghost))]
// verus-boundary c2f17badf68a080a728135600d2194b7815a1a17e4a9764a94670cabc7db0f76 Translate errors to process status and stderr.
fn main() {
    if let Err(e) = run() {
        eprintln!("TRUTH_RELEASE_INVALID {e}");
        std::process::exit(2);
    }
}
