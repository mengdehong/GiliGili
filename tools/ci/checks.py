import os
import py_compile
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from tempfile import TemporaryDirectory

from . import arch, scope

TOOLS = ("tools/ci", "tools/packaging", "tools/bench")
ANDROID = "aarch64-linux-android"


def pre_push_groups(jobs):
    groups = []
    if jobs & scope.DESKTOP:
        groups.append("desktop")
    if "mobile" in jobs:
        groups.append("mobile")
    if "tui" in jobs:
        groups.append("tui")
    if jobs & scope.BENCH:
        groups.append("bench")
    return groups


def check_args(group, mode, has_tui=True, has_android_target=False):
    if mode not in {"fmt", "clippy"}:
        raise ValueError(f"Unknown check mode {mode}")
    fmt = mode == "fmt"
    flags = ["--locked", "--all-targets", "--no-deps", "--", "-D", "warnings"]
    if group == "bench":
        return []
    if group == "desktop":
        return [
            ["--all", "--check"]
            if fmt
            else [
                "--profile",
                "ci",
                "--locked",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ]
        ]
    if group == "tui":
        if not has_tui:
            return []
        options = ["--check"] if fmt else flags
        return [["--manifest-path", "apps/tui/Cargo.toml", *options]]
    if group == "web":
        manifests = (
            "apps/web/server/Cargo.toml",
            "apps/web/demo/Cargo.toml",
            "apps/web/nsh/Cargo.toml",
        )
        options = ["--check"] if fmt else flags
        return [["--manifest-path", m, *options] for m in manifests]
    if group != "mobile":
        raise ValueError(f"Unknown check group {group}")
    mpv = "apps/mobile/mpv/Cargo.toml"
    mobile = "apps/mobile/Cargo.toml"
    if fmt:
        return [
            ["--manifest-path", mpv, "--check"],
            ["--manifest-path", "ui/nsh/widgets/Cargo.toml", "--check"],
            [
                "--manifest-path",
                mobile,
                "--check",
                "-p",
                "nsh-client",
                "-p",
                "mobile-client",
                "-p",
                "ui-nsh",
                "-p",
                "giligili-android",
                "-p",
                "giligili-tvos",
                "-p",
                "native-overlay",
            ],
        ]
    calls = [
        ["--manifest-path", mpv, *flags],
        [
            "--manifest-path",
            "ui/nsh/widgets/Cargo.toml",
            "--all-targets",
            "--no-deps",
            "--",
            "-D",
            "warnings",
        ],
        ["--manifest-path", mobile, "--workspace", *flags],
        [
            "--manifest-path",
            mobile,
            "-p",
            "ui-nsh",
            "--features",
            "screenshots",
            *flags,
        ],
    ]
    if has_android_target:
        for args in (
            [mpv],
            [mobile, "-p", "giligili-android", "-p", "native-overlay"],
            [mobile, "-p", "giligili-android", "--features", "screenshots"],
        ):
            calls.append(
                [
                    "--manifest-path",
                    *args,
                    "--target",
                    ANDROID,
                    "--locked",
                    "--no-deps",
                    "--",
                    "-D",
                    "warnings",
                ]
            )
    return calls


def output(*args, cwd=None):
    return (
        subprocess.check_output(args, cwd=cwd, stderr=subprocess.PIPE).decode().strip()
    )


def has_target(rustc):
    try:
        sysroot = output(rustc, "--print", "sysroot")
    except (OSError, subprocess.CalledProcessError, UnicodeError):
        return False
    return (Path(sysroot) / "lib/rustlib" / ANDROID).is_dir()


def execute(args, work, env):
    print(" ".join(args), flush=True)
    subprocess.run(args, cwd=work, env=env, check=True)


def python_checks(mode, work, env, tools=TOOLS):
    paths = [name for name in tools if (work / name).is_dir()]
    if not paths:
        return
    print("py_compile", *paths, flush=True)
    with TemporaryDirectory() as directory:
        bytecode = str(Path(directory) / "check.pyc")
        for name in paths:
            for parent, dirs, files in os.walk(work / name):
                dirs[:] = [
                    d
                    for d in dirs
                    if not d.startswith(".") and d not in {"target", "__pycache__"}
                ]
                for file in sorted(files):
                    if file.endswith(".py"):
                        try:
                            py_compile.compile(
                                str(Path(parent) / file), cfile=bytecode, doraise=True
                            )
                        except py_compile.PyCompileError as exc:
                            raise ValueError(str(exc)) from exc
    if shutil.which("ruff", path=env.get("PATH")):
        flags = (
            ["format", "--check"]
            if mode == "fmt"
            else ["check", "--target-version", "py311"]
        )
        execute(["ruff", *flags, *paths], work, dict(env, RUFF_NO_CACHE="true"))


@dataclass
class Snapshot:
    root: Path
    work: Path
    cache: Path
    toolchain: Path | None
    env: dict


def check(group, mode, snapshot=None):
    work = snapshot.work if snapshot else Path(".")
    env = snapshot.env.copy() if snapshot else os.environ.copy()
    rustc = "rustc"
    if snapshot and snapshot.toolchain:
        rustc = snapshot.toolchain / "bin/rustc"
        env["PATH"] = str(snapshot.toolchain / "bin") + os.pathsep + env.get("PATH", "")
        if sys.platform == "darwin":
            key = "DYLD_FALLBACK_LIBRARY_PATH"
            env[key] = str(snapshot.toolchain / "lib") + os.pathsep + env.get(key, "")
        env["CARGO_TARGET_DIR"] = str(snapshot.cache / group)
        if group == "mobile":
            env["CARGO_HOME"] = str(snapshot.root / "outputs/mobile/toolchains/cargo")
    calls = check_args(
        group,
        mode,
        not snapshot or (work / "apps/tui/Cargo.toml").is_file(),
        group == "mobile" and mode == "clippy" and has_target(rustc),
    )
    if group == "bench":
        python_checks(mode, work, env)
    for args in calls:
        execute(["cargo", mode, *args], work, env)


def export(repo, revision, dest, env):
    dest.mkdir(parents=True, exist_ok=True)
    with subprocess.Popen(
        ["git", "archive", revision], cwd=repo, env=env, stdout=subprocess.PIPE
    ) as archive:
        try:
            tar = subprocess.run(
                ["tar", "-mxf", "-", "-C", dest], stdin=archive.stdout, check=False
            )
        finally:
            archive.stdout.close()
        if archive.wait():
            raise ValueError(f"Cannot export {revision}")
        tar.check_returncode()


def prepare_mobile(root, work, env):
    sources = Path("outputs/mobile/build/sources")
    runtime = work / sources / "nsh-runtime"
    revision = (work / "scripts/mobile/nsh.rev").read_text(encoding="utf-8").strip()
    source = root / sources / "nsh"
    if not source.is_dir():
        raise ValueError(
            f"NSH {revision} missing. Run scripts/mobile/dev host-setup on Linux or scripts/mobile/tvos setup on Mac."
        )
    export(source, revision, runtime, env)
    subprocess.run(
        [
            "git",
            "apply",
            "--no-index",
            work / "patches/nsh/android-bridge-diagnostics.patch",
        ],
        cwd=runtime,
        env=env,
        check=True,
    )


def check_revision(root, head, groups, env):
    import fcntl

    print(f"pre-push {head[:10]}: {', '.join(groups)}", flush=True)
    cache = root / "target/pre-push"
    cache.mkdir(parents=True, exist_ok=True)
    with (cache / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        work = cache / "source"
        if work.is_symlink():
            raise ValueError(f"Invalid pre-push cache: {work}")
        with TemporaryDirectory() as directory:
            source = Path(directory).resolve()
            export(".", head, source, env)
            sync = ["rsync", "-rlc", "--delete"]
            if "mobile" in groups:
                prepare_mobile(root, source, env)
            else:
                sync.append("--exclude=/outputs/mobile")
            subprocess.run([*sync, str(source) + "/", work], check=True)
        toolchain = None
        if groups != ["bench"]:
            cargo = Path(output("rustup", "which", "cargo", cwd=work))
            if len(cargo.parents) < 2:
                raise ValueError("Missing Rust toolchain directory")
            toolchain = cargo.parents[1]
        snapshot = Snapshot(root, work, cache, toolchain, env)
        if groups != ["bench"]:
            arch.run(work)
        for mode in ("fmt", "clippy"):
            for group in groups:
                check(group, mode, snapshot)
            if "desktop" in groups and "bench" not in groups:
                python_checks(mode, work, env, TOOLS[:2])


def pre_push():
    pending = {}
    for line in sys.stdin:
        fields = line.split()
        if len(fields) != 4:
            raise ValueError("Invalid pre-push input")
        local, remote = fields[1], fields[3]
        if local.strip("0"):
            head = output("git", "rev-parse", f"{local}^{{commit}}")
            jobs, _ = scope.changes(remote, head, True)
            pending.setdefault(head, set()).update(jobs)
    root = (
        Path(output("git", "rev-parse", "--git-common-dir")).resolve(strict=True).parent
    )
    env = os.environ.copy()
    for key in output("git", "rev-parse", "--local-env-vars").splitlines():
        env.pop(key, None)
    for head, jobs in sorted(pending.items()):
        groups = pre_push_groups(jobs)
        if groups:
            check_revision(root, head, groups, env)
