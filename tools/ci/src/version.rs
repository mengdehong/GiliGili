use anyhow::{Context, Result, bail, ensure};
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    fmt, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Platform {
    Desktop,
    Android,
    Ios,
    Tvos,
}

impl Platform {
    pub const ALL: [Self; 4] = [Self::Desktop, Self::Android, Self::Ios, Self::Tvos];

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "desktop" => Ok(Self::Desktop),
            "android" => Ok(Self::Android),
            "ios" => Ok(Self::Ios),
            "tvos" => Ok(Self::Tvos),
            _ => bail!("Unknown platform: {value}"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Tvos => "tvos",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub preview: Option<u64>,
}

impl ReleaseVersion {
    pub fn parse(text: &str) -> Result<Self> {
        let (core, preview) = match text.split_once('-') {
            Some((core, pre)) => {
                let number = pre
                    .strip_prefix("preview.")
                    .with_context(|| format!("Invalid prerelease suffix in {text}"))?;
                ensure!(
                    !number.is_empty()
                        && !number.starts_with('0')
                        && number.bytes().all(|b| b.is_ascii_digit()),
                    "Invalid preview number in {text}"
                );
                let n: u64 = number
                    .parse()
                    .with_context(|| format!("Preview number out of range in {text}"))?;
                ensure!(n > 0, "Preview number must be positive in {text}");
                (core, Some(n))
            }
            None => (text, None),
        };
        let mut parts = core.split('.');
        let parse_part = |part: Option<&str>| -> Result<u64> {
            let part = part.with_context(|| format!("Incomplete version: {text}"))?;
            ensure!(
                !part.is_empty()
                    && (part == "0" || !part.starts_with('0'))
                    && part.bytes().all(|b| b.is_ascii_digit()),
                "Invalid numeric component in {text}"
            );
            part.parse()
                .with_context(|| format!("Version component out of range in {text}"))
        };
        let major = parse_part(parts.next())?;
        let minor = parse_part(parts.next())?;
        let patch = parse_part(parts.next())?;
        ensure!(parts.next().is_none(), "Too many version components in {text}");
        Ok(Self { major, minor, patch, preview })
    }

    pub fn is_preview(&self) -> bool {
        self.preview.is_some()
    }

    pub fn is_unified(&self) -> bool {
        (self.major, self.minor) >= (0, 2)
    }

    pub fn short_version(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }

    pub fn is_valid_preview_for(&self, stable: &Self) -> bool {
        if stable.is_preview() || !self.is_preview() {
            return false;
        }
        let next_patch = stable.patch.checked_add(1).map(|p| (stable.major, stable.minor, p));
        let next_minor = stable.minor.checked_add(1).map(|m| (stable.major, m, 0));
        let next_major = stable.major.checked_add(1).map(|m| (m, 0, 0));
        let candidate = Some((self.major, self.minor, self.patch));
        candidate == next_patch || candidate == next_minor || candidate == next_major
    }
}

impl fmt::Display for ReleaseVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(n) = self.preview {
            write!(f, "-preview.{n}")?;
        }
        Ok(())
    }
}

impl Ord for ReleaseVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.preview, other.preview) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(&b),
            })
    }
}

impl PartialOrd for ReleaseVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn print() -> Result<()> {
    let version = read_workspace_version(&Path::new(".").join("Cargo.toml"))?;
    println!("{version}");
    Ok(())
}

pub fn check(strict: bool) -> Result<()> {
    check_in(Path::new("."), strict)
}

pub fn sync(target: Option<&str>) -> Result<()> {
    sync_in(Path::new("."), target, false)
}

pub fn preview(version: &str) -> Result<()> {
    preview_in(Path::new("."), version)
}

pub fn build_number(
    platform: Platform,
    published: &[u64],
    attempt: u64,
    override_num: Option<u64>,
) -> Result<u64> {
    build_number_in(Path::new("."), platform, published, attempt, override_num)
}

fn read_toml_section_value(content: &str, section: &str, key: &str) -> Result<String> {
    let mut in_section = false;
    let mut found = None;
    for raw in content.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line == section;
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            let value = v
                .trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .with_context(|| format!("Expected quoted string for {section}.{key}"))?;
            ensure!(found.is_none(), "Duplicate {section}.{key}");
            found = Some(value.to_owned());
        }
    }
    found.with_context(|| format!("Missing {section}.{key}"))
}

fn replace_toml_section_version(content: &str, section: &str, new_version: &str) -> Result<String> {
    let eol = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let trailing = content.ends_with('\n');
    let mut in_section = false;
    let mut replaced = 0usize;
    let mut out = Vec::new();
    for line in content.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed == section;
            out.push(line.to_owned());
            continue;
        }
        if in_section
            && let Some((k, _)) = trimmed.split_once('=')
            && k.trim() == "version"
        {
            replaced += 1;
            out.push(format!(r#"version = "{new_version}""#));
            continue;
        }
        out.push(line.to_owned());
    }
    ensure!(replaced == 1, "Expected exactly one {section}.version, found {replaced}");
    let mut result = out.join(eol);
    if trailing {
        result.push_str(eol);
    }
    Ok(result)
}

fn read_workspace_version(path: &Path) -> Result<String> {
    let content = fs::read_to_string(path).with_context(|| format!("Reading {}", path.display()))?;
    read_toml_section_value(&content, "[workspace.package]", "version")
        .with_context(|| format!("In {}", path.display()))
}

fn read_package_version(path: &Path) -> Result<String> {
    let content = fs::read_to_string(path).with_context(|| format!("Reading {}", path.display()))?;
    read_toml_section_value(&content, "[package]", "version")
        .with_context(|| format!("In {}", path.display()))
}

fn parse_workspace_members(manifest: &str) -> Result<Vec<String>> {
    let mut in_workspace = false;
    let mut collecting = false;
    let mut buf = String::new();
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') && line.ends_with(']') {
            if collecting {
                break;
            }
            in_workspace = line == "[workspace]";
            continue;
        }
        if !in_workspace {
            continue;
        }
        if !collecting {
            if let Some((k, v)) = line.split_once('=')
                && k.trim() == "members"
            {
                collecting = true;
                buf.push_str(v.trim());
                if buf.contains(']') {
                    break;
                }
            }
        } else {
            buf.push(' ');
            buf.push_str(line);
            if line.contains(']') {
                break;
            }
        }
    }
    let inner = buf
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .context("Missing [workspace].members array")?;
    let mut members = Vec::new();
    for item in inner.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let quoted = item
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .with_context(|| format!("Invalid member entry: {item}"))?;
        members.push(quoted.to_owned());
    }
    Ok(members)
}

fn expand_member_dirs(workspace_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    if let Some(prefix) = pattern.strip_suffix("/*") {
        let parent = workspace_dir.join(prefix);
        let mut dirs = Vec::new();
        for entry in fs::read_dir(&parent).with_context(|| format!("Listing {}", parent.display()))? {
            let path = entry?.path();
            if path.is_dir() && path.join("Cargo.toml").is_file() {
                dirs.push(path);
            }
        }
        dirs.sort();
        Ok(dirs)
    } else {
        Ok(vec![workspace_dir.join(pattern)])
    }
}

fn workspace_versions(manifest_path: &Path, version: &str) -> Result<BTreeMap<String, String>> {
    let manifest = fs::read_to_string(manifest_path)
        .with_context(|| format!("Reading {}", manifest_path.display()))?;
    let base = manifest_path.parent().context("Missing manifest directory")?;
    let mut versions = BTreeMap::new();
    for member in parse_workspace_members(&manifest)? {
        for dir in expand_member_dirs(base, &member)? {
            let path = dir.join("Cargo.toml");
            let text =
                fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))?;
            let name = read_toml_section_value(&text, "[package]", "name")?;
            let mut in_package = false;
            let inherited = text.lines().any(|line| {
                let line = line.split('#').next().unwrap_or("").trim();
                if line.starts_with('[') {
                    in_package = line == "[package]";
                }
                in_package
                    && line.split_once('=').is_some_and(|(key, value)| match key.trim() {
                        "version.workspace" => value.trim() == "true",
                        "version" => value.contains("workspace") && value.contains("true"),
                        _ => false,
                    })
            });
            let package_version = if inherited {
                version.to_owned()
            } else {
                read_toml_section_value(&text, "[package]", "version")?
            };
            versions.insert(name, package_version);
        }
    }
    Ok(versions)
}

fn shared_versions(
    root: &Path,
    versions: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    let mut shared = BTreeMap::new();
    for dir in expand_member_dirs(root, "shared/*")? {
        let text = fs::read_to_string(dir.join("Cargo.toml"))?;
        let name = read_toml_section_value(&text, "[package]", "name")?;
        let version = versions
            .get(&name)
            .with_context(|| format!("Missing workspace package {name}"))?;
        shared.insert(name, version.clone());
    }
    Ok(shared)
}

fn parse_local_lock_versions(lock: &str) -> Result<BTreeMap<String, Vec<String>>> {
    let mut packages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut has_source = false;
    let mut in_package = false;

    let flush = |packages: &mut BTreeMap<String, Vec<String>>,
                 name: &mut Option<String>,
                 version: &mut Option<String>,
                 has_source: &mut bool| {
        if let (Some(n), Some(v), false) = (name.take(), version.take(), *has_source) {
            packages.entry(n).or_default().push(v);
        }
        *has_source = false;
    };

    for raw in lock.lines() {
        let line = raw.trim();
        if line == "[[package]]" {
            flush(&mut packages, &mut name, &mut version, &mut has_source);
            in_package = true;
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(&mut packages, &mut name, &mut version, &mut has_source);
            in_package = false;
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "name" => {
                    name = v
                        .trim()
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .map(str::to_owned);
                }
                "version" => {
                    version = v
                        .trim()
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .map(str::to_owned);
                }
                "source" => has_source = true,
                _ => {}
            }
        }
    }
    flush(&mut packages, &mut name, &mut version, &mut has_source);
    Ok(packages)
}

fn rewrite_lock_versions(
    lock: &str,
    expected_versions: &BTreeMap<String, String>,
    require_all: bool,
) -> Result<String> {
    let eol = if lock.contains("\r\n") { "\r\n" } else { "\n" };
    let trailing = lock.ends_with('\n');
    let lines: Vec<&str> = lock.lines().collect();
    let mut out = Vec::with_capacity(lines.len());
    let mut updated_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut i = 0;

    while i < lines.len() {
        if lines[i].trim() != "[[package]]" {
            out.push(lines[i].to_owned());
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < lines.len() && !lines[i].trim().starts_with('[') {
            i += 1;
        }
        let block = &lines[start..i];
        let mut pkg_name = None;
        let mut has_source = false;
        let mut version_idx = None;
        for (offset, line) in block.iter().enumerate() {
            if let Some((k, v)) = line.trim().split_once('=') {
                match k.trim() {
                    "name" => {
                        pkg_name = v
                            .trim()
                            .strip_prefix('"')
                            .and_then(|s| s.strip_suffix('"'))
                            .map(str::to_owned);
                    }
                    "version" => version_idx = Some(offset),
                    "source" => has_source = true,
                    _ => {}
                }
            }
        }
        if !has_source
            && let (Some(name), Some(v_idx)) = (pkg_name, version_idx)
            && let Some(target_version) = expected_versions.get(&name)
        {
            *updated_counts.entry(name).or_default() += 1;
            for (offset, line) in block.iter().enumerate() {
                if offset == v_idx {
                    out.push(format!(r#"version = "{target_version}""#));
                } else {
                    out.push((*line).to_owned());
                }
            }
            continue;
        }
        for line in block {
            out.push((*line).to_owned());
        }
    }

    for name in expected_versions.keys() {
        let count = updated_counts.get(name).copied().unwrap_or(0);
        if require_all {
            ensure!(count == 1, "Ambiguous or missing local lock entry for {name} (found {count})");
        } else {
            ensure!(count <= 1, "Duplicate local lock entry for {name} (found {count})");
        }
    }

    let mut result = out.join(eol);
    if trailing {
        result.push_str(eol);
    }
    Ok(result)
}

fn read_android_gradle(content: &str) -> Result<(String, u64)> {
    let mut name = None;
    let mut code = None;
    for raw in content.lines() {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("versionName")
            && let Some(val) = rest.trim().strip_prefix('=')
        {
            let val = val.trim();
            let parsed = val
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .or_else(|| val.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
                .context("Invalid Android versionName")?;
            ensure!(name.is_none(), "Duplicate Android versionName");
            name = Some(parsed.to_owned());
        } else if let Some(rest) = trimmed
            .strip_prefix("def defaultVersionCode")
            .or_else(|| trimmed.strip_prefix("versionCode"))
            && let Some(val) = rest.trim().strip_prefix('=')
        {
            let val = val.trim();
            if val.bytes().all(|b| b.is_ascii_digit()) && !val.is_empty() {
                let parsed: u64 = val.parse().context("Invalid Android versionCode")?;
                ensure!(parsed > 0 && parsed <= i32::MAX as u64, "Android versionCode out of range");
                ensure!(code.is_none(), "Duplicate Android versionCode");
                code = Some(parsed);
            }
        }
    }
    Ok((
        name.context("Missing Android versionName in build.gradle")?,
        code.context("Missing default Android versionCode in build.gradle")?,
    ))
}

fn replace_android_version_name(content: &str, new_version: &str) -> Result<String> {
    let eol = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let trailing = content.ends_with('\n');
    let mut replaced = 0usize;
    let mut out = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("versionName")
            && rest.trim_start().starts_with('=')
        {
            let indent = &line[..line.len() - trimmed.len()];
            replaced += 1;
            out.push(format!("{indent}versionName = '{new_version}'"));
            continue;
        }
        out.push(line.to_owned());
    }
    ensure!(
        replaced == 1,
        "Expected exactly one versionName in build.gradle, found {replaced}"
    );
    let mut result = out.join(eol);
    if trailing {
        result.push_str(eol);
    }
    Ok(result)
}

fn plist_string_value(content: &str, key: &str) -> Result<String> {
    let needle = format!("<key>{key}</key>");
    let start = content
        .find(&needle)
        .with_context(|| format!("Missing {key} in Info.plist"))?
        + needle.len();
    ensure!(content[start..].find(&needle).is_none(), "Duplicate {key} in Info.plist");
    let after = content[start..].trim_start();
    let rest = after
        .strip_prefix("<string>")
        .with_context(|| format!("Expected <string> after {key} in Info.plist"))?;
    let end = rest
        .find("</string>")
        .with_context(|| format!("Unterminated <string> for {key} in Info.plist"))?;
    Ok(rest[..end].to_owned())
}

fn replace_plist_string_value(content: &str, key: &str, new_value: &str) -> Result<String> {
    let needle = format!("<key>{key}</key>");
    let key_pos = content
        .find(&needle)
        .with_context(|| format!("Missing {key} in Info.plist"))?;
    let after_key = key_pos + needle.len();
    ensure!(content[after_key..].find(&needle).is_none(), "Duplicate {key} in Info.plist");
    let trimmed_offset = content[after_key..].len() - content[after_key..].trim_start().len();
    let tag_start = after_key + trimmed_offset;
    ensure!(
        content[tag_start..].starts_with("<string>"),
        "Expected <string> after {key} in Info.plist"
    );
    let val_start = tag_start + "<string>".len();
    let val_rel_end = content[val_start..]
        .find("</string>")
        .with_context(|| format!("Unterminated <string> for {key} in Info.plist"))?;
    let val_end = val_start + val_rel_end;
    let mut out = String::with_capacity(content.len() + new_value.len());
    out.push_str(&content[..val_start]);
    out.push_str(new_value);
    out.push_str(&content[val_end..]);
    Ok(out)
}

fn read_apple_plist(content: &str) -> Result<(String, u64)> {
    let short = plist_string_value(content, "CFBundleShortVersionString")?;
    let build_str = plist_string_value(content, "CFBundleVersion")?;
    let build: u64 = build_str
        .parse()
        .with_context(|| format!("Invalid CFBundleVersion: {build_str}"))?;
    ensure!(build > 0, "CFBundleVersion must be positive");
    Ok((short, build))
}

fn verify_lockfile(path: &Path, expected: &BTreeMap<String, String>, require_all: bool) -> Result<()> {
    let text = fs::read_to_string(path).with_context(|| format!("Reading {}", path.display()))?;
    let actual = parse_local_lock_versions(&text)?;
    for (name, expected_version) in expected {
        match actual.get(name) {
            Some(versions) if versions.len() == 1 => {
                ensure!(
                    &versions[0] == expected_version,
                    "{}: package {name} has version {}, expected {expected_version}",
                    path.display(),
                    versions[0]
                );
            }
            Some(versions) => {
                bail!("{}: ambiguous local entries for {name}: {:?}", path.display(), versions);
            }
            None if require_all => {
                bail!("{}: missing local entry for {name}", path.display());
            }
            None => {}
        }
    }
    Ok(())
}

pub fn check_in(root: &Path, strict: bool) -> Result<()> {
    let root_version_str = read_workspace_version(&root.join("Cargo.toml"))?;
    let root_version = ReleaseVersion::parse(&root_version_str)?;

    let root_expected = workspace_versions(&root.join("Cargo.toml"), &root_version_str)?;
    verify_lockfile(&root.join("Cargo.lock"), &root_expected, true)?;

    let mobile_manifest = root.join("apps/mobile/Cargo.toml");
    let mobile_version_str = read_workspace_version(&mobile_manifest)?;
    let shared = shared_versions(root, &root_expected)?;
    let mut mobile_lock_expected = workspace_versions(&mobile_manifest, &mobile_version_str)?;
    mobile_lock_expected.extend(shared.clone());
    let widgets_version = read_package_version(&root.join("ui/nsh/widgets/Cargo.toml"))?;
    mobile_lock_expected.insert("ui-nsh-widgets".into(), widgets_version);
    verify_lockfile(&root.join("apps/mobile/Cargo.lock"), &mobile_lock_expected, false)?;

    let mut mpv_lock_expected = shared;
    let mpv_version = read_package_version(&root.join("apps/mobile/mpv/Cargo.toml"))?;
    mpv_lock_expected.insert("gili-mpv".into(), mpv_version);
    verify_lockfile(&root.join("apps/mobile/mpv/Cargo.lock"), &mpv_lock_expected, false)?;

    let gradle = fs::read_to_string(root.join("apps/android/app/build.gradle"))?;
    let (android_name, _android_code) = read_android_gradle(&gradle)?;
    ensure!(!android_name.is_empty(), "Empty Android versionName");

    let plist = fs::read_to_string(root.join("apps/tvos/Info.plist"))?;
    let (apple_short, _apple_build) = read_apple_plist(&plist)?;
    let apple_parsed = ReleaseVersion::parse(&apple_short)?;
    ensure!(
        !apple_parsed.is_preview(),
        "Apple CFBundleShortVersionString must not contain prerelease suffix: {apple_short}"
    );

    if strict || root_version.is_unified() {
        ensure!(
            mobile_version_str == root_version_str,
            "apps/mobile/Cargo.toml version ({mobile_version_str}) does not match root Cargo.toml ({root_version_str}); run `scripts/ci version sync`"
        );
        ensure!(
            android_name == root_version_str,
            "apps/android/app/build.gradle versionName ({android_name}) does not match root Cargo.toml ({root_version_str}); run `scripts/ci version sync`"
        );
        let expected_short = root_version.short_version();
        ensure!(
            apple_short == expected_short,
            "apps/tvos/Info.plist CFBundleShortVersionString ({apple_short}) does not match {expected_short}; run `scripts/ci version sync`"
        );
    }

    Ok(())
}

pub fn sync_in(root: &Path, target: Option<&str>, desktop_only_if_legacy: bool) -> Result<()> {
    let root_manifest_path = root.join("Cargo.toml");
    let root_manifest = fs::read_to_string(&root_manifest_path)?;
    let version_str = match target {
        Some(v) => v.to_owned(),
        None => read_toml_section_value(&root_manifest, "[workspace.package]", "version")?,
    };
    let version = ReleaseVersion::parse(&version_str)?;

    if target.is_some() {
        let updated = replace_toml_section_version(&root_manifest, "[workspace.package]", &version_str)?;
        fs::write(&root_manifest_path, updated)?;
    }

    let root_map = workspace_versions(&root_manifest_path, &version_str)?;
    let root_lock_path = root.join("Cargo.lock");
    let root_lock = fs::read_to_string(&root_lock_path)?;
    fs::write(&root_lock_path, rewrite_lock_versions(&root_lock, &root_map, true)?)?;

    if desktop_only_if_legacy && !version.is_unified() {
        return Ok(());
    }

    let shared = shared_versions(root, &root_map)?;
    let mobile_manifest_path = root.join("apps/mobile/Cargo.toml");
    let mobile_manifest = fs::read_to_string(&mobile_manifest_path)?;
    let mobile_updated =
        replace_toml_section_version(&mobile_manifest, "[workspace.package]", &version_str)?;
    fs::write(&mobile_manifest_path, mobile_updated)?;

    let mut mobile_lock_map = workspace_versions(&mobile_manifest_path, &version_str)?;
    mobile_lock_map.extend(shared.clone());
    let mobile_lock_path = root.join("apps/mobile/Cargo.lock");
    let mobile_lock = fs::read_to_string(&mobile_lock_path)?;
    fs::write(
        &mobile_lock_path,
        rewrite_lock_versions(&mobile_lock, &mobile_lock_map, false)?,
    )?;

    let mpv_lock_path = root.join("apps/mobile/mpv/Cargo.lock");
    let mpv_lock = fs::read_to_string(&mpv_lock_path)?;
    let updated = rewrite_lock_versions(&mpv_lock, &shared, false)?;
    if updated != mpv_lock {
        fs::write(&mpv_lock_path, updated)?;
    }

    let gradle_path = root.join("apps/android/app/build.gradle");
    let gradle = fs::read_to_string(&gradle_path)?;
    fs::write(&gradle_path, replace_android_version_name(&gradle, &version_str)?)?;

    let plist_path = root.join("apps/tvos/Info.plist");
    let plist = fs::read_to_string(&plist_path)?;
    let short = version.short_version();
    fs::write(
        &plist_path,
        replace_plist_string_value(&plist, "CFBundleShortVersionString", &short)?,
    )?;

    Ok(())
}

pub fn preview_in(root: &Path, version: &str) -> Result<()> {
    let current = ReleaseVersion::parse(&read_workspace_version(&root.join("Cargo.toml"))?)?;
    let next = ReleaseVersion::parse(version)?;
    ensure!(
        next.is_valid_preview_for(&current),
        "Invalid preview version {version} for {current}"
    );
    sync_in(root, Some(version), true)
}

pub fn build_number_in(
    root: &Path,
    platform: Platform,
    published: &[u64],
    attempt: u64,
    override_num: Option<u64>,
) -> Result<u64> {
    ensure!(attempt >= 1, "Run attempt must be at least 1");
    let floor = match platform {
        Platform::Desktop => 0,
        Platform::Android => {
            let gradle = fs::read_to_string(root.join("apps/android/app/build.gradle"))?;
            read_android_gradle(&gradle)?.1
        }
        Platform::Ios | Platform::Tvos => {
            let plist = fs::read_to_string(root.join("apps/tvos/Info.plist"))?;
            read_apple_plist(&plist)?.1
        }
    };
    let base = published.iter().copied().fold(floor, u64::max);
    let next = match override_num {
        Some(value) => {
            ensure!(
                value > base,
                "Override build number {value} for {} must exceed current floor/published {base}",
                platform.as_str()
            );
            value
        }
        None => base.checked_add(attempt).context("Build number overflow")?,
    };
    if platform == Platform::Android {
        ensure!(
            next <= i32::MAX as u64,
            "Android versionCode {next} exceeds 32-bit signed integer limit"
        );
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_fixture(
        root_ver: &str,
        mobile_ver: &str,
        android_ver: &str,
        apple_short: &str,
    ) -> Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir_all(root.join("apps/desktop/app"))?;
        fs::create_dir_all(root.join("shared/app-core"))?;
        fs::create_dir_all(root.join("shared/media-core"))?;
        fs::create_dir_all(root.join("apps/mobile/client"))?;
        fs::create_dir_all(root.join("apps/mobile/mpv"))?;
        fs::create_dir_all(root.join("apps/android/app"))?;
        fs::create_dir_all(root.join("apps/tvos"))?;
        fs::create_dir_all(root.join("ui/nsh/widgets"))?;

        fs::write(
            root.join("Cargo.toml"),
            format!(
                "[workspace]\nmembers = [\"apps/desktop/*\", \"shared/*\"]\n\n[workspace.package]\nversion = \"{root_ver}\"\n"
            ),
        )?;
        fs::write(
            root.join("apps/desktop/app/Cargo.toml"),
            "[package]\nname = \"giligili\"\nversion.workspace = true\n",
        )?;
        fs::write(
            root.join("shared/app-core/Cargo.toml"),
            "[package]\nname = \"app-core\"\nversion.workspace = true\n",
        )?;
        fs::write(
            root.join("shared/media-core/Cargo.toml"),
            "[package]\nname = \"media-core\"\nversion = \"0.1.0\"\n",
        )?;
        fs::write(
            root.join("Cargo.lock"),
            format!(
                "[[package]]\nname = \"giligili\"\nversion = \"{root_ver}\"\n\n[[package]]\nname = \"app-core\"\nversion = \"{root_ver}\"\n\n[[package]]\nname = \"media-core\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"vendor\"\nversion = \"0.0.2\"\n"
            ),
        )?;

        fs::write(
            root.join("apps/mobile/Cargo.toml"),
            format!(
                "[workspace]\nmembers = [\"client\", \"../android\", \"../tvos\"]\n\n[workspace.package]\nversion = \"{mobile_ver}\"\n"
            ),
        )?;
        fs::write(
            root.join("apps/mobile/client/Cargo.toml"),
            "[package]\nname = \"mobile-client\"\nversion.workspace = true\n",
        )?;
        fs::write(
            root.join("apps/android/Cargo.toml"),
            "[package]\nname = \"giligili-android\"\nversion.workspace = true\n",
        )?;
        fs::write(
            root.join("apps/tvos/Cargo.toml"),
            "[package]\nname = \"giligili-tvos\"\nversion.workspace = true\n",
        )?;
        fs::write(
            root.join("ui/nsh/widgets/Cargo.toml"),
            "[package]\nname = \"ui-nsh-widgets\"\nversion = \"0.1.0\"\n",
        )?;
        fs::write(
            root.join("apps/mobile/Cargo.lock"),
            format!(
                "[[package]]\nname = \"app-core\"\nversion = \"{root_ver}\"\n\n[[package]]\nname = \"giligili-android\"\nversion = \"{mobile_ver}\"\n\n[[package]]\nname = \"giligili-tvos\"\nversion = \"{mobile_ver}\"\n\n[[package]]\nname = \"mobile-client\"\nversion = \"{mobile_ver}\"\n\n[[package]]\nname = \"ui-nsh-widgets\"\nversion = \"0.1.0\"\n"
            ),
        )?;

        fs::write(
            root.join("apps/mobile/mpv/Cargo.toml"),
            "[package]\nname = \"gili-mpv\"\nversion = \"0.1.0\"\n",
        )?;
        fs::write(
            root.join("apps/mobile/mpv/Cargo.lock"),
            "[[package]]\nname = \"gili-mpv\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"media-core\"\nversion = \"0.1.0\"\n",
        )?;

        fs::write(
            root.join("apps/android/app/build.gradle"),
            format!(
                "android {{\n    defaultConfig {{\n        def defaultVersionCode = 2\n        def ciVersionCode = System.getenv('GILIGILI_ANDROID_VERSION_CODE')\n        versionCode = ciVersionCode ? Integer.parseInt(ciVersionCode) : defaultVersionCode\n        versionName = '{android_ver}'\n    }}\n}}\n"
            ),
        )?;
        fs::write(
            root.join("apps/tvos/Info.plist"),
            format!(
                "<plist><dict>\n    <key>CFBundleShortVersionString</key><string>{apple_short}</string>\n    <key>CFBundleVersion</key><string>2</string>\n</dict></plist>\n"
            ),
        )?;
        Ok(dir)
    }

    #[test]
    fn preview_version_accepts_patch_minor_and_major_successors() -> Result<()> {
        let stable = ReleaseVersion::parse("0.1.24")?;
        for valid in ["0.1.25-preview.1", "0.2.0-preview.1", "1.0.0-preview.12"] {
            assert!(ReleaseVersion::parse(valid)?.is_valid_preview_for(&stable), "{valid}");
        }
        for invalid in [
            "0.1.24-preview.1",
            "0.1.26-preview.1",
            "0.2.1-preview.1",
            "0.2.0",
            "0.2.0-preview.0",
            "0.2.0-preview.01",
            "0.2.0-beta.1",
        ] {
            let parsed = ReleaseVersion::parse(invalid);
            assert!(parsed.is_err() || !parsed?.is_valid_preview_for(&stable), "{invalid}");
        }
        Ok(())
    }

    #[test]
    fn sync_and_check_keep_internal_libs_independent_and_enforce_unified_versions() -> Result<()> {
        let dir = create_fixture("0.1.24", "0.2.0-dev", "0.2.0-dev", "0.2.0")?;
        let root = dir.path();

        check_in(root, false)?;
        assert!(check_in(root, true).is_err());

        preview_in(root, "0.1.25-preview.3")?;
        assert_eq!(read_workspace_version(&root.join("Cargo.toml"))?, "0.1.25-preview.3");
        assert_eq!(read_workspace_version(&root.join("apps/mobile/Cargo.toml"))?, "0.2.0-dev");

        let dir = create_fixture("0.1.24", "0.2.0-dev", "0.2.0-dev", "0.2.0")?;
        let root = dir.path();
        let mpv_lock = fs::read(root.join("apps/mobile/mpv/Cargo.lock"))?;
        preview_in(root, "0.2.0-preview.5")?;
        check_in(root, true)?;
        assert_eq!(
            read_workspace_version(&root.join("apps/mobile/Cargo.toml"))?,
            "0.2.0-preview.5"
        );
        let gradle = fs::read_to_string(root.join("apps/android/app/build.gradle"))?;
        assert_eq!(read_android_gradle(&gradle)?, ("0.2.0-preview.5".into(), 2));
        let plist = fs::read_to_string(root.join("apps/tvos/Info.plist"))?;
        assert_eq!(read_apple_plist(&plist)?, ("0.2.0".into(), 2));
        assert_eq!(read_package_version(&root.join("apps/mobile/mpv/Cargo.toml"))?, "0.1.0");
        assert_eq!(read_package_version(&root.join("ui/nsh/widgets/Cargo.toml"))?, "0.1.0");
        assert_eq!(fs::read(root.join("apps/mobile/mpv/Cargo.lock"))?, mpv_lock);

        sync_in(root, Some("0.2.0"), false)?;
        check_in(root, false)?;

        let broken =
            fs::read_to_string(root.join("apps/android/app/build.gradle"))?.replace("0.2.0", "0.2.1");
        fs::write(root.join("apps/android/app/build.gradle"), broken)?;
        assert!(check_in(root, false).is_err());
        Ok(())
    }

    #[test]
    fn build_numbers_increment_independently_above_floor_and_published() -> Result<()> {
        let dir = create_fixture("0.2.0", "0.2.0", "0.2.0", "0.2.0")?;
        let root = dir.path();
        assert_eq!(build_number_in(root, Platform::Desktop, &[], 1, None)?, 1);
        assert_eq!(build_number_in(root, Platform::Android, &[], 1, None)?, 3);
        assert_eq!(build_number_in(root, Platform::Ios, &[5, 3], 1, None)?, 6);
        assert_eq!(build_number_in(root, Platform::Tvos, &[5, 8], 2, None)?, 10);
        assert_eq!(build_number_in(root, Platform::Android, &[4], 1, Some(10))?, 10);
        assert!(build_number_in(root, Platform::Android, &[4], 1, Some(4)).is_err());
        Ok(())
    }
}
