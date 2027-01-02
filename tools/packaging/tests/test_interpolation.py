import unittest
from base64 import b64decode
from contextlib import redirect_stdout
from hashlib import sha256
from io import BytesIO, StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from tools.packaging.interpolation import pack, pack_frontend


def verified_archive(data, public):
    key = Ed25519PublicKey.from_public_bytes(b64decode(public, validate=True))
    payload = data[:-64]
    key.verify(data[-64:], payload)
    return ZipFile(BytesIO(payload))


class ComponentTests(unittest.TestCase):
    def test_frontend_pin_and_signed_worker(self):
        with TemporaryDirectory() as tmp:
            worker = Path(tmp) / "giligili-tui"
            worker.write_bytes(b"component")
            target = worker.with_suffix(".ggf")
            with redirect_stdout(StringIO()) as output:
                pack_frontend(worker, target)
            name, public, digest, size, checksum = output.getvalue().strip().split(":")
            data = target.read_bytes()
            self.assertEqual(name, target.name)
            self.assertEqual(digest, sha256(worker.read_bytes()).hexdigest())
            self.assertEqual(int(size), len(data))
            self.assertEqual(checksum, sha256(data).hexdigest())
            with verified_archive(data, public) as archive:
                self.assertEqual(archive.read("worker"), worker.read_bytes())

    def test_rife_graph_and_signed_payload(self):
        with TemporaryDirectory() as tmp:
            source = Path(tmp)
            target = source / "model.ggf"
            inputs = {
                "worker": "worker",
                "flownet.param": "models/rife-v4.6/flownet.param",
                "flownet.bin": "models/rife-v4.6/flownet.bin",
                "rife-license": "LICENSE",
                "ncnn-license": "src/ncnn/LICENSE.txt",
                "glslang-license": "src/ncnn/glslang/LICENSE.txt",
            }
            for name, path in inputs.items():
                file = source / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes(name.encode())
            with self.assertRaisesRegex(ValueError, "Unexpected RIFE"):
                pack(source / "worker", source, target)
            self.assertFalse(target.exists())
            (source / inputs["flownet.param"]).write_bytes(
                b"7767517\n215 276\nflow 247 326 327\nmask 331 332\n"
            )
            pack(source / "worker", source, target)
            public = target.with_suffix(".pub").read_bytes()
            with verified_archive(target.read_bytes(), public) as archive:
                self.assertEqual(archive.namelist(), list(inputs))
                for name, path in inputs.items():
                    self.assertEqual(archive.read(name), (source / path).read_bytes())
