import math
import re
from dataclasses import dataclass, field

from ..core.metrics import percentile


def uint(s, bits=64):
    if (
        s
        and re.fullmatch(r"\+?[0-9]+", s)
        and len(s) < 4300
        and (n := int(s)) < 1 << bits
    ):
        return n


def number(s):
    try:
        return float(s)
    except (ValueError, TypeError):
        return None


def find(pattern, text):
    m = re.search(pattern, text)
    return m[1] if m else None


def distribution(values):
    data = [x for x in values if type(x) in (int, float) and math.isfinite(x)]
    return {
        "count": len(data),
        "median": percentile(data, 0.5),
        "p95": percentile(data, 0.95),
        "maximum": max(data, default=None),
    }


def version(text):
    return find(
        r"\bversionName=([0-9]+(?:\.[0-9]+){1,3}(?:-(?:dev|preview\.[1-9][0-9]*))?)\s",
        text,
    ), uint(find(r"\bversionCode=([0-9]+)\b", text))


def start(text):
    data = {
        "status": "unknown",
        "launch_state": "unknown",
        "activity_ms": None,
        "total_ms": None,
        "wait_ms": None,
    }
    keys = {"ThisTime": "activity_ms", "TotalTime": "total_ms", "WaitTime": "wait_ms"}
    for line in text.splitlines():
        k, sep, v = line.partition(":")
        if not sep:
            continue
        v = v.strip()
        if k == "Status" and v in ("ok", "timeout"):
            data["status"] = v
        elif k == "LaunchState" and v in ("COLD", "WARM", "HOT"):
            data["launch_state"] = v.lower()
        elif k in keys:
            data[keys[k]] = uint(v)
    return data


def uptime(text):
    if m := re.fullmatch(r"([0-9]{1,12})\.([0-9]{2}) +[0-9]+\.[0-9]{2}", text.strip()):
        return int(m[1]) * 1000 + int(m[2]) * 10


def home(text, before, after, cold):
    if before is None or after is None or before > after:
        return None
    row = None
    for line in text.splitlines():
        m = re.fullmatch(
            r"home boot=([0-9]{1,15}) source=(snapshot|stale|load) prior=([0-9]{1,15}) setup=([0-9]{1,8}) ready=([0-9]{1,8}) submitted=([0-9]{1,8})",
            line,
        )
        if m:
            boot, prior, setup, ready, submitted = map(int, m.group(1, 3, 4, 5, 6))
            if before <= boot < after + 10 and setup <= ready <= submitted:
                if row:
                    return None
                row = {
                    "source": m[2],
                    "activity_setup_ms": setup,
                    "viewable_ms": ready,
                    "submitted_ms": submitted,
                    "since_process_ms": prior + submitted if cold else None,
                }
    return row


def parse_proc(text):
    f = text.partition(")")[1] and text.rsplit(")", 1)[1].split()
    if len(f) >= 20:
        a, b, c = map(uint, (f[11], f[12], f[19]))
        if None not in (a, b, c) and a + b < 2**64:
            return a + b, c


def cpu_percent(s):
    v = number(s.rstrip("%").replace(",", ""))
    if v is not None and 0 <= v <= 25600:
        return v


def top(text, pid):
    cols = None
    for line in text.splitlines():
        row = line.split()
        if "PID" in row:
            cols = next(
                (
                    (row.index("PID"), i)
                    for i, k in enumerate(row)
                    if k in ("%CPU", "CPU%")
                ),
                None,
            )
        elif cols and len(row) > max(cols) and uint(row[cols[0]], 32) == pid:
            return cpu_percent(row[cols[1]])


def cpuinfo(text, pid):
    for line in text.splitlines():
        if (m := re.match(r"\s*([0-9.]+)%\s+([0-9]+)/[^:]+:", line)) and uint(
            m[2], 32
        ) == pid:
            return cpu_percent(m[1])


def parse_memory(text):
    fields = {
        "TOTAL PSS": "pss_kib",
        "TOTAL RSS": "rss_kib",
        "TOTAL SWAP PSS": "swap_pss_kib",
        "Native Heap": "native_heap_pss_kib",
        "Java Heap": "java_heap_pss_kib",
        "Graphics": "graphics_pss_kib",
        "Views": "views",
        "Activities": "activities",
        "AppContexts": "app_contexts",
        "ViewRootImpl": "view_roots",
    }
    data = dict.fromkeys(fields.values())
    for label, k in fields.items():
        for value in re.findall(r"\b" + label + r":[ \t]*([0-9][0-9,]*)", text):
            if len(value) <= 20 and (n := uint(value.replace(",", ""))) is not None:
                data[k] = n
                break
    if data["pss_kib"] is None:
        data["pss_kib"] = uint(find(r"(?m)^\s*TOTAL\s+([0-9]+)(?:\s+[0-9]+){3}", text))
    return data


def parse_bitmap_memory(text):
    out = {}
    for kind in ("malloced", "nonmalloced"):
        pair = (None, None)
        for line in text.splitlines():
            if line.strip().startswith(f"Bitmap ({kind}):"):
                vals = line.split(":", 1)[1].replace(",", "").split()
                if len(vals) >= 2 and None not in (p := tuple(map(uint, vals[:2]))):
                    pair = p
                    break
        out[kind + "_count"], out[kind + "_kib"] = pair
    for k in ("count", "kib"):
        values = [out[t + "_" + k] for t in ("malloced", "nonmalloced")]
        out["total_" + k] = (
            None if values == [None, None] else sum(v or 0 for v in values)
        )
    return out


def parse_gpu_image_bytes(text):
    gpu = image = False
    total = None
    for line in text.splitlines():
        s = line.strip()
        if s == "GPU Caches:":
            gpu = True
            image = False
        elif gpu:
            if s.startswith(("Total GPU memory usage:", "Profile data")):
                break
            if len(line) - len(line.lstrip(" ")) <= 2 and s.endswith(":"):
                image = s == "Image:"
            elif image and (
                m := re.match(
                    r"\s*([0-9]+(?:\.[0-9]+)?)\s+(bytes|byte|B|KiB|KB|MiB|MB|GiB|GB)\b",
                    s.partition(":")[2],
                )
            ):
                n = float(m[1])
                if math.isfinite(n):
                    total = min(
                        2**64 - 1,
                        (total or 0)
                        + int(
                            min(n, 2**64) * 1024 ** max(0, "BKMG".find(m[2][0])) + 0.5
                        ),
                    )
    return total


def parse_display_size(text):
    for label in ("Override", "Physical"):
        for line in text.splitlines():
            if m := re.fullmatch(
                label + r" size:\s*([0-9]+)\s*x\s*([0-9]+)", line.strip()
            ):
                w, h = map(int, m.groups())
                if 0 < w <= 16384 and 0 < h <= 16384:
                    return w, h


def parse_thermal(text):
    status = uint(find(r"(?i)Thermal Status\s*[:=]\s*([0-6])\b", text))
    temps = {}
    for val, k in re.findall(
        r"Temperature\{mValue=([-0-9.]+),\s*mType=([0-3]),[^}]*\}", text
    ):
        v = number(val)
        if v is not None and -40 <= v <= 200:
            key = ("cpu", "gpu", "battery", "skin")[int(k)]
            temps[key] = max(temps.get(key, v), v)
    return {"status": status, "temperature_c_max": temps}


def parse_refresh(sf, display):
    ns = uint(sf.strip().partition("\n")[0].strip())
    if ns and 1e6 <= ns <= 1e8:
        return {"hz": 1e9 / ns, "source": "surfaceflinger_period"}
    for pattern in (
        r"mActive(?:Sf)?DisplayMode[^\n]*refreshRate[=:]\s*([0-9.]+)",
        r"mActiveMode[^\n]*refreshRate[=:]\s*([0-9.]+)",
        r"renderFrameRate[=: ]+([0-9.]+)",
    ):
        rate = number(find(pattern, display))
        if rate and 10 <= rate <= 1000:
            return {
                "hz": rate,
                "source": "display_render_rate"
                if pattern.startswith("render")
                else "display_active_mode",
            }
    return {"hz": None, "source": "unavailable"}


def state(power, activity, exists):
    screen = find(r"Display Power:\s*state=(ON|OFF|DOZE|DOZE_SUSPEND|VR)\b", power)
    screen = (
        screen.lower()
        if screen
        else {
            "Awake": "on",
            "Asleep": "off",
            "Dozing": "doze",
            "Dreaming": "dreaming",
        }.get(find(r"mWakefulness=(Awake|Asleep|Dozing|Dreaming)\b", power))
    )
    app = "unknown" if exists else "absent"
    if exists:
        for line in activity.splitlines():
            if re.search(r"(?:mResumedActivity|topResumedActivity)\s*[:=]", line):
                if re.search(r"\bio\.github\.giligili/", line):
                    app = "foreground"
                    break
                app = "background"
    return {"screen": screen, "app": app}


def parse_log_line(line):
    m = re.fullmatch(
        r"\s*([0-9]+\.[0-9]+)\s+[0-9]+\s+[0-9]+\s+[VDIWEF]\s+(nsh|GiliGiliMedia)\s*:\s*(.*)",
        line,
    )
    if not m or not math.isfinite(t := float(m[1])):
        return None
    msg = m[3]
    if m[2] == "nsh":
        msg = find(r"^ui_nsh(?:::[A-Za-z_][A-Za-z_0-9]*)*:\s+(.*)$", msg)
        if not msg:
            return None
    elif m := re.fullmatch(
        r"release (?:mpv droppedFrames=([0-9]+)|exo renderedFrames=([0-9]+) audioBuffers=([0-9]+) droppedFrames=([0-9]+)|renderedFrames=([0-9]+) droppedFrames=([0-9]+) audioBuffers=([0-9]+)) firstFrameMs=(-?[0-9]+) retries=([0-9]+) videoDecoder=[A-Za-z0-9_.-]* audioDecoder=[A-Za-z0-9_.-]*",
        msg,
    ):
        dropped = uint(m[1] or m[4] or m[6])
        retries = uint(m[9])
        if None in (dropped, retries):
            return None
        return t, {
            "kind": "release",
            "counter_scope": "source_cumulative",
            "engine": "mpv" if m[1] else "exo",
            "dropped_frames": dropped,
            "rendered_frames": uint(m[2] or m[5]),
            "audio_buffers": uint(m[3] or m[7]),
            "first_frame_ms": uint(m[8]),
            "retries": retries,
        }
    elif m := re.fullmatch(
        r"error category=(invalid_source|initialization|http|io|format|decoder|audio_output|drm|playback|memory_pressure)(?: code=([0-9]+) retry=(true|false))?(?: at=[A-Za-z0-9_.]+)?",
        msg,
    ):
        return t, {
            "kind": "error",
            "category": m[1],
            "code": uint(m[2]),
            "retry": m[3] == "true" if m[3] else None,
        }
    if m := re.fullmatch(
        r"first frame id=[0-9]+ ms=(-?[0-9]+) size=([0-9]+)x([0-9]+) decoder=[A-Za-z0-9_.-]* candidate=([0-9]+)",
        msg,
    ):
        if (
            len(m[1]) <= 21
            and -(2**63) <= int(m[1]) < 2**63
            and all(uint(x, 32) is not None for x in m.group(2, 3, 4))
        ):
            return t, {
                "kind": "first_frame",
                "latency_ms": max(0, int(m[1])),
                "width": int(m[2]),
                "height": int(m[3]),
                "candidate": int(m[4]),
            }
    elif (
        m := re.fullmatch(
            r"media id=[0-9]+ (loading|ready|buffering|ended|error) playing=(true|false) position=-?[0-9]+ duration=-?[0-9]+ dropped=([0-9]+) released=(true|false)",
            msg,
        )
    ) and uint(m[3]) is not None:
        return t, {
            "kind": "media_state",
            "phase": m[1],
            "playing": m[2] == "true",
            "dropped_frames": int(m[3]),
            "released": m[4] == "true",
        }


class Logs:
    def __init__(self):
        self.cursor = 0
        self.started = None
        self.seen = set()
        self.state = {}

    def advance(self, text):
        self.consume(text, True)
        self.state = {}

    def consume(self, text, baseline=False):
        events = []
        for line in text.splitlines():
            pair = parse_log_line(line)
            if not pair:
                continue
            t, event = pair
            if t < self.cursor:
                continue
            if t > self.cursor:
                self.cursor = t
                self.seen.clear()
            key = tuple(event.items())
            if key in self.seen:
                continue
            self.seen.add(key)
            if self.started is None:
                self.started = t
            if event["kind"] == "media_state":
                self.state = {k: event[k] for k in ("phase", "playing", "released")}
            if not baseline:
                event["relative_log_s"] = int((t - self.started) * 1e6 + 0.5) / 1e6
                events.append(event)
        return events


@dataclass
class ProcTicks:
    pid: int
    ticks: int
    start_ticks: int


@dataclass
class TreeSnapshot:
    uptime_s: float | None = None
    screen_on: bool = False
    focused_package: str | None = None
    procs: list = field(default_factory=list)
    total_pss_kib: int | None = None
    process_count: int = 0


FAMILIES = [
    ("H.264（AVC）", "video/avc", ("avc", "h264", "h.264")),
    ("H.265（HEVC）", "video/hevc", ("hevc", "h265", "h.265")),
    ("AV1", "video/av01", ("av1", "av01")),
    ("VP9", "video/x-vnd.on2.vp9", ("vp9",)),
]


@dataclass
class CodecMetric:
    seq: int
    timestamp: str
    codec_id: int | None
    codec: str
    mime: str
    width: int
    height: int
    playback_duration_s: int
    input_frames: int

    def identity(self):
        return self.timestamp, self.codec_id

    def codec_family(self):
        for family, mime, names in FAMILIES:
            if self.mime.lower() == mime or any(
                n in self.codec.lower() for n in names[:2]
            ):
                return family
        return "其他"

    def matches_codec(self, expected):
        return any(
            expected.lower() in names and self.codec_family() == family
            for family, _, names in FAMILIES
        )


@dataclass
class DeviceHardware:
    brand: str | None = None
    model: str | None = None
    soc: str | None = None
    android_release: str | None = None
    sdk: int | None = None
    memory_gb: int | None = None

    def format_environment(self, display, refresh_hz):
        name = self.model or self.brand or "Android"
        if self.brand and not name.lower().startswith(self.brand.lower()):
            name = self.brand + " " + name
        parts = [f"{name} ({self.soc})" if self.soc else name]
        if self.memory_gb:
            parts.append(f"{self.memory_gb} GB")
        if self.android_release:
            parts.append(f"Android {self.android_release}")
        elif self.sdk:
            parts.append(f"Android API {self.sdk}")
        if display:
            parts.append(f"{display[0]}×{display[1]}")
        if refresh_hz is not None:
            parts.append(f"{int(refresh_hz + 0.5)} Hz")
        return " · ".join(parts)


def parse_any_version(text):
    return find(r"\bversionName=(\S+)", text)


def parse_app_uid(text):
    return uint(find(r"\b(?:appId|userId)=([0-9]+)\b", text), 32)


def parse_resolved_component(text):
    for line in reversed(text.splitlines()):
        if re.fullmatch(r"[a-zA-Z0-9._]+/[a-zA-Z0-9._$]+", line.strip()):
            return line.strip()


def parse_package_pids(text, package):
    out = []
    for line in text.splitlines():
        f = line.split()
        if (
            len(f) >= 2
            and uint(f[0], 32) is not None
            and (f[1] == package or f[1].startswith(package + ":"))
        ):
            out.append((int(f[0]), f[1]))
    return out


def parse_focused_package(text):
    return find(r"(?m)^\s*mCurrentFocus=Window\{[^\n]*\s([^\s/]+)/[^\n]*\}\s*$", text)


def parse_tree_snapshot(raw):
    snap = TreeSnapshot()
    for block in re.split(r"(?m)^__", raw)[1:]:
        header, _, body = block.partition("\n")
        name, _, pid = header.strip().partition(" ")
        if name == "UPTIME__":
            for line in body.splitlines():
                v = number((line.split() or [""])[0])
                if v and math.isfinite(v) and v > 0:
                    snap.uptime_s = v
                    break
        elif name == "POWER__":
            snap.screen_on = any(
                state(line, "", True)["screen"] == "on" for line in body.splitlines()
            )
        elif name == "FOCUS__":
            snap.focused_package = parse_focused_package(body)
        elif uint(pid.strip(), 32) is not None:
            if name == "PROC__":
                snap.procs.extend(
                    ProcTicks(int(pid), *p)
                    for line in body.splitlines()
                    if (p := parse_proc(line))
                )
            elif name == "MEM__" and (n := parse_memory(body)["pss_kib"]) is not None:
                snap.total_pss_kib = min(2**64 - 1, (snap.total_pss_kib or 0) + n)
    snap.process_count = len(snap.procs)
    return snap


def parse_codec_metrics(raw, uid):
    out = []
    for line in raw.splitlines():
        m = re.match(r"^\s*([0-9]+)\s*: \{codec, \((.*?)\), \((.*?)\), \((.*)", line)
        if (
            not m
            or uint(m[1]) is None
            or str(uid) not in [x.strip() for x in m[3].split(",")[:3:2]]
        ):
            continue
        props = {
            k: v.strip()
            for k, v in re.findall(
                r"android\.media\.mediacodec\.([^=,]+)=([^,)]*)", m[4]
            )
        }
        if (
            props.get("mode") != "video"
            or props.get("encoder") != "0"
            or not props.get("codec")
            or not props.get("mime")
        ):
            continue
        w, h = uint(props.get("width"), 32), uint(props.get("height"), 32)
        if None in (w, h):
            continue
        ident = props.get("id", "")
        ident = (
            int(ident)
            if re.fullmatch(r"[+-]?[0-9]{1,20}", ident)
            and -(2**63) <= int(ident) < 2**63
            else None
        )
        out.append(
            CodecMetric(
                int(m[1]),
                m[2].strip(),
                ident,
                props["codec"],
                props["mime"],
                w,
                h,
                uint(props.get("playback-duration-sec")) or 0,
                uint(props.get("video.input.frames")) or 0,
            )
        )
    return out


def parse_media_session_playing(raw, package):
    matching = False
    for line in raw.splitlines():
        s = line.strip()
        if s.startswith("package="):
            matching = s.split()[0] == "package=" + package
        elif "package=" + package in s:
            matching = True
        elif matching and "state=PLAYING(" in s:
            return True
    return False


def parse_audio_playing(raw, uid):
    return any(
        "AudioPlaybackConfiguration" in line
        and f"u/pid:{uid}/" in line
        and "state:started" in line
        for line in raw.splitlines()
    )


def parse_device_hardware(raw):
    data = {
        k.strip(): v.strip()
        for line in raw.splitlines()
        if "=" in line
        for k, v in [line.split("=", 1)]
        if v.strip()
    }
    gib = (uint(data.get("mem_kib")) or 0) / 2**20
    gb = next(
        (n for n in (2, 3, 4, 6, 8, 12, 16, 24, 32) if 0.8 * n <= gib <= n),
        int(gib + 0.5),
    )
    return DeviceHardware(
        data.get("brand"),
        data.get("model"),
        data.get("soc"),
        data.get("release"),
        uint(data.get("sdk"), 32),
        gb or None,
    )
