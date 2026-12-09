import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = resolve(SCRIPT_DIR, '..');
const INSTALL_SCRIPT = join(ROOT_DIR, 'scripts/install-macos.sh');
const HELPER_SCRIPT = join(ROOT_DIR, 'scripts/macos-package-helper.sh');
const FIX_COMMAND = join(ROOT_DIR, 'src-tauri/macos/fix-damaged.command');
const HELP_WEBLOC = join(ROOT_DIR, 'src-tauri/macos/help.webloc');
const BG_1X = join(ROOT_DIR, 'src-tauri/macos/dmg-background.png');
const BG_2X = join(ROOT_DIR, 'src-tauri/macos/dmg-background@2x.png');
const FIX_ICON = join(ROOT_DIR, 'src-tauri/macos/fix-icon.png');
const HELP_ICON = join(ROOT_DIR, 'src-tauri/macos/help-icon.png');
const RELEASE_WORKFLOW = join(ROOT_DIR, '.github/workflows/release.yml');
const README_FILE = join(ROOT_DIR, 'README.md');

function runCommand(cmd, args, options = {}) {
  return spawnSync(cmd, args, {
    cwd: ROOT_DIR,
    encoding: 'utf8',
    ...options,
  });
}

function assertOk(result, label) {
  assert.equal(
    result.status,
    0,
    `${label} failed (status=${result.status})\nstdout:\n${result.stdout}\nstderr:\n${result.stderr}`,
  );
}

function resolveBashBinary() {
  if (process.platform !== 'win32') return 'bash';
  for (const candidate of [
    'C:\\Program Files\\Git\\bin\\bash.exe',
    'C:\\Program Files\\Git\\usr\\bin\\bash.exe',
  ]) {
    if (existsSync(candidate)) return candidate;
  }
  return 'bash';
}

const BASH_BIN = resolveBashBinary();

// 1. Validate shell syntax, executable permissions, and DMG branding assets.
for (const scriptPath of [INSTALL_SCRIPT, HELPER_SCRIPT, FIX_COMMAND]) {
  assert.ok(existsSync(scriptPath), `missing script: ${scriptPath}`);
  assertOk(runCommand(BASH_BIN, ['-n', scriptPath]), `bash -n ${scriptPath}`);
  if (process.platform !== 'win32') {
    const mode = statSync(scriptPath).mode;
    assert.ok((mode & 0o111) !== 0, `${scriptPath} must be executable`);
  }
}

for (const assetPath of [HELP_WEBLOC, BG_1X, BG_2X, FIX_ICON, HELP_ICON]) {
  assert.ok(existsSync(assetPath), `missing macOS DMG asset: ${assetPath}`);
  assert.ok(statSync(assetPath).size > 0, `empty macOS DMG asset: ${assetPath}`);
}

// 2. Validate workflow, help shortcut, repair script, and README contracts.
const workflowText = readFileSync(RELEASE_WORKFLOW, 'utf8');
assert.match(workflowText, /APPLE_SIGNING_IDENTITY=-/, 'release workflow must default macOS to ad-hoc signing');
assert.match(workflowText, /secrets\.APPLE_CERTIFICATE/, 'release workflow must support optional Apple certificate');
assert.match(workflowText, /secrets\.APPLE_SIGNING_IDENTITY/, 'release workflow must support optional Apple identity');
assert.match(workflowText, /scripts\/macos-package-helper\.sh verify-sign/, 'release workflow must verify macOS signature');
assert.match(workflowText, /scripts\/macos-package-helper\.sh enrich-dmg/, 'release workflow must enrich macOS DMG');
assert.match(workflowText, /gh release upload[\s\S]*--clobber/, 'release workflow must overwrite uploaded DMG asset');
assert.match(workflowText, /scripts\/install-macos\.sh/, 'release notes must include install-macos.sh command');
assert.match(workflowText, /https:\/\/docs\.zerodenet\.org/, 'release notes must link to docs.zerodenet.org');

const fixCommandText = readFileSync(FIX_COMMAND, 'utf8');
assert.match(fixCommandText, /xattr -cr/, 'fix-damaged.command must clear quarantine with xattr -cr');
assert.match(fixCommandText, /codesign --verify --deep --strict/, 'fix-damaged.command must verify signature');
assert.match(fixCommandText, /verify_app_signature "\$DMG_APP"[\s\S]*ditto "\$DMG_APP"/);
assert.match(fixCommandText, /verify_app_signature "\$TARGET_APP"[\s\S]*if xattr -cr "\$TARGET_APP"/);
assert.doesNotMatch(fixCommandText, /codesign[^\n]*--sign/);

const helpWeblocText = readFileSync(HELP_WEBLOC, 'utf8');
assert.match(helpWeblocText, /<string>https:\/\/docs\.zerodenet\.org<\/string>/, 'help.webloc must point to docs.zerodenet.org');

const readmeText = readFileSync(README_FILE, 'utf8');
assert.match(readmeText, /install-macos\.sh/, 'README.md must document install-macos.sh');
assert.match(readmeText, /xattr -cr "\/Applications\/ZNet Sink\.app"/, 'README.md must document xattr command');
assert.match(readmeText, /已损坏修复/, 'README.md must mention in-DMG repair tool');
assert.match(readmeText, /https:\/\/docs\.zerodenet\.org/, 'README.md must link to docs.zerodenet.org');

// 3. Validate install-macos.sh CLI flags and release JSON resolution.
const helpRes = runCommand(BASH_BIN, [INSTALL_SCRIPT, '--help']);
assertOk(helpRes, 'install-macos.sh --help');
assert.match(helpRes.stdout, /--prerelease/);
assert.match(helpRes.stdout, /--dmg/);

const tempRoot = mkdtempSync(join(tmpdir(), 'znet-macos-pkg-test-'));
try {
  const singleReleaseFixture = join(tempRoot, 'single-release.json');
  writeFileSync(
    singleReleaseFixture,
    JSON.stringify({
      tag_name: 'v0.0.2',
      draft: false,
      prerelease: false,
      assets: [
        {
          name: 'ZNet.Sink_0.0.2_aarch64.dmg',
          browser_download_url: 'https://example.invalid/ZNet.Sink_0.0.2_aarch64.dmg',
        },
        {
          name: 'ZNet.Sink_0.0.2_x64.dmg',
          browser_download_url: 'https://example.invalid/ZNet.Sink_0.0.2_x64.dmg',
        },
      ],
    }),
  );

  const armDryRun = runCommand(BASH_BIN, [INSTALL_SCRIPT, '--dry-run', '--arch', 'aarch64', '--dest', '/tmp/custom-apps'], {
    env: { ...process.env, ZNET_SINK_RELEASE_JSON_FILE: singleReleaseFixture },
  });
  assertOk(armDryRun, 'install-macos.sh --dry-run aarch64');
  assert.match(armDryRun.stdout, /^arch=aarch64$/m);
  assert.match(armDryRun.stdout, /^tag=v0\.0\.2$/m);
  assert.match(armDryRun.stdout, /^asset=ZNet\.Sink_0\.0\.2_aarch64\.dmg$/m);
  assert.match(armDryRun.stdout, /^dest=\/tmp\/custom-apps\/ZNet Sink\.app$/m);

  const x64DryRun = runCommand(BASH_BIN, [INSTALL_SCRIPT, '--dry-run', '--arch', 'x64'], {
    env: { ...process.env, ZNET_SINK_RELEASE_JSON_FILE: singleReleaseFixture },
  });
  assertOk(x64DryRun, 'install-macos.sh --dry-run x64');
  assert.match(x64DryRun.stdout, /^arch=x64$/m);
  assert.match(x64DryRun.stdout, /^asset=ZNet\.Sink_0\.0\.2_x64\.dmg$/m);

  const listReleaseFixture = join(tempRoot, 'list-releases.json');
  writeFileSync(
    listReleaseFixture,
    JSON.stringify([
      {
        tag_name: 'v0.0.3-draft',
        draft: true,
        prerelease: true,
        assets: [
          {
            name: 'ZNet.Sink_0.0.3_aarch64.dmg',
            browser_download_url: 'https://example.invalid/draft.dmg',
          },
        ],
      },
      {
        tag_name: 'v0.0.2-rc.202611170914',
        draft: false,
        prerelease: true,
        assets: [
          {
            name: 'ZNet.Sink_0.0.2-rc.202611170914_aarch64.dmg',
            browser_download_url: 'https://example.invalid/rc-arm.dmg',
          },
        ],
      },
    ]),
  );

  const listDryRun = runCommand(BASH_BIN, [INSTALL_SCRIPT, '--dry-run', '--arch', 'aarch64'], {
    env: { ...process.env, ZNET_SINK_RELEASE_JSON_FILE: listReleaseFixture },
  });
  assertOk(listDryRun, 'install-macos.sh --dry-run release array skips draft');
  assert.match(listDryRun.stdout, /^tag=v0\.0\.2-rc\.202611170914$/m);
  assert.match(listDryRun.stdout, /^url=https:\/\/example\.invalid\/rc-arm\.dmg$/m);

  // 4. On macOS, run real JXA fallback, codesign, 2x2 DMG enrichment, and local install tests.
  if (process.platform === 'darwin') {
    const jxaDryRun = runCommand(BASH_BIN, [INSTALL_SCRIPT, '--dry-run', '--arch', 'aarch64'], {
      env: {
        PATH: '/usr/bin:/bin',
        HOME: process.env.HOME || '/tmp',
        TMPDIR: process.env.TMPDIR || '/tmp',
        ZNET_SINK_RELEASE_JSON_FILE: listReleaseFixture,
      },
    });
    assertOk(jxaDryRun, 'install-macos.sh osascript JXA fallback');
    assert.match(jxaDryRun.stdout, /^tag=v0\.0\.2-rc\.202611170914$/m);

    const stagingDir = join(tempRoot, 'dmg-src');
    const appDir = join(stagingDir, 'ZNet Sink.app');
    const macosDir = join(appDir, 'Contents/MacOS');
    mkdirSync(macosDir, { recursive: true });
    writeFileSync(
      join(appDir, 'Contents/Info.plist'),
      `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleExecutable</key><string>ZNet Sink</string>
  <key>CFBundleIdentifier</key><string>org.zerodenet.znetsink.test</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>ZNet Sink</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.0.2</string>
  <key>CFBundleVersion</key><string>1</string>
</dict>
</plist>
`,
    );
    const execPath = join(macosDir, 'ZNet Sink');
    writeFileSync(execPath, '#!/bin/sh\nexit 0\n');
    chmodSync(execPath, 0o755);
    symlinkSync('/Applications', join(stagingDir, 'Applications'));

    const signRes = runCommand(BASH_BIN, [HELPER_SCRIPT, 'verify-sign', '--ensure-adhoc', appDir]);
    assertOk(signRes, 'macos-package-helper.sh verify-sign --ensure-adhoc');
    assert.match(signRes.stdout, /Signature=adhoc/);

    const verifyOnlyRes = runCommand(BASH_BIN, [HELPER_SCRIPT, 'verify-sign', appDir]);
    assertOk(verifyOnlyRes, 'macos-package-helper.sh verify-sign');

    const dmgPath = join(tempRoot, 'ZNet.Sink_0.0.2_test.dmg');
    assertOk(
      runCommand('hdiutil', [
        'create',
        '-volname',
        'ZNet Sink',
        '-srcfolder',
        stagingDir,
        '-ov',
        '-format',
        'UDZO',
        dmgPath,
      ]),
      'hdiutil create test DMG',
    );

    const enrichRes = runCommand(BASH_BIN, [HELPER_SCRIPT, 'enrich-dmg', dmgPath], {
      env: { ...process.env, ZNET_DMG_SKIP_FINDER_LAYOUT: '1' },
    });
    assertOk(enrichRes, 'macos-package-helper.sh enrich-dmg');

    const verifyMount = join(tempRoot, 'verify-mnt');
    mkdirSync(verifyMount, { recursive: true });
    assertOk(
      runCommand('hdiutil', ['attach', '-nobrowse', '-readonly', '-mountpoint', verifyMount, dmgPath]),
      'mount enriched DMG for verification',
    );
    try {
      const dmgFixPath = join(verifyMount, '已损坏修复.command');
      const dmgHelpPath = join(verifyMount, '使用帮助.webloc');
      assert.ok(existsSync(dmgFixPath), 'enriched DMG must contain 已损坏修复.command');
      assert.ok((statSync(dmgFixPath).mode & 0o111) !== 0, '已损坏修复.command inside DMG must be executable');
      assert.equal(readFileSync(dmgFixPath, 'utf8'), fixCommandText);

      assert.ok(existsSync(dmgHelpPath), 'enriched DMG must contain 使用帮助.webloc');
      assert.equal(readFileSync(dmgHelpPath, 'utf8'), helpWeblocText);

      assert.ok(
        existsSync(join(verifyMount, '.background/background.tiff')) ||
          existsSync(join(verifyMount, '.background/background.png')),
        'enriched DMG must contain hidden background image',
      );
      assert.ok(lstatSync(join(verifyMount, 'Applications')).isSymbolicLink(), 'Applications symlink must remain');
      assertOk(
        runCommand('codesign', ['--verify', '--deep', '--strict', join(verifyMount, 'ZNet Sink.app')]),
        'signed app inside enriched DMG must remain strictly valid',
      );
    } finally {
      runCommand('hdiutil', ['detach', verifyMount, '-quiet']);
    }

    // Simulate a browser-quarantined DMG and verify install-macos.sh installs cleanly with zero quarantine.
    assertOk(
      runCommand('xattr', ['-w', 'com.apple.quarantine', '0081;00000000;Safari;', dmgPath]),
      'attach synthetic quarantine to test DMG',
    );
    const destDir = join(tempRoot, 'Applications');
    const installRes = runCommand(BASH_BIN, [INSTALL_SCRIPT, '--dmg', dmgPath, '--dest', destDir]);
    assertOk(installRes, 'install-macos.sh --dmg local install');

    const installedApp = join(destDir, 'ZNet Sink.app');
    assert.ok(existsSync(installedApp), 'installed app bundle must exist');
    assertOk(
      runCommand('codesign', ['--verify', '--deep', '--strict', installedApp]),
      'installed app must pass strict codesign verification',
    );
    const quarantineCheck = runCommand('xattr', ['-p', 'com.apple.quarantine', installedApp]);
    assert.notEqual(quarantineCheck.status, 0, 'installed app must not carry com.apple.quarantine');

    const installedExecutable = join(installedApp, 'Contents/MacOS/ZNet Sink');
    const installedContents = readFileSync(installedExecutable);
    writeFileSync(execPath, '#!/bin/sh\nexit 1\n');
    const invalidDmg = join(tempRoot, 'invalid-signature.dmg');
    assertOk(
      runCommand('hdiutil', ['create', '-volname', 'ZNet Sink signature test', '-srcfolder', stagingDir,
        '-format', 'UDZO', invalidDmg]),
      'create a DMG with a damaged app signature',
    );
    const refused = runCommand(BASH_BIN, [INSTALL_SCRIPT, '--dmg', invalidDmg, '--dest', destDir]);
    assert.notEqual(refused.status, 0, 'invalid signature must stop installation');
    assert.match(refused.stderr, /code signature verification failed/);
    assert.deepEqual(readFileSync(installedExecutable), installedContents);
  }
} finally {
  rmSync(tempRoot, { recursive: true, force: true });
}

console.log('macOS packaging tests passed');
