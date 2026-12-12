import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';
const source = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
function between(start, end) {
  const from = source.indexOf(start), to = source.indexOf(end, from + start.length);
  assert.ok(from >= 0 && to > from);
  return source.slice(from, to);
}
const methods = between('get dnsEffectiveSnapshot()', 'async refreshProfileSettings(')
  + between('async saveDnsSettings(', 'async setIpv6Enabled(');
const preconditions = stripTypeScriptTypes(between('export function validateDnsSavePreconditions(', 'export function validateBatchCloseInventoryId(').replace('export function', 'function'));
const readback = stripTypeScriptTypes(between('async function loadMobileDnsEditSnapshot()', 'const DEV_DEMO_ALLOWED'));
function setup(scenario) {
  const calls = [], toasts = [], writes = [];
  const dns = { enabled: true, dnsHijack: false, config: { servers: ['synthetic-dns'] } };
  const Store = new Function('guiApplyDnsConfig', 'getDnsEditSnapshot', 'buildMobileDnsDraft',
    'isDnsConflictError', 'formatMobileErrorMessage', preconditions + readback + stripTypeScriptTypes(`class Store { ${methods} }`) + '\nreturn Store;')(
    async input => {
      calls.push('save');
      writes.push(input);
      if (scenario === 'save-failed') throw Error('synthetic write failure');
      if (scenario === 'conflict') throw { code: 'conflict' };
      return { ok: true, applied: false };
    },
    async () => {
      calls.push('read');
      if (scenario === 'read-failed') throw Error('synthetic read failure');
      return { config: dns.config, disabled: scenario === 'disabled', dnsHijack: false, digest: 'confirmed-digest' };
    },
    (_, input) => ({ ok: true, projected: { ...dns, enabled: input.mode !== 'disabled' } }),
    e => e?.code === 'conflict', (_e, fallback) => fallback,
  );
  const store = Object.assign(new Store(), { demoMode: false, dnsLoadState: 'loaded', dnsAppConfig: dns,
    dnsEffectiveDigest: 'original-digest', dnsLoadError: null,
    syncEffectiveDns(value, digest) { this.dnsAppConfig = value; this.dnsEffectiveDigest = digest; this.dnsLoadState = 'loaded'; },
    showToast(message) { toasts.push(message); },
  });
  return { store, calls, writes, toasts, save: (mode = 'real') => store.saveDnsSettings({ mode }, { baseDns: dns, expectedDigest: 'original-digest' }) };
}
test('offline disable distinguishes client preference from effective profile DNS', async () => {
  for (const scenario of ['disabled', 'profile-wins']) {
    const { store, calls, writes, toasts, save } = setup(scenario);
    const matches = scenario === 'disabled';
    assert.equal(await save('disabled'), matches);
    assert.equal(writes[0].disabled, true);
    assert.equal(store.dnsEffectiveSnapshot.dns.enabled, !matches);
    assert.equal(store.dnsEffectiveSnapshot.digest, 'confirmed-digest');
    assert.equal(toasts.includes('DNS 设置已更新'), matches);
    if (!matches) {
      assert.match(store.lastActionError, /偏好已保存.*仍启用/);
      assert.equal(await save('disabled'), false);
    }
    assert.deepEqual(calls, ['save', 'read']);
  }
});
test('confirmed save and readback alone report updated', async () => {
  const { store, calls, toasts, save } = setup('success');
  assert.equal(await save(), true);
  assert.deepEqual(calls, ['save', 'read']);
  assert.deepEqual(toasts, ['DNS 设置已更新']);
  assert.equal(store.dnsLoadState, 'loaded');
});
test('save failure never reads back or reports a saved configuration', async () => {
  const { calls, toasts, save } = setup('save-failed');
  assert.equal(await save(), false);
  assert.deepEqual(calls, ['save']);
  assert.deepEqual(toasts, ['保存 DNS 设置失败']);
});
test('saved but unconfirmed readback blocks replay and retains explicit uncertainty', async () => {
  const { store, calls, toasts, save } = setup('read-failed');
  assert.equal(await save(), false);
  assert.deepEqual(calls, ['save', 'read']);
  assert.equal(store.dnsLoadState, 'error');
  assert.equal(store.dnsEffectiveDigest, null);
  assert.match(store.lastActionError, /已保存.*回读未确认/);
  assert.ok(!toasts.includes('DNS 设置已更新'));
  assert.equal(await save(), false);
  assert.deepEqual(calls, ['save', 'read'], 'an unconfirmed save must not blindly repeat the write');
});
test('version conflict refreshes authority and never reports saved', async () => {
  const { calls, toasts, save } = setup('conflict');
  assert.equal(await save(), false);
  assert.deepEqual(calls, ['save', 'read']);
  assert.deepEqual(toasts, ['DNS 配置已被其他页面修改，请确认最新配置后重新保存']);
});
