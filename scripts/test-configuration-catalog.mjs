import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';

function load(file, deps = {}) {
  const { outputText } = ts.transpileModule(readFileSync(file, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  const exports = {};
  new Function('require', 'exports', outputText)((name) => {
    assert.ok(name in deps, name);
    return deps[name];
  }, exports);
  return exports;
}

const model = load('src/lib/features/configuration/catalog.ts', {
  '$lib/features/mobile/subscription-usage': load('src/lib/features/mobile/subscription-usage.ts', {
    '../../services/config-errors': load('src/lib/services/config-errors.ts'),
  }),
});

const cfg = (extra = {}) => ({
  id: 'cfg-1',
  name: '本地配置',
  position: 0,
  content: {},
  subscription: null,
  selections: {},
  ruleSets: [],
  managedSource: null,
  revision: 1,
  createdAtUnixMs: 1,
  updatedAtUnixMs: 1,
  capabilities: {},
  ...extra,
});

test('configurationKind and filterConfigurations classify unified ProxyConfig entries cleanly', () => {
  const entries = [
    cfg({ id: 'local-1', name: '普通配置' }),
    cfg({
      id: 'sub-1',
      name: '订阅配置',
      subscription: { url: 'https://example.test/sub', enabled: true, updateIntervalSecs: 3600, format: 'auto' },
    }),
    cfg({
      id: 'managed-1',
      name: '托管配置',
      managedSource: { pluginId: 'org.example.owner', providerId: 'p1', remoteSubscriptionId: 'r1', sourceName: '服务方', sealed: true },
    }),
  ];
  assert.equal(model.configurationKind(entries[0]), 'local');
  assert.equal(model.configurationKind(entries[1]), 'subscription');
  assert.equal(model.configurationKind(entries[2]), 'managed');
  assert.equal(model.filterConfigurations(entries, 'subscription', '').length, 1);
  assert.equal(model.filterConfigurations(entries, 'managed', '服务方')[0].id, 'managed-1');
  assert.equal(model.filterConfigurations(entries, 'local', '')[0].id, 'local-1');
});

test('provider aggregate quota is not fabricated as upload/download and missing usage remains unknown', () => {
  assert.equal(model.subscriptionUsedBytes({ usedBytes: 375, uploadBytes: 100, downloadBytes: 200 }), 375);
  assert.equal(model.subscriptionUsedBytes({}), null);
  assert.equal(model.subscriptionUsedBytes({ uploadBytes: 0, downloadBytes: 0 }), 0);
  assert.equal(model.subscriptionUsedBytes({ uploadBytes: 1 }), null);
  assert.equal(model.subscriptionUsedBytes({ usedBytes: Number.MAX_SAFE_INTEGER + 1 }), null);
});

test('configurationOptions disables configs whose initial content has not been fetched yet', () => {
  const choices = model.configurationOptions([
    cfg({ id: 'ready', name: '就绪', content: {} }),
    cfg({ id: 'pending', name: '待同步', content: null }),
  ]);
  assert.deepEqual(choices, [
    { value: 'ready', label: '就绪', disabled: false },
    { value: 'pending', label: '待同步 · 待更新', disabled: true },
  ]);
});
