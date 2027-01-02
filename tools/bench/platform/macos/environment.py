import json
import math
import os
import re
from contextlib import suppress

from .. import Environment, Gpu
from . import commands, windows
from .geometry import Display, Pixels
from .presets import INSTALLED_PRESETS
from .processes import identity


def probe(command, args):
    out = commands.bounded([command, *args], 10)
    if out.returncode:
        raise RuntimeError(commands.status_detail(out))
    return out


def read(command, args):
    with suppress(OSError, RuntimeError):
        return commands.first_line(probe(command, args).stdout)


def sysctl(name):
    return read("/usr/sbin/sysctl", ["-n", name])


def display_profile_with_detail(detail):
    with suppress(OSError, RuntimeError, ValueError, KeyError, TypeError):
        data = json.loads(
            probe(
                "/usr/sbin/system_profiler",
                ["SPDisplaysDataType", "-json", "-detailLevel", detail],
            ).stdout
        )["SPDisplaysDataType"]
        if isinstance(data, list):
            return data
    return []


def display_profile():
    return display_profile_with_detail("mini")


def integer(value, bits=32):
    if isinstance(value, str) and value.isascii() and value.isdigit():
        value = int(value)
    if type(value) is int and 0 <= value < 1 << bits:
        return value


def gpu_metadata(profile):
    return [
        Gpu(model, integer(gpu.get("sppci_cores")))
        for gpu in profile
        if isinstance(model := gpu.get("sppci_model", gpu.get("_name")), str)
    ]


def profiles(profile):
    return (d for gpu in profile for d in gpu.get("spdisplays_ndrvs", []))


def refresh_rate(display):
    mode = display.get("_spdisplays_resolution") or ""
    if "@" in mode and (rate := mode.rpartition("@")[2].strip()).endswith("Hz"):
        with suppress(ValueError):
            hz = float(rate[:-2])
            if math.isfinite(hz) and hz > 0:
                return hz


def main_refresh_rate(profile):
    for d in profiles(profile):
        if d.get("spdisplays_main") == "spdisplays_yes":
            return refresh_rate(d)


def physical_pixels(value):
    for w, h in re.findall(r"([0-9]+)\s*[xX×]\s*([0-9]+)", value):
        if integer(w) and integer(h):
            return Pixels(int(w), int(h))


def active_displays():
    try:
        displays = [Display.from_dict(d) for d in commands.probe("displays")]
    except RuntimeError as e:
        raise RuntimeError(f"display probe: {e}") from e
    if not displays:
        raise RuntimeError("no active macOS desktop displays found")
    profile = display_profile_with_detail("full")
    for d in displays:
        for row in profiles(profile):
            key = row.get("_spdisplays_displayID")
            value = integer(key)
            if value is None and isinstance(key, str):
                with suppress(ValueError):
                    value = int(key, 16)
            if value == d.id:
                d.physical_px = physical_pixels(
                    row.get("spdisplays_pixelresolution") or ""
                )
                d.refresh_hz = d.refresh_hz or refresh_rate(row)
                break
    return displays


def snapshot():
    profile = display_profile()
    return Environment(
        "macOS",
        read("/usr/bin/sw_vers", ["-productVersion"]),
        read("/usr/bin/sw_vers", ["-buildVersion"]),
        sysctl("hw.model"),
        sysctl("machdep.cpu.brand_string"),
        integer(sysctl("hw.physicalcpu")),
        integer(sysctl("hw.logicalcpu")),
        gpu_metadata(profile),
        integer(sysctl("hw.memsize"), 64),
        windows.primary_display(main_refresh_rate(profile)),
    )


def doctor(platform):
    print("bench diagnostics doctor — macOS")
    env = platform.snapshot()
    print(
        f"Host: {env.chip or 'unknown chip'} · {env.machine or 'unknown model'} · macOS {env.os_version or 'unknown'} ({env.os_build or 'unknown'})"
    )
    if d := env.primary_display:
        rate = f"{d.refresh_hz:.2f} Hz" if d.refresh_hz else "unknown refresh rate"
        print(
            f"Main display: {d.width_px}×{d.height_px} px · {d.logical_width}×{d.logical_height} pt · {d.scale:.2f}× · {rate}"
        )

    def permission(name, ok, note):
        print(f"{name}: {'granted' if ok else 'not granted'} ({note})")

    permission(
        "AXIsProcessTrusted",
        commands.probe("accessibility"),
        "not required for startup",
    )
    permission(
        "ScreenCapture",
        windows.screen_capture_access(),
        "used for native video motion and text recognition",
    )

    def show(name, fn):
        try:
            print(f"{name}: OK · {fn()}")
        except (OSError, ValueError, RuntimeError) as e:
            print(f"{name}: unavailable · {e}")

    def footprint():
        p = identity(os.getpid())
        if not p:
            raise RuntimeError("cannot resolve current process")
        platform.footprint([p])
        return "/usr/bin/footprint --noCategories --format bytes (self PID verified)"

    show(
        "CGWindowList",
        lambda: platform.verify_window_session() or "desktop window list available",
    )
    show("footprint", footprint)
    print("Targets:")

    def details(name):
        t = platform.resolve(name)
        return f"{t.path} · {t.version or 'unknown version'} · {t.bundle_id or 'no Bundle ID'} · {', '.join(t.architectures)}"

    for name in INSTALLED_PRESETS:
        show(name, lambda name=name: details(name))
