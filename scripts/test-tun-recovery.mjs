import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';
import { createLatestRequestGate } from '../src/lib/services/latest-request-gate.js';

// Execute production service/store methods with controlled IPC responses.
// Svelte's state primitive is inert here; rendering remains covered by check/build.
function loadService(file, dependencies) {
  const source = readFileSync(new URL(`../src/lib/services/${file}`, import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  const exports = {};
  new Function('require', 'exports', '$state', outputText)((name) => {
    if (name.startsWith('$lib/features/')) return loadService(`../features/${name.slice('$lib/features/'.length)}.ts`, { ...dependencies, '$lib/services/latest-request-gate.js': { createLatestRequestGate }, '$lib/services/node-state-reconcile': loadService('node-state-reconcile.ts', {}) });
    assert.ok(name in dependencies, `unexpected dependency: ${name}`);
    return dependencies[name];
  }, exports, Object.assign((value) => value, { raw: (value) => value }));
  return exports;
}

function tunService({
  status, stop, start = () => {}, recover = () => {}, profile = {},
  settings = { systemProxy: { tun: { enabled: true } }, dns: { servers: { upstream: { type: 'udp', host: '1.1.1.1' } } } },
  readEffective = () => settings,
  connectionStatus = () => ({ coreAvailable: true, processState: 'running' }),
  coreHealth = () => ({ healthy: true }),
  startCore = () => { calls.push('start_core'); },
}) {
  const config = settings;
  const calls = [];
  const service = loadService('tun.ts', {
    '@tauri-apps/api/core': {
      async invoke(command) {
        if (command === 'proxy_config_list') return [{ id: 'active', content: profile }];
        if (command === 'gui_tun_status') return status();
        if (command === 'gui_tun_recover') { calls.push('recover'); return recover(); }
        if (command === 'gui_tun_enable') { calls.push('start'); return start(); }
        if (command === 'gui_tun_disable') { calls.push('stop'); return stop(); }
        throw new Error(`unexpected command: ${command}`);
      },
    },
    './core': {
      async getAppConfig() { return config; },
      async getClientSettings() { return readEffective(); },
      async getGuiZeroCapabilities() { return null; },
      async getGuiConnectionStatus() { return connectionStatus(); },
      async getGuiCoreHealth() { return coreHealth(); },
      async startCoreProcess() { return startCore(); },
      async updateAppConfig(patch) { calls.push(`save:${patch.systemProxy.tun.enabled}`); Object.assign(config.systemProxy.tun, patch.systemProxy.tun); },
    },
    '$lib/services/kernel-capabilities': { projectClientKernelFeatures: () => ({
      tunDnsHijack: { state: 'supported' }, tunDnsSystemAuto: { state: 'supported' },
    }) },
  });
  return { service, config, calls };
}

const snapshot = (enabled, desiredEnabled = enabled) => ({ enabled, desiredEnabled, supported: true });

test('TUN readiness and enable use effective DNS settings instead of raw fallback defaults', async () => {
  const { service, calls } = tunService({
    status: () => ({ ...snapshot(true), healthy: true }),
    settings: {
      systemProxy: { tun: { enabled: true, dnsHijack: true } },
      dns: { servers: { upstream: { type: 'udp', host: '1.1.1.1' } } },
    },
  });
  assert.equal((await service.inspectTunDnsHijackReadiness()).state, 'ready');
  assert.equal((await service.enableGuiTun()).healthy, true);
  assert.deepEqual(calls, ['save:true']);
});

test('effective settings failure does not mask TUN state or block stopping it', async () => {
  const failure = { code: 'native_validation_failed', message: 'invalid configuration references' };
  let enabled = true;
  const { service, calls } = tunService({
    status: () => ({ ...snapshot(enabled), healthy: enabled }),
    stop: () => { enabled = false; },
    readEffective: () => { throw failure; },
  });

  assert.equal((await service.getGuiTunStatus()).enabled, true);
  assert.equal((await service.reconcileGuiTunRuntime()).enabled, true);
  const stopped = await service.disableGuiTun();
  assert.equal(stopped.enabled, false);
  assert.equal(stopped.desiredEnabled, false);
  assert.deepEqual(calls, ['save:false', 'stop']);
  await assert.rejects(service.enableGuiTun(), (error) => error === failure);
  assert.deepEqual(calls, ['save:false', 'stop']);
});

test('unreachable runtime: explicit OFF persists before stop and survives failure', async () => {
  const failure = { code: 'refused', message: 'unreachable' };
  const { service, config, calls } = tunService({
    status: () => Promise.reject(failure), stop: () => Promise.reject(failure),
  });
  await assert.rejects(service.disableGuiTun(), (error) => error === failure);
  assert.equal(config.systemProxy.tun.enabled, false);
  assert.deepEqual(calls, ['save:false', 'stop']);
});

test('lost stop reply succeeds only after a stopped runtime is observed', async () => {
  let stopped = false;
  const { service, calls } = tunService({
    status: () => snapshot(!stopped),
    stop: () => { stopped = true; throw { code: 'timeout' }; },
  });
  assert.equal((await service.disableGuiTun()).enabled, false);
  assert.deepEqual(calls, ['save:false', 'stop']);
});

test('successful stop acknowledgement with running status remains an error', async () => {
  const { service, config } = tunService({ status: () => snapshot(true), stop: () => snapshot(true) });
  await assert.rejects(service.disableGuiTun(), { code: 'tun_stop_unconfirmed' });
  assert.equal(config.systemProxy.tun.enabled, false);
});

test('source TUN declarations do not block cancelling client intent', async () => {
  for (const tun of [null, { name: 'profile-tun' }]) {
    const { service, config, calls } = tunService({ status: () => snapshot(false), profile: { runtime: { tun } } });
    await service.disableGuiTun();
    assert.equal(config.systemProxy.tun.enabled, false);
    assert.deepEqual(calls, ['save:false']);
  }
});

function storeHarness({ status, desired = true, restart = async () => ({}) }) {
  const notifications = [];
  const { guiState } = loadService('gui-state.svelte.ts', {
    './store.svelte': { store: { interactionSurface: { features: new Map([['tun', { operable: true }]]) } } },
    './kernel-health': loadService('kernel-health.ts', {}),
    './core': { getAppConfig: async () => ({ systemProxy: { tun: { enabled: desired } } }), restartCoreProcess: restart, trayUpdateStatus: async () => {} },
    './tun': { getGuiTunStatus: status },
    './toast.svelte': Object.fromEntries(['error', 'success', 'warning'].map((level) => [level, (message) => notifications.push({ level, message })])),
    './telemetry': { tracedOperation: async (_area, _operation, operation) => operation() },
    './latest-request-gate.js': { createLatestRequestGate },
    './runtime-status-observer': loadService('runtime-status-observer.ts', {}),
    '$lib/features/runtime/observation.svelte': loadService('../features/runtime/observation.svelte.ts', { '$lib/services/latest-request-gate.js': { createLatestRequestGate } }),
    './node-state-reconcile': {},
  });
  guiState.isInitializing = false;
  guiState.connection = { processState: 'running', coreAvailable: true };
  guiState.refreshRuntimeState = async () => {};
  guiState.refreshSelfTest = async () => {};
  return { state: guiState, notifications };
}

test('query failure keeps last observation, exposes unknown and allows cancelling saved ON', async () => {
  const { state } = storeHarness({ status: async () => { throw { message: 'pipe unavailable' }; } });
  const previous = snapshot(false, true);
  state.tunStatus = previous;
  await state.refreshTunStatus();
  assert.equal(state.tunStatus, previous);
  assert.equal(state.tunStatusError, 'pipe unavailable');
  assert.equal(state.isTunSwitchOn, true);
  assert.equal(state.canDisableTun, true);
  let disabled = false;
  state.disableTun = async () => { disabled = true; };
  state.enableTun = () => assert.fail('must not enable on unknown state');
  await state.toggleTun();
  assert.equal(disabled, true);
});

test('old query cannot overwrite a newer confirmed snapshot', async () => {
  let resolveOld;
  let queries = 0;
  const { state } = storeHarness({ status: () => ++queries === 1
    ? new Promise((resolve) => { resolveOld = resolve; }) : Promise.resolve(snapshot(true)) });
  const old = state.refreshTunStatus();
  await state.refreshTunStatus();
  resolveOld(snapshot(false));
  await old;
  assert.equal(state.isTunEnabled, true);
});

test('restart discards in-flight old status and warns about partial restoration', async () => {
  let resolveOld;
  const { state, notifications } = storeHarness({
    status: () => new Promise((resolve) => { resolveOld = resolve; }),
    restart: async () => ({ tunRestoreError: { message: 'restore timeout' } }),
  });
  const old = state.refreshTunStatus();
  await state.restartCore();
  resolveOld(snapshot(false));
  await old;
  assert.equal(state.tunStatus, null);
  assert.ok(state.tunStatusError);
  assert.equal(notifications.length, 1);
  assert.equal(notifications[0].level, 'warning');
  assert.match(notifications[0].message, /restore timeout/);
});

test('restart and TUN mutation guards prevent overlapping user actions', () => {
  const { state } = storeHarness({ status: async () => snapshot(true) });
  state.tunStatus = snapshot(true);
  state.isSwitchingTun = true;
  assert.equal(state.canRestartCore, false);
  state.isSwitchingTun = false;
  state.isStoppingCore = true;
  assert.equal(state.canDisableTun, false);
  assert.equal(state.canEnableTun, false);
});

for (const profileOwned of [false, true]) {
  test(`enabled but unhealthy TUN is never a successful enable (profile owned: ${profileOwned})`, async () => {
    const { service } = tunService({
      status: () => ({ ...snapshot(true), healthy: false }),
      profile: profileOwned ? { runtime: { tun: {} } } : {},
    });
    await assert.rejects(service.enableGuiTun(), {
      code: 'tun_start_unconfirmed',
    });
  });
}

test('healthy enabled TUN can confirm an explicit enable', async () => {
  const { service, calls } = tunService({ status: () => ({ ...snapshot(true), healthy: true }) });
  assert.equal((await service.enableGuiTun()).healthy, true);
  assert.deepEqual(calls, ['save:true']);
});


test('stopped TUN with a cleanup error must not be reported as successfully disabled', async () => {
  const { service, config } = tunService({
    status: () => ({ ...snapshot(false), lastError: 'route cleanup failed' }), stop: () => {},
  });
  await assert.rejects(service.disableGuiTun(), error => error.code === 'tun_stop_unconfirmed');
  assert.equal(config.systemProxy.tun.enabled, false);
});

test('manual recovery waits for the command and preserves desired TUN state', async () => {
  let release;
  const pending = new Promise(resolve => { release = resolve; });
  const { service, calls, config } = tunService({
    status: () => ({ ...snapshot(true), healthy: true }), recover: () => pending,
  });
  let completed = false;
  const result = service.recoverGuiTun().then(value => { completed = true; return value; });
  await Promise.resolve();
  assert.equal(completed, false);
  release();
  assert.equal((await result).healthy, true);
  assert.equal(config.systemProxy.tun.enabled, true);
  assert.deepEqual(calls, ['recover']);
});

test('manual recovery cannot claim success while egress or host DNS remains unhealthy', async () => {
  const { service } = tunService({ status: () => ({ ...snapshot(true), healthy: false, lastError: 'no default route' }) });
  await assert.rejects(service.recoverGuiTun(), error => error.message === 'no default route');
  const { service: dnsBroken } = tunService({
    status: () => ({ ...snapshot(true), healthy: true, hostDns: { state: 'error', error: 'dns hijack failed' } }),
  });
  await assert.rejects(dnsBroken.recoverGuiTun(), error => error.message === 'dns hijack failed');
});

test('confirmed stopped TUN with saved intent toggles ON instead of silently disabling', async () => {
  const { state } = storeHarness({ status: async () => snapshot(false, true) });
  await state.refreshTunStatus();
  assert.equal(state.tunStatusError, null);
  assert.equal(state.isTunEnabled, false);
  assert.equal(state.isTunDesiredEnabled, true);
  let enabled = false;
  state.enableTun = async () => { enabled = true; return { ok: true }; };
  state.disableTun = () => assert.fail('confirmed stopped TUN must enable when toggled');
  await state.toggleTun();
  assert.equal(enabled, true);
});

test('destroyed runtime owner rejects delayed TUN reads and saved-intent fallback', async () => {
  let resolve;
  const pending = new Promise((done) => { resolve = done; });
  const { state } = storeHarness({ status: () => pending });
  const previous = snapshot(false, false);
  state.tunStatus = previous;
  const read = state.refreshTunStatus();
  state.destroy();
  resolve(snapshot(true));
  await read;
  assert.equal(state.tunStatus, previous);
  assert.equal(state.isTunEnabled, false);
});

test('TUN enable works on a degraded-but-reachable kernel without starting a duplicate process', async () => {
  let enabled = false;
  const { service, calls } = tunService({
    status: () => ({ ...snapshot(enabled), healthy: enabled }),
    start: () => { enabled = true; },
    connectionStatus: () => ({ coreAvailable: true, processState: 'running', healthy: false, forwardingReady: false }),
    coreHealth: () => ({ healthy: false, healthStatus: 'degraded', forwardingReady: false }),
  });
  const confirmed = await service.enableGuiTun();
  assert.equal(confirmed.enabled, true);
  assert.equal(confirmed.healthy, true);
  assert.ok(!calls.includes('start_core'), 'must not spawn duplicate kernel when IPC is reachable');
  assert.deepEqual(calls, ['save:true', 'start']);
});

test('TUN enable refuses to start a duplicate kernel when process is alive but IPC is unreachable', async () => {
  const { service, calls } = tunService({
    status: () => ({ ...snapshot(false), healthy: false }),
    connectionStatus: () => ({
      coreAvailable: false,
      processState: 'running',
      healthProbeErrorCode: 'timeout',
      healthProbeError: 'IPC request timed out',
    }),
  });
  await assert.rejects(
    service.enableGuiTun(),
    (err) => String(err?.message ?? err).includes('未重复启动内核'),
  );
  assert.ok(!calls.includes('start_core'), 'must not call startCoreProcess when processState === running');
});
