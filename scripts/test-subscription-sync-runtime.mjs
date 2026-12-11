import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';

function harness(reply, failure) {
  const calls = [];
  const changes = [];
  const listeners = new Map();
  let tunWrites = 0;
  const outcome = {};
  const compiled = ts.transpileModule(
    readFileSync(new URL('../src/lib/services/apply-outcome.ts', import.meta.url), 'utf8'),
    { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } },
  );
  new Function('exports', compiled.outputText)(outcome);
  const deps = {
    './apply-outcome': outcome,
    '@tauri-apps/api/core': {
      invoke: async (command, args) => {
        calls.push([command, args]);
        if (failure) throw failure;
        return typeof reply === 'function' ? reply(command, args) : reply;
      },
    },
    '@tauri-apps/api/event': {
      listen: async (event, handler) => {
        listeners.set(event, handler);
        return () => { listeners.delete(event); };
      },
    },
    './core-events.svelte': { coreEvents: { stop: async () => {}, start: async () => {} } },
    './proxy-config-signal.svelte': {
      proxyConfigSignal: { revision: 0, markChanged: (value) => changes.push(['profiles', value]) },
    },
    './rule-set-signal.svelte': { ruleSetSignal: { markChanged: () => changes.push(['rules']) } },
    './tun': { reconcileGuiTunRuntime: async () => { tunWrites++; } },
  };
  const { outputText } = ts.transpileModule(
    readFileSync(new URL('../src/lib/services/config.ts', import.meta.url), 'utf8'),
    { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } },
  );
  const exports = {};
  new Function('require', 'exports', outputText)((name) => {
    assert.ok(name in deps, `unexpected dependency: ${name}`);
    return deps[name];
  }, exports);
  return { service: exports, calls, changes, listeners, tunWrites: () => tunWrites };
}

test('subscription progress is scoped to the request and can be unsubscribed', async () => {
  const h = harness();
  const progress = [];
  const unlisten = await h.service.listenSubscriptionConfigProgress('mine', (event) => progress.push(event));
  const event = 'proxy-configs:sync-progress';
  const payload = { requestId: 'mine', configId: 'cfg-1', stage: 'saving_config' };
  h.listeners.get(event)({ payload: { ...payload, requestId: 'other' } });
  h.listeners.get(event)({ payload });
  assert.deepEqual(progress, [payload]);
  unlisten();
  assert.equal(h.listeners.has(event), false);
});

test('subscription sync uses unified proxy_config_sync_subscription without frontend TUN reconcile', async () => {
  const reply = { config: { id: 'cfg-1' }, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
  const h = harness(reply);
  assert.equal(await h.service.syncSubscriptionConfig('cfg-1', 'sync-1'), reply);
  assert.deepEqual(h.calls, [['proxy_config_sync_subscription', { id: 'cfg-1', requestId: 'sync-1' }]]);
  assert.equal(h.tunWrites(), 0);
  assert.deepEqual(h.changes, [['profiles', false], ['rules']]);
});

test('sync all uses proxy_config_sync_all_subscriptions without touching TUN', async () => {
  const result = { total: 2, succeeded: 1, failed: 1, errors: [] };
  const h = harness(result);
  assert.equal(await h.service.syncAllSubscriptionConfigs(), result);
  assert.deepEqual(h.calls, [['proxy_config_sync_all_subscriptions', undefined]]);
  assert.equal(h.tunWrites(), 0);
});

test('failed sync propagates error without invalidating signals or touching TUN', async () => {
  const error = new Error('candidate rejected');
  const h = harness(undefined, error);
  await assert.rejects(h.service.syncSubscriptionConfig('cfg-1'), error);
  assert.deepEqual(h.changes, []);
  assert.equal(h.tunWrites(), 0);
});

for (const operation of ['createProxyConfig', 'importProxyConfig']) {
  test(`saving an inactive configuration via ${operation} cannot reconcile TUN`, async () => {
    const h = harness([{ id: 'inactive' }, null]);
    await h.service[operation]({ name: 'saved', content: {}, activate: false });
    assert.equal(h.tunWrites(), 0);
    assert.deepEqual(h.changes, [['profiles', false], ['rules']]);
  });
}

test('detaching subscription attribute keeps runtime capture untouched', async () => {
  const h = harness({ id: 'cfg-1', subscription: null });
  await h.service.detachSubscriptionConfig('cfg-1');
  assert.equal(h.tunWrites(), 0);
  assert.deepEqual(h.calls, [['proxy_config_detach_subscription', { id: 'cfg-1' }]]);
});

test('deleting an inactive configuration never reconciles TUN', async () => {
  const h = harness({ removedId: 'other', wasActive: false, nextActiveId: null, stoppedRuntime: false });
  await h.service.removeProxyConfig({ id: 'other' });
  assert.equal(h.tunWrites(), 0);
  assert.deepEqual(h.calls, [['proxy_config_remove', { input: { id: 'other' } }]]);
});

test('deleting an active configuration reconciles TUN after removal', async () => {
  const h = harness({ removedId: 'active', wasActive: true, nextActiveId: 'other', stoppedRuntime: false });
  await h.service.removeProxyConfig({ id: 'active', replacementId: 'other' });
  assert.equal(h.tunWrites(), 1);
  assert.deepEqual(h.calls, [['proxy_config_remove', { input: { id: 'active', replacementId: 'other' } }]]);
});

test('rejected and uncertain activation never restart capture or announce a switch', async () => {
  for (const status of ['failed', 'unknown']) {
    const h = harness({ status, message: 'not confirmed' });
    await assert.rejects(h.service.setActiveProxyConfig('bad'), /not confirmed/);
    assert.equal(h.tunWrites(), 0);
    assert.deepEqual(h.changes, []);
  }
});
