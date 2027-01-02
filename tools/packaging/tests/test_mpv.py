import io
import os
import unittest
from contextlib import redirect_stderr
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from tools.packaging import mpv


class MpvTests(unittest.TestCase):
    def test_target_arch_precedence(self):
        with (
            patch.object(mpv.platform, "machine", return_value="ARM64"),
            patch.dict(
                os.environ, GILIGILI_MPV_ARCH="", RUST_TARGET="x86_64-apple-darwin"
            ),
        ):
            self.assertEqual(mpv.target_arch(), "x86_64")
            os.environ["GILIGILI_MPV_ARCH"] = "arm64"
            self.assertEqual(mpv.target_arch(), "aarch64")
            del os.environ["GILIGILI_MPV_ARCH"]
            with patch.object(mpv.platform, "machine", return_value="AMD64"):
                os.environ["RUST_TARGET"] = "aarch64-pc-windows-msvc"
                self.assertEqual(mpv.target_arch(), "aarch64")
                os.environ["RUST_TARGET"] = "unknown-target"
                self.assertEqual(mpv.target_arch(), "x86_64")
            del os.environ["RUST_TARGET"]
            self.assertEqual(mpv.target_arch(), "aarch64")

    def test_intel_macos_build_on_arm_host(self):
        symbols = "T _mpv_giligili_render_corevideo_v3\nT _mpv_giligili_interpolate_v1"

        def build(*args, cwd, env, **kwargs):
            self.assertEqual(env["GILIGILI_MPV_ARCH"], "x86_64")
            output = Path(cwd) / "build"
            output.mkdir()
            (output / mpv.LIBRARY).touch()

        with (
            TemporaryDirectory() as tmp,
            patch.object(mpv, "OS", "macos"),
            patch.object(mpv, "LIBRARY", "libmpv.2.dylib"),
            patch.object(mpv.platform, "machine", return_value="arm64"),
            patch.dict(
                os.environ, GILIGILI_MPV_ARCH="", RUST_TARGET="x86_64-apple-darwin"
            ),
            patch.object(mpv, "cache_root", return_value=Path(tmp)),
            patch.object(mpv, "execute", side_effect=build),
            patch.object(mpv, "read", return_value=symbols) as read,
        ):
            library = mpv.cached_library()
            self.assertTrue(library.parent.name.startswith("macos-x86_64-"))
            self.assertEqual(read.call_args.args[:4], ("nm", "-arch", "x86_64", "-gU"))

    def test_development_resolution(self):
        with (
            TemporaryDirectory() as tmp,
            patch.object(mpv, "ROOT", Path(tmp)),
            patch.object(mpv, "OS", "linux"),
            patch.object(mpv, "verify_mpv") as verify,
            patch.object(mpv, "cached_library") as cached,
        ):
            local = Path(tmp) / "target/mpv/build" / mpv.LIBRARY
            local.parent.mkdir(parents=True)
            local.touch()
            configured = Path(tmp) / "configured"
            configured.touch()
            with patch.dict(os.environ, GILIGILI_PATCHED_LIBMPV=str(configured)):
                self.assertEqual(mpv.development_library(), configured.resolve())
                verify.assert_called_once_with(configured.resolve())
                configured.unlink()
                with redirect_stderr(io.StringIO()) as stderr:
                    self.assertEqual(mpv.development_library(), local)
                self.assertIn("指定的 libmpv 不可用", stderr.getvalue())
                cached.assert_not_called()
            with patch.dict(os.environ, GILIGILI_PATCHED_LIBMPV=""):
                verify.side_effect = ValueError("invalid")
                self.assertIs(mpv.development_library(), cached.return_value)
                cached.assert_called_once_with(preparing=True)

    @unittest.skipUnless(mpv.OS == "linux", "Linux build output")
    def test_cache_rebuild_and_staging(self):
        deps = "[libasound.so.2] [libpulse.so.0] [libvulkan.so.1]"

        def read(command, *args):
            return deps if command == "readelf" else "T mpv_giligili_vulkan_abi_v1"

        def compile_output(*args, cwd, **kwargs):
            build = Path(cwd) / "build"
            build.mkdir()
            for name in ("glslang.LICENSE", "libass.LICENSE", mpv.LIBRARY):
                (build / name).write_text(name, encoding="utf-8")

        with (
            TemporaryDirectory() as tmp,
            patch.object(mpv, "cache_root", return_value=Path(tmp)),
            patch.object(mpv, "read", side_effect=read),
            patch.object(mpv, "execute", side_effect=compile_output) as execute,
        ):
            library = mpv.cached_library()
            self.assertTrue(library.is_file())
            mpv.build(Path(tmp))
            execute.assert_called_once()
            self.assertEqual(
                (Path(tmp) / "build" / mpv.LIBRARY).read_bytes(), library.read_bytes()
            )
            with self.assertRaisesRegex(ValueError, "fresh"):
                mpv.build(Path(tmp))
            library.unlink()
            self.assertEqual(mpv.cached_library(), library)
            self.assertEqual(execute.call_count, 2)
            self.assertTrue(library.is_file())
