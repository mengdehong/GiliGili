use crate::{
    output, run,
    scope::{self, Jobs},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub struct Snapshot<'a> {
    root: &'a Path,
    work: &'a Path,
    cache: &'a Path,
    toolchain: &'a Path,
    git_vars: &'a str,
}

pub fn check(group: &str, mode: &str, snapshot: Option<&Snapshot<'_>>) -> Result<()> {
    let cargo = |args: &[&str]| {
        println!("cargo {mode} {}", args.join(" "));
        let mut command = Command::new("cargo");
        if let Some(snapshot) = snapshot {
            for key in snapshot.git_vars.lines() {
                command.env_remove(key);
            }
            let prepend_path = |command: &mut Command, name: &str, dir: &str| -> Result<()> {
                let existing = env::var_os(name);
                let paths = std::iter::once(snapshot.toolchain.join(dir))
                    .chain(existing.iter().flat_map(env::split_paths));
                command.env(name, env::join_paths(paths)?);
                Ok(())
            };
            prepend_path(&mut command, "PATH", "bin")?;
            #[cfg(target_os = "macos")]
            prepend_path(&mut command, "DYLD_FALLBACK_LIBRARY_PATH", "lib")?;
            command
                .current_dir(snapshot.work)
                .env("CARGO_TARGET_DIR", snapshot.cache.join(group));
            if group == "mobile" {
                command.env("CARGO_HOME", snapshot.root.join("outputs/mobile/toolchains/cargo"));
            }
        }
        run(command.arg(mode).args(args))
    };
    if group == "bench" {
        if mode == "fmt" {
            cargo(&["--manifest-path", "tools/bench/Cargo.toml", "--check"])?;
        } else {
            cargo(&[
                "--profile",
                "ci",
                "--manifest-path",
                "tools/bench/Cargo.toml",
                "--locked",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ])?;
        }
        return Ok(());
    }
    if group == "desktop" {
        if mode == "fmt" {
            cargo(&["--all", "--check"])?;
        } else {
            cargo(&[
                "--profile",
                "ci",
                "--locked",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ])?;
        }
    } else {
        let mpv = "apps/mobile/mpv/Cargo.toml";
        let mobile = "apps/mobile/Cargo.toml";
        if mode == "fmt" {
            cargo(&["--manifest-path", mpv, "--check"])?;
            cargo(&["--manifest-path", "ui/nsh/widgets/Cargo.toml", "--check"])?;
            cargo(&[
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
            ])?;
        } else {
            for args in [
                &[mpv][..],
                &[mobile, "-p", "ui-nsh-widgets"],
                &[mobile, "--workspace"],
                &[mobile, "-p", "ui-nsh", "--features", "screenshots"],
            ] {
                cargo(
                    &[
                        &["--manifest-path"][..],
                        args,
                        &["--locked", "--all-targets", "--no-deps", "--", "-D", "warnings"],
                    ]
                    .concat(),
                )?;
            }
            if has_target("aarch64-linux-android", snapshot) {
                for args in [
                    &[mpv, "--target", "aarch64-linux-android"][..],
                    &[
                        mobile,
                        "-p",
                        "giligili-android",
                        "-p",
                        "native-overlay",
                        "--target",
                        "aarch64-linux-android",
                    ],
                    &[
                        mobile,
                        "-p",
                        "giligili-android",
                        "--features",
                        "screenshots",
                        "--target",
                        "aarch64-linux-android",
                    ],
                ] {
                    cargo(
                        &[
                            &["--manifest-path"][..],
                            args,
                            &["--locked", "--no-deps", "--", "-D", "warnings"],
                        ]
                        .concat(),
                    )?;
                }
            }
        }
    }
    if group == "desktop" && snapshot.is_none_or(|s| s.work.join("tools/ci/Cargo.toml").is_file()) {
        if mode == "fmt" {
            cargo(&["--manifest-path", "tools/ci/Cargo.toml", "--check"])?;
        } else {
            cargo(&[
                "--manifest-path",
                "tools/ci/Cargo.toml",
                "--locked",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ])?;
        }
    }
    Ok(())
}

fn has_target(target: &str, snapshot: Option<&Snapshot<'_>>) -> bool {
    let rustc = snapshot.map_or_else(|| PathBuf::from("rustc"), |s| s.toolchain.join("bin/rustc"));
    let Ok(bytes) = output(Command::new(rustc).args(["--print", "sysroot"])) else {
        return false;
    };
    let Ok(sysroot) = String::from_utf8(bytes) else {
        return false;
    };
    Path::new(sysroot.trim()).join("lib/rustlib").join(target).is_dir()
}

fn git(args: &[&str]) -> Result<String> {
    let bytes = output(Command::new("git").args(args))?;
    Ok(String::from_utf8(bytes)?.trim().to_owned())
}

fn export(repo: &Path, revision: &str, dest: &Path, git_vars: &str) -> Result<()> {
    fs::create_dir_all(dest)?;
    let mut command = Command::new("git");
    for key in git_vars.lines() {
        command.env_remove(key);
    }
    let mut archive = command
        .current_dir(repo)
        .args(["archive", revision])
        .stdout(Stdio::piped())
        .spawn()?;
    let result = run(Command::new("tar")
        .args(["-mxf", "-", "-C"])
        .arg(dest)
        .stdin(archive.stdout.take().context("Missing archive stream")?));
    ensure!(archive.wait()?.success(), "Cannot export {revision}");
    result
}

fn prepare_mobile(root: &Path, work: &Path, git_vars: &str) -> Result<()> {
    let sources = "outputs/mobile/build/sources";
    let runtime = work.join(sources).join("nsh-runtime");
    let revision = fs::read_to_string(work.join("scripts/mobile/nsh.rev"))?;
    let source = root.join(sources).join("nsh");
    ensure!(
        source.is_dir(),
        "NSH {} missing. Run scripts/mobile/dev host-setup on Linux or scripts/mobile/tvos setup on Mac.",
        revision.trim()
    );
    export(&source, revision.trim(), &runtime, git_vars)?;
    let mut apply = Command::new("git");
    for key in git_vars.lines() {
        apply.env_remove(key);
    }
    run(apply
        .current_dir(runtime)
        .args(["apply", "--no-index"])
        .arg(work.join("patches/nsh/core-test-id.patch"))
        .arg(work.join("patches/nsh/android-bridge-diagnostics.patch"))
        .arg(work.join("patches/nsh/android-wheel.patch")))
}

pub fn pre_push() -> Result<()> {
    let mut pending = BTreeMap::<String, Jobs>::new();
    for line in io::stdin().lines() {
        let line = line?;
        let fields: Vec<_> = line.split_whitespace().collect();
        ensure!(fields.len() == 4, "Invalid pre-push input");
        let (local, remote) = (fields[1], fields[3]);
        if !local.trim_matches('0').is_empty() {
            let head = git(&["rev-parse", &format!("{local}^{{commit}}")])?;
            let (jobs, _) = scope::changes(remote, &head, true)?;
            pending.entry(head).or_default().extend(jobs);
        }
    }
    let common = PathBuf::from(git(&["rev-parse", "--git-common-dir"])?).canonicalize()?;
    let root = common.parent().context("Missing repository root")?;
    let git_vars = git(&["rev-parse", "--local-env-vars"])?;
    for (head, jobs) in pending {
        let mut groups = Vec::new();
        if scope::DESKTOP.iter().any(|name| jobs.contains(name)) {
            groups.push("desktop");
        }
        if jobs.contains("mobile") {
            groups.push("mobile");
        }
        if scope::BENCH.iter().any(|name| jobs.contains(name)) {
            groups.push("bench");
        }
        if groups.is_empty() {
            continue;
        }
        println!("pre-push {}: {}", &head[..10], groups.join(", "));
        let cache = root.join("target/pre-push");
        fs::create_dir_all(&cache)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(cache.join("lock"))?;
        lock.lock()?;
        let work = cache.join("source");
        ensure!(!work.is_symlink(), "Invalid pre-push cache: {}", work.display());
        let temp = tempfile::tempdir()?;
        let snapshot = temp.path().canonicalize()?;
        export(Path::new("."), &head, &snapshot, &git_vars)?;
        let mut sync = Command::new("rsync");
        sync.args(["-rlc", "--delete"]);
        if jobs.contains("mobile") {
            prepare_mobile(root, &snapshot, &git_vars)?;
        } else {
            sync.arg("--exclude=/outputs/mobile");
        }
        run(sync.arg(snapshot.join("")).arg(&work))?;
        let cargo = output(Command::new("rustup").args(["which", "cargo"]).current_dir(&work))?;
        let cargo = PathBuf::from(String::from_utf8(cargo)?.trim());
        let toolchain = cargo.ancestors().nth(2).context("Missing Rust toolchain directory")?;
        let snapshot = Snapshot {
            root,
            work: &work,
            cache: &cache,
            toolchain,
            git_vars: &git_vars,
        };
        for mode in ["fmt", "clippy"] {
            for group in &groups {
                check(group, mode, Some(&snapshot))?;
            }
        }
    }
    Ok(())
}
