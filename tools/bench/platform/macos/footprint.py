import re

from ...core.metrics import FootprintReading
from .commands import bounded, status_detail
from .processes import identity


def capture(processes):
    if not processes:
        raise ValueError("no PIDs available for footprint")

    def verify():
        if any(identity(p.pid) != p for p in processes):
            raise RuntimeError(
                "selected process identities changed during footprint capture"
            )

    verify()
    pids = [p.pid for p in processes]
    output = bounded(
        ["/usr/bin/footprint", "--noCategories", "--format", "bytes", *map(str, pids)],
        5,
    )
    verify()
    if output.returncode:
        raise RuntimeError("footprint failed: " + status_detail(output))
    return parse(output.stdout.decode(errors="replace"), pids)


def parse_bytes(text):
    words = text.split()
    if len(words) > 1 and words[1] == "B":
        value = words[0].replace(",", "")
        if re.fullmatch(r"\+?[0-9]{1,20}", value) and int(value) < 2**64:
            return int(value)


def parse(output, pids):
    entries = {}
    auxiliary = {}
    aggregate = pid = None
    for line in map(str.strip, output.splitlines()):
        if line.startswith("Summary Footprint:"):
            aggregate = parse_bytes(line.partition(":")[2])
        elif line.startswith("phys_footprint:"):
            if (
                pid is not None
                and (v := parse_bytes(line.partition(":")[2])) is not None
            ):
                auxiliary[pid] = v
        elif "Footprint:" in line:
            header, _, raw = line.partition("Footprint:")
            match = re.search(r"\[([0-9]+)\]:", header)
            pid = int(match[1]) if match else None
            if pid is not None and (v := parse_bytes(raw)) is not None:
                entries[pid] = v
    if not pids or not all(p in entries for p in pids):
        raise ValueError("footprint output did not include every requested PID")
    total = entries[pids[0]] if len(pids) == 1 else aggregate
    if total is None:
        raise ValueError("missing byte total in footprint output")
    return FootprintReading(
        total,
        sum(auxiliary[p] for p in pids) if all(p in auxiliary for p in pids) else None,
    )
