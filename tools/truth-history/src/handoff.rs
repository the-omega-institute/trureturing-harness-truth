//! Pass the checked plan, then only changed rows, to Lean deposit.
use crate::{
    assembly::{self, Row},
    inspector,
    network::Result,
    report,
};
use std::{
    env, fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

type Feed<'a> = dyn FnMut(&mut dyn Write) -> Result<()> + 'a;

// verus-boundary 2575728e9c696ff25a122449dfe4aa9f11263a82f8ffb0b1f22650356dd848df Launch the selected program with a single stdin pipe. Close and reap on either encoder failure or child exit.
fn invoke(program: &Path, args: [&Path; 3], feed: &mut Feed<'_>) -> Result<bool> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .spawn()?;
    let sent = match child.stdin.take() {
        Some(stdin) => {
            let mut stream = BufWriter::new(stdin);
            feed(&mut stream)
        }
        None => Err("missing assembler stdin".into()),
    };
    let status = child.wait()?;
    sent?;
    Ok(status.success())
}

// verus-boundary 9a8b91fbaf1f2a6414cdb2b14d99924a7d987a8671795567f8ce612103903a00 Decode the ordered file inventories, project each comparison into next, and supply the checked plan and changed rows to the process boundary.
pub fn assemble(
    program: &Path,
    destination: &Path,
    base: &Path,
    inventory: &Path,
    modules: &Path,
    run: impl FnOnce(&Path, [&Path; 3], &mut Feed<'_>) -> Result<bool>,
) -> Result<()> {
    let names: Vec<String> = serde_json::from_slice(&fs::read(inventory)?)?;
    let file = base.join("reuse.json");
    let mut reuse: Vec<String> = if file.try_exists()? {
        serde_json::from_slice(&fs::read(file)?)?
    } else {
        Vec::new()
    };
    reuse.sort_unstable();
    let mut changed = Vec::new();
    let mut used = 0;
    let mut last = None;
    for name in &names {
        let cursor = reuse.get(used);
        match assembly::next(
            report::module_name(name.as_bytes()),
            last.is_none_or(|prev| prev < name),
            cursor == Some(name),
            cursor.is_some_and(|m| m < name),
        ) {
            Row::Reject => return Err("invalid Report inventory or reuse selection".into()),
            Row::Reuse => used += 1,
            Row::Changed => changed.push(name),
        }
        last = Some(name);
    }
    if !assembly::plan(names.len(), used, reuse.len()) {
        return Err("empty inventory or unexpected reused module".into());
    }
    let prior = base.join("raw-lean-report.json");
    let temp = tempfile::tempdir_in(destination.parent().ok_or("no destination parent")?)?;
    let output = temp.path().join("raw-lean-report.json");
    let mut sent = false;
    let command = [Path::new("assemble-publication-report"), &output, &prior];
    let success = run(program, command, &mut |sink| {
        sink.write_all(b"{\"modules\":")?;
        serde_json::to_writer(&mut *sink, &names)?;
        sink.write_all(b",\"reuse\":")?;
        serde_json::to_writer(&mut *sink, &reuse)?;
        sink.write_all(b"}\n")?;
        for name in &changed {
            inspector::stream(&modules.join(format!("{name}.zip")), name, sink)?;
        }
        sink.flush()?;
        sent = true;
        Ok(())
    })?;
    if !assembly::finished(
        sent,
        success,
        output.metadata().is_ok_and(|m| m.is_file() && m.len() > 0),
    ) {
        return Err("Lean report assembly failed".into());
    }
    fs::hard_link(output, destination)?;
    Ok(())
}

// verus-boundary fed9d06718dc4bf58079c61209cf2f441f6c1f45746713ce69cd997d6def1dec The generation checkout owns both the source codec pin and the Inspector module location. The workflow selects absolute tools and data paths.
pub fn run(args: &[String]) -> Result<()> {
    let [destination] = args else {
        return Err("expected assemble DESTINATION".into());
    };
    let selected = |key: &str| -> Result<PathBuf> {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| format!("missing absolute {key}").into())
    };
    crate::downloads::wire(Path::new(".config/mise/conf.d/lean-inspector.toml"))?;
    assemble(
        &selected("TRUTH_RELEASE_NATIVE_CLOSURE")?,
        Path::new(destination),
        &selected("TRUTH_RELEASE_BASE")?,
        &selected("TRUTH_RELEASE_REPORT_MODULES")?,
        Path::new(".lake/build/lean-inspector/modules"),
        invoke,
    )
}
