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
  fromNativeAppBypassMode,
  isValidAndroidPackageName,
  normalizeAndroidPackages,
  pickAppFallbackVisual,
  toNativeAppBypassMode,
} from '../src/lib/services/mobile-app-bypass.ts';

test('tri-state mode options and native mappings remain exact', () => {
  assert.deepEqual(
    APP_BYPASS_MODE_OPTIONS.map((o) => [o.value, o.label]),
    [
      ['all', '全部'],
      ['direct', '直连'],
      ['proxy', '经过代理'],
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

test('summaries, subtitles, and capture scopes reflect tri-state accurately', () => {
  assert.equal(formatAppBypassModeLabel('all'), '全部');
  assert.equal(formatAppBypassModeLabel('direct'), '直连');
  assert.equal(formatAppBypassModeLabel('proxy'), '经过代理');
  assert.equal(formatAppBypassModeDescription('all'), '所有应用流量均经过代理。');
  assert.equal(
    formatAppBypassModeDescription('direct'),
    '以下选中的应用直连绕过代理，其余应用经过代理。',
  );
  assert.equal(
    formatAppBypassModeDescription('proxy'),
    '仅以下选中的应用经过代理，其余应用直连。',
  );

  assert.equal(formatAppBypassSummary('all', 3), '全部');
  assert.equal(formatAppBypassSummary('direct', 3), '直连 · 3 个');
  assert.equal(formatAppBypassSummary('proxy', 2), '经过代理 · 2 个');

  assert.equal(formatAppBypassSubtitle('all', 0), '所有应用流量均经过代理');
  assert.equal(formatAppBypassSubtitle('direct', 0), '暂未选择直连绕过应用');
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
