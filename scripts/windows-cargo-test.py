"""Authorize manifest embedding for Cargo's test artifacts, then let Cargo run them."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def collect_artifact(message, executables):
    if (message["reason"] == "compiler-artifact" and message["profile"]["test"]
            and message["executable"]):
        executables.append(str(Path(message["executable"]).resolve(strict=True)))


def release_lib_tests(args, directory):
    # A separate --no-run can make Cargo optimize gui twice. Cargo emits
    # build-finished before launching its runners; never parse test output
    # as artifact authorizations.
    manifest = directory / "executables.json"
    pending = manifest.with_suffix(".pending")
    pending.touch()
    command = ["cargo", "test", "--message-format=json-render-diagnostics", *args]
    env = {**os.environ, "ZNET_CARGO_TEST_ARTIFACTS": str(manifest),
           "ZNET_CARGO_MANIFEST_WRITER": str(os.getpid())}
    with subprocess.Popen(command, stdout=subprocess.PIPE, env=env) as cargo:
        try:
            executables = []
            for line in cargo.stdout:
                message = json.loads(line)
                if message["reason"] == "build-finished":
                    if message["success"] and executables:
                        pending.write_text(json.dumps(executables), encoding="utf-8")
                        pending.replace(manifest)
                    break
                collect_artifact(message, executables)
        finally:
            pending.unlink(missing_ok=True)
        for line in cargo.stdout:
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
        status = cargo.wait()
        if not status and not manifest.exists():
            raise RuntimeError("Cargo reported no successful test build")
        return status


def main(args):
    build_args = args[:args.index("--")] if "--" in args else args
    if "--release" in build_args and "--lib" in build_args:
        with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as directory:
            return release_lib_tests(args, Path(directory))
    command = ["cargo", "test", "--no-run", "--message-format=json-render-diagnostics", *build_args]
    executables = []
    with subprocess.Popen(command, stdout=subprocess.PIPE, text=True, encoding="utf-8") as build:
        for line in build.stdout:
            collect_artifact(json.loads(line), executables)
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
