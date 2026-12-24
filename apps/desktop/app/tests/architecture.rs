use std::{collections::BTreeSet, process::Command};

use serde_json::Value;

#[test]
fn workspace_dependencies_respect_architecture_boundaries() {
    let output = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["metadata", "--format-version", "1", "--no-deps", "--offline"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let names: BTreeSet<_> = packages.iter().map(|p| p["name"].as_str().unwrap()).collect();

    for package in packages {
        let name = package["name"].as_str().unwrap();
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
            "danmaku-core" => &["app-core"],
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
            _ => panic!("Declare the workspace dependency boundary for {name}"),
        };

        for dependency in package["dependencies"].as_array().unwrap() {
            let dep = dependency["name"].as_str().unwrap();
            if names.contains(dep) || dep == "gpui_video_frame" {
                assert!(allowed.contains(&dep), "{name} must not depend on {dep}");
            }
            if dependency["kind"] == "dev" {
                continue;
            }
            let shared = matches!(name, "app-core" | "media-core" | "ui-model" | "danmaku-core");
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
            if dep == "ui-nsh-widgets" {
                assert_eq!(name, "ui-kit");
                assert_eq!(dependency["optional"], true);
                assert!(
                    package["features"]["nsh"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|feature| feature == "dep:ui-nsh-widgets")
                );
            }
            assert!(
                !dep.starts_with("nsh-") && !matches!(dep, "ui-nsh" | "mobile-client"),
                "{name} must not depend on {dep}"
            );
            if shared || name == "media-mpv" {
                assert!(
                    !matches!(dep, "gpui" | "gpui-kit" | "wry" | "tao"),
                    "{name} must not depend on {dep}"
                );
            }
        }
    }
}
