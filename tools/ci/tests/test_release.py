import contextlib
import io
import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from tools.ci import release as r


def preview(tag, *targets):
    return {
        "tag_name": tag,
        "draft": False,
        "prerelease": True,
        "assets": [
            {"name": f"giligili-build-{p}.json", "state": "uploaded"} for p in targets
        ],
    }


class PreviewTests(unittest.TestCase):
    def test_each_target_starts_at_one(self):
        old = "v0.2.0-preview.30"
        releases = [preview(old)]
        target = r.preview_base("v0.1.25")
        self.assertEqual(target, r.preview_base("v0.1.25", "0.2.0"))
        with self.assertRaises(ValueError):
            r.preview_base("v0.1.25", "0.1.26")
        self.assertEqual(
            str(r.plan_preview(target, releases, "", "")), "0.2.0-preview.31"
        )
        for target, expected in [
            (None, "0.2.1"),
            ("0.3.0", "0.3.0"),
            ("1.0.0", "1.0.0"),
        ]:
            base = r.preview_base("v0.2.0", target)
            self.assertEqual(
                str(r.plan_preview(base, releases, old, old)), expected + "-preview.1"
            )

    def test_newer_manual_target(self):
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertIsNone(
                r.plan_preview(
                    r.preview_base("v0.2.0"),
                    [preview("v0.3.0-preview.1", "desktop", "android")],
                    "",
                    "",
                )
            )

    def test_retry_latest_unpublished_tag(self):
        published = "v0.2.1-preview.9"
        pinned = "v0.2.1-preview.10"

        def plan(head):
            return r.plan_preview(
                r.preview_base("v0.2.0"),
                [preview(published)],
                pinned + "\n" + published,
                head,
            )

        with contextlib.redirect_stderr(io.StringIO()):
            self.assertIsNone(plan(published))
        self.assertEqual(plan(pinned), r.preview_version(pinned))
        self.assertEqual(str(plan("")), "0.2.1-preview.11")

    def test_platforms(self):
        for requested, expected in [
            ("", "desktop,android"),
            ("android", "desktop,android"),
            ("desktop, ios,ios", "desktop,android,ios"),
            ("tvos", "desktop,android,tvos"),
        ]:
            self.assertEqual(r.preview_platforms(requested), expected)
        with self.assertRaises(ValueError):
            r.preview_platforms("unknown")

    def test_cleanup(self):
        pending = preview("v0.2.1-preview.11", "android")
        pending["assets"][0]["state"] = "starter"
        both = ("desktop", "android")
        releases = [
            preview("v0.2.1-preview.1", *both),
            preview("v0.2.0-preview.30", *both),
            preview("v0.2.1-preview.10", *both),
            preview("v0.2.1-preview.9", *both, "ios"),
            preview("v0.2.0-rc.1", "desktop"),
            preview("v0.2.1-preview.01", "desktop"),
            {**preview("v0.2.1-preview.31"), "draft": True},
            {**preview("v0.2.0"), "prerelease": False},
            pending,
        ]
        self.assertEqual(
            r.preview_tags(releases),
            {
                "desktop": "v0.2.1-preview.10",
                "android": "v0.2.1-preview.10",
                "ios": "v0.2.1-preview.9",
            },
        )
        self.assertEqual(
            r.stale_previews(releases, r.preview_version("v0.2.1-preview.10")),
            ["v0.2.1-preview.1", "v0.2.0-preview.30"],
        )


class AssetTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.repo = "mengdehong/GiliGili"

    def build(self, name, version="0.2.0", build=3, existing=None):
        return r.build_manifest(
            name,
            "stable",
            version,
            "v" + version,
            build,
            self.repo,
            "2026-12-27T00:00:00Z",
            self.root,
            existing,
        )

    def test_android_downgrade(self):
        (self.root / "giligili-android.apk").write_bytes(b"apk-bytes")
        with self.assertRaises(ValueError):
            self.build("android")
        (self.root / "giligili-android-tv.apk").write_bytes(b"tv-apk")
        result = self.build("android")
        self.assertEqual(
            (result["schema"], result["platform"], result["build"]), (1, "android", 3)
        )
        self.assertEqual(result["packages"]["android-arm64-v8a-apk"]["size"], 9)
        self.assertEqual(result["packages"]["android-tv-arm64-v8a-apk"]["size"], 6)
        existing = self.root / "stable.json"
        existing.write_text(json.dumps(result))
        for version, build in [("0.1.9", 4), ("0.2.0", 2)]:
            with self.assertRaises(ValueError):
                self.build("android", version, build, existing)

    def test_windows_portable(self):
        for file in (r.GITHUB / "desktop-installers").read_text().splitlines():
            (self.root / file).write_bytes(b"installer")
        with self.assertRaises(ValueError):
            self.build("desktop")
        for arch in ("x64", "arm64"):
            (self.root / f"giligili-windows-{arch}.portable.zip").write_bytes(b"zip")
        packages = self.build("desktop")["packages"]
        notes = r.render_release_notes("v0.2.0", self.repo, {"desktop"}, self.root, [])
        for arch in ("x64", "arm64"):
            self.assertEqual(
                packages[f"windows-{arch}-exe"]["name"], f"giligili-windows-{arch}.exe"
            )
            file = f"giligili-windows-{arch}.portable.zip"
            self.assertEqual(packages[f"windows-{arch}-portable"]["name"], file)
            self.assertIn(f"v0.2.0/{file})", notes)

    def test_notes(self):
        for file in [
            "giligili-android.apk",
            "giligili-android-tv.apk",
            "giligili-macos-arm64.dmg",
        ]:
            (self.root / file).touch()
        commits = [
            ("fix shared cache", ["shared/storage/src/lib.rs"]),
            ("feat android pip", ["apps/android/src/lib.rs"]),
            ("fix desktop tray", ["apps/desktop/app/src/main.rs"]),
        ]
        notes = r.render_release_notes(
            "v0.2.2", self.repo, {"android"}, self.root, commits
        )
        for text in [
            "### 通用\n- fix shared cache",
            "### Android / Android TV\n- feat android pip",
            "| **Android 手机 / 平板** | ARM64 |",
            "| **Android TV** | ARM64 |",
            "giligili-android.apk",
            "giligili-android-tv.apk",
        ]:
            self.assertIn(text, notes)
        for text in ["fix desktop tray", "Universal", "giligili-macos-arm64.dmg"]:
            self.assertNotIn(text, notes)
