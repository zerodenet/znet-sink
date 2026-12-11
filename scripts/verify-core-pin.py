#!/usr/bin/env python3
"""Fail closed before a host build can resolve the GUI or embedded Core."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parent.parent
CORE_URL = "https://github.com/zerodenet/core.git"
GUI = {"zero-api", "zero-config", "zero-rule"}
RUNTIME = {
    "zero-api": "crates/api",
    "zero-config": "crates/config",
    "zero-engine": "crates/engine",
    "zero-proxy": "crates/proxy",
}
VENDOR = {
    "h2": "vendor/h2",
    "rustls": "vendor/rustls",
    "openssl-sys": "vendor/openssl-sys-0.9.117-openssl4",
    "quinn": "vendor/quinn",
    "quinn-proto": "vendor/quinn-proto",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def git(root, *args):
    return subprocess.check_output(
        ["git", "--no-replace-objects", "-C", str(root), "-c", "core.fsmonitor=false",
         "-c", "core.filemode=true", *args],
        stderr=subprocess.DEVNULL,
    )


def load_pin():
    path = ROOT / "scripts/core-pin.json"
    require(path.is_file(), "no authorized Core pin; see scripts/core-pin.md")
    pin = json.loads(path.read_text())
    require(isinstance(pin, dict) and pin.keys() == {"commit", "tag", "source_sha256"},
            "invalid Core pin receipt fields")
    commit, tag, digest = (pin[k] for k in ("commit", "tag", "source_sha256"))
    require(None not in (commit, tag, digest), "no authorized Core pin; see scripts/core-pin.md")
    require(isinstance(commit, str) and re.fullmatch(r"[0-9a-f]{40}", commit), "expected a full commit SHA")
    require(isinstance(tag, str) and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._/-]*", tag), "invalid release tag")
    git(ROOT, "check-ref-format", f"refs/tags/{tag}")
    require(isinstance(digest, str) and re.fullmatch(r"[0-9a-f]{64}", digest), "invalid source SHA-256")
    return commit, tag, digest


def toml(path):
    with path.open("rb") as file:
        return tomllib.load(file)


def dependency_tables(data):
    for scope in (data, data.get("workspace", {}), *data.get("target", {}).values()):
        for kind in ("dependencies", "build-dependencies", "dev-dependencies"):
            yield scope.get(kind, {})
    yield from data.get("patch", {}).values()
    yield data.get("replace", {})


def verify_gui(commit):
    gui = ROOT / "src-tauri"
    manifest = toml(gui / "Cargo.toml")
    for name in GUI:
        spec = manifest.get("dependencies", {}).get(name)
        require(isinstance(spec, dict) and spec.get("git") == CORE_URL and spec.get("rev") == commit
                and spec.get("package", name) == name and not spec.keys() & {"path", "branch", "tag"},
                f"GUI manifest must pin {name} to the authorized Core commit")
    for spec_map in dependency_tables(manifest):
        for name, spec in spec_map.items():
            if name in GUI or (isinstance(spec, dict) and
                               (spec.get("package") in GUI or spec.get("git") == CORE_URL)):
                require(isinstance(spec, dict) and spec.get("git") == CORE_URL and spec.get("rev") == commit
                        and not spec.keys() & {"path", "branch", "tag"}, "GUI manifest has another Core binding")
    expected = f"git+{CORE_URL}?rev={commit}#{commit}"
    checked = set()
    for package in toml(gui / "Cargo.lock")["package"]:
        name, source = package["name"], package.get("source", "")
        if name.startswith("zero-") or source.startswith(f"git+{CORE_URL}"):
            require(source == expected, "GUI lock Core source does not match pin")
            checked.add(name)
    require(GUI <= checked, "GUI lock is missing required Core packages")


def verify_runtime(core):
    manifest = ROOT / "src-tauri/crates/mobile-runtime/Cargo.toml"
    data = toml(manifest)
    expected = {name: (data.get("dependencies", {}), path) for name, path in RUNTIME.items()}
    expected.update({name: (data.get("patch", {}).get("crates-io", {}), path) for name, path in VENDOR.items()})
    for name, (table, path) in expected.items():
        spec = table.get(name)
        require(isinstance(spec, dict) and isinstance(spec.get("path"), str)
                and spec.get("package", name) == name and not spec.keys() & {"git", "branch", "tag", "rev"}
                and (manifest.parent / spec["path"]).resolve() == core / path,
                f"embedded dependency path mismatch for {name}")
        package = core / path / "Cargo.toml"
        require(package.resolve() == package and package.is_file() and toml(package)["package"]["name"] == name,
                f"embedded dependency path does not contain the expected manifest for {name}")
    for table in dependency_tables(data):
        for name, spec in table.items():
            if name in expected or (isinstance(spec, dict) and
                                    ("path" in spec or spec.get("package") in expected)):
                require(name in expected and table is expected[name][0], "unexpected embedded dependency path or override")


def inside_core(core, path):
    resolved = path.resolve()
    return resolved.is_relative_to(core) and resolved.relative_to(core).parts[:1] != (".git",)


def verify_source_tree(core, commit):
    for entry in git(core, "ls-tree", "-rz", commit).split(b"\0")[:-1]:
        meta, name = entry.split(b"\t", 1)
        path = core / os.fsdecode(name)
        mode, kind, oid = meta.split()
        require(kind == b"blob", "Core submodules are not covered by the source receipt")
        require(inside_core(core, path), "tracked path escapes the Core checkout")
        # Check bytes consumed by the build, not only Git's stat cache or clean filters.
        require(path.is_symlink() == (mode == b"120000"), "Core tracked file type does not match pin")
        content = os.fsencode(os.readlink(path)) if path.is_symlink() else path.read_bytes()
        blob = hashlib.sha1(f"blob {len(content)}\0".encode(), usedforsecurity=False)
        blob.update(content)
        require(blob.hexdigest().encode() == oid, "Core tracked file bytes do not match pin")
        if path.name == "Cargo.toml":
            for table in dependency_tables(toml(path)):
                for spec in table.values():
                    if isinstance(spec, dict) and "path" in spec:
                        require(inside_core(core, path.parent / spec["path"]),
                                "Cargo path dependency escapes the Core checkout")


def verify_checkout(commit, tag, digest):
    core = ROOT.parent / "core"
    require(core.is_dir() and not core.is_symlink(), "expected a real sibling directory named core")
    require(Path(os.fsdecode(git(core, "rev-parse", "--show-toplevel").rstrip(b"\n"))).resolve() == core,
            "sibling Core is not its own Git checkout")
    require(git(core, "rev-parse", "--verify", "HEAD").strip().decode() == commit, "Core HEAD does not match pin")
    try:
        tagged = git(core, "rev-parse", "--verify", f"refs/tags/{tag}^{{commit}}").strip().decode()
    except subprocess.CalledProcessError:
        tagged = None
    require(tagged == commit, "official tag does not resolve to the pinned commit")
    flags = git(core, "ls-files", "-v", "-z").split(b"\0")[:-1]
    require(all(entry.startswith(b"H ") for entry in flags), "Core index flags mask checkout contents")
    require(not git(core, "status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignored=matching",
                    "--ignore-submodules=none"), "Core checkout is not clean (tracked, staged, untracked or ignored files)")
    verify_source_tree(core, commit)
    actual = hashlib.sha256(git(core, "-c", "tar.umask=0000", "archive", "--format=tar", commit)).hexdigest()
    require(actual == digest, "Core source digest does not match pin")
    verify_runtime(core)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--commit", action="store_true", help="print the checked receipt SHA for CI checkout")
    args = parser.parse_args()
    try:
        commit, tag, digest = load_pin()
        if args.commit:
            print(commit)
        else:
            verify_checkout(commit, tag, digest)
            verify_gui(commit)
            print(f"Core pin verified: {commit} {tag} sha256:{digest}")
    except subprocess.CalledProcessError:
        sys.exit("Core pin rejected: Git could not verify the pin or checkout")
    except (OSError, ValueError, KeyError, TypeError, AttributeError, RuntimeError) as exc:
        # Parser errors and paths can contain local data; emit only our own diagnostics.
        detail = str(exc) if type(exc) is ValueError else "unreadable or invalid pin, checkout, or Cargo inputs"
        sys.exit(f"Core pin rejected: {detail}")


if __name__ == "__main__":
    main()
