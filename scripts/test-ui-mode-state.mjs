import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';

// Execute the production presentation store with controlled persistence.
function harness(surfaceQuery, listConfigurations = async () => []) {
  const compile = relative => ts.transpileModule(readFileSync(new URL(relative, import.meta.url), 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const onboarding = {};
  new Function('exports', compile('../src/lib/services/onboarding.ts'))(onboarding);
  const requests = [], errors = [];
  const backend = { mode: 'pro' };
  const networkCalls = [];
  const gui = { isCaptureEnabled: false, prepareLiteCapture: async () => { networkCalls.push('handoff'); } };
  const dependencies = {
    '$app/environment': { browser: false },
    './core': {
      getAppConfig: async () => ({ui:{uiMode:backend.mode}}),
      updateAppConfig: patch => new Promise((resolve, reject) => {
        requests.push({ mode: patch.ui.uiMode, reject, finish() { backend.mode = patch.ui.uiMode; resolve(); } });
      }),
      getGuiInteractionSurfaceSnapshot: surfaceQuery ?? (async () => ({ navigation: [{ key: 'overview', visible: true }], actions: [], features: [] })),
    },
    './gui-state.svelte': { guiState: gui },
    './toast.svelte': { error: message => errors.push(message) },
    './onboarding': onboarding,
    './config': { listProxyConfigs: listConfigurations },
  };
  const outputText = compile('../src/lib/services/store.svelte.ts');
  const exports = {};
  new Function('require', 'exports', '$state', 'console', outputText)(name => {
    assert.ok(name in dependencies, `unexpected dependency: ${name}`); return dependencies[name];
  }, exports, value => value, { time() {}, timeEnd() {}, error() {}, warn() {} });
  exports.store.uiMode = 'pro';
  return { store: exports.store, requests, errors, backend, gui, networkCalls };
}
const flush = () => new Promise(resolve => setImmediate(resolve));

test('rapid mode changes update presentation immediately and persist in selection order', async () => {
  const { store, requests, backend } = harness();
  await store.switchUIMode('lite'); await flush();
  await store.switchUIMode('pro'); await flush();
  assert.equal(store.uiMode, 'pro'); assert.equal(store.isSwitchingUiMode, false);
  assert.equal(requests.length, 1, 'a delayed older preference must not overwrite the latest selection');
  requests[0].finish(); await flush();
  assert.equal(requests.length, 2); assert.equal(requests[1].mode, 'pro');
  requests[1].finish(); await flush();
  assert.equal(backend.mode, 'pro'); assert.equal(store.uiMode, 'pro');
});

test('an older save failure does not stop the latest preference or replace its feedback', async () => {
  const { store, requests, backend, errors } = harness();
  await store.switchUIMode('lite'); await flush();
  await store.switchUIMode('pro'); await flush();
  requests[0].reject(new Error('old request failed')); await flush();
  assert.equal(requests.length, 2);
  requests[1].finish(); await flush();
  assert.equal(backend.mode, 'pro'); assert.equal(store.uiMode, 'pro');
  assert.deepEqual(errors, []);
});

test('latest save failure preserves the selected layout and reports lack of persistence', async () => {
  const { store, requests, errors } = harness();
  await store.switchUIMode('lite'); await flush();
  requests[0].reject(new Error('disk unavailable')); await flush();
  assert.equal(store.uiMode, 'lite'); assert.equal(store.isSwitchingUiMode, false);
  assert.equal(errors.length, 1); assert.match(errors[0], /保存设置失败/);
});

test('changing presentation preserves an active partial capture session without submitting network operations', async () => {
  const { store, gui, requests, networkCalls } = harness();
  gui.isCaptureEnabled = true;
  await store.switchUIMode('lite'); await flush();
  requests[0].finish(); await flush();
  assert.equal(store.uiMode, 'lite'); assert.equal(gui.isCaptureEnabled, true);
  assert.deepEqual(networkCalls, []);
  await store.switchUIMode('pro'); await flush();
  requests[1].finish(); await flush();
  assert.deepEqual(networkCalls, []);
});

test('late navigation queries cannot undo the latest endpoint visibility or redirect its page', async () => {
  const queries = [];
  const { store } = harness(() => new Promise(resolve => queries.push(resolve)));
  const old = store.refreshInteractionSurface();
  const latest = store.refreshInteractionSurface();
  const snapshot = visible => ({ navigation: [
    {key:'overview',visible:true}, {key:'endpoints',visible},
  ], actions: [], features: [] });
  queries[1](snapshot(true));
  await latest;
  store.activeTab = 'endpoints';
  queries[0](snapshot(false));
  await old;
  assert.equal(store.isNavVisible('endpoints'), true);
  assert.equal(store.activeTab, 'endpoints');
  const hide = store.refreshInteractionSurface();
  queries[2](snapshot(false));
  await hide;
  assert.equal(store.isNavVisible('endpoints'), false);
  assert.equal(store.activeTab, 'endpoints', 'hiding an entry must not revoke an open page');
});

test('Lite opens hidden rule management and returns to the original DNS settings without changing mode', async () => {
  const { store, requests } = harness(async () => ({
    navigation: [{ key: 'settings', visible: true, operable: true }, { key: 'rules', visible: false, operable: true }],
    actions: [], features: [],
  }));
  store.uiMode = 'lite'; store.activeTab = 'settings'; store.settingsSection = 'dns';
  store.openTab('rules');
  assert.equal(store.uiMode, 'lite'); assert.equal(store.activeTab, 'rules');
  await store.refreshInteractionSurface();
  assert.equal(store.activeTab, 'rules'); assert.equal(store.isNavVisible('rules'), false);
  assert.equal(store.isNavOperable('rules'), true);
  store.returnToPreviousPage();
  assert.equal(store.activeTab, 'settings'); assert.equal(store.settingsSection, 'dns');
  assert.equal(requests.length, 0, 'context navigation must not persist another layout');
});

test('explicit advanced settings and open pages survive switching to Lite', async () => {
  const { store, requests } = harness();
  store.openSettings('tun');
  await store.switchUIMode('lite'); await flush();
  requests[0].finish(); await flush();
  assert.equal(store.settingsSection, 'tun'); assert.equal(store.activeTab, 'settings');
  store.openSettings('config');
  assert.equal(store.settingsSection, 'config');
  store.openTab('profiles');
  await store.refreshInteractionSurface();
  assert.equal(store.activeTab, 'profiles'); assert.equal(store.uiMode, 'lite');
});


test('mobile projection retains complete navigation and settings without persisting desktop Pro', async () => {
  const presentations = [];
  const { store, requests } = harness(async presentation => {
    presentations.push(presentation);
    return { navigation: [{ key: 'profiles', visible: false }], actions: [], features: [] };
  });
  store.uiMode = 'lite';
  store.mobilePresentation = true;
  store.activeTab = 'profiles';
  await store.refreshInteractionSurface();
  assert.deepEqual(presentations, ['mobile']);
  assert.equal(store.activeTab, 'profiles');
  assert.equal(store.isNavVisible('rules'), true);
  store.openSettings('tun');
  assert.equal(store.settingsSection, 'tun');
  assert.equal(store.uiMode, 'lite');
  assert.deepEqual(requests, []);
});

test('both layouts use one configuration navigation entry and old subscription shortcuts resolve to it', async () => {
  const {store}=harness();
  for(const mode of ['lite','pro']) {
    store.uiMode=mode;
    assert.equal(store.isNavVisible('profiles'),true);
    assert.equal(store.isNavVisible('subscriptions'),false);
    store.openTab('subscriptions');
    assert.equal(store.activeTab,'profiles');
  }
});

test('desktop shell starts independently of onboarding and existing configurations never replay it', async () => {
  for (const [list, expected] of [
    [async () => [], true],
    [async () => [{id:'v002-profile'}], false],
    [async () => { throw new Error('catalog unavailable'); }, false],
  ]) {
    const {store,backend,requests} = harness(undefined,list);
    backend.mode = 'lite';
    await store.loadFromBackend(true);
    assert.equal(store.isInitialized, true);
    assert.equal(store.desktopGuideOpen, expected);
    assert.equal(store.deferDesktopAutoConnect, expected);
    store.closeDesktopGuide();
    assert.equal(store.isInitialized, true, 'dismissal must not destroy the shared runtime');
    assert.equal(requests.length, 0, 'guidance must not persist or change interface mode');
  }
  const mobile = harness();
  mobile.backend.mode = 'lite';
  mobile.store.mobilePresentation = true;
  await mobile.store.loadFromBackend(false);
  assert.equal(mobile.store.isInitialized, true, 'Mobile v2 enters the shell without desktop onboarding');
  assert.equal(mobile.store.desktopRuntime, false);
  assert.equal(mobile.store.deferDesktopAutoConnect, false);
  assert.equal(mobile.store.desktopGuideOpen,false);
  assert.deepEqual(mobile.requests, []);
  assert.deepEqual(mobile.networkCalls, []);

  const failed = harness(async () => { throw new Error('surface unavailable'); });
  failed.store.mobilePresentation = true;
  await failed.store.loadFromBackend(false);
  assert.equal(failed.store.isInitialized, false);
  assert.ok(failed.store.loadError);
  assert.equal(failed.store.desktopGuideOpen, false);
});
