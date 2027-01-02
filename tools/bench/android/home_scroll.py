import colorsys
import hashlib
import io
import json
import math
import os
import re
import shutil
import sqlite3
import struct
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import zlib
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, suppress
from pathlib import Path

from ..core import app_version, json_value, now_timestamp
from ..core.metrics import median
from ..core.process import sleep
from ..platform import check_interrupted
from ..report import ensure
from ..report.android import (
    FlingObservation,
    HomeScrollMetrics,
    HomeScrollReport,
    HomeScrollRound,
    print_home_scroll_summary,
    read_home_scroll_report,
    render_home_scroll_comparison,
)
from . import parse
from .adb import FOCUS, PACKAGE, Device
from .flow import commit_label
from .frames import Frames
from .journey import Clock as ProcClock

FIXTURE_VERSION = "home-scroll-v1"
NSH_CACHE_MAGIC = b"NSHIMG2\n"
NSH_FRESH_UNTIL = 4102444800
SNAPSHOT_SCHEMA = 3
SNAPSHOT_MAX_STALE_NS = 86400 * 10**9
REMOTE_TAR = "/data/local/tmp/giligili-home-scroll-fixture.tar"
REMOTE_DB = "/data/local/tmp/giligili-home-scroll-snapshots.sqlite"
REMOTE_VIDEO = "/data/local/tmp/giligili-home-scroll.mp4"
COVER_VARIANTS = [
    (w, h, f"{w}w_{h}h_1c.webp") for w, h in [(384, 216), (512, 288), (640, 360)]
]
SEED_ROOT = f"""chmod 0644 {REMOTE_DB} {REMOTE_TAR} && su -c '
set -e;
BASE=/data/data/{PACKAGE};
OWNER=$(stat -c %u:%g "$BASE/files");
CACHE_OWNER=$(stat -c %u:%g "$BASE/cache");
if [ ! -e "$BASE/.bench_bak_files" ]; then mv "$BASE/files" "$BASE/.bench_bak_files"; else rm -rf "$BASE/files"; fi;
if [ ! -e "$BASE/.bench_bak_cache" ]; then mv "$BASE/cache" "$BASE/.bench_bak_cache"; else rm -rf "$BASE/cache"; fi;
mkdir -p "$BASE/files" "$BASE/cache/giligili" "$BASE/cache/nsh/{PACKAGE}/images";
cp {REMOTE_DB} "$BASE/cache/giligili/page-snapshots.sqlite";
tar -xf {REMOTE_TAR} -C "$BASE/cache/nsh/{PACKAGE}/images";
chown -R "$OWNER" "$BASE/files";
chown -R "$CACHE_OWNER" "$BASE/cache";
chmod 0700 "$BASE/files" "$BASE/cache/giligili";
chmod 0600 "$BASE/cache/giligili/page-snapshots.sqlite"'"""
SEED_APP = f"""chmod 0644 {REMOTE_DB} {REMOTE_TAR} && run-as {PACKAGE} sh -c '
set -e;
if [ ! -e .bench_bak_files ]; then mv files .bench_bak_files; else rm -rf files; fi;
if [ ! -e .bench_bak_cache ]; then mv cache .bench_bak_cache; else rm -rf cache; fi;
mkdir -p files cache/giligili cache/nsh/{PACKAGE}/images;
cp {REMOTE_DB} cache/giligili/page-snapshots.sqlite;
tar -xf {REMOTE_TAR} -C cache/nsh/{PACKAGE}/images'"""
REFRESH_ROOT = f"""chmod 0644 {REMOTE_DB} && su -c '
set -e;
BASE=/data/data/{PACKAGE};
CACHE_OWNER=$(stat -c %u:%g "$BASE/cache");
rm -f "$BASE/cache/giligili/page-snapshots.sqlite" "$BASE/cache/giligili/page-snapshots.sqlite-wal" "$BASE/cache/giligili/page-snapshots.sqlite-shm";
cp {REMOTE_DB} "$BASE/cache/giligili/page-snapshots.sqlite";
chown "$CACHE_OWNER" "$BASE/cache/giligili/page-snapshots.sqlite";
chmod 0600 "$BASE/cache/giligili/page-snapshots.sqlite"' && rm -f {REMOTE_DB}"""
REFRESH_APP = f"""chmod 0644 {REMOTE_DB} && run-as {PACKAGE} sh -c '
set -e;
rm -f cache/giligili/page-snapshots.sqlite cache/giligili/page-snapshots.sqlite-wal cache/giligili/page-snapshots.sqlite-shm;
cp {REMOTE_DB} cache/giligili/page-snapshots.sqlite' && rm -f {REMOTE_DB}"""
RESTORE_ROOT = f"""rm -f {REMOTE_DB} {REMOTE_TAR} {REMOTE_VIDEO}; su -c '
BASE=/data/data/{PACKAGE};
if [ -e "$BASE/.bench_bak_files" ]; then rm -rf "$BASE/files" && mv "$BASE/.bench_bak_files" "$BASE/files"; fi;
if [ -e "$BASE/.bench_bak_cache" ]; then rm -rf "$BASE/cache" && mv "$BASE/.bench_bak_cache" "$BASE/cache"; fi'"""
RESTORE_APP = f"""rm -f {REMOTE_DB} {REMOTE_TAR} {REMOTE_VIDEO}; run-as {PACKAGE} sh -c '
if [ -e .bench_bak_files ]; then rm -rf files && mv .bench_bak_files files; fi;
if [ -e .bench_bak_cache ]; then rm -rf cache && mv .bench_bak_cache cache; fi'"""
SCHEMA_SQL = """PRAGMA auto_vacuum = INCREMENTAL;
         PRAGMA secure_delete = ON;
         PRAGMA journal_mode = DELETE;
         PRAGMA synchronous = NORMAL;
         CREATE TABLE IF NOT EXISTS page_snapshots (
            scope TEXT NOT NULL,
            cache_key TEXT NOT NULL,
            schema_version INTEGER NOT NULL,
            fingerprint BLOB NOT NULL,
            payload BLOB NOT NULL,
            size_bytes INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL,
            last_accessed INTEGER NOT NULL,
            PRIMARY KEY (scope, cache_key)
         );
         CREATE INDEX IF NOT EXISTS page_snapshots_expiry ON page_snapshots(expires_at);
         CREATE INDEX IF NOT EXISTS page_snapshots_lru ON page_snapshots(last_accessed);"""


def has_su(device):
    with suppress(OSError, RuntimeError):
        return "uid=0" in device.shell_script("su -c id", 5)
    return False


def has_run_as(device):
    with suppress(OSError, RuntimeError):
        return "uid=" in device.shell_script(f"run-as {PACKAGE} id", 5)
    return False


class AppStateGuard:
    def __init__(self, d, db, images):
        self.device = d.clone_transport()
        self.db = db
        self.images = images
        self.use_root = False

    def __enter__(self):
        d = self.device
        d.stop()
        self.use_root = d.is_ace3() and has_su(d)
        ensure(
            self.use_root or has_run_as(d),
            "设备缺少 su 且当前安装包不可使用 run-as，无法注入离线缓存",
        )
        try:
            d.push(self.db, REMOTE_DB)
            d.push(self.images, REMOTE_TAR)
            d.shell_script(SEED_ROOT if self.use_root else SEED_APP, 60)
        except BaseException:
            self.restore()
            raise
        with suppress(OSError, RuntimeError):
            d.shell_script(f"rm -f {REMOTE_DB} {REMOTE_TAR}", 10)
        return self

    def refresh_snapshot(self, path):
        self.device.stop()
        self.device.push(path, REMOTE_DB)
        self.device.shell_script(REFRESH_ROOT if self.use_root else REFRESH_APP, 30)

    def restore(self):
        self.device.cleanup_mode()
        with suppress(OSError, RuntimeError, ValueError):
            self.device.stop()
        self.device.shell_script(RESTORE_ROOT if self.use_root else RESTORE_APP, 30)

    def __exit__(self, *args):
        self.restore()


def parse_wm_size(raw):
    size = parse.parse_display_size(raw)
    ensure(size, "无法解析屏幕分辨率")
    return size


def record_dimensions(width, height):
    scale = min(960 / max(width, height), 0.4)

    def aligned(n):
        return max(160, int(n * scale + 0.5)) // 16 * 16

    return aligned(width), aligned(height)


def cache_filename(url):
    return hashlib.sha256(url.encode()).hexdigest()[:32]


def encode_nsh_cache_entry(url, body, fresh_until=NSH_FRESH_UNTIL):
    header = f"url\t{url}\nfresh\t{fresh_until}\nstrict\t0\n".encode()
    return (
        NSH_CACHE_MAGIC
        + struct.pack("<I", len(header))
        + header
        + struct.pack("<QI", len(body), zlib.crc32(body, zlib.crc32(header)))
        + body
    )


def cover_rgb(index, width, height, step):
    hue = (index * 47 + 12) % 360
    cx, cy = index * 73 % width, index * 59 % height
    radius = max(height * 0.28, 24) ** 2
    seed = (index + 1) * 0x9E3779B97F4A7C15
    mask = 2**64 - 1
    data = bytearray()
    for row in range(0, height, step):
        y = row + step // 2
        fy = y / height
        for col in range(0, width, step):
            x = col + step // 2
            fx = x / width
            seed ^= (seed << 13) & mask
            seed ^= seed >> 7
            seed ^= (seed << 17) & mask
            noise = ((seed & 31) - 16) / 255
            wave = (math.sin(fx * 18 + fy * 11 + index * 0.7) + 1) * 0.11
            stripe = 0.08 if ((x + y + index * 7) // 14) % 2 == 0 else -0.06
            h = hue + (
                145 + fx * 35
                if (x - cx) ** 2 + (y - cy) ** 2 < radius
                else fx * 55 + fy * 30
            )
            rgb = colorsys.hsv_to_rgb(
                h % 360 / 360,
                0.78 + wave * 0.4 + noise * 0.3,
                0.62 + (1 - fy) * 0.22 + stripe + noise * 0.5,
            )
            data.extend((int(rgb[0] * 255), int(rgb[1] * 255), int(rgb[2] * 255)))
    return bytes(data)


def baseline_jpeg(index, width, height):
    def segment(tag, data):
        return struct.pack(">HH", tag, len(data) + 2) + data

    components = b"\x01\x11\x00\x02\x11\x00\x03\x11\x00"
    header = (
        b"\xff\xd8"
        + segment(0xFFE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0")
        + segment(0xFFDB, b"\0" + b"\x08" * 64)
        + segment(0xFFC0, struct.pack(">BHHB", 8, height, width, 3) + components)
        + segment(
            0xFFC4,
            b"\0"
            + bytes([0, 0, 0, 12] + [0] * 12)
            + bytes(range(12))
            + b"\x10\x01"
            + bytes(16),
        )
        + segment(0xFFDA, b"\x03\x01\0\x02\0\x03\0\0\x3f\0")
    )
    prev = [0] * 3
    bits = []
    for r, g, b in struct.iter_unpack("BBB", cover_rgb(index, width, height, 8)):
        for i, dc in enumerate(
            (
                round(0.299 * r + 0.587 * g + 0.114 * b) - 128,
                round(-0.168736 * r - 0.331264 * g + 0.5 * b),
                round(0.5 * r - 0.418688 * g - 0.081312 * b),
            )
        ):
            diff = dc - prev[i]
            prev[i] = dc
            n = abs(diff).bit_length()
            amplitude = diff if diff >= 0 else (1 << n) - 1 + diff
            bits.append(f"{n:04b}" + (f"{amplitude:0{n}b}" if n else "") + "0")
    stream = "".join(bits)
    stream += "1" * (-len(stream) % 8)
    body = int(stream, 2).to_bytes(len(stream) // 8, "big")
    return header + body.replace(b"\xff", b"\xff\0") + b"\xff\xd9"


def cover_batch(indices, width, height):
    if shutil.which("ffmpeg"):
        step = 4
        size = f"{(width + step - 1) // step}x{(height + step - 1) // step}"
        cmd = [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            size,
            "-i",
            "pipe:0",
            "-vf",
            f"scale={width}:{height}:flags=bicubic",
            "-threads",
            "1",
            "-q:v",
            "4",
            "-f",
            "mjpeg",
            "pipe:1",
        ]
        try:
            raw = b"".join(cover_rgb(i, width, height, step) for i in indices)
            data = subprocess.check_output(
                cmd, input=raw, stderr=subprocess.PIPE, timeout=60
            )
            images = re.findall(b"\xff\xd8.*?\xff\xd9", data, re.DOTALL)
            if len(images) == len(indices):
                return images
        except (OSError, subprocess.SubprocessError):
            pass
    return [baseline_jpeg(i, width, height) for i in indices]


def generate_cover_jpeg(index, width, height):
    return cover_batch([index], width, height)[0]


def cover_base_url(index):
    return f"https://i0.hdslb.com/bfs/archive/offline-home-bench-{index:03}.jpg"


def build_snapshot_payload(cards):
    titles = [
        "架构拆解与渲染管线调优实战记录",
        "超长列表高速滚动与图像解码压测对比",
        "离线复现场景卡片排版与封面加载观测",
        "移动端内存回收机制与视口预取实验",
        "高刷屏帧时间稳定性与掉帧定位笔记",
    ]
    items = [
        {
            "target": {
                "Online": {"id": {"Bv": f"BV1bench{i:04}"}, "part": None, "start": None}
            },
            "title": f"#{i + 1:03} {titles[i % 5]}（样本 {i % 12 + 1}）",
            "owner": f"离线测试频道{i % 24 + 1:02}",
            "published": 1766000000 - i * 3600,
            "owner_id": 10001 + i % 24,
            "danmaku": 320 + i * 97 % 18000,
            "cover": cover_base_url(i),
            "duration": {"secs": 180 + i * 43 % 2400, "nanos": 0},
            "views": 12500 + i * 7919 % 1800000,
            "history_key": None,
            "progress": None,
            "badge": None,
        }
        for i in range(cards)
    ]
    return json.dumps(
        {"filters": [0] * 32, "page": {"items": items, "next": None}},
        ensure_ascii=False,
        separators=(",", ":"),
        sort_keys=True,
    ).encode()


def write_snapshot_db(path, cards, now_ns):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.unlink(missing_ok=True)
    payload = build_snapshot_payload(cards)
    fingerprint = hashlib.sha256(payload).digest()
    expires = min(2**63 - 1, now_ns + SNAPSHOT_MAX_STALE_NS)
    with closing(sqlite3.connect(path)) as db, db:
        db.executescript(SCHEMA_SQL)
        for name in ("web", "app", "desktop"):
            db.execute(
                "INSERT INTO page_snapshots VALUES(?,?,?,?,?,?,?,?,?)",
                (
                    "public",
                    f"giligili-home-{name}-recommended",
                    SNAPSHOT_SCHEMA,
                    fingerprint,
                    payload,
                    len(payload),
                    now_ns,
                    expires,
                    now_ns,
                ),
            )


def ensure_images_tar(cards):
    directory = Path(f"outputs/perf/fixtures/{FIXTURE_VERSION}-n{cards}")
    path = directory / "images.tar"
    if path.is_file() and path.stat().st_size:
        return path
    directory.mkdir(parents=True, exist_ok=True)
    print(f"生成离线首页封面缓存（{cards} 张 × 3 规格）…", file=sys.stderr)
    with tempfile.TemporaryDirectory(dir=directory) as folder:
        temp = Path(folder) / path.name
        with tarfile.open(temp, "w") as archive:
            for w, h, suffix in COVER_VARIANTS:
                for start in range(0, cards, 16):
                    check_interrupted()
                    indices = range(start, min(start + 16, cards))
                    for i, jpeg in zip(
                        indices, cover_batch(indices, w, h), strict=True
                    ):
                        url = f"{cover_base_url(i)}@{suffix}"
                        entry = encode_nsh_cache_entry(url, jpeg)
                        info = tarfile.TarInfo(cache_filename(url))
                        info.size = len(entry)
                        archive.addfile(info, io.BytesIO(entry))
        temp.replace(path)
    return path


def guard_foreground(d, pid):
    from . import focused

    ensure(d.pid() == pid, "测试期间进程发生重启或退出")
    ensure(focused(d.capture(FOCUS)), "测试期间 GiliGili 不在前台")


def launch(d):
    d.stop()
    d.wake_screen()
    d.start(False)
    sleep(2.2)
    pid = d.pid()
    ensure(pid, "未能获取测试进程 PID")
    guard_foreground(d, pid)
    return pid


def run_scroll_metrics_phase(device, hz, refresh_hz, width, height):
    pid = launch(device)
    device.capture(["shell", "dumpsys", "gfxinfo", PACKAGE, "reset"])
    frames = Frames()
    gfx = ["shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"]
    mem = ["shell", "dumpsys", "meminfo", "--local", PACKAGE]
    frames.collect(device.read(gfx), refresh_hz, True)
    initial = parse.parse_memory(device.read(mem))["pss_kib"]
    ensure(initial is not None, "缺少初始内存样本")
    stop = threading.Event()
    d = device.clone_transport()

    def sampler():
        durations = []
        memory = [initial]
        classified = missed = disjoint = tick = 0
        while True:
            final = stop.is_set()
            start = time.monotonic()
            batch = frames.collect(d.read(gfx), refresh_hz, False)
            durations.extend(batch.durations_ms)
            classified += batch.classified
            missed += batch.missed
            disjoint += batch.disjoint
            tick += 1
            if final or tick % 3 == 0:
                pss = parse.parse_memory(d.read(mem))["pss_kib"]
                if pss is not None:
                    memory.append(pss)
            if final:
                return durations, classified, missed, disjoint, memory
            stop.wait(max(0, 0.35 - (time.monotonic() - start)))

    x = str(width // 2)
    with ThreadPoolExecutor(max_workers=1) as pool:
        future = pool.submit(sampler)
        try:
            first = ProcClock.read(device, pid)
            for count, a, b, ms, delay in [
                (3, 78, 32, 650, 0.45),
                (3, 82, 20, 55, 1.5),
                (2, 32, 78, 550, 0.4),
                (2, 20, 82, 55, 1.4),
            ]:
                for _ in range(count):
                    device.capture(
                        [
                            "shell",
                            "input",
                            "swipe",
                            x,
                            str(height * a // 100),
                            x,
                            str(height * b // 100),
                            str(ms),
                        ]
                    )
                    sleep(delay)
            last = ProcClock.read(device, pid)
        finally:
            stop.set()
        durations, classified, missed, disjoint, memory = future.result()
    guard_foreground(device, pid)
    ensure(classified >= 20 and durations, f"有效帧样本不足（{len(durations)} 帧）")
    return {
        "cpu_percent": first.cpu(last, hz),
        "frame_p95_ms": parse.distribution(durations)["p95"],
        "jank_percent": missed * 100 / classified,
        "peak_memory_mb": max(memory) * 1024 / 1e6,
    }, {
        "observed_frames": len(durations),
        "classified_frames": classified,
        "missed_frames": missed,
        "disjoint_ring_windows": disjoint,
        "scroll_duration_s": round4(last.uptime - first.uptime),
        "memory_samples": len(memory),
    }


def decode_video_frames(path, width, height):
    probe = subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=pts_time",
            "-of",
            "csv=p=0",
            path,
        ]
    )
    pts = [
        v
        for line in probe.splitlines()
        if (v := parse.number(line)) is not None and math.isfinite(v)
    ]
    ensure(len(pts) >= 10, f"录屏帧数过少（{len(pts)} 帧）")
    raw = subprocess.check_output(
        [
            "ffmpeg",
            "-v",
            "error",
            "-i",
            path,
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ]
    )
    size = width * height * 3
    count = min(len(pts), len(raw) // size)
    ensure(count >= 10, "解码得到的有效视频帧不足")
    return pts[:count], raw[: count * size]


def nearest(value):
    return math.copysign(math.floor(abs(value)) + (abs(value) % 1 >= 0.5), value)


def analyze_fling_clip(pts, raw, width, height, kind):
    size = width * height * 3
    ensure(len(pts) >= 4 and len(raw) >= len(pts) * size, f"甩屏片段 {kind} 帧数不足")
    x0, x1 = width * 3 // 100, width * 97 // 100
    y0, y1 = height * 18 // 100, height * 84 // 100
    final = raw[(len(pts) - 1) * size : len(pts) * size]
    mask = []
    exclude = bytearray(width * height)
    for y in range(y0, y1):
        for x in range(x0, x1):
            i = (y * width + x) * 3
            r, g, b = final[i : i + 3]
            chroma = max(r, g, b) - min(r, g, b)
            if chroma >= 45:
                mask.append(i)
            if chroma >= 38:
                left = max(x0, x - 4)
                right = min(x1, x + 5)
                exclude[y * width + left : y * width + right] = b"\1" * (right - left)
    area = len(mask) / max(1, (x1 - x0) * (y1 - y0))
    ensure(
        area >= 0.1,
        f"甩屏片段 {kind} 末帧有效封面占比过低（{area * 100:.1f}%），可能未正确加载离线封面",
    )
    offsets = [
        (y * width + x) * 3
        for y in range(y0, y1)
        for x in range(x0, x1)
        if not any(
            exclude[max(y0, y - 4) * width + x : min(y1, y + 5) * width + x : width]
        )
    ]
    ratios = [0.0]
    previous = []
    for pos in range(len(pts)):
        check_interrupted()
        frame = raw[pos * size : (pos + 1) * size]
        current = []
        for i in offsets:
            r, g, b = frame[i], frame[i + 1], frame[i + 2]
            luma = (77 * r + 150 * g + 29 * b) >> 8
            current.append((luma, luma >= 95 and max(r, g, b) - min(r, g, b) < 28))
        if pos:
            union = changed = 0
            for (pl, pt), (cl, ct) in zip(previous, current, strict=True):
                if pt or ct:
                    union += 1
                    changed += abs(pl - cl) >= 20
            ratios.append(changed / union if union else 0.0)
        previous = current
    peak = max(ratios)
    ensure(peak >= 0.12, f"甩屏片段 {kind} 未检测到明显滚动位移（峰值 {peak:.3f}）")
    settle = max(i for i, v in enumerate(ratios) if v >= 0.04)

    def match(pos):
        frame = raw[pos * size : (pos + 1) * size]
        count = 0
        for i in mask:
            r, g, b = frame[i], frame[i + 1], frame[i + 2]
            if (
                max(r, g, b) - min(r, g, b) >= 35
                and abs(r - final[i]) + abs(g - final[i + 1]) + abs(b - final[i + 2])
                <= 30
            ):
                count += 1
        return count / len(mask)

    ratio = match(settle)
    ready = settle
    while ready < len(pts) - 1 and (ratio if ready == settle else match(ready)) < 0.98:
        ready += 1

    def milli(v):
        return nearest(v * 1000) / 1000

    return FlingObservation(
        kind,
        len(pts),
        milli(pts[settle]),
        milli(pts[ready]),
        nearest(max(0, pts[ready] - pts[settle]) * 1000 * 100) / 100,
        milli(area),
        milli(ratio),
    )


def record_single_fling(d, pid, rec_size, x, y1, y2, kind):
    w, h = rec_size
    remove = f"rm -f {REMOTE_VIDEO}"
    with suppress(OSError, RuntimeError):
        d.shell_script(remove, 5)
    cmd = [
        *d.command(),
        "shell",
        "-T",
        f"echo $$; exec screenrecord --size {w}x{h} --bit-rate 2000000 --time-limit 10 {REMOTE_VIDEO}",
    ]
    with (
        tempfile.TemporaryFile() as output,
        subprocess.Popen(
            cmd,
            env=d.env,
            stdin=subprocess.DEVNULL,
            stdout=output,
            stderr=subprocess.DEVNULL,
        ) as recorder,
    ):
        try:
            sleep(0.45)
            mid = (y1 + y2) // 2
            d.shell_script(
                f"input swipe {x} {y1} {x} {y2} 45 && input swipe {x} {y1} {x} {y2} 45 && input swipe {x} {mid} {x} {mid} 80",
                10,
            )
            sleep(2.2)
        finally:
            cleanup = d.clone_transport()
            cleanup.cleanup_mode()
            with suppress(OSError, RuntimeError, ValueError):
                line = os.pread(output.fileno(), 32, 0).partition(b"\n")[0]
                if line.isdigit() and int(line) > 1 and recorder.poll() is None:
                    child = int(line)
                    cleanup.shell_script(
                        f'test "$(cat /proc/{child}/comm)" = screenrecord && kill -2 {child}',
                        5,
                    )
            try:
                recorder.wait(timeout=12)
            except subprocess.TimeoutExpired:
                recorder.kill()
                recorder.wait()
    guard_foreground(d, pid)
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "settle.mp4"
        d.pull(REMOTE_VIDEO, path)
        with suppress(OSError, RuntimeError):
            d.shell_script(remove, 5)
        pts, raw = decode_video_frames(path, w, h)
    return analyze_fling_clip(pts, raw, w, h, kind)


def run_settle_probe_phase(d, w, h):
    pid = launch(d)
    bot, top = h * 82 // 100, h * 20 // 100
    observations = [
        record_single_fling(d, pid, record_dimensions(w, h), w // 2, a, b, k)
        for k, a, b in [
            ("fling_down_1", bot, top),
            ("fling_down_2", bot, top),
            ("fling_up_1", top, bot),
        ]
    ]
    return median(o.settle_image_ms for o in observations), observations


def round4(v):
    return round(v * 1e4) / 1e4


def summarize_rounds(rounds):
    ensure(rounds, "缺少 CPU 样本")
    return HomeScrollMetrics(
        **{
            k: round4(median(getattr(r.metrics, k) for r in rounds))
            for k in HomeScrollMetrics.__annotations__
        }
    )


def run(args):
    from . import Info, cool_down

    d = Device(args)
    info = Info.read(d)
    hz = d.tick_hz()
    ensure(hz, "无法读取设备 CLK_TCK")
    w, h = parse_wm_size(d.capture(["shell", "wm", "size"]))
    refresh = d.refresh()["hz"]
    if refresh:
        refresh = nearest(refresh * 10) / 10
    profile = args.profile or info.profile("home-scroll")
    version = args.version_label or info.version or app_version()
    images = ensure_images_tar(args.cards)
    rounds = []
    with tempfile.TemporaryDirectory() as folder:
        db = Path(folder) / "page-snapshots.sqlite"
        write_snapshot_db(db, args.cards, time.time_ns())
        with AppStateGuard(d, db, images) as guard:
            for i in range(1, args.runs + 1):
                if i > 1:
                    sleep(args.cooldown)
                cool_down(d, args.max_thermal, args.thermal_wait)
                write_snapshot_db(db, args.cards, time.time_ns())
                guard.refresh_snapshot(db)
                print(
                    f"home-scroll · {i}/{args.runs} · 滚动与渲染采样…", file=sys.stderr
                )
                values, stats = run_scroll_metrics_phase(d, hz, refresh, w, h)
                print(
                    f"home-scroll · {i}/{args.runs} · 甩屏停稳出图采样…",
                    file=sys.stderr,
                )
                values["settle_image_ms"], flings = run_settle_probe_phase(d, w, h)
                metrics = HomeScrollMetrics(**{k: round4(v) for k, v in values.items()})
                rounds.append(HomeScrollRound(i, metrics, **stats, flings=flings))
    conditions = {
        "target": info.label,
        "sdk": info.sdk,
        "cpu_count": info.cores,
        "resolution": f"{w}x{h}",
        "refresh_hz": refresh,
        "cards": args.cards,
        "offline_cache": True,
        "memory_metric": "peak_pss_mb",
        "thermal_gate": args.max_thermal,
    }
    report = HomeScrollReport(
        1,
        "home-scroll",
        f"{FIXTURE_VERSION}-n{args.cards}",
        version,
        commit_label(),
        now_timestamp(),
        profile,
        conditions,
        summarize_rounds(rounds),
        rounds,
    )
    out = Path(args.out or f"outputs/perf/latest/{profile}.json")
    text = json.dumps(json_value(report), ensure_ascii=False, indent=2)
    if str(out) == "-":
        print(text)
    else:
        out.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=out.parent) as folder:
            tmp = Path(folder) / "report.json"
            tmp.write_text(text + "\n", encoding="utf8")
            tmp.replace(out)
        print_home_scroll_summary(report)
        print(f"\n已保存报告：{out}")
    if args.baseline:
        print(
            "\n"
            + render_home_scroll_comparison(
                read_home_scroll_report(args.baseline), report
            ),
            end="",
        )
