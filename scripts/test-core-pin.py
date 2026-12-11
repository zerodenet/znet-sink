#!/usr/bin/env python3
"""Offline tests; all commits and tags are synthetic, never an official pin."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parent.parent
OTHER_REV = "1" * 40
CORE_URL = "https://github.com/zerodenet/core.git"
TAGS = ("fixture-only", "fixture-wrong")
PACKAGES = {
    "zero-api": "crates/api", "zero-config": "crates/config",
    "zero-engine": "crates/engine", "zero-proxy": "crates/proxy",
    "h2": "vendor/h2", "rustls": "vendor/rustls",
    "openssl-sys": "vendor/openssl-sys-0.9.117-openssl4",
    "quinn": "vendor/quinn", "quinn-proto": "vendor/quinn-proto",
}


class PinTests(unittest.TestCase):
    def git(self, *args):
        return subprocess.check_output(["git", "-C", str(self.core), *args]).strip()

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "client"
        self.core = self.root.parent / "core"
        self.core.mkdir()
        self.git("init", "-q")
        self.git("config", "user.email", "fixture@example.invalid")
        self.git("config", "user.name", "Core pin fixture")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "tag.gpgSign", "false")
        self.git("config", "core.fileMode", "true")
        self.git("config", "core.autocrlf", "false")
        (self.core / "README").write_text("fixture\n")
        (self.core / ".gitignore").write_text("/ignored\n")
        for name, directory in PACKAGES.items():
            target = self.core / directory / "Cargo.toml"
            target.parent.mkdir(parents=True)
            target.write_text(f'[package]\nname = "{name}"\n')
        self.git("add", ".")
        self.git("commit", "-qm", "fixture base")
        self.git("tag", TAGS[1])
        self.git("commit", "--allow-empty", "-qm", "fixture pinned")
        self.git("tag", "-am", "not an official tag", TAGS[0])
        self.pin = self.receipt()
        (self.root / "scripts").mkdir(parents=True)
        shutil.copyfile(SOURCE / "scripts/verify-core-pin.py", self.root / "scripts/verify-core-pin.py")
        self.receipt_path = self.root / "scripts/core-pin.json"
        self.write_receipt()
        gui = self.root / "src-tauri"
        mobile = gui / "crates/mobile-runtime"
        mobile.mkdir(parents=True)
        commit = self.pin["commit"]
        gui_packages = ("zero-api", "zero-config", "zero-rule")
        source = f"git+{CORE_URL}?rev={commit}#{commit}"
        (gui / "Cargo.toml").write_text("[dependencies]\n" + "".join(
            f'{name} = {{ git = "{CORE_URL}", rev = "{commit}" }}\n' for name in gui_packages
        ))
        (gui / "Cargo.lock").write_text("".join(
            f'[[package]]\nname = "{name}"\nsource = "{source}"\n' for name in gui_packages
        ))
        lines = ["[dependencies]\n"]
        for name, path in PACKAGES.items():
            if name == "h2":
                lines.append("[patch.crates-io]\n")
            lines.append(f'{name} = {{ path = "../../../../core/{path}" }}\n')
        (mobile / "Cargo.toml").write_text("".join(lines))

    def receipt(self):
        commit = self.git("rev-parse", "HEAD").decode()
        archive = subprocess.check_output([
            "git", "-C", str(self.core), "-c", "tar.umask=0000",
            "archive", "--format=tar", commit,
        ])
        return {"commit": commit, "tag": TAGS[0], "source_sha256": hashlib.sha256(archive).hexdigest()}

    def write_receipt(self):
        self.receipt_path.write_text(json.dumps(self.pin))

    def verify(self, error=None, *args):
        result = subprocess.run(["python3", str(self.root / "scripts/verify-core-pin.py"), *args],
                                capture_output=True, text=True)
        if error:
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn(error, result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout.strip()

    def test_verified(self):
        self.assertEqual(self.verify(None, "--commit"), self.pin["commit"])
        self.verify()

    def test_missing_receipt(self):
        self.receipt_path.unlink()
        self.verify("authorized Core pin", "--commit")

    def test_pending_receipt(self):
        shutil.copyfile(SOURCE / "scripts/core-pin.json", self.receipt_path)
        self.verify("authorized Core pin", "--commit")

    def test_bad_receipt(self):
        self.pin["commit"] = "feature-not-a-pin"
        self.write_receipt()
        self.verify("full commit", "--commit")

    def test_wrong_tag(self):
        self.pin["tag"] = TAGS[1]
        self.write_receipt()
        self.verify("tag does not resolve")

    def test_missing_tag(self):
        self.pin["tag"] = "fixture-missing"
        self.write_receipt()
        self.verify("tag does not resolve")

    def test_wrong_head(self):
        self.git("checkout", "-q", "--detach", TAGS[1])
        self.verify("HEAD does not match")

    def test_wrong_digest(self):
        self.pin["source_sha256"] = "0" * 64
        self.write_receipt()
        self.verify("source digest does not match")

    def test_tracked_change(self):
        (self.core / "README").write_text("modified\n")
        self.verify("checkout is not clean")

    def test_index_change(self):
        (self.core / "README").write_text("modified\n")
        self.git("add", "README")
        self.verify("checkout is not clean")

    def test_untracked(self):
        (self.core / "untracked").touch()
        self.verify("checkout is not clean")

    def test_ignored(self):
        (self.core / "ignored").touch()
        self.verify("checkout is not clean")

    def test_index_flags(self):
        self.git("update-index", "--assume-unchanged", "README")
        self.verify("index flags")

    def test_gui_manifest_revision(self):
        manifest = self.root / "src-tauri/Cargo.toml"
        manifest.write_text(manifest.read_text().replace(self.pin["commit"], OTHER_REV))
        self.verify("GUI manifest")

    def test_gui_lock_resolved_revision(self):
        lock = self.root / "src-tauri/Cargo.lock"
        lock.write_text(lock.read_text().replace("#" + self.pin["commit"], "#" + OTHER_REV, 1))
        self.verify("GUI lock")

    def test_manifest_path_escape(self):
        manifest = self.root / "src-tauri/crates/mobile-runtime/Cargo.toml"
        manifest.write_text(manifest.read_text().replace("core/vendor/h2", "outside/h2"))
        self.verify("embedded dependency path")

    def test_committed_symlink_escape(self):
        manifest = self.core / "vendor/h2/Cargo.toml"
        outside = self.root.parent / "external.toml"
        manifest.rename(outside)
        manifest.symlink_to(outside)
        self.git("add", ".")
        self.git("commit", "-qm", "fixture symlink")
        self.git("tag", "-fam", "not official", TAGS[0])
        self.pin = self.receipt()
        self.write_receipt()
        self.verify("escapes the Core checkout")

    def test_transitive_dependency_escape(self):
        manifest = self.core / "crates/config/Cargo.toml"
        with manifest.open("a") as out:
            out.write('[dependencies]\nexternal = { path = "../../../outside" }\n')
        self.git("add", ".")
        self.git("commit", "-qm", "fixture transitive path")
        self.git("tag", "-fam", "not official", TAGS[0])
        self.pin = self.receipt()
        self.write_receipt()
        self.verify("Cargo path dependency escapes")

    def test_self_root_symlink(self):
        moved = self.core.with_name("other-checkout")
        self.core.rename(moved)
        self.core.symlink_to(moved, target_is_directory=True)
        self.verify("real sibling directory")


if __name__ == "__main__":
    unittest.main()
