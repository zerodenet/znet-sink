import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';

function harness(reply, failure) {
  const calls = [];
  const changes = [];
  let tunWrites = 0;
  const outcome = {};
  const compiled = ts.transpileModule(
    readFileSync(new URL('../src/lib/services/apply-outcome.ts', import.meta.url), 'utf8'),
    { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } },
  );
  new Function('exports', compiled.outputText)(outcome);
  const deps = {
    './apply-outcome': outcome,
    '@tauri-apps/api/event': { listen: async () => () => {} },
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

const guard = { expectedRevision: 3, expectedActiveId: 'a' };
const row = { id: 'a', revision: 4, content: {}, subscription: {} };
const online = { trigger: 'subscription-updated', profileId: 'a', status: 'succeeded', coreInstanceId: 'instance', configRevision: '5' };
const synced = { config: { ...row, revision: 5 }, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: online };

test('guarded refresh distinguishes explicit null, rule-only changes and offline receipts', async () => {
  for (const reply of [synced,
    { ...synced, contentUpdated: false, ruleSetsUpdated: 1, applyOutcome: { ...online, trigger: 'rule-set-updated' } },
    { ...synced, config: row, contentUpdated: false, applyOutcome: null },
    { ...synced, config: row, applyOutcome: { ...online, status: 'not-submitted', coreInstanceId: null, configRevision: null } },
  ]) {
    const h = harness(reply);
    assert.equal(await h.service.syncSubscriptionConfig('a', 'request', guard), reply);
    const { operationId, ...payload } = h.calls[0][1];
    assert.match(operationId, /^[0-9a-f]{32}$/);
    assert.deepEqual(payload, { id: 'a', requestId: 'request', guard });
    assert.equal(h.tunWrites(), 0);
  }
});

test('guarded refresh rejects stale, incomplete and contradictory receipts before publication', async () => {
  const { applyOutcome, ...missing } = synced;
  for (const reply of [missing, { ...synced, config: { ...row, revision: 3 } },
    { ...synced, config: row, applyOutcome: { ...online, configRevision: '4' } },
    { ...synced, applyOutcome: { ...online, configRevision: '4' } },
    { ...synced, applyOutcome: { ...online, profileId: 'other' } },
    { ...synced, applyOutcome: { ...online, status: 'failed', coreInstanceId: null, configRevision: null } },
    { ...synced, config: { ...synced.config, subscription: { pendingApply: { candidateRevision: 6 } } } },
    { ...synced, config: row, applyOutcome: null },
    { ...synced, config: row, contentUpdated: false, ruleSetsUpdated: 1, applyOutcome: null },
    { ...synced, applyOutcome: null }, { ...synced, ruleSetsUpdated: -1 },
    { ...synced, contentUpdated: false }, { ...synced, contentUpdated: false, ruleSetsUpdated: 1 },
    { ...synced, applyOutcome: { ...online, trigger: 'rule-set-updated' } },
    { ...synced, applyOutcome: { ...online, status: 'not-submitted' } },
  ]) {
    const h = harness(reply);
    await assert.rejects(h.service.syncSubscriptionConfig('a', undefined, guard), { code: 'config_apply_uncertain' });
    await assert.rejects(h.service.syncAllSubscriptionConfigs(), { code: 'config_apply_uncertain' });
    assert.equal(h.calls.length, 1);
    assert.deepEqual(h.changes, []);
  }
});

test('selection cannot treat absent or contradictory receipts as offline success', async () => {
  for (const reply of [null, { ...online, trigger: 'switch-config', status: 'not-submitted' }]) {
    const h = harness(reply);
    await assert.rejects(h.service.setActiveProxyConfig('a', guard), { code: 'config_apply_uncertain' });
    assert.deepEqual(h.changes, []);
    assert.equal(h.tunWrites(), 0);
  }
});

test('guarded writes bind the full source and generation without copying rejected payloads to exceptions', async () => {
  const expectedUrl = 'https://example.invalid/source?private-canary';
  const bound = { ...guard, expectedSelectionGeneration: 0, expectedUrl };
  const stale = harness({ ...synced, config: { ...synced.config, subscription: { url: 'https://example.invalid/source' } } });
  await assert.rejects(stale.service.syncSubscriptionConfig('a', undefined, bound), { code: 'config_apply_uncertain' });
  const reason = 'subscription_download';
  const h = harness(null, { code: 'failed', message: expectedUrl, details: { reason, debug: expectedUrl } });
  const error = await h.service.syncSubscriptionConfig('a', undefined, bound).catch(e => e);
  assert.equal(JSON.stringify(error).includes('private-canary'), false);
  assert.equal(error.details?.reason, reason);
  assert.ok(h.calls[0][1].guard.expectedUrl === expectedUrl);
  assert.equal(h.calls[0][1].guard.expectedSelectionGeneration, 0);
  const invalid = harness(null);
  await assert.rejects(invalid.service.setActiveProxyConfig('a', { ...guard, expectedSelectionGeneration: 2 ** 53 }));
  assert.equal(invalid.calls.length, 0);
});

test('removal rechecks replacement revision and selection generation before guarded delete', async () => {
  const replacement = { id: 'other', revision: 7, content: {}, subscription: { url: 'private-canary' } };
  const app = { activeProxyConfigId: 'a', selectionGeneration: 0 };
  const writes = [];
  const deps = {
    '$lib/services/config': {
      listProxyConfigs: async () => [row, replacement],
      removeProxyConfig: async input => {
        writes.push(input);
        return { removedId: 'a', nextActiveId: 'other', wasActive: true, stoppedRuntime: false };
      },
    },
    '$lib/services/core': { getAppConfig: async () => app },
    '$lib/services/subscription-outcome.svelte': { subscriptionUnconfirmed: () => false },
    '$lib/features/mobile/runtime': { getMobilePlatformSnapshot: async () => ({ kernelState: 'ready' }) },
    './types': {},
  };
  function load(file, exports = {}) {
    const { outputText } = ts.transpileModule(readFileSync(new URL('../src/lib/features/profile-removal/' + file, import.meta.url), 'utf8'),
      { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } });
    new Function('require', 'exports', outputText)(name => deps[name], exports);
    return exports;
  }
  const { removalInput } = load('types.ts', deps['./types']);
  const { profileRemovalGateway: gateway } = load('client.ts');
  const plan = async () => removalInput(await gateway.preview('a'), { kind: 'replace', replacementId: 'other' });
  const first = await plan();
  assert.equal(JSON.stringify(first).includes('private-canary'), false);
  replacement.revision++;
  await assert.rejects(gateway.commit(first), { code: 'conflict' });
  const second = await plan();
  app.selectionGeneration += 2;
  await assert.rejects(gateway.commit(second), { code: 'conflict' });
  replacement.subscription.lastErrorReason = 'unknown';
  assert.equal(await plan(), null);
  assert.equal(writes.length, 0);
  delete replacement.subscription.lastErrorReason;
  await gateway.commit(await plan());
  assert.deepEqual(writes, [{ id: 'a', expectedRevision: 4, expectedActive: true, expectedSelectionGeneration: 2,
    replacementId: 'other', expectedReplacementRevision: 8 }]);
});

test('subscription sync uses unified proxy_config_sync_subscription without frontend TUN reconcile', async () => {
  const reply = { config: { ...row, id: 'cfg-1' }, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
  const h = harness(reply);
  assert.equal(await h.service.syncSubscriptionConfig('cfg-1'), reply);
  const { operationId } = h.calls[0][1];
  assert.match(operationId, /^[0-9a-f]{32}$/);
  assert.deepEqual(h.calls, [['proxy_config_sync_subscription', { id: 'cfg-1', requestId: undefined, operationId }]]);
  assert.equal(h.tunWrites(), 0);
  assert.deepEqual(h.changes, [['profiles', false], ['rules']]);
});

const batchUnknown = { id: 'a', status: 'unknown', name: '', message: '订阅更新未完成，请核对' };
const batchFailed = { ...batchUnknown, id: 'b', status: 'failed' };
const batchCall = ['proxy_config_sync_all_subscriptions', undefined];

test('sync all uses proxy_config_sync_all_subscriptions without touching TUN', async () => {
  const result = { total: 2, succeeded: 1, failed: 1, errors: [batchUnknown] };
  const h = harness(result);
  assert.equal(await h.service.syncAllSubscriptionConfigs(), result);
  await assert.rejects(h.service.syncSubscriptionConfig('a'), { code: 'config_apply_uncertain' });
  await assert.rejects(h.service.syncAllSubscriptionConfigs(), { code: 'config_apply_uncertain' });
  assert.deepEqual(h.calls, [batchCall]);
  assert.deepEqual(h.changes, [['profiles', true], ['rules']]);
  assert.equal(h.tunWrites(), 0);
});

test('missing batch status makes the entire write uncertain, including unrelated rows', async () => {
  const result = { total: 2, succeeded: 1, failed: 1, errors: [{ id: 'a', name: '', message: '未完成' }] };
  const h = harness(result);
  await assert.rejects(h.service.syncAllSubscriptionConfigs(), { code: 'config_apply_uncertain' });
  await assert.rejects(h.service.syncSubscriptionConfig('a'), { code: 'config_apply_uncertain' });
  await assert.rejects(h.service.syncSubscriptionConfig('b'), { code: 'config_apply_uncertain' });
  await assert.rejects(h.service.syncAllSubscriptionConfigs(), { code: 'config_apply_uncertain' });
  await assert.rejects(h.service.setActiveProxyConfig('b'), error => {
    assert.equal(h.service.isBlockedByUnconfirmedRow(error), false);
    return error.code === 'config_apply_uncertain';
  });
  assert.deepEqual(h.calls, [batchCall]);
  assert.deepEqual(h.changes, []);
  assert.equal(h.tunWrites(), 0);
});

for (const mixed of [false, true]) {
  test(`${mixed ? 'mixed' : 'failed-only'} batch permits a new sync of the explicitly failed row`, async () => {
    const errors = mixed ? [batchUnknown, batchFailed] : [batchFailed];
    const result = { total: errors.length + 1, succeeded: 1, failed: errors.length, errors };
    const reply = { ...synced, config: { ...synced.config, id: 'b' }, applyOutcome: null };
    const h = harness(command => command === batchCall[0] ? result : reply);
    assert.equal(await h.service.syncAllSubscriptionConfigs(), result);
    assert.equal(h.service.profileWriteUnconfirmed(null), mixed);
    if (mixed) {
      await assert.rejects(h.service.syncSubscriptionConfig('a'), { code: 'config_apply_uncertain' });
      await assert.rejects(h.service.setActiveProxyConfig('b'), h.service.isBlockedByUnconfirmedRow);
    }
    assert.deepEqual(h.calls, [batchCall]);
    assert.deepEqual(h.changes, [['profiles', true], ['rules']]);
    assert.equal(await h.service.syncSubscriptionConfig('b'), reply);
    const { operationId } = h.calls[1][1];
    assert.match(operationId, /^[0-9a-f]{32}$/);
    assert.deepEqual(h.calls, [batchCall, ['proxy_config_sync_subscription', { id: 'b', requestId: undefined, operationId }]]);
    assert.deepEqual(h.changes, [['profiles', true], ['rules'], ['profiles', false], ['rules']]);
    assert.equal(h.tunWrites(), 0);
  });
}

test('failed sync emits sanitized uncertainty without invalidating signals or touching TUN', async () => {
  const error = new Error('candidate rejected');
  const h = harness(undefined, error);
  await assert.rejects(h.service.syncSubscriptionConfig('cfg-1'), cause => {
    assert.deepEqual(cause, { code: 'config_apply_uncertain' });
    return true;
  });
  await assert.rejects(h.service.syncSubscriptionConfig('cfg-1'), { code: 'config_apply_uncertain' });
  assert.equal(h.calls.length, 1);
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
  const input = { id: 'other', expectedActive: false, expectedRevision: 1, expectedSelectionGeneration: 0 };
  await h.service.removeProxyConfig(input);
  assert.equal(h.tunWrites(), 0);
  assert.deepEqual(h.calls, [['proxy_config_remove', { input }]]);
});

test('deleting an active configuration reconciles TUN after removal', async () => {
  const h = harness({ removedId: 'active', wasActive: true, nextActiveId: 'other', stoppedRuntime: false });
  const input = { id: 'active', replacementId: 'other', expectedActive: true, expectedRevision: 2,
    expectedReplacementRevision: 1, expectedSelectionGeneration: 4 };
  await h.service.removeProxyConfig(input);
  assert.equal(h.tunWrites(), 1);
  assert.deepEqual(h.calls, [['proxy_config_remove', { input }]]);
});

test('missing, unsafe or inconsistent deletion guards never leave the service', async () => {
  const h = harness(null);
  const base = { id: 'a', expectedRevision: 3, expectedActive: true, expectedSelectionGeneration: 4 };
  for (const patch of [{ expectedRevision: undefined }, { expectedActive: undefined }, { expectedSelectionGeneration: undefined },
    { expectedSelectionGeneration: 2 ** 53 }, { expectedSelectionGeneration: -1 }, { replacementId: 'b' }, { expectedReplacementRevision: 2 },
    { replacementId: 'a', expectedReplacementRevision: 2 }, { expectedActive: false, replacementId: 'b', expectedReplacementRevision: 2 }]) {
    await assert.rejects(h.service.removeProxyConfig({ ...base, ...patch }), { code: 'conflict' });
  }
  assert.equal(h.calls.length, 0);
});

test('rejected and uncertain activation never restart capture or announce a switch', async () => {
  for (const status of ['failed', 'unknown']) {
    const h = harness({ status, message: 'not confirmed' });
    await assert.rejects(h.service.setActiveProxyConfig('bad'), error => {
      assert.deepEqual(error, { code: 'config_apply_uncertain' });
      return true;
    });
    await assert.rejects(h.service.setActiveProxyConfig('a', guard), { code: 'config_apply_uncertain' });
    assert.equal(h.calls.length, 1);
    assert.equal(h.tunWrites(), 0);
    assert.deepEqual(h.changes, []);
  }
});
