import hashlib
import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from tools.packaging import github


class GitHubTests(unittest.TestCase):
    def test_desktop_requires_components_and_both_portable_builds(self):
        assets = []
        for installer in github.installers("desktop"):
            stem = installer.rsplit(".", 1)[0]
            for name in (installer, stem + "-tui.ggf", stem + "-web.ggf"):
                self.assertEqual(github.artifact_directory("desktop", name), "release")
                assets.append({"name": name})
        for arch in ("x64", "arm64"):
            self.assertFalse(github.has_platform_installers("desktop", assets))
            name = f"giligili-windows-{arch}.portable.zip"
            self.assertEqual(github.artifact_directory("desktop", name), "release")
            assets.append({"name": name})
        self.assertTrue(github.has_platform_installers("desktop", assets))
        assets.remove({"name": "giligili-windows-x64-tui.ggf"})
        self.assertFalse(github.has_platform_installers("desktop", assets))

    def test_android_requires_both_arm64_installers(self):
        apks = [
            {"name": f"giligili-android{suffix}.apk"}
            for suffix in ("", "-tv", "-universal")
        ]
        self.assertTrue(github.has_platform_installers("android", apks[:2]))
        self.assertFalse(github.has_platform_installers("android", apks[:1]))
        self.assertFalse(github.has_platform_installers("android", apks[1:]))

    def test_platform_artifact_routing(self):
        for platform, name, expected in [
            ("desktop", "giligili-macos-arm64.dmg", "release"),
            ("desktop", "giligili-aur.tar.gz", "aur"),
            ("desktop", github.MSIX_NAME, None),
            ("desktop", "giligili-android-universal.apk", None),
            ("android", "giligili-android-universal.apk", None),
            ("android", "giligili-android-tv.apk", "release"),
            ("android", "giligili-build-android.json", "meta"),
            ("ios", "giligili-ios-arm64.app.zip", "release"),
            ("tvos", "giligili-tvos-arm64.ipa", "release"),
        ]:
            self.assertEqual(github.artifact_directory(platform, name), expected)

    def test_stage_checks_metadata_and_attempt_before_rename(self):
        commit = "a" * 40
        run = {
            "id": 12,
            "run_attempt": 2,
            "path": ".github/workflows/release.yml",
            "event": "workflow_dispatch",
            "status": "completed",
            "conclusion": "success",
            "head_branch": "main",
            "head_sha": commit,
            "head_repository": {"full_name": "a/b"},
        }
        payload = b'{"build":15}'
        names = ["giligili-ios-arm64.ipa", "giligili-build-ios.json"]
        assets = [
            {
                "name": name,
                "id": i,
                "expired": False,
                "size_in_bytes": len(payload),
                "digest": "sha256:" + hashlib.sha256(payload).hexdigest(),
            }
            for i, name in enumerate(names, 1)
        ]
        current = run.copy()

        def api(path, operation, *args, stdout=None):
            if path.endswith("/runs"):
                return json.dumps([{"workflow_runs": [run]}])
            if "artifacts?" in path:
                return json.dumps([{"artifacts": assets}])
            if path.endswith("/zip"):
                stdout.write(payload)
                return
            return json.dumps(current)

        with (
            TemporaryDirectory() as tmp,
            patch.object(github.GitHub, "api", side_effect=api),
            redirect_stderr(io.StringIO()),
            redirect_stdout(io.StringIO()) as output,
        ):
            dest = Path(tmp) / "out"

            def stage():
                github.stage("a/b", "main", commit, dest, "ios")

            for key, value in [
                ("size_in_bytes", 1),
                ("digest", "sha256:" + "0" * 64),
                ("expired", True),
            ]:
                with patch.dict(assets[0], {key: value}), self.assertRaises(ValueError):
                    stage()
                self.assertFalse(dest.exists())
            with patch.dict(current, run_attempt=3), self.assertRaises(ValueError):
                stage()
            self.assertFalse(dest.exists())
            stage()
            self.assertEqual((dest / "release" / names[0]).read_bytes(), payload)
            self.assertEqual(
                output.getvalue(),
                "platforms=ios\ndesktop=false\ndesktop_build=\nandroid=false\nandroid_build=\nios=true\nios_build=15\ntvos=false\ntvos_build=\nbuild_run=\nstore=false\naur=false\n",
            )
