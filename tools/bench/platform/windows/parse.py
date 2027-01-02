import re
import string

WINDOWS_TO_UNIX_EPOCH_100NS = 116_444_736_000_000_000


def filetime_to_u64(low, high):
    return high << 32 | low


def filetime_to_unix_micros(low, high):
    ticks = filetime_to_u64(low, high) - WINDOWS_TO_UNIX_EPOCH_100NS
    if ticks >= 0:
        return ticks // 10


def filetime_to_cpu_ns(low, high):
    ns = filetime_to_u64(low, high) * 100
    if ns < 2**64:
        return ns


def select_memory_bytes(private_working_set, working_set):
    rss = working_set if 0 < working_set < 2**64 else None
    return (private_working_set if 0 < (private_working_set or 0) < 2**64 else rss, rss)


def detect_virtualized(manufacturer, product, bios_vendor):
    joined = " ".join(
        s.strip() for s in (manufacturer, product, bios_vendor) if s and s.strip()
    )
    if joined:
        return bool(
            re.search(
                "qemu|kvm|vmware|virtualbox|innotek|hyper-v|virtual machine|xen|bochs|parallels|standard pc|seabios|ovmf|red hat",
                joined,
                re.IGNORECASE,
            )
        )


def format_os_version(product_name, display_version, build_number):
    name = (product_name or "").strip()
    if not name:
        return None
    build = (build_number or "").strip()
    if re.fullmatch(r"\+?[0-9]{1,10}", build) and 22000 <= int(build) < 2**32:
        name = name.replace("Windows 10", "Windows 11", 1)
    return (name + " " + (display_version or "").strip()).strip()


def format_os_build(build_number, ubr):
    if build := (build_number or "").strip():
        return build if ubr is None else f"{build}.{ubr}"


def normalize_windows_path(path):
    return (
        str(path)
        .removeprefix("\\\\?\\")
        .translate(str.maketrans(string.ascii_uppercase, string.ascii_lowercase))
    )
