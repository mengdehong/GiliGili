mod checks;
mod mobile;
mod scope;
mod version;

use anyhow::{Context, Result, bail, ensure};
use std::{env, process::Command};

fn run(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("Could not start {:?}", command.get_program()))?;
    ensure!(status.success(), "{:?} failed ({status})", command.get_program());
    Ok(())
}

fn output(command: &mut Command) -> Result<Vec<u8>> {
    let result = command
        .output()
        .with_context(|| format!("Could not start {:?}", command.get_program()))?;
    ensure!(
        result.status.success(),
        "{:?} failed ({})",
        command.get_program(),
        result.status
    );
    Ok(result.stdout)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["scope"] => scope::print(),
        ["version"] => version::print(),
        ["preview-version", version] => version::preview(version),
        ["pre-push"] => checks::pre_push(),
        [group @ ("desktop" | "mobile"), mode @ ("fmt" | "clippy")] => checks::check(group, mode, None),
        ["mobile", args @ ..] => mobile::run(args),
        _ => bail!(
            "Usage: scripts/ci scope | version | preview-version VERSION | {{desktop|mobile}} {{fmt|clippy}} | pre-push"
        ),
    }
}
