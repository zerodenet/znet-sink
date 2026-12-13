import assert from 'node:assert/strict';
import test from 'node:test';

import {
  APP_BYPASS_MODE_OPTIONS,
  computeAppBypassFingerprint,
  formatAppBypassCaptureScope,
  formatAppBypassSubtitle,
  formatAppBypassSummary,
  fromNativeAppBypassMode,
  isValidAndroidPackageName,
  normalizeAndroidPackages,
  pickAppFallbackVisual,
  readAppBypassSelection,
  toNativeAppBypassMode,
} from '../src/lib/services/mobile-app-bypass.ts';

test('two selectable modes and native mappings remain exact', () => {
  assert.deepEqual(
    APP_BYPASS_MODE_OPTIONS.map((o) => [o.value, o.label]),
    [
      ['direct', '选中直连'],
      ['proxy', '选中代理'],
    ],
  );
  assert.equal(toNativeAppBypassMode('all'), 'all');
  assert.equal(toNativeAppBypassMode('direct'), 'blacklist');
  assert.equal(toNativeAppBypassMode('proxy'), 'whitelist');

  assert.equal(fromNativeAppBypassMode('all'), 'all');
  assert.equal(fromNativeAppBypassMode('blacklist'), 'direct');
  assert.equal(fromNativeAppBypassMode('whitelist'), 'proxy');
  assert.equal(fromNativeAppBypassMode(undefined), 'all');
  assert.equal(fromNativeAppBypassMode('unknown'), 'all');
});

test('unrestricted policy never reactivates dormant packages or hides invalid whitelists', () => {
  const packages = ['com.example.app'];
  assert.deepEqual(readAppBypassSelection({ appBypassMode: 'all', appBypassPackages: packages }),
    { mode: 'all', packages: [] });
  assert.deepEqual(readAppBypassSelection({ appBypassMode: 'whitelist', appBypassPackages: [] }),
    { mode: 'proxy', packages: [] });
});

test('summaries, subtitles, and capture scopes reflect tri-state accurately', () => {
  assert.deepEqual(APP_BYPASS_MODE_OPTIONS.map((option) => option.description), [
    '选中的应用直连，其余应用按当前策略分流。',
    '仅选中的应用按当前策略分流，其余应用直连。',
  ]);

  assert.equal(formatAppBypassSummary('all', 3), '默认分流');
  assert.equal(formatAppBypassSummary('direct', 3), '直连 · 3 个');
  assert.equal(formatAppBypassSummary('proxy', 2), '经过代理 · 2 个');

  assert.equal(formatAppBypassSubtitle('all', 0), '遵循当前分流策略');
  assert.equal(formatAppBypassSubtitle('direct', 0), '遵循当前分流策略');
  assert.equal(formatAppBypassSubtitle('direct', 2), '2 个应用直连绕过代理');
  assert.equal(formatAppBypassSubtitle('proxy', 0), '请至少选择 1 个应用');
  assert.equal(formatAppBypassSubtitle('proxy', 2), '仅 2 个已选应用经过代理');

  assert.equal(formatAppBypassCaptureScope('all', 0), '全部流量');
  assert.equal(formatAppBypassCaptureScope('direct', 2), '全部流量（直连排除 2 个）');
  assert.equal(formatAppBypassCaptureScope('proxy', 0), '未选择代理应用');
  assert.equal(formatAppBypassCaptureScope('proxy', 2), '仅代理已选 2 个应用');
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
    computeAppBypassFingerprint('direct', ['org.b.app', 'com.a.app']),
    computeAppBypassFingerprint('direct', ['com.a.app', 'org.b.app']),
  );
  assert.equal(
    computeAppBypassFingerprint('all', ['com.a.app']),
    computeAppBypassFingerprint('all', []),
  );

  const visual = pickAppFallbackVisual('微信', 'com.tencent.mm');
  assert.equal(visual.glyph, '微');
  assert.match(visual.color, /^#[0-9A-F]{6}$/);
});
