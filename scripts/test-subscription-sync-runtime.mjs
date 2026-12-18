import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';

function harness(reply, failure) {
  const calls = [];
  const changes = [];
  let tunWrites = 0;
  const configErrors = {};
  const compiledErrors = ts.transpileModule(
    readFileSync(new URL('../src/lib/services/config-errors.ts', import.meta.url), 'utf8'),
    { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } },
  );
  new Function('exports', compiledErrors.outputText)(configErrors);
  const outcome = {};
  const compiled = ts.transpileModule(
    readFileSync(new URL('../src/lib/services/apply-outcome.ts', import.meta.url), 'utf8'),
    { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } },
  );
  new Function('require', 'exports', compiled.outputText)((name) => {
    assert.equal(name, './config-errors');
    return configErrors;
  }, outcome);
  const deps = {
    './apply-outcome': outcome,
    '@tauri-apps/api/core': {
      invoke: async (command, args) => {
        calls.push([command, args]);
        if (failure) throw failure;
        return typeof reply === 'function' ? reply(command, args) : reply;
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
  return { service: exports, calls, changes, tunWrites: () => tunWrites };
}

test('subscription sync uses unified proxy_config_sync_subscription without frontend TUN reconcile', async () => {
  const reply = { config: { id: 'cfg-1' }, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
  const h = harness(reply);
  assert.equal(await h.service.syncSubscriptionConfig('cfg-1'), reply);
  assert.deepEqual(h.calls, [['proxy_config_sync_subscription', { id: 'cfg-1' }]]);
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

test('subscription sync preserves kernel rollback_failed and non-retryable semantics instead of claiming safe rollback', async () => {
  const reply = {
    config: { id: 'sub-1' },
    contentUpdated: false,
    ruleSetsUpdated: 0,
    applyOutcome: {
      status: 'failed',
      trigger: 'subscription-updated',
      message: 'proxy rollback failed',
      stage: 'rollback',
      runtimeRollbackStatus: 'failed',
      retryable: false,
      localRolledBack: true,
    },
  };
  const h = harness(reply);
  await assert.rejects(
    h.service.syncSubscriptionConfig('sub-1'),
    (error) => {
      assert.equal(error.failurePhase, 'runtime_apply_rollback_failed');
      assert.match(error.message, /本地配置已恢复，但内核运行时回滚失败/);
      assert.equal(error.applyOutcome.runtimeRollbackStatus, 'failed');
      assert.equal(error.applyOutcome.retryable, false);
      return true;
    },
  );
  assert.equal(h.tunWrites(), 0);
});
