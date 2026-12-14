"""Exercise the Release wrapper without building the desktop workspace."""
import io
import json
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch


main = runpy.run_path(str(Path(__file__).with_name("windows-cargo-test.py")))["main"]
ARGS = "--release --manifest-path src-tauri/Cargo.toml --locked --lib subscription_ -j 1 -- --test-threads=1".split()


class ReleaseTests(unittest.TestCase):
    def test_one_build_and_only_cargo_test_artifacts(self):
        with tempfile.TemporaryDirectory() as root, patch.dict("os.environ", RUNNER_TEMP=root), \
                patch("subprocess.Popen") as spawn, patch("sys.stdout", new=io.TextIOWrapper(io.BytesIO())):
            def artifact(name, test=True):
                path = Path(root, name)
                path.touch()
                return json.dumps({"reason": "compiler-artifact", "profile": {"test": test},
                                   "executable": str(path)}).encode() + b"\n"

            def output():
                self.assertNotIn("--no-run", spawn.call_args.args[0])
                yield artifact("other.exe", False)
                yield artifact("gui.exe")
                yield artifact("core.exe")
                yield b'{"reason":"build-finished","success":true}\n'
                yield artifact("from-test-output.exe")
                manifest = Path(spawn.call_args.kwargs["env"]["ZNET_CARGO_TEST_ARTIFACTS"])
                self.assertEqual(json.loads(manifest.read_text()),
                                 [str(Path(root, name).resolve()) for name in ("gui.exe", "core.exe")])

            cargo = spawn.return_value.__enter__.return_value
            cargo.stdout = output()
            cargo.wait.return_value = 101
            self.assertEqual(main(ARGS), 101)
            self.assertEqual(spawn.call_count, 1)
            self.assertEqual(spawn.call_args.args[0],
                             ["cargo", "test", "--message-format=json-render-diagnostics", *ARGS])

    def test_missing_artifacts_fail_closed(self):
        with tempfile.TemporaryDirectory() as root, patch.dict("os.environ", RUNNER_TEMP=root), \
                patch("subprocess.Popen") as spawn:
            cargo = spawn.return_value.__enter__.return_value
            cargo.stdout = iter([b'{"reason":"build-finished","success":true}\n'])
            cargo.wait.return_value = 0
            with self.assertRaises(RuntimeError):
                main(ARGS)


if __name__ == "__main__":
    unittest.main()
