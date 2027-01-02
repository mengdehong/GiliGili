import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from tools.ci import version as v


class VersionTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

        def write(name, text):
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(text.encode())

        write(
            "Cargo.toml",
            '[workspace]\nmembers = ["apps/desktop/*","shared/*"]\n[workspace.package]\nversion = "0.1.24"\n',
        )
        write(
            v.MOBILE,
            '[workspace]\nmembers = ["client","../android","../tvos"]\n[workspace.package]\nversion = "0.2.0-dev"\n',
        )
        for directory, name in [
            ("apps/desktop/app", "giligili"),
            ("shared/app-core", "app-core"),
            ("shared/media-core", "media-core"),
            ("apps/mobile/client", "mobile-client"),
            ("apps/android", "giligili-android"),
            ("apps/tvos", "giligili-tvos"),
            ("ui/nsh/widgets", "ui-nsh-widgets"),
            ("apps/mobile/mpv", "gili-mpv"),
        ]:
            version = (
                'version = "0.1.0"'
                if name in {"media-core", "ui-nsh-widgets", "gili-mpv"}
                else "version.workspace = true"
            )
            write(directory + "/Cargo.toml", f'[package]\nname = "{name}"\n{version}\n')

        def lock(name, packages):
            write(
                name,
                "".join(
                    f'[[package]]\nname = "{key}"\nversion = "{value}"\n\n'
                    for key, value in packages.items()
                ),
            )

        lock(
            "Cargo.lock",
            {
                "giligili": "0.1.24",
                "app-core": "0.1.24",
                "media-core": "0.1.0",
                "vendor": "0.0.2",
            },
        )
        lock(
            "apps/mobile/Cargo.lock",
            {
                "app-core": "0.1.24",
                "giligili-android": "0.2.0-dev",
                "giligili-tvos": "0.2.0-dev",
                "mobile-client": "0.2.0-dev",
                "ui-nsh-widgets": "0.1.0",
            },
        )
        for path in ["apps/tui/Cargo.lock", "apps/web/nsh/Cargo.lock"]:
            lock(path, {"app-core": "0.1.24"})
        lock("apps/mobile/mpv/Cargo.lock", {"gili-mpv": "0.1.0", "media-core": "0.1.0"})
        write(
            v.GRADLE,
            "android {\n  def defaultVersionCode = 2\n  versionCode = ciVersionCode ? Integer.parseInt(ciVersionCode) : defaultVersionCode\n  versionName = '0.2.0-dev'\n}\n",
        )
        write(
            v.PLIST,
            "<plist><dict>\n<key>CFBundleShortVersionString</key><string>0.2.0</string>\n<key>CFBundleVersion</key><string>2</string>\n</dict></plist>\n",
        )

    def test_successors(self):
        parse = v.ReleaseVersion.parse
        stable = parse("0.1.24")
        for text in ["0.1.25-preview.1", "0.2.0-preview.1", "1.0.0-preview.12"]:
            self.assertTrue(parse(text).valid_for(stable))
        for text in [
            "0.1.24-preview.1",
            "0.1.26-preview.1",
            "0.2.1-preview.1",
            "0.2.0",
        ]:
            self.assertFalse(parse(text).valid_for(stable))
        for text in [
            "0.2.0-preview.0",
            "0.2.0-preview.01",
            "0.2.0-beta.1",
            "01.0.0",
            "0.2",
            f"{2**64}.0.0",
        ]:
            with self.assertRaises(ValueError):
                parse(text)

    def test_legacy_preview(self):
        v.check(root=self.root)
        with self.assertRaises(ValueError):
            v.check(True, self.root)
        v.preview("0.1.25-preview.3", self.root)
        self.assertEqual(
            v.workspace_version(self.root / "Cargo.toml"), "0.1.25-preview.3"
        )
        self.assertEqual(v.workspace_version(self.root / v.MOBILE), "0.2.0-dev")

    def test_sync_unified(self):
        root = self.root
        independent = [
            root / name
            for name in (
                "apps/mobile/mpv/Cargo.lock",
                "apps/mobile/mpv/Cargo.toml",
                "ui/nsh/widgets/Cargo.toml",
            )
        ]
        before = [p.read_bytes() for p in independent]
        v.preview("0.2.0-preview.5", root)
        v.check(True, root)
        self.assertEqual(v.workspace_version(root / v.MOBILE), "0.2.0-preview.5")
        self.assertEqual(v.android(v.read(root / v.GRADLE)), ("0.2.0-preview.5", 2))
        self.assertEqual(v.apple(v.read(root / v.PLIST)), ("0.2.0", 2))
        self.assertEqual([p.read_bytes() for p in independent], before)
        v.sync("0.2.0", root)
        v.check(root=root)
        gradle = root / v.GRADLE
        gradle.write_text(v.read(gradle).replace("0.2.0", "0.2.1"))
        with self.assertRaises(ValueError):
            v.check(root=root)
        v.sync(root=root)
        v.check(True, root)

    def test_local_lock_entries(self):
        lock = self.root / "Cargo.lock"
        local = b'[[package]]\r\nname = "lib"\r\nversion = "1"\r\n'
        remote = local + b'source = "registry"\r\n'
        lock.write_bytes(remote + local)
        self.assertEqual(
            v.lock_versions(lock, {"lib": "2"}, True, True).encode(),
            remote + local.replace(b'"1"', b'"2"'),
        )
        for content in (remote, local * 2):
            lock.write_bytes(content)
            for update in (True, False):
                with self.assertRaises(ValueError):
                    v.lock_versions(lock, {"lib": "1"}, True, update)

    def test_build_numbers(self):
        for args, result in [
            ("desktop", 1),
            ("android", 3),
            ("ios --published 5 --published 3", 6),
            ("tvos --published 5 --published 8 --attempt 2", 10),
            ("android --published 4 --override 10", 10),
        ]:
            self.assertEqual(v.build_number(args.split(), self.root), result)
        for args in [
            "android --published 4 --override 4",
            "desktop --attempt 0",
            "android --published 2147483647",
            f"ios --published {v.MAX_U64}",
        ]:
            with self.assertRaises(ValueError):
                v.build_number(args.split(), self.root)
