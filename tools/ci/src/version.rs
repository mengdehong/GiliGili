use crate::output;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, process::Command};

fn metadata() -> Result<Value> {
    let bytes =
        output(Command::new("cargo").args(["metadata", "--format-version=1", "--no-deps", "--locked"]))?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn current(packages: &[Value]) -> Result<&str> {
    packages
        .iter()
        .find(|p| p["name"] == "giligili")
        .and_then(|p| p["version"].as_str())
        .context("Missing giligili version")
}

pub fn print() -> Result<()> {
    let metadata = metadata()?;
    println!(
        "{}",
        current(metadata["packages"].as_array().context("Missing workspace packages")?)?
    );
    Ok(())
}

fn update(
    packages: &[Value],
    version: &str,
    source: &str,
    mut lock: String,
) -> Result<(String, String)> {
    let current = current(packages)?;
    let (base, patch) = current.rsplit_once('.').context("Invalid workspace version")?;
    let next = patch
        .parse::<u64>()?
        .checked_add(1)
        .context("Patch number out of range")?;
    ensure!(
        version
            .strip_prefix(&format!("{base}.{next}-preview."))
            .is_some_and(|n| !n.is_empty()
                && !n.starts_with('0')
                && n.bytes().all(|b| b.is_ascii_digit())),
        "Invalid preview version {version} for {current}"
    );
    let field = format!(r#"version = "{current}""#);
    let updated = format!(r#"version = "{version}""#);
    ensure!(source.matches(&field).count() == 1, "Cannot locate workspace version");
    let eol = if lock.contains("\r\n") { "\r\n" } else { "\n" };
    for package in packages.iter().filter(|p| p["version"] == current) {
        let name = package["name"].as_str().context("Missing package name")?;
        let entry = format!("[[package]]{eol}name = \"{name}\"{eol}");
        let key = format!("{entry}{field}{eol}");
        ensure!(
            lock.matches(&key).count() == 1 && !lock.contains(&format!("{key}source =")),
            "Ambiguous local lock entry for {name}"
        );
        lock = lock.replace(&key, &format!("{entry}{updated}{eol}"));
    }
    Ok((source.replace(&field, &updated), lock))
}

pub fn preview(version: &str) -> Result<()> {
    let metadata = metadata()?;
    let (manifest, lock) = update(
        metadata["packages"].as_array().context("Missing workspace packages")?,
        version,
        &fs::read_to_string("Cargo.toml")?,
        fs::read_to_string("Cargo.lock")?,
    )?;
    fs::write("Cargo.toml", manifest)?;
    fs::write("Cargo.lock", lock)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn previews_only_advance_matching_workspace_packages() -> Result<()> {
        let packages = [
            json!({"name":"giligili", "version":"1.0.9"}),
            json!({"name":"helper", "version":"1.0.9"}),
            json!({"name":"vendor", "version":"0.0.2"}),
        ];
        let manifest = "version = \"1.0.9\"";
        let lock = "[[package]]\nname = \"giligili\"\nversion = \"1.0.9\"\n[[package]]\nname = \"helper\"\nversion = \"1.0.9\"\n[[package]]\nname = \"vendor\"\nversion = \"0.0.2\"\n";
        let version = "1.0.10-preview.12";
        let (next, updated) = update(&packages, version, manifest, lock.to_owned())?;
        assert_eq!(next, manifest.replace("1.0.9", version));
        assert_eq!(updated, lock.replace("1.0.9", version));
        let windows = lock.replace('\n', "\r\n");
        assert_eq!(
            update(&packages, version, manifest, windows.clone())?.1,
            windows.replace("1.0.9", version)
        );
        for invalid in [
            "1.0.9-preview.1",
            "1.0.10-preview.00",
            "1.0.10-preview.01",
            "1.0.10-preview.1-b",
        ] {
            assert!(update(&packages, invalid, manifest, lock.to_owned()).is_err());
        }
        assert!(update(&packages, version, manifest, format!("{lock}{lock}")).is_err());
        Ok(())
    }
}
