import concurrent.futures
import hashlib
import pathlib
import subprocess
import sys
import tempfile

root = pathlib.Path(sys.argv[1])
root.mkdir(parents=True, exist_ok=True)


def fetch(entry):
    digest, url = entry.split()
    directory = root / digest
    if directory.is_dir():
        return directory
    with tempfile.TemporaryDirectory(dir=root) as temp:
        archive = pathlib.Path(temp) / "library.zip"
        subprocess.run(["curl", "-fsSL", "--retry", "3", "--max-time", "240", url, "-o", archive], check=True)
        with archive.open("rb") as stream:
            check = hashlib.sha256()
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                check.update(chunk)
        if check.hexdigest() != digest:
            raise ValueError(f"Checksum mismatch: {url}")
        extracted = pathlib.Path(temp) / "library"
        subprocess.run(["unzip", "-oq", archive, "*ios-arm64*", "*tvos-arm64*", "-d", extracted], check=True)
        try:
            extracted.rename(directory)
        except OSError:
            if not directory.is_dir():
                raise
    return directory


entries = pathlib.Path(__file__).with_suffix(".lock").read_text().splitlines()
with concurrent.futures.ThreadPoolExecutor(max_workers=5) as pool:
    for directory in pool.map(fetch, entries):
        for path in directory.glob(f"*.xcframework/{sys.argv[2]}/*"):
            if path.suffix == ".framework":
                print(path / path.stem)
            elif path.suffix == ".a":
                print(path)
