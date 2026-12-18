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

const configErrors = load('src/lib/services/config-errors.ts');
const model = load('src/lib/features/configuration/catalog.ts', {
  '$lib/features/mobile/subscription-usage': load('src/lib/features/mobile/subscription-usage.ts', {
    '../../services/config-errors': configErrors,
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

test('formatSubscriptionFailure separates local DB restore from kernel runtime rollback outcomes (scenarios 1-6)', () => {
  // Scenario 1: kernel confirmed restored -> safe rejection
  const s1 = configErrors.formatSubscriptionFailure({
    lastError: 'bind conflict',
    lastErrorPhase: 'runtime_apply_rejected',
    lastErrorRolledBack: true,
    lastErrorLocalRolledBack: true,
    lastErrorRuntimeRollbackStatus: 'restored',
    lastErrorRetryable: true,
  });
  assert.equal(s1.chipLabel, '应用失败 · 已回滚');
  assert.equal(s1.rolledBack, true);
  assert.equal(s1.blocksAutoRetry, false);

  // Scenario 2: prepare rejection (not_needed)
  const s2 = configErrors.formatSubscriptionFailure({
    lastError: 'invalid outbound',
    lastErrorPhase: 'runtime_apply_rejected',
    lastErrorRolledBack: true,
    lastErrorLocalRolledBack: true,
    lastErrorRuntimeRollbackStatus: 'not_needed',
    lastErrorRetryable: true,
  });
  assert.equal(s2.chipLabel, '未生效 · 原配置未变');
  assert.equal(s2.rolledBack, true);
  assert.equal(s2.blocksAutoRetry, false);

  // Scenario 3 & 5: local DB restored, but kernel rollback FAILED -> NEVER claim "已回滚"
  const s3 = configErrors.formatSubscriptionFailure({
    lastError: 'proxy rollback failed',
    lastErrorPhase: 'runtime_apply_rollback_failed',
    lastErrorRolledBack: false,
    lastErrorLocalRolledBack: true,
    lastErrorRuntimeRollbackStatus: 'failed',
    lastErrorRetryable: false,
  });
  assert.equal(s3.chipLabel, '回滚失败 · 需恢复');
  assert.equal(s3.rolledBack, false);
  assert.equal(s3.localRolledBack, true);
  assert.equal(s3.blocksAutoRetry, true);
  assert.match(s3.summary, /本地配置已恢复，但内核运行时回滚失败/);
  assert.match(s3.summary, /不建议重复提交/);

  // Scenario 4: kernel rollback unconfirmed
  const s4 = configErrors.formatSubscriptionFailure({
    lastError: 'rollback unconfirmed',
    lastErrorPhase: 'runtime_apply_rollback_unconfirmed',
    lastErrorRolledBack: false,
    lastErrorLocalRolledBack: true,
    lastErrorRuntimeRollbackStatus: 'unconfirmed',
    lastErrorRetryable: false,
  });
  assert.equal(s4.chipLabel, '恢复待确认');
  assert.equal(s4.rolledBack, false);
  assert.equal(s4.isUnknown, true);
  assert.equal(s4.blocksAutoRetry, true);

  // Scenario 6: overwritten/uncorrelated health -> runtimeRollbackStatus='unknown' must NOT claim "已回滚"
  const s6 = configErrors.formatSubscriptionFailure({
    lastError: 'bind conflict',
    lastErrorPhase: 'runtime_apply_rejected',
    lastErrorRolledBack: false,
    lastErrorLocalRolledBack: true,
    lastErrorRuntimeRollbackStatus: 'unknown',
    lastErrorRetryable: null,
  });
  assert.equal(s6.chipLabel, '应用失败 · 恢复待确认');
  assert.equal(s6.rolledBack, false);
  assert.match(s6.summary, /未能确认内核运行时恢复状态/);
});
