use crate::{
    output,
    version::{Platform, ReleaseVersion},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
    process::Command,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Preview,
}

impl Channel {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "stable" => Ok(Self::Stable),
            "preview" => Ok(Self::Preview),
            _ => bail!("Unknown channel: {value}"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Preview => "preview",
        }
    }
}

pub struct PreviewPlan {
    pub version: ReleaseVersion,
    pub tag: String,
    pub prefix: String,
    pub unified: bool,
}

pub fn plan_preview(
    stable_tag: &str,
    target_base: Option<&str>,
    run_number: u64,
    previous_preview: u64,
) -> Result<PreviewPlan> {
    let stable_str = stable_tag
        .strip_prefix('v')
        .with_context(|| format!("Stable tag must start with v: {stable_tag}"))?;
    let stable = ReleaseVersion::parse(stable_str)?;
    ensure!(!stable.is_preview(), "Stable tag must not be a preview: {stable_tag}");
    ensure!(run_number > 0, "Run number must be positive");
    ensure!(
        run_number > previous_preview,
        "Run number {run_number} must exceed previous preview {previous_preview}"
    );

    let base = match target_base.map(str::trim).filter(|s| !s.is_empty()) {
        Some(target) => {
            let parsed = ReleaseVersion::parse(target.strip_prefix('v').unwrap_or(target))?;
            ensure!(!parsed.is_preview(), "Preview target base must be stable: {target}");
            if parsed > stable {
                parsed
            } else {
                ReleaseVersion {
                    major: stable.major,
                    minor: stable.minor,
                    patch: stable.patch.checked_add(1).context("Patch overflow")?,
                    preview: None,
                }
            }
        }
        None => ReleaseVersion {
            major: stable.major,
            minor: stable.minor,
            patch: stable.patch.checked_add(1).context("Patch overflow")?,
            preview: None,
        },
    };
    let version = ReleaseVersion {
        major: base.major,
        minor: base.minor,
        patch: base.patch,
        preview: Some(run_number),
    };
    let prefix = format!("v{}-preview.", base.short_version());
    let tag = format!("v{version}");
    let unified = version.is_unified();
    Ok(PreviewPlan { version, tag, prefix, unified })
}

fn package_key(platform: Platform, name: &str) -> Option<&'static str> {
    match platform {
        Platform::Desktop => match name {
            "giligili-linux-x64.AppImage" => Some("linux-x64-appimage"),
            "giligili-linux-arm64.AppImage" => Some("linux-arm64-appimage"),
            "giligili-linux-x64.flatpak" => Some("linux-x64-flatpak"),
            "giligili-arch-x64.pkg.tar.zst" => Some("arch-x64-pkg"),
            "giligili-macos-arm64.dmg" => Some("macos-arm64-dmg"),
            "giligili-macos-x64.dmg" => Some("macos-x64-dmg"),
            "giligili-windows-x64.exe" => Some("windows-x64-exe"),
            "giligili-windows-arm64.exe" => Some("windows-arm64-exe"),
            _ => None,
        },
        Platform::Android => match name {
            "giligili-android.apk" => Some("android-arm64-v8a-apk"),
            "giligili-android-tv.apk" => Some("android-tv-arm64-v8a-apk"),
            _ => None,
        },
        Platform::Ios => match name {
            "giligili-ios-arm64.app.zip" => Some("ios-arm64-app"),
            "giligili-ios-arm64.ipa" => Some("ios-arm64-ipa"),
            _ => None,
        },
        Platform::Tvos => match name {
            "giligili-tvos-arm64.app.zip" => Some("tvos-arm64-app"),
            "giligili-tvos-arm64.ipa" => Some("tvos-arm64-ipa"),
            _ => None,
        },
    }
}

const REQUIRED_DESKTOP_KEYS: [&str; 6] = [
    "linux-x64-appimage",
    "linux-arm64-appimage",
    "macos-arm64-dmg",
    "macos-x64-dmg",
    "windows-x64-exe",
    "windows-arm64-exe",
];

fn sha256_file(path: &Path) -> Result<(u64, String)> {
    let mut file = fs::File::open(path).with_context(|| format!("Opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    let size = io::copy(&mut file, &mut hasher)?;
    ensure!(size > 0, "Empty asset: {}", path.display());
    let digest = format!("{:x}", hasher.finalize());
    Ok((size, digest))
}

pub struct ManifestArgs<'a> {
    pub platform: Platform,
    pub channel: Channel,
    pub version: &'a str,
    pub tag: &'a str,
    pub build: u64,
    pub repo: &'a str,
    pub published_at: &'a str,
    pub assets_dir: &'a Path,
    pub existing: Option<&'a Path>,
}

pub fn build_manifest(args: &ManifestArgs<'_>) -> Result<Value> {
    let version = ReleaseVersion::parse(args.version)?;
    ensure!(
        version.is_preview() == (args.channel == Channel::Preview),
        "Version {} does not match channel {}",
        args.version,
        args.channel.as_str()
    );
    ensure!(
        args.tag == format!("v{version}"),
        "Tag {} does not match version {version}",
        args.tag
    );
    ensure!(args.build > 0, "Build number must be positive");
    ensure!(!args.published_at.is_empty(), "published_at timestamp must not be empty");

    if let Some(existing_path) = args.existing
        && existing_path.is_file()
    {
        let existing: Value = serde_json::from_str(&fs::read_to_string(existing_path)?)?;
        let prev_version = existing["version"]
            .as_str()
            .context("Existing manifest missing version")?;
        let prev_version = ReleaseVersion::parse(prev_version)?;
        let prev_build = existing["build"].as_u64().context("Existing manifest missing build")?;
        ensure!(
            version > prev_version || (version == prev_version && args.build >= prev_build),
            "Refusing to downgrade {} {} manifest from {prev_version} (build {prev_build}) to {version} (build {})",
            args.platform.as_str(),
            args.channel.as_str(),
            args.build
        );
    }

    let mut packages = BTreeMap::<&'static str, Value>::new();
    for entry in fs::read_dir(args.assets_dir)
        .with_context(|| format!("Reading assets directory {}", args.assets_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(key) = package_key(args.platform, name) else {
            continue;
        };
        let (size, sha256) = sha256_file(&path)?;
        let url = format!("https://github.com/{}/releases/download/{}/{name}", args.repo, args.tag);
        packages.insert(
            key,
            json!({
                "name": name,
                "url": url,
                "size": size,
                "sha256": sha256,
            }),
        );
    }

    ensure!(
        !packages.is_empty(),
        "No matching release assets found for {} in {}",
        args.platform.as_str(),
        args.assets_dir.display()
    );
    if args.platform == Platform::Android {
        for file in include_str!("../../../.github/android-installers").lines() {
            let key = package_key(Platform::Android, file).context("Unknown Android installer")?;
            ensure!(packages.contains_key(key), "Missing required Android package {file}");
        }
    }
    if args.platform == Platform::Desktop {
        for key in REQUIRED_DESKTOP_KEYS {
            ensure!(
                packages.contains_key(key),
                "Missing required desktop package {key} in {}",
                args.assets_dir.display()
            );
        }
    }

    let packages_map: Map<String, Value> =
        packages.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    Ok(json!({
        "schema": 1,
        "platform": args.platform.as_str(),
        "channel": args.channel.as_str(),
        "version": version.to_string(),
        "tag": args.tag,
        "build": args.build,
        "published_at": args.published_at,
        "notes_url": format!("https://github.com/{}/releases/tag/{}", args.repo, args.tag),
        "packages": Value::Object(packages_map),
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ChangeBucket {
    Shared,
    Desktop,
    Android,
    Apple,
}

fn classify_commit_paths(paths: &[&str]) -> BTreeSet<ChangeBucket> {
    let mut buckets = BTreeSet::new();
    for path in paths {
        if path.starts_with("docs/") || (!path.contains('/') && path.ends_with(".md")) {
            continue;
        }
        if path.starts_with("shared/") || *path == "Cargo.toml" {
            buckets.insert(ChangeBucket::Shared);
        } else if path.starts_with("apps/desktop/")
            || path.starts_with("ui/gpui/")
            || path.starts_with("scripts/desktop/")
            || path.starts_with("vendor/gpui-component/")
        {
            buckets.insert(ChangeBucket::Desktop);
        } else if path.starts_with("apps/android/") || *path == "scripts/mobile/dev" {
            buckets.insert(ChangeBucket::Android);
        } else if path.starts_with("apps/tvos/") || *path == "scripts/mobile/tvos" {
            buckets.insert(ChangeBucket::Apple);
        } else if path.starts_with("apps/mobile/")
            || path.starts_with("ui/nsh/")
            || path.starts_with("patches/nsh/")
            || path.starts_with("assets/brand/mobile/")
        {
            buckets.insert(ChangeBucket::Android);
            buckets.insert(ChangeBucket::Apple);
        }
    }
    buckets
}

fn collect_commits(base: &str, head: &str) -> Result<Vec<(String, Vec<String>)>> {
    let raw = output(Command::new("git").args([
        "log",
        "--no-merges",
        "--name-only",
        "--format=%x1e%s%x1f",
        &format!("{base}..{head}"),
    ]))?;
    let text = String::from_utf8_lossy(&raw);
    let mut commits = Vec::new();
    for entry in text.split('\x1e').filter(|s| !s.trim().is_empty()) {
        let Some((subject, files)) = entry.split_once('\x1f') else {
            continue;
        };
        let subject = subject.trim();
        if subject.is_empty() {
            continue;
        }
        let paths: Vec<String> = files
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        commits.push((subject.to_owned(), paths));
    }
    Ok(commits)
}

pub fn render_release_notes(
    tag: &str,
    repo: &str,
    platforms: &BTreeSet<Platform>,
    assets_dir: &Path,
    commits: &[(String, Vec<String>)],
    preview_commit: Option<&str>,
) -> Result<String> {
    let mut out = String::new();
    if let Some(sha) = preview_commit {
        out.push_str(&format!("预览版可能存在尚未解决的问题。提交 `{sha}`\n\n"));
    }

    let mut sections: BTreeMap<ChangeBucket, Vec<&str>> = BTreeMap::new();
    for (subject, paths) in commits {
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let buckets = classify_commit_paths(&refs);
        if buckets.is_empty() {
            continue;
        }
        let has_desktop = platforms.contains(&Platform::Desktop);
        let has_android = platforms.contains(&Platform::Android);
        let has_apple = platforms.contains(&Platform::Ios) || platforms.contains(&Platform::Tvos);

        if buckets.contains(&ChangeBucket::Shared) {
            sections.entry(ChangeBucket::Shared).or_default().push(subject);
            continue;
        }
        if has_desktop && buckets.contains(&ChangeBucket::Desktop) {
            sections.entry(ChangeBucket::Desktop).or_default().push(subject);
        }
        if has_android && buckets.contains(&ChangeBucket::Android) {
            sections.entry(ChangeBucket::Android).or_default().push(subject);
        }
        if has_apple && buckets.contains(&ChangeBucket::Apple) {
            sections.entry(ChangeBucket::Apple).or_default().push(subject);
        }
    }

    let section_titles = [
        (ChangeBucket::Shared, "### 通用"),
        (ChangeBucket::Desktop, "### Desktop"),
        (ChangeBucket::Android, "### Android / Android TV"),
        (ChangeBucket::Apple, "### iOS / tvOS"),
    ];
    for (bucket, title) in section_titles {
        if let Some(items) = sections.get(&bucket)
            && !items.is_empty()
        {
            out.push_str(title);
            out.push('\n');
            for item in items {
                out.push_str("- ");
                out.push_str(item);
                out.push('\n');
            }
            out.push('\n');
        }
    }

    let mut present = BTreeSet::new();
    for entry in fs::read_dir(assets_dir)
        .with_context(|| format!("Reading assets directory {}", assets_dir.display()))?
    {
        let entry = entry?;
        if entry.path().is_file()
            && let Some(name) = entry.file_name().to_str()
        {
            present.insert(name.to_owned());
        }
    }

    let base = format!("https://github.com/{repo}/releases/download/{tag}");
    let mut rows = Vec::new();

    if platforms.contains(&Platform::Desktop) {
        let mut add_desktop = |target: &str, label: &str, arch: &str| {
            let mut links = Vec::new();
            if target == "windows-x64" && preview_commit.is_none() {
                links.push(
                    "[Microsoft Store](https://apps.microsoft.com/detail/9nwjwfppwdzq)".to_owned(),
                );
            }
            for name in &present {
                let prefix = format!("giligili-{target}.");
                let Some(ext) = name.strip_prefix(&prefix) else {
                    continue;
                };
                let link_text = match ext {
                    "dmg" => "下载安装包 (.dmg)",
                    "exe" => "独立安装包 (.exe)",
                    "flatpak" => "Flatpak",
                    "pkg.tar.zst" => "二进制包",
                    other => other,
                };
                links.push(format!("[{link_text}]({base}/{name})"));
            }
            if !links.is_empty() {
                if target == "arch-x64" {
                    links.insert(0, "[AUR](https://aur.archlinux.org/packages/giligili-bin)".to_owned());
                }
                rows.push(format!("| **{label}** | {arch} | {} |", links.join(" · ")));
            }
        };
        add_desktop("macos-arm64", "macOS", "Apple Silicon");
        add_desktop("macos-x64", "macOS", "Intel");
        add_desktop("windows-x64", "Windows", "x64");
        add_desktop("windows-arm64", "Windows", "ARM64");
        add_desktop("linux-x64", "Linux", "x64");
        add_desktop("linux-arm64", "Linux", "ARM64");
        add_desktop("arch-x64", "Arch Linux", "x64");
    }

    if platforms.contains(&Platform::Android) {
        for (file, device) in [
            ("giligili-android.apk", "Android 手机 / 平板"),
            ("giligili-android-tv.apk", "Android TV"),
        ] {
            if present.contains(file) {
                rows.push(format!("| **{device}** | ARM64 | [安装包 (.apk)]({base}/{file}) |"));
            }
        }
    }

    if platforms.contains(&Platform::Ios) {
        let mut links = Vec::new();
        for (file, label) in [
            ("giligili-ios-arm64.ipa", "安装包 (.ipa)"),
            ("giligili-ios-arm64.app.zip", "未签名应用包 (.app.zip)"),
        ] {
            if present.contains(file) {
                links.push(format!("[{label}]({base}/{file})"));
            }
        }
        if !links.is_empty() {
            rows.push(format!("| **iOS** | ARM64 | {} |", links.join(" · ")));
        }
    }

    if platforms.contains(&Platform::Tvos) {
        let mut links = Vec::new();
        for (file, label) in [
            ("giligili-tvos-arm64.ipa", "安装包 (.ipa)"),
            ("giligili-tvos-arm64.app.zip", "未签名应用包 (.app.zip)"),
        ] {
            if present.contains(file) {
                links.push(format!("[{label}]({base}/{file})"));
            }
        }
        if !links.is_empty() {
            rows.push(format!("| **tvOS** | ARM64 | {} |", links.join(" · ")));
        }
    }

    if !rows.is_empty() {
        out.push_str("### 下载安装\n\n| 平台 | 架构 | 下载 |\n| :--- | :--- | :--- |\n");
        for row in rows {
            out.push_str(&row);
            out.push('\n');
        }
    }

    Ok(out.trim_end().to_owned())
}

pub fn stale_preview_tags(
    releases: &[Value],
    prefix: &str,
    current_run: u64,
    keep_tags: &BTreeSet<String>,
) -> Vec<String> {
    let mut stale = Vec::new();
    for release in releases {
        if release["prerelease"] != true || release["draft"] == true {
            continue;
        }
        let Some(tag) = release["tag_name"].as_str() else {
            continue;
        };
        if keep_tags.contains(tag) {
            continue;
        }
        let Some(num_str) = tag.strip_prefix(prefix) else {
            continue;
        };
        if !num_str.is_empty()
            && !num_str.starts_with('0')
            && num_str.bytes().all(|b| b.is_ascii_digit())
            && let Ok(num) = num_str.parse::<u64>()
            && num < current_run
        {
            stale.push(tag.to_owned());
        }
    }
    stale
}

pub fn run_preview_plan(args: &[&str]) -> Result<()> {
    let mut stable = None;
    let mut target = None;
    let mut run_number = None;
    let mut previous = 0u64;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--stable" => {
                i += 1;
                stable = Some(*args.get(i).context("Missing --stable value")?);
            }
            "--target" => {
                i += 1;
                target = Some(*args.get(i).context("Missing --target value")?);
            }
            "--run" => {
                i += 1;
                run_number = Some(args.get(i).context("Missing --run value")?.parse()?);
            }
            "--previous" => {
                i += 1;
                previous = args.get(i).context("Missing --previous value")?.parse()?;
            }
            other => bail!("Unknown preview-plan argument: {other}"),
        }
        i += 1;
    }
    let plan = plan_preview(
        stable.context("Missing --stable")?,
        target,
        run_number.context("Missing --run")?,
        previous,
    )?;
    println!("version={}", plan.version);
    println!("tag={}", plan.tag);
    println!("prefix={}", plan.prefix);
    println!("unified={}", plan.unified);
    Ok(())
}

pub fn run_manifest(args: &[&str]) -> Result<()> {
    let mut platform = None;
    let mut channel = None;
    let mut version = None;
    let mut tag = None;
    let mut build = None;
    let mut repo = None;
    let mut published_at = None;
    let mut assets_dir = None;
    let mut existing = None;
    let mut output_path = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--platform" => {
                i += 1;
                platform = Some(Platform::parse(args.get(i).context("Missing --platform")?)?);
            }
            "--channel" => {
                i += 1;
                channel = Some(Channel::parse(args.get(i).context("Missing --channel")?)?);
            }
            "--version" => {
                i += 1;
                version = Some(*args.get(i).context("Missing --version")?);
            }
            "--tag" => {
                i += 1;
                tag = Some(*args.get(i).context("Missing --tag")?);
            }
            "--build" => {
                i += 1;
                build = Some(args.get(i).context("Missing --build")?.parse()?);
            }
            "--repo" => {
                i += 1;
                repo = Some(*args.get(i).context("Missing --repo")?);
            }
            "--published-at" => {
                i += 1;
                published_at = Some(*args.get(i).context("Missing --published-at")?);
            }
            "--assets-dir" => {
                i += 1;
                assets_dir = Some(Path::new(*args.get(i).context("Missing --assets-dir")?));
            }
            "--existing" => {
                i += 1;
                existing = Some(Path::new(*args.get(i).context("Missing --existing")?));
            }
            "--output" => {
                i += 1;
                output_path = Some(Path::new(*args.get(i).context("Missing --output")?));
            }
            other => bail!("Unknown manifest argument: {other}"),
        }
        i += 1;
    }
    let manifest = build_manifest(&ManifestArgs {
        platform: platform.context("Missing --platform")?,
        channel: channel.context("Missing --channel")?,
        version: version.context("Missing --version")?,
        tag: tag.context("Missing --tag")?,
        build: build.context("Missing --build")?,
        repo: repo.context("Missing --repo")?,
        published_at: published_at.context("Missing --published-at")?,
        assets_dir: assets_dir.context("Missing --assets-dir")?,
        existing,
    })?;
    let serialized = format!("{}\n", serde_json::to_string_pretty(&manifest)?);
    if let Some(dest) = output_path {
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(dest, serialized)?;
    } else {
        print!("{serialized}");
    }
    Ok(())
}

pub fn run_release_notes(args: &[&str]) -> Result<()> {
    let mut tag = None;
    let mut repo = None;
    let mut platforms = BTreeSet::new();
    let mut assets_dir = None;
    let mut base = None;
    let mut head = "HEAD";
    let mut preview_commit = None;
    let mut output_path = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--tag" => {
                i += 1;
                tag = Some(*args.get(i).context("Missing --tag")?);
            }
            "--repo" => {
                i += 1;
                repo = Some(*args.get(i).context("Missing --repo")?);
            }
            "--platforms" => {
                i += 1;
                for p in args.get(i).context("Missing --platforms")?.split(',') {
                    let p = p.trim();
                    if !p.is_empty() {
                        platforms.insert(Platform::parse(p)?);
                    }
                }
            }
            "--assets-dir" => {
                i += 1;
                assets_dir = Some(Path::new(*args.get(i).context("Missing --assets-dir")?));
            }
            "--base" => {
                i += 1;
                let value = *args.get(i).context("Missing --base")?;
                if !value.is_empty() {
                    base = Some(value);
                }
            }
            "--head" => {
                i += 1;
                head = *args.get(i).context("Missing --head")?;
            }
            "--preview-commit" => {
                i += 1;
                let value = *args.get(i).context("Missing --preview-commit")?;
                if !value.is_empty() {
                    preview_commit = Some(value);
                }
            }
            "--output" => {
                i += 1;
                output_path = Some(Path::new(*args.get(i).context("Missing --output")?));
            }
            other => bail!("Unknown release-notes argument: {other}"),
        }
        i += 1;
    }
    ensure!(!platforms.is_empty(), "Specify at least one platform");
    let commits = match base {
        Some(base_ref) => collect_commits(base_ref, head).unwrap_or_default(),
        None => Vec::new(),
    };
    let notes = render_release_notes(
        tag.context("Missing --tag")?,
        repo.context("Missing --repo")?,
        &platforms,
        assets_dir.context("Missing --assets-dir")?,
        &commits,
        preview_commit,
    )?;
    if let Some(dest) = output_path {
        fs::write(dest, format!("{notes}\n"))?;
    } else {
        println!("{notes}");
    }
    Ok(())
}

pub fn run_stale_previews(args: &[&str]) -> Result<()> {
    let mut prefix = None;
    let mut current_run = None;
    let mut keep_tags = BTreeSet::new();
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--prefix" => {
                i += 1;
                prefix = Some(*args.get(i).context("Missing --prefix")?);
            }
            "--current-run" => {
                i += 1;
                current_run = Some(args.get(i).context("Missing --current-run")?.parse()?);
            }
            "--keep-tag" => {
                i += 1;
                let tag = args.get(i).context("Missing --keep-tag")?.trim();
                if !tag.is_empty() {
                    keep_tags.insert(tag.to_owned());
                }
            }
            other => bail!("Unknown stale-previews argument: {other}"),
        }
        i += 1;
    }
    let releases: Vec<Value> = serde_json::from_reader(io::stdin().lock())?;
    for tag in stale_preview_tags(
        &releases,
        prefix.context("Missing --prefix")?,
        current_run.context("Missing --current-run")?,
        &keep_tags,
    ) {
        println!("{tag}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_plan_supports_migration_target_and_falls_back_after_stable_reaches_target() -> Result<()>
    {
        let legacy = plan_preview("v0.1.24", None, 10, 5)?;
        assert_eq!(legacy.version.to_string(), "0.1.25-preview.10");
        assert!(!legacy.unified);

        let migrating = plan_preview("v0.1.24", Some("0.2.0"), 11, 0)?;
        assert_eq!(migrating.version.to_string(), "0.2.0-preview.11");
        assert!(migrating.unified);

        let after_migration = plan_preview("v0.2.0", Some("0.2.0"), 12, 0)?;
        assert_eq!(after_migration.version.to_string(), "0.2.1-preview.12");
        assert!(after_migration.unified);

        assert!(plan_preview("v0.2.0", None, 5, 5).is_err());
        Ok(())
    }

    #[test]
    fn manifest_verifies_required_assets_and_blocks_downgrades() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("giligili-android.apk"), b"apk-bytes")?;
        fs::write(dir.path().join("giligili-android-tv.apk"), b"tv-apk")?;

        let first = build_manifest(&ManifestArgs {
            platform: Platform::Android,
            channel: Channel::Stable,
            version: "0.2.0",
            tag: "v0.2.0",
            build: 3,
            repo: "mengdehong/GiliGili",
            published_at: "2026-12-27T00:00:00Z",
            assets_dir: dir.path(),
            existing: None,
        })?;
        assert_eq!(first["schema"], 1);
        assert_eq!(first["platform"], "android");
        assert_eq!(first["build"], 3);
        assert_eq!(first["packages"]["android-arm64-v8a-apk"]["size"], 9);
        assert_eq!(first["packages"]["android-tv-arm64-v8a-apk"]["size"], 6);

        let existing = dir.path().join("stable.json");
        fs::write(&existing, serde_json::to_string(&first)?)?;

        let downgrade = build_manifest(&ManifestArgs {
            platform: Platform::Android,
            channel: Channel::Stable,
            version: "0.1.9",
            tag: "v0.1.9",
            build: 4,
            repo: "mengdehong/GiliGili",
            published_at: "2026-12-27T00:00:00Z",
            assets_dir: dir.path(),
            existing: Some(&existing),
        });
        assert!(downgrade.is_err());

        let incomplete_desktop = build_manifest(&ManifestArgs {
            platform: Platform::Desktop,
            channel: Channel::Stable,
            version: "0.2.0",
            tag: "v0.2.0",
            build: 1,
            repo: "mengdehong/GiliGili",
            published_at: "2026-12-27T00:00:00Z",
            assets_dir: dir.path(),
            existing: None,
        });
        assert!(incomplete_desktop.is_err());
        Ok(())
    }

    #[test]
    fn release_notes_categorize_commits_and_only_list_included_platforms() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("giligili-android.apk"), b"apk")?;
        fs::write(dir.path().join("giligili-android-tv.apk"), b"apk")?;
        fs::write(dir.path().join("giligili-macos-arm64.dmg"), b"dmg")?;

        let commits = vec![
            ("fix shared cache".into(), vec!["shared/storage/src/lib.rs".into()]),
            ("feat android pip".into(), vec!["apps/android/src/lib.rs".into()]),
            ("fix desktop tray".into(), vec!["apps/desktop/app/src/main.rs".into()]),
        ];
        let notes = render_release_notes(
            "v0.2.2",
            "mengdehong/GiliGili",
            &BTreeSet::from([Platform::Android]),
            dir.path(),
            &commits,
            None,
        )?;
        assert!(notes.contains("### 通用\n- fix shared cache"));
        assert!(notes.contains("### Android / Android TV\n- feat android pip"));
        assert!(!notes.contains("fix desktop tray"));
        assert!(notes.contains("| **Android 手机 / 平板** | ARM64 |"));
        assert!(notes.contains("| **Android TV** | ARM64 |"));
        assert!(notes.contains("giligili-android.apk"));
        assert!(notes.contains("giligili-android-tv.apk"));
        assert!(!notes.contains("Universal"));
        assert!(!notes.contains("giligili-macos-arm64.dmg"));
        Ok(())
    }

    #[test]
    fn stale_preview_cleanup_preserves_tags_pinned_by_other_platforms() {
        let releases = vec![
            json!({"tag_name": "v0.2.1-preview.1", "prerelease": true, "draft": false}),
            json!({"tag_name": "v0.2.1-preview.2", "prerelease": true, "draft": false}),
            json!({"tag_name": "v0.2.1-preview.3", "prerelease": true, "draft": false}),
            json!({"tag_name": "v0.2.0", "prerelease": false, "draft": false}),
        ];
        let keep = BTreeSet::from(["v0.2.1-preview.2".to_owned()]);
        let stale = stale_preview_tags(&releases, "v0.2.1-preview.", 3, &keep);
        assert_eq!(stale, vec!["v0.2.1-preview.1"]);
    }
}
