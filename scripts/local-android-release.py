"""Offline unsigned ARM64 Release: python3 scripts/local-android-release.py release

Use a credential-free sandbox with immutable tools and an exclusive checkout
and target per candidate. Seed cargo, gradle and pnpm-store in a private
external ZNET_RELEASE_CACHE. Supply SDK, NDK, JDK, features and target externally.
Use an empty, exclusive CARGO_TARGET_DIR root on native storage (e.g. a
Linux volume); shared mounts can round Cargo fingerprint mtimes to seconds.
"""

import fcntl
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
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
               f' -Dorg.gradle.workers.max={jobs} -Dorg.gradle.parallel=false -Dorg.gradle.daemon=false')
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
        if tool.name == 'volta-shim':
            raise ValueError('put the pinned tool directories before Volta shims')
        version = subprocess.check_output([name, '--version'], env=env, text=True)
        tools.append((str(tool), tree([tool]), version.strip()))
        if name == 'pnpm':
            # A pinned distribution can expose a shell launcher or a link
            # to bin/pnpm.cjs. Include the JS implementation in either case.
            root = tool.parent.parent
            for package in (root, root / 'package'):
                bundle = package / 'dist/pnpm.cjs'
                if bundle.is_file():
                    tools.append(tree([package / 'bin/pnpm.cjs', bundle]))
                    break
    # Vite creates a transient config directory during the first invocation.
    packages = sorted(p for p in modules.iterdir() if p.name != '.vite-temp')
    # Frozen pnpm installs refresh this clock even when no package changed.
    # Keep all other workspace settings and every installed package in the key.
    state = modules / '.pnpm-workspace-state-v1.json'
    workspace = None
    if state in packages and state.is_file() and not state.is_symlink():
        workspace = json.loads(state.read_bytes())
        workspace.pop('lastValidatedTimestamp', None)
        packages.remove(state)
    settings = {k: v for k, v in env.items() if k != 'PATH'}
    data = [str(Path.cwd()), tools, settings, tree(paths), workspace, tree(packages, modules.resolve())]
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
    env.update(NODE_ENV='production', ZNET_MOBILE_ONLY='1', npm_config_offline='true',
               RAYON_NUM_THREADS='2', UV_THREADPOOL_SIZE='2')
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
        if inputs(env) != key:
            raise ValueError('frontend inputs changed during build')
        for name in ('index.html', 'product-composition.json', 'license-inventory.frontend.json'):
            if not (output / name).is_file():
                raise ValueError(f'incomplete production build: missing {name}')
        temporary = receipt.with_suffix('.tmp')
        temporary.write_text(key + ':' + tree([output]))
        temporary.replace(receipt)


def tauri(cargo_args):
    # Never skip native packaging, even on a frontend hit. The caller still
    # owns the symbol archive, library provenance and final APK verification.
    config = json.loads(Path('src-tauri/tauri.conf.json').read_text())['build']
    if (cargo_args[:1] != ['--locked'] or config['beforeBuildCommand'] != 'pnpm build'
            or config['frontendDist'] != '../build'):
        raise ValueError('unexpected Android build configuration')
    version = json.loads(Path('package.json').read_text())['version']
    subprocess.run(['node', 'scripts/version-manifests.mjs', 'check', version], check=True)
    abi = json.loads(Path('scripts/android-build-targets.json').read_text())['aarch64']['abi']
    required = [Path(name) for name in (
        'package.json', 'src-tauri/tauri.conf.json', 'src-tauri/Cargo.toml',
        'src-tauri/crates/mobile-runtime/Cargo.toml',
        'pnpm-lock.yaml', 'src-tauri/Cargo.lock', 'src-tauri/crates/mobile-runtime/Cargo.lock',
        '../core/Cargo.toml',
        f'src-tauri/gen/android/app/src/main/jniLibs/{abi}/libznet_mobile_runtime.so')]
    if not all(path.is_file() and path.stat().st_size for path in required):
        raise ValueError('missing Android release input')
    # The sibling path dependency need not track a root Cargo.lock. The
    # mobile runtime's own --locked workspace controls its resolution.
    def snapshot():
        lock = Path('../core/Cargo.lock')
        return tree(required + ([lock] if lock.exists() else []))

    before = snapshot()
    overlay = {'build': {'devUrl': None, 'beforeBuildCommand':
                         'python3 scripts/local-android-release.py frontend'}}
    subprocess.run(['pnpm', 'tauri', 'android', 'build', '--apk', '--target', 'aarch64',
                    '--ci', '--config', json.dumps(overlay), '--', *cargo_args], check=True)
    if snapshot() != before:
        raise ValueError('Android release input changed during packaging')


def sources(native=None):
    result = {}
    binding = {}
    for root in (Path('.'), Path('../core')):
        names = subprocess.check_output(['git', 'ls-files', '-z', '--cached', '--others',
                                         '--exclude-standard'], cwd=root).split(b'\0')
        files = {root / os.fsdecode(name) for name in names if name}
        if (root / 'Cargo.lock').exists():
            files.add(root / 'Cargo.lock')
        result[str(root)] = {
            'commit': subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip(),
            'sha256': tree(sorted(files)),
        }
        if root == Path('.'):
            # Rust also embeds src/lib/constants/bypass-defaults.json.
            # Exempt only audited UI types, never the whole subtree.
            ui = {p for p in files if p.parts[0] == 'src' and p.is_file()
                  and p.suffix in {'.svelte', '.ts', '.css', '.html', '.js'}}
            binding['client'] = tree(sorted(files - ui))
            result['.']['dirty'] = bool(subprocess.check_output(
                ['git', 'status', '--porcelain', '--untracked-files=no']))
        else:
            binding['core'] = result[str(root)]
    if native:
        # Include effective compiler overrides without recording their values.
        settings = {k: v for k, v in os.environ.items() if k.startswith(
            ('CARGO_', 'RUST', 'CC', 'CXX', 'AR', 'CFLAGS', 'CPPFLAGS', 'LDFLAGS',
             'BINDGEN_', 'LIBCLANG_', 'ANDROID_', 'NDK_', 'JAVA_', 'GRADLE_'))}
        binding['environment'] = hashlib.sha256(json.dumps(settings, sort_keys=True).encode()).hexdigest()
        Path(native).write_text(json.dumps(binding, sort_keys=True) + '\n')
    print(json.dumps(result, sort_keys=True))


def release(cache):
    target = Path(os.environ['CARGO_TARGET_DIR'])
    if not target.is_absolute() or any(target.resolve().is_relative_to(repo)
                                       for repo in (Path.cwd(), Path('../core').resolve())):
        raise ValueError('use a dedicated external Cargo target')
    evidence = tempfile.mkdtemp(prefix='release-', dir=cache)
    print(f'evidence={evidence}', flush=True)
    os.environ.update(ZNET_RELEASE_CACHE=str(cache), HOME=str(cache / 'home'),
                      ANDROID_USER_HOME=str(cache / 'android-user'),
                      RUNNER_TEMP=evidence, HUSKY='0', PYTHONDONTWRITEBYTECODE='1')
    run(cache, ['bash', 'scripts/local-android-release.sh'])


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
        elif sys.argv[1:] == ['release']:
            release(cache)
        elif sys.argv[1:2] == ['sources']:
            sources(*sys.argv[2:])
        elif sys.argv[1:] == ['dist']:
            print(tree([Path('build')]))
        elif sys.argv[1:2] == ['tauri'] and sys.argv[2:]:
            tauri(sys.argv[2:] if len(sys.argv) > 3 else ['--locked', '--config', sys.argv[2]])
        elif sys.argv[1:2] == ['run'] and sys.argv[2:]:
            run(cache, sys.argv[2:])
        else:
            raise SystemExit('expected release, sources, frontend, tauri ARGS or run COMMAND ...')
    finally:
        print(f'local release elapsed={time.monotonic() - start:.2f}s', file=sys.stderr, flush=True)
