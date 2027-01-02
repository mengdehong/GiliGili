import hashlib
import io
import os
import socket
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools.bench import core
from tools.bench.core import media, process
from tools.bench.core import metrics as m
from tools.bench.platform import ProcessTree


def proc(pid, started=0, memory=0, cpu=0):
    return m.ProcessSample(m.ProcessIdentity(pid, started), memory, memory, cpu, 0, 1)


class CoreTests(unittest.TestCase):
    def test_archived_part_urls(self):
        v = core.Video("BV1GJ411x7h7", 2)
        self.assertEqual(v.web_url(), "https://www.bilibili.com/video/BV1GJ411x7h7?p=2")
        self.assertEqual(v.native_url(), "bilibili://video/BV1GJ411x7h7?p=2")
        self.assertRaises(ValueError, core.Video, v.bvid, 0)

    def test_bvid(self):
        self.assertEqual(core.Video.from_bvid("bv1GJ411x7h7").bvid, "BV1GJ411x7h7")
        for bad in (
            "BV123",
            "BV1GJ411x7h!",
            "BV1GJ411x7好",
            " BV1GJ411x7h7",
            "AA1GJ411x7h7",
        ):
            self.assertRaises(ValueError, core.Video.from_bvid, bad)

    def test_version(self):
        self.assertNotIn(core.app_version(), ("", "0.1.0"))
        self.assertEqual(
            core.parse_workspace_version(
                '[workspace.package]\nversion = "0.2.0-preview.1"\n'
            ),
            "0.2.0-preview.1",
        )

    def test_profiles_and_durations(self):
        for name in ("linux-x86_64-weston", "android-device-exo", "a.b"):
            self.assertEqual(core.cli_profile(name), name)
        for bad in ("../escape", "a/b", "", ".abc", "a..b", "abc好"):
            self.assertRaises(ValueError, core.validate_profile, bad)
        self.assertEqual(core.validate_profile(" test "), "test")
        for bad in (" test ", "a" * 65):
            self.assertRaisesRegex(
                ValueError, "invalid_profile_name", core.cli_profile, bad
            )
        for bad in ("-1", "inf", "NaN", " 3", "0_1", "1e40"):
            self.assertRaises(ValueError, core.nonnegative, bad)
        self.assertEqual(core.nonnegative("0"), 0)
        self.assertEqual(core.positive("1e-9"), 1e-9)
        self.assertRaises(ValueError, core.positive, "1e-10")
        self.assertEqual(
            core.path_override("chrome=a=b"), (core.TargetName.Chrome, Path("a=b"))
        )

    def test_package_and_tail(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "pkg"
            self.assertRaises(ValueError, core.package_mb, tmp)
            path.touch()
            self.assertRaises(ValueError, core.package_mb, path)
            path.write_bytes(b"0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n")
            self.assertEqual(core.package_mb(path), 0.00002)
            self.assertEqual(core.stderr_tail(path), "2 | 3 | 4 | 5 | 6 | 7 | 8 | 9")
            self.assertEqual(
                core.sha256_file(path), hashlib.sha256(path.read_bytes()).hexdigest()
            )

    @unittest.skipUnless(os.name == "posix", "Unix")
    def test_collector(self):
        def run(script):
            return process.capture(["sh", "-c", script], 0.3, 4)

        self.assertEqual(run("echo bad >&2; printf good"), b"good")
        for script, msg in (
            ("printf 12345", "output_limit"),
            ("sleep 5", "timeout"),
            ("exit 1", "nonzero"),
        ):
            with self.assertRaisesRegex((RuntimeError, TimeoutError), msg):
                run(script)
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "file"
            with process.private_file(path) as out:
                self.assertEqual(
                    process.stream(["cat"], 2, 100000, b"x" * 100000, out), 100000
                )
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            self.assertEqual(path.read_bytes(), b"x" * 100000)
            self.assertRaises(FileExistsError, process.private_file, path)

    def test_interrupt(self):
        cmd = [sys.executable, "-B", "-c", "print(1)"]
        with patch("tools.bench.platform._interrupted", True):
            self.assertRaises(InterruptedError, process.capture, cmd, 2, 10)
            self.assertEqual(process.capture_cleanup(cmd, 2, 10).strip(), b"1")
            self.assertRaises(
                InterruptedError, process.stream, cmd, 2, 10, b"", io.BytesIO()
            )

    def test_media_shutdown_with_partial_request(self):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "test.mp4").write_bytes(b"test")
            video = media.serve(tmp, "test")
            with (
                socket.create_connection(
                    ("127.0.0.1", video.port), timeout=2
                ) as client,
                video,
            ):
                client.sendall(b"GET /video.mp4 HTTP/1.1\r\n")
            self.assertFalse(video.worker.is_alive())
            self.assertFalse(video.server.clients)

    def test_media(self):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "test.mp4").write_bytes(b"0123456789")
            with media.serve(tmp, "test") as video:

                def request(line):
                    with socket.create_connection(
                        ("127.0.0.1", video.port), timeout=3
                    ) as stream:
                        stream.sendall((line + "\r\n\r\n").encode())
                        return stream.makefile("rb").read().decode()

                self.assertTrue(
                    request("GET /video.mp4 HTTP/1.1").endswith("0123456789")
                )
                head = request("HEAD /video.mp4 HTTP/1.1")
                self.assertIn("Content-Length: 10", head)
                self.assertTrue(head.endswith("\r\n\r\n"))
                partial = request("GET /video.mp4 HTTP/1.1\r\nRange: bytes=4-7")
                self.assertIn("Content-Range: bytes 4-7/10", partial)
                self.assertTrue(partial.endswith("4567"))
                self.assertTrue(
                    request("GET /video.mp4 HTTP/1.0\r\nrAngE: BYTES=-2").endswith("89")
                )
                self.assertIn(
                    "206", request("HEAD /video.mp4 HTTP/1.1\r\nRange: bytes=0-")
                )
                for value in (
                    "10-",
                    "-0",
                    "2-1",
                    "-",
                    "0-1,2-3",
                    "0-18446744073709551616",
                ):
                    self.assertIn(
                        "416",
                        request(f"GET /video.mp4 HTTP/1.1\r\nRange: bytes={value}"),
                    )
                self.assertIn("404", request("GET /other HTTP/1.1"))
            self.assertFalse(video.worker.is_alive())


class MetricsTests(unittest.TestCase):
    def test_simultaneous_tree_sum(self):
        a = m.sample(
            0, 0, m.Phase.Startup, [proc(1, 0, 10 << 20), proc(2, 0, 30 << 20)]
        )
        b = m.sample(
            1, 1000000, m.Phase.Steady, [proc(1, 0, 40 << 20), proc(2, 0, 20 << 20)], a
        )
        self.assertEqual(
            (a.tree_footprint_bytes, b.tree_footprint_bytes), (40 << 20, 60 << 20)
        )

    def test_cpu_identity(self):
        a = m.sample(
            0, 100, m.Phase.Steady, [proc(1, cpu=80000000), proc(2, 1, cpu=900000000)]
        )
        b = m.sample(
            0.2,
            200100,
            m.Phase.Steady,
            [proc(1, cpu=260000000), proc(2, 105, cpu=60000000)],
            a,
        )
        self.assertEqual(b.cpu_percent, 120)
        self.assertIsNone(m.cpu_percent(a, 200, [proc(3, 50)]))
        self.assertIsNone(m.cpu_percent(a, 200, [proc(1, cpu=1)]))

    def test_cpu_wall_time(self):
        a = m.sample(0.1, 0, m.Phase.Steady, [proc(1, cpu=20000000)])
        busy = proc(1, cpu=220000000)
        busy.system_cpu_ns = 50000000
        busy.thread_count = 12
        for end, expected in ((350, 100), (225, 200), (100, None)):
            self.assertEqual(m.cpu_percent(a, end, [busy]), expected)

    def test_incomplete_tree(self):
        self.assertIsNone(
            m.sample(
                0, 0, m.Phase.Startup, [proc(1), proc(2, 1, None)]
            ).tree_footprint_bytes
        )

    def test_memory_mb(self):
        samples = [
            m.sample(0, 0, m.Phase.Steady, [proc(1, memory=v)])
            for v in (100000000, None, 300000000, 110000000)
        ]
        self.assertEqual(m.memory_mb(samples), 110)
        self.assertIsNone(m.memory_mb(samples[1:2]))
        self.assertEqual(m.median([4, 1, 2, 8]), 3)
        self.assertAlmostEqual(m.percentile([10, 0], 0.95), 9.5)

    def test_sample_usage(self):
        root = m.ProcessIdentity(1, 0)

        class Session:
            def observe(self):
                return ProcessTree([root], [root])

            def sample(self, tree):
                return [proc(1, memory=10000000, cpu=round(now[0] * 1e9))]

        now = [0.0]
        checks = []
        with (
            patch("tools.bench.platform.wait_until", lambda t: now.__setitem__(0, t)),
            patch.object(m.time, "monotonic", lambda: now[0]),
        ):
            cpu, mb, samples = m.sample_usage(Session(), root, 1.1, checks.append)
            self.assertAlmostEqual(cpu, 100)
            self.assertEqual((mb, len(samples), len(checks)), (10, 6, 1))
            self.assertRaisesRegex(
                RuntimeError,
                "采样进程已改变",
                m.sample_usage,
                Session(),
                m.ProcessIdentity(1, 1),
                1,
                checks.append,
            )
