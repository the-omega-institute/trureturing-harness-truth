use super::{advance, first, Step::*};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

const PROFILE: &str = ".config/mise/conf.d/scribe.toml";
const INPUTS: &[&str] = &[
    PROFILE,
    "Golden/Projection",
    "global.json",
    "Directory.Build.props",
    "Directory.Build.targets",
    "Directory.Packages.props",
    "NuGet.Config",
    "NuGet.config",
];

// verus-boundary b08e08e6ae6e8791801b66fe13713a913c89caa8dd69d19e6d9b1e6976355b4b Translate the Unix process termination status to a shell exit code.
fn code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(1))
}

// verus-boundary d02965da264f6bfdde773c43509a011d99265dacbcffbce7f44b2bcbfc9a444a Read a subprocess status and its unmodified stdout with inherited diagnostics.
fn capture(command: &mut Command) -> io::Result<(i32, Vec<u8>)> {
    let result = command.stderr(Stdio::inherit()).output()?;
    Ok((code(result.status), result.stdout))
}

// verus-boundary b95de8c8652fa824de13cbd073bb5707e6b9d98cda77c23ff27e397f67555c53 Supply bytes on Git stdin and collect the completion status and stdout.
fn hash(input: &[u8]) -> io::Result<(i32, Vec<u8>)> {
    let mut child = Command::new("git")
        .args(["hash-object", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let sent = child.stdin.take().unwrap().write_all(input);
    let result = child.wait_with_output()?;
    if result.status.success() {
        sent?;
    }
    Ok((code(result.status), result.stdout))
}

// verus-boundary 6986edbb0d549f5844297fbc2e422734520dbf0f0afd4aa1956411363f65baa6 Perform the requested process and file I/O and return each observation to advance.
pub fn run() -> io::Result<i32> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [scripts, temp, ..] = args.as_slice() else {
        return Err(io::Error::other("expected publisher arguments"));
    };
    let scripts = Path::new(scripts);
    let temp = Path::new(temp);
    let receipt = temp.join("scribe-cache-result");
    let cache = env::var_os("TRUTH_RELEASE_SCRIBE_CACHE").unwrap_or_default();
    let output = env::var_os("GITHUB_OUTPUT").unwrap_or_default();
    for name in [
        "GITHUB_OUTPUT",
        "TRUTH_RELEASE_SCRIBE_INPUT",
        "TRUTH_RELEASE_SCRIBE_RECEIPT",
    ] {
        env::remove_var(name);
    }

    let mut step = first();
    loop {
        let mut profile = false;
        let (status, data) = match &step {
            Report => (
                code(
                    Command::new("python3")
                        .arg("-B")
                        .arg(scripts.join("report.py"))
                        .arg(temp.join("raw-lean-report.json"))
                        .status()?,
                ),
                Vec::new(),
            ),
            Profile => {
                profile = Path::new(PROFILE).is_file();
                (0, Vec::new())
            }
            Tree => capture(
                Command::new("git")
                    .args(["ls-tree", "HEAD", "--"])
                    .args(INPUTS),
            )?,
            Confirm(_) => capture(
                Command::new("git")
                    .args(["ls-tree", "--full-tree", "-z", "HEAD", "--"])
                    .args(INPUTS),
            )?,
            Status(_) => capture(
                Command::new("git")
                    .args([
                        "--no-optional-locks",
                        "status",
                        "--porcelain=v1",
                        "--untracked-files=all",
                        "--ignored=matching",
                        "--",
                    ])
                    .args(INPUTS),
            )?,
            Sdk(_) => capture(Command::new("dotnet").arg("--version"))?,
            Hash(input) => hash(input)?,
            Make(cached) => {
                let mut make = Command::new("make");
                if let Some(key) = cached {
                    make.env(
                        "TRUTH_RELEASE_SCRIBE_INPUT",
                        std::str::from_utf8(key).map_err(io::Error::other)?,
                    )
                    .env("TRUTH_RELEASE_SCRIBE_RECEIPT", &receipt);
                }
                (code(make.arg("scribe-release").status()?), Vec::new())
            }
            Issue(_) => (
                code(
                    Command::new("sh")
                        .arg(scripts.join("issue.sh"))
                        .args(&args)
                        .status()?,
                ),
                Vec::new(),
            ),
            Receipt => {
                let bytes = match fs::read(&receipt) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
                    result => result?,
                };
                io::stdout().write_all(&bytes)?;
                (0, bytes)
            }
            Export => {
                OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(&output)?
                    .write_all(b"scribe_cache_ready=true\n")?;
                (0, Vec::new())
            }
            Exit(rc) => return Ok(*rc),
        };
        let label = match step {
            Tree | Confirm(_) => "Git listing",
            Status(_) => "dirty checkout",
            Sdk(_) => "SDK version",
            Hash(_) => "Git object ID",
            _ => "source profile",
        };
        let missing = step == Profile;
        step = advance(
            step,
            status,
            data,
            profile,
            !cache.is_empty(),
            !output.is_empty(),
        );
        if status == 0 && step == Exit(1) {
            if missing {
                eprintln!("Missing Scribe profile: {PROFILE}");
            } else {
                eprintln!("Invalid Scribe cache input at {label}");
            }
        }
    }
}
