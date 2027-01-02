import shutil
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from tools.ci import arch

REPO_ROOT = Path(__file__).resolve().parents[3]


def write_file(root, rel, content):
    path = root / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def copy_minimal_fixture(dest):
    write_file(dest, "rust-toolchain.toml", '[toolchain]\nchannel = "1.100.0"\n')
    for rel in arch.WORKSPACES:
        src = REPO_ROOT / rel
        if src.is_file():
            write_file(dest, rel, src.read_text(encoding="utf-8"))
    for rel_ws in ("Cargo.toml", "apps/mobile/Cargo.toml"):
        ws_path = REPO_ROOT / rel_ws
        ws_data = arch.load_toml(ws_path)
        for member in arch.expand_members(ws_path, ws_data):
            rel_member = member.resolve().relative_to(REPO_ROOT.resolve()).as_posix()
            if not (dest / rel_member).exists():
                write_file(dest, rel_member, member.read_text(encoding="utf-8"))
    for rel_lock in arch.LOCKFILE_FORBIDDEN:
        src = REPO_ROOT / rel_lock
        if src.is_file():
            dst = dest / rel_lock
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, dst)


class ArchTests(unittest.TestCase):
    def test_repository_satisfies_architecture_boundaries(self):
        self.assertEqual(arch.check(REPO_ROOT), [])

    def test_catches_web_server_dual_tls_and_storage_default_features(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            copy_minimal_fixture(root)
            lock = root / "apps/web/server/Cargo.lock"
            lock.write_text(
                lock.read_text(encoding="utf-8")
                + '\n[[package]]\nname = "openssl-sys"\nversion = "0.9.119"\n'
                + '\n[[package]]\nname = "cosmic-text"\nversion = "0.19.0"\n',
                encoding="utf-8",
            )
            server = root / "apps/web/server/Cargo.toml"
            server.write_text(
                server.read_text(encoding="utf-8").replace(
                    'storage = { path = "../../../shared/storage", default-features = false, features = ["accounts"] }',
                    'storage = { path = "../../../shared/storage" }',
                ),
                encoding="utf-8",
            )
            errors = "\n".join(arch.check(root))
            self.assertIn("openssl-sys", errors)
            self.assertIn("cosmic-text", errors)
            self.assertIn("default-features = false", errors)

    def test_catches_mobile_lockfile_leaks_and_ui_boundary_violations(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            copy_minimal_fixture(root)
            mobile_lock = root / "apps/mobile/Cargo.lock"
            mobile_lock.write_text(
                mobile_lock.read_text(encoding="utf-8")
                + '\n[[package]]\nname = "gpui"\nversion = "0.3.0"\n',
                encoding="utf-8",
            )
            ui_core = root / "ui/gpui/core/Cargo.toml"
            ui_core.write_text(
                ui_core.read_text(encoding="utf-8").replace(
                    "app-core.workspace = true",
                    "app-core.workspace = true\nstorage.workspace = true\nui-detail.workspace = true",
                ),
                encoding="utf-8",
            )
            errors = "\n".join(arch.check(root))
            self.assertIn(
                "apps/mobile/Cargo.lock: forbidden transitive dependency gpui", errors
            )
            self.assertIn("ui-core): forbidden UI dependency storage", errors)
            self.assertIn("ui-core): must not depend on ui-detail", errors)

    def test_catches_missing_lint_resolver_unused_dep_and_undeclared_member(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            copy_minimal_fixture(root)
            demo = root / "apps/web/demo/Cargo.toml"
            demo.write_text(
                demo.read_text(encoding="utf-8")
                .replace('resolver = "3"\n', "")
                .replace('panic = "deny"\n', ""),
                encoding="utf-8",
            )
            root_toml = root / "Cargo.toml"
            root_toml.write_text(
                root_toml.read_text(encoding="utf-8").replace(
                    "[workspace.dependencies]\n",
                    '[workspace.dependencies]\nunused-example-dep = "1"\n',
                ),
                encoding="utf-8",
            )
            write_file(
                root,
                "shared/rogue/Cargo.toml",
                '[package]\nname = "rogue"\nversion = "0.1.0"\nedition.workspace = true\nrust-version.workspace = true\n\n[lints]\nworkspace = true\n',
            )
            errors = "\n".join(arch.check(root))
            self.assertIn(
                'apps/web/demo/Cargo.toml: expected workspace resolver = "3"', errors
            )
            self.assertIn("missing clippy deny lints: panic", errors)
            self.assertIn(
                "unused [workspace.dependencies] entry unused-example-dep", errors
            )
            self.assertIn("undeclared workspace member rogue", errors)
