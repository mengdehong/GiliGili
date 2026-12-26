#!/usr/bin/env python3
import argparse
import base64
import json
import os
from pathlib import Path
import re
import shlex
import statistics
import subprocess
import sys
import tempfile
import time

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import bench

ROOT = bench.ROOT
ALL_TARGETS = (
    "linux-local",
    "linux-weston",
    "macos-ssh",
    "windows-vm",
    "android",
    "tvos-sim",
    "ios-sim",
)
ENV_KEY_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
ANDROID_SERIAL_RE = re.compile(r"^[A-Za-z0-9._:@-]+$")
ANDROID_FLAG_RE = re.compile(r"^--[a-z0-9][a-z0-9-]*$")
DEFAULT_LIBVIRT_URI = "qemu:///system"


class RemotePerfError(Exception):
    pass


def detect_host_os():
    if sys.platform == "darwin":
        return "macos"
    if sys.platform.startswith("linux"):
        return "linux"
    return sys.platform


def parse_targets(targets_arg, host_os):
    if not targets_arg:
        return ["macos-ssh"] if host_os == "macos" else ["linux-weston"]
    if targets_arg.strip() == "all":
        return list(ALL_TARGETS)
    selected = []
    for raw in targets_arg.split(","):
        name = raw.strip()
        if name not in ALL_TARGETS:
            raise RemotePerfError(f"unknown_target: {name}")
        if name not in selected:
            selected.append(name)
    if not selected:
        raise RemotePerfError("empty_targets")
    return selected


def _slugify(value):
    slug = re.sub(r"[^a-z0-9]+", "-", str(value).lower()).strip("-")
    return slug or "device"


def default_profile_for_target(
    target,
    engine="exo",
    env=None,
    *,
    android_device=None,
    android_serial=None,
    android_profile=None,
):
    source = os.environ if env is None else env
    if target == "linux-local":
        if source.get("WAYLAND_DISPLAY"):
            return "linux-x86_64-wayland"
        if source.get("DISPLAY"):
            return "linux-x86_64-x11"
        return "linux-x86_64-native"
    if target == "linux-weston":
        return "linux-x86_64-weston"
    if target == "macos-ssh":
        return "macos-aarch64-native"
    if target == "windows-vm":
        return "windows-x86_64-vm"
    if target == "android":
        if android_profile:
            return android_profile
        if android_device:
            return f"android-{_slugify(android_device.lstrip('-'))}-{engine}"
        if android_serial:
            return f"android-{_slugify(android_serial)}-{engine}"
        return f"android-{engine}"
    if target == "tvos-sim":
        return "tvos-sim"
    if target == "ios-sim":
        return "ios-sim"
    raise RemotePerfError(f"unknown_target: {target}")


def parse_remote_env(items):
    pairs = []
    for raw in items or ():
        if "=" not in raw:
            raise RemotePerfError(f"invalid_remote_env: expected KEY=VAL, got {raw!r}")
        key, value = raw.split("=", 1)
        if not ENV_KEY_RE.fullmatch(key):
            raise RemotePerfError(f"invalid_remote_env_key: {key!r}")
        if "\r" in value or "\n" in value or "\0" in value:
            raise RemotePerfError(f"invalid_remote_env_value: {key}")
        pairs.append((key, value))
    return pairs


def _require_option(value, flag, env_var, error_code):
    text = (value or "").strip()
    if not text:
        raise RemotePerfError(f"{error_code}: set {flag} or {env_var}")
    if "\r" in text or "\n" in text or "\0" in text:
        raise RemotePerfError(f"invalid_{error_code}")
    return text


def _android_device_args(args):
    serial = (args.android_serial or "").strip()
    device = (args.android_device or "").strip()
    if serial and device:
        raise RemotePerfError(
            "conflicting_android_selector: specify only one of --android-serial or --android-device"
        )
    if serial:
        if "\r" in serial or "\n" in serial or not ANDROID_SERIAL_RE.fullmatch(serial):
            raise RemotePerfError("invalid_android_serial")
        return ["--serial", serial]
    if device:
        flag = device if device.startswith("--") else f"--{device}"
        if not ANDROID_FLAG_RE.fullmatch(flag) or flag == "--serial":
            raise RemotePerfError("invalid_android_device")
        return [flag]
    raise RemotePerfError(
        "missing_android_target: set --android-serial (GILIGILI_PERF_ANDROID_SERIAL) "
        "or --android-device (GILIGILI_PERF_ANDROID_DEVICE)"
    )


def build_qga_exec_payload(powershell_script):
    encoded = base64.b64encode(powershell_script.encode("utf-16-le")).decode("ascii")
    return json.dumps({
        "execute": "guest-exec",
        "arguments": {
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
    }, separators=(",", ":"))


def build_qga_status_payload(pid):
    return json.dumps({
        "execute": "guest-exec-status",
        "arguments": {"pid": int(pid)},
    }, separators=(",", ":"))


def build_qga_file_open_payload(path, mode="rb"):
    return json.dumps({
        "execute": "guest-file-open",
        "arguments": {"path": str(path), "mode": mode},
    }, separators=(",", ":"))


def build_qga_file_read_payload(handle, count=65536):
    return json.dumps({
        "execute": "guest-file-read",
        "arguments": {"handle": int(handle), "count": int(count)},
    }, separators=(",", ":"))


def build_qga_file_close_payload(handle):
    return json.dumps({
        "execute": "guest-file-close",
        "arguments": {"handle": int(handle)},
    }, separators=(",", ":"))


def build_import_command(local_json, profile, update_baseline=False):
    cmd = ["cargo", "xtask", "perf", "import", str(local_json), "--profile", profile]
    if update_baseline:
        cmd.append("--update-baseline")
    return cmd


def _shell_join(argv):
    return " ".join(shlex.quote(str(part)) for part in argv)


def _remote_path_expr(path):
    text = str(path)
    if text == "~":
        return '"$HOME"'
    if text.startswith("~/"):
        return '"$HOME"/' + shlex.quote(text[2:])
    return shlex.quote(text)


def _ssh_remote_command(repo, argv, remote_env=()):
    cmd_parts = []
    if remote_env:
        cmd_parts.append("env")
        for key, value in remote_env:
            cmd_parts.append(f"{key}={value}")
    cmd_parts.extend(argv)
    return f"cd {_remote_path_expr(repo)} && {_shell_join(cmd_parts)}"


def _ps_quote(value):
    text = str(value)
    if "\r" in text or "\n" in text or "\0" in text:
        raise RemotePerfError("invalid_powershell_arg")
    return "'" + text.replace("'", "''") + "'"


def _xtask_perf_args(profile, only=None, runs=None, display=None):
    cmd = ["cargo", "xtask", "perf", "--profile", profile]
    if display:
        cmd += ["--display", display]
    if only:
        cmd += ["--only", only]
    if runs is not None:
        cmd += ["--runs", str(runs)]
    return cmd


def build_windows_vm_runner_script(win_repo, profile, only=None, runs=None, *, remote_env=()):
    perf_parts = ["cargo", "xtask", "perf", "--profile", _ps_quote(profile)]
    if only:
        perf_parts += ["--only", _ps_quote(only)]
    if runs is not None:
        perf_parts += ["--runs", str(runs)]
    repo_q = _ps_quote(win_repo)
    perf_cmd = " ".join(perf_parts)
    lines = [
        "param(",
        "    [Parameter(Mandatory=$true)][string]$LogFile,",
        "    [Parameter(Mandatory=$true)][string]$ExitFile",
        ")",
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8",
        "$OutputEncoding = [System.Text.Encoding]::UTF8",
        "$ErrorActionPreference = 'Stop'",
        "$exitCode = 1",
        "try {",
        "    foreach ($scope in @('User', 'Machine')) {",
        "        $vars = [System.Environment]::GetEnvironmentVariables($scope)",
        "        foreach ($entry in $vars.GetEnumerator()) {",
        "            $name = [string]$entry.Key",
        "            if ($name -ieq 'Path' -or $name -ieq 'USERNAME' -or $name -ieq 'USERPROFILE' -or $name -ieq 'TEMP' -or $name -ieq 'TMP') {",
        "                continue",
        "            }",
        "            $existing = [System.Environment]::GetEnvironmentVariable($name, 'Process')",
        "            if ([string]::IsNullOrEmpty($existing)) {",
        "                [System.Environment]::SetEnvironmentVariable($name, [string]$entry.Value, 'Process')",
        "            }",
        "        }",
        "    }",
        "    $pathEntries = @()",
        "    foreach ($scope in @('User', 'Machine')) {",
        "        $scopePath = [System.Environment]::GetEnvironmentVariable('Path', $scope)",
        "        if ($scopePath) {",
        "            $pathEntries += ($scopePath -split ';' | Where-Object { $_ -and $_.Trim() })",
        "        }",
        "    }",
        "    if ($env:PATH) {",
        "        $pathEntries += ($env:PATH -split ';' | Where-Object { $_ -and $_.Trim() })",
        "    }",
        "    if ($env:USERPROFILE) {",
        "        $cargoBin = Join-Path $env:USERPROFILE '.cargo\\bin'",
        "        if (Test-Path $cargoBin) {",
        "            $pathEntries += $cargoBin",
        "        }",
        "    }",
        "    $seen = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)",
        "    $mergedPath = @()",
        "    foreach ($entry in $pathEntries) {",
        "        $trimmed = $entry.Trim()",
        "        if ($trimmed -and $seen.Add($trimmed)) {",
        "            $mergedPath += $trimmed",
        "        }",
        "    }",
        "    if ($mergedPath.Count -gt 0) {",
        "        $env:PATH = ($mergedPath -join ';')",
        "    }",
    ]
    for key, value in remote_env:
        lines.append(
            f"    [System.Environment]::SetEnvironmentVariable({_ps_quote(key)}, {_ps_quote(value)}, 'Process')"
        )
    lines.extend([
        f"    Set-Location {repo_q}",
        "    $prevEap = $ErrorActionPreference",
        "    $ErrorActionPreference = 'Continue'",
        "    try {",
        f"        & {perf_cmd} 2>&1 | ForEach-Object {{ \"$_\" }} | Out-File -FilePath $LogFile -Encoding utf8",
        "        if ($null -ne $LASTEXITCODE) {",
        "            $exitCode = [int]$LASTEXITCODE",
        "        } else {",
        "            $exitCode = 0",
        "        }",
        "    } finally {",
        "        $ErrorActionPreference = $prevEap",
        "    }",
        "} catch {",
        "    ($_ | Out-String) | Out-File -FilePath $LogFile -Encoding utf8 -Append",
        "    $exitCode = 1",
        "} finally {",
        '    [System.IO.File]::WriteAllText("$ExitFile.tmp", [string]$exitCode)',
        '    Move-Item -Force "$ExitFile.tmp" $ExitFile',
        "}",
    ])
    return "\n".join(lines)


def build_windows_vm_powershell(
    win_repo,
    profile,
    only=None,
    runs=None,
    *,
    win_user=None,
    remote_env=(),
    timeout=1800,
):
    runner_content = build_windows_vm_runner_script(
        win_repo, profile, only, runs, remote_env=remote_env
    )
    timeout_secs = int(timeout)
    if win_user is not None:
        user_lines = [f"$user = {_ps_quote(win_user)}"]
    else:
        user_lines = [
            "$user = (Get-CimInstance Win32_ComputerSystem).UserName",
            "if (-not $user -or -not $user.Trim()) {",
            "    throw 'Could not detect interactive Windows user; pass --win-user or set GILIGILI_PERF_WIN_USER'",
            "}",
            "$user = $user.Trim()",
        ]
    return "\n".join([
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8",
        "$OutputEncoding = [System.Text.Encoding]::UTF8",
        "$ErrorActionPreference = 'Stop'",
        *user_lines,
        "$userProfile = $null",
        "try {",
        "    $sid = ([System.Security.Principal.NTAccount]$user).Translate([System.Security.Principal.SecurityIdentifier]).Value",
        '    $profileKey = "HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\ProfileList\\$sid"',
        "    if (Test-Path $profileKey) {",
        "        $userProfile = (Get-ItemProperty -Path $profileKey -Name ProfileImagePath -ErrorAction SilentlyContinue).ProfileImagePath",
        "    }",
        "} catch {}",
        "if (-not $userProfile) {",
        "    $leafUser = ($user -split '\\\\')[-1]",
        "    $userProfile = Join-Path (Join-Path $env:SystemDrive 'Users') $leafUser",
        "}",
        "$tempRoot = Join-Path $userProfile 'AppData\\Local\\Temp'",
        "if (-not (Test-Path $tempRoot)) { $tempRoot = $env:TEMP }",
        "$runId = [Guid]::NewGuid().ToString('N')",
        '$taskName = "GiliGiliPerf-$runId"',
        '$runnerScript = Join-Path $tempRoot "giligili-perf-$runId.ps1"',
        '$logFile = Join-Path $tempRoot "giligili-perf-$runId.log"',
        '$exitFile = Join-Path $tempRoot "giligili-perf-$runId.exit"',
        "$runnerContent = @'",
        runner_content,
        "'@",
        "$registered = $false",
        "$exitCode = 1",
        "try {",
        "    [System.IO.File]::WriteAllText($runnerScript, $runnerContent, [System.Text.UTF8Encoding]::new($false))",
        '    $action = New-ScheduledTaskAction -Execute \'powershell.exe\' -Argument "-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$runnerScript`" -LogFile `"$logFile`" -ExitFile `"$exitFile`""',
        "    $trigger = New-ScheduledTaskTrigger -Once -At (Get-Date).AddYears(1)",
        "    $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive",
        f"    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Seconds {timeout_secs})",
        "    Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null",
        "    $registered = $true",
        "    Start-ScheduledTask -TaskName $taskName",
        "    $startTime = Get-Date",
        f"    $deadline = $startTime.AddSeconds({timeout_secs})",
        "    $sawRunning = $false",
        "    while (-not (Test-Path $exitFile)) {",
        "        if ((Get-Date) -ge $deadline) {",
        f'            throw "Interactive perf task timed out after {timeout_secs}s"',
        "        }",
        "        $task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue",
        "        if ($task) {",
        "            if ($task.State -eq 'Running') {",
        "                $sawRunning = $true",
        "            } elseif (($sawRunning -or ((Get-Date) - $startTime).TotalSeconds -ge 15) -and -not (Test-Path $exitFile)) {",
        "                $info = Get-ScheduledTaskInfo -TaskName $taskName -ErrorAction SilentlyContinue",
        "                $codeHex = if ($info) { ('0x{0:X}' -f $info.LastTaskResult) } else { 'unknown' }",
        '                throw "Interactive perf task exited without status marker (state=$($task.State), last_result=$codeHex)"',
        "            }",
        "        }",
        "        Start-Sleep -Seconds 1",
        "    }",
        "    $exitCode = [int]((Get-Content -Raw -Path $exitFile).Trim())",
        "    if (Test-Path $logFile) {",
        "        $logText = Get-Content -Raw -Path $logFile -Encoding UTF8",
        "        if ($logText) {",
        "            [Console]::Out.Write($logText)",
        "        }",
        "    }",
        "} catch {",
        "    if (Test-Path $logFile) {",
        "        $logText = Get-Content -Raw -Path $logFile -Encoding UTF8 -ErrorAction SilentlyContinue",
        "        if ($logText) {",
        "            [Console]::Error.Write($logText)",
        "        }",
        "    }",
        "    [Console]::Error.WriteLine(($_ | Out-String))",
        "    $exitCode = 1",
        "} finally {",
        "    if ($registered) {",
        "        Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue",
        "        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue",
        "    }",
        '    Remove-Item -Force -ErrorAction SilentlyContinue $runnerScript, $logFile, $exitFile, "$exitFile.tmp"',
        "}",
        "exit $exitCode",
    ])


def build_target_plan(target, args, *, host_os=None, env=None, root=ROOT):
    host = detect_host_os() if host_os is None else host_os
    profile = args.profile or default_profile_for_target(
        target,
        engine=args.engine,
        env=env,
        android_device=args.android_device,
        android_serial=args.android_serial,
        android_profile=args.android_profile,
    )
    remote_env = getattr(args, "remote_env_pairs", ())
    local_json = Path(root) / "outputs" / "perf" / "latest" / f"{profile}.json"
    remote_rel = f"outputs/perf/latest/{profile}.json"
    plan = {
        "target": target,
        "profile": profile,
        "local_json": str(local_json),
        "transport": "local",
        "steps": [],
        "import_cmd": None,
        "baseline_cmd": None,
        "qga": None,
        "fetch_cmd": None,
    }
    if target in ("linux-local", "linux-weston"):
        display = "weston" if target == "linux-weston" else "native"
        perf_cmd = _xtask_perf_args(profile, args.only, args.runs, display=display)
        if host == "linux":
            plan["transport"] = "local"
            plan["steps"] = [perf_cmd]
            if args.baseline:
                plan["baseline_cmd"] = ["cargo", "xtask", "perf", "baseline", "--profile", profile]
        else:
            linux_host = _require_option(args.linux_host, "--linux-host", "GILIGILI_PERF_LINUX_HOST", "missing_linux_host")
            linux_repo = _require_option(args.linux_repo, "--linux-repo", "GILIGILI_PERF_LINUX_REPO", "missing_linux_repo")
            plan["transport"] = f"ssh:{linux_host}"
            remote_cmd = _ssh_remote_command(linux_repo, perf_cmd, remote_env)
            plan["steps"] = [["ssh", linux_host, remote_cmd]]
            plan["fetch_cmd"] = ["ssh", linux_host, f"cat {_remote_path_expr(linux_repo.rstrip('/') + '/' + remote_rel)}"]
            plan["import_cmd"] = build_import_command(local_json, profile, args.baseline)
    elif target == "macos-ssh":
        perf_cmd = _xtask_perf_args(profile, args.only, args.runs)
        if host == "macos":
            plan["transport"] = "local"
            plan["steps"] = [perf_cmd]
            if args.baseline:
                plan["baseline_cmd"] = ["cargo", "xtask", "perf", "baseline", "--profile", profile]
        else:
            ssh_host = _require_option(args.ssh_host, "--ssh-host", "GILIGILI_PERF_MAC_HOST", "missing_ssh_host")
            ssh_repo = _require_option(args.ssh_repo, "--ssh-repo", "GILIGILI_PERF_MAC_REPO", "missing_ssh_repo")
            plan["transport"] = f"ssh:{ssh_host}"
            remote_cmd = _ssh_remote_command(ssh_repo, perf_cmd, remote_env)
            plan["steps"] = [["ssh", ssh_host, remote_cmd]]
            plan["fetch_cmd"] = ["ssh", ssh_host, f"cat {_remote_path_expr(ssh_repo.rstrip('/') + '/' + remote_rel)}"]
            plan["import_cmd"] = build_import_command(local_json, profile, args.baseline)
    elif target == "android":
        device_args = _android_device_args(args)
        bench_cmd = [
            "python3", "scripts/mobile/bench.py", "perf",
            *device_args,
            "--engine", args.engine,
            "--profile", profile,
            "--max-thermal", str(args.max_thermal),
            "--out", remote_rel,
        ]
        if args.only:
            bench_cmd += ["--only", args.only]
        if args.runs is not None:
            bench_cmd += ["--runs", str(args.runs)]
        if args.apk:
            bench_cmd += ["--apk", args.apk]
        if host == "linux":
            plan["transport"] = "local"
            plan["steps"] = [bench_cmd]
        else:
            linux_host = _require_option(args.linux_host, "--linux-host", "GILIGILI_PERF_LINUX_HOST", "missing_linux_host")
            linux_repo = _require_option(args.linux_repo, "--linux-repo", "GILIGILI_PERF_LINUX_REPO", "missing_linux_repo")
            plan["transport"] = f"ssh:{linux_host}"
            remote_cmd = _ssh_remote_command(linux_repo, bench_cmd, remote_env)
            plan["steps"] = [["ssh", linux_host, remote_cmd]]
            plan["fetch_cmd"] = ["ssh", linux_host, f"cat {_remote_path_expr(linux_repo.rstrip('/') + '/' + remote_rel)}"]
        plan["import_cmd"] = build_import_command(local_json, profile, args.baseline)
    elif target in ("tvos-sim", "ios-sim"):
        platform_name = "tvos" if target == "tvos-sim" else "ios"
        sim_cmd = [
            "python3", "scripts/mobile/apple_bench.py",
            "--platform", platform_name,
            "--profile", profile,
            "--out", remote_rel,
        ]
        if args.only:
            sim_cmd += ["--only", args.only]
        if args.runs is not None:
            sim_cmd += ["--runs", str(args.runs)]
        if host == "macos":
            plan["transport"] = "local"
            plan["steps"] = [sim_cmd]
        else:
            ssh_host = _require_option(args.ssh_host, "--ssh-host", "GILIGILI_PERF_MAC_HOST", "missing_ssh_host")
            ssh_repo = _require_option(args.ssh_repo, "--ssh-repo", "GILIGILI_PERF_MAC_REPO", "missing_ssh_repo")
            plan["transport"] = f"ssh:{ssh_host}"
            remote_cmd = _ssh_remote_command(ssh_repo, sim_cmd, remote_env)
            plan["steps"] = [["ssh", ssh_host, remote_cmd]]
            plan["fetch_cmd"] = ["ssh", ssh_host, f"cat {_remote_path_expr(ssh_repo.rstrip('/') + '/' + remote_rel)}"]
        plan["import_cmd"] = build_import_command(local_json, profile, args.baseline)
    elif target == "windows-vm":
        win_vm = _require_option(args.win_vm, "--win-vm", "GILIGILI_PERF_WIN_VM", "missing_win_vm")
        win_repo = _require_option(args.win_repo, "--win-repo", "GILIGILI_PERF_WIN_REPO", "missing_win_repo")
        libvirt_uri = args.libvirt_uri or DEFAULT_LIBVIRT_URI
        ps_script = build_windows_vm_powershell(
            win_repo,
            profile,
            args.only,
            args.runs,
            win_user=args.win_user,
            remote_env=remote_env,
        )
        payload = build_qga_exec_payload(ps_script)
        virsh_cmd = ["virsh", "--connect", libvirt_uri, "qemu-agent-command", win_vm, payload]
        guest_repo = win_repo.rstrip("\\/")
        guest_json = f"{guest_repo}\\outputs\\perf\\latest\\{profile}.json"
        if host == "linux":
            plan["transport"] = f"qga:{win_vm}"
            plan["steps"] = [virsh_cmd]
            plan["qga"] = {
                "domain": win_vm,
                "libvirt_uri": libvirt_uri,
                "script": ps_script,
                "via_ssh": None,
                "guest_json": guest_json,
            }
        else:
            linux_host = _require_option(args.linux_host, "--linux-host", "GILIGILI_PERF_LINUX_HOST", "missing_linux_host")
            plan["transport"] = f"ssh:{linux_host}+qga:{win_vm}"
            plan["steps"] = [["ssh", linux_host, _shell_join(virsh_cmd)]]
            plan["qga"] = {
                "domain": win_vm,
                "libvirt_uri": libvirt_uri,
                "script": ps_script,
                "via_ssh": linux_host,
                "guest_json": guest_json,
            }
        plan["import_cmd"] = build_import_command(local_json, profile, args.baseline)
    else:
        raise RemotePerfError(f"unknown_target: {target}")
    return plan


def default_runner(command, *, cwd=ROOT, timeout=3600):
    result = subprocess.run(command, cwd=str(cwd), capture_output=True, text=True, timeout=timeout)
    return result.returncode, result.stdout, result.stderr


def _invoke_qga(
    domain,
    payload,
    *,
    via_ssh=None,
    libvirt_uri=DEFAULT_LIBVIRT_URI,
    runner=default_runner,
    timeout=60,
):
    cmd = ["virsh", "--connect", libvirt_uri, "qemu-agent-command", domain, payload]
    if via_ssh:
        cmd = ["ssh", via_ssh, _shell_join(cmd)]
    code, out, err = runner(cmd, timeout=timeout)
    if code != 0:
        raise RemotePerfError(f"qga_command_failed: {err.strip() or out.strip()}")
    try:
        return json.loads(out)
    except json.JSONDecodeError as exc:
        raise RemotePerfError(f"qga_invalid_json: {exc}") from exc


def execute_qga_command(
    domain,
    powershell_script,
    *,
    via_ssh=None,
    libvirt_uri=DEFAULT_LIBVIRT_URI,
    runner=default_runner,
    poll_interval=2.0,
    timeout=1800.0,
):
    started = _invoke_qga(
        domain,
        build_qga_exec_payload(powershell_script),
        via_ssh=via_ssh,
        libvirt_uri=libvirt_uri,
        runner=runner,
    )
    pid = started.get("return", {}).get("pid")
    if pid is None:
        raise RemotePerfError("qga_missing_pid")
    deadline = time.monotonic() + timeout
    while True:
        status = _invoke_qga(
            domain,
            build_qga_status_payload(pid),
            via_ssh=via_ssh,
            libvirt_uri=libvirt_uri,
            runner=runner,
        ).get("return", {})
        if status.get("exited"):
            exitcode = status.get("exitcode", 1)
            out_data = base64.b64decode(status["out-data"]).decode("utf-8", errors="replace") if "out-data" in status else ""
            err_data = base64.b64decode(status["err-data"]).decode("utf-8", errors="replace") if "err-data" in status else ""
            if exitcode != 0:
                raise RemotePerfError(f"windows_vm_exit_{exitcode}: {(err_data or out_data).strip()}")
            return out_data, err_data
        if time.monotonic() >= deadline:
            raise RemotePerfError("qga_timeout")
        time.sleep(poll_interval)


def read_qga_file(
    domain,
    guest_path,
    *,
    via_ssh=None,
    libvirt_uri=DEFAULT_LIBVIRT_URI,
    runner=default_runner,
    chunk_size=65536,
):
    opened = _invoke_qga(
        domain,
        build_qga_file_open_payload(guest_path, "rb"),
        via_ssh=via_ssh,
        libvirt_uri=libvirt_uri,
        runner=runner,
    )
    handle = opened.get("return")
    if handle is None or isinstance(handle, bool) or not isinstance(handle, int):
        raise RemotePerfError("qga_missing_file_handle")
    chunks = []
    failed = False
    try:
        while True:
            resp = _invoke_qga(
                domain,
                build_qga_file_read_payload(handle, chunk_size),
                via_ssh=via_ssh,
                libvirt_uri=libvirt_uri,
                runner=runner,
            )
            data = resp.get("return")
            if not isinstance(data, dict):
                raise RemotePerfError("qga_invalid_file_read")
            buf_b64 = data.get("buf-b64", "")
            if buf_b64:
                try:
                    chunks.append(base64.b64decode(buf_b64))
                except ValueError as exc:
                    raise RemotePerfError(f"qga_invalid_base64: {exc}") from exc
            if data.get("eof") or (not buf_b64 and data.get("count", 0) == 0):
                break
        return b"".join(chunks)
    except BaseException:
        failed = True
        raise
    finally:
        try:
            _invoke_qga(
                domain,
                build_qga_file_close_payload(handle),
                via_ssh=via_ssh,
                libvirt_uri=libvirt_uri,
                runner=runner,
            )
        except RemotePerfError:
            if not failed:
                raise


def summarize_report(report_data):
    if not isinstance(report_data, dict) or not report_data:
        return "-", "-"
    scenes = [scene for scene in bench.PERF_SCENES if scene in report_data]
    extra = [scene for scene in report_data if scene not in scenes]
    ordered = scenes + extra
    highlights = []
    for scene in ordered:
        record = report_data.get(scene)
        rounds = record.get("rounds") if isinstance(record, dict) else None
        if not rounds:
            continue
        def med(metric):
            vals = [
                r["values"][metric]
                for r in rounds
                if isinstance(r, dict) and isinstance(r.get("values"), dict) and metric in r["values"]
            ]
            return statistics.median(vals) if vals else None
        if scene == "package":
            mb = med("Installer MB")
            if mb is not None:
                highlights.append(f"pkg={mb:.1f}MB")
        elif scene == "startup":
            ms = med("Window ms")
            if ms is not None:
                highlights.append(f"start={ms:.1f}ms")
        elif scene in ("idle", "1080p", "4k"):
            cpu = med("CPU %")
            mem = med("Memory MB")
            if cpu is not None and mem is not None:
                highlights.append(f"{scene}={cpu:.1f}%/{mem:.1f}MB")
        elif scene == "opening":
            ms = med("Media to frame ms")
            if ms is not None:
                highlights.append(f"open={ms:.1f}ms")
    return ",".join(ordered), (", ".join(highlights) if highlights else "-")


def format_summary_table(rows):
    headers = ("Target", "Profile", "Transport", "Status", "Scenes", "Highlights")
    table = [headers] + [
        (
            str(row.get("target", "-")),
            str(row.get("profile", "-")),
            str(row.get("transport", "-")),
            str(row.get("status", "-")),
            str(row.get("scenes", "-")),
            str(row.get("highlights", "-")),
        )
        for row in rows
    ]
    widths = [max(len(entry[col]) for entry in table) for col in range(len(headers))]
    lines = []
    for idx, entry in enumerate(table):
        lines.append("  ".join(entry[col].ljust(widths[col]) for col in range(len(headers))).rstrip())
        if idx == 0:
            lines.append("  ".join("-" * width for width in widths))
    return "\n".join(lines)


def run_orchestrator(
    args,
    *,
    runner=default_runner,
    qga_runner=execute_qga_command,
    qga_file_reader=read_qga_file,
    host_os=None,
    env=None,
    root=ROOT,
):
    host = detect_host_os() if host_os is None else host_os
    targets = parse_targets(args.targets, host)
    if args.profile and len(targets) > 1:
        raise RemotePerfError("profile_requires_single_target")
    results = []
    failed = False
    for target in targets:
        plan = build_target_plan(target, args, host_os=host, env=env, root=root)
        if args.dry_run:
            print(f"[{target}] profile={plan['profile']} transport={plan['transport']}")
            for step in plan["steps"]:
                print(f"  run: {_shell_join(step)}")
            if plan["qga"] is not None:
                qga = plan["qga"]
                via = f" via ssh:{qga['via_ssh']}" if qga["via_ssh"] else ""
                print(f"  fetch: qga-file-read {qga['domain']}:{qga['guest_json']}{via}")
            elif plan["fetch_cmd"]:
                print(f"  fetch: {_shell_join(plan['fetch_cmd'])} > {plan['local_json']}")
            if plan["import_cmd"]:
                print(f"  import: {_shell_join(plan['import_cmd'])}")
            if plan["baseline_cmd"]:
                print(f"  baseline: {_shell_join(plan['baseline_cmd'])}")
            results.append({
                "target": target,
                "profile": plan["profile"],
                "transport": plan["transport"],
                "status": "dry-run",
                "scenes": args.only or "all",
                "highlights": "planned",
            })
            continue
        try:
            if plan["qga"] is not None:
                qga = plan["qga"]
                qga_runner(
                    qga["domain"],
                    qga["script"],
                    via_ssh=qga["via_ssh"],
                    libvirt_uri=qga["libvirt_uri"],
                    runner=runner,
                )
                raw_json = qga_file_reader(
                    qga["domain"],
                    qga["guest_json"],
                    via_ssh=qga["via_ssh"],
                    libvirt_uri=qga["libvirt_uri"],
                    runner=runner,
                )
                report_text = raw_json.decode("utf-8")
                report_data = json.loads(report_text)
                with tempfile.TemporaryDirectory(prefix="giligili-perf-win-") as tmp_dir:
                    temp_json = Path(tmp_dir) / f"{plan['profile']}.json"
                    temp_json.write_text(report_text, encoding="utf-8")
                    import_cmd = build_import_command(temp_json, plan["profile"], args.baseline)
                    code, out, err = runner(import_cmd, cwd=root, timeout=300)
                    if code != 0:
                        raise RemotePerfError(f"import_failed: {(err or out).strip()}")
            else:
                for step in plan["steps"]:
                    code, out, err = runner(step, cwd=root, timeout=3600)
                    if code != 0:
                        raise RemotePerfError(f"step_failed: {(err or out).strip()}")
                if plan["fetch_cmd"]:
                    code, out, err = runner(plan["fetch_cmd"], cwd=root, timeout=120)
                    if code != 0:
                        raise RemotePerfError(f"fetch_failed: {err.strip()}")
                    report_data = json.loads(out)
                    bench.write_perf_report(report_data, plan["local_json"])
                else:
                    report_data = json.loads(Path(plan["local_json"]).read_text(encoding="utf-8"))
                if plan["import_cmd"]:
                    code, out, err = runner(plan["import_cmd"], cwd=root, timeout=300)
                    if code != 0:
                        raise RemotePerfError(f"import_failed: {(err or out).strip()}")
            if plan["baseline_cmd"]:
                code, out, err = runner(plan["baseline_cmd"], cwd=root, timeout=300)
                if code != 0:
                    raise RemotePerfError(f"baseline_failed: {(err or out).strip()}")
            scenes_str, highlights = summarize_report(report_data)
            results.append({
                "target": target,
                "profile": plan["profile"],
                "transport": plan["transport"],
                "status": "ok",
                "scenes": scenes_str,
                "highlights": highlights,
            })
        except (RemotePerfError, bench.BenchError, OSError, ValueError, json.JSONDecodeError) as exc:
            failed = True
            results.append({
                "target": target,
                "profile": plan["profile"],
                "transport": plan["transport"],
                "status": "error",
                "scenes": "-",
                "highlights": str(exc),
            })
    print()
    print(format_summary_table(results))
    return 1 if failed else 0


def parse_args(argv=None, *, env=None):
    source = os.environ if env is None else env
    parser = argparse.ArgumentParser()
    parser.add_argument("--targets", help="Comma-separated targets or 'all'")
    parser.add_argument("--only")
    parser.add_argument("--runs", type=int)
    parser.add_argument("--baseline", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--profile")
    parser.add_argument("--engine", choices=["exo", "mpv"], default="exo")
    parser.add_argument("--apk")
    parser.add_argument("--max-thermal", type=int, default=0)
    parser.add_argument("--android-serial", default=source.get("GILIGILI_PERF_ANDROID_SERIAL") or None)
    parser.add_argument("--android-device", default=source.get("GILIGILI_PERF_ANDROID_DEVICE") or None)
    parser.add_argument("--android-profile", default=source.get("GILIGILI_PERF_ANDROID_PROFILE") or None)
    parser.add_argument("--ssh-host", default=source.get("GILIGILI_PERF_MAC_HOST") or None)
    parser.add_argument("--ssh-repo", default=source.get("GILIGILI_PERF_MAC_REPO") or None)
    parser.add_argument("--linux-host", default=source.get("GILIGILI_PERF_LINUX_HOST") or None)
    parser.add_argument("--linux-repo", default=source.get("GILIGILI_PERF_LINUX_REPO") or None)
    parser.add_argument("--win-vm", default=source.get("GILIGILI_PERF_WIN_VM") or None)
    parser.add_argument("--win-repo", default=source.get("GILIGILI_PERF_WIN_REPO") or None)
    parser.add_argument("--win-user", default=source.get("GILIGILI_PERF_WIN_USER") or None)
    parser.add_argument(
        "--libvirt-uri",
        default=source.get("GILIGILI_PERF_LIBVIRT_URI") or DEFAULT_LIBVIRT_URI,
    )
    parser.add_argument("--remote-env", action="append", default=[], metavar="KEY=VAL")
    parser.add_argument("--host-os", choices=["linux", "macos"])
    args = parser.parse_args(argv)
    if args.only is not None:
        bench.parse_perf_scenes(args.only)
    if args.runs is not None and not 1 <= args.runs <= 1000:
        raise RemotePerfError("invalid_runs")
    if not 0 <= args.max_thermal <= 6:
        raise RemotePerfError("invalid_thermal_gate")
    if args.profile is not None and not bench.PROFILE_RE.fullmatch(args.profile):
        raise RemotePerfError("invalid_profile_name")
    if args.android_profile is not None and not bench.PROFILE_RE.fullmatch(args.android_profile):
        raise RemotePerfError("invalid_android_profile")
    if args.win_user is not None:
        if not args.win_user.strip() or "\r" in args.win_user or "\n" in args.win_user or "\0" in args.win_user:
            raise RemotePerfError("invalid_win_user")
        args.win_user = args.win_user.strip()
    if not args.libvirt_uri.strip() or "\r" in args.libvirt_uri or "\n" in args.libvirt_uri or "\0" in args.libvirt_uri:
        raise RemotePerfError("invalid_libvirt_uri")
    args.remote_env_pairs = parse_remote_env(args.remote_env)
    return args


def main(argv=None):
    try:
        args = parse_args(argv)
        return run_orchestrator(args, host_os=args.host_os)
    except KeyboardInterrupt:
        print("Remote perf orchestration interrupted.", file=sys.stderr)
        return 130
    except (RemotePerfError, bench.BenchError, OSError, ValueError) as exc:
        print(f"Remote perf orchestration failed: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
