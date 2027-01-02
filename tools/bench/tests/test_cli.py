import io
import unittest
from contextlib import redirect_stderr
from pathlib import Path

from tools.bench.cli import build_parser, parse_args
from tools.bench.core import TargetName
from tools.bench.report.perf import Scene, Special


class CliTests(unittest.TestCase):
    def cases(self, platform, valid, invalid):
        for line in valid:
            with self.subTest(platform=platform, line=line):
                parse_args(line.split(), platform)
        for line in invalid:
            with (
                self.subTest(platform=platform, line=line),
                redirect_stderr(io.StringIO()),
                self.assertRaises(SystemExit) as error,
            ):
                parse_args(line.split(), platform)
            self.assertEqual(error.exception.code, 2)

    def test_all(self):
        valid = [
            "perf --only startup,idle --runs 1 --display weston",
            "perf ios --variant debug --only startup,idle",
            "perf android --ace3 --engine mpv --only startup --runs 2 --profile android-ace3-mpv --max-thermal 1",
            "perf remote --targets tvos-sim,ios-sim --dry-run",
            "perf import report.json --profile android-device-exo --update-baseline",
            "android monitor --ace3 --duration 86400",
            "android startup --serial emulator-5588 --kind warm --warm-mode resume",
            "android trace analyze --input trace.pftrace --window 0.2",
            "compare --profile tvos-sim candidate.json",
            "showcase android run --ace3 --runs 3 --codec avc --package giligili=app.apk --package bilibili=bili.apk",
            "diagnostics doctor",
        ]
        invalid = [
            "perf --runs 0",
            "perf --display invalid",
            "perf --suite unknown",
            "perf --suite extended --only switch",
            "perf --suite core --only startup",
            "perf --suite extended baseline",
            "perf import report.json",
            "perf --only startup baseline",
            "perf android --ace3 --only unknown",
            "perf android --ace3 --profile ../escape",
            "perf android --ace3 --max-thermal 7",
            "android sample --ace3 --profile android-ace3-mpv",
            "android sample --ace3 --duration NaN",
            "android sample --ace3 --interval 0",
            "showcase android run --ace3 --runs 0",
            "showcase android run --ace3 --package chrome=c.apk",
            "showcase android online-1080p --ace3",
            "compare --profile tvos-sim a.json b.json",
        ]
        for system in ("linux", "macos", "windows"):
            self.cases(system, valid, invalid)

    def test_linux(self):
        valid = [
            "showcase run --binary /usr/bin/giligili --runs 3 --display weston --package GiliGili.AppImage",
            "showcase stress --bvid BV1R1e4zKEh1 --display weston",
        ]
        invalid = [
            "showcase run --runs 0",
            "showcase home --seconds 0",
            "showcase online-1080p",
            "showcase stress",
        ]
        self.cases("linux", valid, invalid)

    def test_macos(self):
        valid = [
            "showcase run --runs 3 --package giligili=GiliGili.dmg --guided",
            "showcase stress --bvid BV1GJ411x7h7 --dense-danmaku",
        ]
        invalid = [
            "showcase run --runs 0",
            "showcase run --all --baseline data.json",
            "showcase run --package unknown=a.dmg",
            "showcase cold-start --warmup-runs 1",
            "showcase home --seconds 0",
            "showcase online-1080p",
            "showcase online-1080p --bvid BV1GJ411x7h7 --dense-danmaku",
            "showcase stress --bvid BV1GJ411x7h7 --xctrace metal",
        ]
        self.cases("macos", valid, invalid)

    def test_macos_targets_and_diagnostics(self):
        self.assertEqual(
            parse_args(["showcase", "run"], "macos").targets, [TargetName.Giligili]
        )
        self.assertEqual(
            parse_args(["showcase", "run", "--all"], "macos").targets,
            ["giligili", "bilibili", "piliplus", "chrome"],
        )
        parser = build_parser("macos")
        commands = next(
            action.choices for action in parser._actions if action.dest == "command"
        )
        self.assertEqual(
            list(
                next(
                    action.choices
                    for action in commands["diagnostics"]._actions
                    if action.dest == "action"
                )
            ),
            ["doctor", "displays"],
        )
        self.assertEqual(
            parse_args(["perf", "special"], "macos").only, list(Special)[:4]
        )

    def test_aliases_and_duplicates(self):
        self.assertEqual(
            parse_args(["android", "inspect", "--ace3"]).android_action, "inspect"
        )
        self.assertEqual(
            parse_args(
                ["showcase", "4k", "--bvid", "BV1GJ411x7h7"], "linux"
            ).showcase_command,
            "4k",
        )
        self.cases(
            "linux",
            [],
            [
                "perf --runs 1 --runs 2",
                "perf --profile a --profile=b",
                "android sample --ace3 --ace3",
            ],
        )

    def test_contracts(self):
        args = parse_args(
            [
                "android",
                "trace",
                "--offset",
                "3",
                "analyze",
                "--input",
                "x",
                "--window",
                ".5",
            ]
        )
        self.assertEqual(
            (
                args.android_action,
                args.trace_action,
                args.offset,
                args.input,
                args.window,
            ),
            ("trace", "analyze", 3, Path("x"), 0.5),
        )
        args = parse_args(["showcase", "android", "run", "--package", "giligili=x.apk"])
        self.assertEqual(
            (args.showcase_command, args.android_showcase_action, args.package),
            ("android", "run", [(TargetName.Giligili, Path("x.apk"))]),
        )
        args = parse_args(["perf", "--only", "idle,4k", "--only", "switch"])
        self.assertEqual(args.only, [Scene.Idle, Scene.Uhd, Scene.Switch])
        self.cases(
            "windows",
            ["compare a b --special-chart dir", "showcase android scroll --ace3"],
            [
                "compare a --special-chart dir",
                "compare a b --out a --special-chart dir",
                "android flow --rounds 1",
                "android monitor --ace3 --serial emulator-5554",
                "showcase run",
                "perf special",
            ],
        )
