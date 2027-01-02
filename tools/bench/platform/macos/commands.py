import json
import os
import signal
import subprocess
import sys
import tempfile
import time
from contextlib import suppress
from functools import cache
from pathlib import Path

from ...core import json_value, sha256_file


def bounded(command, timeout, **kwargs):
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        try:
            child = subprocess.Popen(
                command,
                process_group=0,
                stdin=subprocess.DEVNULL,
                stdout=out,
                stderr=err,
                **kwargs,
            )
        except OSError as e:
            raise OSError(f"start {command[0]}") from e
        try:
            child.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            with suppress(OSError):
                os.killpg(child.pid, signal.SIGKILL)
            child.kill()
            child.wait()
            raise TimeoutError(f"{command[0]} timed out after {timeout:g}s") from None
        out.seek(0)
        err.seek(0)
        return subprocess.CompletedProcess(
            command, child.returncode, out.read(), err.read()
        )


def first_line(output):
    return next(
        (s.strip() for s in output.decode(errors="replace").splitlines() if s.strip()),
        None,
    )


def status_detail(output):
    return (
        first_line(output.stderr)
        or first_line(output.stdout)
        or f"exit status: {output.returncode}"
    )


@cache
def probe_binary():
    source = Path(__file__).resolve().parents[2] / "macos/probe.swift"
    root = Path.home() / ".cache/GiliGili/bench"
    binary = root / ("probe-" + sha256_file(source))
    if not binary.is_file():
        root.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=root) as tmp:
            out = Path(tmp) / "probe"
            subprocess.run(
                ["swiftc", "-O", "-parse-as-library", source, "-o", out], check=True
            )
            out.replace(binary)
    return binary


def probe(command, timeout=10, **args):
    result = subprocess.run(
        [probe_binary()],
        input=json.dumps({"command": command, **json_value(args)}).encode(),
        check=False,
        capture_output=True,
        timeout=timeout,
    )
    if result.returncode:
        raise RuntimeError(status_detail(result))
    return json.loads(result.stdout)


def check_background(pid):
    if not probe("check-background", pid=pid):
        raise RuntimeError("测试进程意外成为前台应用，已停止采样")


def host_clock_ns():
    if sys.platform == "darwin":
        try:
            return time.clock_gettime_ns(getattr(time, "CLOCK_UPTIME_RAW", 8))
        except OSError:
            return 0
    return time.monotonic_ns()
