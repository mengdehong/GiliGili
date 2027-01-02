import re
from dataclasses import dataclass
from functools import total_ordering
from pathlib import Path

import tomllib

PLATFORMS = ("desktop", "android", "ios", "tvos")
MAX_U64 = 2**64 - 1
MAX_ANDROID = 2**31 - 1
MOBILE = "apps/mobile/Cargo.toml"
GRADLE = "apps/android/app/build.gradle"
PLIST = "apps/tvos/Info.plist"
SHORT = "CFBundleShortVersionString"


def platform(value):
    if value not in PLATFORMS:
        raise ValueError(f"Unknown platform: {value}")
    return value


def unsigned(value):
    if not value:
        raise ValueError("cannot parse integer from empty string")
    if not re.fullmatch(r"\+?[0-9]+", value):
        raise ValueError("invalid digit found in string")
    number = int(value)
    if number > MAX_U64:
        raise ValueError("number too large to fit in target type")
    return number


@total_ordering
@dataclass(frozen=True)
class ReleaseVersion:
    major: int
    minor: int
    patch: int
    preview: int | None = None

    @classmethod
    def parse(cls, text):
        core, sep, suffix = text.partition("-")
        preview = None
        if sep:
            if not suffix.startswith("preview."):
                raise ValueError(f"Invalid prerelease suffix in {text}")
            number = suffix[8:]
            if not re.fullmatch("[1-9][0-9]*", number):
                raise ValueError(f"Invalid preview number in {text}")
            if len(number) > 20 or int(number) > MAX_U64:
                raise ValueError(f"Preview number out of range in {text}")
            preview = int(number)
        parts = core.split(".")
        for part in parts[:3]:
            if not re.fullmatch("0|[1-9][0-9]*", part):
                raise ValueError(f"Invalid numeric component in {text}")
            if len(part) > 20 or int(part) > MAX_U64:
                raise ValueError(f"Version component out of range in {text}")
        if len(parts) < 3:
            raise ValueError(f"Incomplete version: {text}")
        if len(parts) > 3:
            raise ValueError(f"Too many version components in {text}")
        return cls(*map(int, parts), preview)

    @property
    def core(self):
        return self.major, self.minor, self.patch

    @property
    def unified(self):
        return self.core >= (0, 2, 0)

    @property
    def short(self):
        return ".".join(map(str, self.core))

    def __str__(self):
        return self.short + (f"-preview.{self.preview}" if self.preview else "")

    def __lt__(self, other):
        return (self.core, self.preview or MAX_U64 + 1) < (
            other.core,
            other.preview or MAX_U64 + 1,
        )

    def valid_for(self, stable):
        major, minor, patch = stable.core
        return (
            stable.preview is None
            and self.preview is not None
            and self.core
            in {(major, minor, patch + 1), (major, minor + 1, 0), (major + 1, 0, 0)}
        )


def read(path):
    return path.read_bytes().decode()


def manifest(path):
    try:
        return tomllib.loads(read(path))
    except ValueError as exc:
        raise ValueError(f"In {path}: {exc}") from exc


def field(data, key, path):
    value = data.get(key)
    if not isinstance(value, str):
        raise TypeError(f"Missing or invalid {key} in {path}")
    return value


def workspace_version(path=Path("Cargo.toml")):
    return field(
        manifest(path).get("workspace", {}).get("package", {}), "version", path
    )


def member_dirs(base, pattern):
    if pattern.endswith("/*"):
        return sorted(
            p for p in (base / pattern[:-2]).iterdir() if (p / "Cargo.toml").is_file()
        )
    return [base / pattern]


def workspace_versions(path, version):
    members = manifest(path).get("workspace", {}).get("members")
    if not isinstance(members, list) or not all(isinstance(m, str) for m in members):
        raise ValueError("Missing [workspace].members array")
    versions = {}
    for pattern in members:
        for directory in member_dirs(path.parent, pattern):
            member = directory / "Cargo.toml"
            package = manifest(member).get("package", {})
            name = field(package, "name", member)
            versions[name] = (
                version
                if package.get("version") == {"workspace": True}
                else field(package, "version", member)
            )
    return versions


def shared_versions(root, versions):
    shared = {}
    for directory in member_dirs(root, "shared/*"):
        path = directory / "Cargo.toml"
        name = field(manifest(path).get("package", {}), "name", path)
        if name not in versions:
            raise ValueError(f"Missing workspace package {name}")
        shared[name] = versions[name]
    return shared


def nsh_locks(root):
    yield root / "apps/mobile/Cargo.lock"
    for path in (root / "apps/tui/Cargo.lock", root / "apps/web/nsh/Cargo.lock"):
        if path.is_file():
            yield path


def version_line(original, version):
    ending = original[len(original.rstrip("\r\n")) :]
    return f'version = "{version}"{ending}'


def lock_packages(lines):
    package = None
    for index, line in enumerate(lines):
        line = line.strip()
        if line.startswith("["):
            if package:
                yield package
            package = {} if line == "[[package]]" else None
        elif package is not None:
            key, sep, value = line.partition("=")
            if sep and key.strip() in {"name", "version", "source"}:
                package[key.strip()] = (index, value.strip())
    if package:
        yield package


def lock_versions(path, expected, required, update=False):
    text = read(path)
    lines = text.splitlines(keepends=True)
    entries = {}
    for package in lock_packages(lines):
        if "source" not in package and "name" in package and "version" in package:
            name = package["name"][1].strip('"')
            entries.setdefault(name, []).append(package["version"])
    for name, target in sorted(expected.items()):
        matches = entries.get(name, [])
        if not matches and not required:
            continue
        if len(matches) != 1:
            if update:
                reason = "Ambiguous or missing" if required else "Duplicate"
                raise ValueError(
                    f"{reason} local lock entry for {name} (found {len(matches)})"
                )
            if not matches:
                raise ValueError(f"{path}: missing local entry for {name}")
            raise ValueError(
                f"{path}: ambiguous local entries for {name}: [{', '.join(v for _, v in matches)}]"
            )
        index, actual = matches[0]
        if update:
            lines[index] = version_line(lines[index], target)
        elif actual != f'"{target}"':
            actual = actual.strip('"')
            raise ValueError(
                f"{path}: package {name} has version {actual}, expected {target}"
            )
    if update:
        return "".join(lines)


def android(text):
    names = re.findall(r"(?m)^[ \t]*versionName[ \t]*=(.*)$", text)
    if not names:
        raise ValueError("Missing Android versionName in build.gradle")
    if len(names) > 1:
        raise ValueError("Duplicate Android versionName")
    name = names[0].strip()
    if len(name) < 2 or name[0] not in ("'", '"') or name[-1] != name[0]:
        raise ValueError("Invalid Android versionName")
    codes = re.findall(
        r"(?m)^[ \t]*(?:def defaultVersionCode|versionCode)[ \t]*=[ \t]*([0-9]+)[ \t\r]*$",
        text,
    )
    if not codes:
        raise ValueError("Missing default Android versionCode in build.gradle")
    if len(codes) > 1:
        raise ValueError("Duplicate Android versionCode")
    code = int(codes[0])
    if not 0 < code <= MAX_ANDROID:
        raise ValueError("Android versionCode out of range")
    return name[1:-1], code


def plist_value(text, key):
    needle = f"<key>{key}</key>"
    if needle not in text:
        raise ValueError(f"Missing {key} in Info.plist")
    if text.count(needle) > 1:
        raise ValueError(f"Duplicate {key} in Info.plist")
    match = re.search(needle + r"\s*<string>", text)
    if not match:
        raise ValueError(f"Expected <string> after {key} in Info.plist")
    end = text.find("</string>", match.end())
    if end < 0:
        raise ValueError(f"Unterminated <string> for {key} in Info.plist")
    return slice(match.end(), end)


def apple(text):
    short = text[plist_value(text, SHORT)]
    value = text[plist_value(text, "CFBundleVersion")]
    try:
        build = unsigned(value)
    except ValueError as exc:
        raise ValueError(f"Invalid CFBundleVersion: {value}") from exc
    if not build:
        raise ValueError("CFBundleVersion must be positive")
    return short, build


def check(strict=False, root=Path(".")):
    version = workspace_version(root / "Cargo.toml")
    parsed = ReleaseVersion.parse(version)
    versions = workspace_versions(root / "Cargo.toml", version)
    lock_versions(root / "Cargo.lock", versions, True)
    mobile = workspace_version(root / MOBILE)
    shared = shared_versions(root, versions)
    expected = workspace_versions(root / MOBILE, mobile) | shared
    widgets = root / "ui/nsh/widgets/Cargo.toml"
    expected["ui-nsh-widgets"] = field(
        manifest(widgets).get("package", {}), "version", widgets
    )
    for path in nsh_locks(root):
        lock_versions(path, expected, False)
    mpv = root / "apps/mobile/mpv/Cargo.toml"
    shared["gili-mpv"] = field(manifest(mpv).get("package", {}), "version", mpv)
    lock_versions(mpv.with_suffix(".lock"), shared, False)
    name, _ = android(read(root / GRADLE))
    if not name:
        raise ValueError("Empty Android versionName")
    short, _ = apple(read(root / PLIST))
    if ReleaseVersion.parse(short).preview:
        raise ValueError(
            f"Apple CFBundleShortVersionString must not contain prerelease suffix: {short}"
        )
    if strict or parsed.unified:
        for label, actual in [
            (f"{MOBILE} version", mobile),
            (f"{GRADLE} versionName", name),
        ]:
            if actual != version:
                raise ValueError(
                    f"{label} ({actual}) does not match root Cargo.toml ({version}); run `scripts/ci version sync`"
                )
        if short != parsed.short:
            raise ValueError(
                f"{PLIST} {SHORT} ({short}) does not match {parsed.short}; run `scripts/ci version sync`"
            )


def replace_version(path, version):
    lines = read(path).splitlines(keepends=True)
    active = False
    count = 0
    for i, line in enumerate(lines):
        key = line.partition("#")[0].strip()
        if key.startswith("["):
            active = key == "[workspace.package]"
        elif active and re.match(r"version\s*=", key):
            lines[i] = version_line(line, version)
            count += 1
    if count != 1:
        raise ValueError(
            f"Expected exactly one [workspace.package].version, found {count}"
        )
    return "".join(lines)


def sync(target=None, root=Path("."), desktop_only_if_legacy=False):
    cargo = root / "Cargo.toml"
    version = target if target is not None else workspace_version(cargo)
    parsed = ReleaseVersion.parse(version)
    updates = {}
    if target is not None:
        updates[cargo] = replace_version(cargo, version)
    versions = workspace_versions(cargo, version)
    lock = root / "Cargo.lock"
    updates[lock] = lock_versions(lock, versions, True, True)
    if parsed.unified or not desktop_only_if_legacy:
        shared = shared_versions(root, versions)
        updates[root / MOBILE] = replace_version(root / MOBILE, version)
        mobile = workspace_versions(root / MOBILE, version) | shared
        for path in nsh_locks(root):
            updates[path] = lock_versions(path, mobile, False, True)
        mpv = root / "apps/mobile/mpv/Cargo.lock"
        updates[mpv] = lock_versions(mpv, shared, False, True)
        gradle, count = re.subn(
            r"(?m)^([ \t]*)versionName[ \t]*=[^\r\n]*",
            rf"\g<1>versionName = '{version}'",
            read(root / GRADLE),
        )
        if count != 1:
            raise ValueError(
                f"Expected exactly one versionName in build.gradle, found {count}"
            )
        updates[root / GRADLE] = gradle
        plist = read(root / PLIST)
        span = plist_value(plist, SHORT)
        updates[root / PLIST] = plist[: span.start] + parsed.short + plist[span.stop :]
    for path, text in updates.items():
        if text != read(path):
            path.write_bytes(text.encode())


def preview(target, root=Path(".")):
    current = ReleaseVersion.parse(workspace_version(root / "Cargo.toml"))
    if not ReleaseVersion.parse(target).valid_for(current):
        raise ValueError(f"Invalid preview version {target} for {current}")
    sync(target, root, desktop_only_if_legacy=True)


def build_number(args, root=Path(".")):
    if not args:
        raise ValueError(
            "Usage: scripts/ci build-number <desktop|android|ios|tvos> [--published N]... [--attempt N] [--override N]"
        )
    name = platform(args[0])
    published = []
    attempt = 1
    override = None
    options = iter(args[1:])
    for key in options:
        if key not in {"--published", "--attempt", "--override"}:
            raise ValueError(f"Unknown build-number argument: {key}")
        value = next(options, None)
        if value is None:
            raise ValueError(f"Missing {key} value")
        if key == "--attempt":
            attempt = unsigned(value)
        elif value and key == "--published":
            published.append(unsigned(value))
        elif value:
            override = unsigned(value)
    if not attempt:
        raise ValueError("Run attempt must be at least 1")
    floor = 0
    if name == "android":
        floor = android(read(root / GRADLE))[1]
    elif name in {"ios", "tvos"}:
        floor = apple(read(root / PLIST))[1]
    base = max([floor, *published])
    number = base + attempt if override is None else override
    if number <= base:
        raise ValueError(
            f"Override build number {number} for {name} must exceed current floor/published {base}"
        )
    if number > MAX_U64:
        raise ValueError("Build number overflow")
    if name == "android" and number > MAX_ANDROID:
        raise ValueError(
            f"Android versionCode {number} exceeds 32-bit signed integer limit"
        )
    return number
