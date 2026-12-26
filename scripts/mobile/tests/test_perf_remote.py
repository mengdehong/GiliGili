import base64
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
try:
    import perf_remote
finally:
    sys.path.pop(0)


class PerfRemoteTests(unittest.TestCase):
    def test_parse_targets_and_profiles(self):
        self.assertEqual(perf_remote.parse_targets("all", "linux"), list(perf_remote.ALL_TARGETS))
        self.assertEqual(perf_remote.parse_targets(None, "linux"), ["linux-weston"])
        self.assertEqual(perf_remote.parse_targets(None, "macos"), ["macos-ssh"])
        self.assertEqual(
            perf_remote.parse_targets("macos-ssh,windows-vm,macos-ssh", "linux"),
            ["macos-ssh", "windows-vm"],
        )
        with self.assertRaises(perf_remote.RemotePerfError):
            perf_remote.parse_targets("unknown-host", "linux")

        self.assertEqual(
            perf_remote.default_profile_for_target("linux-local", env={"WAYLAND_DISPLAY": "wayland-0"}),
            "linux-x86_64-wayland",
        )
        self.assertEqual(
            perf_remote.default_profile_for_target("linux-local", env={"DISPLAY": ":0"}),
            "linux-x86_64-x11",
        )
        self.assertEqual(perf_remote.default_profile_for_target("linux-weston", env={}), "linux-x86_64-weston")
        self.assertEqual(perf_remote.default_profile_for_target("macos-ssh"), "macos-aarch64-native")
        self.assertEqual(perf_remote.default_profile_for_target("windows-vm"), "windows-x86_64-vm")
        self.assertEqual(perf_remote.default_profile_for_target("android", engine="mpv"), "android-mpv")
        self.assertEqual(
            perf_remote.default_profile_for_target("android", engine="exo", android_serial="emulator-5588"),
            "android-emulator-5588-exo",
        )
        self.assertEqual(
            perf_remote.default_profile_for_target("android", engine="mpv", android_device="phone"),
            "android-phone-mpv",
        )
        self.assertEqual(
            perf_remote.default_profile_for_target("android", engine="exo", android_profile="android-custom-exo"),
            "android-custom-exo",
        )
        self.assertEqual(perf_remote.default_profile_for_target("tvos-sim"), "tvos-sim")
        self.assertEqual(perf_remote.default_profile_for_target("ios-sim"), "ios-sim")

    def test_requires_explicit_remote_configuration_without_personal_defaults(self):
        bare_args = perf_remote.parse_args(["--dry-run"], env={})
        for target, host_os in (
            ("macos-ssh", "linux"),
            ("tvos-sim", "linux"),
            ("ios-sim", "linux"),
            ("windows-vm", "linux"),
            ("android", "linux"),
            ("linux-weston", "macos"),
            ("windows-vm", "macos"),
        ):
            with self.subTest(target=target, host_os=host_os):
                with self.assertRaises(perf_remote.RemotePerfError):
                    perf_remote.build_target_plan(target, bare_args, host_os=host_os, env={})

        mac_local = perf_remote.build_target_plan("macos-ssh", bare_args, host_os="macos", env={})
        self.assertEqual(mac_local["transport"], "local")
        tvos_local = perf_remote.build_target_plan("tvos-sim", bare_args, host_os="macos", env={})
        self.assertEqual(tvos_local["transport"], "local")
        linux_local = perf_remote.build_target_plan("linux-weston", bare_args, host_os="linux", env={})
        self.assertEqual(linux_local["transport"], "local")

        with self.assertRaises(perf_remote.RemotePerfError):
            perf_remote.build_target_plan(
                "android",
                perf_remote.parse_args(["--android-serial", "emulator-5588", "--android-device", "phone"], env={}),
                host_os="linux",
                env={},
            )

    def test_plan_construction_linux_and_macos_hosts_with_env_and_cli(self):
        env_cfg = {
            "GILIGILI_PERF_MAC_HOST": "build-mac.example",
            "GILIGILI_PERF_MAC_REPO": "~/src/giligili",
            "GILIGILI_PERF_LINUX_HOST": "build-linux.example",
            "GILIGILI_PERF_LINUX_REPO": "/srv/giligili",
            "GILIGILI_PERF_WIN_VM": "windows-test-vm",
            "GILIGILI_PERF_WIN_REPO": r"D:\work\giligili",
            "GILIGILI_PERF_ANDROID_SERIAL": "emulator-5588",
        }
        args = perf_remote.parse_args(
            [
                "--targets", "all",
                "--only", "startup",
                "--runs", "2",
                "--baseline",
                "--dry-run",
                "--remote-env", "CARGO_PROFILE_DIST_LTO=thin",
                "--remote-env", "CUSTOM_FLAG=hello world",
            ],
            env=env_cfg,
        )

        linux_mac_plan = perf_remote.build_target_plan("macos-ssh", args, host_os="linux", env={})
        self.assertEqual(linux_mac_plan["transport"], "ssh:build-mac.example")
        self.assertEqual(linux_mac_plan["steps"][0][0:2], ["ssh", "build-mac.example"])
        self.assertIn('"$HOME"/src/giligili', linux_mac_plan["steps"][0][2])
        self.assertIn("env CARGO_PROFILE_DIST_LTO=thin 'CUSTOM_FLAG=hello world'", linux_mac_plan["steps"][0][2])
        self.assertEqual(linux_mac_plan["import_cmd"][-1], "--update-baseline")

        linux_win_plan = perf_remote.build_target_plan("windows-vm", args, host_os="linux", env={})
        self.assertEqual(linux_win_plan["transport"], "qga:windows-test-vm")
        self.assertEqual(
            linux_win_plan["steps"][0][:5],
            ["virsh", "--connect", "qemu:///system", "qemu-agent-command", "windows-test-vm"],
        )
        self.assertIn("guest-exec", linux_win_plan["steps"][0][5])
        self.assertEqual(
            linux_win_plan["qga"]["guest_json"],
            r"D:\work\giligili\outputs\perf\latest\windows-x86_64-vm.json",
        )
        self.assertIsNone(linux_win_plan["fetch_cmd"])

        mac_win_plan = perf_remote.build_target_plan("windows-vm", args, host_os="macos", env={})
        self.assertEqual(mac_win_plan["transport"], "ssh:build-linux.example+qga:windows-test-vm")
        self.assertEqual(mac_win_plan["steps"][0][:2], ["ssh", "build-linux.example"])
        self.assertEqual(mac_win_plan["qga"]["via_ssh"], "build-linux.example")
        self.assertIsNone(mac_win_plan["fetch_cmd"])

        linux_android_plan = perf_remote.build_target_plan("android", args, host_os="linux", env={})
        self.assertEqual(linux_android_plan["transport"], "local")
        self.assertEqual(
            linux_android_plan["steps"][0][:5],
            ["python3", "scripts/mobile/bench.py", "perf", "--serial", "emulator-5588"],
        )
        self.assertEqual(linux_android_plan["import_cmd"][:4], ["cargo", "xtask", "perf", "import"])

        device_args = perf_remote.parse_args(
            ["--targets", "android", "--android-device=--phone", "--android-profile", "android-phone-exo"],
            env={},
        )
        device_plan = perf_remote.build_target_plan("android", device_args, host_os="linux", env={})
        self.assertEqual(device_plan["steps"][0][:4], ["python3", "scripts/mobile/bench.py", "perf", "--phone"])
        self.assertEqual(device_plan["profile"], "android-phone-exo")

        plain_device_args = perf_remote.parse_args(
            ["--targets", "android", "--android-device", "phone"],
            env={},
        )
        plain_device_plan = perf_remote.build_target_plan("android", plain_device_args, host_os="linux", env={})
        self.assertEqual(plain_device_plan["steps"][0][:4], ["python3", "scripts/mobile/bench.py", "perf", "--phone"])
        self.assertEqual(plain_device_plan["profile"], "android-phone-exo")

        mac_tvos_plan = perf_remote.build_target_plan("tvos-sim", args, host_os="macos", env={})
        self.assertEqual(mac_tvos_plan["transport"], "local")
        self.assertEqual(mac_tvos_plan["steps"][0][:4], ["python3", "scripts/mobile/apple_bench.py", "--platform", "tvos"])

    def test_qga_execution_polls_and_decodes(self):
        responses = iter([
            (0, json.dumps({"return": {"pid": 4242}}), ""),
            (0, json.dumps({"return": {"exited": False}}), ""),
            (0, json.dumps({
                "return": {
                    "exited": True,
                    "exitcode": 0,
                    "out-data": base64.b64encode(b"done\n").decode("ascii"),
                }
            }), ""),
        ])
        seen = []

        def fake_runner(cmd, *, timeout=60):
            seen.append(cmd)
            return next(responses)

        with patch.object(perf_remote.time, "sleep"):
            out, err = perf_remote.execute_qga_command(
                "windows-test-vm", "Write-Output ok", runner=fake_runner, poll_interval=0.01
            )
        self.assertEqual(out, "done\n")
        self.assertEqual(err, "")
        self.assertEqual(len(seen), 3)
        exec_payload = json.loads(seen[0][-1])
        self.assertEqual(exec_payload["execute"], "guest-exec")
        args_list = exec_payload["arguments"]["arg"]
        self.assertIn("-EncodedCommand", args_list)
        decoded = base64.b64decode(args_list[args_list.index("-EncodedCommand") + 1]).decode("utf-16-le")
        self.assertEqual(decoded, "Write-Output ok")
        self.assertIn("guest-exec-status", seen[1][-1])

    def test_windows_vm_powershell_autodetects_user_and_uses_generic_env(self):
        auto_script = perf_remote.build_windows_vm_powershell(
            r"D:\work\GiliGili",
            "windows-x86_64-vm",
            only="startup,idle",
            runs=1,
            remote_env=[("CARGO_PROFILE_DIST_LTO", "thin"), ("CUSTOM_PATH", r"E:\tools")],
            timeout=900,
        )
        for token in (
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8",
            "$OutputEncoding = [System.Text.Encoding]::UTF8",
            "(Get-CimInstance Win32_ComputerSystem).UserName",
            "GetEnvironmentVariable('Path', $scope)",
            "Join-Path $env:USERPROFILE '.cargo\\bin'",
            "[System.Environment]::SetEnvironmentVariable('CARGO_PROFILE_DIST_LTO', 'thin', 'Process')",
            "[System.Environment]::SetEnvironmentVariable('CUSTOM_PATH', 'E:\\tools', 'Process')",
            "--profile 'windows-x86_64-vm'",
            "--only 'startup,idle'",
            "--runs 1",
            "New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive",
            "Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Principal $principal",
            "Start-ScheduledTask -TaskName $taskName",
            "Unregister-ScheduledTask -TaskName $taskName -Confirm:$false",
            "Remove-Item -Force -ErrorAction SilentlyContinue $runnerScript, $logFile, $exitFile",
            "finally {",
        ):
            self.assertIn(token, auto_script)
        for forbidden in ("msys64", "GPUI_FXC_PATH", "Copy-Item", "Z:"):
            self.assertNotIn(forbidden, auto_script)

        plain_script = perf_remote.build_windows_vm_powershell(
            r"D:\work\GiliGili",
            "windows-x86_64-vm",
            win_user="alice",
        )
        self.assertIn("$user = 'alice'", plain_script)
        self.assertNotIn("Win32_ComputerSystem", plain_script)
        self.assertNotIn("CARGO_PROFILE_DIST_LTO", plain_script)

        args = perf_remote.parse_args(["--targets", "windows-vm", "--win-user", "tester", "--dry-run"], env={})
        self.assertEqual(args.win_user, "tester")
        with self.assertRaises(perf_remote.RemotePerfError):
            perf_remote.parse_args(["--targets", "windows-vm", "--win-user", "bad\nuser"], env={})
        with self.assertRaises(perf_remote.RemotePerfError):
            perf_remote.parse_args(["--remote-env", "NO_EQUALS"], env={})
        with self.assertRaises(perf_remote.RemotePerfError):
            perf_remote.parse_args(["--remote-env", "1BAD=value"], env={})

    def test_read_qga_file_multi_chunk_and_close_on_error(self):
        part1 = b'{"startup":{"rounds":'
        part2 = b'[{"values":{"Window ms":111.5}}]}}'
        responses = iter([
            (0, json.dumps({"return": 77}), ""),
            (0, json.dumps({"return": {"count": len(part1), "buf-b64": base64.b64encode(part1).decode("ascii"), "eof": False}}), ""),
            (0, json.dumps({"return": {"count": len(part2), "buf-b64": base64.b64encode(part2).decode("ascii"), "eof": True}}), ""),
            (0, json.dumps({"return": {}}), ""),
        ])
        seen = []

        def fake_runner(cmd, *, timeout=60):
            seen.append(cmd)
            return next(responses)

        data = perf_remote.read_qga_file(
            "windows-test-vm",
            r"D:\work\GiliGili\outputs\perf\latest\windows-x86_64-vm.json",
            runner=fake_runner,
            chunk_size=32,
        )
        self.assertEqual(data, part1 + part2)
        ops = [json.loads(cmd[-1])["execute"] for cmd in seen]
        self.assertEqual(ops, ["guest-file-open", "guest-file-read", "guest-file-read", "guest-file-close"])
        self.assertEqual(json.loads(seen[3][-1])["arguments"]["handle"], 77)

        err_responses = iter([
            (0, json.dumps({"return": 88}), ""),
            (1, "", "read io error"),
            (0, json.dumps({"return": {}}), ""),
        ])
        err_seen = []

        def failing_runner(cmd, *, timeout=60):
            err_seen.append(cmd)
            return next(err_responses)

        with self.assertRaises(perf_remote.RemotePerfError):
            perf_remote.read_qga_file(
                "windows-test-vm", r"C:\missing.json", via_ssh="linux-host.example", runner=failing_runner
            )
        self.assertEqual(len(err_seen), 3)
        self.assertEqual(err_seen[0][:2], ["ssh", "linux-host.example"])
        self.assertIn("guest-file-open", err_seen[0][2])
        self.assertIn("guest-file-read", err_seen[1][2])
        self.assertIn("guest-file-close", err_seen[2][2])
        self.assertIn('"handle":88', err_seen[2][2])

    def test_orchestrator_windows_vm_qga_file_transfer_and_temp_import(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sample_json = {
                "startup": {
                    "version": "0.1.24",
                    "commit": "abc",
                    "time": "2026-12-26-100000",
                    "conditions": {"target": "windows-vm"},
                    "rounds": [{"values": {"Window ms": 109.25}}],
                }
            }
            payload_bytes = json.dumps(sample_json).encode("utf-8")
            observed_import_paths = []

            def fake_qga_runner(domain, script, *, via_ssh=None, libvirt_uri=None, runner=None):
                self.assertEqual(domain, "windows-test-vm")
                self.assertIsNone(via_ssh)
                self.assertEqual(libvirt_uri, "qemu:///system")
                self.assertIn("Register-ScheduledTask", script)
                return "ok", ""

            def fake_qga_reader(domain, guest_path, *, via_ssh=None, libvirt_uri=None, runner=None):
                self.assertEqual(domain, "windows-test-vm")
                self.assertEqual(libvirt_uri, "qemu:///system")
                self.assertTrue(guest_path.endswith(r"\outputs\perf\latest\windows-x86_64-vm.json"))
                return payload_bytes

            def fake_runner(cmd, *, cwd=root, timeout=3600):
                self.assertEqual(cmd[:4], ["cargo", "xtask", "perf", "import"])
                temp_path = Path(cmd[4])
                self.assertTrue(temp_path.is_file())
                self.assertEqual(json.loads(temp_path.read_text(encoding="utf-8")), sample_json)
                observed_import_paths.append(temp_path)
                return 0, "imported\n", ""

            args = perf_remote.parse_args(
                [
                    "--targets", "windows-vm",
                    "--win-vm", "windows-test-vm",
                    "--win-repo", r"D:\work\GiliGili",
                    "--only", "startup",
                    "--runs", "1",
                ],
                env={},
            )
            buf = io.StringIO()
            with patch.object(sys, "stdout", buf):
                rc = perf_remote.run_orchestrator(
                    args,
                    runner=fake_runner,
                    qga_runner=fake_qga_runner,
                    qga_file_reader=fake_qga_reader,
                    host_os="linux",
                    root=root,
                )
            self.assertEqual(rc, 0)
            self.assertEqual(len(observed_import_paths), 1)
            self.assertFalse(observed_import_paths[0].exists())
            self.assertIn("start=109.2ms", buf.getvalue())

    def test_summarize_report_and_format_table(self):
        report = {
            "package": {"rounds": [{"values": {"Installer MB": 21.8}}]},
            "startup": {"rounds": [{"values": {"Window ms": 140.0}}, {"values": {"Window ms": 160.0}}]},
            "idle": {"rounds": [{"values": {"CPU %": 0.4, "Memory MB": 110.2}}]},
            "opening": {"rounds": [{"values": {"Media to frame ms": 62.5}}]},
        }
        scenes, highlights = perf_remote.summarize_report(report)
        self.assertEqual(scenes, "package,startup,idle,opening")
        self.assertIn("pkg=21.8MB", highlights)
        self.assertIn("start=150.0ms", highlights)
        self.assertIn("idle=0.4%/110.2MB", highlights)
        self.assertIn("open=62.5ms", highlights)
        table = perf_remote.format_summary_table([{
            "target": "android",
            "profile": "android-emulator-5588-exo",
            "transport": "local",
            "status": "ok",
            "scenes": scenes,
            "highlights": highlights,
        }])
        self.assertIn("Target", table)
        self.assertIn("android-emulator-5588-exo", table)
        self.assertIn("start=150.0ms", table)

    def test_dry_run_orchestrator_and_cli(self):
        args = perf_remote.parse_args(
            [
                "--targets", "linux-weston,macos-ssh,windows-vm,android,tvos-sim,ios-sim",
                "--ssh-host", "mac-ci.example",
                "--ssh-repo", "/Users/ci/GiliGili",
                "--win-vm", "win-ci",
                "--win-repo", r"C:\work\GiliGili",
                "--android-serial", "emulator-5588",
                "--only", "startup",
                "--runs", "1",
                "--dry-run",
                "--host-os", "linux",
            ],
            env={},
        )
        buf = io.StringIO()
        with patch.object(sys, "stdout", buf):
            rc = perf_remote.run_orchestrator(args, host_os="linux")
        self.assertEqual(rc, 0)
        text = buf.getvalue()
        for token in (
            "linux-weston",
            "macos-aarch64-native",
            "windows-x86_64-vm",
            "qga-file-read win-ci:",
            "android-emulator-5588-exo",
            "tvos-sim",
            "ios-sim",
            "dry-run",
        ):
            self.assertIn(token, text)

        clean_env = {k: v for k, v in os.environ.items() if not k.startswith("GILIGILI_PERF_")}
        proc = subprocess.run(
            [
                sys.executable, str(SCRIPTS / "perf_remote.py"),
                "--targets", "all",
                "--ssh-host", "mac-ci.example",
                "--ssh-repo", "/Users/ci/GiliGili",
                "--win-vm", "win-ci",
                "--win-repo", r"C:\work\GiliGili",
                "--android-serial", "emulator-5588",
                "--dry-run",
                "--only", "startup",
                "--host-os", "linux",
            ],
            env=clean_env,
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("windows-x86_64-vm", proc.stdout)
        self.assertIn("android-emulator-5588-exo", proc.stdout)

    def test_orchestrator_imports_collected_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sample_json = {
                "startup": {
                    "version": "0.1.24",
                    "commit": "abc",
                    "time": "2026-12-26-100000",
                    "conditions": {"target": "GiliGiliPhone"},
                    "rounds": [{"values": {"Window ms": 128.0}}],
                }
            }
            called = []

            def fake_runner(cmd, *, cwd=root, timeout=3600):
                called.append(cmd)
                if cmd[:5] == ["python3", "scripts/mobile/bench.py", "perf", "--serial", "emulator-5588"]:
                    out_idx = cmd.index("--out") + 1
                    target = root / cmd[out_idx]
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_text(json.dumps(sample_json), encoding="utf-8")
                    return 0, "", ""
                if cmd[:4] == ["cargo", "xtask", "perf", "import"]:
                    return 0, "imported\n", ""
                return 0, "", ""

            args = perf_remote.parse_args(
                [
                    "--targets", "android",
                    "--android-serial", "emulator-5588",
                    "--only", "startup",
                    "--runs", "1",
                    "--baseline",
                ],
                env={},
            )
            buf = io.StringIO()
            with patch.object(sys, "stdout", buf):
                rc = perf_remote.run_orchestrator(args, runner=fake_runner, host_os="linux", root=root)
            self.assertEqual(rc, 0)
            self.assertEqual(len(called), 2)
            self.assertEqual(called[1][:4], ["cargo", "xtask", "perf", "import"])
            self.assertIn("--update-baseline", called[1])
            self.assertIn("start=128.0ms", buf.getvalue())


if __name__ == "__main__":
    unittest.main()
