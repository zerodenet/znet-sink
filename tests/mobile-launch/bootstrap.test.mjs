import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import test from 'node:test';
import { mobileAppConfig } from '../ui-controls/mobile-app-config.ts';

// Load the real service without a WebView or Svelte runtime.
const hooks = registerHooks({
  resolve(specifier, context, next) {
    const stub = {
      '@tauri-apps/api/core': 'export const invoke = (...args) => globalThis.fixtureInvoke(...args)',
      './toast.svelte': 'export function warning() {}',
    }[specifier];
    if (stub) return { shortCircuit: true, url: `data:text/javascript,${encodeURIComponent(stub)}` };
    return next(specifier === './apply-outcome' ? './apply-outcome.ts' : specifier, context);
  },
});
const { getMobileBootstrapSnapshot } = await import('../../src/lib/services/core.ts');
hooks.deregister();
test.after(() => { delete globalThis.fixtureInvoke; });

const scope = { profileId: null, configRevision: '0', coreInstanceId: 0 };
const empty = {
  revision: 0, scope, generation: 0, platform: { platform: 'android' },
  activeProfileId: null, profiles: [], appConfig: { ...mobileAppConfig, activeProxyConfigId: null },
  configNodes: [], configPolicyGroups: [], runtimePolicyGroups: [], runtimeAvailable: false,
  probeHistory: { scope, observations: [] }, proxyMode: null, connectionStatus: null, tunStatus: null,
};

function read(value) {
  globalThis.fixtureInvoke = async (command, args) => {
    assert.equal(command, 'mobile_bootstrap_snapshot');
    assert.deepEqual(args, { reason: 'cold_start' });
    return value;
  };
  return getMobileBootstrapSnapshot('cold_start');
}

test('empty profiles and an absent mode are valid', async () => {
  assert.deepEqual(await read(empty), empty);
  for (const [proxyMode, expected] of [[{ mode: null }, null], [{ currentMode: 'rule' }, 'rule']]) {
    assert.equal((await read({ ...empty, proxyMode })).proxyMode.currentMode, expected);
  }
});

test('unknown TUN intent remains distinct from explicitly disabled', async () => {
  const running = structuredClone({ ...empty, tunStatus: { enabled: true } });
  delete running.appConfig.systemProxy.tun.enabled;
  assert.equal((await read(running)).tunStatus.desiredEnabled, true);
  running.appConfig.systemProxy.tun.enabled = false;
  assert.equal((await read(running)).tunStatus.desiredEnabled, false);
});

test('malformed successful replies have a fixed, payload-free message', async () => {
  const invalid = [null, undefined, 'invalid', [], {}, ...[
    { scope: null }, { scope: {} }, { platform: null }, { profiles: null }, { configNodes: {} },
    { configPolicyGroups: null }, { runtimePolicyGroups: {} }, { configPolicyGroups: [null] },
    { probeHistory: null }, { probeHistory: { scope, observations: null } },
    { probeHistory: { scope: null, observations: [] } }, { proxyMode: [] }, { appConfig: null },
    { appConfig: { ...empty.appConfig, core: {} } },
    { appConfig: { ...empty.appConfig, systemProxy: null } },
    { appConfig: null, tunStatus: { enabled: true } },
    ...[null, { enabled: 'invalid' }].map(tun => ({
      appConfig: { ...empty.appConfig, systemProxy: { ...empty.appConfig.systemProxy, tun } },
      tunStatus: { enabled: true },
    })),
  ].map(fields => ({ ...empty, ...fields }))];
  for (const value of invalid) await assert.rejects(read(value), { message: '读取启动状态失败' });
});

test('the original host rejection reaches the caller', async () => {
  const failure = { code: 'internal', message: 'Fixture: configuration unavailable' };
  globalThis.fixtureInvoke = async () => { throw failure; };
  await assert.rejects(getMobileBootstrapSnapshot(), error => error === failure);
});
