import hashlib
import os
import shutil
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
from zipfile import ZipFile

from tools.ci import mobile


class MobileTests(unittest.TestCase):
    def test_java_proxy(self):
        self.assertEqual(
            mobile.proxy_options("http://Proxy.LOCAL:8118/"),
            "-Dhttp.proxyHost=proxy.local -Dhttp.proxyPort=8118 -Dhttps.proxyHost=proxy.local -Dhttps.proxyPort=8118",
        )
        for url in (
            "https://user:secret@host:8080",
            "http://host",
            "http://host:0",
            "http://host:65536",
        ):
            self.assertIsNone(mobile.proxy_options(url))

    def test_last_available_runtime(self):
        data = {
            "runtimes": [
                {"isAvailable": available, "identifier": name}
                for available, name in [
                    (True, "tvOS-25"),
                    (True, "tvOS-26"),
                    (False, "tvOS-27"),
                    (True, "iOS-27"),
                ]
            ]
        }
        self.assertEqual(mobile.runtime(data, "tvOS"), "tvOS-26")
        self.assertEqual(mobile.runtime(data, "iOS"), "iOS-27")
        with self.assertRaises(ValueError):
            mobile.runtime(data, "visionOS")

    def test_stage(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            work = root / "outputs/mobile/build/tvos/project"
            work.mkdir(parents=True)
            for tree in mobile.TREES:
                (root / tree).mkdir(parents=True)
            (root / "apps/android/app/build").mkdir(parents=True)
            (root / "shared/storage/target").mkdir(parents=True)
            source = root / "shared/file"
            source.write_text("before")
            deleted = root / "shared/deleted"
            deleted.touch()
            nested = root / "shared/build/tvos/project"
            nested.mkdir(parents=True)
            for invalid in [root, nested]:
                with self.assertRaises(ValueError):
                    mobile.stage(root, invalid)
            mobile.stage(root, work)
            self.assertFalse((work / "apps/android/app/build").exists())
            self.assertFalse((work / "shared/storage/target").exists())
            file = work / "shared/file"
            os.utime(file, (0, 0))
            inode = file.stat().st_ino
            deleted.unlink()
            mobile.stage(root, work)
            self.assertFalse((work / "shared/deleted").exists())
            self.assertEqual(file.stat().st_mtime, 0)
            self.assertEqual(file.stat().st_ino, inode)
            source.write_text("change")
            os.utime(source, (0, 0))
            mobile.stage(root, work)
            self.assertEqual(file.read_text(), "change")
            self.assertGreater(file.stat().st_mtime, 0)
            self.assertNotEqual(file.stat().st_ino, inode)

    @unittest.skipUnless(os.name == "posix", "Unix symlinks")
    def test_stage_symlinks(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            work = root / "build/tvos/project"
            work.mkdir(parents=True)
            for name in ("apps", "ui", ".content-staged"):
                (work / name).symlink_to(root)
                with self.assertRaises(ValueError):
                    mobile.stage(root, work)
                (work / name).unlink()

    @unittest.skipUnless(shutil.which("unzip"), "unzip required")
    def test_mpv_checksum_cache_and_slices(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            archive = root / "source.zip"
            with ZipFile(archive, "w") as bundle:
                for arch in ("ios-arm64", "tvos-arm64_arm64e"):
                    bundle.writestr(f"mpv.xcframework/{arch}/libmpv.a", b"mpv")
                    bundle.writestr(f"mpv.xcframework/{arch}/Foo.framework/Foo", b"foo")
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            url = "https://example.invalid/library.zip"
            run = mobile.subprocess.run

            def download(args, **kwargs):
                if args[0] == "curl":
                    return shutil.copy(archive, args[-1])
                return run(args, **kwargs)

            with patch.object(
                mobile.subprocess, "run", side_effect=download
            ) as commands:
                with self.assertRaisesRegex(ValueError, "Checksum mismatch"):
                    mobile.fetch(root, "0" * 64 + " " + url)
                dest = mobile.fetch(root, digest + " " + url)
                commands.reset_mock()
                self.assertEqual(mobile.fetch(root, digest + " " + url), dest)
                commands.assert_not_called()
            self.assertEqual(
                [p.name for p in mobile.library_paths(dest, "ios-arm64")],
                ["Foo", "libmpv.a"],
            )
            with self.assertRaises(ValueError):
                mobile.library_paths(dest, "ios-arm64_x86_64-simulator")
