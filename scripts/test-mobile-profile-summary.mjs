import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';

const source = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
function between(start, end) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from + start.length);
  assert.ok(from >= 0 && to > from);
  return source.slice(from, to);
}
const projection = new Function(stripTypeScriptTypes(
  between('export function projectMobileProfile(', 'function subscriptionProgressRequestId(')
    .replace('export function', 'function'),
) + '\nreturn projectMobileProfile;')();
const methods = between('async ensureSubscriptionsLoaded(', 'async ensureRulesLoaded(')
  + between('async updateProfileAutoUpdate(', 'async selectNodeInGroup(');

function setup({ kind = 'subscription', active = false, content = null, details = 'delayed' } = {}) {
  const config = {
    id: 'synthetic-profile', name: 'Synthetic', revision: 7, content,
    createdAtUnixMs: 1, updatedAtUnixMs: 2,
    ...(kind === 'subscription' ? { subscription: { nodeCount: 0, enabled: true, updateIntervalSecs: 0 } } : {}),
  };
  const calls = [];
  let resolveList;
  const pending = new Promise(resolve => { resolveList = resolve; });
  const Subject = new Function('getProxyConfig', 'updateProxyConfig', 'listProxyConfigs',
    'hasTauriBackend', 'projectMobileProfile',
    stripTypeScriptTypes(`class Subject { ${methods} }`) + '\nreturn Subject;',
  )(
    async id => { calls.push(['get', id]); return config; },
    async input => { calls.push(['update', input]); return [config]; },
    () => details === 'delayed' ? pending : details === 'failed'
      ? Promise.reject(new Error('synthetic detail failure')) : Promise.resolve([config]),
    () => true, projection,
  );
  const state = new Subject();
  Object.assign(state, {
    demoMode: false, liveSessionEpoch: 1, subscriptionsHydrated: false,
    subscriptionsInFlight: false,
    profiles: [{ id: config.id, name: config.name, kind, active, hasContent: content !== null }],
    toasts: [], showToast(message) { this.toasts.push(message); },
    acceptConfigReceipt(saved) { this.profiles = [projection(saved, active ? saved.id : null)]; },
  });
  return { state, calls, finish: () => resolveList([config]) };
}

for (const details of ['delayed', 'failed', 'normal']) {
  for (const shape of [{ active: true, content: {} }, { active: false, content: null }]) {
    test(`subscription summary updates through canonical id: ${details}, active=${shape.active}`, async () => {
      const { state, calls, finish } = setup({ details, ...shape });
      const hydration = state.ensureSubscriptionsLoaded();
      if (details !== 'delayed') await hydration;
      assert.equal(await state.updateProfileAutoUpdate('synthetic-profile', 4), true);
      assert.deepEqual(calls, [['get', 'synthetic-profile'], ['update', {
        id: 'synthetic-profile', expectedRevision: 7, subscription: { updateIntervalSecs: 14400 },
      }]]);
      assert.ok(!state.toasts.includes('本地配置不支持自动更新'));
      finish();
      await hydration;
    });
  }
  test(`local summary rejects auto update without service mutation: ${details}`, async () => {
    const { state, calls, finish } = setup({ details, kind: 'local' });
    const hydration = state.ensureSubscriptionsLoaded();
    if (details !== 'delayed') await hydration;
    assert.equal(await state.updateProfileAutoUpdate('synthetic-profile', 4), false);
    assert.deepEqual(calls, []);
    assert.deepEqual(state.toasts, ['本地配置不支持自动更新']);
    finish();
    await hydration;
  });
}
