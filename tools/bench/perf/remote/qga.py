import base64
import json
import shlex
import time
from contextlib import suppress
from dataclasses import dataclass

from ...core import process
from ...report import ensure
from . import MAX_REPORT, WINDOWS_SCRIPT, Operation, invoke, ssh

WINDOWS_TIMEOUT = 1800
CHUNK = 65536


@dataclass
class Guest:
    domain: str
    repo: str
    via: str | None
    uri: str
    user: str | None

    def latest(self, profile):
        return self.repo.rstrip("\\/") + rf"\outputs\perf\latest\{profile}.json"

    def invoke(self, runner, op, arguments):
        payload = json.dumps(
            {"execute": op, "arguments": arguments}, separators=(",", ":")
        )
        cmd = [
            "virsh",
            "--connect",
            self.uri,
            "qemu-agent-command",
            self.domain,
            payload,
        ]
        if self.via:
            cmd = ssh(self.via, shlex.join(cmd))
        data = invoke(
            runner,
            cmd,
            Operation.Close if op == "guest-file-close" else Operation.Guest,
            f"QGA {op} 执行失败",
        )
        try:
            reply = json.loads(data)
        except ValueError as e:
            raise ValueError("QGA 响应解析失败") from e
        ensure(isinstance(reply, dict) and "return" in reply, f"QGA {op} 失败")
        return reply["return"]

    def execute(self, runner, args, env):
        config = {
            "repo": self.repo,
            "user": self.user,
            "args": args,
            "env": env,
            "timeout": WINDOWS_TIMEOUT,
        }
        data = base64.b64encode(
            json.dumps(config, separators=(",", ":")).encode()
        ).decode()
        script = f"$data = '{data}'\n" + WINDOWS_SCRIPT.read_text(encoding="utf8")
        encoded = base64.b64encode(script.encode("utf-16le")).decode()
        start = self.invoke(
            runner,
            "guest-exec",
            {
                "path": "powershell.exe",
                "arg": [
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-EncodedCommand",
                    encoded,
                ],
                "capture-output": True,
            },
        )
        ensure(
            isinstance(start, dict)
            and type(start.get("pid")) is int
            and 0 <= start["pid"] < 2**64,
            "QGA 缺少进程号",
        )
        deadline = time.monotonic() + WINDOWS_TIMEOUT
        while True:
            status = self.invoke(runner, "guest-exec-status", {"pid": start["pid"]})
            ensure(
                isinstance(status, dict) and type(status.get("exited")) is bool,
                "QGA 未返回进程状态",
            )
            if status["exited"]:
                code = status.get("exitcode")
                ensure(type(code) is int, "Windows 虚拟机未返回退出状态")
                ensure(code == 0, f"Windows 虚拟机采样失败，退出码 {code}")
                return
            ensure(time.monotonic() < deadline, "Windows 虚拟机采样超时")
            process.sleep(2)

    def read(self, runner, path):
        handle = self.invoke(runner, "guest-file-open", {"path": path, "mode": "rb"})
        ensure(type(handle) is int and -(2**63) <= handle < 2**63, "QGA 缺少文件句柄")
        try:
            data = self.read_chunks(runner, handle)
        except BaseException:
            with suppress(RuntimeError, ValueError, OSError):
                self.invoke(runner, "guest-file-close", {"handle": handle})
            raise
        self.invoke(runner, "guest-file-close", {"handle": handle})
        return data

    def read_chunks(self, runner, handle):
        output = bytearray()
        deadline = time.monotonic() + 120
        while True:
            ensure(time.monotonic() < deadline, "QGA 报告读取超时")
            data = self.invoke(
                runner, "guest-file-read", {"handle": handle, "count": CHUNK}
            )
            ensure(
                isinstance(data, dict)
                and type(data.get("count")) is int
                and data["count"] >= 0,
                "QGA 未返回长度",
            )
            try:
                chunk = base64.b64decode(data.get("buf-b64", ""), validate=True)
            except (TypeError, ValueError) as e:
                raise ValueError("QGA 文件编码错误") from e
            ensure(
                len(chunk) == data["count"]
                and len(chunk) <= CHUNK
                and len(output) + len(chunk) <= MAX_REPORT,
                "QGA 报告大小异常",
            )
            output.extend(chunk)
            if data.get("eof") is True or not chunk:
                return bytes(output)

    def collect(self, runner, args, env, profile):
        self.execute(runner, args, env)
        return self.read(runner, self.latest(profile))
