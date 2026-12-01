"""Exercise the workflow's CLI against actual Git histories."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest


SCRIPT = Path(__file__).resolve().with_name("ci-change-scope.py")


class ChangeScope(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name)
        self.git("init", "-q", "--initial-branch=develop")
        self.git("config", "user.email", "ci@example.test")
        self.git("config", "user.name", "CI fixture")
        self.write("README.md", "# Home\n")
        self.write("docs/gui/reference.md", "# Reference\n")
        self.write(".engineering/verification.md", "# Verification\n")
        self.write("src/config.ts", "export const version = 1;\n")
        self.base = self.commit()

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True).strip()

    def write(self, path, body):
        path = self.repo / path
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_text(body, encoding="utf-8")

    def commit(self):
        self.git("add", "--all")
        self.git("commit", "-qm", "fixture change")
        return self.git("rev-parse", "HEAD")

    def scope(self, before, after, event="push"):
        output = self.repo / ".git" / "test-output"
        output.unlink(missing_ok=True)
        result = subprocess.run(
            [sys.executable, str(SCRIPT), "--event", event, "--before", before,
             "--after", after, "--output", str(output), "--validate-docs"],
            cwd=self.repo, text=True, capture_output=True,
        )
        return output.read_text().strip(), result

    def assertScope(self, expected, before, after, event="push"):
        scope, result = self.scope(before, after, event)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(scope, f"scope={expected}")

    def test_documentation_add_modify_delete_and_relative_link(self):
        self.write("README.md", "# Home  \n[Reference](docs/gui/reference.md#reference)\n")
        self.write("docs/new guide.md", "[Home](../README.md)\n")
        self.git("rm", ".engineering/verification.md")
        self.assertScope("docs", self.base, self.commit())

    def test_mixed_change_and_markdown_named_build_input(self):
        self.write("README.md", "# New title\n")
        self.write("src/config.ts", "export const version = 2;\n")
        self.assertScope("full", self.base, self.commit())
        before = self.git("rev-parse", "HEAD")
        self.write("docs/releases/v0.0.1.md", "# Release input\n")
        self.assertScope("full", before, self.commit())

    def test_unknown_path_and_executable_markdown_use_normal_ci(self):
        self.write("src/README.md", "# Not allowlisted\n")
        before = self.commit()
        self.assertScope("full", self.base, before)
        os.chmod(self.repo / "README.md", 0o755)
        self.assertScope("full", before, self.commit())

    def test_rename_cannot_hide_a_code_deletion(self):
        self.git("mv", "src/config.ts", "docs/config.md")
        self.assertScope("full", self.base, self.commit())

    def test_manual_unknown_and_empty_ranges_use_normal_ci(self):
        self.write("README.md", "# New title\n")
        head = self.commit()
        self.assertScope("full", self.base, head, "workflow_dispatch")
        self.assertScope("full", "f" * 40, head)
        self.assertScope("full", "0" * 40, head)
        self.assertScope("full", head, head)

    def test_pull_request_merge_uses_event_base_and_full_diff(self):
        self.git("switch", "-qc", "guide")
        self.write("README.md", "# Guide\n")
        pr_head = self.commit()
        self.git("switch", "-q", "develop")
        self.write("src/config.ts", "export const version = 3;\n")
        base = self.commit()
        self.git("merge", "--no-ff", "--no-edit", pr_head)
        head = self.git("rev-parse", "HEAD")
        self.assertScope("docs", base, head, "pull_request")
        self.assertScope("full", self.base, head, "pull_request")

    def test_added_broken_link_fails_the_docs_check(self):
        self.write("docs/gui/reference.md", "[Missing](./does-not-exist.md#section)\n")
        scope, result = self.scope(self.base, self.commit())
        self.assertEqual(scope, "scope=docs")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing repository link target", result.stderr)

    def test_existing_broken_link_and_fenced_example_do_not_block_new_docs(self):
        self.write("README.md", "[Legacy](./legacy.md)\n")
        before = self.commit()
        self.write("README.md", "# Title\n[Legacy](./legacy.md)\n```md\n[Example](./example.md)\n```\n")
        self.assertScope("docs", before, self.commit())


if __name__ == "__main__":
    unittest.main()
