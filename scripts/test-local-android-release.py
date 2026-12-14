"""Local release fixtures, including a dependency-free offline pnpm run."""

import json
import os
import shlex
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


ENTRY = Path(__file__).resolve().with_name('local-android-release.py')


class Release(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.repo = self.root / 'client'
        self.repo.mkdir()
        subprocess.run(['git', 'init', '-q'], cwd=self.repo, check=True)
        (self.repo / '.gitignore').write_text('build/\nnode_modules/\n')
        (self.repo / 'node_modules').mkdir()
        (self.repo / 'src').mkdir()
        (self.repo / 'src/page').write_text('one')
        (self.repo / 'pnpm-lock.yaml').write_text('locked')
        subprocess.run(['git', 'add', '.'], cwd=self.repo, check=True)
        self.cache = self.root / 'state'
        self.env = dict(PATH=f'{self.root}:/usr/bin:/bin', HOME=str(self.root),
                        ZNET_RELEASE_CACHE=str(self.cache), CARGO_BUILD_JOBS='1')
        for name in ('pnpm', 'node'):
            tool = self.root / name
            tool.write_text('''#!/bin/sh
set -eu
if [ "$1" = --version ]; then echo v1; exit; fi
test "$1" = build
test "$NODE_ENV" = production
test -z "${UNRELATED:-}"
echo build >> ../calls
mkdir -p build
echo rebuilt > build/index.html
test ! -f ../fail
if test -f ../edit; then echo changed > src/page; fi
echo '{}' > build/license-inventory.frontend.json
echo '{}' > build/product-composition.json
''')
            tool.chmod(0o700)

    def invoke(self, *args, ok=True):
        p = subprocess.run([sys.executable, ENTRY, *args], cwd=self.repo, env=self.env,
                           capture_output=True, text=True)
        self.assertEqual(p.returncode == 0, ok, p.stderr)
        return p.stdout

    def test_receipt(self):
        state = self.repo / 'node_modules/.pnpm-workspace-state-v1.json'
        state.write_text('{"lastValidatedTimestamp":1,"settings":{}}')
        self.assertIn('miss', self.invoke('frontend'))
        state.write_text('{"lastValidatedTimestamp":2,"settings":{}}')
        self.env['UNRELATED'] = 'ignored'
        (self.repo / 'node_modules/.vite-temp').mkdir()
        source = self.repo / 'src/page'
        source.touch()
        self.assertIn('hit', self.invoke('frontend'))
        self.assertEqual((self.root / 'calls').read_text(), 'build\n')
        state.write_text('{"lastValidatedTimestamp":2,"settings":{"dev":true}}')
        self.assertIn('miss', self.invoke('frontend'))
        timestamp = source.stat().st_mtime_ns
        source.write_text('two')
        os.utime(source, ns=(timestamp, timestamp))
        self.assertIn('miss', self.invoke('frontend'))
        for path in ('src/new', 'pnpm-lock.yaml', 'node_modules/dep', 'package.json',
                     'build/index.html', 'build/license-inventory.frontend.json'):
            (self.repo / path).write_text('changed')
            self.assertIn('miss', self.invoke('frontend'), path)
        self.env['ZNET_PRODUCT'] = 'other'
        self.assertIn('miss', self.invoke('frontend'))
        (self.root / 'node').write_text('#!/bin/sh\necho v2\n')
        self.assertIn('miss', self.invoke('frontend'))

    @unittest.skipUnless(shutil.which('pnpm') and shutil.which('node'), 'needs pnpm and node')
    def test_nested_pnpm(self):
        self.env.update(PATH=os.environ['PATH'], npm_config_offline='true',
                        npm_config_store_dir=str(self.cache / 'pnpm-store'))
        for name in ('node', 'pnpm'):
            if Path(shutil.which(name)).resolve().name == 'volta-shim':
                pinned = subprocess.check_output(['volta', 'which', name], text=True).strip()
                self.env['PATH'] = str(Path(pinned).parent) + os.pathsep + self.env['PATH']
        command = shlex.join([sys.executable, str(ENTRY), 'frontend'])
        (self.repo / 'package.json').write_text(json.dumps({'scripts': {
            'nested': 'echo "$PATH" > ../nested-path && ' + command,
            'build': 'mkdir -p build && echo build >> ../calls && '
                     'touch build/index.html build/license-inventory.frontend.json '
                     'build/product-composition.json'}}))
        self.assertIn('miss', self.invoke('frontend'))
        nested = subprocess.run(['pnpm', 'run', 'nested'], cwd=self.repo, env=self.env,
                                text=True, capture_output=True, check=True)
        self.assertIn('node_modules/.bin', (self.root / 'nested-path').read_text())
        self.assertIn('frontend hit', nested.stdout)
        self.assertIn('hit', self.invoke('frontend'))
        self.assertEqual((self.root / 'calls').read_text(), 'build\n')

    def test_tool_identity_and_evidence(self):
        self.invoke('frontend')
        for tool in ('node', 'pnpm'):
            with (self.root / tool).open('a') as stream:
                stream.write('# different bytes, same version\n')
            self.assertIn('miss', self.invoke('frontend'))
        (self.repo / 'android-host-evidence').mkdir()
        self.invoke('frontend', ok=False)

    def test_retry(self):
        edit = self.root / 'edit'
        edit.touch()
        self.invoke('frontend', ok=False)
        self.assertFalse((self.cache / 'frontend.sha256').exists())
        edit.unlink()
        self.invoke('frontend')
        (self.repo / 'build/index.html').unlink()
        failure = self.root / 'fail'
        failure.touch()
        self.invoke('frontend', ok=False)
        self.assertFalse((self.cache / 'frontend.sha256').exists())
        failure.unlink()
        self.assertIn('miss', self.invoke('frontend'))
        self.assertIn('hit', self.invoke('frontend'))
        (self.cache / 'frontend.sha256').write_bytes(b'\xff')
        self.assertIn('miss', self.invoke('frontend'))
        (self.repo / 'node_modules/broken').symlink_to(self.root / 'node')
        self.invoke('frontend', ok=False)
        (self.repo / 'node_modules/broken').unlink()
        (self.repo / '.env.local').touch()
        self.invoke('frontend', ok=False)

    def test_driver(self):
        command = ['run', 'sh', '-ec', '''
test "$CARGO_BUILD_JOBS" = 1
test "$CARGO_NET_OFFLINE" = true
test "$CARGO_HOME" = "$ZNET_RELEASE_CACHE/cargo"
test "$GRADLE_USER_HOME" = "$ZNET_RELEASE_CACHE/gradle"
test "$npm_config_store_dir" = "$ZNET_RELEASE_CACHE/pnpm-store"
''']
        self.invoke(*command)
        self.invoke('run', 'false', ok=False)
        self.invoke(*command)
        self.repo = self.root / 'another'
        self.repo.mkdir()
        self.invoke(*command)
        self.env['ZNET_RELEASE_CACHE'] = str(self.repo / 'unsafe')
        self.invoke(*command, ok=False)

    def test_release_entry(self):
        self.env['CARGO_TARGET_DIR'] = str(self.repo / 'target')
        (self.repo / 'scripts').mkdir()
        driver = self.repo / 'scripts/local-android-release.sh'
        driver.write_text('''set -eu
test "$CARGO_NET_OFFLINE" = true
test "$HUSKY" = 0
test "$HOME" = "$ZNET_RELEASE_CACHE/home"
test "$CARGO_BUILD_JOBS" = 1
echo evidence > "$RUNNER_TEMP/run.log"
''')
        self.invoke('release', ok=False)
        self.env['CARGO_TARGET_DIR'] = str(self.root / 'target')
        self.invoke('release')
        self.invoke('release')
        self.assertEqual(len(list(self.cache.glob('release-*/run.log'))), 2)
        self.assertFalse(list(self.repo.rglob('run.log')))

    def test_incremental_target(self):
        # Run the real driver. The fake compiler, like a stale mtime hit,
        # never rewrites an existing GUI. Only a package clean can refresh it.
        def put(name, body='fixture', executable=False):
            path = self.repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(body)
            if executable:
                path.chmod(0o700)
            return path

        def tool(name, body=':'):
            return put('../' + name, '#!/bin/sh\nset -eu\n' + body + '\n', True)

        target = self.root / 'target'
        self.env.update(ANDROID_HOME=str(self.root), ANDROID_NDK_HOME=str(self.root),
                        CARGO_TARGET_DIR=str(target), ZNET_PRODUCT_FEATURES='gui',
                        ZNET_MOBILE_RUNTIME_FEATURES='mobile', PATH=self.env['PATH'] + ':/sbin')
        (self.root / 'python3').symlink_to(sys.executable)
        put('.gitignore', 'build/\nnode_modules/\njniLibs/\n')
        page = put('src/page.svelte', 'one')
        native = put('src/lib/constants/bypass-defaults.json')
        for base in ('../core', 'src-tauri', 'src-tauri/crates/mobile-runtime'):
            for name in ('Cargo.toml', 'Cargo.lock'):
                put(f'{base}/{name}')
        subprocess.run(['git', 'init', '-q', '../core'], cwd=self.repo, check=True)
        tool('git', '''if [ "$1" = rev-parse ]; then cat .git/fixture-head; exit; fi
exec /usr/bin/git "$@"''')
        put('../core/.git/fixture-head', 'c' * 40)
        head = put('.git/fixture-head', 'a' * 40)
        put('../source.properties')
        put('package.json', '{"version":"1.0.0"}')
        put('src-tauri/tauri.conf.json', json.dumps({'build': {
            'beforeBuildCommand': 'pnpm build', 'frontendDist': '../build'}}))
        put('src-tauri/tauri.android.conf.json')
        put('src-tauri/gen/android/app/build.gradle.kts')
        put('src-tauri/gen/android/gradlew', '#!/bin/sh\nexit 0\n', True)
        put('scripts/android-build-targets.json', ENTRY.with_name('android-build-targets.json').read_text())
        put('scripts/license-gradle.init.gradle')
        helper = ENTRY.with_name('android-release-args.sh')
        put('scripts/' + helper.name, helper.read_text())
        put('scripts/verify-unsigned-android-apk.py', '')
        put('scripts/audit-local-android-release.py', '')
        for path in (ENTRY, ENTRY.with_suffix('.sh')):
            put('scripts/' + path.name, path.read_text())
        put('scripts/android-plugin-toolchain.sh', '''CC_aarch64_linux_android=$(command -v rustc)
CXX_aarch64_linux_android=$(command -v rustc)
AR_aarch64_linux_android=$(command -v rustc)''')
        for name in ('rustc', 'java', 'llvm-strip', 'aapt', 'zipalign'):
            tool(name)
        tool('df', 'echo "disk 0 0 99999999"')
        tool('cp', 'if [ "$1" = --remove-destination ]; then shift; fi; exec /bin/cp "$@"')
        tool('apksigner', 'echo "not signed"; exit 1')
        tool('node', 'if [ "$1" = scripts/license-rust.mjs ]; then echo {} > "$RUNNER_TEMP/rust-license.json"; fi')
        tool('cargo', '''dir=$CARGO_TARGET_DIR/aarch64-linux-android/release
case "$1" in
rustc) mkdir -p "$dir"; echo mr > "$dir/libznet_mobile_runtime.so";;
clean) echo "$*" >> ../clean; rm -f "$dir/libgui_lib.so";;
esac''')
        tool('pnpm', '''case "$1" in
build) mkdir -p build; cp src/page.svelte build/index.html
       touch build/license-inventory.frontend.json build/product-composition.json;;
tauri) lib=$CARGO_TARGET_DIR/aarch64-linux-android/release/libgui_lib.so
       test -e "$lib" || cp build/index.html "$lib"
       if test -f ../fail; then exit 77; fi
       if test -f ../drift; then echo drift >> ../core/Cargo.toml; fi
       dir=src-tauri/gen/android/app/build/outputs/apk/universal/release
       mkdir -p "$dir"; cp "$lib" "$dir/app-universal-release-unsigned.apk";;
esac''')

        def release(ok=True):
            out = Path(self.invoke('release', ok=ok).split('evidence=')[1].splitlines()[0])
            self.assertEqual((out / 'run.rc').read_text().strip() == '0', ok)
            return out

        first = release()
        flags = (first / 'native-inputs').read_text()
        self.assertEqual(flags.count('--pack-dyn-relocs=android'), 2)
        self.assertEqual(flags.count('profile.release.codegen-units=1'), 1)
        for option in ('--icf', 'opt-level', 'lto='):
            self.assertNotIn(option, flags)
        target = target / 'cargo'
        self.assertTrue((target / 'aarch64-linux-android/release/libgui_lib.so').is_file())
        marker = target / 'dependency'
        marker.touch()
        inventory = self.cache / 'rust-license.json'
        self.assertEqual(inventory.read_bytes(), (first / 'rust-license.json').read_bytes())
        previous = inventory.stat().st_mtime_ns
        release()
        self.assertEqual(inventory.stat().st_mtime_ns, previous)
        clean = self.root / 'clean'
        self.assertFalse(clean.exists())
        stamp = page.stat().st_mtime_ns
        page.write_text('two')
        os.utime(page, ns=(stamp, stamp))
        second = release()
        self.assertEqual(next(second.glob('*.apk')).read_text(), 'two')
        head.write_text('b' * 40)
        third = release()
        self.assertEqual((first / 'native-inputs').read_bytes(), (third / 'native-inputs').read_bytes())
        self.assertNotEqual((second / 'inputs.json').read_bytes(), (third / 'inputs.json').read_bytes())
        self.assertEqual(clean.read_text().count('-p gui --release'), 2)
        self.assertTrue(marker.exists())
        (target / 'aarch64-linux-android/release/libgui_lib.so').write_text('stale')
        self.assertEqual(next(release().glob('*.apk')).read_text(), 'two')
        for path in (native, self.repo / 'pnpm-lock.yaml', self.root / 'rustc',
                     self.root / 'core/.git/fixture-head', self.repo / 'src-tauri/Cargo.lock'):
            original = path.read_bytes()
            stamp = path.stat().st_mtime_ns
            path.write_bytes(original.replace(b'c', b'd') if path.name == 'fixture-head' else original + b'\n')
            os.utime(path, ns=(stamp, stamp))
            self.assertIn('fresh target', (release(False) / 'run.log').read_text())
            path.write_bytes(original)
        self.env['ZNET_PRODUCT_FEATURES'] = 'other'
        release(False)
        self.env['ZNET_PRODUCT_FEATURES'] = 'gui'
        for key in ('ZNET_MR_ARGS', 'ZNET_GUI_ARGS', 'CFLAGS'):
            self.env[key] = 'z' if key == 'CFLAGS' else ''
            with self.subTest(override=key):
                self.assertIn('fresh target', (release(False) / 'run.log').read_text())
            del self.env[key]
        fail = put('../fail')
        page.write_text('bad')
        release(False)
        fail.unlink()
        page.write_text('two')
        self.assertEqual(next(release().glob('*.apk')).read_text(), 'two')
        put('../drift')
        release(False)
        put('../core/Cargo.toml')
        self.assertIn('Unidentified', (release(False) / 'run.log').read_text())

    def test_tauri(self):
        (self.root / 'node').write_text('''#!/bin/sh
test "$*" = 'scripts/version-manifests.mjs check 1.2.3'
''')
        (self.root / 'pnpm').write_text('''#!/bin/sh
printf '%s\\n' "$@" > ../args
if test -f ../change; then echo changed > ../core/Cargo.lock; fi
''')
        for base in ('../core', 'src-tauri', 'src-tauri/crates/mobile-runtime'):
            (self.repo / base).mkdir(parents=True)
            for name in ('Cargo.toml', 'Cargo.lock'):
                (self.repo / base / name).write_text('input')
        (self.repo / 'scripts').mkdir()
        (self.repo / 'scripts/android-build-targets.json').write_text('{"aarch64":{"abi":"fixture"}}')
        (self.repo / 'src-tauri/tauri.conf.json').write_text(json.dumps({'build': {
            'beforeBuildCommand': 'pnpm build', 'frontendDist': '../build'}}))
        package = self.repo / 'package.json'
        package.write_text('{"version":"1.2.3"}')
        self.invoke('tauri', 'link config', ok=False)
        lib = self.repo / 'src-tauri/gen/android/app/src/main/jniLibs/fixture/libznet_mobile_runtime.so'
        lib.parent.mkdir(parents=True)
        lib.write_text('staged')
        self.invoke('tauri', 'link config')
        args = (self.root / 'args').read_text().splitlines()
        self.assertEqual(args[:8], ['tauri', 'android', 'build', '--apk', '--target', 'aarch64',
                                   '--ci', '--config'])
        self.assertEqual(json.loads(args[8])['build'], {
            'devUrl': None, 'beforeBuildCommand': 'python3 scripts/local-android-release.py frontend'})
        self.assertEqual(args[9:], ['--', '--locked', '--config', 'link config'])
        (self.root / 'core/Cargo.lock').unlink()
        extra = ['--locked', '--config', 'profile.release.opt-level="z"', '--config', 'link config']
        self.invoke('tauri', *extra)
        self.assertEqual((self.root / 'args').read_text().splitlines()[9:], ['--', *extra])
        (self.root / 'change').touch()
        self.invoke('tauri', 'link config', ok=False)
        (self.root / 'change').unlink()
        package.write_text('{"version":"1.2.4"}')
        self.invoke('tauri', 'link config', ok=False)


if __name__ == '__main__':
    unittest.main()
