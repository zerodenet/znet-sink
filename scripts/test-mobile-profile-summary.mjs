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
  + between('async updateProfileAutoUpdate(', 'async selectNodeInGroup(')
  + between('private acceptConfigReceipt(', 'private async selectImportedProfile(');

function importSubject() {
  const url = 'https://example.invalid/sub';
  const saved = { id: 'pending', revision: 3, subscription: { url, lastError: 'invalid content' } };
  const updates = [];
  const bindings = {
    DEV_DEMO_ALLOWED: false, mobileNav: { sheet: { kind: 'profile-add' } },
    getAppConfig: async () => ({}), isUnknownConfigApply: () => false,
    formatMobileErrorMessage: error => error.message,
    addSubscriptionConfig: async input => {
      if (input.url !== url) throw Error('rejected before save');
      return { config: saved };
    },
    getProxyConfig: async id => { assert.equal(id, saved.id); return saved; },
    updateProxyConfig: async input => { updates.push(input); },
    syncSubscriptionConfig: async id => {
      assert.equal(id, saved.id);
      return { config: { ...saved, content: {}, subscription: { url, nodeCount: 2 } } };
    },
    projectMobileProfile: projection,
  };
  const code = between('export function validateSubscriptionHttpUrl(', 'export interface MobileFlowCloseResult')
    .replaceAll('export function', 'function')
    + between('function subscriptionProgressRequestId(', 'function launchProgressLabel(')
    + `class Store {
      profiles = []; selectionInFlight = true;
      pendingImportSubscriptionByUrl = new Map(); uncertainImportUrls = new Set();
      listenForImportProgress() {} cancelProgressToast() {} completeProgressToast() {}
      ${between('private acceptConfigReceipt(', 'private async selectImportedProfile(')}
      ${between('getPendingImportSubscriptionId(', 'async importLocalConfig(')}
    }`;
  const store = new Function(
    ...Object.keys(bindings), stripTypeScriptTypes(code) + '\nreturn new Store();',
  )(...Object.values(bindings));
  return { store, updates, url };
}

test('a rejected link never inherits another pending subscription ID', async () => {
  const { store, url } = importSubject();
  assert.equal(await store.importSubscriptionLink(url), false);
  assert.equal(await store.importSubscriptionLink(url + '/other'), false);
  assert.equal(store.getPendingImportSubscriptionId(url + '/other'), undefined);
  assert.equal(store.getPendingImportSubscriptionId(url), 'pending');
});

test('retry distinguishes cleared form fields from options absent at other entry points', async () => {
  const changed = { userAgent: 'Custom', nodeFilter: 'first' };
  for (const [options, expected] of [
    [{ userAgent: undefined, nodeFilter: undefined, decryptPassword: undefined },
      { userAgent: null, nodeFilter: '', clearDecryptPassword: true }],
    [{}, {}],
    [changed, changed],
  ]) {
    const { store, updates, url } = importSubject();
    assert.equal(await store.importSubscriptionLink(url), false);
    assert.equal(await store.importSubscriptionLink(url, 'Retry', options), true);
    assert.deepEqual(JSON.parse(JSON.stringify(updates)), [{
      id: 'pending', expectedRevision: 3, name: 'Retry',
      subscription: { url, enabled: true, updateIntervalSecs: 0, ...expected },
    }]);
    assert.equal(store.getPendingImportSubscriptionId(url), undefined);
    assert.equal(store.profiles[0].nodeCount, 2);
  }
});

function setup({ kind = 'subscription', active = false, content = null, details = 'delayed', failure } = {}) {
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
    async id => { calls.push(['get', id]); if (failure === 'read') throw Error('synthetic read failure'); return config; },
    async input => {
      calls.push(['update', input]);
      if (failure === 'write' || failure === 'conflict') throw Error('synthetic ' + failure);
      return [{ ...config, revision: 8, subscription: { ...config.subscription, updateIntervalSecs: input.subscription.updateIntervalSecs } }];
    },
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
  });
  return { state, calls, finish: (extra = []) => resolveList([config, ...extra]) };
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
      assert.equal(state.profiles[0].autoUpdateHours, 4, 'late revision 7 list must not replace revision 8 saved interval');
      assert.equal(state.profiles[0].revision, 8);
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

for (const failure of ['read', 'write', 'conflict']) {
  test(`auto update ${failure} failure never reports success or accepts a receipt`, async () => {
    const { state, calls } = setup({ details: 'normal', failure });
    await state.ensureSubscriptionsLoaded();
    const before = structuredClone(state.profiles);
    assert.equal(await state.updateProfileAutoUpdate('synthetic-profile', 4), false);
    assert.deepEqual(state.profiles, before);
    assert.equal(calls.filter(([name]) => name === 'get').length, 1);
    assert.equal(calls.filter(([name]) => name === 'update').length, failure === 'read' ? 0 : 1);
    assert.deepEqual(state.toasts, ['更新自动刷新间隔失败']);
  });
}

test('late list preserves newer receipt while hydrating other profiles', async () => {
  const { state, finish } = setup();
  // A second summary without a newer receipt is still hydrated by the same list.
  state.profiles.push({ id: 'other', name: 'Other', kind: 'subscription', active: false });
  const hydration = state.ensureSubscriptionsLoaded();
  state.acceptConfigReceipt({ id: 'synthetic-profile', name: 'Synthetic', revision: 9,
    subscription: { enabled: true, nodeCount: 0, updateIntervalSecs: 14400 } });
  state.acceptConfigReceipt({ id: 'synthetic-profile', name: 'Stale receipt', revision: 8,
    subscription: { enabled: true, nodeCount: 0, updateIntervalSecs: 0 } });
  finish([{ id: 'other', name: 'Updated other', revision: 3,
    subscription: { enabled: true, nodeCount: 0, updateIntervalSecs: 43200 } }]);
  await hydration;
  assert.equal(state.profiles.find(p => p.id === 'synthetic-profile').autoUpdateHours, 4);
  assert.equal(state.profiles.find(p => p.id === 'synthetic-profile').revision, 9);
  assert.equal(state.profiles.find(p => p.id === 'other').name, 'Updated other');
  assert.equal(state.profiles.find(p => p.id === 'other').autoUpdateHours, 12);
});
