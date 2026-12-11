import assert from 'node:assert/strict';
import test from 'node:test';

import {
  APP_BYPASS_MODE_OPTIONS,
  computeAppBypassFingerprint,
  formatAppBypassCaptureScope,
  formatAppBypassModeDescription,
  formatAppBypassModeLabel,
  formatAppBypassSubtitle,
  formatAppBypassSummary,
  readAppBypassSelection,
  isValidAndroidPackageName,
  normalizeAndroidPackages,
  pickAppFallbackVisual,
  saveMobileAppBypassConfig,
} from '../src/lib/services/mobile-app-bypass.ts';

test('tri-state options carry the same explicit mode as the host', () => {
  assert.deepEqual(
    APP_BYPASS_MODE_OPTIONS.map((o) => [o.value, o.label]),
    [
      ['all', '全部'],
      ['blacklist', '直连'],
      ['whitelist', '经过代理'],
    ],
  );
  for (const mode of ['all', 'blacklist', 'whitelist']) {
    assert.deepEqual(readAppBypassSelection({ appBypassMode: mode, appBypassPackages: [] }), { mode, packages: [] });
  }
});

test('apply consumes the authoritative receipt; an incomplete reply cannot mean saved or applied', async (t) => {
  const calls = [];
  let receipt = {
    config: { mode: 'whitelist', packages: ['org.mozilla.firefox'] },
    applied: true, tunRunning: false, status: 'applied', message: null,
  };
  const windowDescriptor = Object.getOwnPropertyDescriptor(globalThis, 'window');
  Object.defineProperty(globalThis, 'window', { configurable: true, value: {
    __TAURI_INTERNALS__: { invoke: async (cmd, args) => { calls.push({ cmd, args }); return receipt; } },
  } });
  t.after(() => {
    if (windowDescriptor) Object.defineProperty(globalThis, 'window', windowDescriptor);
    else delete globalThis.window;
  });
  const save = () => saveMobileAppBypassConfig('whitelist', ['org.mozilla.firefox'], true);
  assert.deepEqual(await save(), receipt); // HTTP-proxy-only descriptor applied, no TUN
  assert.deepEqual(calls, [{ cmd: 'mobile_save_app_bypass_config', args: {
    mode: 'whitelist', packages: ['org.mozilla.firefox'], applyIfRunning: true,
  } }]);
  receipt = { ...receipt, status: 'saved_pending_tun' };
  await assert.rejects(save(), /无效/);
  receipt = { ...receipt, config: undefined };
  await assert.rejects(save(), /无效/);
  assert.equal(calls.length, 3); // no retry through a superseded command
});

test('summaries, subtitles, and capture scopes reflect tri-state accurately', () => {
  assert.equal(formatAppBypassModeLabel('all'), '全部');
  assert.equal(formatAppBypassModeLabel('blacklist'), '直连');
  assert.equal(formatAppBypassModeLabel('whitelist'), '经过代理');
  assert.equal(formatAppBypassModeDescription('all'), '所有应用流量均经过代理。');
  assert.equal(
    formatAppBypassModeDescription('blacklist'),
    '以下选中的应用直连绕过代理，其余应用经过代理。',
  );
  assert.equal(
    formatAppBypassModeDescription('whitelist'),
    '仅以下选中的应用经过代理，其余应用直连。',
  );

  assert.equal(formatAppBypassSummary('all', 3), '全部');
  assert.equal(formatAppBypassSummary('blacklist', 3), '直连 · 3 个');
  assert.equal(formatAppBypassSummary('whitelist', 2), '经过代理 · 2 个');

  assert.equal(formatAppBypassSubtitle('all', 0), '所有应用流量均经过代理');
  assert.equal(formatAppBypassSubtitle('blacklist', 0), '暂未选择直连绕过应用');
  assert.equal(formatAppBypassSubtitle('blacklist', 2), '2 个应用直连绕过代理');
  assert.equal(formatAppBypassSubtitle('whitelist', 0), '请至少选择 1 个应用');
  assert.equal(formatAppBypassSubtitle('whitelist', 2), '仅 2 个已选应用经过代理');

  assert.equal(formatAppBypassCaptureScope('all', 0), '全部流量');
  assert.equal(formatAppBypassCaptureScope('blacklist', 2), '全部流量（直连排除 2 个）');
  assert.equal(formatAppBypassCaptureScope('whitelist', 0), '未选择代理应用');
  assert.equal(formatAppBypassCaptureScope('whitelist', 2), '仅代理已选 2 个应用');
});

test('package validation, normalization, fingerprint, and fallback visual are deterministic', () => {
  assert.equal(isValidAndroidPackageName('com.android.chrome'), true);
  assert.equal(isValidAndroidPackageName('org.zerodenet.znetsink_debug'), true);
  assert.equal(isValidAndroidPackageName('single'), false);
  assert.equal(isValidAndroidPackageName('com.bad pkg'), false);
  assert.equal(isValidAndroidPackageName('123.invalid'), false);

  assert.deepEqual(
    normalizeAndroidPackages([
      ' com.android.chrome ',
      'com.android.chrome',
      'invalid pkg',
      'org.mozilla.firefox',
    ]),
    ['com.android.chrome', 'org.mozilla.firefox'],
  );

  assert.equal(
    computeAppBypassFingerprint('blacklist', ['org.b.app', 'com.a.app']),
    computeAppBypassFingerprint('blacklist', ['com.a.app', 'org.b.app']),
  );
  assert.equal(
    computeAppBypassFingerprint('all', ['com.a.app']),
    computeAppBypassFingerprint('all', []),
  );

  const visual = pickAppFallbackVisual('微信', 'com.tencent.mm');
  assert.equal(visual.glyph, '微');
  assert.match(visual.color, /^#[0-9A-F]{6}$/);
});

test('unsupported or partial selection is never coerced to all, and cannot trigger a write', async () => {
  for (const mode of ['direct', 'proxy', '', undefined, 'unknown']) {
    const stored = Object.freeze({ appBypassMode: mode, appBypassPackages: Object.freeze(['com.example.test']) });
    assert.throws(() => readAppBypassSelection(stored), /无效/);
    await assert.rejects(saveMobileAppBypassConfig(mode, stored.appBypassPackages), /无效/);
  }
  assert.throws(() => readAppBypassSelection({ appBypassMode: 'all' }), /无效/);
  assert.throws(() => readAppBypassSelection({ appBypassMode: 'all', appBypassPackages: ['invalid'] }), /无效/);
});
