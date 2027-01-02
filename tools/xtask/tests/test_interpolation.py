import unittest
from base64 import b64decode
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
from zipfile import ZipFile

from tools.xtask.interpolation import pack, sign


class Ed25519Tests(unittest.TestCase):
    def test_rfc8032(self):
        for seed, message, public, signature in [
            (
                "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
                "",
                "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
            ),
            (
                "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
                "72",
                "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
                "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
            ),
        ]:
            with self.subTest(message=message):
                key, sig = sign(bytes.fromhex(seed), bytes.fromhex(message))
                self.assertEqual((key.hex(), sig.hex()), (public, signature))

    def test_rife_graph_and_signed_payload(self):
        with TemporaryDirectory() as tmp:
            source = Path(tmp)
            target = source / "model.ggr"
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
            with patch(
                "tools.xtask.interpolation.secrets.token_bytes", return_value=bytes(32)
            ):
                pack(source / "worker", source, target)
            data = target.read_bytes()
            payload = data[:-64]
            self.assertEqual(
                sign(bytes(32), payload),
                (
                    b64decode(target.with_suffix(".pub").read_bytes(), validate=True),
                    data[-64:],
                ),
            )
            with ZipFile(BytesIO(payload)) as archive:
                self.assertEqual(archive.namelist(), list(inputs))
                for name, path in inputs.items():
                    self.assertEqual(archive.read(name), (source / path).read_bytes())
