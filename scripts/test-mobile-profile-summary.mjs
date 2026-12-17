import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';

const source = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
function between(start, end) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from + start.length);
  assert.ok(from >= 0 && to > from);
  return source.slice(from, to);
}
const diagnostics = readFileSync('src/lib/features/mobile-v2/subscription-detail.ts', 'utf8').replaceAll('export function', 'function');
const inventory = between('const NON_PROXY_OUTBOUND_TYPES', 'function extractReadableLogFields(');
const projection = new Function('subscriptionHistory', stripTypeScriptTypes(diagnostics + inventory +
  between('export function projectMobileProfile(', 'function subscriptionProgressRequestId(')
    .replace('export function', 'function'),
) + '\nreturn projectMobileProfile;')(sub => ({ unknown: sub?.lastErrorReason === 'unknown' }));
const methods = between('private reconcilePreview(', 'async previewProfile(')
  + between('async ensureSubscriptionsLoaded(', 'async ensureRulesLoaded(')
  + between('async updateProfileAutoUpdate(', 'async selectNodeInGroup(')
  + between('private acceptConfigReceipt(', 'private async selectImportedProfile(');

const syncedOutbounds = [{ tag: 'one', type: 'vless' }];

test('only a main subscription connect failure displays a closed connection stage', () => {
  const summary = (connect_stage, overrides = {}, lastErrorReason = 'subscription_download') => projection({
    id: 'pending', content: null, subscription: {
      lastError: 'PRIVATE', lastErrorReason,
      lastErrorDetail: { source: 'main', kind: 'transport_connect', ...overrides,
        ...(connect_stage === undefined ? {} : { connect_stage }) },
    },
  }, null).syncFailure;
  const legacy = '主订阅下载：建立连接失败。';
  for (const [stage, text] of Object.entries({
    refused: '连接被拒绝', unreachable: '网络或主机不可达', tls: 'TLS 握手失败', unexpected_eof: '连接提前关闭',
  })) {
    assert.equal(summary(stage), `主订阅下载：${text}。`);
  }
  for (const value of [undefined, null, false, 1, 'dns', 'TLS', 'PRIVATE', '__proto__', 'constructor', ['tls'], { tls: null }]) {
    assert.equal(summary(value), legacy);
  }
  assert.equal(summary('tls', { index: 1 }), legacy);
  assert.equal(summary('unexpected_eof', { index: 1 }), legacy);
  assert.equal(summary('unexpected_eof', { kind: 'transport_response_body' }), '主订阅下载：响应正文读取失败。');
  assert.equal(summary('unexpected_eof PRIVATE'), legacy);
  for (const reason of ['provider_download', 'subscription_http', 'subscription_parse', 'subscription_candidate']) {
    assert.equal(summary('unexpected_eof', {}, reason), summary(undefined, {}, reason));
    assert.equal(summary('tls', {}, reason), summary(undefined, {}, reason));
  }
  for (const change of [{ source: 'rule' }, { source: 'rules' }, { kind: 'deadline' }, { kind: 'transport_timeout' }]) {
    assert.equal(summary('tls', change), summary(undefined, change));
  }
});

test('node conversion summaries are bounded, closed and additive only on saved details', () => {
  const row = { source: 'main', protocol: 'socks5', reason: 'endpoint', count: 8 };
  const summary = { disposition: 'blocking', dynamic: true, relay: false, provider: false,
    ambiguous: false, duplicates: false, rows: [row], other: 0 };
  const nodes = { source: 'main', kind: { nodes: { invalid: 8, unsupported: 0, duplicate: 0 } } };
  const group = { source: 'main', kind: 'group_pruned', group: { cause: 'member_reference', group_index: 2, member_index: 4 } };
  const rule = { source: 'rule', kind: 'rule_target_missing', index: 2, fields: 3 };
  const render = (info, main = nodes, reason = 'subscription_parse', advisory = false) => projection({
    id: 'fixture', content: {}, subscription: advisory ? { nodeWarning: { ...main, node_issues: info } }
      : { lastErrorReason: reason, lastError: 'PRIVATE', lastErrorDetail: { ...main, node_issues: info } },
  }, null).syncFailure;
  const legacy = render(undefined);
  assert.equal(legacy, '主订阅节点转换：节点字段或选项无法转换 8。');
  assert.equal(render(summary), legacy + ' 本次候选受阻：主文 SOCKS5 端点格式 ×8。保守校验条件：动态字段。');
  assert.match(render(summary, group), /原第 2 组第 4 个显式成员.*本次候选受阻/);
  assert.match(render(summary, rule), /第 2 条规则.*本次候选受阻/);
  const advice = { ...summary, disposition: 'advisory', dynamic: false };
  assert.match(render(advice, nodes, undefined, true), /部分节点未导入.*节点仅提示/);
  assert.equal(render(advice), legacy);
  assert.equal(render(summary, nodes, undefined, true), render(undefined, nodes, undefined, true));
  assert.equal(render(summary, nodes, 'subscription_download'), render(undefined, nodes, 'subscription_download'));
  assert.match(render({ ...summary, provider: true, relay: true, rows: [
    { source: 'provider', protocol: 'vmess', reason: 'web_socket', count: 6 },
    { source: 'provider_uri', protocol: 'other', reason: 'uri', count: 2 },
  ] }), /提供者 VMess WebSocket 组合 ×6.*链接解析 ×2.*中转.*提供者无效项/);
  const rows = ['http','vmess','vless','hysteria2','shadowsocks','socks5','trojan','mieru'].map(protocol => ({ ...row, protocol, count: 1 }));
  assert.match(render({ ...summary, rows, other: 4 }, group), /其余 4 项/);
  for (const value of [null, [], {}, 'PRIVATE', { ...summary, raw: 'PRIVATE' }, { ...summary, other: 1 },
    { ...summary, rows: [] }, { ...summary, rows: [...rows, row] }, { ...summary, rows: [row, row] },
    { ...summary, dynamic: 'PRIVATE' }, { ...summary, disposition: 'PRIVATE' },
    ...[{ source: 'PRIVATE' }, { protocol: '__proto__' }, { reason: 'PRIVATE' }, { extra: 'PRIVATE' },
      { reason: 'uri' }, { source: 'provider' }, { count: -1 }, { count: 0 }, { count: '8' }, { count: 1.5 }, { count: 65536 }]
      .map(change => ({ ...summary, rows: [{ ...row, ...change }] })),
  ]) {
    assert.equal(render(value), legacy);
    assert.equal(render(value, group), render(undefined, group));
  }
  const ordinary = new Function(stripTypeScriptTypes(diagnostics) + '\nreturn subscriptionDetail;')();
  assert.equal(ordinary('subscription_parse', { ...nodes, node_issues: summary }, false), legacy);
});

test('group preservation detail only renders bounded source positions and closed causes', () => {
  const summary = (group, overrides = {}, lastErrorReason = 'subscription_parse') => projection({
    id: 'pending', content: {}, subscription: {
      routingState: 'blocked', lastError: 'private-marker', lastErrorReason,
      lastErrorDetail: { source: 'main', kind: 'group_pruned', ...(group === undefined ? {} : { group }), ...overrides },
    },
  }, 'other').syncFailure;
  const legacy = '主订阅解析：分组无法保留。';
  assert.equal(summary(), legacy);
  const member = { cause: 'member_reference', group_index: 61, member_index: 2 };
  const count = { cause: 'count', declared_groups: 61, converted_groups: 60 };
  const alignment = { ...count, cause: 'alignment', group_index: 4, binding: 'explicit' };
  for (const cause of ['list', 'graph_group', 'graph_outbound', 'graph_conflict', 'graph_target', 'graph_schema', 'graph_other']) {
    assert.notEqual(summary({ cause }), legacy);
    assert.equal(summary({ cause, group_index: 1 }), legacy);
  }
  for (const cause of ['name', 'group_type', 'group_conflict', 'outbound_conflict', 'member_list']) {
    assert.match(summary({ cause, group_index: 3 }), /原第 3 组/);
  }
  for (const cause of ['member_type', 'member_empty', 'member_reference']) {
    assert.match(summary({ ...member, cause }), /原第 61 组第 2 个显式成员/);
  }
  for (const binding of ['explicit', 'providers', 'mixed', 'include', 'unspecified']) {
    assert.match(summary({ ...alignment, binding }), /声明 61 组，转换后 60 组；原第 4 组首次错位/);
  }
  assert.match(summary(count), /声明 61 组，转换后 60 组/);
  assert.match(summary({ ...count, converted_groups: 0 }), /转换后 0 组/);
  for (const value of [null, [], {}, 'private-marker', { cause: '__proto__' }, { cause: 'constructor' },
    { ...member, raw: 'private-marker' }, { cause: member.cause, group_index: 1 }, { ...alignment, binding: 'private-marker' },
    { ...alignment, group_index: 62 }, { ...count, converted_groups: 61 }, { ...count, converted_groups: -1 },
    { ...alignment, converted_groups: 0 }, { ...count, declared_groups: 65536 }]) assert.equal(summary(value), legacy);
  for (const n of [0, -1, null, false, 1.5, '1', 65536, Infinity]) {
    assert.equal(summary({ ...member, group_index: n }), legacy);
    assert.equal(summary({ ...member, member_index: n }), legacy);
  }
  for (const extra of [{ index: 2 }, { declaration: {} }, { connect_stage: 'tls' }]) assert.equal(summary(member, extra), legacy);
  for (const reason of ['subscription_download', 'subscription_candidate', 'subscription_rules']) {
    assert.equal(summary(member, {}, reason), summary(undefined, {}, reason));
  }
  const preview = new Function(stripTypeScriptTypes(inventory) + '\nreturn previewGroups;')();
  const groups = Array.from({ length: 61 }, (_, i) => ({ tag: 'g' + i, type: 'selector', outbounds: ['x'] }));
  groups[0].outbounds = groups.slice(1, 17).map(g => g.tag);
  const rows = preview({ outbound_groups: groups });
  assert.equal(rows.length, 61);
  assert.deepEqual(rows[0].members, groups[0].outbounds);
  assert.ok(rows.every(row => row.selected === ''));
});

test('blocked profile shows only complete, compatible declaration classes in the ordinary failure detail', () => {
  const summary = (declaration, overrides = {}, lastErrorReason = 'subscription_parse') => projection({
    id: 'pending', content: {}, subscription: {
      routingState: 'blocked', lastError: 'private-marker', lastErrorReason,
      lastErrorDetail: { source: 'main', kind: 'rule_provider_format', index: 3,
        ...(declaration === undefined ? {} : { declaration }), ...overrides },
    },
  }, 'other').syncFailure;
  const legacy = '主订阅解析第 3 条规则：规则集声明格式不支持。';
  assert.equal(summary(), legacy);
  const formats = { declared_mrs: 'MRS', unknown_token: '未识别', non_string: '非文本', declared_domain_set: 'domain-set' };
  const behaviors = { omitted_or_empty: '未填写或为空', domain: '域名', ipcidr: 'IP 网段', classical: '经典规则' };
  for (const [format_class, format] of Object.entries(formats)) {
    for (const [behavior_class, behavior] of Object.entries(behaviors)) {
      const invalid = format_class === 'declared_domain_set' && ['domain', 'omitted_or_empty'].includes(behavior_class);
      assert.equal(summary({ stage: 'declaration', format_class, behavior_class }),
        invalid ? legacy : legacy + `声明格式：${format}，行为：${behavior}。`);
    }
  }
  const valid = { stage: 'declaration', format_class: 'declared_mrs', behavior_class: 'domain' };
  for (const value of [null, [], {}, 'private-marker', { ...valid, stage: 'download' },
    { ...valid, stage: undefined }, { ...valid, format_class: undefined }, { ...valid, behavior_class: null },
    { ...valid, format_class: 'constructor' }, { ...valid, behavior_class: '__proto__' },
    { ...valid, behavior_class: ['domain'] }, { ...valid, format_class: 'private-marker' },
    { ...valid, raw: 'private-marker' }, { stage: 'declaration', formatClass: 'declared_mrs', behaviorClass: 'domain' },
  ]) assert.equal(summary(value), legacy);
  for (const index of [undefined, 0, -1, 1.5, '1', Number.MAX_SAFE_INTEGER + 1]) {
    assert.equal(summary(valid, { index }), summary(undefined, { index }));
  }
  for (const overrides of [{ source: 'rule' }, { source: 'rules' }, { kind: 'rule_provider_behavior' }]) {
    assert.equal(summary(valid, overrides), summary(undefined, overrides));
  }
  for (const reason of ['subscription_candidate', 'subscription_download', 'subscription_rules']) {
    assert.equal(summary(valid, {}, reason), summary(undefined, {}, reason));
  }
});

function importSubject({ stale, sheet = true, initial, active = 'other', select, diagnostic } = {}) {
  const url = 'https://example.invalid/sub';
  const saved = { id: 'pending', revision: 3, subscription: { url, nodeCount: 0, lastError: 'failed', lastErrorReason: 'subscription_http' } };
  Object.assign(saved.subscription, diagnostic);
  let row = initial ? { ...saved, content: { outbounds: syncedOutbounds },
    subscription: { url, nodeCount: syncedOutbounds.length, ...initial } } : saved;
  const additions = [];
  const updates = [];
  const nav = { sheet: sheet ? { kind: 'profile-add' } : null, currentRoute: {}, finishImport() {} };
  const reopen = () => {
    nav.currentRoute = {};
    nav.sheet = sheet ? { kind: 'profile-add' } : null;
  };
  const bindings = {
    DEV_DEMO_ALLOWED: false, mobileNav: nav,
    configWriteFailure: error => ({ rejectedBeforeSave: error.code === 'invalid_argument' }),
    subscriptionUnconfirmed: () => false,
    subscriptionHistory: () => null,
    getAppConfig: async () => ({ activeProxyConfigId: active, selectionGeneration: 4 }), isUnknownConfigApply: () => false,
    select,
    formatMobileErrorMessage: error => error.message,
    addSubscriptionConfig: async input => {
      additions.push(input);
      if (input.url !== url) throw { code: 'invalid_argument' };
      return { config: row, contentUpdated: !!initial, ruleSetsUpdated: 0, applyOutcome: null };
    },
    getProxyConfig: async id => {
      assert.equal(id, saved.id);
      if (stale === 'deleted') throw { code: 'not_found' };
      if (stale === 'completed') return { ...saved, content: {} };
      if (stale === 'managed') return { ...saved, managedSource: {} };
      if (stale === 'changed') return { ...saved, subscription: { ...saved.subscription, url: url + '/other' } };
      return row;
    },
    updateProxyConfig: async input => {
      updates.push(input);
      row = { ...saved, revision: 4, subscription: { url, nodeCount: 0 } };
      return [row, null];
    },
    syncSubscriptionConfig: async (id, requestId, guard) => {
      assert.equal(id, saved.id);
      const { expectedUrl, ...rest } = guard;
      assert.equal(expectedUrl === url, true);
      assert.deepEqual(rest, { expectedActiveId: 'other', expectedSelectionGeneration: 4, expectedRevision: 4 });
      row = { ...saved, revision: 5, content: { outbounds: syncedOutbounds }, subscription: { url, nodeCount: syncedOutbounds.length } };
      return { config: row, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
    },
    projectMobileProfile: projection,
  };
  const code = between('export function validateSubscriptionHttpUrl(', 'export interface MobileFlowCloseResult')
    .replaceAll('export function', 'function')
    + inventory + diagnostics
    + between('function ruleFailureLabel(', 'function launchProgressLabel(')
    + between('export function shouldAutoActivateImportedSubscription(', 'export function isAutomaticPolicyGroupKind(').replaceAll('export function', 'function')
    + `class Store {
      profiles = []; selectionInFlight = false; isConnected = true;
      ${between('private async readProfile(', 'private reviewProfile(')}
      importSeq = 0; importAttempts = new WeakMap(); uncertainImportUrls = new Set();
      listenForImportProgress() {} cancelProgressToast() {} completeProgressToast(key, message) { this.completed = message; }
      updateProgressToast() {} ensureSubscriptionsLoaded() {} selectImportedProfile() { return select(); }
      ${between('private reconcilePreview(', 'async previewProfile(')}
      openErrorSheet(options) { this.retry = options.onRetry; } isImportSubpage() { return false; }
      ${between('private acceptConfigReceipt(', 'private async selectImportedProfile(')}
      ${between('subscriptionLocked(profile: MobileProfileItem)', 'async updateProfileSubscription(')}
      ${between('private async runImport(', 'private async submitLocal(')}
    }`;
  const store = new Function(
    ...Object.keys(bindings), stripTypeScriptTypes(code) + '\nreturn new Store();',
  )(...Object.values(bindings));
  return { store, additions, updates, url, reopen };
}

test('remote import never sets or clears a decryption password on add or retry', async () => {
  const { store, additions, updates, url } = importSubject();
  const options = { userAgent: 'TestAgent/1.0', decryptPassword: 'ignored' };
  assert.equal(await store.importSubscriptionLink(url, 'New', options), false);
  assert.equal(await store.importSubscriptionLink(url, 'Retry', { ...options, decryptPassword: undefined }), true);
  for (const input of [additions[0], updates[0].subscription]) {
    assert.equal(input.userAgent, 'TestAgent/1.0');
    assert.equal('decryptPassword' in input, false);
    assert.equal('clearDecryptPassword' in input, false);
  }
});

test('routing, validation, and partial-node diagnostics never infer transport or a zero inventory', () => {
  const warning = (lastErrorReason, kind) => projection({ id: 'new', content: {}, subscription: {
    nodeCount: 1, lastError: 'fixture-only', lastErrorReason, lastErrorDetail: { source: 'main', kind },
  } }, 'old').syncFailure;
  assert.match(warning('kernel_config_schema', 'validate'), /结构/);
  assert.match(warning('kernel_dns_validation', 'validate'), /DNS/);
  assert.match(warning('subscription_parse', 'route'), /路由配置不完整/);
  assert.doesNotMatch(warning('subscription_parse', 'provider_type'), /不是 HTTP/);
  assert.doesNotMatch(warning('subscription_parse', { nodes: { invalid: 1 } }), /没有可用节点/);
  assert.equal(warning('fixture-only', 'route'), undefined);
});

test('failure detail belongs only to the submitted row, never the old active row', async () => {
  for (const reason of ['subscription_parse', 'untrusted']) {
    const { store, url } = importSubject({ diagnostic: { lastErrorReason: reason,
      lastErrorDetail: { source: 'main', kind: 'provider_missing' } } });
    store.profiles = [{ id: 'other', active: true, syncFailure: 'fixture-only' }];
    assert.equal(await store.importSubscriptionLink(url), false);
    assert.equal(store.profiles.find(p => p.active).id, 'other');
    if (reason === 'subscription_parse') assert.match(store.importErrorDetail, /代理提供者引用或返回结果不完整/);
    else assert.equal(store.importErrorDetail, undefined);
  }
});

for (const routingState of ['pending', 'blocked']) {
  test(routingState + ': saved nodes succeed without selecting or exposing host errors', async () => {
    let selections = 0;
    const initial = routingState === 'blocked'
      ? { routingState, lastError: 'fixture-only', lastErrorReason: 'rule_convert' } : { routingState };
    const { store, url } = importSubject({ initial, active: null, select: () => ++selections });
    assert.equal(await store.importSubscriptionLink(url), true);
    assert.equal(selections, 0);
    assert.equal(store.importError, null);
    assert.equal(store.profiles[0].active, false);
    assert.equal(store.profiles[0].routingState, routingState);
    assert.doesNotMatch(store.profiles[0].syncFailure ?? '', /fixture-only/);
  });
}

test('a ready inventory with a partial node warning survives a selection failure', async () => {
  let selections = 0;
  const initial = { routingState: null, nodeWarning: { source: 'main', kind: { nodes: { invalid: 2, duplicate: 'fixture-only' } } } };
  const { store, url } = importSubject({ initial, active: null, select: () => { selections++; throw { code: 'config_apply_failed' }; } });
  assert.equal(await store.importSubscriptionLink(url), true);
  assert.equal(selections, 1);
  assert.equal(store.importError, null);
  assert.match(store.completed, /已导入/);
  assert.match(store.profiles[0].syncFailure, /部分节点.*2/);
  assert.doesNotMatch(store.profiles[0].syncFailure, /没有可用节点|fixture-only/);
});

test('a saved entry with zero nodes cannot be a successful import', async () => {
  const { store, url } = importSubject({ initial: { nodeCount: 0 } });
  assert.equal(await store.importSubscriptionLink(url), false);
});

test('inactive import does not replace a disconnected selection', async () => {
  let selections = 0;
  const { store, url } = importSubject({ initial: {}, select: () => ++selections });
  store.isConnected = false;
  store.profiles = [{ id: 'other', active: true }];
  assert.equal(await store.importSubscriptionLink(url), true);
  assert.equal(selections, 0);
  assert.equal(store.profiles.find(p => p.active).id, 'other');
});

test('a cleared website resets the saved option on retry', async () => {
  const { store, updates, url } = importSubject();
  await store.importSubscriptionLink(url);
  await store.importSubscriptionLink(url, undefined, {
    existingSubscriptionId: 'pending', websiteUrl: undefined,
  });
  assert.ok(updates[0].subscription.websiteUrl === '');
});

for (const stale of ['changed', 'deleted', 'completed', 'managed']) {
  test('stale retry blocks further writes in the same form: ' + stale, async () => {
    const { store, updates, additions, url } = importSubject({ stale });
    await store.importSubscriptionLink(url);
    assert.equal(await store.importSubscriptionLink(url), false);
    assert.equal(updates.length, 0);
    assert.match(store.importError, /已变化/);
    assert.equal(await store.importSubscriptionLink(url), false);
    assert.equal(updates.length, 0);
    assert.equal(additions.length, 1);
  });
}

test('even an explicit ID cannot cross a link or account query', async () => {
  const { store, updates, url } = importSubject();
  await store.importSubscriptionLink(url);
  const id = 'pending';
  assert.equal(await store.importSubscriptionLink(url + '?other', undefined, { existingSubscriptionId: id }), false);
  assert.equal(updates.length, 0);
  assert.match(store.importError, /已变化/);
  assert.equal(await store.importSubscriptionLink(url), true);
  assert.equal(updates[0].id, id);
});

test('cancel and explicit new do not update a previously failed entry', async () => {
  const { store, updates, url, reopen, additions } = importSubject();
  await store.importSubscriptionLink(url);
  reopen();
  await store.importSubscriptionLink(url);
  reopen();
  await store.importSubscriptionLink(url, undefined, { existingSubscriptionId: undefined });
  assert.equal(additions.length, 3);
  assert.equal(updates.length, 0);
});

test('a fresh link submission does not silently inherit a dismissed retry', async () => {
  const { store, updates, url, reopen } = importSubject({ sheet: false });
  await store.importSubscriptionLink(url);
  reopen();
  await store.importSubscriptionLink(url);
  assert.equal(updates.length, 0);
});

test('failed entries remain manageable after refresh but never become activation fallback', () => {
  const project = new Function('projectMobileProfile',
    'return (profRes, cfgRes) => ' + between('profRes.value.filter(', 'if (rulesReqSeq ==='),
  )(projection);
  const fallback = new Function(stripTypeScriptTypes(
    between('export function resolveFallbackActivatableProfileId(', 'export function isAutomaticPolicyGroupKind(')
      .replace('export function', 'function'),
  ) + '\nreturn resolveFallbackActivatableProfileId;')();
  const rows = project({ value: [{ id: 'failed', content: null,
    subscription: { lastError: 'failed', nodeCount: 0 } }] }, { value: {} });
  assert.equal(rows.length, 1);
  assert.equal(fallback(rows), null);
  assert.equal(fallback([{ id: 'pending', routingState: 'pending' }, { id: 'blocked', routingState: 'blocked' }]), null);
  assert.equal(fallback([{ id: 'ready', routingState: null, hasContent: true }]), 'ready');
  assert.equal(fallback([...rows, { id: 'ready' }]), 'ready');
});

test('link retry updates the pending subscription on its original route', async () => {
  const { store, updates, url } = importSubject({ sheet: false });
  await store.importSubscriptionLink(url);
  assert.equal(await store.retry(), true);
  assert.equal(updates.length, 1);
});

test('a rejected link never inherits another pending subscription ID', async () => {
  const { store, url, additions, updates } = importSubject();
  assert.equal(await store.importSubscriptionLink(url), false);
  assert.equal(await store.importSubscriptionLink(url + '/other'), false);
  assert.deepEqual(additions.map(input => input.url), [url, url + '/other']);
  assert.equal(updates.length, 0);
  assert.equal(await store.importSubscriptionLink(url), true);
  assert.equal(updates[0].id, 'pending');
});

test('retry distinguishes cleared form fields from options absent at other entry points', async () => {
  const changed = { userAgent: 'Custom', sendDeviceId: true };
  for (const [options, expected] of [
    [{ userAgent: undefined, websiteUrl: undefined }, { userAgent: null, websiteUrl: '' }],
    [{}, {}],
    [changed, changed],
  ]) {
    const { store, updates, url } = importSubject();
    assert.equal(await store.importSubscriptionLink(url), false);
    assert.equal(await store.importSubscriptionLink(url, 'Retry', options), true);
    assert.deepEqual(JSON.parse(JSON.stringify(updates)), [{
      id: 'pending', expectedRevision: 3, name: 'Retry',
      subscription: { url, enabled: true, updateIntervalSecs: 0, ...expected },
    }]);
    assert.equal(store.profiles[0].nodeCount, syncedOutbounds.length);
    assert.equal(await store.importSubscriptionLink(url), false);
    assert.equal(updates.length, 1);
  }
});

function setup({ kind = 'subscription', active = false, content = null, details = 'delayed', failure } = {}) {
  const config = {
    id: 'synthetic-profile', name: 'Synthetic', revision: 7, content,
    createdAtUnixMs: 1, updatedAtUnixMs: 2,
    ...(kind === 'subscription' ? { subscription: { nodeCount: 0, enabled: true, updateIntervalSecs: 0 } } : {}),
  };
  const calls = [];
  let resolveList;
  const pending = new Promise(resolve => { resolveList = resolve; });
  const Subject = new Function('getProxyConfig', 'updateProxyConfig', 'listProxyConfigs',
    'hasTauriBackend', 'projectMobileProfile', 'subscriptionUnconfirmed', 'mobileNav',
    stripTypeScriptTypes(`class Subject { ${methods} }`) + '\nreturn Subject;',
  )(
    async id => { calls.push(['get', id]); if (failure === 'read') throw Error('synthetic read failure'); return config; },
    async input => {
      calls.push(['update', input]);
      if (failure === 'write' || failure === 'conflict') throw Error('synthetic ' + failure);
      return [{ ...config, revision: 8, subscription: { ...config.subscription, updateIntervalSecs: input.subscription.updateIntervalSecs } }];
    },
    () => details === 'delayed' ? pending : details === 'failed'
      ? Promise.reject(new Error('synthetic detail failure')) : Promise.resolve([config]),
    () => true, projection, () => false, {},
  );
  const state = new Subject();
  Object.assign(state, {
    demoMode: false, liveSessionEpoch: 1, subscriptionsHydrated: false,
    subscriptionsInFlight: false, subscriptionReadSeq: 0,
    profiles: [{ id: config.id, name: config.name, kind, active, hasContent: content !== null }],
    toasts: [], showToast(message) { this.toasts.push(message); },
  });
  return { state, calls, finish: (extra = []) => resolveList([config, ...extra]) };
}

for (const details of ['delayed', 'failed', 'normal']) {
  for (const shape of [{ active: true, content: {} }, { active: false, content: null }]) {
    test(`subscription summary updates through canonical id: ${details}, active=${shape.active}`, async () => {
      const { state, calls, finish } = setup({ details, ...shape });
      const hydration = state.ensureSubscriptionsLoaded();
      if (details !== 'delayed') await hydration;
      assert.equal(await state.updateProfileAutoUpdate('synthetic-profile', 4), true);
      assert.deepEqual(calls, [['get', 'synthetic-profile'], ['update', {
        id: 'synthetic-profile', expectedRevision: 7, subscription: { updateIntervalSecs: 14400 },
      }]]);
      assert.ok(!state.toasts.includes('本地配置不支持自动更新'));
      finish();
      await hydration;
      assert.equal(state.profiles[0].autoUpdateHours, 4, 'late revision 7 list must not replace revision 8 saved interval');
      assert.equal(state.profiles[0].revision, 8);
    });
  }
  test(`local summary rejects auto update without service mutation: ${details}`, async () => {
    const { state, calls, finish } = setup({ details, kind: 'local' });
    const hydration = state.ensureSubscriptionsLoaded();
    if (details !== 'delayed') await hydration;
    assert.equal(await state.updateProfileAutoUpdate('synthetic-profile', 4), false);
    assert.deepEqual(calls, []);
    assert.deepEqual(state.toasts, ['本地配置不支持自动更新']);
    finish();
    await hydration;
  });
}

for (const failure of ['read', 'write', 'conflict']) {
  test(`auto update ${failure} failure never reports success or accepts a receipt`, async () => {
    const { state, calls } = setup({ details: 'normal', failure });
    await state.ensureSubscriptionsLoaded();
    const before = structuredClone(state.profiles);
    assert.equal(await state.updateProfileAutoUpdate('synthetic-profile', 4), false);
    assert.deepEqual(state.profiles, before);
    assert.equal(calls.filter(([name]) => name === 'get').length, 1);
    assert.equal(calls.filter(([name]) => name === 'update').length, failure === 'read' ? 0 : 1);
    assert.deepEqual(state.toasts, ['更新自动刷新间隔失败']);
  });
}

test('late list preserves newer receipt while hydrating other profiles', async () => {
  const { state, finish } = setup();
  // A second summary without a newer receipt is still hydrated by the same list.
  state.profiles.push({ id: 'other', name: 'Other', kind: 'subscription', active: false });
  const hydration = state.ensureSubscriptionsLoaded();
  state.acceptConfigReceipt({ id: 'synthetic-profile', name: 'Synthetic', revision: 9,
    subscription: { enabled: true, nodeCount: 0, updateIntervalSecs: 14400 } });
  state.acceptConfigReceipt({ id: 'synthetic-profile', name: 'Stale receipt', revision: 8,
    subscription: { enabled: true, nodeCount: 0, updateIntervalSecs: 0 } });
  finish([{ id: 'other', name: 'Updated other', revision: 3,
    subscription: { enabled: true, nodeCount: 0, updateIntervalSecs: 43200 } }]);
  await hydration;
  assert.equal(state.profiles.find(p => p.id === 'synthetic-profile').autoUpdateHours, 4);
  assert.equal(state.profiles.find(p => p.id === 'synthetic-profile').revision, 9);
  assert.equal(state.profiles.find(p => p.id === 'other').name, 'Updated other');
  assert.equal(state.profiles.find(p => p.id === 'other').autoUpdateHours, 12);
});
