import json
import math
from dataclasses import MISSING, dataclass, fields, is_dataclass
from enum import StrEnum
from functools import cache
from pathlib import Path
from typing import Annotated, get_args, get_origin, get_type_hints


@dataclass
class CompareArgs:
    profile: str | None = None
    first: Path | None = None
    second: Path | None = None
    allow_env_diff: bool = False
    out: Path | None = None
    special_chart: Path | None = None


class ReportKind(StrEnum):
    Showcase = "desktop benchmark"
    HomeScroll = "android home-scroll"
    Flow = "android flow"
    Perf = "perf regression"


def ensure(condition, message):
    if not condition:
        raise ValueError(message)


def detect_kind(value):
    from .perf import is_registered_scene

    ensure(isinstance(value, dict), "报告 JSON 必须是对象")
    if isinstance(value.get("clients"), list):
        return ReportKind.Showcase
    if value.get("scene") == "home-scroll":
        return ReportKind.HomeScroll
    if (
        isinstance(value.get("metrics"), dict)
        and isinstance(value.get("conditions"), dict)
        and "swipes_per_tab" in value["conditions"]
    ):
        return ReportKind.Flow
    if value and all(map(is_registered_scene, value)):
        return ReportKind.Perf
    raise ValueError(
        "无法识别报告 JSON 格式（支持 desktop benchmark、perf、home-scroll、flow 报告）"
    )


U32 = Annotated[int, "u32"]
Dimensions = Annotated[list[U32], "dimensions"]


@cache
def schema(cls):
    return get_type_hints(cls, include_extras=True)


def decode(cls, value):
    args = get_args(cls)
    if get_origin(cls) is Annotated:
        base, kind = args
        if kind == "i32":
            ensure(type(value) is int and -(2**31) <= value < 2**31, "expected i32")
            return value
        item = decode(base, value)
        if kind == "dimensions":
            ensure(len(item) == 2, "expected an array of length 2")
        if kind == "u32":
            ensure(item < 2**32, "expected u32")
        return item
    if type(None) in args:
        return None if value is None else decode(args[0], value)
    if cls is object:
        return value
    if get_origin(cls) is list:
        ensure(isinstance(value, list), "expected a sequence")
        return [decode(args[0], v) for v in value]
    if get_origin(cls) is dict:
        ensure(isinstance(value, dict), "expected a map")
        return {k: decode(args[1], v) for k, v in sorted(value.items())}
    if isinstance(value, cls) and cls not in (int, float):
        return value
    if is_dataclass(cls):
        ensure(isinstance(value, dict), f"expected struct {cls.__name__}")
        kwargs = {}
        for f in fields(cls):
            kind = schema(cls)[f.name]
            if f.name in value:
                kwargs[f.name] = decode(kind, value[f.name])
            elif type(None) in get_args(kind):
                kwargs[f.name] = None
            elif (
                f.default is MISSING
                and f.default_factory is MISSING
                or f.metadata.get("required")
            ):
                raise ValueError(f"missing field `{f.name}`")
        return cls(**kwargs)
    if issubclass(cls, StrEnum):
        return cls(value)
    if cls is float and type(value) in (int, float) and math.isfinite(value):
        return float(value)
    if cls is int and type(value) is int and 0 <= value < 2**64:
        return value
    raise ValueError(f"invalid type: {value!r}, expected {cls.__name__}")


def read_value(path, cls=object):
    try:
        data = Path(path).read_bytes()
    except OSError as e:
        raise OSError(f"读取 {path}") from e
    try:
        return decode(cls, json.loads(data.decode(), parse_constant=invalid_number))
    except (TypeError, ValueError, OverflowError) as e:
        raise ValueError(f"解析 {path}") from e


def invalid_number(value):
    raise ValueError(value)


def write_output(out, text):
    if out is None:
        print(text, end="")
    else:
        path = Path(out)
        path.parent.mkdir(parents=True, exist_ok=True)
        try:
            path.write_text(text, encoding="utf8", newline="")
        except OSError as e:
            raise OSError(f"写入 {path}") from e
        print(path)


def render_file_comparison(baseline, candidate, allow_env_diff=False):
    from . import android, perf, showcase

    a, b = read_value(baseline), read_value(candidate)
    kind, other = detect_kind(a), detect_kind(b)
    ensure(kind == other, f"报告类型不一致：基线为 {kind}，候选为 {other}")
    if kind == ReportKind.Showcase:
        return showcase.render_comparison(
            decode(showcase.Benchmark, a), decode(showcase.Benchmark, b), allow_env_diff
        )
    if kind == ReportKind.HomeScroll:
        return android.render_home_scroll_comparison(
            decode(android.HomeScrollReport, a), decode(android.HomeScrollReport, b)
        )
    if kind == ReportKind.Flow:
        return android.render_flow_comparison(
            decode(android.FlowReport, a), decode(android.FlowReport, b), allow_env_diff
        )
    a, b = decode(perf.Report, a), decode(perf.Report, b)
    perf.validate_report(a)
    perf.validate_report(b)
    return perf.render_pair_markdown(a, b, allow_env_diff)


def compare(args):
    from . import perf, special

    if args.profile is not None:
        ensure(args.second is None, "--profile 模式最多只能指定一个候选报告路径")
        return perf.run_compare(perf.PerfStore.default_root(), args.profile, args.first)
    ensure(
        args.first is not None and args.second is not None,
        "请提供两份报告路径 <BASELINE> <CANDIDATE>，或使用 --profile <PROFILE> [CANDIDATE]",
    )
    if args.special_chart is not None:
        return special.export(
            perf.read_report(args.first),
            perf.read_report(args.second),
            args.special_chart,
        )
    write_output(
        args.out, render_file_comparison(args.first, args.second, args.allow_env_diff)
    )
