import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import test from 'node:test';
import { compileModule } from 'svelte/compiler';
import { buildHistoryStatePayload, createMobileHistorySync } from '../../src/lib/features/mobile-v2/history-sync.ts';

const features = new URL('../../src/lib/features/mobile-v2/', import.meta.url);
const source = readFileSync(new URL('navigation.svelte.ts', features), 'utf8');
const code = compileModule(stripTypeScriptTypes(source), {
	filename: 'navigation.svelte.js', generate: 'client',
}).js.code
	.replaceAll('./history-sync', new URL('history-sync.ts', features).href)
	.replaceAll('svelte/internal/client', import.meta.resolve('svelte/internal/client'));

async function session() {
	const url = 'data:text/javascript;base64,' + Buffer.from(code).toString('base64');
	const { mobileNav: nav } = await import(url + '#' + crypto.randomUUID());
	let state = null;
	const writes = [];
	function write(value) {
		state = structuredClone(value);
		writes.push(state);
	}
	const sync = createMobileHistorySync(nav, {
		getState: () => state, pushState: write, replaceState: write, back() {},
	});
	sync.init();
	nav.onPushHistory = sync.handlePush;
	nav.onReplaceHistory = sync.handleReplace;
	nav.onPopHistory = sync.handlePop;
	return { nav, sync, writes, visit(entry) {
		state = structuredClone(entry);
		return sync.handlePopState(state);
	} };
}

test('group history keeps names in memory across back, forward, replace and sheets', async () => {
	const { nav, sync, writes, visit } = await session();
	const group = crypto.randomUUID();
	nav.selectTab('nodes');
	const root = writes.at(-1);
	nav.open('group-detail', { group });
	const detail = writes.at(-1);
	const meta = nav.buildHistoryMeta(false);
	sync.handleReplace(meta);
	nav.openSheet({ kind: 'node-display', section: 'sort' });
	const sheet = writes.at(-1);
	assert.ok(!JSON.stringify({ meta, writes }).includes(group));
	assert.equal(visit(detail), 'restored');
	assert.equal(nav.sheet, null);
	visit(root);
	assert.ok(nav.isAtRoot);
	visit(detail);
	assert.ok(nav.currentRoute.params.group === group);
	assert.equal(visit(detail), 'noop');
	visit(sheet);
	assert.ok(nav.currentRoute.params.group === group);
	assert.equal(nav.sheet.kind, 'node-display');
	nav.back();
	assert.equal(visit(detail), 'programmatic');
	assert.ok(!JSON.stringify(writes).includes(group));
	assert.ok(nav.currentRoute.params.group === group);
	sync.dispose();
});

test('evicted references fall back to the tab root, never a newer group', async () => {
	const { nav, writes, visit } = await session();
	nav.selectTab('nodes');
	const root = writes.at(-1);
	nav.open('group-detail', { group: crypto.randomUUID() });
	const first = writes.at(-1);
	for (let i = 0; i < 256; i++) {
		visit(root);
		nav.open('group-detail', { group: crypto.randomUUID() });
	}
	const latest = writes.at(-1);
	const expected = nav.currentRoute.params.group;
	visit(first);
	assert.equal(nav.activeTab, 'nodes');
	assert.ok(nav.isAtRoot);
	visit(latest);
	assert.ok(nav.currentRoute.params.group === expected);
});

test('expired or plaintext group drops dependent pages and sheet, preserving the parent', async () => {
	const { nav, sync, writes, visit } = await session();
	const group = crypto.randomUUID();
	nav.open('rules');
	nav.open('group-detail', { group });
	nav.open('node-search');
	nav.openSheet({ kind: 'node-display', section: 'sort' });
	const entry = writes.at(-1);
	const raw = structuredClone(entry);
	raw.stack[1] = { page: 'group-detail', params: { group } };
	const payload = buildHistoryStatePayload({ group }, { ...nav.buildHistoryMeta(false), stack: raw.stack });
	assert.ok(!JSON.stringify(payload).includes(group));
	visit(raw);
	assert.equal(nav.currentRoute.page, 'rules');
	sync.dispose();
	sync.init();
	visit(entry);
	assert.equal(nav.currentDepth, 1);
	assert.equal(nav.currentRoute.page, 'rules');
	const fresh = await session();
	fresh.visit(entry);
	assert.equal(fresh.nav.currentDepth, 1);
	assert.equal(fresh.nav.currentRoute.page, 'rules');
	assert.equal(fresh.nav.sheet, null);
});
