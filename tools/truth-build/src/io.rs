use super::{advance, first, Step::*};
use std::env;

use std::io;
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

// verus-boundary 3e45235e822e9f64963b52e54849fb97654fa2582f68ce5409dd8f06e27a581f Read driver inputs and child results for first and advance. Forward the job output handle only to the issuer.
pub fn run() -> io::Result<i32> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [temp, assets, issuer, producer] = args.as_slice() else {
        return Err(io::Error::other("expected publisher arguments"));
    };
    let temp = Path::new(temp);
    let output = env::var_os("GITHUB_OUTPUT");
    env::remove_var("GITHUB_OUTPUT");
    let selected = |key: &str| {
        env::var_os(key)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let mut step = first(
        selected("TRUTH_RELEASE_NATIVE_CLOSURE").is_some_and(|p| p.is_file()),
        selected("TRUTH_RELEASE_HISTORY").is_some_and(|p| p.is_file()),
        selected("TRUTH_RELEASE_REPORT_MODULES").is_some_and(|p| p.is_file()),
        selected("TRUTH_RELEASE_BASE").is_some(),
    );
    if step == Exit(1) {
        eprintln!("Missing or invalid Report assembler, Truth reader, inventory or base path");
    }
    loop {
        let (status, ready) = match step {
            Report => (
                code(
                    Command::new(
                        env::var_os("TRUTH_RELEASE_HISTORY")
                            .ok_or_else(|| io::Error::other("missing Truth reader"))?,
                    )
                    .arg("assemble")
                    .arg(temp.join("raw-lean-report.json"))
                    .status()?,
                ),
                true,
            ),
            Profile => (0, Path::new(PROFILE).is_file()),
            Clean => {
                let result = Command::new("git")
                    .args([
                        "--no-optional-locks",
                        "status",
                        "--porcelain=v1",
                        "--untracked-files=all",
                        "--ignored=matching",
                        "--",
                    ])
                    .args(INPUTS)
                    .stderr(Stdio::inherit())
                    .output()?;
                (code(result.status), result.stdout.is_empty())
            }
            Make => (
                code(Command::new("make").arg("scribe-release").status()?),
                true,
            ),
            Issue => {
                let mut command = Command::new(issuer);
                if let Some(path) = &output {
                    command.env("GITHUB_OUTPUT", path);
                }
                (
                    code(command.arg(temp).arg(producer).arg(assets).status()?),
                    true,
                )
            }
            Exit(rc) => return Ok(rc),
        };
        if status == 0 && !ready {
            if step == Profile {
                eprintln!("Missing Scribe profile: {PROFILE}");
            } else {
                eprintln!("Modified Scribe inputs in source checkout");
            }
        }
        step = advance(step, status, ready);
    }
}
