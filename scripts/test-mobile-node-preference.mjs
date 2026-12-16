import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import test from 'node:test';

// Synthetic receipts only. No host, history, probes or policy commands.
const source = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
function section(start, end) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from + start.length);
  assert.ok(from >= 0 && to > from);
  return source.slice(from, to);
}
const reads = new Map();
const Store = new Function('getProxyConfig', stripTypeScriptTypes(
  section('const NON_PROXY_OUTBOUND_TYPES =', 'const NON_PROXY_OUTBOUND_TAGS =') +
  section('function profileProxyNodes(', 'function extractReadableLogFields(') +
  'class Store { nodePreferences = new Map(); previewRequest = 0; groups = []; showToast(text) { this.toast = text; }' +
  'acceptConfigReceipt(config) { this.reconcilePreview([config]); }' +
  section('get nodePreview()', 'private async preselectFlatNode(') +
  'get explicitActiveProfile() { return this.profiles.find(p => p.active); } }',
) + '; return Store;')(id => reads.get(id));

test('latest preview owns ordered groups, nested references, empty rows and ungrouped leaves', async () => {
  const store = new Store();
  store.profiles = ['a', 'b', 'c'].map(id => ({ id, revision: 2, active: id === 'a' }));
  const active = Object.freeze([{ name: 'g1', selected: 'x', members: ['x'] }]);
  store.groups = active;
  const receipt = (id, groups) => ({ id, revision: 2, subscription: {
    nodeCount: 3, routingState: 'blocked', lastErrorReason: 'rule_provider_format',
  }, content: {
    outbounds: ['x', 'y', 'z'].map(tag => ({ tag, protocol: { type: 'ss' } })),
    outbound_groups: groups,
  } });
  let finish;
  reads.set('b', new Promise(resolve => { finish = resolve; }));
  const late = store.previewProfile('b');
  reads.set('c', Promise.resolve(receipt('c', [
    { tag: 'g2', type: 'selector', outbounds: ['y', 'g1', 'direct'] },
    { tag: 'g1', type: 'url_test', outbounds: ['x', 'y'] },
    { tag: 'g3', type: 'relay', proxies: ['x', 'y'] },
    { tag: 'g4', type: 'selector', outbounds: [] },
  ])));
  await store.previewProfile('c');
  finish(receipt('b', []));
  await late;
  const view = store.nodePreview;
  assert.equal(view.id, 'c');
  assert.deepEqual(view.groups.map(g => [g.name, g.kind, g.members]), [
    ['g2', 'SELECTOR', ['y', 'g1', 'direct']], ['g1', 'URLTEST', ['x', 'y']],
    ['g3', 'RELAY', ['x', 'y']], ['g4', 'SELECTOR', []],
  ]);
  assert.deepEqual(view.ungrouped.map(n => n.tag), ['z']);
  assert.equal(store.preselectNode('c', 2, 'g1'), false);
  assert.equal(store.preselectNode('c', 2, 'y'), true);
  assert.equal(store.preselectNode('c', 2, 'z'), true);
  assert.equal(store.groups, active);
  assert.equal(store.explicitActiveProfile.id, 'a');
  assert.deepEqual(store.profiles.map(row => row.id), ['a', 'b', 'c']);
  await store.previewProfile('b');
  assert.deepEqual(store.nodePreview.groups, []);
  assert.equal(store.nodePreview.ungrouped.length, 3);
  store.profiles[1].revision++;
  store.reconcilePreview([{ id: 'b', revision: 3, subscription: { nodeCount: 3 } }]);
  assert.equal(store.nodePreview, null);
});

test('same tags in two inventories never cross profiles or change the active selection', () => {
  const store = new Store();
  const active = { id: 'active', active: true, revision: 1 };
  store.profiles = [active, { id: 'a', revision: 3 }, { id: 'b', revision: 3 }];
  const tags = new Map([['same', 'vless']]);
  store.matchNodePreview('a', 3, tags);
  assert.equal(store.preselectNode('b', 3, 'same'), false);
  assert.equal(store.preselectNode('a', 3, 'same'), true);
  assert.equal(store.toast, '仅预选，当前出口未改变');
  store.matchNodePreview('b', 3, tags);
  assert.equal(store.nodePreview.selected, null);
  store.closeNodePreview();
  assert.equal(store.nodePreview, null);
  assert.equal(store.explicitActiveProfile, active);
  assert.equal(store.flatPreference, null);
  store.matchNodePreview('a', 3, tags);
  assert.equal(store.nodePreview.selected, 'same');
});

test('background completion rematches a surviving tag, not a late click or a missing tag', () => {
  const store = new Store();
  const row = { id: 'a', revision: 1 };
  store.profiles = [row];
  store.matchNodePreview('a', 1, new Map([['first', 'vless']]));
  assert.equal(store.preselectNode('a', 1, 'first'), true);
  row.revision = 2;
  assert.equal(store.nodePreview, null);
  store.matchNodePreview('a', 2, new Map([['second', 'vless'], ['first', 'vless']]));
  assert.equal(store.preselectNode('a', 1, 'second'), false);
  assert.equal(store.nodePreview.selected, 'first');
  row.active = true;
  assert.equal(store.nodePreview, null);
  assert.equal(store.flatPreference, 'first');
  store.groups = [{}];
  assert.equal(store.flatPreference, null);
  row.active = false;
  row.revision = 3;
  store.matchNodePreview('a', 3, new Map([['second', 'vless']]));
  assert.equal(store.nodePreview.selected, null);
  assert.equal(store.preselectNode('a', 3, 'first'), false);
});
