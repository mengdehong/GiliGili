import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from . import ROOT, ensure

MSIX_NAME = "giligili-windows-x64.msix"
ARCH_BINARY = "giligili-arch-x64.pkg.tar.zst"
PLATFORMS = ("desktop", "android", "ios", "tvos")


def valid_commit(commit):
    return isinstance(commit, str) and bool(re.fullmatch("[0-9a-f]{40}", commit))


def validate_repository(repository):
    parts = repository.split("/")
    ensure(
        len(parts) == 2
        and all(
            part not in (".", "..") and re.fullmatch(r"[A-Za-z0-9._-]+", part)
            for part in parts
        ),
        "Expected a GitHub repository in owner/name form.",
    )


def positive(value):
    return type(value) is int and 0 < value < 2**64


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def metadata(artifact):
    name = artifact["name"]
    ensure(
        artifact.get("expired") is False,
        f"Artifact is expired or missing expiration status: {name}.",
    )
    checksum = artifact.get("digest")
    ensure(
        positive(artifact.get("id"))
        and positive(artifact.get("size_in_bytes"))
        and isinstance(checksum, str)
        and re.fullmatch("sha256:[0-9a-fA-F]{64}", checksum),
        f"Invalid metadata for {name}.",
    )
    return artifact["id"], artifact["size_in_bytes"], checksum[7:].lower()


class GitHub:
    def __init__(self, repository, branch):
        validate_repository(repository)
        ensure(branch, "Expected a GitHub branch.")
        self.repository = repository
        self.branch = branch

    def api(self, path, operation, *args, stdout=subprocess.PIPE):
        try:
            result = subprocess.run(
                [
                    "gh",
                    "api",
                    "--method",
                    "GET",
                    f"repos/{self.repository}/{path}",
                    *args,
                ],
                stdout=stdout,
                check=False,
            )
        except OSError as error:
            raise RuntimeError(f"{operation}: {error}") from error
        ensure(
            result.returncode == 0,
            f"{operation} failed (exit status: {result.returncode}).",
        )
        return result.stdout

    def request(self, path, operation, *args, collection=None):
        flags = ["--paginate", "--slurp"] if collection else []
        raw = self.api(path, f"GitHub: {operation}", *flags, *args)
        invalid = f"Invalid GitHub response when {operation}."
        try:
            data = json.loads(raw)
        except ValueError:
            raise ValueError(invalid) from None
        if not collection:
            ensure(isinstance(data, dict), invalid)
            return data
        ensure(isinstance(data, list), invalid)
        items = []
        for page in data:
            ensure(
                isinstance(page, dict) and isinstance(page.get(collection), list),
                invalid,
            )
            for item in page[collection]:
                ensure(isinstance(item, dict), invalid)
                if collection == "artifacts":
                    ensure(isinstance(item.get("name"), str), invalid)
                items.append(item)
        return items

    def matches(self, run):
        repo = run.get("head_repository")
        return (
            positive(run.get("id"))
            and positive(run.get("run_attempt"))
            and run.get("path") == ".github/workflows/release.yml"
            and run.get("event") == "workflow_dispatch"
            and run.get("status") == "completed"
            and run.get("conclusion") == "success"
            and run.get("head_branch") == self.branch
            and valid_commit(run.get("head_sha"))
            and isinstance(repo, dict)
            and repo.get("full_name") == self.repository
        )

    def successful_runs(self, commit):
        ensure(valid_commit(commit), "Expected a Git commit SHA.")
        runs = self.request(
            "actions/workflows/release.yml/runs",
            "listing release build runs",
            "-f",
            "event=workflow_dispatch",
            "-f",
            "status=success",
            "-f",
            f"branch={self.branch}",
            "-f",
            f"head_sha={commit}",
            "-f",
            "per_page=100",
            collection="workflow_runs",
        )
        return sorted(
            (run for run in runs if self.matches(run) and run["head_sha"] == commit),
            key=lambda run: run["id"],
            reverse=True,
        )

    def run(self, run_id):
        run = self.request(f"actions/runs/{run_id}", "reading the release build run")
        ensure(
            self.matches(run) and run["id"] == run_id,
            f"Run {run_id} is not a successful release build from {self.branch}.",
        )
        return run

    def confirm(self, run):
        current = self.run(run["id"])
        ensure(
            current["run_attempt"] == run["run_attempt"]
            and current["head_sha"] == run["head_sha"],
            f"Run {run['id']} changed while downloading its artifacts.",
        )

    def artifacts(self, run_id):
        return self.request(
            f"actions/runs/{run_id}/artifacts?per_page=100",
            "listing release build artifacts",
            collection="artifacts",
        )

    def download(self, artifact, target):
        name = artifact["name"]
        identifier, size, checksum = metadata(artifact)
        with target.open("xb") as file:
            self.api(
                f"actions/artifacts/{identifier}/zip",
                f"Downloading {name}",
                stdout=file,
            )
        ensure(target.stat().st_size == size, f"Size mismatch for {name}.")
        ensure(digest(target) == checksum, f"SHA-256 mismatch for {name}.")


def installers(platform):
    return (ROOT / ".github" / f"{platform}-installers").read_text("utf-8").splitlines()


def has_platform_installers(platform, artifacts):
    names = {a["name"] for a in artifacts}
    if platform in ("ios", "tvos"):
        return any(
            f"giligili-{platform}-arm64.{ext}" in names for ext in ("app.zip", "ipa")
        )
    for name in installers(platform):
        if name not in names:
            return False
        if platform == "desktop":
            stem, dot, ext = name.rpartition(".")
            if not dot or (ext == "exe" and f"{stem}.portable.zip" not in names):
                return False
            if any(f"{stem}-{mode}.ggf" not in names for mode in ("tui", "web")):
                return False
    return True


def artifact_directory(platform, name):
    if not re.fullmatch(r"giligili-[A-Za-z0-9._-]+", name):
        return None
    if name == f"giligili-build-{platform}.json":
        return "meta"
    package, dot, ext = name.removeprefix("giligili-").partition(".")
    if not dot:
        return None
    if platform == "desktop":
        if ext == "tar.gz" and package in ("aur", "bin-aur"):
            return "aur"
        if ext != "msix" and package.startswith(
            ("linux-", "macos-", "windows-", "arch-")
        ):
            return "release"
    elif platform == "android":
        if name in installers(platform):
            return "release"
    elif package.startswith(platform + "-") and ext in ("app.zip", "ipa"):
        return "release"


def parse_platforms(raw):
    if not raw or not raw.strip():
        return ["desktop"]
    selected = set()
    for item in raw.split(","):
        if item := item.strip():
            ensure(item in PLATFORMS, f"Unknown release platform: {item}")
            selected.add(item)
    ensure(selected, "Specify at least one platform to stage.")
    return [p for p in PLATFORMS if p in selected]


def read_build_meta(destination, platform):
    try:
        build = json.loads(
            (destination / "meta" / f"giligili-build-{platform}.json").read_bytes()
        )["build"]
        return build if positive(build) else ""
    except (OSError, KeyError, ValueError, TypeError):
        return ""


def check_destination(path):
    try:
        path.lstat()
    except FileNotFoundError:
        return
    raise ValueError(f"Destination already exists: {path}.")


def stage(repository, branch, commit, destination, platforms_arg=None):
    platforms = parse_platforms(platforms_arg)
    ensure(
        destination.name and destination.name != "..",
        "Expected a staging destination directory.",
    )
    check_destination(destination)
    github = GitHub(repository, branch)
    runs = github.successful_runs(commit)
    cache = {}
    selected = {}
    for platform in platforms:
        for run in runs:
            identifier = run["id"]
            if identifier not in cache:
                cache[identifier] = github.artifacts(identifier)
            if has_platform_installers(platform, cache[identifier]):
                print(
                    f"Using build run {identifier}, attempt {run['run_attempt']}, for {platform} ({commit}).",
                    file=sys.stderr,
                )
                selected[platform] = run
                break
        ensure(
            platform in selected,
            f"No successful {platform} build for {commit} on {branch}.",
        )

    store = False
    confirmed = set()
    with TemporaryDirectory(prefix=".giligili-release-", dir=destination.parent) as tmp:
        staging = Path(tmp) / "packages"
        for platform, run in selected.items():
            identifier = run["id"]
            for artifact in cache[identifier]:
                name = artifact["name"]
                if platform == "desktop" and name == MSIX_NAME:
                    store = True
                if folder := artifact_directory(platform, name):
                    target = staging / folder / name
                    target.parent.mkdir(parents=True, exist_ok=True)
                    if not target.exists():
                        github.download(artifact, target)
            if identifier not in confirmed:
                github.confirm(run)
                confirmed.add(identifier)
        ensure(
            (staging / "release").is_dir(), f"No release packages staged for {commit}."
        )
        check_destination(destination)
        staging.rename(destination)
    print("platforms=" + ",".join(platforms))
    for platform in PLATFORMS:
        print(f"{platform}={str(platform in selected).lower()}")
        print(f"{platform}_build={read_build_meta(destination, platform)}")
    desktop = selected.get("desktop")
    print(
        f"build_run={desktop['id']}:{desktop['run_attempt']}"
        if desktop
        else "build_run="
    )
    print(f"store={str(store).lower()}")
    aur = (
        "desktop" in selected
        and (destination / "release" / ARCH_BINARY).is_file()
        and all(
            (destination / "aur" / f"{name}-aur.tar.gz").is_file()
            for name in ("giligili", "giligili-bin")
        )
    )
    print(f"aur={str(aur).lower()}")


def fetch_msix(repository, branch, run_id, expected_attempt, destination):
    github = GitHub(repository, branch)
    run = github.run(run_id)
    ensure(
        expected_attempt is None or expected_attempt == run["run_attempt"],
        f"Run {run_id} is no longer at its expected attempt.",
    )
    packages = [a for a in github.artifacts(run_id) if a["name"] == MSIX_NAME]
    ensure(packages, f"Run {run_id} lacks {MSIX_NAME}.")
    ensure(len(packages) == 1, f"Run {run_id} has multiple {MSIX_NAME} artifacts.")
    github.download(packages[0], destination)
    github.confirm(run)
    return github.api(
        f"contents/Cargo.toml?ref={run['head_sha']}",
        "GitHub: reading the build workspace manifest",
        "-H",
        "Accept: application/vnd.github.raw+json",
    )
