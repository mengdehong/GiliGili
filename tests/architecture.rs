use std::{collections::BTreeSet, process::Command};

use serde_json::Value;

#[test]
fn workspace_dependencies_respect_architecture_boundaries() {
    let output = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let names: BTreeSet<_> = packages
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();

    for package in packages {
        let name = package["name"].as_str().unwrap();
        let allowed: &[&str] = match name {
            "giligili" => &[
                "adapter",
                "app-core",
                "app-ui",
                "media-mpv",
                "memory-allocator",
                "platform",
                "storage",
            ],
            "app-ui" => &["app-core", "media-core", "memory-allocator", "platform"],
            "adapter" | "platform" | "storage" => &["app-core", "media-core"],
            "app-core" => &["media-core"],
            "media-mpv" => &["media-core", "memory-allocator", "video-frame"],
            "media-core" => &["video-frame"],
            "memory-allocator" | "video-frame" => &[],
            _ => panic!("Declare the workspace dependency boundary for {name}"),
        };

        for dependency in package["dependencies"].as_array().unwrap() {
            if dependency["kind"] == "dev" {
                continue;
            }
            let dep = dependency["name"].as_str().unwrap();
            if names.contains(dep) {
                assert!(allowed.contains(&dep), "{name} must not depend on {dep}");
            }
            if matches!(name, "app-core" | "media-core" | "app-ui") {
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
            if matches!(name, "app-core" | "media-core") {
                assert!(
                    !matches!(dep, "gpui" | "gpui-kit" | "wry" | "tao"),
                    "{name} must not depend on {dep}"
                );
            }
        }
    }
}
