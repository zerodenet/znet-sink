import assert from 'node:assert/strict';
import test from 'node:test';
import {
  isMobileRulesProjectionReady,
  resolveMobilePolicyGroupProjection,
} from '../src/lib/features/mobile-v2/helpers.ts';

const scope = (profileId, configRevision, coreInstanceId = 1) => ({
  profileId,
  configRevision,
  coreInstanceId,
});
const group = (name, kind, members, groupScope, selected = members[0]) => ({
  name,
  kind,
  selected,
  outbounds: members.map((tag) => ({ tag, type: 'ss' })),
  ...(groupScope ? { scope: groupScope } : {}),
});

test('matching scoped runtime groups overlay the active config skeleton', () => {
  const activeScope = scope('prof-b', '22');
  const config = [group('Pool', 'select', ['B1', 'B2', 'B3'], activeScope, 'B1')];
  const runtime = [group('Pool', 'selector', ['B1', 'B2', 'B3'], activeScope, 'B2')];
  const result = resolveMobilePolicyGroupProjection({
    activeProfileId: 'prof-b',
    activeScope,
    runtimeGroupsError: false,
    livePolicyGroups: runtime,
    configPolicyGroups: config,
  });
  assert.equal(result.runtimeConfirmed, true);
  assert.deepEqual(result.groups, runtime);
  assert.equal(result.groups[0].selected, 'B2');
  assert.deepEqual(result.scope, activeScope);
});

test('old-profile runtime groups never merge into the new config projection', () => {
  const oldScope = scope('prof-a', '11');
  const newScope = scope('prof-b', '22');
  const oldRuntime = [group('Pool', 'select', ['A1', 'A2'], oldScope, 'A2')];
  const newConfig = [
    group('Pool', 'select', ['B1', 'B2'], newScope, 'B1'),
    group('Extra', 'select', ['B3'], newScope, 'B3'),
  ];
  const result = resolveMobilePolicyGroupProjection({
    activeProfileId: 'prof-b',
    activeScope: newScope,
    runtimeGroupsError: false,
    livePolicyGroups: oldRuntime,
    configPolicyGroups: newConfig,
  });
  assert.equal(result.runtimeConfirmed, false);
  assert.equal(result.scope, null);
  assert.deepEqual(result.groups.map((g) => g.name), ['Pool', 'Extra']);
  assert.deepEqual(result.groups[0].outbounds.map((m) => m.tag), ['B1', 'B2']);
  assert.equal(result.groups.some((g) => g.outbounds.some((m) => m.tag.startsWith('A'))), false);
});

test('same-name runtime groups with stale members, kind, or missing scope are rejected', () => {
  const activeScope = scope('prof-b', '22');
  const config = [group('Pool', 'select', ['B1', 'B2'], activeScope)];
  for (const runtime of [
    group('Pool', 'select', ['A1', 'A2'], activeScope),
    group('Pool', 'urltest', ['B1', 'B2'], activeScope),
    group('Pool', 'select', ['B1', 'B2'], undefined),
    group('Pool', 'select', ['B1', 'B2'], scope('prof-b', '11')),
    group('Pool', 'select', ['B1', 'B2'], scope('prof-b', '22', 2)),
  ]) {
    const result = resolveMobilePolicyGroupProjection({
      activeProfileId: 'prof-b',
      activeScope,
      runtimeGroupsError: false,
      livePolicyGroups: [runtime],
      configPolicyGroups: config,
    });
    assert.equal(result.runtimeConfirmed, false);
    assert.equal(result.scope, null);
    assert.deepEqual(result.groups.map((g) => g.name), ['Pool']);
    assert.deepEqual(result.groups[0].outbounds.map((m) => m.tag), ['B1', 'B2']);
  }
});

test('runtime read failure or empty runtime keeps only the scoped config skeleton', () => {
  const activeScope = scope('prof-b', '22');
  const config = [group('Pool', 'select', ['B1', 'B2'], activeScope)];
  const failed = resolveMobilePolicyGroupProjection({
    activeProfileId: 'prof-b',
    activeScope,
    runtimeGroupsError: true,
    livePolicyGroups: [group('Pool', 'select', ['A1'], scope('prof-a', '11'))],
    configPolicyGroups: config,
  });
  assert.equal(failed.scope, null);
  assert.deepEqual(failed.groups[0].outbounds.map((m) => m.tag), ['B1', 'B2']);

  const staticOnly = resolveMobilePolicyGroupProjection({
    activeProfileId: 'prof-b',
    activeScope,
    runtimeGroupsError: false,
    livePolicyGroups: [],
    configPolicyGroups: config,
  });
  assert.equal(staticOnly.runtimeConfirmed, false);
  assert.deepEqual(staticOnly.scope, activeScope);
  assert.deepEqual(staticOnly.groups.map((g) => g.name), ['Pool']);
});

test('active skeleton order survives partial, duplicated and reordered runtime groups', () => {
  const activeScope = scope('b', '2');
  const config = [group('g2', 'selector', ['g1', 'x'], activeScope), group('g1', 'urltest', ['y'], activeScope)];
  const project = (livePolicyGroups, configPolicyGroups = config) => resolveMobilePolicyGroupProjection({
    activeProfileId: 'b', activeScope, runtimeGroupsError: false, livePolicyGroups, configPolicyGroups,
  });
  const live = { ...config[0], selected: 'x' };
  for (const rows of [[live], [live, live]]) {
    const result = project(rows);
    assert.deepEqual(result.groups, config);
    assert.equal(result.scope, null);
  }
  assert.deepEqual(project([config[1], live]).groups, [live, config[1]]);
  assert.deepEqual(project([live], []).groups, []);
  assert.deepEqual(project([], [group('g1', 'selector', ['x'], scope('a', '1'))]).groups, []);
  assert.deepEqual(project([], [group('g1', 'selector', ['x'], scope('b', '1'))]).groups, []);
});

test('unscoped or mismatched config skeleton cannot authorize selection', () => {
  const activeScope = scope('prof-b', '22');
  for (const config of [
    [group('Pool', 'select', ['B1'], undefined)],
    [group('Pool', 'select', ['B1'], scope('prof-a', '11'))],
  ]) {
    const result = resolveMobilePolicyGroupProjection({
      activeProfileId: 'prof-b',
      activeScope,
      runtimeGroupsError: false,
      livePolicyGroups: [],
      configPolicyGroups: config,
    });
    assert.equal(result.scope, null);
  }
});

test('rule counts require a loaded projection for the active profile revision', () => {
  const base = {
    loadState: 'ready',
    loadError: null,
    owner: { profileId: 'prof-b', revision: 3 },
    activeProfileId: 'prof-b',
    activeProfileRevision: 3,
    projectionProfileId: 'prof-b',
  };
  assert.equal(isMobileRulesProjectionReady(base), true);
  assert.equal(isMobileRulesProjectionReady({ ...base, loadState: 'idle' }), false);
  assert.equal(isMobileRulesProjectionReady({ ...base, loadState: 'loading' }), false);
  assert.equal(isMobileRulesProjectionReady({ ...base, loadState: 'error' }), false);
  assert.equal(isMobileRulesProjectionReady({ ...base, loadError: 'fixture' }), false);
  assert.equal(isMobileRulesProjectionReady({ ...base, owner: null }), false);
  assert.equal(isMobileRulesProjectionReady({ ...base, owner: { profileId: 'prof-a', revision: 3 } }), false);
  assert.equal(isMobileRulesProjectionReady({ ...base, owner: { profileId: 'prof-b', revision: 2 } }), false);
  assert.equal(isMobileRulesProjectionReady({ ...base, activeProfileRevision: 4 }), false);
  assert.equal(isMobileRulesProjectionReady({ ...base, projectionProfileId: 'prof-a' }), false);
});
