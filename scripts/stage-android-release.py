"""Archive unstripped inputs for the selected Release ABIs by Build ID."""
import importlib.util
from pathlib import Path
import sys


SPEC = importlib.util.spec_from_file_location("android_package_verifier", Path(__file__).with_name("verify-debug-android-apk.py"))
PACKAGE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PACKAGE)
LIBRARIES = {"libgui_lib.so", "libznet_mobile_runtime.so"}


def stage(main, symbols, abis):
    # AGP strips the package copies. Tauri's GUI input can be a symlink.
    inputs = main / "jniLibs"
    if not abis or any(not abi or abi in (".", "..") or Path(abi).name != abi for abi in abis):
        raise ValueError("Expected Release ABI filters")
    for abi in abis:
        for name in sorted(LIBRARIES):
            source = inputs / abi / name
            payload = source.read_bytes()
            if not PACKAGE.has_static_symbols(payload):
                raise ValueError(f"Expected unstripped Release input: {source}")
            identity = PACKAGE.verify_elf_build_id_and_unwind(payload)
            archive = symbols / abi / identity / name
            archive.parent.mkdir(parents=True, exist_ok=True)
            if archive.exists():
                if archive.read_bytes() != payload:
                    raise ValueError(f"Conflicting archive for Build ID {identity}")
            else:
                temporary = archive.with_suffix(".tmp")
                temporary.write_bytes(payload)
                temporary.replace(archive)


if __name__ == "__main__":
    stage(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:])
