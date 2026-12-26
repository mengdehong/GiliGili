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
    path: std::ffi::OsString,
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
            command
                .current_dir(snapshot.work)
                .env("PATH", &snapshot.path)
                .env("CARGO_TARGET_DIR", snapshot.cache.join(group));
            if group == "mobile" {
                command.env("CARGO_HOME", snapshot.root.join(".mobile/toolchains/cargo"));
            }
        }
        run(command.arg(mode).args(args))
    };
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
            for args in [&[mpv][..], &[mobile, "-p", "ui-nsh-widgets"], &[mobile, "--workspace"]] {
                cargo(
                    &[
                        &["--manifest-path"][..],
                        args,
                        &["--locked", "--all-targets", "--no-deps", "--", "-D", "warnings"],
                    ]
                    .concat(),
                )?;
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
    let sources = ".mobile/build/sources";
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
            sync.arg("--exclude=/.mobile");
        }
        run(sync.arg(snapshot.join("")).arg(&work))?;
        let cargo = output(Command::new("rustup").args(["which", "cargo"]).current_dir(&work))?;
        let cargo = PathBuf::from(String::from_utf8(cargo)?.trim());
        let path = env::join_paths(
            std::iter::once(cargo.parent().context("Missing cargo directory")?.to_owned())
                .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default())),
        )?;
        let snapshot = Snapshot {
            root,
            work: &work,
            cache: &cache,
            path,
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
