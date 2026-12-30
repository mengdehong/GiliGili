use std::{collections::BTreeSet, fs, path::Path, process::Command};

use anyhow::{Context as _, Result};
use serde_json::Value;
use toml::Table;

fn workspace() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn read(relative: impl AsRef<Path>) -> Result<Table> {
    let path = workspace().join(relative);
    fs::read_to_string(&path)?
        .parse()
        .with_context(|| format!("Parsing {}", path.display()))
}

#[test]
fn gpui_and_video_frames_share_one_pinned_revision() -> Result<()> {
    let manifest = read("Cargo.toml")?;
    let dependencies = &manifest["workspace"]["dependencies"];
    let runtime = &manifest["patch"]["crates-io"]["gpui"];
    let git = runtime["git"].as_str().context("Missing GPUI repository")?;
    let rev = runtime["rev"].as_str().context("Missing GPUI revision")?;
    let source = format!("git+{git}?rev={rev}#{rev}");
    let frame = &dependencies["video-frame"];
    assert_eq!(frame["git"], runtime["git"]);
    assert_eq!(frame["rev"], runtime["rev"]);
    assert_eq!(dependencies["gpui_platform_linux"]["version"], dependencies["gpui"]);

    let lock = read("Cargo.lock")?;
    let packages = lock["package"].as_array().context("Missing locked packages")?;
    let mut seen = std::collections::BTreeSet::new();
    for package in packages {
        let name = package["name"].as_str().context("Missing crate name")?;
        if !matches!(name, "gpui" | "gpui-macros") && !name.starts_with("gpui_") {
            continue;
        }
        assert!(seen.insert(name), "Multiple copies of {name} in Cargo.lock");
        assert_eq!(package["source"].as_str(), Some(source.as_str()), "{name}");
    }
    assert!(seen.contains("gpui"));
    assert!(seen.contains(frame["package"].as_str().context("Missing shared frame package")?));
    Ok(())
}

#[test]
fn gpui_component_tracks_the_workspace_runtime_and_kit_revision() -> Result<()> {
    let manifest = read("Cargo.toml")?;
    let dependencies = &manifest["workspace"]["dependencies"];
    let kit = &dependencies["gpui-kit"];
    let source = kit["git"].as_str().context("Missing GPUI Kit repository")?;
    let patch = &manifest["patch"][source]["gpui-component"];
    let path = patch["path"].as_str().context("Missing gpui-component patch path")?;
    let component = read(Path::new(path).join("Cargo.toml"))?;
    let local = &component["dependencies"];
    assert_eq!(local["gpui"]["version"], dependencies["gpui"]);
    for name in ["gpui-base", "gpui-component-macros", "gpui-kit-assets"] {
        assert_eq!(local[name]["git"], kit["git"], "{name}");
        assert_eq!(local[name]["rev"], kit["rev"], "{name}");
    }
    Ok(())
}

#[test]
fn workspace_dependencies_respect_architecture_boundaries() -> Result<(), Box<dyn std::error::Error>> {
    let output = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["metadata", "--format-version", "1", "--no-deps", "--offline"])
        .output()?;
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let metadata: Value = serde_json::from_slice(&output.stdout)?;
    let packages = metadata["packages"].as_array().ok_or("missing packages")?;
    fn name_of(package: &Value) -> Result<&str, &'static str> {
        package["name"].as_str().ok_or("missing package name")
    }
    let names = packages.iter().map(name_of).collect::<Result<BTreeSet<_>, _>>()?;

    for package in packages {
        let name = name_of(package)?;
        let allowed: &[&str] = match name {
            "giligili" => &[
                "adapter",
                "app-core",
                "app-ui",
                "media-mpv-desktop",
                "memory-allocator",
                "platform",
                "storage",
            ],
            "app-ui" => &[
                "app-core",
                "media-core",
                "media-output",
                "platform",
                "ui-account",
                "ui-comments",
                "ui-core",
                "ui-detail",
                "ui-downloads",
                "ui-dynamics",
                "ui-kit",
                "ui-library",
                "ui-live",
                "ui-messages",
                "ui-search",
                "ui-settings",
            ],
            "ui-core" => &[
                "app-core",
                "ui-model",
                "danmaku-core",
                "media-core",
                "media-output",
                "platform",
            ],
            "ui-kit" => &[
                "app-core",
                "danmaku-core",
                "media-core",
                "media-output",
                "memory-allocator",
                "platform",
                "ui-core",
            ],
            "ui-account" => &["app-core", "ui-core", "ui-kit"],
            "ui-comments" => &["app-core", "ui-model", "ui-core", "ui-kit"],
            "ui-downloads" => &["app-core", "media-core", "ui-core", "ui-kit"],
            "ui-detail" => &[
                "app-core",
                "danmaku-core",
                "media-core",
                "media-output",
                "ui-account",
                "ui-comments",
                "ui-core",
                "ui-downloads",
                "ui-kit",
            ],
            "ui-live" => &[
                "app-core",
                "media-core",
                "media-output",
                "platform",
                "ui-account",
                "ui-core",
                "ui-kit",
            ],
            "ui-dynamics" => &["app-core", "ui-account", "ui-comments", "ui-core", "ui-kit"],
            "ui-library" => &["app-core", "ui-account", "ui-core", "ui-kit"],
            "ui-messages" => &["app-core", "platform", "ui-account", "ui-comments", "ui-core", "ui-kit"],
            "ui-settings" => &[
                "app-core",
                "media-core",
                "platform",
                "ui-account",
                "ui-core",
                "ui-downloads",
                "ui-kit",
            ],
            "ui-search" => &["app-core", "media-core", "ui-core", "ui-kit"],
            "adapter" | "platform" | "storage" => &["app-core", "media-core"],
            "ui-model" => &["app-core", "media-core"],
            "danmaku-core" => &["app-core", "media-core"],
            "app-core" => &["media-core"],
            "media-mpv" => &["media-core"],
            "media-mpv-desktop" => &[
                "media-core",
                "media-mpv",
                "media-output",
                "memory-allocator",
                "gpui_video_frame",
            ],
            "media-core" => &[],
            "media-output" => &["media-core", "gpui_video_frame"],
            "bench" | "memory-allocator" | "xtask" => &[],
            _ => return Err(format!("Declare the workspace dependency boundary for {name}").into()),
        };

        let shared = matches!(name, "app-core" | "media-core" | "ui-model" | "danmaku-core");
        for dependency in package["dependencies"].as_array().ok_or("missing dependencies")? {
            let dep = name_of(dependency)?;
            assert!(
                !dep.starts_with("nsh-")
                    && !matches!(dep, "ui-nsh-widgets" | "ui-nsh" | "mobile-client"),
                "{name} must not depend on {dep}"
            );
            if names.contains(dep) || dep == "gpui_video_frame" {
                assert!(allowed.contains(&dep), "{name} must not depend on {dep}");
            }
            if shared || name == "media-mpv" {
                assert!(
                    !matches!(dep, "gpui" | "gpui-kit" | "wry" | "tao"),
                    "{name} must not depend on {dep}"
                );
            }
            if dependency["kind"] == "dev" {
                continue;
            }
            if shared || name == "app-ui" || name.starts_with("ui-") {
                assert!(
                    !matches!(
                        dep,
                        "reqwest"
                            | "ureq"
                            | "hyper"
                            | "tokio-tungstenite"
                            | "rusqlite"
                            | "libmpv2"
                            | "libmpv2-sys"
                    ),
                    "{name} must access {dep} through a port"
                );
            }
        }
    }
    Ok(())
}
