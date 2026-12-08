import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { RouteEditor } from '../src/lib/features/route-editor/state.ts';
import { summarizeRuleJson, formatSimpleRuleJson } from '../src/lib/features/route-editor/summary.ts';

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
      tag: 'cn-domain',
      name: '中国大陆域名',
      artifactSha256: 'a'.repeat(64),
      entryCount: 100,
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

test('direct route editor loads rules from ProxyConfig and saves directly with expectedRevision', async () => {
  const f = fixture();
  await f.editor.load('main');
  assert.equal(f.editor.view.phase, 'editing');
  assert.equal(f.editor.view.rows.length, 1);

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
