use std::{path::Path, process::Command};

use serde_json::Value;

#[test]
fn hosts_share_the_root_model_without_pulling_in_desktop_renderers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let project = root.parent().unwrap().parent().unwrap();
    let output = Command::new(env!("CARGO"))
        .current_dir(root)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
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
    for package in metadata["packages"].as_array().unwrap() {
        let name = package["name"].as_str().unwrap();
        let allowed: &[&str] = match name {
            "giligili-android" => &["mobile-client", "ui-nsh", "native-overlay", "storage"],
            "giligili-tvos" => &["mobile-client", "ui-nsh", "native-overlay", "storage"],
            "mobile-client" => &[
                "adapter",
                "app-core",
                "ui-model",
                "danmaku-core",
                "media-core",
                "nsh-client",
                "storage",
            ],
            "native-overlay" => &["app-core", "danmaku-core", "media-core"],
            "nsh-client" => &["app-core", "danmaku-core", "media-core", "ui-model"],
            "ui-nsh" => &[
                "app-core",
                "media-core",
                "nsh-client",
                "ui-model",
                "ui-nsh-widgets",
            ],
            _ => panic!("Declare the workspace dependency boundary for {name}"),
        };
        for dependency in package["dependencies"].as_array().unwrap() {
            let dep = dependency["name"].as_str().unwrap();
            if dep != "nsh-client" && dep.starts_with("nsh-") {
                assert!(
                    matches!(name, "giligili-android" | "giligili-tvos" | "ui-nsh"),
                    "{name} depends on {dep}"
                );
            } else if let Some(path) = dependency["path"].as_str() {
                if name == "ui-nsh" && dep == "mobile-client" {
                    assert_eq!(
                        dependency["kind"].as_str(),
                        Some("dev"),
                        "ui-nsh must only depend on mobile-client in dev-dependencies"
                    );
                } else {
                    assert!(allowed.contains(&dep), "{name} must not depend on {dep}");
                }
                let expected = match dep {
                    "ui-nsh" => project.join("ui/nsh"),
                    "nsh-client" => project.join("ui/nsh/client"),
                    "ui-nsh-widgets" => project.join("ui/nsh/widgets"),
                    "mobile-client" => root.join("client"),
                    "native-overlay" => root.join("overlay"),
                    _ => project.join("shared").join(dep),
                };
                assert_eq!(
                    Path::new(path),
                    expected,
                    "{name} must use the shared {dep}"
                );
            }
            if dependency["kind"] != "dev" {
                assert!(
                    !matches!(
                        dep,
                        "reqwest" | "ureq" | "hyper" | "tokio-tungstenite" | "rusqlite"
                    ),
                    "{name} must access {dep} through a port"
                );
            }
        }
    }

    for line in include_str!("../../Cargo.lock").lines() {
        if let Some(package) = line.strip_prefix("name = \"") {
            assert!(
                !package.starts_with("gpui") && !package.starts_with("libmpv"),
                "desktop dependency in mobile lockfile: {line}"
            );
        }
    }
}
