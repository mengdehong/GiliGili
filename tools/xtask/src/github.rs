use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io,
    num::NonZeroU64,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

const WORKFLOW: &str = "release.yml";
const ANDROID_INSTALLERS: &str = include_str!("../../../.github/android-installers");
pub const MSIX_NAME: &str = "giligili-windows-x64.msix";

pub(crate) const ARCH_BINARY: &str = "giligili-arch-x64.pkg.tar.zst";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum StagePlatform {
    Desktop,
    Android,
    Ios,
    Tvos,
}

impl StagePlatform {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "desktop" => Ok(Self::Desktop),
            "android" => Ok(Self::Android),
            "ios" => Ok(Self::Ios),
            "tvos" => Ok(Self::Tvos),
            _ => bail!("Unknown release platform: {value}"),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Tvos => "tvos",
        }
    }

    fn meta_artifact(self) -> &'static str {
        match self {
            Self::Desktop => "giligili-build-desktop.json",
            Self::Android => "giligili-build-android.json",
            Self::Ios => "giligili-build-ios.json",
            Self::Tvos => "giligili-build-tvos.json",
        }
    }
}

#[derive(Deserialize)]
struct BuildMeta {
    build: NonZeroU64,
}

#[derive(Deserialize)]
struct RunsPage {
    workflow_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Clone, Deserialize)]
struct Run {
    id: NonZeroU64,
    run_attempt: NonZeroU64,
    path: String,
    event: String,
    status: String,
    conclusion: Option<String>,
    head_branch: Option<String>,
    head_sha: String,
    head_repository: Option<Repository>,
}

impl Clone for Repository {
    fn clone(&self) -> Self {
        Self { full_name: self.full_name.clone() }
    }
}

impl Run {
    fn matches(&self, repository: &str, branch: &str) -> bool {
        self.path.strip_prefix(".github/workflows/") == Some(WORKFLOW)
            && self.event == "workflow_dispatch"
            && self.status == "completed"
            && self.conclusion.as_deref() == Some("success")
            && self.head_branch.as_deref() == Some(branch)
            && valid_commit(&self.head_sha)
            && self
                .head_repository
                .as_ref()
                .is_some_and(|head| head.full_name == repository)
    }
}

#[derive(Deserialize)]
struct ArtifactsPage {
    artifacts: Vec<Artifact>,
}

#[derive(Clone, Deserialize)]
struct Artifact {
    name: String,
    id: Option<NonZeroU64>,
    size_in_bytes: Option<NonZeroU64>,
    expired: Option<bool>,
    digest: Option<String>,
}

struct VerifiedMetadata<'a> {
    id: NonZeroU64,
    size: NonZeroU64,
    digest: &'a str,
}

impl Artifact {
    fn metadata(&self) -> Result<VerifiedMetadata<'_>> {
        let invalid = || format!("Invalid metadata for {}.", self.name);
        ensure!(
            self.expired == Some(false),
            "Artifact is expired or missing expiration status: {}.",
            self.name
        );
        let id = self.id.with_context(invalid)?;
        let size = self.size_in_bytes.with_context(invalid)?;
        let digest = self
            .digest
            .as_deref()
            .and_then(|value| value.strip_prefix("sha256:"))
            .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .with_context(invalid)?;
        Ok(VerifiedMetadata { id, size, digest })
    }
}

pub(crate) fn valid_commit(commit: &str) -> bool {
    commit.len() == 40
        && commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(crate) fn validate_repository(repository: &str) -> Result<()> {
    let valid_segment = |value: &str| {
        !value.is_empty()
            && value != "."
            && value != ".."
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    ensure!(
        repository
            .split_once('/')
            .is_some_and(|(owner, name)| valid_segment(owner) && valid_segment(name)),
        "Expected a GitHub repository in owner/name form."
    );
    Ok(())
}

struct GitHub<'a> {
    repository: &'a str,
    branch: &'a str,
}

impl<'a> GitHub<'a> {
    fn new(repository: &'a str, branch: &'a str) -> Result<Self> {
        validate_repository(repository)?;
        ensure!(!branch.is_empty(), "Expected a GitHub branch.");
        Ok(Self { repository, branch })
    }

    fn api(&self, path: &str) -> Command {
        let mut command = Command::new("gh");
        command.args(["api", "--method", "GET", &format!("repos/{}/{path}", self.repository)]);
        command
    }

    fn successful_runs(&self, commit: &str) -> Result<Vec<Run>> {
        ensure!(valid_commit(commit), "Expected a Git commit SHA.");
        let mut command = self.api(&format!("actions/workflows/{WORKFLOW}/runs"));
        command.args([
            "--paginate",
            "--slurp",
            "-f",
            "event=workflow_dispatch",
            "-f",
            "status=success",
            "-f",
            &format!("branch={}", self.branch),
            "-f",
            &format!("head_sha={commit}"),
            "-f",
            "per_page=100",
        ]);
        let pages: Vec<RunsPage> = json(command, "listing release build runs")?;
        let mut runs: Vec<_> = pages
            .into_iter()
            .flat_map(|page| page.workflow_runs)
            .filter(|run| run.head_sha == commit && run.matches(self.repository, self.branch))
            .collect();
        runs.sort_unstable_by_key(|run| std::cmp::Reverse(run.id));
        Ok(runs)
    }

    fn run(&self, id: NonZeroU64) -> Result<Run> {
        let run: Run = json(self.api(&format!("actions/runs/{id}")), "reading the release build run")?;
        ensure!(
            run.id == id && run.matches(self.repository, self.branch),
            "Run {id} is not a successful release build from {}.",
            self.branch
        );
        Ok(run)
    }

    fn confirm(&self, run: &Run) -> Result<()> {
        let current = self.run(run.id)?;
        ensure!(
            current.run_attempt == run.run_attempt && current.head_sha == run.head_sha,
            "Run {} changed while downloading its artifacts.",
            run.id
        );
        Ok(())
    }

    fn artifacts(&self, run: &Run) -> Result<Vec<Artifact>> {
        let mut command = self.api(&format!("actions/runs/{}/artifacts?per_page=100", run.id));
        command.args(["--paginate", "--slurp"]);
        let pages: Vec<ArtifactsPage> = json(command, "listing release build artifacts")?;
        Ok(pages.into_iter().flat_map(|page| page.artifacts).collect())
    }

    fn download(&self, name: &str, target: &Path, metadata: VerifiedMetadata<'_>) -> Result<()> {
        let file = File::create_new(target).with_context(|| format!("Creating {name}."))?;
        let status = self
            .api(&format!("actions/artifacts/{}/zip", metadata.id))
            .stdout(file)
            .status()
            .with_context(|| format!("Downloading {name}."))?;
        ensure!(status.success(), "Downloading {name} failed ({status}).");
        let mut file = File::open(target)?;
        let mut digest = Sha256::new();
        let size = io::copy(&mut file, &mut digest)?;
        ensure!(size == metadata.size.get(), "Size mismatch for {name}.");
        ensure!(
            format!("{:x}", digest.finalize()).eq_ignore_ascii_case(metadata.digest),
            "SHA-256 mismatch for {name}."
        );
        Ok(())
    }
}

fn output(mut command: Command, operation: &str) -> Result<Vec<u8>> {
    let output = command
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("GitHub: {operation}"))?;
    ensure!(output.status.success(), "GitHub: {operation} failed ({}).", output.status);
    Ok(output.stdout)
}

fn json<T: DeserializeOwned>(command: Command, operation: &str) -> Result<T> {
    serde_json::from_slice(&output(command, operation)?)
        .with_context(|| format!("Invalid GitHub response when {operation}."))
}

fn has_platform_installers(platform: StagePlatform, artifacts: &[Artifact]) -> bool {
    match platform {
        StagePlatform::Desktop | StagePlatform::Android => {
            let installers = if platform == StagePlatform::Desktop {
                include_str!("../../../.github/desktop-installers")
            } else {
                ANDROID_INSTALLERS
            };
            installers
                .lines()
                .all(|name| artifacts.iter().any(|artifact| artifact.name == name))
        }
        StagePlatform::Ios => artifacts.iter().any(|artifact| {
            artifact.name == "giligili-ios-arm64.app.zip" || artifact.name == "giligili-ios-arm64.ipa"
        }),
        StagePlatform::Tvos => artifacts.iter().any(|artifact| {
            artifact.name == "giligili-tvos-arm64.app.zip" || artifact.name == "giligili-tvos-arm64.ipa"
        }),
    }
}

fn artifact_directory(platform: StagePlatform, name: &str) -> Option<&'static str> {
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return None;
    }
    if name == platform.meta_artifact() {
        return Some("meta");
    }
    let (stem, extension) = name.split_once('.')?;
    let package = stem.strip_prefix("giligili-")?;
    match platform {
        StagePlatform::Desktop => match extension {
            "tar.gz" if matches!(package, "aur" | "bin-aur") => Some("aur"),
            "msix" => None,
            _ if package.starts_with("linux-")
                || package.starts_with("macos-")
                || package.starts_with("windows-")
                || package.starts_with("arch-") =>
            {
                Some("release")
            }
            _ => None,
        },
        StagePlatform::Android => {
            ANDROID_INSTALLERS.lines().any(|file| file == name).then_some("release")
        }
        StagePlatform::Ios => {
            (matches!(extension, "app.zip" | "ipa") && package.starts_with("ios-")).then_some("release")
        }
        StagePlatform::Tvos => {
            (matches!(extension, "app.zip" | "ipa") && package.starts_with("tvos-")).then_some("release")
        }
    }
}

fn parse_platforms(input: Option<&str>) -> Result<BTreeSet<StagePlatform>> {
    let Some(raw) = input.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(BTreeSet::from([StagePlatform::Desktop]));
    };
    let mut platforms = BTreeSet::new();
    for item in raw.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        platforms.insert(StagePlatform::parse(item)?);
    }
    ensure!(!platforms.is_empty(), "Specify at least one platform to stage.");
    Ok(platforms)
}

fn read_build_meta(staging: &Path, platform: StagePlatform) -> Option<u64> {
    let path = staging.join("meta").join(platform.meta_artifact());
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str::<BuildMeta>(&text)
        .ok()
        .map(|meta| meta.build.get())
}

pub fn stage(
    repository: &str,
    branch: &str,
    commit: &str,
    destination: &Path,
    platforms_arg: Option<&str>,
) -> Result<()> {
    fn check_destination(destination: &Path) -> Result<()> {
        match fs::symlink_metadata(destination) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).with_context(|| format!("Checking {}.", destination.display())),
            Ok(_) => bail!("Destination already exists: {}.", destination.display()),
        }
    }

    let platforms = parse_platforms(platforms_arg)?;
    ensure!(destination.file_name().is_some(), "Expected a staging destination directory.");
    check_destination(destination)?;
    let github = GitHub::new(repository, branch)?;
    let runs = github.successful_runs(commit)?;

    let mut artifact_cache: BTreeMap<NonZeroU64, Vec<Artifact>> = BTreeMap::new();
    let mut selected: BTreeMap<StagePlatform, Run> = BTreeMap::new();
    for &platform in &platforms {
        for run in &runs {
            let artifacts = match artifact_cache.entry(run.id) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(github.artifacts(run)?)
                }
            };
            if has_platform_installers(platform, artifacts) {
                eprintln!(
                    "Using build run {}, attempt {}, for {} ({commit}).",
                    run.id,
                    run.run_attempt,
                    platform.as_str()
                );
                selected.insert(platform, run.clone());
                break;
            }
        }
        ensure!(
            selected.contains_key(&platform),
            "No successful {} build for {commit} on {}.",
            platform.as_str(),
            branch
        );
    }

    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = tempfile::Builder::new()
        .prefix(".giligili-release-")
        .tempdir_in(parent)?;
    let staging = temp.path().join("packages");
    let mut store = false;
    let mut confirmed_runs = BTreeSet::new();

    for (&platform, run) in &selected {
        let Some(artifacts) = artifact_cache.get(&run.id) else {
            continue;
        };
        if platform == StagePlatform::Desktop {
            store = artifacts.iter().any(|artifact| artifact.name == MSIX_NAME);
        }
        for artifact in artifacts {
            let name = &artifact.name;
            let Some(directory) = artifact_directory(platform, name) else {
                continue;
            };
            let folder = staging.join(directory);
            fs::create_dir_all(&folder)?;
            let target = folder.join(name);
            if !target.exists() {
                github.download(name, &target, artifact.metadata()?)?;
            }
        }
        if confirmed_runs.insert(run.id) {
            github.confirm(run)?;
        }
    }

    ensure!(staging.join("release").is_dir(), "No release packages staged for {commit}.");
    check_destination(destination)?;
    fs::rename(&staging, destination)
        .with_context(|| format!("Staging packages in {}.", destination.display()))?;

    let platform_list: Vec<_> = platforms.iter().map(|p| p.as_str()).collect();
    println!("platforms={}", platform_list.join(","));
    for platform in [
        StagePlatform::Desktop,
        StagePlatform::Android,
        StagePlatform::Ios,
        StagePlatform::Tvos,
    ] {
        println!("{}={}", platform.as_str(), platforms.contains(&platform));
        if let Some(build) = read_build_meta(destination, platform) {
            println!("{}_build={build}", platform.as_str());
        } else {
            println!("{}_build=", platform.as_str());
        }
    }
    if let Some(desktop_run) = selected.get(&StagePlatform::Desktop) {
        println!("build_run={}:{}", desktop_run.id, desktop_run.run_attempt);
    } else {
        println!("build_run=");
    }
    println!("store={store}");
    let aur = platforms.contains(&StagePlatform::Desktop)
        && destination.join("release").join(ARCH_BINARY).is_file()
        && ["giligili", "giligili-bin"]
            .iter()
            .all(|name| destination.join("aur").join(format!("{name}-aur.tar.gz")).is_file());
    println!("aur={aur}");
    Ok(())
}

pub fn fetch_msix(
    repository: &str,
    branch: &str,
    id: NonZeroU64,
    expected_attempt: Option<NonZeroU64>,
    destination: &Path,
) -> Result<Vec<u8>> {
    let github = GitHub::new(repository, branch)?;
    let run = github.run(id)?;
    ensure!(
        expected_attempt.is_none_or(|expected| expected == run.run_attempt),
        "Run {id} is no longer at its expected attempt."
    );
    let artifacts = github.artifacts(&run)?;
    let mut packages = artifacts.iter().filter(|artifact| artifact.name == MSIX_NAME);
    let package = packages
        .next()
        .with_context(|| format!("Run {id} lacks {MSIX_NAME}."))?;
    ensure!(packages.next().is_none(), "Run {id} has multiple {MSIX_NAME} artifacts.");
    github.download(MSIX_NAME, destination, package.metadata()?)?;
    github.confirm(&run)?;
    let mut command = github.api(&format!("contents/Cargo.toml?ref={}", run.head_sha));
    command.args(["-H", "Accept: application/vnd.github.raw+json"]);
    output(command, "reading the build workspace manifest")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_release_requires_both_arm64_installers_in_one_build() -> Result<()> {
        let apks: Vec<Artifact> = serde_json::from_value(serde_json::json!([
            {"name": "giligili-android.apk"},
            {"name": "giligili-android-tv.apk"},
            {"name": "giligili-android-universal.apk"}
        ]))?;
        assert!(has_platform_installers(StagePlatform::Android, &apks[..2]));
        assert!(!has_platform_installers(StagePlatform::Android, &apks[..1]));
        assert!(!has_platform_installers(StagePlatform::Android, &apks[1..]));
        Ok(())
    }

    #[test]
    fn platform_artifact_routing_isolates_desktop_and_mobile_packages() {
        assert_eq!(
            artifact_directory(StagePlatform::Desktop, "giligili-macos-arm64.dmg"),
            Some("release")
        );
        assert_eq!(artifact_directory(StagePlatform::Desktop, "giligili-aur.tar.gz"), Some("aur"));
        assert_eq!(artifact_directory(StagePlatform::Desktop, "giligili-windows-x64.msix"), None);
        assert_eq!(
            artifact_directory(StagePlatform::Desktop, "giligili-android-universal.apk"),
            None
        );
        assert_eq!(
            artifact_directory(StagePlatform::Android, "giligili-android-universal.apk"),
            None
        );
        assert_eq!(
            artifact_directory(StagePlatform::Android, "giligili-android-tv.apk"),
            Some("release")
        );
        assert_eq!(
            artifact_directory(StagePlatform::Android, "giligili-build-android.json"),
            Some("meta")
        );
        assert_eq!(
            artifact_directory(StagePlatform::Ios, "giligili-ios-arm64.app.zip"),
            Some("release")
        );
        assert_eq!(
            artifact_directory(StagePlatform::Tvos, "giligili-tvos-arm64.ipa"),
            Some("release")
        );
    }
}
