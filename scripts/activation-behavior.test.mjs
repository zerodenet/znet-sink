import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';

// Run the service and its actual outcome classifier. Only replace the host and effect ports.
function compile(file) {
  const source = readFileSync(new URL(`../src/lib/services/${file}.ts`, import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  const load = new Function('require', 'exports', outputText);
  return (ports = {}) => {
    const api = {};
    load(name => {
      assert.ok(Object.hasOwn(ports, name), `unexpected dependency: ${name}`);
      return ports[name];
    }, api);
    return api;
  };
}

const outcome = compile('apply-outcome')();
const config = compile('config');
const id = 'target';
const guard = Object.freeze({
  expectedRevision: 7, expectedActiveId: null, expectedSelectionGeneration: 0,
  expectedUrl: 'https://example.invalid/fixture',
});
const online = Object.freeze({
  trigger: 'switch-config', profileId: id, status: 'succeeded', coreInstanceId: 'instance', configRevision: '7',
});
const offline = { ...online, status: 'not-submitted', coreInstanceId: null, configRevision: null };
const failed = { ...offline, status: 'failed', message: '本次未能应用所选配置' };

function harness(reply, failure) {
  const calls = [];
  const effects = [];
  const service = config({
    './apply-outcome': outcome,
    '@tauri-apps/api/event': { listen: async () => () => {} },
    '@tauri-apps/api/core': {
      invoke: async (command, args) => {
        calls.push([command, structuredClone(args)]);
        if (failure) throw failure;
        return reply;
      },
    },
    './core-events.svelte': { coreEvents: {
      stop: async () => { effects.push('stop'); },
      start: async () => { effects.push('start'); },
    } },
    './proxy-config-signal.svelte': { proxyConfigSignal: { markChanged: value => effects.push(['profiles', value]) } },
    './rule-set-signal.svelte': { ruleSetSignal: { markChanged: () => effects.push('rules') } },
    './tun': { reconcileGuiTunRuntime: async () => { effects.push('tun'); } },
  });
  return {
    activate: service.setActiveProxyConfig, sync: service.syncSubscriptionConfig,
    inspect: service.inspectProfileOperation, syncAll: service.syncAllSubscriptionConfigs, calls, effects,
    unconfirmed: service.profileWriteUnconfirmed,
  };
}

function checkCall(calls, expected, command = 'proxy_config_set_active') {
  assert.equal(calls.length, 1);
  assert.equal(calls[0][0], command);
  const { operationId, ...args } = calls[0][1];
  assert.ok(typeof operationId === 'string' && /^[0-9a-f]{32}$/.test(operationId), 'invalid operation ID');
  assert.deepEqual(args, expected);
  return operationId;
}

test('independent sync intents after conflict do not reuse operation or progress IDs', async () => {
  const h = harness(null, { code: 'conflict' });
  const requestId = 'a'.repeat(32);
  const seen = new Set([requestId]);
  for (const optional of [undefined, guard]) {
    for (let intent = 0; intent < 2; intent++) {
      await assert.rejects(h.sync(id, requestId, optional), { code: 'conflict' });
      const expected = optional ? { id, requestId, guard } : { id, requestId };
      const operationId = checkCall(h.calls, expected, 'proxy_config_sync_subscription');
      assert.ok(!seen.has(operationId), 'reused operation or progress ID');
      seen.add(operationId);
      h.calls.length = 0;
    }
  }
  assert.deepEqual(h.effects, []);
});

for (const row of [null, id]) {
  test((row === null ? 'switch' : 'refresh') + ': lookup failure cannot authorize replay', async () => {
    const h = harness(null, new Error('transport unavailable'));
    const uncertain = { code: 'config_apply_uncertain' };
    await assert.rejects(row === null ? h.activate(id) : h.sync(id, undefined, guard), uncertain);
    const original = row === null ? checkCall(h.calls, { id })
      : checkCall(h.calls, { id, requestId: undefined, guard }, 'proxy_config_sync_subscription');
    assert.equal(await h.inspect(row), 'unknown');
    await assert.rejects(h.activate('other', guard), uncertain);
    await assert.rejects(h.sync(row ?? 'other'), uncertain);
    await assert.rejects(h.syncAll(), uncertain);
    const lookup = checkCall(h.calls.slice(1), {}, 'proxy_config_operation_status');
    assert.ok(lookup === original, 'lookup must use the lost operation ID');
    assert.deepEqual(h.effects, []);
  });
}

const published = [['profiles', true], 'rules'];

test('desktop: empty selection acknowledges only a stopped receipt without identity', async () => {
  const stopped = { ...offline, profileId: null };
  const h = harness(stopped);
  assert.deepEqual(await h.activate(null), stopped);
  checkCall(h.calls, { id: null });
  assert.deepEqual(h.effects, published);
  for (const patch of [online, offline, { status: 'succeeded' }, { trigger: 'subscription-updated' },
    { coreInstanceId: 'instance' }, { configRevision: '7' }]) {
    const invalid = harness({ ...stopped, ...patch });
    await assert.rejects(invalid.activate(null), { code: 'config_apply_uncertain' });
    checkCall(invalid.calls, { id: null });
    assert.deepEqual(invalid.effects, []);
  }
});

test('desktop: reject malformed online revision or instance and offline identity', async () => {
  for (const receipt of [
    ...['0', '-1', '1.5', '07', '9007199254740992', 7].map(configRevision => ({ ...online, configRevision })),
    { ...online, coreInstanceId: ' ' }, { ...offline, coreInstanceId: 'instance' }, { ...offline, configRevision: '7' },
  ]) {
    const h = harness(receipt);
    await assert.rejects(h.activate(id), { code: 'config_apply_uncertain' });
    checkCall(h.calls, { id });
    assert.deepEqual(h.effects, []);
  }
});
for (const guarded of [false, true]) {
  const entry = guarded ? 'guarded' : 'desktop';
  const invoke = h => guarded ? h.activate(id, guard) : h.activate(id);
  const expected = guarded ? { id, guard } : { id };

  test(`${entry}: confirmed switch sends one request and reconciles TUN only on desktop`, async () => {
    const h = harness(online);
    assert.deepEqual(await invoke(h), online);
    checkCall(h.calls, expected);
    assert.deepEqual(h.effects, ['stop', 'start', ...published, ...(guarded ? [] : ['tun'])]);
  });

  test(`${entry}: offline selection publishes once without restarting observation or TUN`, async () => {
    const h = harness(offline);
    assert.deepEqual(await invoke(h), offline);
    checkCall(h.calls, expected);
    assert.deepEqual(h.effects, published);
  });

  test(`${entry}: failed receipt does not publish, reconcile or retry`, async () => {
    const h = harness(failed);
    await assert.rejects(invoke(h), error => {
      assert.deepEqual(error, { code: 'config_apply_failed' });
      assert.equal(outcome.isUnknownConfigApply(error), false);
      return true;
    });
    assert.equal(h.unconfirmed(null), false);
    checkCall(h.calls, expected);
    assert.deepEqual(h.effects, []);
  });

  for (const [label, receipt] of [
    ['failed with both identities', { ...online, status: 'failed', message: 'fixture-only' }],
    ['failed with instance', { ...failed, coreInstanceId: online.coreInstanceId }],
    ['failed with revision', { ...failed, configRevision: online.configRevision }],
    ['failed for another target', { ...failed, profileId: 'other' }],
    ['failed for another trigger', { ...failed, trigger: 'subscription-updated' }],
    ['unknown without identity', { ...offline, status: 'unknown' }],
    ['unknown', { ...online, status: 'unknown', message: 'fixture-only' }],
    ['in-progress', { ...online, status: 'in-progress', message: 'fixture-only' }],
    ['null', null], ['undefined', undefined],
  ]) {
    test(`${entry}: ${label} receipt remains uncertain and blocks further writes`, async () => {
      const h = harness(receipt);
      await assert.rejects(invoke(h), error => {
        assert.deepEqual(error, { code: 'config_apply_uncertain' });
        assert.equal(outcome.isUnknownConfigApply(error), true);
        return true;
      });
      await assert.rejects(h.sync('other'), { code: 'config_apply_uncertain' });
      await assert.rejects(invoke(h), { code: 'config_apply_uncertain' });
      checkCall(h.calls, expected);
      assert.deepEqual(h.effects, []);
    });
  }

  test(`${entry}: IPC conflict is not retried or reclassified as an unknown apply`, async () => {
    const conflict = { code: 'conflict', message: 'fixture-only', details: { reason: 'unlisted' } };
    const h = harness(null, conflict);
    await assert.rejects(invoke(h), error => {
      if (guarded) assert.deepEqual(error, { code: 'conflict', details: undefined });
      else assert.equal(error, conflict);
      assert.equal(outcome.isUnknownConfigApply(error), false);
      return true;
    });
    checkCall(h.calls, expected);
    assert.deepEqual(h.effects, []);
  });
}

test('guarded: invalid revision, active reference or generation stops before IPC', async () => {
  for (const invalid of [{ expectedRevision: 0 }, { expectedActiveId: ' ' }, { expectedSelectionGeneration: -1 }]) {
    const h = harness(online);
    await assert.rejects(h.activate(id, { ...guard, ...invalid }), { code: 'config_apply_uncertain' });
    assert.deepEqual(h.calls, []);
    assert.deepEqual(h.effects, []);
  }
});

test('guarded: mismatched online or offline identity cannot acknowledge a switch', async () => {
  const bound = Object.freeze({ ...guard, expectedActiveId: 'previous', expectedSelectionGeneration: 8 });
  for (const receipt of [
    { ...online, trigger: 'subscription-updated' }, { ...online, profileId: 'previous' },
    { ...online, coreInstanceId: ' ' }, { ...online, configRevision: '6' },
    { ...online, status: 'failed', profileId: 'previous' },
    { ...offline, coreInstanceId: 'instance' }, { ...offline, configRevision: '7' },
  ]) {
    const h = harness(receipt);
    await assert.rejects(h.activate(id, bound), { code: 'config_apply_uncertain' });
    checkCall(h.calls, { id, guard: bound });
    assert.deepEqual(h.effects, []);
  }
});

for (const [code, reason, expected, unknown] of [
  ['invalid_argument', 'switch_preflight', { code: 'invalid_argument', details: { reason: 'switch_preflight' } }, false],
  ['config_apply_failed', 'debug', { code: 'config_apply_failed', details: undefined }, false],
  ['config_apply_uncertain', 'unknown', { code: 'config_apply_uncertain', details: undefined }, true],
  ['unlisted', 'config_empty', { code: 'failed', details: { reason: 'config_empty' } }, false],
  ['subscription_local_recovery_pending', 'unlisted', { code: 'subscription_local_recovery_pending', details: undefined }, true],
  ['unlisted', 'switch_preflight_extra', { code: 'config_apply_uncertain' }, true],
]) {
  test(`guarded: IPC ${code}/${reason} exposes only recognized classifications`, async () => {
    const h = harness(null, { code, message: guard.expectedUrl, details: { reason, debug: guard.expectedUrl } });
    await assert.rejects(h.activate(id, guard), error => {
      assert.deepEqual(error, expected);
      assert.equal(outcome.isUnknownConfigApply(error), unknown);
      return true;
    });
    checkCall(h.calls, { id, guard });
    assert.deepEqual(h.effects, []);
  });
}
