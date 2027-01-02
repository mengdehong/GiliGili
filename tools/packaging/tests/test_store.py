import io
import json
import unittest
from contextlib import redirect_stdout
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from unittest.mock import patch
from zipfile import ZipFile

from tools.packaging import store


class StoreTests(unittest.TestCase):
    def test_resume_requires_exact_pending_id(self):
        for pending, expected in [(None, None), ("123", "123")]:
            store.verify_resume_target(pending, expected)
        for pending, expected in [("123", None), (None, "123"), ("123", "124")]:
            with self.assertRaises(ValueError):
                store.verify_resume_target(pending, expected)

    def test_draft_must_match_published_content(self):
        published = {
            "id": "1",
            "status": "Published",
            "listings": {},
            "applicationPackages": [],
        }
        draft = published | {
            "id": "2",
            "friendlyName": "Submission 2",
            "status": "PendingCommit",
            "fileUploadUrl": "https://example.blob.core.windows.net/upload",
        }
        store.verify_unchanged_draft(published, draft)
        for key, value in {
            "listings": {"en-us": {}},
            "status": "Certification",
            "applicationPackages": [{}],
            "pricing": {},
        }.items():
            with self.assertRaises(ValueError):
                store.verify_unchanged_draft(published, draft | {key: value})

    def test_upload_host(self):
        for host in (
            "http://a.blob.core.windows.net",
            "https://blob.core.windows.net",
            "https://a.blob.core.windows.net.example.org",
            "https://u:p@a.blob.core.windows.net",
            "https://evil\\@a.blob.core.windows.net",
            "https://a.blob.core.windows.net:8000",
        ):
            with self.assertRaises(ValueError):
                store.upload_url({"fileUploadUrl": host + "/upload"})

    def test_empty_post_sends_zero_content_length_and_rejects_redirect(self):
        requests = []

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_POST(self):
                requests.append((self.requestline, self.headers["Content-Length"]))
                self.send_response(204 if self.path == "/" else 302)
                if self.path != "/":
                    self.send_header("Location", "/secret")
                self.end_headers()
                if self.path != "/":
                    self.wfile.write(b"secret")

        with HTTPServer(("127.0.0.1", 0), Handler) as server:
            base = f"http://127.0.0.1:{server.server_port}"
            thread = Thread(target=server.serve_forever, args=(0.01,))
            thread.start()
            try:
                client = store.Store("test-token")
                store.send(client.request(base, "POST"), "Testing", 5)
                with self.assertRaisesRegex(
                    ValueError, r"^Testing failed with HTTP 302\.$"
                ):
                    store.send(client.request(base + "/redirect", "POST"), "Testing", 5)
            finally:
                server.shutdown()
                thread.join()
        self.assertEqual(
            requests, [("POST / HTTP/1.1", "0"), ("POST /redirect HTTP/1.1", "0")]
        )

    def test_version_comes_from_build_manifest(self):
        manifest = b'[workspace.package]\nversion = "0.12.3-rc.1+ci.4"'
        self.assertEqual(
            store.msix_version(store.workspace_version(manifest)), "1.12.3.0"
        )
        self.assertGreater(
            store.parse_version("1.12.3.0"), store.parse_version("1.9.20.0")
        )

    def test_replaces_only_older_x64_package(self):
        arm = {"architecture": "arm64", "version": "2.0.0.0", "fileStatus": "Uploaded"}
        old = {
            "architecture": "X64",
            "version": "1.1.0.0",
            "fileStatus": "Uploaded",
            "fileName": "old.msix",
        }
        draft = {
            "applicationPackages": [old.copy(), arm.copy()],
            "listings": {"en-us": {"title": "App"}},
        }
        store.update_packages(draft, "1.2.0.0", "new.msix")
        first, second, new = draft["applicationPackages"]
        self.assertEqual(first, old | {"fileStatus": "PendingDelete"})
        self.assertEqual(second, arm)
        self.assertEqual(
            (new["fileName"], new["fileStatus"]), ("new.msix", "PendingUpload")
        )
        self.assertEqual(draft["listings"]["en-us"]["title"], "App")

    def test_newer_x64_package_stops_submission(self):
        draft = {"applicationPackages": [{"architecture": "x64", "version": "1.3.0.0"}]}
        with self.assertRaises(ValueError):
            store.update_packages(draft, "1.2.0.0", "new.msix")

    def test_msix_must_match_built_version_and_store_identity(self):
        template = store.ManifestIdentity.parse(store.TEMPLATE)
        xml = store.package_manifest("0.2.0")
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "test.msix"

            def package(contents, signed=False):
                with ZipFile(path, "w") as archive:
                    archive.writestr(store.APPX_MANIFEST, contents)
                    if signed:
                        archive.writestr("AppxSignature.p7x", b"")
                return path

            template.verify_package(package(xml), "1.2.0.0")
            with self.assertRaises(ValueError):
                template.verify_package(path, "1.3.0.0")
            with self.assertRaises(ValueError):
                template.verify_package(package(xml.replace("x64", "arm64")), "1.2.0.0")
            with self.assertRaises(ValueError):
                template.verify_package(package(xml, True), "1.2.0.0")

    def test_package_version_matches_store_validation(self):
        xml = store.package_manifest("0.2.3-beta.1")
        manifest = store.ManifestIdentity.parse(xml)
        self.assertEqual(manifest["Version"], "1.2.3.0")
        self.assertEqual(manifest["ProcessorArchitecture"], "x64")
        self.assertEqual(
            xml, store.TEMPLATE.replace(' Version="1.0.0.0"', ' Version="1.2.3.0"')
        )
        with self.assertRaises(ValueError):
            store.package_manifest("65535.0.0")

    def test_submit_uploads_only_the_msix_without_store_credentials(self):
        calls = []
        upload = "https://example.blob.core.windows.net/upload?sig=private"
        published = {
            "id": "1",
            "applicationPackages": [{"architecture": "x64", "version": "1.0.0.0"}],
        }
        draft = published | {"id": "2", "fileUploadUrl": upload}
        responses = iter([published, draft, {}, None, {"status": "CommitStarted"}])

        def send(request, operation, timeout=30):
            calls.append((request.get_method(), timeout))
            if request.full_url == upload:
                self.assertIsNone(request.get_header("Authorization"))
                self.assertNotIn("private", operation)
                with ZipFile(request.data) as archive:
                    self.assertEqual(
                        archive.namelist(), ["giligili-windows-x64-1.2.0.0.msix"]
                    )
                    self.assertEqual(archive.read(archive.namelist()[0]), b"package")
            else:
                self.assertEqual(
                    request.get_header("Authorization"), "Bearer test-token"
                )
                if request.get_method() == "PUT":
                    packages = json.loads(request.data)["applicationPackages"]
                    self.assertEqual(
                        [p["fileStatus"] for p in packages],
                        ["PendingDelete", "PendingUpload"],
                    )
            return json.dumps(next(responses)).encode()

        with (
            TemporaryDirectory() as tmp,
            patch.object(store, "send", side_effect=send),
            redirect_stdout(io.StringIO()),
        ):
            package = Path(tmp) / "app.msix"
            package.write_bytes(b"package")
            store.Store("test-token").submit(package, "1.2.0.0", "1", None)
        self.assertEqual(
            calls, [("GET", 30), ("POST", 180), ("PUT", 30), ("PUT", 180), ("POST", 30)]
        )
