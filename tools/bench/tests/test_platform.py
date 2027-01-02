import json
import os
import plistlib
import socket
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools.bench.core import AppTarget, TargetKind, TargetName, json_value
from tools.bench.core.metrics import ProcessIdentity
from tools.bench.platform import Display, descendants
from tools.bench.platform.linux import (
    Linux,
)
from tools.bench.platform.linux import (
    desktop as d,
)
from tools.bench.platform.linux import (
    parse as lp,
)
from tools.bench.platform.linux import (
    processes as linux,
)
from tools.bench.platform.macos import (
    Macos,
    footprint,
    presets,
    windows,
)
from tools.bench.platform.macos import (
    capture as cap,
)
from tools.bench.platform.macos import (
    environment as env,
)
from tools.bench.platform.macos import (
    processes as mac,
)
from tools.bench.platform.macos.chrome import (
    HOME_PAGE,
    Browser,
    Launch,
    Profile,
    devtools,
    profile,
)
from tools.bench.platform.macos.geometry import Pixels
from tools.bench.platform.macos.geometry import WindowBounds as Rect
from tools.bench.platform.windows import parse as wp


class PlatformTests(unittest.TestCase):
    def test_descendants(self):
        root, child, grand, other = [
            ProcessIdentity(*p) for p in ((2, 50), (3, 51), (4, 52), (5, 49))
        ]
        children = {2: [child, other], 3: [grand]}
        self.assertEqual(descendants(children, [root]), {root, child, grand})
        self.assertEqual(descendants(children, [child]), {child, grand})


class LinuxTests(unittest.TestCase):
    def test_proc_stat(self):
        line = "42 (Web Content (1)) S 10 42 42 0 -1 4194304 1 0 2 0 150 45 0 0 20 0 8 0 123456 9000 500"
        self.assertEqual(
            lp.parse_proc_stat(line), lp.ProcStat("S", 10, 42, 150, 45, 8, 123456)
        )

    def test_ticks(self):
        self.assertEqual(lp.ticks_to_ns(150, 100), 1500000000)
        self.assertIsNone(lp.ticks_to_ns(1, 0))
        self.assertIsNone(lp.ticks_to_ns(2**64 - 1, 1))
        self.assertEqual(
            lp.starttime_to_unix_micros(1700000000, 250, 100), 1700000002500000
        )
        self.assertEqual(
            lp.parse_btime("cpu 1 2 3\nbtime 1798022514\nprocesses 10\n"), 1798022514
        )

    def test_memory(self):
        smaps = "555-666 ---p 0 0:0 0 [rollup]\nRss: 2600 kB\nPss: 421 kB\n"
        status = lp.parse_proc_status(
            "Uid:\t999\t1000\t1000\t1000\nVmRSS:\t2752 kB\nThreads:\t12\n"
        )
        self.assertEqual(status, lp.ProcStatus(2752 * 1024, 12, 1000))
        self.assertEqual(
            lp.select_linux_memory(smaps, status), (421 * 1024, 2752 * 1024)
        )
        self.assertEqual(lp.select_linux_memory(None, status), (2752 * 1024,) * 2)
        self.assertEqual(
            lp.select_linux_memory(smaps, lp.ProcStatus()), (421 * 1024, 2600 * 1024)
        )

    def test_environment(self):
        self.assertEqual(
            lp.parse_os_release('NAME="Arch Linux"\nPRETTY_NAME="Arch Linux"\n'),
            "Arch Linux",
        )
        cpu = "\n\n".join(
            f"processor : {i}\nmodel name : AMD Ryzen 9 7950X\nphysical id : 0\ncore id : {i // 2}"
            for i in range(3)
        )
        self.assertEqual(lp.parse_cpuinfo(cpu), ("AMD Ryzen 9 7950X", 2, 3))
        self.assertEqual(
            lp.parse_meminfo_total_bytes("MemTotal:       32768000 kB\n"),
            32768000 * 1024,
        )
        self.assertEqual(
            [
                g.model
                for g in lp.parse_lspci_gpus(
                    "01:00.0 VGA compatible controller: NVIDIA Corporation AD104\n05:00.0 Audio device: Intel\n"
                )
            ],
            ["NVIDIA Corporation AD104"],
        )

    def test_virtualization(self):
        for virt, product, cpu, expected in (
            ("kvm", None, None, True),
            ("none", "QEMU", None, False),
            (None, "Standard PC (Q35)", None, True),
            (None, "ThinkPad", "flags : fpu sse hypervisor", True),
            (None, "ThinkPad", "flags : fpu sse", False),
        ):
            self.assertIs(
                lp.detect_virtualized_strings(virt, product, None, cpu), expected
            )

    @unittest.skipUnless(sys.platform == "linux", "Linux /proc")
    def test_current_process(self):
        pid = os.getpid()
        p = linux.identity(pid)
        a = linux.read_usage(p)
        for v in (a.footprint_bytes, a.rss_bytes, a.thread_count, a.user_cpu_ns):
            self.assertGreater(v, 0)
        self.assertEqual(a.system_cpu_ns, 0)
        self.assertIsNotNone(linux.process_cpu_time_ns(pid))
        sum(i * 3 for i in range(20000))
        b = linux.read_usage(p)
        self.assertGreater(b.user_cpu_ns, a.user_cpu_ns)
        self.assertNotEqual(b.user_cpu_ns % (10**9 // linux.clock_ticks()), 0)
        self.assertIsNone(linux.read_usage(ProcessIdentity(pid, 1)).footprint_bytes)
        platform = Linux()
        session = platform.session(platform.inspect_target("custom", sys.executable))
        tree = session.observe()
        self.assertIn(p, tree.roots)
        self.assertIn(p, tree.members)
        host = platform.snapshot()
        self.assertEqual(host.os, "Linux")
        self.assertTrue(host.os_build)
        self.assertGreater(host.memory_bytes, 0)
        self.assertGreater(host.cpu_logical_cores, 0)
        self.assertIn(host.memory_metric, ("pss_mb", "rss_mb"))
        self.assertNotIn("window_mode", json_value(host))

    def test_niri(self):
        data = '{"Ok":{"Windows":[{"id":12,"pid":999,"layout":{"window_size":[800,600]}},{"id":77,"pid":4242,"layout":{"window_size":[1280,800]}}]}}'
        self.assertEqual(
            d.parse_niri_window(data, [ProcessIdentity(4242, 100)]),
            d.WindowInfo(77, 4242, 1280, 800),
        )
        outputs = '{"Ok":{"Outputs":{"DP-1":{"modes":[{"width":3840,"height":2160,"refresh_rate":60000}],"current_mode":0,"logical":{"x":0,"y":0,"width":2560,"height":1440,"scale":1.5}}}}}'
        self.assertEqual(
            d.parse_niri_primary_display(outputs),
            Display(3840, 2160, 2560, 1440, 1.5, 60),
        )
        self.assertIsNone(d.parse_niri_window("{}", []))

    @unittest.skipUnless(os.name == "posix", "Unix sockets")
    def test_niri_socket(self):
        import threading

        with (
            tempfile.TemporaryDirectory() as tmp,
            socket.socket(socket.AF_UNIX) as server,
        ):
            path = Path(tmp) / "niri.wayland-1.8230.sock"
            server.bind(str(path))
            server.listen()
            server.settimeout(2)

            def reply():
                with server.accept()[0] as conn:
                    data = conn.recv(100)
                    conn.sendall(data + b"extra\n")

            worker = threading.Thread(target=reply)
            worker.start()
            try:
                self.assertEqual(d.niri_request(path, '"Windows"\n'), '"Windows"\n')
            finally:
                worker.join()

    def test_traces(self):
        self.assertEqual(
            d.parse_window_presented(
                "other\ngiligili.startup stage=WindowPresented elapsed_us=142500 width=1280 height=800\n"
            ),
            d.WindowPresentedTrace(142500, 1280, 800),
        )
        self.assertEqual(
            d.parse_window_presented(
                "giligili.startup stage=WindowPresented elapsed_us=99000\n"
            ),
            d.WindowPresentedTrace(99000, None, None),
        )
        trace = "giligili.playback resolution=1920x1080 codec=hevc danmaku=on\ngiligili.playback resolution=3840x2160 codec=h264 danmaku=off\n"
        self.assertEqual(
            d.parse_playback_trace(trace),
            d.ObservedPlayback(3840, 2160, "h264", True, True),
        )
        hevc = d.parse_playback_trace(
            "giligili.playback resolution=3840x2160 codec=hevc danmaku=off\n"
        )
        self.assertTrue(not hevc.avc and hevc.danmaku_off)
        self.assertFalse(d.has_wayland_first_commit("wl_surface#20.commit()"))
        for c in "#@":
            self.assertTrue(
                d.has_wayland_first_commit(
                    f"wl_surface{c}12.attach(wl_buffer{c}20, 0, 0)\nwl_surface{c}12.commit()"
                )
            )

    def test_busctl(self):
        self.assertEqual(d.parse_busctl_u32("u 12345\n"), 12345)
        self.assertEqual(d.parse_busctl_i64("x 15250000\n"), 15250000)
        self.assertEqual(d.parse_busctl_string('s "Playing"\n'), "Playing")
        self.assertEqual(
            d.wayland_from_niri_socket(Path("/run/user/1000/niri.wayland-1.8230.sock")),
            "wayland-1",
        )

    def test_settings_progress(self):
        for quality in ("P1080", "P4k"):
            settings = d.benchmark_settings(quality)
            self.assertEqual(settings["media"]["video_quality"], {"fixed": quality})
            self.assertEqual(settings["media"]["codecs"], ["Avc", "Hevc", "Av1"])
            self.assertEqual(settings["media"]["hdr"], "off")
            self.assertFalse(settings["danmaku"]["enabled"])
        before = d.Progress(10, 0)
        before.verify(d.Progress(25, 15))
        for v in (10, 60):
            self.assertRaises(RuntimeError, before.verify, d.Progress(v, 15))

    def test_x11_and_accounts(self):
        self.assertEqual(
            d.parse_x11_geometry(
                "WINDOW=12345\nX=0\nY=0\nWIDTH=1280\nHEIGHT=800\nSCREEN=0\n"
            ),
            (1280, 800),
        )
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            self.assertRaises(ValueError, d.resolve_accounts_dir, path)
            (path / "accounts.sqlite3").touch()
            self.assertEqual(d.resolve_accounts_dir(path), path)
            with d.IsolatedProfile.create("automatic", path, [1280, 800]) as isolated:
                root = Path(isolated.apply_env({})["HOME"])
                self.assertEqual(
                    json.loads((root / "config/giligili/settings.json").read_text()),
                    d.benchmark_settings("automatic"),
                )
                self.assertTrue((root / "data/giligili/accounts.sqlite3").exists())
            self.assertFalse(root.exists())


class WindowsTests(unittest.TestCase):
    def test_filetime(self):
        sample = wp.WINDOWS_TO_UNIX_EPOCH_100NS + 17000000000000000 + 123450
        self.assertEqual(
            wp.filetime_to_unix_micros(sample & 0xFFFFFFFF, sample >> 32),
            1700000000012345,
        )
        self.assertIsNone(wp.filetime_to_unix_micros(0, 0))
        self.assertEqual(wp.filetime_to_cpu_ns(25000000, 0), 2500000000)

    def test_memory(self):
        for private in (120000000, None, 0):
            self.assertEqual(
                wp.select_memory_bytes(private, 180000000),
                (private or 180000000, 180000000),
            )
        self.assertEqual(wp.select_memory_bytes(None, 0), (None, None))

    def test_virtualization_and_version(self):
        for vendor, product in (
            ("QEMU", "Standard PC (Q35 + ICH9, 2009)"),
            ("Microsoft Corporation", "Virtual Machine"),
            ("VMware, Inc.", "VMware7,1"),
        ):
            self.assertTrue(wp.detect_virtualized(vendor, product, None))
        self.assertIs(
            wp.detect_virtualized("ASUS", "ROG STRIX", "American Megatrends"), False
        )
        self.assertIsNone(wp.detect_virtualized(None, None, None))
        self.assertEqual(
            wp.format_os_version("Windows 10 Pro", "24H2", "26100"),
            "Windows 11 Pro 24H2",
        )
        self.assertEqual(wp.format_os_build("26100", 2033), "26100.2033")

    def test_path(self):
        self.assertEqual(
            wp.normalize_windows_path(r"\\?\C:\Users\Test\GiliGili.EXE"),
            r"c:\users\test\giligili.exe",
        )


class MacTests(unittest.TestCase):
    @unittest.skipUnless(os.name == "posix", "Unix pipes")
    def test_probe_transport(self):
        script = """import json,sys
for line in sys.stdin:
    r=json.loads(line)
    assert r["command"]=="window-probe" and r["pid"]==42
    if r["op"]=="capture-info":
        value={"width":1280,"native":2}
    elif r["op"]=="ocr":
        assert r["scale"]==2 and r["clock"]
        value=[{"bounds":{"x_pt":0,"y_pt":0,"width_pt":1,"height_pt":1},"text":"01:23 / 04:56"}]
    else:
        value={"exists":False,"bounds":None,"nodes":[],"fullscreen":False}
    print(json.dumps(value),flush=True)
"""
        popen = subprocess.Popen

        def launch(cmd, **kwargs):
            return popen([sys.executable, "-B", "-c", script], **kwargs)

        with (
            patch.object(cap, "probe_binary", return_value="probe"),
            patch.object(cap.subprocess, "Popen", side_effect=launch),
        ):
            result = cap.window_request(
                42, {"Position": {"window": 7, "piliplus": False, "duration": None}}
            )
            self.assertEqual(result, 83)

    def test_apple_ticks(self):
        tb = mac.MachTimebase.new(125, 3)
        self.assertEqual(tb.nanoseconds(24000000), 1000000000)
        self.assertEqual(tb.nanoseconds(1), 41)
        ticks = (2**64 - 1) // 125
        self.assertEqual(tb.nanoseconds(ticks * 3), ticks * 125)
        self.assertIsNone(tb.nanoseconds(2**64 - 1))

    def test_intel_ticks(self):
        for n in (1000000000, 2**64 - 1):
            self.assertEqual(mac.MachTimebase.new(1, 1).nanoseconds(n), n)
        self.assertIsNone(mac.MachTimebase.new(125, 0))

    def test_isolated_chrome(self):
        s = mac.Session(
            AppTarget.from_executable(
                "chrome", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
            )
        )

        def p(pid, parent, group, start):
            return mac.Process(ProcessIdentity(pid, start), parent, group, 501)

        entries = [
            p(10, 1, 10, 50),
            p(11, 10, 10, 51),
            p(12, 11, 12, 52),
            p(20, 1, 20, 20),
            p(21, 20, 20, 60),
        ]
        self.assertFalse(s.observe_entries(entries, 501).members)
        s.group = 10
        s.launched_root = entries[0].identity
        tree = s.observe_entries(entries, 501)
        self.assertEqual(tree.roots, [s.launched_root])
        self.assertEqual(tree.members, [n.identity for n in entries[:3]])
        later = s.observe_entries(
            [p(12, 1, 12, 52), p(10, 1, 10, 100), p(14, 10, 10, 101)], 501
        )
        self.assertFalse(later.roots)
        self.assertEqual(later.members, tree.members[2:])

    def test_footprint(self):
        data = "App [10]: 64-bit Footprint: 500 B (16384 bytes per page)\nphys_footprint: 515 B\nHelper [11]: 64-bit Footprint: 100 B\nphys_footprint: 125 B\nSummary Footprint: 570 B\n"
        result = footprint.parse(data, [10, 11])
        self.assertEqual(
            (result.dedup_bytes, result.auxiliary_phys_footprint_bytes), (570, 640)
        )
        self.assertRaises(ValueError, footprint.parse, data, [10, 12])
        self.assertRaises(
            ValueError, footprint.parse, data.split("Summary")[0], [10, 11]
        )

    def test_single_footprint(self):
        result = footprint.parse(
            "App [10]: 64-bit Footprint: 1,500 B (16384 bytes per page)", [10]
        )
        self.assertEqual(result.dedup_bytes, 1500)
        self.assertIsNone(result.auxiliary_phys_footprint_bytes)

    def test_physical_resolution(self):
        self.assertEqual(
            env.physical_pixels("spdisplays_2560x1664Retina"), Pixels(2560, 1664)
        )
        self.assertEqual(
            env.physical_pixels("3840 × 2160 at 60 Hz"), Pixels(3840, 2160)
        )
        for text in ("3,840 wide, 2160 high", "4K at 60 Hz"):
            self.assertIsNone(env.physical_pixels(text))

    def test_cursor(self):
        left, right = Rect(-50, 0, 650, 800), Rect(600, 0, 400, 800)
        self.assertEqual(windows.safe_position(1000, 800, [left]), (999, 0))
        self.assertIsNone(windows.safe_position(1000, 800, [left, right]))

    def test_baseline_display(self):
        windows.check_baseline_display(Display(3420, 2224, 1710, 1112, 2, 120))
        for bad in (None, Display(1920, 1080, 1920, 1080, 1, 120)):
            self.assertRaises(ValueError, windows.check_baseline_display, bad)

    def test_baseline_window(self):
        good = Rect(0, 0, 1280, 800)
        for r in (good, Rect(0, 0, 1280, 801)):
            windows.check_baseline_window([r])
        for bad in ([Rect(0, 0, 1710, 1073)], [good, good], []):
            self.assertRaises(ValueError, windows.check_baseline_window, bad)

    def test_fullscreen(self):
        safe = Rect(0, 38, 1710, 1074)
        for x, y, full, expected in (
            (0, 38, True, True),
            (0, 39, True, True),
            (0, 39, False, False),
            (0, 40, True, False),
            (1710, 38, True, False),
        ):
            self.assertEqual(
                cap.matches(Rect(x, y, 1710, 1112 - y), safe, full), expected
            )

    def test_capture_scale(self):
        for scale in (1.0, 2.0):
            self.assertEqual(cap.capture_scale(1280, False, scale), scale)
            self.assertEqual(cap.capture_scale(1280, True, scale), 0.25)

    def test_piliplus_clock(self):
        self.assertEqual(cap.piliplus_clock(["position: 1:01\nduration: 2:00"]), 61)
        for text in ("position: 1:01\nduration: 1:00", "position: 1:01"):
            self.assertIsNone(cap.piliplus_clock([text]))

    def test_clocks(self):
        self.assertEqual(cap.seconds("1:02:03"), 3723)
        for text in ("0:60", "1:2", "34", "00::00", "01:03:20:02"):
            self.assertIsNone(cap.seconds(text))
        for text in (
            "99:00 / 00:03",
            "00:00 / 00:00",
            "11:22 / 123:456",
            "1234:11 / 04:44",
        ):
            self.assertIsNone(cap.clock([label(0, 0, text)], True))
        rows = [label(0, 0, "time 01:23 / 04:56")]
        self.assertEqual(cap.clock(rows, True), 83)
        self.assertIsNone(cap.clock(rows, False))

    def test_clock_row(self):
        for y, result in ((1, 15), (32, None)):
            self.assertEqual(
                cap.clock([label(0, 0, "0:15"), label(50, y, "1:30")]), result
            )

    def test_avc(self):
        rows = [
            label(0, 0, "视频流"),
            label(54, 0, "1920×1080 HEVC"),
            label(54, 25, "AVC"),
        ]
        self.assertEqual(
            cap.video_stream(rows, True), cap.StreamProbe(1920, 1080, "1920×1080 HEVC")
        )
        self.assertEqual(cap.video_stream(rows, False), cap.StreamProbe(1920, 1080))
        rows[1] = label(54, 0, "1920×1080 H.264 (AVC)")
        self.assertEqual(cap.video_stream(rows, True), cap.StreamProbe(1920, 1080))

    def test_vision(self):
        a, b = Rect(0.507, 0.846, 0.031, 0.017), Rect(0.574, 0.849, 0.154, 0.014)
        text = "3840x2160•H.265 （HEVC）•36.3"
        self.assertEqual(
            cap.video_stream(
                [(a, "视频流"), (b, "3840x2160•H.264 （AVC）•15.9")], True
            ),
            cap.StreamProbe(3840, 2160),
        )
        self.assertEqual(
            cap.video_stream([(a, "视频流"), (b, text)], True),
            cap.StreamProbe(3840, 2160, text),
        )
        self.assertIsNone(cap.video_stream([(a, "音频流"), (b, text)], False))

    def test_size(self):
        rows = [
            label(0, 0, "视频流"),
            label(54, 24, "720x480"),
            label(54, 1, "3840 × 2160"),
        ]
        self.assertEqual(cap.labeled_size(rows, "视频流"), (3840, 2160))
        self.assertIsNone(cap.labeled_size(rows, "Resolution"))
        self.assertEqual(cap.size("Resolution 1080X1920"), (1080, 1920))
        for text in ("01920x1080", "1920x10800", "8193x1080", "128x128", "1080p"):
            self.assertIsNone(cap.size(text))

    @unittest.skipUnless(os.name == "posix", "Unix executable")
    def test_preset(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = Path(tmp) / "Alternate.app"
            exe = bundle / "Contents/MacOS/Player"
            exe.parent.mkdir(parents=True)
            (bundle / "Contents/Info.plist").write_bytes(
                plistlib.dumps(
                    {
                        "CFBundleExecutable": "Player",
                        "CFBundleIdentifier": "test.player",
                    }
                )
            )
            exe.touch(mode=0o755)
            name = TargetName.Piliplus
            (target,) = presets.resolve_targets(Macos(), [name], [(name, bundle)])
            self.assertEqual(
                (
                    target.name,
                    target.kind,
                    target.path,
                    target.executable,
                    target.bundle_id,
                ),
                (
                    name,
                    TargetKind.Bundle,
                    bundle.resolve(),
                    exe.resolve(),
                    "test.player",
                ),
            )


def label(x, y, text):
    return Rect(x, y, 40, 16), text


class ChromeTests(unittest.TestCase):
    def test_tracks(self):
        with Browser() as b:
            b.media_page = "player"
            prop = {"name": "kVideoTracks", "value": '[{"codec":"H264"}]'}
            event = {
                "method": "Media.playerPropertiesChanged",
                "sessionId": "other",
                "params": {"properties": [prop]},
            }
            b.observe_tracks(event)
            self.assertIsNone(b.video_codec)
            event["sessionId"] = "player"
            b.observe_tracks(event)
            self.assertEqual(b.video_codec, "h264")
            prop["value"] = "[]"
            b.observe_tracks(event)
            self.assertIsNone(b.video_codec)

    def test_matches(self):
        self.assertTrue(
            devtools.matches_page(
                "https://example.org/v/?a=b&c=d", "https://example.org/v?a=b"
            )
        )
        self.assertFalse(
            devtools.matches_page(
                "https://example.org/v?a=b", "https://example.org/v?a=c"
            )
        )

    @unittest.skipUnless(os.name == "posix", "Unix descriptors")
    def test_pipe(self):
        script = 'import os,json;req=json.loads(os.read(3,4096)[:-1]);os.write(4,json.dumps({"id":req["id"],"result":req["params"]}).encode()+bytes(1))'
        with Browser() as b, b.spawn([sys.executable, "-B", "-c", script]) as child:
            self.assertEqual(b.request("page", "Runtime.evaluate", {"x": 5}), {"x": 5})
            self.assertEqual(child.wait(timeout=2), 0)


@unittest.skipUnless(os.name == "posix", "Unix locks")
class ProfileTests(unittest.TestCase):
    def test_arguments(self):
        with tempfile.TemporaryDirectory() as tmp, Profile(tmp) as p:
            path = Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
            cmd, browser = Launch(p).command(path)
            with browser:
                self.assertEqual(cmd[:2], [path, f"--user-data-dir={p.path}"])
                self.assertEqual(cmd[-1], HOME_PAGE)
                for flag in (
                    "--profile-directory=Default",
                    "--remote-debugging-pipe",
                    "--no-first-run",
                    "--no-default-browser-check",
                    "--disable-background-networking",
                ):
                    self.assertIn(flag, cmd)
                self.assertFalse(
                    any(
                        "disable-gpu" in arg or "disable-accelerated" in arg
                        for arg in cmd[1:]
                    )
                )

    def test_excludes_daily_profiles(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            daily = home / "Library/Application Support/Google/Chrome"
            (daily / "Profile 1").mkdir(parents=True)
            (home / "alias").symlink_to(daily)
            for bad in (home / "alias", daily / "Profile 1", home):
                self.assertFalse(
                    profile.outside_regular_chrome(profile.resolve_root(bad), home)
                )
            self.assertTrue(
                profile.outside_regular_chrome(
                    profile.resolve_root(home / "bench/chrome"), home
                )
            )

    def test_reuse(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "chrome-test-profile"
            marker = root / "Default/Preferences"
            marker.parent.mkdir(parents=True)
            marker.write_text("{}")
            with Profile(root) as first:
                duplicate = os.dup(first.lease)
            try:
                with Profile(root) as p:
                    self.assertEqual(p.path, root.resolve())
                    self.assertEqual(p.name, "Default")
                    self.assertTrue(marker.exists())
            finally:
                os.close(duplicate)

    def test_locks(self):
        with tempfile.TemporaryDirectory() as tmp:
            with Profile(tmp, "Profile 3"):
                self.assertRaises(RuntimeError, Profile, tmp)
            (Path(tmp) / "SingletonLock").symlink_to(
                "/private/tmp/nonexistent-placeholder"
            )
            self.assertRaises(RuntimeError, Profile, tmp)
            for bad in ("..", "../Default", "Default/", "", "/Default", "A\\B"):
                self.assertFalse(profile.valid_name(bad))
