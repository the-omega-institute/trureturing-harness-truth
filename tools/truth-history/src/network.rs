use serde_json::Value;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{io, thread};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub struct Reply {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub trait Transport: Sync {
    fn read(&self, program: &str, argv: &[&str], timeout: Duration) -> Result<Reply>;
    fn pause(&self, seconds: u64);
}

pub struct System;

// verus-boundary a02cf491156dfe3304b6e49703a0a0857cf8bd526896e77b7ef307c5fd600ae5 Drain the child output pipe into a byte buffer.
fn capture(mut pipe: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}

// verus-boundary f9b73282034e8883d19f1df4f44a4b400a9237b5259fdcaa5c84060de0b491c7 Spawn the command with closed stdin, drain both pipes and wait or kill it against an OS deadline.
pub fn execute(command: &mut Command, timeout: Duration) -> Result<Reply> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let start = Instant::now();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    thread::scope(|scope| {
        let out = scope.spawn(move || capture(stdout));
        let err = scope.spawn(move || capture(stderr));
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(25)),
                result => {
                    let _ = child.kill();
                    child.wait()?;
                    result?;
                    return Err(
                        format!("{} timed out", command.get_program().to_string_lossy()).into(),
                    );
                }
            }
        };
        Ok(Reply {
            code: status.code(),
            stdout: out.join().unwrap()?,
            stderr: err.join().unwrap()?,
        })
    })
}

impl Transport for System {
    // verus-boundary 371e93f1651b77955b85cb81bc6faf214cd1eeab4e596e83aaacde85cf714b3b Construct the requested OS command for the shared process transport.
    fn read(&self, program: &str, argv: &[&str], timeout: Duration) -> Result<Reply> {
        execute(Command::new(program).args(argv), timeout)
    }
    // verus-boundary 75d663b10d3450c455268e7c9fc142f8473489d8a6f39a973d4e09902a3be69a Wait for the selected retry delay on the OS clock.
    fn pause(&self, seconds: u64) {
        thread::sleep(Duration::from_secs(seconds))
    }
}

// verus-boundary cc0bb7245e91f2b9aacd762fbdff75a01a50ea27b0c246a18465cd116005616e Separate the raw HTTP header from the GitHub response body.
fn split(bytes: &[u8]) -> Result<(&str, &[u8])> {
    if !bytes.starts_with(b"HTTP/") {
        return Ok(("", bytes));
    }
    for sep in [b"\r\n\r\n".as_slice(), b"\n\n"] {
        if let Some(i) = bytes.windows(sep.len()).position(|window| window == sep) {
            return Ok((std::str::from_utf8(&bytes[..i])?, &bytes[i + sep.len()..]));
        }
    }
    Err("invalid GitHub response headers".into())
}

// verus-boundary 311c7d07a9a2e4a8aef230abddc588bf36e88b802cc5896296eadcbd584dbf32 Read a case-insensitive field from the GitHub response headers.
fn field<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    headers
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim())
}

// Only idempotent reads are retried. REST and GraphQL report limits differently.
// verus-boundary 2da31b29a8416ca0f71560ceccf8eddd5fe5a4f8b315243c2cd711f426936d3a Decode the response bytes returned by the GitHub transport.
pub fn github(io: &impl Transport, argv: &[&str]) -> Result<Value> {
    let bytes = request(io, argv, false)?.ok_or("missing GitHub response")?;
    Ok(serde_json::from_slice(&bytes)?)
}

// Publication decisions require an object with unambiguous fields, including each asset.
// verus-boundary 87e8802a9b500e345140fa082296c3a505e16bd18c37ecae5d20661a77412e08 Read raw GitHub JSON and reject duplicate keys before Serde materializes an object.
pub fn github_object(io: &impl Transport, argv: &[&str]) -> Result<Value> {
    let bytes = request(io, argv, false)?.ok_or("missing GitHub response")?;
    crate::canonical::checked_fields(&bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

// Only the exact Report release lookup treats a not-yet-created release as absent.
// The opaque responses include Actions ZIPs and pinned Report indexes.
// verus-boundary 6da8be167af8694b91e52c81678f710f416bf3592dc09b078f5649610fd6c2f4 Execute read-only API calls, extract response status and retry headers, and read clocks for retry and throttled.
pub fn request(io: &impl Transport, argv: &[&str], optional: bool) -> Result<Option<Vec<u8>>> {
    let started = Instant::now();
    for attempt in 0..4 {
        let reply = io.read("gh", argv, Duration::from_secs(120))?;
        let (headers, body) = split(&reply.stdout)?;
        let error = String::from_utf8_lossy(&reply.stderr);
        let status = headers
            .split_whitespace()
            .nth(1)
            .or_else(|| error.split_once("HTTP ").and_then(|(_, s)| s.get(..3)));
        if optional && reply.code != Some(0) && status == Some("404") {
            return Ok(None);
        }
        let mut graphql_limit = false;
        if reply.code == Some(0) || (argv.starts_with(&["api", "graphql"]) && status == Some("200"))
        {
            if !argv.starts_with(&["api", "graphql"]) {
                return Ok(Some(body.to_vec()));
            }
            let data: Value = serde_json::from_slice(body)?;
            if let Some(errors) = data["errors"].as_array().filter(|v| !v.is_empty()) {
                graphql_limit = errors.iter().any(|e| {
                    e["type"] == "RATE_LIMITED"
                        || e["message"]
                            .as_str()
                            .is_some_and(|m| m.to_ascii_lowercase().contains("rate limit"))
                });
                if !graphql_limit {
                    return Err("GitHub rejected release history query".into());
                }
            }
            if reply.code == Some(0) && !graphql_limit {
                return Ok(Some(body.to_vec()));
            }
        }
        let exhausted = field(headers, "x-ratelimit-remaining") == Some("0");
        let after = field(headers, "retry-after");
        let limited = super::throttled(
            graphql_limit,
            status == Some("429"),
            status == Some("403"),
            exhausted,
            after.is_some(),
            error.to_ascii_lowercase().contains("rate limit"),
        );
        let mut delay = after
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(60 << attempt)
            .max(1);
        if exhausted {
            if let Some(reset) =
                field(headers, "x-ratelimit-reset").and_then(|v| v.parse::<u64>().ok())
            {
                let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
                delay = delay.max(reset.saturating_add(1).saturating_sub(now));
            }
        }
        let remaining = (65 * 60u64).saturating_sub(started.elapsed().as_secs());
        if !super::retry(limited, attempt, delay, remaining) {
            return Err(format!(
                "GitHub read failed (HTTP {}, attempt {})",
                status.unwrap_or("unknown"),
                attempt + 1
            )
            .into());
        }
        eprintln!("GitHub read rate limited, waiting {delay}s");
        io.pause(delay);
    }
    Err("GitHub read retry budget exhausted".into())
}
