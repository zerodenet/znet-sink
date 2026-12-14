"""Cross-check the verified unsigned package against this build, not the latest archive."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile


APP = Path('src-tauri/gen/android/app')


def sha(path):
    digest = hashlib.sha256()
    with path.open('rb') as file:
        for block in iter(lambda: file.read(1024 * 1024), b''):
            digest.update(block)
    return digest.hexdigest()


def exports(path):
    output = subprocess.check_output(['llvm-nm', '-D', '--defined-only', path], text=True)
    return sorted(line.split()[-1] for line in output.splitlines() if line.strip())


def audit_library(apk, key, info, out):
    relative = Path(key).relative_to('lib')
    name = relative.name
    source = Path(os.environ['CARGO_TARGET_DIR']) / 'aarch64-linux-android/release' / name
    staged = APP / 'src/main/jniLibs' / relative
    symbols = Path(os.environ['ZNET_RELEASE_SYMBOLS']) / 'universalRelease'
    archive = symbols / relative.parent / info['buildId'] / name
    if not sha(source) == sha(staged) == sha(archive) == info['sourceSha256']:
        raise ValueError(f'{name}: Cargo, staging and symbol archive differ')
    frozen = out / 'symbols' / info['buildId'] / name
    frozen.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(archive, frozen)
    packed = out / ('packed-' + name)
    with apk.open(key) as entry, packed.open('wb') as dest:
        shutil.copyfileobj(entry, dest)
    reference = out / name
    subprocess.run(['llvm-strip', '--strip-unneeded', '-o', reference, source], check=True)
    stripped = APP / 'build/intermediates/stripped_native_libs/universalRelease'
    intermediate, = stripped.rglob(str(relative))
    if not sha(packed) == sha(reference) == sha(intermediate):
        raise ValueError(f'{name}: APK differs from independent or Gradle strip')
    definitions = exports(source)
    if definitions != exports(packed):
        raise ValueError(f'{name}: exported symbols changed')
    for path, kind in ((source, 'source'), (packed, 'apk')):
        headers = subprocess.check_output(['llvm-readelf', '-hnlWdS', path], text=True)
        (out / f'{name}.{kind}.elf').write_text(headers)
        if 'AArch64' not in headers or 'Build ID: ' + info['buildId'] not in headers:
            raise ValueError(f'{name}: ELF identity mismatch')
    return dict(info, sourceBytes=source.stat().st_size, packedBytes=packed.stat().st_size,
                zipBytes=apk.getinfo(key).compress_size, packedSha256=sha(packed),
                jni=sum(symbol.startswith('Java_') for symbol in definitions))


def unit_results(out):
    counts = {}
    for root, task in ((APP, 'testUniversalReleaseUnitTest'),
                       (Path('src-tauri/crates/native-io/android'), 'testReleaseUnitTest')):
        counts[task] = 0
        for file in (root / 'build/test-results' / task).glob('TEST-*.xml'):
            suite = ET.parse(file).getroot()
            if any(int(suite.attrib[key]) for key in ('failures', 'errors', 'skipped')):
                raise ValueError(f'Incomplete unit tests: {file.name}')
            counts[task] += int(suite.attrib['tests'])
            shutil.copyfile(file, out / file.name)
        if not counts[task]:
            raise ValueError(f'Missing unit tests: {task}')
    return counts


def audit(path, out):
    verified = json.loads((out / 'unsigned-verification.json').read_text())
    if not verified['unsigned'] or sha(path) != verified['sha256']:
        raise ValueError('Unsigned package changed')
    props = dict(line.split('=', 1) for line in (APP / 'tauri.properties').read_text().splitlines() if '=' in line)
    name = json.loads(Path('package.json').read_text())['version']
    code = props['tauri.android.versionCode']
    badging = (out / 'package-badging.txt').read_text().splitlines()
    manifest = (out / 'package-manifest.txt').read_text()
    if (name != props['tauri.android.versionName'] or int(code) < 3 or
            not badging[0].startswith(f"package: name='org.zerodenet.znetsink' versionCode='{code}' versionName='{name}'") or
            "sdkVersion:'24'" not in badging or "targetSdkVersion:'36'" not in badging or
            re.search(r'android:debuggable[^\n]*?(?:0xffffffff|true)\b', manifest)):
        raise ValueError('Unexpected Android release manifest or version')
    with zipfile.ZipFile(path) as apk, (out / 'zip.tsv').open('w') as listing:
        for item in apk.infolist():
            print(item.filename, item.file_size, item.compress_size, item.compress_type, sep='\t', file=listing)
        libs = {key: audit_library(apk, key, info, out) for key, info in verified['nativeElf'].items()}
    report = dict(name=name, code=code, apk=verified['sha256'], bytes=path.stat().st_size,
                  libs=libs, tests=unit_results(out))
    (out / 'audit.json').write_text(json.dumps(report, indent=2))


if __name__ == '__main__':
    audit(Path(sys.argv[1]), Path(os.environ['RUNNER_TEMP']))
