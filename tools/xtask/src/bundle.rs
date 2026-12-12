pub mod macos;
mod linux;
#[cfg(windows)]
mod windows;

use anyhow::{Result, bail};
use crate::process::{execute, read};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn scripts(platform: &str) -> PathBuf {
    root().join("scripts").join(platform)
}

struct Bundle<'a> {
    binary: &'a Path,
    output: &'a Path,
    resources: &'a Path,
    version: semver::Version,
}

pub fn run(args: &[OsString]) -> Result<()> {
    let [platform, binary, output, resources, extra @ ..] = args else {
        bail!(
            "Usage: xtask bundle <macos|linux|windows> <executable> <output> <resources> [app destination | mpv directory mingw bin [msix]]"
        )
    };
    let resources = Path::new(resources);
    let version = fs::read_to_string(resources.join("release-version"))?;
    let bundle = Bundle {
        binary: Path::new(binary),
        output: Path::new(output),
        resources,
        version: version.trim().parse()?,
    };
    match (platform.to_str(), extra) {
        (Some("macos"), []) => macos::bundle(bundle, None),
        (Some("macos"), [app]) => macos::bundle(bundle, Some(Path::new(app))),
        (Some("linux"), []) => linux::bundle(bundle),
        #[cfg(windows)]
        (Some("windows"), [mpv, mingw, rest @ ..]) if rest.len() <= 1 => {
            windows::bundle(bundle, Path::new(mpv), Path::new(mingw), rest.first().map(Path::new))
        }
        _ => bail!("Unsupported bundle platform or arguments"),
    }
}
