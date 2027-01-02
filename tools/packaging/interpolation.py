import base64
from hashlib import sha256
from io import BytesIO
from zipfile import ZIP_DEFLATED, ZipFile

from . import ensure


def write_package(target, archive):
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    except ModuleNotFoundError as error:
        raise RuntimeError(
            "Install signing dependencies with python -m pip install -r tools/packaging/requirements.txt"
        ) from error
    key = Ed25519PrivateKey.generate()
    payload = archive.getvalue()
    data = payload + key.sign(payload)
    target.write_bytes(data)
    return base64.b64encode(key.public_key().public_bytes_raw()).decode(), data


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
