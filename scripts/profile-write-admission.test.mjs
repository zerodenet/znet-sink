import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';

function compile(file) {
  const source = readFileSync(new URL('../src/lib/services/' + file + '.ts', import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  return new Function('require', 'exports', outputText);
}
const config = compile('config');
const apply = {};
compile('apply-outcome')(null, apply);
const guard = { expectedRevision: 3, expectedActiveId: 'a', expectedSelectionGeneration: 0 };
const selection = { status: 'succeeded', trigger: 'switch-config', profileId: 'a', coreInstanceId: 'one', configRevision: '3' };
const uncertain = { code: 'config_apply_uncertain' };
function session(reply) {
  const calls = [], effects = [], api = {};
  const signal = { markChanged: () => effects.push('publish') };
  const ports = {
    './apply-outcome': apply,
    '@tauri-apps/api/core': { invoke: async (cmd, args) => { calls.push([cmd, args]); return reply(cmd, args); } },
    '@tauri-apps/api/event': {},
    './proxy-config-signal.svelte': { proxyConfigSignal: signal },
    './rule-set-signal.svelte': { ruleSetSignal: signal },
    './core-events.svelte': { coreEvents: { stop: async () => effects.push('stop'), start: async () => effects.push('start') } },
    './tun': { reconcileGuiTunRuntime: async () => effects.push('tun') },
  };
  config(key => ports[key], api);
  return { api, calls, effects };
}

for (const first of [undefined, guard]) {
  test((first ? 'guarded' : 'unguarded') + ' lost switch blocks other entry after list read', async () => {
    const h = session(cmd => { if (cmd === 'proxy_config_list') return []; throw new Error('fixture'); });
    await assert.rejects(h.api.setActiveProxyConfig('a', first));
    await h.api.listProxyConfigs();
    await assert.rejects(h.api.setActiveProxyConfig('b', first ? undefined : guard));
    assert.equal(h.calls.length, 2);
    assert.deepEqual(h.effects, []);
  });
}

test('desktop mismatched receipt cannot publish or restart', async () => {
  for (const patch of [{ profileId: 'b' }, { trigger: 'subscription-updated' }, { configRevision: '' }]) {
    const h = session(() => ({ ...selection, ...patch }));
    await assert.rejects(h.api.setActiveProxyConfig('a'), uncertain);
    assert.deepEqual(h.effects, []);
  }
});

test('row and bulk sync cannot replay after transport loss in either direction', async () => {
  for (const bulk of [false, true]) {
    const h = session(() => { throw new Error('fixture'); });
    const row = () => h.api.syncSubscriptionConfig('a');
    const all = () => h.api.syncAllSubscriptionConfigs();
    await assert.rejects(bulk ? all() : row());
    await assert.rejects(bulk ? row() : all());
    assert.equal(h.calls.length, 1);
  }
});

test('refresh +2 online and +1 offline only', async () => {
  for (const status of ['succeeded', 'failed', 'not-submitted']) {
    for (const revision of [4, 5, 6]) {
      const subscription = status === 'failed' ? { lastError: 'fixed', lastErrorReason: 'refresh_rollback' } : {};
      const h = session(() => ({ config: { id: 'a', revision, content: {}, subscription }, contentUpdated: true,
        ruleSetsUpdated: 0, applyOutcome: { ...selection, status, trigger: 'subscription-updated',
          coreInstanceId: status === 'succeeded' ? 'one' : null, configRevision: status === 'succeeded' ? String(revision) : null } }));
      const result = h.api.syncSubscriptionConfig('a', undefined, guard);
      if (revision !== (status === 'not-submitted' ? 4 : 5)) await assert.rejects(result, uncertain);
      else if (status === 'failed') await assert.rejects(result, { code: 'config_apply_failed' });
      else await result;
    }
  }
});

test('missing removal generation stops before IPC; wrong removed id cannot reconcile', async () => {
  const h = session(() => ({ removedId: 'b', wasActive: true, nextActiveId: null, stoppedRuntime: true }));
  const input = { id: 'a', expectedRevision: 3, expectedActive: true };
  await assert.rejects(h.api.removeProxyConfig(input));
  assert.equal(h.calls.length, 0);
  await assert.rejects(h.api.removeProxyConfig({ ...input, expectedSelectionGeneration: 0 }), uncertain);
  assert.equal(h.calls.length, 1);
  assert.deepEqual(h.effects, []);
});

test('selection notification does not contain user material', () => {
  assert.equal(apply.selectionMessage(selection, 'fixture').includes('fixture'), false);
});

for (const bound of [false, true]) {
  test((bound ? 'guarded' : 'desktop') + ' switches bind fresh IDs; conflict does not poison subsequent intent', async () => {
    let first = true;
    const h = session(() => {
      if (first) { first = false; throw { code: 'conflict' }; }
      return selection;
    });
    const choose = () => h.api.setActiveProxyConfig('a', bound ? guard : undefined);
    await assert.rejects(choose(), { code: 'conflict' });
    assert.deepEqual(h.effects, []);
    assert.deepEqual(await choose(), selection);
    assert.equal(h.calls.length, 2);
    const ids = new Set();
    for (const [cmd, { operationId, ...args }] of h.calls) {
      assert.equal(cmd, 'proxy_config_set_active');
      assert.match(operationId, /^[0-9a-f]{32}$/);
      ids.add(operationId);
      assert.deepEqual(args, bound ? { id: 'a', guard } : { id: 'a' });
    }
    assert.equal(ids.size, 2);
    assert.deepEqual(h.effects, ['stop', 'start', 'publish', 'publish', ...(bound ? [] : ['tun'])]);
  });
}

for (const kind of ['switch', 'refresh']) {
  test(kind + ' inspection binds original ID and kind; no status unlocks a lost write', async () => {
    const row = kind === 'switch' ? null : 'a';
    let id, receipt;
    const h = session((cmd, args) => {
      if (cmd === 'proxy_config_operation_status') return receipt;
      id = args.operationId;
      throw new Error('fixture');
    });
    const write = () => kind === 'switch' ? h.api.setActiveProxyConfig('a') : h.api.syncSubscriptionConfig('a', 'progress', guard);
    assert.equal(await h.api.inspectProfileOperation(row), null);
    await assert.rejects(write(), uncertain);
    assert.match(id, /^[0-9a-f]{32}$/);
    for (const status of ['committed', 'pending', 'published', 'failed', 'unknown']) {
      receipt = { operationId: id, kind, status };
      assert.equal(await h.api.inspectProfileOperation(row), status);
      await assert.rejects(write(), uncertain);
    }
    for (const mismatch of [null, { ...receipt, status: 'published', operationId: 'other' },
      { ...receipt, status: 'published', kind: 'other' }, { ...receipt, status: 'fixture' }]) {
      receipt = mismatch;
      assert.equal(await h.api.inspectProfileOperation(row), 'unknown');
      await assert.rejects(write(), uncertain);
    }
    assert.equal(h.calls.length, 10);
    for (const call of h.calls.slice(1)) assert.deepEqual(call, ['proxy_config_operation_status', { operationId: id }]);
    assert.deepEqual(h.effects, []);
  });
}

test('in-flight guard across entries rejects before IPC without creating a lost receipt', async () => {
  let release;
  const held = new Promise(resolve => { release = resolve; });
  const h = session(() => held);
  const pending = h.api.setActiveProxyConfig('a');
  await assert.rejects(h.api.setActiveProxyConfig('a', guard), { code: 'conflict' });
  await assert.rejects(h.api.syncAllSubscriptionConfigs(), { code: 'conflict' });
  assert.equal(h.calls.length, 1);
  release(selection);
  await pending;
  await h.api.setActiveProxyConfig('a', guard);
  assert.equal(h.calls.length, 2);
});
