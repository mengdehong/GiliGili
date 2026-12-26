use crate::run;
use anyhow::{Context, Result, anyhow, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    thread,
};

fn fetch(root: &Path, entry: &str) -> Result<PathBuf> {
    let (digest, url) = entry.split_once(' ').context("Invalid mpv-apple.lock entry")?;
    ensure!(
        digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && url.starts_with("https://"),
        "Invalid Apple mpv dependency"
    );
    let dest = root.join(digest);
    if dest.is_dir() {
        return Ok(dest);
    }
    let temp = tempfile::tempdir_in(root)?;
    let archive = temp.path().join("library.zip");
    run(Command::new("curl")
        .args(["-fsSL", "--retry", "3", "--max-time", "240", url, "-o"])
        .arg(&archive))?;
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(&archive)?, &mut hash)?;
    ensure!(format!("{:x}", hash.finalize()) == digest, "Checksum mismatch for {url}");
    let extracted = temp.path().join("library");
    run(Command::new("unzip")
        .arg("-oq")
        .arg(archive)
        .args(["*ios-arm64*", "*tvos-arm64*", "-d"])
        .arg(&extracted))?;
    if let Err(error) = fs::rename(extracted, &dest)
        && !dest.is_dir()
    {
        return Err(error.into());
    }
    Ok(dest)
}

fn paths(directory: &Path, arch: &str) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(directory)? {
        let bundle = entry?.path();
        if bundle.extension().is_none_or(|ext| ext != "xcframework") {
            continue;
        }
        let slice = bundle.join(arch);
        for file in fs::read_dir(&slice).with_context(|| format!("Missing {}", slice.display()))? {
            let path = file?.path();
            match path.extension().and_then(|s| s.to_str()) {
                Some("framework") => {
                    paths.push(path.join(path.file_stem().context("Missing library name")?))
                }
                Some("a") => paths.push(path),
                _ => {}
            }
        }
    }
    ensure!(
        !paths.is_empty() && paths.iter().all(|path| path.is_file()),
        "Missing {arch} libraries in {}",
        directory.display()
    );
    paths.sort();
    Ok(paths)
}

pub fn libraries(root: &Path, arch: &str) -> Result<()> {
    ensure!(
        matches!(
            arch,
            "ios-arm64"
                | "tvos-arm64_arm64e"
                | "ios-arm64_x86_64-simulator"
                | "tvos-arm64_x86_64-simulator"
        ),
        "Unsupported Apple target {arch}"
    );
    fs::create_dir_all(root)?;
    let lock = fs::read_to_string("scripts/mobile/mpv-apple.lock")?;
    let entries: Vec<_> = lock.lines().collect();
    ensure!(!entries.is_empty(), "Empty mpv-apple.lock");
    for batch in entries.chunks(5) {
        thread::scope(|scope| -> Result<()> {
            let handles: Vec<_> = batch
                .iter()
                .map(|entry| scope.spawn(move || fetch(root, entry)))
                .collect();
            for handle in handles {
                let directory =
                    handle.join().map_err(|_| anyhow!("Apple dependency worker failed"))??;
                for path in paths(&directory, arch)? {
                    println!("{}", path.display());
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}
