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

// verus-boundary 6b50a089e8d90ca95f3114b486c85e10e9a5f6a0c945000cc74ccc1fbe8f56a6 Run the requested command or file observation and pass each status and readiness observation to the verified driver.
pub fn run() -> io::Result<i32> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [scripts, temp, ..] = args.as_slice() else {
        return Err(io::Error::other("expected publisher arguments"));
    };
    let scripts = Path::new(scripts);
    let temp = Path::new(temp);
    env::remove_var("GITHUB_OUTPUT");
    let mut step = first();
    loop {
        let (status, ready) = match step {
            Report => (
                code(
                    Command::new("python3")
                        .arg("-B")
                        .arg(scripts.join("report.py"))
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
            Issue => (
                code(
                    Command::new("sh")
                        .arg(scripts.join("issue.sh"))
                        .args(&args)
                        .status()?,
                ),
                true,
            ),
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
