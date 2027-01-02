import platform
from enum import StrEnum

from .. import HOST
from ..platform import Environment, install_interrupt_handler
from ..report import perf


class DisplayMode(StrEnum):
    Auto = "auto"
    Native = "native"
    Weston = "weston"


def architecture():
    arch = platform.machine().lower()
    return {"amd64": "x86_64", "arm64": "aarch64", "i686": "x86", "i386": "x86"}.get(
        arch, arch
    )


def default_profile_for_host(display, env):
    suffix = "native"
    if HOST == "linux":
        from ..platform.linux import detect_native_display

        suffix = {"wayland": "wayland", "x11": "x11", "weston-headless": "weston"}.get(
            env.display_server
        )
        if not suffix:
            suffix = (
                "weston"
                if display == DisplayMode.Weston
                else detect_native_display() or "weston"
            )
    elif HOST == "windows" and env.virtualized:
        suffix = "vm"
    return f"{HOST}-{architecture()}-{suffix}"


def host_environment_preview(display=DisplayMode.Auto):
    if HOST == "linux":
        from ..platform import linux

        native = linux.detect_native_display()
        headless = (
            display == DisplayMode.Weston or display == DisplayMode.Auto and not native
        )
        return linux.snapshot_with_runtime("weston-headless" if headless else native)
    if HOST == "macos":
        from ..platform.macos import Macos

        return Macos().snapshot()
    if HOST == "windows":
        from ..platform.windows import Windows

        return Windows().snapshot()
    return Environment(HOST)


def run(args):
    store = perf.PerfStore.default_root()
    if args.perf_action in ("android", "ios", "tvos", "remote"):
        install_interrupt_handler()
    match args.perf_action:
        case "special":
            from . import special

            return special.run(args)
        case "android":
            from . import android

            return android.run(args)
        case "ios" | "tvos":
            from . import apple

            return apple.run(args.perf_action, args)
        case "remote":
            from . import remote

            return remote.run(args)
        case "baseline":
            profile = (
                args.profile
                if args.profile is not None
                else default_profile_for_host(
                    DisplayMode.Auto, host_environment_preview()
                )
            )
            return perf.run_baseline(store, profile)
        case "import":
            return perf.run_import(store, args.path, args.profile, args.update_baseline)
        case None:
            from . import desktop

            return desktop.run_local(store, args)
