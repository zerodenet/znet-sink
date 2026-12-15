import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import test from 'node:test';

// Only match projected tags and revisions. No configuration input, import,
// host bindings, history reads, probes, or policy commands in this harness.
const source = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
function section(start, end) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from + start.length);
  assert.ok(from >= 0 && to > from);
  return source.slice(from, to);
}
const Store = new Function(stripTypeScriptTypes(
  section('function previewInventory(', 'function extractReadableLogFields(') +
  'class Store { nodePreferences = new Map(); previewRequest = 0; groups = []; showToast(text) { this.toast = text; }' +
  section('get nodePreview()', 'private bindNodePreview(') +
  section('private matchNodePreview(', 'private reconcilePreview(') +
  section('preselectNode(id:', 'private async preselectFlatNode(') +
  'get explicitActiveProfile() { return this.profiles.find(p => p.active); } }',
) + '; return Store;')();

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
