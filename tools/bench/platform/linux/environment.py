import os
import subprocess
from pathlib import Path

from .. import Environment, Gpu
from . import parse


def read(path):
    try:
        return Path(path).read_text(encoding="utf8")
    except (OSError, UnicodeError):
        return None


def dmi(key):
    value = (read("/sys/class/dmi/id/" + key) or "").strip()
    if value and value.lower() not in (
        "to be filled by o.e.m.",
        "system product name",
        "default string",
        "not specified",
        "none",
    ):
        return value


def output(name, check=False):
    try:
        result = subprocess.run([name], check=False, capture_output=True)
        if not check or not result.returncode:
            return result.stdout.decode()
    except (OSError, UnicodeError):
        return None


def probe_gpus():
    gpus = parse.parse_lspci_gpus(output("lspci", True) or "")
    if gpus:
        return gpus
    for path in Path("/sys/class/drm").glob("card*"):
        if "-" in path.name:
            continue
        attrs = dict(
            line.split("=", 1)
            for line in (read(path / "device/uevent") or "").splitlines()
            if "=" in line
        )
        driver, pci = attrs.get("DRIVER"), attrs.get("PCI_ID")
        if driver or pci:
            gpus.append(Gpu(f"{driver} ({pci})" if driver and pci else driver or pci))
    return gpus


def snapshot_with_runtime(display_server=None, window_mode=None, primary_display=None):
    uname = os.uname()
    product = dmi("product_name")
    cpu = read("/proc/cpuinfo")
    metric = (
        "pss_mb"
        if parse.parse_smaps_rollup_pss_bytes(read("/proc/self/smaps_rollup"))
        is not None
        else "rss_mb"
    )
    return Environment(
        "Linux",
        parse.parse_os_release(read("/etc/os-release") or ""),
        uname.release,
        product or uname.machine,
        *parse.parse_cpuinfo(cpu or ""),
        probe_gpus(),
        parse.parse_meminfo_total_bytes(read("/proc/meminfo")),
        primary_display,
        display_server,
        window_mode,
        parse.detect_virtualized_strings(
            output("systemd-detect-virt"), product, dmi("sys_vendor"), cpu
        ),
        metric,
    )
