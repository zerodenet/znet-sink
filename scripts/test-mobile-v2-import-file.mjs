import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';
import {
  MOBILE_LOCAL_CONFIG_ACCEPT,
  MOBILE_LOCAL_CONFIG_MAX_BYTES,
  isBinaryLocalConfigText,
  validateMobileLocalConfigFile,
} from '../src/lib/features/mobile-v2/local-config-file.ts';

const source = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
function methods(start, end) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from);
  assert.ok(from >= 0 && to > from);
  return source.slice(from, to);
}

function fixture(write, select = id => ({ trigger: 'switch-config', profileId: id, status: 'not-submitted' })) {
  const calls = [];
  const selections = [];
  const submit = async input => {
    calls.push(input);
    return write(input);
  };
  const bindings = {
    mobileNav: { sheet: { kind: 'profile-add' }, finishImport() {} },
    importProxyConfig: submit, createProxyConfig: submit,
    setActiveProxyConfig: async (id, guard) => {
      selections.push({ id, guard });
      return select(id);
    },
    getAppConfig: async () => ({ activeProxyConfigId: null, selectionGeneration: 0 }),
    subscriptionUnconfirmed: () => false,
    recordSubscriptionError() {},
    isUnknownConfigApply: err => err.code === 'config_apply_uncertain',
    configWriteFailure: err => ({ rejectedBeforeSave: err.code === 'invalid_argument' }),
  };
  const body = methods('const NON_PROXY_OUTBOUND_TYPES', 'function extractReadableLogFields(') +
    'class Store { importSeq = 0; profileReceiptEpoch = 0; blockedLocalImports = new Map();' +
    'beginProgressToast() {} completeProgressToast() {} cancelProgressToast() {}' +
    'acceptConfigReceipt(saved) { this.saved = saved; } refreshAll() {} showToast() {}' +
    'readProfile() { return { active: "file", config: { id: "file", revision: 1, content: {} }, hostGeneration: 1 }; }' +
    methods('private async activationRequest', 'private acceptConfigReceipt(') +
    methods('private async selectImportedProfile(', 'private async ensureActiveProfile(') +
    methods('private async runImport(', '  importSubscriptionLink(url:') +
    methods('private async submitLocal(', 'async updateProfileAutoUpdate(') + '}';
  const store = new Function(...Object.keys(bindings), stripTypeScriptTypes(body) + '; return new Store();')(...Object.values(bindings));
  return { store, calls, selections, nav: bindings.mobileNav };
}

const saved = () => [{ id: 'file', revision: 1, content: { outbounds: [{ tag: 'one', protocol: { type: 'vless' } }] } }, null];
const selection = { id: 'file', guard: { expectedRevision: 1, expectedActiveId: null, expectedSelectionGeneration: 0 } };

test('empty file never writes; valid file preserves options and excludes a concurrent empty profile', async () => {
  const { store, calls, selections } = fixture(saved);
  assert.equal(await store.importLocalConfig('  '), false);
  assert.equal(calls.length, 0);
  const pending = store.importLocalConfig(' proxies: [] ', 'local.yaml', { preserveRules: false });
  assert.equal(await store.createEmptyLocalProfile('other'), false);
  assert.equal(await pending, true);
  assert.deepEqual(calls, [{ name: 'local', activate: false, preserveRules: false, content: 'proxies: []' }]);
  assert.deepEqual(selections, [selection]);
  assert.equal(store.saved.id, 'file');
  assert.equal(store.importBusy, false);
});

test('missing activation receipt blocks even another local file', async () => {
  const { store, calls, selections } = fixture(saved, () => null);
  assert.equal(await store.importLocalConfig('proxies: []'), true);
  assert.equal(store.importError, null);
  assert.equal(store.selectionUnconfirmed, true);
  assert.equal(await store.importLocalConfig('other'), false);
  assert.equal(calls.length, 1);
  assert.deepEqual(selections, [selection]);
});

test('not found during selection readback is not a pre-submit rejection', async () => {
  const { store, selections } = fixture(saved);
  store.readProfile = async () => { throw { code: 'not_found' }; };
  assert.equal(await store.importLocalConfig('proxies: []'), true);
  assert.equal(store.importError, null);
  assert.equal(store.runtimeWriteLocked, true);
  assert.equal(await store.importLocalConfig('other'), false);
  assert.deepEqual(selections, [selection]);
});

test('a direct-only file receipt cannot succeed or select', async () => {
  const { store, selections } = fixture(() => [{ id: 'file', revision: 1,
    content: { outbounds: [{ tag: 'direct', type: 'direct' }] } }, null]);
  assert.equal(await store.importLocalConfig('proxies: []'), false);
  assert.deepEqual(selections, []);
});

test('empty profile keeps its original generation; conflict never replays creation', async () => {
  const { store, calls, selections } = fixture(saved, () => { throw { code: 'conflict' }; });
  assert.equal(await store.createEmptyLocalProfile('example'), false);
  assert.match(store.importError, /已保存，选择失败/);
  assert.equal(await store.createEmptyLocalProfile('example'), false);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].activate, false);
  assert.deepEqual(selections, [selection]);
  assert.equal(store.runtimeWriteLocked, false);
});

test('leaving the original import sheet before save returns prevents activation', async () => {
  const { store, nav, selections } = fixture(() => {
    nav.sheet = null;
    return saved();
  });
  assert.equal(await store.importLocalConfig('proxies: []'), true);
  assert.equal(store.saved.id, 'file');
  assert.deepEqual(selections, []);
});

for (const code of ['invalid_argument', 'config_apply_uncertain']) {
  test('file resubmission after ' + code, async () => {
    const { store, calls } = fixture(() => { throw { code, message: 'fixture-only' }; });
    for (let i = 0; i < 2; i++) {
      assert.equal(await store.importLocalConfig('proxies: []'), false);
      assert.doesNotMatch(store.importError, /fixture-only/);
      assert.match(store.importError, code === 'invalid_argument' ? /校验失败/ : /核对/);
    }
    assert.equal(calls.length, code === 'invalid_argument' ? 2 : 1);
  });
}


test('mobile local config picker keeps YAML extensions selectable on Android DocumentsUI', () => {
  assert.match(MOBILE_LOCAL_CONFIG_ACCEPT, /^\.yaml,\.yml,\.json,\.txt,/);
  for (const mime of ['text/yaml', 'application/yaml', 'application/x-yaml', 'text/x-yaml', 'application/json', 'text/plain', 'application/octet-stream']) {
    assert.ok(MOBILE_LOCAL_CONFIG_ACCEPT.split(',').includes(mime), `accept must include ${mime}`);
  }
  for (const file of ['src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'src/lib/components/mobile-v2/profiles/ImportFileView.svelte']) {
    const src = readFileSync(file, 'utf8');
    assert.ok(src.includes(`accept="${MOBILE_LOCAL_CONFIG_ACCEPT}"`), `${file} must use the fixed accept list`);
    assert.match(src, /validateMobileLocalConfigFile\(file\)/);
    assert.match(src, /isBinaryLocalConfigText\(content\)/);
  }
});

test('mobile local config validation preserves supported formats and rejects binary and oversize files', () => {
  for (const name of ['config.yaml', 'config.YML', 'config.json', 'config.txt']) {
    assert.deepEqual(validateMobileLocalConfigFile({ name, size: 1 }), { ok: true });
  }
  assert.equal(validateMobileLocalConfigFile({ name: 'config.yaml', size: MOBILE_LOCAL_CONFIG_MAX_BYTES }).ok, true);
  for (const name of ['config.bin', 'config.png', 'config.yaml.exe', 'config']) {
    const result = validateMobileLocalConfigFile({ name, size: 1 });
    assert.equal(result.ok, false);
    assert.match(result.message, /YAML、JSON 或 TXT/);
  }
  const oversize = validateMobileLocalConfigFile({ name: 'config.yaml', size: MOBILE_LOCAL_CONFIG_MAX_BYTES + 1 });
  assert.equal(oversize.ok, false);
  assert.match(oversize.message, /16 MB/);
  assert.equal(isBinaryLocalConfigText('proxies: []\n'), false);
  assert.equal(isBinaryLocalConfigText('proxies: []\u0000'), true);
  assert.equal(isBinaryLocalConfigText('\uFFFD\uFFFD'), true);
});

test('cancelling the mobile local file picker keeps the previous selection', () => {
  const addSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  assert.match(addSheet, /async function handleLocalFileChange\(event: Event\) \{[\s\S]*?if \(!file \|\| submitting\) return;[\s\S]*?clearPickedFile\(\);/);
  const importFile = readFileSync('src/lib/components/mobile-v2/profiles/ImportFileView.svelte', 'utf8');
  assert.match(importFile, /async function handleLocalFile\(event: Event\) \{[\s\S]*?if \(!file\) return;[\s\S]*?pickedFile = \{/);
});
