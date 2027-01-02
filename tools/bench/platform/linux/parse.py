import re
from dataclasses import dataclass

from .. import Gpu


@dataclass
class ProcStat:
    state: str
    ppid: int
    pgrp: int
    utime: int
    stime: int
    num_threads: int
    starttime: int


@dataclass
class ProcStatus:
    rss_bytes: int | None = None
    thread_count: int | None = None
    uid: int | None = None


def uint(value, bits=64):
    if isinstance(value, str) and re.fullmatch(r"\+?[0-9]{1,20}", value):
        value = int(value)
    if type(value) is int and 0 <= value < 1 << bits:
        return value


def parse_proc_stat(content):
    fields = content.rpartition(")")[2].split()
    if ")" not in content or len(fields) < 20:
        return None
    try:
        nums = [uint(fields[i], 32 if i == 17 else 64) for i in (11, 12, 17, 19)]
        ids = fields[1:3]
        if None not in nums and all(
            re.fullmatch(r"[-+]?[0-9]+", v) and -(2**31) <= int(v) < 2**31 for v in ids
        ):
            return ProcStat(fields[0][0], int(fields[1]), int(fields[2]), *nums)
    except ValueError:
        return None


def parse_btime(content):
    for line in content.splitlines():
        if line.startswith("btime ") and (n := uint(line[6:].strip())) is not None:
            return n


def ticks_to_ns(ticks, clk_tck):
    if clk_tck:
        return uint(ticks * 10**9 // clk_tck)


def starttime_to_unix_micros(btime_secs, start_ticks, clk_tck):
    if clk_tck:
        return uint(btime_secs * 10**6 + start_ticks * 10**6 // clk_tck)


def parse_kb_field(content, key):
    for line in (content or "").splitlines():
        if (
            line.startswith(key)
            and (parts := line[len(key) :].split())
            and (kb := uint(parts[0])) is not None
        ):
            return uint(kb * 1024)


def parse_smaps_rollup_pss_bytes(content):
    return parse_kb_field(content, "Pss:")


def parse_smaps_rollup_rss_bytes(content):
    return parse_kb_field(content, "Rss:")


def parse_meminfo_total_bytes(content):
    return parse_kb_field(content, "MemTotal:")


def parse_proc_status(content):
    status = ProcStatus(parse_kb_field(content, "VmRSS:"))
    for line in content.splitlines():
        key, _, value = line.partition(":")
        parts = value.split()
        if key == "Threads" and parts:
            status.thread_count = uint(parts[0], 32)
        if key == "Uid":
            for v in parts[:2]:
                if (uid := uint(v, 32)) is not None:
                    status.uid = uid
    return status


def select_linux_memory(smaps_rollup, status):
    pss = parse_smaps_rollup_pss_bytes(smaps_rollup)
    rss = (
        status.rss_bytes
        if status.rss_bytes is not None
        else parse_smaps_rollup_rss_bytes(smaps_rollup)
    )
    return (pss if pss is not None else rss, rss)


def parse_os_release(content):
    data = {}
    for line in content.splitlines():
        key, _, value = line.partition("=")
        if v := value.strip().strip('"').strip("'"):
            data[key.strip()] = v
    return data.get("PRETTY_NAME") or (
        " ".join(filter(None, [data["NAME"], data.get("VERSION_ID")]))
        if "NAME" in data
        else None
    )


def parse_cpuinfo(content):
    chip = fallback = None
    pairs = set()
    logical = 0
    physical = core = None
    for line in [*content.splitlines(), ""]:
        if not line.strip():
            if physical is not None and core is not None:
                pairs.add((physical, core))
            physical = core = None
            continue
        key, sep, value = map(str.strip, line.partition(":"))
        if not sep:
            continue
        if key == "processor":
            logical += 1
        elif key in ("model name", "Model", "Hardware") and not chip and value:
            chip = value
        elif key == "physical id":
            physical = uint(value, 32)
        elif key == "core id":
            core = uint(value, 32)
        elif key == "cpu cores" and fallback is None:
            fallback = uint(value, 32)
    return chip, len(pairs) or fallback, logical or None


def parse_lspci_gpus(content):
    return [
        Gpu(model.strip())
        for model in re.findall(
            r"(?:VGA compatible|3D|Display) controller:(.*)", content
        )
        if model.strip()
    ]


def detect_virtualized_strings(detect_virt, dmi_product, dmi_vendor, cpuinfo):
    if detect_virt and detect_virt.strip():
        return detect_virt.strip().lower() != "none"
    for value in (dmi_product, dmi_vendor):
        if value and re.search(
            r"qemu|kvm|vmware|virtualbox|hyper-v|virtual machine|xen|bochs|parallels|standard pc",
            value,
            re.IGNORECASE,
        ):
            return True
    if cpuinfo is not None:
        return any(
            line.startswith("flags") and "hypervisor" in line.partition(":")[2].split()
            for line in cpuinfo.splitlines()
        )
