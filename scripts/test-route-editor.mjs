import assert from 'node:assert/strict';
import { test } from 'node:test';
import ts from 'typescript';
import { readFileSync } from 'node:fs';
import { RouteEditor } from '../src/lib/features/route-editor/state.ts';
import {
  summarizeRuleJson,
  formatSimpleRuleJson,
  validateSimpleRuleDraft,
} from '../src/lib/features/route-editor/summary.ts';
import { parseRouteEvaluation, routeModeLabel } from '../src/lib/features/routing/result.ts';

const sampleRule = {
  condition: { type: 'domain', values: ['example.com'] },
  action: { type: 'route', outbound: 'proxy' },
  mode: 'packet',
};

const snap = (patch = {}) => ({
  configId: 'main',
  configName: '普通配置',
  revision: 3,
  readOnlyReason: null,
  rules: [{ id: 'rule-1', enabled: true, rule: structuredClone(sampleRule) }],
  finalAction: { type: 'route', outbound: 'proxy' },
  targets: [
    { kind: 'direct', tag: 'direct', label: '直连' },
    { kind: 'route', tag: 'proxy', label: 'proxy' },
  ],
  ruleSets: [],
  builtinRuleSets: [
    {
      id: 'cn-domain',
      name: '中国大陆域名',
      artifactSha256: 'a'.repeat(64),
      entryCount: 100,
      updatedAtUnixMs: 1,
      provenance: { repository: 'r', revision: '1', license: 'MPL-2.0', sourceUrl: '', sourceSha256: 'a'.repeat(64), irSha256: 'a'.repeat(64) },
    },
  ],
  ...patch,
});

function fixture() {
  const calls = [];
  let rev = 3;
  const ports = {
    snapshot: async (id) => {
      calls.push(['snapshot', id]);
      return snap({ revision: rev });
    },
    save: async (input) => {
      calls.push(['save', structuredClone(input)]);
      rev += 1;
      return { configId: input.configId, revision: rev, applied: true, applyOutcome: null };
    },
  };
  return { editor: new RouteEditor(ports), ports, calls };
}

test('host catalog IDs supply candidates and attach only undeclared referenced builtins', async () => {
  const catalog = JSON.parse(readFileSync(new URL('../tests/fixtures/builtin-rule-sets.json', import.meta.url), 'utf8'));
  const id = catalog[0].id;
  for (const existing of [[], [{ tag: id }], [{ tag: 'private-alias' }]]) {
    const f = fixture();
    f.ports.snapshot = async () => snap({ builtinRuleSets: catalog, ruleSets: existing });
    await f.editor.load('main');
    assert.deepEqual(f.editor.view.snapshot.availableRuleSets,
      [...new Set([...existing.map(rs => rs.tag), ...catalog.map(rs => rs.id)])]);
    f.editor.add(JSON.stringify({ condition: { type: 'rule_set', tag: id }, action: { type: 'direct' } }));
    f.editor.add(JSON.stringify({ condition: { type: 'rule_set', tag: 'unrecognized' }, action: { type: 'direct' } }));
    assert.equal(await f.editor.save(), true);
    const saved = f.calls.find(c => c[0] === 'save')[1];
    assert.deepEqual(saved.attachBuiltinRuleSetIds, existing.some(rs => rs.tag === id) ? [] : [id]);
  }
});

test('direct route editor loads rules from ProxyConfig and saves directly with expectedRevision', async () => {
  const f = fixture();
  await f.editor.load('main');
  assert.equal(f.editor.view.phase, 'editing');
  assert.equal(f.editor.view.rows.length, 1);
  assert.deepEqual(f.editor.view.snapshot.availableRuleSets, ['cn-domain']);

  const id = f.editor.add(
    JSON.stringify({ condition: { type: 'rule_set', tag: 'cn-domain' }, action: { type: 'direct' } }),
    0,
  );
  assert.ok(id);
  assert.equal(f.editor.view.rows[0].id, id);
  assert.equal(f.editor.view.dirty, true);

  const ok = await f.editor.save();
  assert.equal(ok, true);
  assert.equal(f.editor.view.phase, 'saved');
  const saveCall = f.calls.find((c) => c[0] === 'save')[1];
  assert.equal(saveCall.configId, 'main');
  assert.equal(saveCall.expectedRevision, 3);
  assert.equal(saveCall.rules.length, 2);
  assert.deepEqual(saveCall.attachBuiltinRuleSetIds, ['cn-domain']);
});

test('move, toggle, remove, and resetDraft operate directly on draft rows', async () => {
  const f = fixture();
  await f.editor.load('main');
  const id = f.editor.add();
  f.editor.toggle(id);
  f.editor.move(id, -1);
  assert.equal(f.editor.view.rows[0].id, id);
  assert.equal(f.editor.view.rows[0].enabled, false);
  f.editor.remove('rule-1');
  assert.equal(f.editor.view.rows.length, 1);
  f.editor.resetDraft();
  assert.equal(f.editor.view.rows.length, 1);
  assert.equal(f.editor.view.rows[0].id, 'rule-1');
  assert.equal(f.editor.view.dirty, false);
});

test('read-only sealed configs block edits and saves', async () => {
  const f = fixture();
  f.ports.snapshot = async () => snap({ readOnlyReason: '密封托管配置不可编辑', rules: [] });
  await f.editor.load('main');
  assert.equal(f.editor.writable, false);
  assert.equal(f.editor.add(), null);
  assert.equal(await f.editor.save(), false);
  assert.equal(f.calls.filter((c) => c[0] === 'save').length, 0);
});

test('invalid rule JSON fails before calling host save', async () => {
  const f = fixture();
  await f.editor.load('main');
  f.editor.update('rule-1', '{broken');
  const ok = await f.editor.save();
  assert.equal(ok, false);
  assert.match(f.editor.view.message, /JSON 无效/);
  assert.equal(f.calls.filter((c) => c[0] === 'save').length, 0);
});

test('rule summary inspects simple, compound, and u64 native rules without JSON.parse/stringify', () => {
  const summarySource = readFileSync(new URL('../src/lib/features/route-editor/summary.ts', import.meta.url), 'utf8');
  assert.ok(!/JSON\.(parse|stringify)/.test(summarySource));
  const simple = summarizeRuleJson(
    '{"condition":{"type":"domain","values":["example.com","a.test"]},"action":{"type":"route","outbound":"Auto"},"mode":"flow"}',
  );
  assert.equal(simple.valid, true);
  assert.equal(simple.conditionLabel, '域名');
  assert.equal(simple.actionLabel, 'Auto');
  assert.equal(simple.mode, 'flow');
  const formatted = formatSimpleRuleJson({ ...simple.simple, actionKind: 'direct', outbound: '', mode: 'auto' });
  assert.match(formatted, /"type": "direct"/);
  assert.ok(!formatted.includes('"mode"'));
  const raw =
    '{ "condition":{"type":"and","items":[{"type":"domain_regex","values":["^api\\\\.example$"]}]},"action":{"type":"direct"},"mode":"packet","opaque_test_u64":18446744073709551615 }';
  const compound = summarizeRuleJson(raw);
  assert.equal(compound.valid, true);
  assert.equal(compound.conditionKind, 'and');
  assert.equal(compound.simple, null);
  const broken = summarizeRuleJson('{bad');
  assert.equal(broken.valid, false);
});

test('C2 unified target metadata preserves direct/reject semantics, local endpoints, inbound-only status, conflicts, and route.final edits', async () => {
  const f = fixture();
  f.ports.snapshot = async () =>
    snap({
      targets: [
        { kind: 'direct', tag: 'direct', label: '直连 (direct)', targetType: 'builtin', source: 'builtin', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'reject', tag: 'reject', label: '拒绝 (reject)', targetType: 'builtin', source: 'builtin', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'route', tag: 'Starters', label: '端点 · Starters（本地）', targetType: 'endpoint', source: 'local_endpoint', protocol: 'wireguard', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'route', tag: 'Listen-only', label: '端点 · Listen-only（本地 · 仅入站）', targetType: 'endpoint', source: 'local_endpoint', protocol: 'wireguard', enabled: true, directions: { inbound: true, outbound: false }, outboundUsable: false, inboundUsable: true, availability: 'inbound_only', reason: '仅入站端点不可作为出口' },
      ],
      targetConflicts: [{ tag: 'Dup', sources: ['local_endpoint', 'proxy_config'], message: '名称冲突' }],
    });
  await f.editor.load('main');
  assert.equal(f.editor.view.snapshot.targets[0].kind, 'direct');
  assert.equal(f.editor.view.snapshot.targets[1].kind, 'reject');
  assert.equal(f.editor.view.snapshot.targets[2].source, 'local_endpoint');
  assert.equal(f.editor.view.snapshot.targets[2].outboundUsable, true);
  assert.equal(f.editor.view.snapshot.targets[3].outboundUsable, false);
  assert.equal(f.editor.view.snapshot.targets[3].availability, 'inbound_only');
  assert.equal(f.editor.view.snapshot.targetConflicts.length, 1);

  f.editor.setFinalAction({ type: 'route', outbound: 'Starters' });
  assert.equal(f.editor.view.dirty, true);
  await f.editor.save();
  const saveCall = f.calls.find((c) => c[0] === 'save')[1];
  assert.deepEqual(saveCall.finalAction, { type: 'route', outbound: 'Starters' });
});

function loadService(file, deps = {}) {
  const { outputText } = ts.transpileModule(readFileSync(file, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  const exports = {};
  new Function('require', 'exports', '$state', outputText)((name) => {
    assert.ok(name in deps, name);
    return deps[name];
  }, exports, value => value);
  return exports;
}

test('real save service publishes its owner without swallowing active-config notifications', async () => {
  const { proxyConfigSignal } = loadService('src/lib/services/proxy-config-signal.svelte.ts');
  const { checkApply } = loadService('src/lib/services/apply-outcome.ts', {
    './config-errors': loadService('src/lib/services/config-errors.ts'),
  });
  let outcome = { configId: 'main', revision: 4, applied: true, applyOutcome: { status: 'succeeded' } };
  const service = loadService('src/lib/services/config.ts', {
    './apply-outcome': { checkApply }, '@tauri-apps/api/core': { invoke: async () => outcome },
    './core-events.svelte': { coreEvents: {} }, './proxy-config-signal.svelte': { proxyConfigSignal },
    './rule-set-signal.svelte': { ruleSetSignal: { markChanged() {} } }, './tun': {},
  });
  const f = fixture();
  f.ports.save = service.saveRouteEditor;
  let notices = 0;
  proxyConfigSignal.onActiveChanged(({ origin }) => {
    notices++;
    if (origin !== f.editor) f.editor.sourceChanged();
  });
  await f.editor.load('main');
  f.editor.add();
  assert.equal(await f.editor.save(), true);
  assert.equal(notices, 1);
  assert.equal(proxyConfigSignal.revision, 1);
  assert.equal(f.editor.view.conflict, false);
  assert.equal(f.editor.view.dirty, false);
  assert.equal(f.editor.view.phase, 'saved');
  f.editor.add();
  outcome = { ...outcome, applied: false, applyOutcome: { status: 'failed', message: 'rejected' } };
  assert.equal(await f.editor.save(), false);
  assert.equal(f.editor.view.dirty, true);
  assert.match(f.editor.view.message, /rejected/);
  proxyConfigSignal.markChanged(true);
  assert.equal(f.editor.view.conflict, true);
});

test('external change during save or readback preserves draft and invalidates late success', async () => {
  for (const boundary of ['save', 'snapshot']) {
    const f = fixture();
    await f.editor.load('main');
    f.editor.add();
    let resume;
    const pending = new Promise(resolve => { resume = resolve; });
    let entered;
    const started = new Promise(resolve => { entered = resolve; });
    const original = f.ports[boundary];
    f.ports[boundary] = async (...args) => { entered(); await pending; return original(...args); };
    const saving = f.editor.save();
    await started;
    f.editor.sourceChanged();
    resume();
    assert.equal(await saving, false);
    assert.equal(f.editor.view.conflict, true);
    assert.equal(f.editor.view.dirty, true);
    assert.equal(f.editor.view.rows.length, 2);
  }
});

test('route summary & formatter support all Zero 2c223ebb3 conditions and not-composition', () => {
  const cases = [
    {
      draft: { conditionKind: 'source_mac', valuesText: 'aa:bb:cc:dd:ee:01', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' },
      expectedCond: { type: 'source_mac', values: ['aa:bb:cc:dd:ee:01'] },
    },
    {
      draft: { conditionKind: 'process_path_regex', valuesText: '(?i)^C:/Games/.*\\.exe$', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' },
      expectedCond: { type: 'process_path_regex', values: ['(?i)^C:/Games/.*\\.exe$'] },
    },
    {
      draft: { conditionKind: 'process_uid', valuesText: '1000, 10042', ruleSetTag: '', actionKind: 'route', outbound: 'proxy', mode: 'auto' },
      expectedCond: { type: 'process_uid', values: [1000, 10042] },
    },
    {
      draft: { conditionKind: 'domain_exact', valuesText: 'login.example.com', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' },
      expectedCond: { type: 'domain_exact', values: ['login.example.com'] },
    },
    {
      draft: { conditionKind: 'ip_version', valuesText: '4', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' },
      expectedCond: { type: 'ip_version', values: [4] },
    },
    {
      draft: { conditionKind: 'ip_is_private', valuesText: '', ruleSetTag: '', boolValue: true, actionKind: 'direct', outbound: '', mode: 'auto' },
      expectedCond: { type: 'ip_is_private', value: true },
    },
    {
      draft: { conditionKind: 'source_ip_is_private', valuesText: '', ruleSetTag: '', boolValue: false, actionKind: 'reject', outbound: '', mode: 'auto' },
      expectedCond: { type: 'source_ip_is_private', value: false },
    },
    {
      draft: { conditionKind: 'source_geoip', valuesText: 'CN', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' },
      expectedCond: { type: 'source_geoip', values: ['CN'] },
    },
    {
      draft: { conditionKind: 'asn', valuesText: '13335, 15169', ruleSetTag: '', actionKind: 'route', outbound: 'proxy', mode: 'auto' },
      expectedCond: { type: 'asn', values: [13335, 15169] },
    },
    {
      draft: { conditionKind: 'principal', valuesText: 'spiffe://prod.internal/ns/app/*', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' },
      expectedCond: { type: 'principal', values: ['spiffe://prod.internal/ns/app/*'] },
    },
    {
      draft: { conditionKind: 'spiffe_trust_domain', valuesText: 'prod.internal', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' },
      expectedCond: { type: 'spiffe_trust_domain', values: ['prod.internal'] },
    },
  ];

  for (const { draft, expectedCond } of cases) {
    assert.equal(validateSimpleRuleDraft(draft), null, `draft ${draft.conditionKind} should validate`);
    const json = formatSimpleRuleJson(draft);
    const parsed = JSON.parse(json);
    assert.deepEqual(parsed.condition, expectedCond);
    const summary = summarizeRuleJson(json);
    assert.equal(summary.valid, true);
    assert.equal(summary.conditionKind, draft.conditionKind);
    assert.ok(summary.simple, `summary for ${draft.conditionKind} should stay visually editable`);
  }

  // Omitted boolean value defaults to true
  const defaultPriv = summarizeRuleJson(JSON.stringify({
    condition: { type: 'ip_is_private' },
    action: { type: 'direct' },
  }));
  assert.equal(defaultPriv.simple?.boolValue, true);

  // `not` composition summary
  const notSummary = summarizeRuleJson(JSON.stringify({
    condition: { type: 'not', item: { type: 'source_mac', values: ['aa:bb:cc:dd:ee:01'] } },
    action: { type: 'reject' },
  }));
  assert.equal(notSummary.conditionKind, 'not');
  assert.match(notSummary.conditionPreview, /aa:bb:cc:dd:ee:01/);

  // Validation rejects malformed MAC / ip_version / ASN
  assert.ok(validateSimpleRuleDraft({ conditionKind: 'source_mac', valuesText: 'bad-mac', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' }));
  assert.ok(validateSimpleRuleDraft({ conditionKind: 'ip_version', valuesText: '5', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' }));
  assert.ok(validateSimpleRuleDraft({ conditionKind: 'asn', valuesText: 'abc', ruleSetTag: '', actionKind: 'direct', outbound: '', mode: 'auto' }));
});

test('parseRouteEvaluation accepts optional route_mode while staying backward-compatible', () => {
  const base = {
    target: 'example.com',
    port: 443,
    protocol: 'tcp',
    inbound_tag: 'tun',
    effective_mode: 'rule',
    route_action: { route: 'proxy' },
    matched_rule: { index: '0', condition: 'source_mac aa:bb:cc:dd:ee:01' },
  };
  const legacy = parseRouteEvaluation(base);
  assert.equal(legacy.route_mode, undefined);

  const modern = parseRouteEvaluation({ ...base, route_mode: 'flow' });
  assert.equal(modern.route_mode, 'flow');
  assert.equal(routeModeLabel(modern.route_mode), 'Flow');

  assert.throws(() => parseRouteEvaluation({ ...base, route_mode: 'bogus' }));
});
