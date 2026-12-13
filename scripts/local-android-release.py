"""Compose with the existing unsigned ARM64 release driver, not a packager.

In a credential-free offline sandbox with immutable tools and an exclusive
checkout/target, use `python3 scripts/local-android-release.py run COMMAND ...`.
Set ZNET_RELEASE_CACHE to a private persistent directory outside both repos.
Seed only verified public dependencies. Keep frozen install and all validators.
Use `frontend` for the initial pnpm build, then `tauri "$gui_link_config"`
in place of the Tauri invocation after native staging and license generation.
Keep build/ and node_modules on fast local storage.
"""

import fcntl
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time


def run(cache, command):
    # Never share a target, project outputs or signing state between candidates.
    # Cargo and Gradle remain responsible for all native freshness decisions.
    jobs = min(4, os.cpu_count() or 1, int(os.environ.get('CARGO_BUILD_JOBS', 4)))
    for limit in ('/sys/fs/cgroup/memory.max', '/sys/fs/cgroup/memory/memory.limit_in_bytes'):
        if Path(limit).is_file():
            value = Path(limit).read_text().strip()
            if value.isdecimal():
                jobs = min(jobs, max(1, int(value) // (2 << 30)))
    if jobs < 1:
        raise ValueError('invalid job count')
    env = dict(os.environ, CARGO_HOME=str(cache / 'cargo'), CARGO_NET_OFFLINE='true',
               CARGO_BUILD_JOBS=str(jobs), GRADLE_USER_HOME=str(cache / 'gradle'),
               npm_config_store_dir=str(cache / 'pnpm-store'), npm_config_offline='true',
               GRADLE_OPTS=os.environ.get('GRADLE_OPTS', '') +
               f' -Dorg.gradle.workers.max={jobs} -Dorg.gradle.parallel=false')
    print(f'local release: jobs={jobs}', flush=True)
    with (cache / 'driver.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        result = subprocess.run(command, env=env, pass_fds=(lock.fileno(),))
        if result.returncode:
            raise SystemExit(result.returncode)


def tree(paths, links=None):
    digest = hashlib.sha256()

    def visit(path):
        digest.update(os.fsencode(path) + b'\0')
        if path.is_symlink():
            if links is None or links not in path.resolve(strict=True).parents:
                raise ValueError('unexpected link in frontend inputs or output')
            digest.update(b'L' + os.fsencode(os.readlink(path)) + b'\0')
        elif path.is_dir():
            digest.update(b'D')
            for child in sorted(path.iterdir()):
                visit(child)
        elif path.is_file():
            content = hashlib.sha256()
            with path.open('rb') as stream:
                for chunk in iter(lambda: stream.read(1024 * 1024), b''):
                    content.update(chunk)
            digest.update(b'F' + content.digest())
        else:
            raise ValueError('missing or unsupported frontend file')

    for path in paths:
        visit(path)
    return digest.hexdigest()


def inputs(env):
    # Tailwind also discovers candidates outside src/. Include actual worktree
    # bytes (including new files), not just HEAD or the lockfile timestamp.
    files = subprocess.check_output(['git', 'ls-files', '-z', '--cached', '--others',
                                     '--exclude-standard']).split(b'\0')
    # Static assets and direct imports can include files ignored by Git.
    if subprocess.check_output(['git', 'ls-files', '-z', '--others', '--ignored',
                                '--exclude-standard', '--', 'static', 'src', 'products',
                                'resources', 'src-tauri/resources']):
        raise ValueError('unexpected ignored frontend inputs')
    paths = [Path(os.fsdecode(name)) for name in sorted(files) if name]
    modules = Path('node_modules')
    if modules.is_symlink() or not modules.is_dir():
        raise ValueError('run the frozen install first')
    # pnpm run prepends .bin and node-gyp-bin. Identify the selected tools,
    # including same-version replacements, not the transient search path.
    tools = []
    for name in ('node', 'pnpm'):
        tool = Path(shutil.which(name, path=env['PATH'])).resolve(strict=True)
        version = subprocess.check_output([name, '--version'], env=env, text=True)
        tools.append((str(tool), tree([tool]), version.strip()))
    # Vite creates a transient config directory during the first invocation.
    packages = sorted(p for p in modules.iterdir() if p.name != '.vite-temp')
    settings = {k: v for k, v in env.items() if k != 'PATH'}
    data = [str(Path.cwd()), tools, settings, tree(paths), tree(packages, modules.resolve())]
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


def frontend(cache):
    if any(Path.cwd().glob('android*-host-evidence')):
        raise ValueError('keep Android evidence and logs outside the checkout')
    # Both calls use the same production environment, independent of Tauri's
    # transient host/port and native paths. Do not persist the environment.
    if list(Path.cwd().glob('.env*')) or Path('.npmrc').exists() or Path('build').is_symlink():
        raise ValueError('use an isolated release checkout without local overrides')
    allowed = {'HOME', 'PATH', 'LANG', 'TZ', 'ZNET_PRODUCT', 'ZNET_PRODUCT_FEATURES',
               'PNPM_HOME', 'COREPACK_HOME', 'npm_config_store_dir'}
    env = {k: v for k, v in os.environ.items() if k in allowed or k.startswith(('VITE_', 'PUBLIC_'))}
    env.update(NODE_ENV='production', npm_config_offline='true')
    output = Path('build')
    receipt = cache / 'frontend.sha256'
    with (cache / 'frontend.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        key = inputs(env)
        if (receipt.is_file() and output.is_dir()
                and receipt.read_bytes() == (key + ':' + tree([output])).encode()):
            print(f'frontend hit {key}')
            return
        receipt.unlink(missing_ok=True)
        print(f'frontend miss {key}', flush=True)
        subprocess.run(['pnpm', 'build'], env=env, check=True)
        for name in ('index.html', 'product-composition.json', 'license-inventory.frontend.json'):
            if not (output / name).is_file():
                raise ValueError(f'incomplete production build: missing {name}')
        temporary = receipt.with_suffix('.tmp')
        temporary.write_text(key + ':' + tree([output]))
        temporary.replace(receipt)


def tauri(link_config):
    # Never skip native packaging, even on a frontend hit. The caller still
    # owns the symbol archive, library provenance and final APK verification.
    config = json.loads(Path('src-tauri/tauri.conf.json').read_text())['build']
    if (not link_config or config['beforeBuildCommand'] != 'pnpm build'
            or config['frontendDist'] != '../build'):
        raise ValueError('unexpected Android build configuration')
    version = json.loads(Path('package.json').read_text())['version']
    subprocess.run(['node', 'scripts/version-manifests.mjs', 'check', version], check=True)
    abi = json.loads(Path('scripts/android-build-targets.json').read_text())['aarch64']['abi']
    required = [Path(name) for name in (
        'package.json', 'src-tauri/tauri.conf.json', 'src-tauri/Cargo.toml',
        'src-tauri/crates/mobile-runtime/Cargo.toml',
        'pnpm-lock.yaml', 'src-tauri/Cargo.lock', 'src-tauri/crates/mobile-runtime/Cargo.lock',
        '../core/Cargo.toml', '../core/Cargo.lock',
        f'src-tauri/gen/android/app/src/main/jniLibs/{abi}/libznet_mobile_runtime.so')]
    if not all(path.is_file() and path.stat().st_size for path in required):
        raise ValueError('missing Android release input')
    before = tree(required)
    overlay = {'build': {'devUrl': None, 'beforeBuildCommand':
                         'python3 scripts/local-android-release.py frontend'}}
    subprocess.run(['pnpm', 'tauri', 'android', 'build', '--apk', '--target', 'aarch64',
                    '--ci', '--config', json.dumps(overlay), '--', '--locked', '--config',
                    link_config], check=True)
    if tree(required) != before:
        raise ValueError('Android release input changed during packaging')


if __name__ == '__main__':
    start = time.monotonic()
    os.umask(0o077)
    cache = Path(os.environ['ZNET_RELEASE_CACHE'])
    if not cache.is_absolute():
        raise ValueError('absolute cache path required')
    cache = cache.resolve()
    if cache.is_relative_to(Path.cwd()) or cache.is_relative_to(Path('../core').resolve()):
        raise ValueError('cache must be outside both source trees')
    cache.mkdir(parents=True, exist_ok=True)
    if cache.stat().st_uid != os.getuid() or cache.stat().st_mode & 0o077:
        raise ValueError('private cache required')
    try:
        if sys.argv[1:] == ['frontend']:
            frontend(cache)
        elif sys.argv[1:2] == ['tauri'] and len(sys.argv) == 3:
            tauri(sys.argv[2])
        elif sys.argv[1:2] == ['run'] and sys.argv[2:]:
            run(cache, sys.argv[2:])
        else:
            raise SystemExit('expected frontend, tauri LINK_CONFIG or run COMMAND ...')
    finally:
        print(f'local release elapsed={time.monotonic() - start:.2f}s', flush=True)
