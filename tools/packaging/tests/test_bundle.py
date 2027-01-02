import unittest
from pathlib import Path
from xml.etree import ElementTree as ET

from tools.packaging import SCRIPTS
from tools.packaging.bundle import linux_deps, macos


class BundleTests(unittest.TestCase):
    def test_classifies_sonames(self):
        groups = {
            "bundle": [
                "libpulse.so.0",
                "libpulsecommon-15.99.so",
                "libasound.so.2",
                "libxcb-xkb.so.1",
            ],
            "host": [
                "libglib-2.0.so.0",
                "libgobject-2.0.so.0",
                "libgmodule-2.0.so.0",
                "libgio-2.0.so.0",
                "libgthread-2.0.so.0",
                "libGL.so.1",
                "libxcb.so.1",
                "libc.so.6",
                "ld-linux-aarch64.so.1",
                "ld-linux-x86-64.so.2",
            ],
            "forbidden": [
                "libpipewire-0.3.so.0",
                "libjack.so.0",
                "libavcodec.so.62",
                "libass.so.9",
                "libplacebo.so.360",
            ],
        }
        for kind, names in groups.items():
            for name in names:
                self.assertEqual(linux_deps.policy(name), kind, name)
        with self.assertRaises(ValueError):
            linux_deps.policy("libunknown.so.1")

    def test_distribution_preserves_custom_mpv_and_compresses_dmg(self):
        mpv = Path("Frameworks/libmpv.2.dylib")
        dependency = mpv.with_name("libavcodec.dylib")
        self.assertIsNone(macos.strip_command(mpv, mpv))
        self.assertEqual(
            macos.strip_command(dependency, mpv), ["strip", "-x", dependency]
        )
        self.assertEqual(
            macos.installer_config(Path("stage"), Path("GiliGili.app"))["format"],
            "ULMO",
        )

    def test_launch_environment_enables_space_efficient_malloc(self):
        root = ET.parse(SCRIPTS / "macos/Info.plist").getroot()
        self.assertEqual((root.tag, root.get("version")), ("plist", "1.0"))
        self.assertEqual([child.tag for child in root], ["dict"])
        for node in root.iter("dict"):
            keys = set()
            for key, value in zip(node[::2], node[1::2], strict=True):
                self.assertEqual(key.tag, "key")
                self.assertNotIn(key.text, keys)
                keys.add(key.text)
                self.assertNotEqual(value.tag, "key")
        value = root[0]
        for key in ("LSEnvironment", "MallocSpaceEfficient"):
            self.assertEqual(value.tag, "dict")
            value = dict(zip((k.text for k in value[::2]), value[1::2]))[key]
        self.assertEqual((value.tag, value.text), ("string", "1"))

    def test_only_duplicate_rpaths_removed(self):
        data = "cmd LC_RPATH\n path a b (offset 12)\ncmd LC_OTHER\n path a b (offset 12)\ncmd LC_RPATH\n path a b (offset 12)"
        self.assertEqual(macos.duplicate_paths(data), ["a b"])
