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
        self.assertIn('miss', self.invoke('frontend'))
        self.env['UNRELATED'] = 'ignored'
        (self.repo / 'node_modules/.vite-temp').mkdir()
        source = self.repo / 'src/page'
        source.touch()
        self.assertIn('hit', self.invoke('frontend'))
        self.assertEqual((self.root / 'calls').read_text(), 'build\n')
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
