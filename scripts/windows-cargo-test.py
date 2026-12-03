"""Authorize manifest embedding for Cargo's test artifacts, then let Cargo run them."""
import json
import os
from pathlib import Path
import subprocess
import sys


def main(args):
    build_args = args[:args.index("--")] if "--" in args else args
    command = ["cargo", "test", "--no-run", "--message-format=json-render-diagnostics", *build_args]
    executables = []
    with subprocess.Popen(command, stdout=subprocess.PIPE, text=True, encoding="utf-8") as build:
        for line in build.stdout:
            message = json.loads(line)
            if (message["reason"] == "compiler-artifact" and message["profile"]["test"]
                    and message["executable"]):
                executables.append(str(Path(message["executable"]).resolve(strict=True)))
        if build.wait():
            return build.returncode
    if not executables:
        raise RuntimeError("Cargo reported no test executable")
    manifest = Path(os.environ["RUNNER_TEMP"]) / "cargo-test-executables.json"
    manifest.write_text(json.dumps(executables), encoding="utf-8")
    return subprocess.run(["cargo", "test", *args], env={
        **os.environ, "ZNET_CARGO_TEST_ARTIFACTS": str(manifest),
    }).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
