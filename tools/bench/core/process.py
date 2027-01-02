import io
import os
import signal
import subprocess
import threading
import time
from contextlib import suppress

from ..platform import check_interrupted, interrupted, wait_until
from . import nonnegative


def sleep(seconds):
    check_interrupted()
    wait_until(time.monotonic() + nonnegative(seconds))


def private_file(path):
    if os.name != "posix":
        raise RuntimeError("私有测量报告需要 Unix 文件权限")
    return open(path, "xb", opener=lambda name, flags: os.open(name, flags, 0o600))


def capture(cmd, timeout, limit, **kwargs):
    if interrupted():
        raise InterruptedError("interrupted")
    return _capture(cmd, timeout, limit, True, kwargs)


def capture_cleanup(cmd, timeout, limit, **kwargs):
    return _capture(cmd, timeout, limit, False, kwargs)


def _capture(cmd, timeout, limit, interruptible, kwargs):
    output = io.BytesIO()
    stream(cmd, timeout, limit, b"", output, interruptible, **kwargs)
    return output.getvalue()


def stream(cmd, timeout, limit, input, output, interruptible=True, **kwargs):
    deadline = time.monotonic() + timeout
    if os.name == "posix":
        kwargs["process_group"] = 0
    child = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE if input else subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        **kwargs,
    )
    count = 0
    errors = []
    done = threading.Event()

    def collect():
        nonlocal count
        try:
            with child.stdout:
                while chunk := child.stdout.read1(65536):
                    count += len(chunk)
                    if count > limit:
                        raise RuntimeError("output_limit")
                    remaining = memoryview(chunk)
                    while remaining:
                        written = output.write(remaining)
                        if not written:
                            raise OSError("failed to write whole buffer")
                        remaining = remaining[written:]
        except (OSError, RuntimeError, ValueError, TypeError) as e:
            errors.append(e)
        finally:
            done.set()

    def feed():
        try:
            with child.stdin:
                child.stdin.write(input)
        except (OSError, RuntimeError, ValueError, TypeError) as e:
            errors.append(e)

    workers = [threading.Thread(target=collect, daemon=True)]
    if input:
        workers.append(threading.Thread(target=feed, daemon=True))
    try:
        for worker in workers:
            worker.start()
        while True:
            if interruptible and interrupted():
                raise InterruptedError("interrupted")
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("timeout")
            if errors:
                raise errors[0]
            if done.is_set():
                if child.poll() is not None:
                    if child.returncode:
                        raise RuntimeError("nonzero")
                    break
                time.sleep(min(0.002, remaining))
            else:
                done.wait(min(0.02, remaining))
    except BaseException:
        if os.name == "posix":
            with suppress(OSError):
                os.killpg(child.pid, signal.SIGKILL)
        child.kill()
        child.wait()
        raise
    finally:
        for worker in workers:
            if worker.ident is not None:
                worker.join(timeout=0.5)
    if errors:
        raise errors[0]
    return count
