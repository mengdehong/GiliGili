use super::{ARCH_BINARY, digest, execute, field, fields, read};
use anyhow::{Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Update {
    name: &'static str,
    checkout: PathBuf,
    version: String,
    recipe: String,
    info: String,
}

impl Update {
    fn push(self) -> Result<()> {
        fs::write(self.checkout.join("PKGBUILD"), self.recipe)?;
        fs::write(self.checkout.join(".SRCINFO"), self.info)?;
        let git = || {
            let mut cmd = Command::new("git");
            cmd.current_dir(&self.checkout);
            cmd
        };
        execute(git().args(["add", "--", "PKGBUILD", ".SRCINFO"]))?;
        execute(
            git()
                .args([
                    "-c",
                    "user.name=github-actions[bot]",
                    "-c",
                    "user.email=41898282+github-actions[bot]@users.noreply.github.com",
                    "commit",
                    "-m",
                ])
                .arg(format!("Update {} to {}", self.name, self.version)),
        )?;
        execute(git().args(["push", "origin", "HEAD:refs/heads/master"]))?;
        let remote = read(git().args(["ls-remote", "--exit-code", "origin", "refs/heads/master"]))?;
        let head = read(git().args(["rev-parse", "HEAD"]))?;
        ensure!(
            remote.split_whitespace().next() == Some(head.trim()),
            "{} remote does not match pushed commit",
            self.name
        );
        Ok(())
    }
}

fn version(info: &str) -> Result<String> {
    let epoch = if fields(info, "epoch").next().is_some() {
        format!("{}:", field(info, "epoch")?)
    } else {
        String::new()
    };
    Ok(format!("{epoch}{}-{}", field(info, "pkgver")?, field(info, "pkgrel")?))
}

fn unpack(path: &Path) -> Result<(String, String)> {
    let names = read(Command::new("tar").arg("-tzf").arg(path))?;
    let mut names: Vec<_> = names.lines().collect();
    names.sort_unstable();
    ensure!(names == [".SRCINFO", "PKGBUILD"], "Unexpected AUR archive entries");
    let extract = |name: &str| read(Command::new("tar").arg("-xOzf").arg(path).arg(name));
    Ok((extract("PKGBUILD")?, extract(".SRCINFO")?))
}

fn validate(info: &str, name: &str, url: &str, commit: &str, tag: &str, checksum: &str) -> Result<()> {
    ensure!(
        field(info, "pkgbase")? == name
            && field(info, "pkgname")? == name
            && Some(field(info, "pkgver")?) == tag.strip_prefix('v'),
        "Unexpected package name or version for {name}"
    );
    let source = field(info, "source")?;
    if name == "giligili" {
        ensure!(
            source == format!("giligili::git+{url}.git#commit={commit}"),
            "Unexpected release commit"
        );
    } else {
        ensure!(
            source.ends_with(&format!("::{url}/releases/download/{tag}/{ARCH_BINARY}"))
                && field(info, "sha256sums")? == checksum,
            "Binary does not match published package"
        );
    }
    Ok(())
}

pub(super) fn run(url: &str, commit: &str, assets: &Path, tag: &str, dry_run: bool) -> Result<()> {
    ensure!(
        tag.strip_prefix('v')
            .and_then(|s| s.parse::<semver::Version>().ok())
            .is_some_and(|v| v.pre.is_empty() && v.build.is_empty()),
        "Expected a stable release tag"
    );
    let checksum = digest(&assets.join(ARCH_BINARY))?;
    let stage = tempfile::tempdir()?;
    let mut updates = Vec::new();
    for name in ["giligili", "giligili-bin"] {
        let (recipe, info) = unpack(&assets.join(format!("{name}-aur.tar.gz")))?;
        validate(&info, name, url, commit, tag, &checksum)?;
        let prefix = if dry_run {
            "https://aur.archlinux.org"
        } else {
            "ssh://aur@aur.archlinux.org"
        };
        let checkout = stage.path().join(name);
        execute(
            Command::new("git")
                .args(["clone", "--quiet", "--branch", "master", "--single-branch"])
                .arg(format!("{prefix}/{name}.git"))
                .arg(&checkout),
        )?;
        let existing = fs::read_to_string(checkout.join(".SRCINFO"))?;
        let current = version(&existing)?;
        let incoming = version(&info)?;
        let comparison = read(Command::new("vercmp").args([&current, &incoming]))?
            .trim()
            .parse::<i32>()?;
        if comparison > 0 {
            println!("Keeping newer {name} {current}");
        } else if comparison == 0 {
            ensure!(
                info == existing && recipe == fs::read_to_string(checkout.join("PKGBUILD"))?,
                "{name} {incoming} already exists with different packaging"
            );
            println!("{name} {incoming} already published");
        } else {
            println!("{name} can update from {current} to {incoming}");
            updates.push(Update { name, checkout, version: incoming, recipe, info });
        }
    }
    if !dry_run {
        for update in updates {
            update.push()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_metadata_requires_exact_binary_source_and_checksum() -> Result<()> {
        let info = format!(
            "pkgbase = giligili-bin\n pkgver = 1.2.3\n pkgrel = 2\n epoch = 1\n source = file::https://example.org/releases/download/v1.2.3/{ARCH_BINARY}\n sha256sums = abc\npkgname = giligili-bin"
        );
        assert_eq!(version(&info)?, "1:1.2.3-2");
        let check = |url, checksum| validate(&info, "giligili-bin", url, "", "v1.2.3", checksum);
        check("https://example.org", "abc")?;
        assert!(check("https://example.org", "def").is_err());
        assert!(check("https://other.org", "abc").is_err());
        Ok(())
    }
}
