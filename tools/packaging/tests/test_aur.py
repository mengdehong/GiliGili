import unittest
from pathlib import Path
from unittest.mock import patch

from tools.packaging import aur


class AurTests(unittest.TestCase):
    def test_arch_identity_and_version_constraints(self):
        info = (
            "pkgname = giligili\npkgver = 1.2.3-1\ndepend = libmpv\ndepend = glibc>=2.4"
        )
        self.assertEqual(aur.dependencies(info, "1.2.3"), "libmpv 'glibc>=2.4'")
        for data, version in [
            (info, "1.2"),
            (info + "\ndepend = 'bad'", "1.2.3"),
            (info + "\npkgver = 1.2.3-1", "1.2.3"),
        ]:
            with self.assertRaises(ValueError):
                aur.dependencies(data, version)

    def test_release_requires_exact_binary_source_and_checksum(self):
        info = f"pkgbase = giligili-bin\n pkgver = 1.2.3\n pkgrel = 2\n epoch = 1\n source = file::https://example.org/releases/download/v1.2.3/{aur.ARCH_BINARY}\n sha256sums = abc\npkgname = giligili-bin"
        self.assertEqual(aur.version(info), "1:1.2.3-2")

        def check(url, checksum):
            aur.validate(info, "giligili-bin", url, "", "v1.2.3", checksum)

        check("https://example.org", "abc")
        with self.assertRaises(ValueError):
            check("https://example.org", "def")
        with self.assertRaises(ValueError):
            check("https://other.org", "abc")

    def test_source_recipe_uses_python_entrypoint(self):

        def make(*args, cwd):
            recipe = (cwd / "PKGBUILD").read_text("utf-8")
            self.assertIn('scripts/packaging build-libmpv "$srcdir/mpv"', recipe)
            self.assertIn("#commit=" + "a" * 40, recipe)
            self.assertEqual(
                args,
                ("makepkg", "--syncdeps", "--noconfirm", "--nobuild", "--noextract"),
            )

        with patch.object(aur, "execute", side_effect=make) as execute:
            aur.build("https://github.com/a/b", "a" * 40, Path.cwd(), True)
            execute.assert_called_once()
