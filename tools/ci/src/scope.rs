use crate::{output, run};
use anyhow::{Result, bail};
use std::{
    collections::BTreeSet,
    env,
    path::Path,
    process::{Command, Stdio},
};

pub type Jobs = BTreeSet<&'static str>;
pub const DESKTOP: [&str; 3] = ["linux", "macos", "windows"];
const MOBILE: [&str; 2] = ["mobile", "apple"];

fn all() -> Jobs {
    DESKTOP.into_iter().chain(MOBILE).collect()
}

fn affected(path: &str) -> Jobs {
    let under = |roots: &[&str]| roots.iter().any(|p| path.starts_with(p));
    if path.starts_with("docs/") || (!path.contains('/') && path.ends_with(".md")) {
        return Jobs::new();
    }
    if path.starts_with("apps/tvos/") && path.ends_with(".swift") {
        return Jobs::from(["apple"]);
    }
    if path == "scripts/mobile/tvos" {
        return MOBILE.into();
    }
    if under(&[
        "apps/android/",
        "apps/mobile/",
        "apps/tvos/",
        "ui/nsh/",
        "patches/nsh/",
        "scripts/mobile/",
        "assets/brand/mobile/",
    ]) {
        return Jobs::from(["mobile"]);
    }
    if path == "Cargo.toml" || under(&["shared/", "vendor/libmpv2-sys/"]) {
        return DESKTOP.into_iter().chain(["mobile"]).collect();
    }
    if matches!(path, "scripts/desktop/check-playback" | "tools/bench/src/perf/apple.rs") {
        return Jobs::from(["linux", "macos"]);
    }
    if path.starts_with("tools/ci/") {
        return all();
    }
    if path.starts_with("tools/bench/src/platform/macos/") {
        return Jobs::from(["macos"]);
    }
    if path.starts_with("tools/bench/") {
        return Jobs::from(["linux"]);
    }
    if path.starts_with("tools/xtask/") {
        return match path {
            "tools/xtask/src/bundle/windows.rs" => Jobs::from(["windows"]),
            "tools/xtask/src/bundle/macos.rs" => Jobs::from(["macos"]),
            "tools/xtask/src/mpv.rs" | "tools/xtask/src/bundle.rs" => DESKTOP.into(),
            _ => Jobs::from(["linux", "windows"]),
        };
    }
    if under(&["apps/desktop/", "scripts/desktop/"]) {
        let file = Path::new(path);
        for platform in DESKTOP {
            if file.iter().any(|part| part == platform)
                || file.file_stem().is_some_and(|s| s == platform)
            {
                return Jobs::from([platform]);
            }
        }
        if path.starts_with("apps/desktop/media-mpv/src/playback/renderer/vulkan/")
            || path.ends_with("/vulkan.rs")
            || path.ends_with("/wayland.rs")
        {
            return Jobs::from(["linux"]);
        }
        return DESKTOP.into();
    }
    if path == "Cargo.lock" || under(&["ui/gpui/", "vendor/gpui-component/", "tools/"]) {
        return DESKTOP.into();
    }
    if matches!(
        path,
        ".github/workflows/linux-libmpv.yml" | ".github/actions/use-linux-libmpv/action.yml"
    ) {
        return Jobs::from(["linux"]);
    }
    all()
}

fn classify(path: &str) -> (Jobs, bool) {
    let jobs = affected(path);
    let desktop_input = [
        ".cargo/",
        "apps/desktop/",
        "assets/",
        "shared/",
        "ui/gpui/",
        "vendor/",
        "tools/xtask/src/bundle",
        "scripts/desktop/macos/",
        "scripts/desktop/windows/",
        "scripts/desktop/linux/libmpv-",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
        || matches!(
            path,
            "Cargo.toml"
                | "Cargo.lock"
                | "rust-toolchain.toml"
                | "tools/xtask/src/mpv.rs"
                | "scripts/desktop/build-libmpv"
                | "scripts/desktop/fetch-source"
                | "scripts/desktop/linux/AppRun"
                | "scripts/desktop/linux/giligili.desktop"
        );
    let preview = desktop_input && DESKTOP.iter().any(|job| jobs.contains(job));
    (jobs, preview)
}

pub fn changes(base: &str, head: &str, pre_push: bool) -> Result<(Jobs, bool)> {
    if base.trim_matches('0').is_empty()
        || !Command::new("git")
            .args(["cat-file", "-e", &format!("{base}^{{commit}}")])
            .stderr(Stdio::null())
            .status()?
            .success()
    {
        return Ok((all(), true));
    }
    if pre_push {
        run(Command::new("git").args(["diff", "--check", base, head, "--"]))?;
    }
    let paths = output(Command::new("git").args([
        "diff",
        "--no-renames",
        "--name-only",
        "-z",
        base,
        head,
        "--",
    ]))?;
    let mut jobs = Jobs::new();
    let mut preview = false;
    for bytes in paths.split(|&b| b == 0).filter(|p| !p.is_empty()) {
        let (affected, ships) = classify(&String::from_utf8_lossy(bytes));
        jobs.extend(affected);
        preview |= ships;
    }
    Ok((jobs, preview))
}

pub fn print() -> Result<()> {
    let jobs = match env::var("SCOPE").unwrap_or_default().as_str() {
        "all" => all(),
        "desktop" => DESKTOP.into(),
        "mobile" => MOBILE.into(),
        "" => {
            let base = env::var("BASE_SHA")
                .ok()
                .filter(|s| !s.is_empty())
                .or_else(|| env::var("BEFORE").ok())
                .unwrap_or_default();
            let (jobs, preview) = changes(&base, &env::var("GITHUB_SHA")?, false)?;
            println!("preview={preview}");
            jobs
        }
        scope => bail!("Unknown scope {scope}"),
    };
    for job in all() {
        println!("{job}={}", jobs.contains(job));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_requires_a_desktop_change() {
        for path in [
            ".github/workflows/release.yml",
            "tools/bench/src/main.rs",
            "tools/xtask/src/github.rs",
            "scripts/desktop/build-rife",
            "assets/brand/mobile/icon.png",
            "scripts/desktop/check-playback",
            "ui/nsh/src/lib.rs",
            "README.md",
        ] {
            assert!(!classify(path).1, "{path}");
        }
        for path in [
            "ui/gpui/app/src/lib.rs",
            "shared/media-core/src/lib.rs",
            "scripts/desktop/build-libmpv",
            "tools/xtask/src/bundle/macos.rs",
            "scripts/desktop/linux/AppRun",
            "Cargo.lock",
        ] {
            assert!(classify(path).1, "{path}");
        }
    }

    #[test]
    fn select_affected_platforms() {
        for (path, jobs) in [
            ("docs/readme.md", Jobs::new()),
            ("README.md", Jobs::new()),
            ("apps/tvos/Tests/MediaTests.swift", Jobs::from(["apple"])),
            ("scripts/mobile/tvos", MOBILE.into()),
            ("apps/tvos/Cargo.toml", Jobs::from(["mobile"])),
            (
                "shared/storage/Cargo.toml",
                Jobs::from(["linux", "macos", "windows", "mobile"]),
            ),
            ("scripts/desktop/check-playback", Jobs::from(["linux", "macos"])),
            (
                "apps/desktop/media-mpv/src/playback/renderer/vulkan/foo.rs",
                Jobs::from(["linux"]),
            ),
            ("tools/bench/src/platform/macos/footprint.rs", Jobs::from(["macos"])),
            ("tools/bench/src/perf/android/mod.rs", Jobs::from(["linux"])),
            ("tools/bench/src/perf/apple.rs", Jobs::from(["linux", "macos"])),
            ("tools/xtask/src/bundle/windows.rs", Jobs::from(["windows"])),
            ("tools/xtask/src/bundle/macos.rs", Jobs::from(["macos"])),
            ("tools/xtask/src/mpv.rs", DESKTOP.into()),
            ("tools/ci/src/main.rs", all()),
            ("Cargo.lock", DESKTOP.into()),
            ("scripts/ci", all()),
        ] {
            assert_eq!(affected(path), jobs, "{path}");
        }
    }
}
