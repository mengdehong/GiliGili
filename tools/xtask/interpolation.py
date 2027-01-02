import base64
import secrets
from hashlib import sha256, sha512
from io import BytesIO
from zipfile import ZIP_DEFLATED, ZipFile

from . import ensure

P = 2**255 - 19
L = 2**252 + 27742317777372353535851937790883648493
D = -121665 * pow(121666, -1, P) % P
X = 15112221349535400772501151409588531511454012693041857206046113283949847762202
Y = 4 * pow(5, -1, P) % P
BASE = (X, Y, 1, X * Y % P)


def add(left, right):
    x, y, z, t = left
    u, v, w, s = right
    a = (y - x) * (v - u) % P
    b = (y + x) * (v + u) % P
    c = 2 * D * t * s % P
    d = 2 * z * w % P
    e, f, g, h = b - a, d - c, d + c, b + a
    return e * f % P, g * h % P, f * g % P, e * h % P


def encoded_multiple(scalar):
    point = (0, 1, 1, 0)
    for bit in range(254, -1, -1):
        point = add(point, point)
        if scalar >> bit & 1:
            point = add(point, BASE)
    x, y, z, _ = point
    inverse = pow(z, -1, P)
    return (y * inverse % P | (x * inverse % P & 1) << 255).to_bytes(32, "little")


def hash_scalar(prefix, message):
    digest = sha512(prefix)
    digest.update(message)
    return int.from_bytes(digest.digest(), "little") % L


def sign(seed, message):
    ensure(len(seed) == 32, "Invalid key")
    expanded = sha512(seed).digest()
    secret = (int.from_bytes(expanded[:32], "little") & (2**254 - 8)) | 2**254
    public = encoded_multiple(secret)
    nonce = hash_scalar(expanded[32:], message)
    r = encoded_multiple(nonce)
    s = (nonce + hash_scalar(r + public, message) * secret) % L
    return public, r + s.to_bytes(32, "little")


def write_package(target, archive):
    payload = archive.getvalue()
    public, signature = sign(secrets.token_bytes(32), payload)
    data = payload + signature
    target.write_bytes(data)
    return base64.b64encode(public).decode(), data


def pack_frontend(binary, target):
    ensure(target.name, "Invalid package name")
    data = binary.read_bytes()
    archive = BytesIO()
    with ZipFile(archive, "w", ZIP_DEFLATED) as package:
        package.writestr("worker", data)
    public, signed = write_package(target, archive)
    print(
        f"{target.name}:{public}:{sha256(data).hexdigest()}:{len(signed)}:{sha256(signed).hexdigest()}"
    )


def pack(binary, source, target):
    model = source / "models/rife-v4.6"
    files = {
        "worker": binary,
        "flownet.param": model / "flownet.param",
        "flownet.bin": model / "flownet.bin",
        "rife-license": source / "LICENSE",
        "ncnn-license": source / "src/ncnn/LICENSE.txt",
        "glslang-license": source / "src/ncnn/glslang/LICENSE.txt",
    }
    archive = BytesIO()
    with ZipFile(archive, "w", ZIP_DEFLATED) as package:
        for name, path in files.items():
            try:
                data = path.read_bytes()
            except OSError as error:
                raise ValueError(f"Failed to read {path}") from error
            if name == "flownet.param":
                graph = data.decode().splitlines()
                ensure(
                    graph[1:2] == ["215 276"]
                    and any(line.endswith("247 326 327") for line in graph)
                    and any(line.endswith("331 332") for line in graph),
                    "Unexpected RIFE 4.6 flow or mask",
                )
            package.writestr(name, data)
    public, _ = write_package(target, archive)
    target.with_suffix(".pub").write_bytes(public.encode())
