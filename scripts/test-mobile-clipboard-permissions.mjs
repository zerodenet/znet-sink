import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  copyTextToClipboard,
  readTextFromClipboard,
} from '../src/lib/services/clipboard.ts';
import {
  checkRuntimePermission,
  openAppSettings,
  requestRuntimePermission,
  resolveCameraPermissionOutcome,
  resolveInstallPermissionReturnOutcome,
} from '../src/lib/services/mobile-permissions.ts';

function withMockedTauri(invokeImpl, run) {
  const prevWindow = globalThis.window;
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke: invokeImpl,
    },
  };
  return Promise.resolve()
    .then(run)
    .finally(() => {
      if (prevWindow === undefined) {
        delete globalThis.window;
      } else {
        globalThis.window = prevWindow;
      }
    });
}

function withMockedBrowserNavigator(clipboardImpl, run) {
  const prevWindow = globalThis.window;
  const prevNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  delete globalThis.window;
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    writable: true,
    value: clipboardImpl ? { clipboard: clipboardImpl } : {},
  });
  return Promise.resolve()
    .then(run)
    .finally(() => {
      if (prevWindow === undefined) {
        delete globalThis.window;
      } else {
        globalThis.window = prevWindow;
      }
      if (prevNavigator) {
        Object.defineProperty(globalThis, 'navigator', prevNavigator);
      } else {
        delete globalThis.navigator;
      }
    });
}

test('readTextFromClipboard uses platform_clipboard_read in Tauri runtime and never falls back to WebView navigator.clipboard', async () => {
  const calls = [];
  let browserFallbackCalled = false;
  const prevNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    writable: true,
    value: {
      clipboard: {
        readText: async () => {
          browserFallbackCalled = true;
          throw new DOMException('NotAllowedError', 'NotAllowedError');
        },
      },
    },
  });

  try {
    await withMockedTauri(async (cmd) => {
      calls.push(cmd);
      return { status: 'ok', text: 'https://example.com/sub' };
    }, async () => {
      const ok = await readTextFromClipboard();
      assert.deepEqual(ok, { status: 'ok', text: 'https://example.com/sub' });
    });

    await withMockedTauri(async () => ({ status: 'empty', text: '' }), async () => {
      const empty = await readTextFromClipboard();
      assert.deepEqual(empty, { status: 'empty', text: '' });
    });

    await withMockedTauri(async () => ({ status: 'ok', text: '   \n ' }), async () => {
      const whitespace = await readTextFromClipboard();
      assert.deepEqual(whitespace, { status: 'empty', text: '' });
    });

    await withMockedTauri(
      async () => ({ status: 'denied', text: '', reason: 'window-not-focused' }),
      async () => {
        const denied = await readTextFromClipboard();
        assert.deepEqual(denied, {
          status: 'denied',
          text: '',
          reason: 'window-not-focused',
        });
      },
    );

    assert.deepEqual(calls, ['platform_clipboard_read']);
    assert.equal(browserFallbackCalled, false);
  } finally {
    if (prevNavigator) {
      Object.defineProperty(globalThis, 'navigator', prevNavigator);
    } else {
      delete globalThis.navigator;
    }
  }
});

test('readTextFromClipboard handles pure browser preview fallback states cleanly', async () => {
  await withMockedBrowserNavigator(null, async () => {
    const res = await readTextFromClipboard();
    assert.deepEqual(res, { status: 'unsupported', text: '' });
  });

  await withMockedBrowserNavigator(
    { readText: async () => '   ' },
    async () => {
      const res = await readTextFromClipboard();
      assert.deepEqual(res, { status: 'empty', text: '' });
    },
  );

  await withMockedBrowserNavigator(
    { readText: async () => 'vless://node-demo' },
    async () => {
      const res = await readTextFromClipboard();
      assert.deepEqual(res, { status: 'ok', text: 'vless://node-demo' });
    },
  );

  await withMockedBrowserNavigator(
    {
      readText: async () => {
        const err = new Error('blocked');
        err.name = 'NotAllowedError';
        throw err;
      },
    },
    async () => {
      const res = await readTextFromClipboard();
      assert.deepEqual(res, {
        status: 'denied',
        text: '',
        reason: 'browser-permission-denied',
      });
    },
  );
});

test('copyTextToClipboard calls platform_clipboard_write in Tauri runtime and falls back in browser', async () => {
  const calls = [];
  await withMockedTauri(async (cmd, args) => {
    calls.push({ cmd, args });
  }, async () => {
    await copyTextToClipboard('https://sub.example.com');
  });
  assert.deepEqual(calls, [
    { cmd: 'platform_clipboard_write', args: { text: 'https://sub.example.com' } },
  ]);

  let copied = '';
  await withMockedBrowserNavigator(
    {
      writeText: async (text) => {
        copied = text;
      },
    },
    async () => {
      await copyTextToClipboard('browser-copy-text');
    },
  );
  assert.equal(copied, 'browser-copy-text');
});

test('all six migrated mobile-v2 views eliminate bare navigator.clipboard usage', () => {
  const readViews = [
    'src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte',
    'src/lib/components/mobile-v2/profiles/ImportClipboardView.svelte',
    'src/lib/components/mobile-v2/profiles/ImportLinkView.svelte',
  ];
  const writeViews = [
    'src/lib/components/mobile-v2/settings/LogsView.svelte',
    'src/lib/components/mobile-v2/profiles/ProfileMoreSheet.svelte',
    'src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte',
  ];

  for (const path of readViews) {
    const src = readFileSync(path, 'utf8');
    assert.doesNotMatch(src, /navigator\.clipboard/, `${path} must not call navigator.clipboard`);
    assert.match(src, /readTextFromClipboard/, `${path} must use readTextFromClipboard`);
    assert.doesNotMatch(src, /读取剪贴板失败，请检查权限/, `${path} must not show lazy clipboard permission error`);
  }

  for (const path of writeViews) {
    const src = readFileSync(path, 'utf8');
    assert.doesNotMatch(src, /navigator\.clipboard/, `${path} must not call navigator.clipboard`);
    assert.match(src, /copyTextToClipboard/, `${path} must use copyTextToClipboard`);
  }
});

test('mobile runtime permissions bridge and camera/install permission state transitions', async () => {
  const calls = [];
  await withMockedTauri(async (cmd, args) => {
    calls.push({ cmd, args });
    if (cmd === 'mobile_check_runtime_permission') {
      return { permission: args.permission, status: 'prompt', canAskAgain: true };
    }
    if (cmd === 'mobile_request_runtime_permission') {
      return { permission: args.permission, status: 'permanently_denied', canAskAgain: false };
    }
    if (cmd === 'mobile_open_app_settings') {
      return { opened: true, target: args.target };
    }
    throw new Error(`unexpected command: ${cmd}`);
  }, async () => {
    const checked = await checkRuntimePermission('camera');
    assert.equal(checked.status, 'prompt');
    assert.equal(checked.canAskAgain, true);

    const requested = await requestRuntimePermission('camera');
    assert.equal(requested.status, 'permanently_denied');
    assert.equal(requested.canAskAgain, false);

    const opened = await openAppSettings('app_details');
    assert.deepEqual(opened, { opened: true, target: 'app_details' });
  });

  assert.deepEqual(calls, [
    { cmd: 'mobile_check_runtime_permission', args: { permission: 'camera' } },
    { cmd: 'mobile_request_runtime_permission', args: { permission: 'camera' } },
    { cmd: 'mobile_open_app_settings', args: { target: 'app_details' } },
  ]);

  // Camera permission state flow: granted -> proceed, denied -> retry prompt, permanently_denied -> settings
  assert.deepEqual(
    resolveCameraPermissionOutcome({ permission: 'camera', status: 'granted', canAskAgain: false }),
    { action: 'proceed' },
  );
  assert.deepEqual(
    resolveCameraPermissionOutcome({ permission: 'camera', status: 'unsupported', canAskAgain: false }),
    { action: 'proceed' },
  );
  const deniedOutcome = resolveCameraPermissionOutcome({
    permission: 'camera',
    status: 'denied',
    canAskAgain: true,
  });
  assert.equal(deniedOutcome.action, 'denied');
  assert.match(deniedOutcome.message, /相机权限被拒绝/);

  const permanentOutcome = resolveCameraPermissionOutcome({
    permission: 'camera',
    status: 'permanently_denied',
    canAskAgain: false,
  });
  assert.equal(permanentOutcome.action, 'permanently_denied');
  assert.match(permanentOutcome.message, /相机权限已被系统禁止/);

  // Install permission return evaluation
  const stillBlocked = resolveInstallPermissionReturnOutcome({
    state: 'ready',
    installPermission: 'blocked',
  });
  assert.equal(stillBlocked.status, 'still_blocked');
  assert.match(stillBlocked.message, /安装未知应用/);

  const nowAllowed = resolveInstallPermissionReturnOutcome({
    state: 'ready',
    installPermission: 'allowed',
  });
  assert.equal(nowAllowed.status, 'granted');

  assert.deepEqual(
    resolveInstallPermissionReturnOutcome({ state: 'idle', installPermission: 'blocked' }),
    { status: 'none' },
  );
});

test('QrScanSheet, ClientUpdateView, SettingsView, and mobile-v2 state wire real permission requests before reporting denial', () => {
  const qrSrc = readFileSync('src/lib/components/mobile-v2/profiles/QrScanSheet.svelte', 'utf8');
  assert.match(qrSrc, /requestRuntimePermission\('camera'\)/);
  assert.match(qrSrc, /openAppSettings\('app_details'\)/);
  assert.match(qrSrc, /重新申请权限/);
  assert.match(qrSrc, /前往系统设置/);
  assert.match(qrSrc, /相机权限已被系统禁止/);
  // Camera permission must be requested BEFORE checking decoder/getUserMedia in startCameraScan
  const startFnIdx = qrSrc.indexOf('async function startCameraScan');
  const permIdx = qrSrc.indexOf("requestRuntimePermission('camera')", startFnIdx);
  const detectorIdx = qrSrc.indexOf('isQrBarcodeDetectorAvailable()', startFnIdx);
  const gumIdx = qrSrc.indexOf('getUserMedia(', startFnIdx);
  assert.ok(startFnIdx > 0 && permIdx > startFnIdx, 'startCameraScan must call requestRuntimePermission');
  assert.ok(permIdx < detectorIdx && permIdx < gumIdx, 'camera permission request must run before decoder and getUserMedia checks');

  const updateSrc = readFileSync('src/lib/components/mobile-v2/settings/ClientUpdateView.svelte', 'utf8');
  assert.match(updateSrc, /handleRequestInstallPermission/);
  assert.match(updateSrc, /androidSnapshot\.installPermission === 'blocked'/);
  assert.match(updateSrc, /resolveInstallPermissionReturnOutcome/);
  assert.match(updateSrc, /window\.addEventListener\('focus'/);

  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
  assert.match(stateSrc, /checkRuntimePermission\('notifications'\)/);
  assert.match(stateSrc, /requestRuntimePermission\('notifications'\)/);
  assert.match(stateSrc, /openAppSettings\('notifications'\)/);

  const settingsSrc = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  assert.match(settingsSrc, /canOpenAutoStartSettings/);
  assert.match(settingsSrc, /requestNotificationPermissionOrOpenSettings/);
  assert.match(settingsSrc, /系统通知/);
});
