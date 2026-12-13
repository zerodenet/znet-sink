"""Prepare generated Release sources without modifying Tauri or Cargo outputs."""
import importlib.util
import json
from pathlib import Path
import sys


SPEC = importlib.util.spec_from_file_location("android_package_verifier", Path(__file__).with_name("verify-debug-android-apk.py"))
PACKAGE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PACKAGE)
LIBRARIES = {"libgui_lib.so", "libznet_mobile_runtime.so"}


def stage(main, assets, symbols):
    # AGP strips the package copies. Tauri's GUI input can be a symlink.
    inputs = main / "jniLibs"
    abis = {p.parent for p in inputs.glob("*/*.so")}
    if not abis:
        raise ValueError("No Release JNI libraries")
    for abi in sorted(abis):
        for name in sorted(LIBRARIES):
            source = abi / name
            payload = source.read_bytes()
            if not PACKAGE.has_static_symbols(payload):
                raise ValueError(f"Expected unstripped Release input: {source}")
            identity = PACKAGE.verify_elf_build_id_and_unwind(payload)
            archive = symbols / abi.name / identity / name
            archive.parent.mkdir(parents=True, exist_ok=True)
            archive.write_bytes(payload)

    # Override only the generated Release asset; android dev keeps its URL.
    config = json.loads((main / "assets/tauri.conf.json").read_text(encoding="utf-8"))
    config["build"].pop("devUrl", None)
    assets.mkdir(parents=True, exist_ok=True)
    (assets / "tauri.conf.json").write_text(
        json.dumps(config, ensure_ascii=False, separators=(",", ":")), encoding="utf-8"
    )


if __name__ == "__main__":
    stage(*map(Path, sys.argv[1:]))
