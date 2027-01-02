import re
import shutil
from pathlib import Path
from tempfile import TemporaryDirectory

from . import ROOT, SCRIPTS, ensure, version_parts, workspace_version
from .github import ARCH_BINARY, digest, valid_commit, validate_repository
from .process import execute, read


def fields(info, key):
    prefix = key + " = "
    return [
        line[len(prefix) :]
        for line in map(str.strip, info.splitlines())
        if line.startswith(prefix)
    ]


def field(info, key):
    values = fields(info, key)
    ensure(values, f"Missing {key}")
    ensure(len(values) == 1, f"Duplicate {key}")
    return values[0]


def dependencies(info, pkgver):
    ensure(
        field(info, "pkgname") == "giligili"
        and field(info, "pkgver").startswith(pkgver + "-"),
        "Unexpected Arch package name or version",
    )
    result = []
    for dep in fields(info, "depend"):
        ensure(
            re.fullmatch(r"[a-zA-Z0-9@._+][a-zA-Z0-9@._+:<=>-]*", dep),
            "Invalid package dependency",
        )
        result.append(f"'{dep}'" if re.search("[<=>]", dep) else dep)
    return " ".join(result)


def recipe(directory, archive):
    info = read("makepkg", "--printsrcinfo", cwd=directory)
    (directory / ".SRCINFO").write_bytes(info.encode())
    execute("tar", "-czf", archive, "PKGBUILD", ".SRCINFO", cwd=directory)


def build(url, commit, output, deps_only):
    version = workspace_version((ROOT / "Cargo.toml").read_bytes())
    pkgver = version.replace("-", "", 1).replace("-", ".")

    def render(name):
        template = (SCRIPTS / "aur" / name).read_text("utf-8")
        return (
            template.replace("@homepage@", "https://giligili.wenmou.top/")
            .replace("@repository@", url)
            .replace("@version@", pkgver)
        )

    with TemporaryDirectory() as tmp:
        directory = Path(tmp)
        (directory / "PKGBUILD").write_bytes(
            render("PKGBUILD")
            .replace("@commit@", commit)
            .replace(
                "cargo run --frozen -p xtask -- build-libmpv",
                "scripts/xtask build-libmpv",
            )
            .encode()
        )
        make = ["makepkg", "--syncdeps", "--noconfirm"]
        if deps_only:
            return execute(*make, "--nobuild", "--noextract", cwd=directory)
        recipe(directory, output / "giligili-aur.tar.gz")
        execute(*make, cwd=directory, env={"ZSTD_CLEVEL": "19"})
        packages = list(directory.glob("*.pkg.tar.zst"))
        ensure(len(packages) == 1, "Expected exactly one Arch package")
        package = packages[0]
        deps = dependencies(read("bsdtar", "-xOf", package, ".PKGINFO"), pkgver)
        binary = (
            render("PKGBUILD.bin")
            .replace("@tag_version@", "$pkgver" if version == pkgver else version)
            .replace("@depends@", deps)
            .replace("@sha256@", digest(package))
        )
        with TemporaryDirectory() as staging:
            (Path(staging) / "PKGBUILD").write_bytes(binary.encode())
            recipe(Path(staging), output / "giligili-bin-aur.tar.gz")
        shutil.copy(package, output / ARCH_BINARY)


def version(info):
    epoch = field(info, "epoch") + ":" if fields(info, "epoch") else ""
    return f"{epoch}{field(info, 'pkgver')}-{field(info, 'pkgrel')}"


def unpack(path):
    names = read("tar", "-tzf", path).splitlines()
    ensure(sorted(names) == [".SRCINFO", "PKGBUILD"], "Unexpected AUR archive entries")
    return tuple(read("tar", "-xOzf", path, name) for name in ("PKGBUILD", ".SRCINFO"))


def validate(info, name, url, commit, tag, checksum):
    ensure(
        field(info, "pkgbase") == name
        and field(info, "pkgname") == name
        and tag == "v" + field(info, "pkgver"),
        f"Unexpected package name or version for {name}",
    )
    source = field(info, "source")
    if name == "giligili":
        ensure(
            source == f"giligili::git+{url}.git#commit={commit}",
            "Unexpected release commit",
        )
    else:
        ensure(
            source.endswith(f"::{url}/releases/download/{tag}/{ARCH_BINARY}")
            and field(info, "sha256sums") == checksum,
            "Binary does not match published package",
        )


def push(checkout, incoming, contents, info):
    (checkout / "PKGBUILD").write_bytes(contents.encode())
    (checkout / ".SRCINFO").write_bytes(info.encode())
    execute("git", "add", "--", "PKGBUILD", ".SRCINFO", cwd=checkout)
    execute(
        "git",
        "-c",
        "user.name=github-actions[bot]",
        "-c",
        "user.email=41898282+github-actions[bot]@users.noreply.github.com",
        "commit",
        "-m",
        f"Update {checkout.name} to {incoming}",
        cwd=checkout,
    )
    execute("git", "push", "origin", "HEAD:refs/heads/master", cwd=checkout)
    remote = read(
        "git", "ls-remote", "--exit-code", "origin", "refs/heads/master", cwd=checkout
    )
    head = read("git", "rev-parse", "HEAD", cwd=checkout)
    ensure(
        remote.split()[:1] == [head.strip()],
        f"{checkout.name} remote does not match pushed commit",
    )


def publish(url, commit, assets, tag, dry_run):
    try:
        ensure(tag.startswith("v"), "Expected a stable release tag")
        version_parts(tag[1:], stable=True)
    except ValueError:
        raise ValueError("Expected a stable release tag") from None
    checksum = digest(assets / ARCH_BINARY)
    prefix = "https://aur.archlinux.org" if dry_run else "ssh://aur@aur.archlinux.org"
    with TemporaryDirectory() as tmp:
        updates = []
        for name in ("giligili", "giligili-bin"):
            contents, info = unpack(assets / f"{name}-aur.tar.gz")
            validate(info, name, url, commit, tag, checksum)
            checkout = Path(tmp) / name
            execute(
                "git",
                "clone",
                "--quiet",
                "--branch",
                "master",
                "--single-branch",
                f"{prefix}/{name}.git",
                checkout,
            )
            existing = (checkout / ".SRCINFO").read_bytes().decode()
            current, incoming = version(existing), version(info)
            comparison = int(read("vercmp", current, incoming))
            if comparison > 0:
                print(f"Keeping newer {name} {current}")
            elif comparison == 0:
                ensure(
                    info == existing
                    and contents == (checkout / "PKGBUILD").read_bytes().decode(),
                    f"{name} {incoming} already exists with different packaging",
                )
                print(f"{name} {incoming} already published")
            else:
                print(f"{name} can update from {current} to {incoming}")
                updates.append((checkout, incoming, contents, info))
        if not dry_run:
            for update in updates:
                push(*update)


def run(args):
    ensure(
        len(args) >= 4,
        "Usage: xtask aur <deps|build|dry-run|publish> <owner/repository> <commit> <directory> [stable tag]",
    )
    action, repository, commit, directory, *rest = args
    validate_repository(repository)
    ensure(valid_commit(commit), "Invalid commit SHA")
    output = Path(directory).resolve(strict=True)
    ensure(output.is_dir(), "Expected a directory")
    url = f"https://github.com/{repository}"
    if action in ("deps", "build") and not rest:
        build(url, commit, output, action == "deps")
    elif action in ("dry-run", "publish") and len(rest) == 1:
        publish(url, commit, output, rest[0], action == "dry-run")
    else:
        raise ValueError("Invalid AUR operation or arguments")
