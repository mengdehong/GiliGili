use std::{collections::BTreeSet, process::Command};

use serde_json::Value;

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
            _ => return Err(format!("Declare the workspace dependency boundary for {name}").into()),
        };

        let shared = matches!(name, "app-core" | "media-core" | "ui-model" | "danmaku-core");
        let desktop_ui = matches!(
            name,
            "app-ui"
                | "ui-kit"
                | "ui-account"
                | "ui-comments"
                | "ui-detail"
                | "ui-downloads"
                | "ui-dynamics"
                | "ui-library"
                | "ui-live"
                | "ui-messages"
                | "ui-search"
                | "ui-settings"
        );
        for dependency in package["dependencies"].as_array().ok_or("missing dependencies")? {
            let dep = name_of(dependency)?;
            if dep.starts_with("nsh-") || matches!(dep, "ui-nsh-widgets" | "ui-nsh" | "mobile-client") {
                assert!(
                    desktop_ui && matches!(dep, "nsh-core" | "nsh-platform-gpui" | "ui-nsh-widgets"),
                    "{name} must not depend on {dep}"
                );
            } else if names.contains(dep) || dep == "gpui_video_frame" {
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
