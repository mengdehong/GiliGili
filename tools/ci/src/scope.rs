use crate::{output, run, version::Platform};
use anyhow::{Result, bail};
use std::{
    collections::BTreeSet,
    env,
    path::Path,
    process::{Command, Stdio},
};

pub type Jobs = BTreeSet<&'static str>;
pub type PreviewPlatforms = BTreeSet<Platform>;
pub const DESKTOP: [&str; 3] = ["linux", "macos", "windows"];
const MOBILE: [&str; 2] = ["mobile", "apple"];
pub const BENCH: [&str; 3] = ["bench_linux", "bench_macos", "bench_windows"];

fn all() -> Jobs {
    DESKTOP.into_iter().chain(MOBILE).chain(BENCH).collect()
}

fn all_previews() -> PreviewPlatforms {
    Platform::ALL.into_iter().collect()
}

fn affected(path: &str) -> Jobs {
    let under = |roots: &[&str]| roots.iter().any(|p| path.starts_with(p));
    if under(&["docs/", "website/", "apps/web/", "scripts/web/"])
        || (!path.contains('/') && path.ends_with(".md"))
        || matches!(
            path,
            ".gitignore"
                | ".gitattributes"
                | "LICENSE"
                | ".github/publish-release"
                | ".github/test-release"
                | ".github/preview-tags.jq"
                | ".github/android-installers"
                | ".github/desktop-installers"
                | ".github/select-runners"
                | ".github/workflows/release.yml"
                | ".github/workflows/preview.yml"
                | ".github/workflows/website.yml"
                | ".github/workflows/release-publish.yml"
                | ".github/workflows/flatpak.yml"
                | ".github/workflows/microsoft-store.yml"
                | ".github/workflows/rife.yml"
                | ".github/workflows/full-tests.yml"
        )
    {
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
    if path == "Cargo.toml"
        || matches!(path, "scripts/libmpv-sources" | "scripts/desktop/fetch-source")
        || under(&["shared/", "vendor/libmpv2-sys/", "assets/"])
    {
        return DESKTOP.into_iter().chain(["mobile"]).collect();
    }
    if path == "scripts/desktop/check-playback" {
        return Jobs::from(["linux", "macos"]);
    }
    if path == "scripts/bench" {
        return Jobs::from(["bench_linux", "bench_macos"]);
    }
    if path.starts_with("tools/ci/") {
        return all();
    }
    if path.starts_with("tools/bench/") {
        if under(&[
            "tools/bench/src/platform/macos/",
            "tools/bench/src/showcase/macos.rs",
            "tools/bench/src/showcase/playback.rs",
            "tools/bench/src/showcase/danmaku.rs",
        ]) {
            return Jobs::from(["bench_macos"]);
        }
        if path.starts_with("tools/bench/src/platform/windows/") {
            return Jobs::from(["bench_linux", "bench_windows"]);
        }
        if matches!(path, "tools/bench/src/perf/apple.rs" | "tools/bench/benchmark.json") {
            return Jobs::from(["bench_linux", "bench_macos"]);
        }
        if matches!(
            path,
            "tools/bench/Cargo.toml"
                | "tools/bench/Cargo.lock"
                | "tools/bench/src/main.rs"
                | "tools/bench/src/perf/mod.rs"
                | "tools/bench/src/perf/desktop.rs"
                | "tools/bench/src/showcase/mod.rs"
                | "tools/bench/src/platform/mod.rs"
                | "tools/bench/src/platform/contracts.rs"
        ) || under(&["tools/bench/src/core/", "tools/bench/src/report/"])
        {
            return BENCH.into();
        }
        return Jobs::from(["bench_linux"]);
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
        ".github/workflows/linux-libmpv.yml"
            | ".github/actions/use-linux-libmpv/action.yml"
            | ".github/actions/install-rustup/action.yml"
    ) {
        return Jobs::from(["linux"]);
    }
    if path == ".github/actions/build-libmpv/action.yml" {
        return DESKTOP.into();
    }
    all()
}

fn classify(path: &str) -> (Jobs, PreviewPlatforms) {
    let jobs = affected(path);
    let mut previews = PreviewPlatforms::new();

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
                | "scripts/libmpv-sources"
                | "scripts/desktop/build-libmpv"
                | "scripts/desktop/fetch-source"
                | "scripts/desktop/linux/AppRun"
                | "scripts/desktop/linux/giligili.desktop"
        );
    if desktop_input && DESKTOP.iter().any(|job| jobs.contains(job)) {
        previews.insert(Platform::Desktop);
    }

    let mobile_test_only = [
        "apps/android/app/src/androidTest/",
        "apps/android/app/src/patchedAndroidTest/",
        "apps/android/app/src/upstreamAndroidTest/",
        "apps/tvos/Tests/",
        "apps/tvos/UITests/",
        "ui/nsh/tests/",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix));

    if !mobile_test_only {
        let shared_mobile_input = [
            "apps/mobile/",
            "ui/nsh/",
            "patches/nsh/",
            "assets/brand/mobile/",
            "shared/",
            "vendor/libmpv2-sys/",
        ]
        .iter()
        .any(|prefix| path.starts_with(prefix))
            || matches!(path, "Cargo.toml" | "rust-toolchain.toml" | "scripts/mobile/nsh.rev");

        if shared_mobile_input
            || path.starts_with("apps/android/")
            || matches!(
                path,
                "scripts/mobile/dev"
                    | "scripts/mobile/build-libmpv"
                    | "scripts/libmpv-sources"
                    | "scripts/desktop/fetch-source"
            )
        {
            previews.insert(Platform::Android);
        }
        if shared_mobile_input || path.starts_with("apps/tvos/") || path == "scripts/mobile/tvos" {
            previews.insert(Platform::Ios);
            previews.insert(Platform::Tvos);
        }
    }

    (jobs, previews)
}

pub fn changes(base: &str, head: &str, pre_push: bool) -> Result<(Jobs, PreviewPlatforms)> {
    if base.trim_matches('0').is_empty()
        || !Command::new("git")
            .args(["cat-file", "-e", &format!("{base}^{{commit}}")])
            .stderr(Stdio::null())
            .status()?
            .success()
    {
        return Ok((all(), all_previews()));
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
    let mut previews = PreviewPlatforms::new();
    for bytes in paths.split(|&b| b == 0).filter(|p| !p.is_empty()) {
        let (affected, ships) = classify(&String::from_utf8_lossy(bytes));
        jobs.extend(affected);
        previews.extend(ships);
    }
    Ok((jobs, previews))
}

pub fn print() -> Result<()> {
    let jobs = match env::var("SCOPE").unwrap_or_default().as_str() {
        "all" => all(),
        "desktop" => DESKTOP.into(),
        "mobile" => MOBILE.into(),
        "bench" => BENCH.into(),
        "" => {
            let base = env::var("BASE_SHA")
                .ok()
                .filter(|s| !s.is_empty())
                .or_else(|| env::var("BEFORE").ok())
                .unwrap_or_default();
            let (jobs, previews) = changes(&base, &env::var("GITHUB_SHA")?, false)?;
            println!("preview={}", previews.contains(&Platform::Desktop));
            for platform in Platform::ALL {
                println!("preview_{}={}", platform.as_str(), previews.contains(&platform));
            }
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
    fn preview_requires_a_platform_change() {
        for path in [
            ".github/workflows/release.yml",
            "scripts/bench",
            "tools/bench/Cargo.toml",
            "tools/bench/Cargo.lock",
            "tools/bench/src/main.rs",
            "tools/xtask/src/github.rs",
            "scripts/desktop/build-rife",
            "scripts/desktop/check-playback",
            "README.md",
            "apps/tvos/Tests/MediaTests.swift",
            "ui/nsh/tests/guest.rs",
        ] {
            assert!(classify(path).1.is_empty(), "{path}");
        }
        for path in [
            "ui/gpui/app/src/lib.rs",
            "scripts/desktop/build-libmpv",
            "tools/xtask/src/bundle/macos.rs",
            "scripts/desktop/linux/AppRun",
            "Cargo.lock",
        ] {
            assert_eq!(classify(path).1, PreviewPlatforms::from([Platform::Desktop]), "{path}");
        }
        assert_eq!(
            classify("apps/android/src/lib.rs").1,
            PreviewPlatforms::from([Platform::Android])
        );
        assert_eq!(
            classify("apps/tvos/Sources/MediaRelay.swift").1,
            PreviewPlatforms::from([Platform::Ios, Platform::Tvos])
        );
        assert_eq!(
            classify("ui/nsh/src/lib.rs").1,
            PreviewPlatforms::from([Platform::Android, Platform::Ios, Platform::Tvos])
        );
        assert_eq!(
            classify("assets/brand/mobile/icon.png").1,
            PreviewPlatforms::from([Platform::Android, Platform::Ios, Platform::Tvos])
        );
        assert_eq!(
            classify("scripts/mobile/build-libmpv").1,
            PreviewPlatforms::from([Platform::Android])
        );
        assert_eq!(
            classify("scripts/libmpv-sources").1,
            PreviewPlatforms::from([Platform::Desktop, Platform::Android])
        );
        assert_eq!(
            classify("scripts/desktop/fetch-source").1,
            PreviewPlatforms::from([Platform::Desktop, Platform::Android])
        );
        assert_eq!(classify("shared/media-core/src/lib.rs").1, all_previews());
    }

    #[test]
    fn select_affected_platforms() {
        for (path, jobs) in [
            ("docs/readme.md", Jobs::new()),
            ("website/src/pages/index.astro", Jobs::new()),
            ("apps/web/nsh/src/live.rs", Jobs::new()),
            ("scripts/web/package-site.py", Jobs::new()),
            ("README.md", Jobs::new()),
            (".gitignore", Jobs::new()),
            ("LICENSE", Jobs::new()),
            (".github/workflows/release.yml", Jobs::new()),
            (".github/workflows/preview.yml", Jobs::new()),
            (".github/publish-release", Jobs::new()),
            (".github/actions/build-libmpv/action.yml", DESKTOP.into()),
            (".github/actions/install-rustup/action.yml", Jobs::from(["linux"])),
            (
                "assets/icons/iconoir/wifi.svg",
                Jobs::from(["linux", "macos", "windows", "mobile"]),
            ),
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
            ("tools/bench/src/platform/macos/footprint.rs", Jobs::from(["bench_macos"])),
            (
                "tools/bench/src/platform/macos/chrome/profile.rs",
                Jobs::from(["bench_macos"]),
            ),
            ("tools/bench/src/showcase/macos.rs", Jobs::from(["bench_macos"])),
            (
                "tools/bench/src/platform/windows/mod.rs",
                Jobs::from(["bench_linux", "bench_windows"]),
            ),
            ("tools/bench/src/android/mod.rs", Jobs::from(["bench_linux"])),
            ("tools/bench/src/perf/apple.rs", Jobs::from(["bench_linux", "bench_macos"])),
            ("tools/bench/Cargo.lock", BENCH.into()),
            ("tools/bench/src/main.rs", BENCH.into()),
            ("scripts/bench", Jobs::from(["bench_linux", "bench_macos"])),
            ("tools/xtask/src/bundle/windows.rs", Jobs::from(["windows"])),
            ("tools/xtask/src/bundle/macos.rs", Jobs::from(["macos"])),
            ("tools/xtask/src/mpv.rs", DESKTOP.into()),
            ("tools/ci/src/main.rs", all()),
            ("Cargo.lock", DESKTOP.into()),
            ("scripts/mobile/build-libmpv", Jobs::from(["mobile"])),
            ("scripts/libmpv-sources", Jobs::from(["linux", "macos", "windows", "mobile"])),
            (
                "scripts/desktop/fetch-source",
                Jobs::from(["linux", "macos", "windows", "mobile"]),
            ),
            ("scripts/ci", all()),
        ] {
            assert_eq!(affected(path), jobs, "{path}");
        }
    }
}
