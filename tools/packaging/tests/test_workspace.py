import tomllib
import unittest

from tools.packaging import ROOT

ALLOWED = {
    "giligili": [
        "adapter",
        "app-core",
        "app-ui",
        "desktop-components",
        "giligili-cli",
        "media-mpv-desktop",
        "memory-allocator",
        "platform",
        "storage",
    ],
    "giligili-cli": ["app-core", "storage"],
    "desktop-components": [],
    "app-ui": [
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
    "ui-core": [
        "app-core",
        "ui-model",
        "danmaku-core",
        "media-core",
        "media-output",
        "platform",
    ],
    "ui-kit": [
        "app-core",
        "danmaku-core",
        "media-core",
        "media-output",
        "memory-allocator",
        "platform",
        "ui-core",
    ],
    "ui-account": ["app-core", "ui-core", "ui-kit"],
    "ui-comments": ["app-core", "ui-model", "ui-core", "ui-kit"],
    "ui-downloads": ["app-core", "media-core", "ui-core", "ui-kit"],
    "ui-detail": [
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
    "ui-live": [
        "app-core",
        "media-core",
        "media-output",
        "platform",
        "ui-account",
        "ui-core",
        "ui-kit",
    ],
    "ui-dynamics": ["app-core", "ui-account", "ui-comments", "ui-core", "ui-kit"],
    "ui-library": ["app-core", "ui-account", "ui-core", "ui-kit"],
    "ui-messages": ["app-core", "ui-account", "ui-comments", "ui-core", "ui-kit"],
    "ui-settings": [
        "app-core",
        "media-core",
        "platform",
        "ui-account",
        "ui-core",
        "ui-downloads",
        "ui-kit",
    ],
    "ui-search": ["app-core", "media-core", "ui-core", "ui-kit"],
    "adapter": ["app-core", "media-core"],
    "platform": ["app-core", "media-core"],
    "storage": ["app-core", "media-core"],
    "ui-model": ["app-core", "media-core"],
    "danmaku-core": ["app-core", "media-core"],
    "app-core": ["media-core"],
    "media-mpv": ["media-core"],
    "media-mpv-desktop": [
        "desktop-components",
        "media-core",
        "media-mpv",
        "media-output",
        "memory-allocator",
        "gpui_video_frame",
    ],
    "media-core": [],
    "media-output": ["media-core", "gpui_video_frame"],
    "memory-allocator": [],
}
HOT = [
    "cosmic-text",
    "danmaku-core",
    "fast_image_resize",
    "fdeflate",
    "gpui",
    "gpui_renderer_wgpu",
    "harfrust",
    "image",
    "image-webp",
    "media-core",
    "miniz_oxide",
    "png",
    "read-fonts",
    "regex-automata",
    "skrifa",
    "swash",
    "taffy",
    "tiny-skia",
    "ui-kit",
    "zeno",
    "zune-jpeg",
]


def read(path):
    with (ROOT / path).open("rb") as file:
        return tomllib.load(file)


MANIFEST = read("Cargo.toml")
WORKSPACE = MANIFEST["workspace"]
DEPENDENCIES = WORKSPACE["dependencies"]


def dependencies(manifest):
    for tables in (manifest, *manifest.get("target", {}).values()):
        for kind in ("dependencies", "dev-dependencies", "build-dependencies"):
            for name, spec in tables.get(kind, {}).items():
                if isinstance(spec, dict) and spec.get("workspace"):
                    spec = DEPENDENCIES[name]
                if isinstance(spec, dict):
                    name = spec.get("package", name)
                yield name, kind


class WorkspaceTests(unittest.TestCase):
    def test_gpui_and_video_frames_share_one_pinned_revision(self):
        runtime = MANIFEST["patch"]["crates-io"]["gpui"]
        frame = DEPENDENCIES["video-frame"]
        for key in ("git", "rev"):
            self.assertEqual(frame[key], runtime[key])
        self.assertEqual(
            DEPENDENCIES["gpui_platform_linux"]["version"], DEPENDENCIES["gpui"]
        )
        source = f"git+{runtime['git']}?rev={runtime['rev']}#{runtime['rev']}"
        seen = set()
        for package in read("Cargo.lock")["package"]:
            name = package["name"]
            if name in ("gpui", "gpui-macros") or name.startswith("gpui_"):
                self.assertNotIn(name, seen)
                self.assertEqual(package["source"], source, name)
                seen.add(name)
        self.assertIn("gpui", seen)
        self.assertIn(frame["package"], seen)

    def test_gpui_component_tracks_runtime_and_kit(self):
        kit = DEPENDENCIES["gpui-kit"]
        patch = MANIFEST["patch"][kit["git"]]["gpui-component"]
        local = read(patch["path"] + "/Cargo.toml")["dependencies"]
        self.assertEqual(local["gpui"]["version"], DEPENDENCIES["gpui"])
        for name in ("gpui-base", "gpui-component-macros", "gpui-kit-assets"):
            for key in ("git", "rev"):
                self.assertEqual(local[name][key], kit[key], name)

    def test_workspace_dependency_boundaries(self):
        members = [
            read(path / "Cargo.toml")
            for pattern in WORKSPACE["members"]
            for path in ROOT.glob(pattern)
            if (path / "Cargo.toml").is_file()
            and str(path.relative_to(ROOT)) not in WORKSPACE["exclude"]
        ]
        names = {m["package"]["name"] for m in members}
        self.assertEqual(names, ALLOWED.keys())
        for member in members:
            name = member["package"]["name"]
            shared = name in {"app-core", "media-core", "ui-model", "danmaku-core"}
            for dep, kind in dependencies(member):
                message = f"{name} must not depend on {dep}"
                self.assertFalse(
                    dep.startswith("nsh-")
                    or dep in {"ui-nsh-widgets", "ui-nsh", "mobile-client"},
                    message,
                )
                if dep in names or dep == "gpui_video_frame":
                    self.assertIn(dep, ALLOWED[name], message)
                if shared or name == "media-mpv":
                    self.assertNotIn(dep, {"gpui", "gpui-kit", "wry", "tao"}, message)
                if kind != "dev-dependencies" and (
                    shared or name == "app-ui" or name.startswith("ui-")
                ):
                    self.assertNotIn(
                        dep,
                        {
                            "reqwest",
                            "ureq",
                            "hyper",
                            "tokio-tungstenite",
                            "rusqlite",
                            "libmpv2",
                            "libmpv2-sys",
                        },
                        message,
                    )

    def test_dist_optimizes_all_ui_packages_for_size(self):
        profile = MANIFEST["profile"]["dist"]
        self.assertEqual(profile["opt-level"], "z")
        self.assertEqual(profile["strip"], "symbols")
        for name in DEPENDENCIES:
            if name.startswith("ui-") or name == "app-ui":
                self.assertEqual(
                    profile["package"][name]["opt-level"],
                    3 if name == "ui-kit" else "z",
                    name,
                )
        for name in HOT:
            self.assertEqual(profile["package"][name]["opt-level"], 3, name)
