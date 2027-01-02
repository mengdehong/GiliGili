import os
import plistlib
import re
import signal
import subprocess
import time
from pathlib import Path

from ...core import AppTarget, TargetKind, TargetName
from .. import Shutdown
from . import chrome, commands, environment, footprint, presets, windows
from .processes import Session, identity


def architectures(path):
    try:
        text = subprocess.run(
            ["/usr/bin/file", "-b", path], check=False, capture_output=True
        ).stdout.decode(errors="replace")
    except OSError:
        return []
    return (
        sorted(
            set(
                re.findall(
                    r"\b(?:arm64|arm64e|arm64_32|x86_64|x86_64h|i386|ppc|ppc64)\b", text
                )
            )
        )
        if text.startswith("Mach-O")
        else []
    )


def terminate(p):
    if identity(p.pid) == p:
        try:
            os.kill(p.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        except OSError as e:
            raise OSError(f"SIGTERM PID {p.pid}") from e


class Macos:
    snapshot = staticmethod(environment.snapshot)
    footprint = staticmethod(footprint.capture)
    resolve = presets.resolve

    def verify_window_session(self):
        windows.window_list()

    def has_main_window(self, members):
        return windows.has_window_at_level(members, 0)

    def has_perf_window(self, members):
        return windows.has_window_at_level(members, 3)

    def inspect_target(self, name, path, bundle_id=None):
        try:
            path = Path(path).resolve(strict=True)
        except OSError as e:
            raise OSError(f"resolve {path}") from e
        kind = TargetKind.Executable
        exe = path
        version = build = None
        if path.is_dir():
            if path.suffix != ".app":
                raise ValueError(f"expected a .app directory: {path}")
            plist = path / "Contents/Info.plist"
            try:
                data = plistlib.loads(plist.read_bytes())
            except (ValueError, OSError, plistlib.InvalidFileException):
                data = {}

            def entry(key):
                return str(data.get(key, "")).strip() or None

            binary = entry("CFBundleExecutable")
            if not binary:
                raise ValueError("missing CFBundleExecutable")
            if Path(binary).name != binary or binary == "..":
                raise ValueError(f"invalid CFBundleExecutable in {plist}")
            found = entry("CFBundleIdentifier")
            if bundle_id is not None and bundle_id != found:
                actual = f'Some("{found}")' if found else "None"
                raise ValueError(f"expected Bundle ID {bundle_id}, found {actual}")
            bundle_id = found
            kind = TargetKind.Bundle
            exe = (path / "Contents/MacOS" / binary).resolve(strict=True)
            version, build = (
                entry("CFBundleShortVersionString"),
                entry("CFBundleVersion"),
            )
        if not exe.is_file() or not exe.stat().st_mode & 0o111:
            raise ValueError(f"not an executable file: {exe}")
        return AppTarget(
            TargetName(name),
            path,
            exe,
            bundle_id,
            version,
            build,
            architectures(exe),
            kind,
        )

    def session(self, target, chrome=None):
        return Session(target, chrome)

    def launch(self, session):
        return self.launch_configured(session, None, False)

    def launch_giligili_link(self, session, url):
        if (
            session.target.name != TargetName.Giligili
            or session.target.kind != TargetKind.Bundle
        ):
            raise ValueError("GiliGili online launch requires an application bundle")
        return self.launch_configured(session, url, False)

    def launch_bilibili_player(self, session):
        if (
            session.target.name != TargetName.Bilibili
            or session.target.kind != TargetKind.Bundle
        ):
            raise ValueError(
                "Bilibili player observation requires the official application bundle"
            )
        return self.launch_configured(session, None, True)

    def launch_configured(self, session, argument, observe_player):
        target = session.target
        isolated = target.name == TargetName.Chrome
        bundle = (
            not isolated and not observe_player and target.kind == TargetKind.Bundle
        )
        browser = None
        if isolated:
            if not session.chrome_launch:
                raise ValueError("Chrome requires a private benchmark profile")
            cmd, browser = session.chrome_launch.command(target.executable)
        elif observe_player:
            cmd, browser = (
                [target.executable, "--remote-debugging-pipe"],
                chrome.Browser.prepare(),
            )
        elif bundle:
            cmd = ["/usr/bin/open", "-n", "-a", target.path]
            if argument is not None:
                cmd.extend(["--args", argument])
        else:
            cmd = [target.executable]
        start = time.monotonic()
        try:
            child = (browser.spawn if browser else subprocess.Popen)(
                cmd,
                process_group=0,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
        except OSError as e:
            if browser:
                browser.close()
            raise OSError(f"launch {target.path}") from e
        session.launcher = child
        session.devtools = browser
        if not bundle:
            session.group = child.pid
            session.launched_root = identity(child.pid)
        return start

    def ensure_stopped(self, session):
        start = time.monotonic()
        devtools = False
        if session.devtools:
            try:
                session.devtools.request_close()
                devtools = True
            except OSError:
                pass
        gui = set()
        signaled = set()
        quiet = None
        while True:
            done = not session.launcher or session.launcher.poll() is not None
            tree = session.observe()
            now = time.monotonic()
            if not tree.members and done:
                quiet = quiet or now
                if now - quiet >= 0.15:
                    if session.devtools:
                        session.devtools.close()
                    session.devtools = session.launcher = session.launched_root = (
                        session.group
                    ) = None
                    return Shutdown(
                        devtools or bool(gui), [p.pid for p in sorted(signaled)], []
                    )
            else:
                quiet = None
            if now - start >= 15:
                raise RuntimeError(
                    f"{session.target.name} did not exit after graceful quit/SIGTERM; residual PIDs {[p.pid for p in tree.members]}, launcher still running: {str(not done).lower()}"
                )
            for p in tree.roots:
                if (
                    p in gui
                    or p in signaled
                    or identity(p.pid) != p
                    or devtools
                    and now - start < 4
                ):
                    continue
                if commands.probe("terminate", pid=p.pid):
                    gui.add(p)
                else:
                    terminate(p)
                    signaled.add(p)
            if not tree.roots or now - start >= 4:
                for p in tree.members:
                    if p not in signaled:
                        signaled.add(p)
                        terminate(p)
            time.sleep(0.025)
