#!/usr/bin/env python3
"""Package the four verified debug APKs from input/ into dist/ in the CI final job."""

import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import tempfile
import zipfile


ROOT = Path(__file__).resolve().parents[1]
TARGETS = {
    "arm64-v8a": "aarch64-linux-android",
    "armeabi-v7a": "armv7-linux-androideabi",
    "x86": "i686-linux-android",
    "x86_64": "x86_64-linux-android",
}
NOTICE = "assets/license-inventory.native.json"
SIGNATURE = re.compile(r"META-INF/(?:MANIFEST\.MF|[^/]+\.(?:SF|RSA|DSA|EC)|SIG-[^/]+)", re.I)
APP_ID = "org.zerodenet.znetsink.debug"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, text=True, stdout=subprocess.PIPE, **kwargs).stdout


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def inspect(tools, apk, abis):
    badging = run(tools / "aapt", "dump", "badging", apk)
    package = re.findall(r"^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'", badging, re.M)
    minimum = re.findall(r"^sdkVersion:'(\d+)'$", badging, re.M)
    native = re.findall(r"^native-code:(.*)$", badging, re.M)
    if len(package) != 1 or package[0][0] != APP_ID or minimum != ["24"]:
        raise ValueError(f"Unexpected package or minimum API in {apk}: {package}, {minimum}")
    if len(native) != 1 or sorted(re.findall(r"'([^']+)'", native[0])) != sorted(abis):
        raise ValueError(f"Unexpected ABIs in {apk}: {native}")
    return package[0]


def copy_entry(source, output, entry):
    # Recreate headers without old alignment padding. zipalign adds fresh padding.
    info = zipfile.ZipInfo(entry.filename, entry.date_time)
    info.compress_type = entry.compress_type
    info.external_attr = entry.external_attr
    with source.open(entry) as src, output.open(info, "w") as dst:
        shutil.copyfileobj(src, dst, 1024 * 1024)


def assemble(inputs, unsigned):
    # One complete Android shell, with the actual native payload from every target.
    # Rewriting the ZIP discards the old APK signing block as well as v1 signatures.
    library_names = None
    with zipfile.ZipFile(unsigned, "w", allowZip64=False) as output:
        for index, (abi, apk) in enumerate(inputs.items()):
            with zipfile.ZipFile(apk) as source:
                names = set(source.namelist())
                if len(names) != len(source.infolist()):
                    raise ValueError(f"Duplicate ZIP entry in {apk}")
                target = json.loads(source.read(NOTICE))["target"]
                if (target["platform"], target["profile"], target["triple"]) != (
                    "android", "debug", TARGETS[abi]
                ):
                    raise ValueError(f"Mismatched notice inventory in {apk}")
                prefix = f"lib/{abi}/"
                libraries = set()
                for entry in source.infolist():
                    name = entry.filename
                    if entry.is_dir() or SIGNATURE.fullmatch(name):
                        continue
                    if name.startswith("lib/"):
                        if not name.startswith(prefix):
                            raise ValueError(f"Unexpected native entry in {apk}: {name}")
                        if name.endswith(".so"):
                            libraries.add(name[len(prefix):])
                    elif index:
                        continue
                    copy_entry(source, output, entry)
                if not {"libgui_lib.so", "libznet_mobile_runtime.so"} <= libraries:
                    raise ValueError(f"Missing native libraries in {apk}")
                if library_names is not None and library_names != libraries:
                    raise ValueError(f"Inconsistent native library set in {apk}")
                library_names = libraries

                if len(inputs) > 1:
                    # The app's fixed asset is hash-checked against one Cargo target.
                    # Preserve it and expose all original proofs without merging hashes.
                    path = f"assets/notices/{abi}/license-inventory.native.json"
                    if path in output.NameToInfo:
                        raise ValueError(f"Conflicting notice path: {path}")
                    output.writestr(path, source.read(NOTICE), zipfile.ZIP_DEFLATED)


def package(tools, work, version):
    inputs = {abi: ROOT / "input" / abi / "app-universal-debug.apk" for abi in TARGETS}
    identities = {inspect(tools, apk, [abi]) for abi, apk in inputs.items()}
    if len(identities) != 1:
        raise ValueError(f"Input package versions disagree: {identities}")
    identity = identities.pop()
    key = work / "debug.p12"
    unlock = secrets.token_hex(32)
    run("keytool", "-genkeypair", "-noprompt", "-keystore", key, "-storetype", "PKCS12",
        "-storepass:env", "APK_STORE_PASSWORD", "-alias", "androiddebugkey",
        "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000",
        "-dname", "CN=Android Debug,O=Android,C=US",
        env={**os.environ, "APK_STORE_PASSWORD": unlock})

    artifacts = work / "artifacts"
    artifacts.mkdir()
    checksums = []
    signer = None
    for label in [*inputs, "universal"]:
        selected = inputs if label == "universal" else {label: inputs[label]}
        unsigned = work / "unsigned.apk"
        aligned = work / "aligned.apk"
        suffix = "" if label == "universal" else f"-{label}"
        apk = artifacts / f"ZNet-Sink-{version}{suffix}.apk"
        assemble(selected, unsigned)
        run(tools / "zipalign", "-f", "-P", "16", "4", unsigned, aligned)
        run(tools / "apksigner", "sign", "--ks", key, "--ks-key-alias", "androiddebugkey",
            "--ks-pass", "stdin", "--v4-signing-enabled", "false", "--out", apk, aligned,
            input=unlock + "\n")
        run(tools / "zipalign", "-c", "-P", "16", "4", apk)
        result = run(tools / "apksigner", "verify", "--print-certs", apk)
        certs = re.findall(r"^Signer #\d+ certificate SHA-256 digest: ([0-9a-fA-F]{64})$", result, re.M)
        if len(certs) != 1 or (signer is not None and signer != certs[0]):
            raise ValueError(f"Unexpected signing certificate for {apk.name}")
        signer = certs[0]
        if inspect(tools, apk, selected) != identity:
            raise ValueError(f"Package identity changed for {apk.name}")
        checksum = f"{sha256(apk)}  {apk.name}\n"
        checksums.append(checksum)
        print(f"{identity[0]} versionCode={identity[1]} versionName={identity[2]} "
              f"minApi=24 abis={','.join(selected)} SHA256={checksum.strip()}")
    (artifacts / "SHA256SUMS").write_text("".join(checksums), encoding="utf-8")
    return artifacts


def main():
    version = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["version"]
    if not re.fullmatch(r"[0-9][0-9A-Za-z.+-]*", version):
        raise ValueError("Invalid package.json version")
    tools = Path(os.environ["ANDROID_HOME"]) / "build-tools" / "35.0.0"
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="apk-") as temp:
        artifacts = package(tools, Path(temp), version)
        dist = ROOT / "dist"
        dist.mkdir(exist_ok=True)
        for path in [*sorted(artifacts.glob("*.apk")), artifacts / "SHA256SUMS"]:
            shutil.copyfile(path, dist / path.name)


if __name__ == "__main__":
    main()
