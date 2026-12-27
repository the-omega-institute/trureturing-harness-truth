#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
mod documents;
mod index;
mod issuer;
#[cfg(not(verus_keep_ghost))]
mod package;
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
    pub(super) struct Measured<R>(pub R, pub Sha256);
    impl<R: Read> Read for Measured<R> {
        // verus-boundary 6ac110d69baa9fe2378bc3ba14874f00228e854a029cbe34a36176eefcf052b8 Feed only bytes returned by the reader to SHA-256.
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(buf)?;
            self.1.update(&buf[..n]);
            Ok(n)
        }
    }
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
    // verus-boundary 21bf74728e36b74b14a0ed31bfe54d163ccf25cf4893b194487b17d1c885ab81 Decode OS arguments and the selected executable paths.
    pub(super) fn run() -> Result<()> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let [tmp, producer, assets] = args.as_slice() else {
            return Err(
                "expected temporary directory, producer commit and assets directory".into(),
            );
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
            Path::new(assets),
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
