import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

test('mobile main policy: current host identity, explicit settings and closed diagnostics', async () => {
  const ua = await import('../src/lib/features/mobile-v2/helpers.ts');
  const version = readFileSync('src-tauri/Cargo.toml', 'utf8').match(/^version = "([^"]+)"/m)[1];
  const auto = '自动';
  const combo = 'ZNet-Sink/' + version + ' (Android; Clash.Meta; mihomo; sing-box)';
  // Copy-only: every automatic path collapses to the same short summary; no
  // cached identity, format, version or attempt order is exposed in the UI.
  const automaticCases = [
    ua.formatSubscriptionUserAgentLabel('', 'auto', combo),
    ua.formatSubscriptionUserAgentLabel('', 'auto', combo + ' private-marker'),
    ua.formatSubscriptionUserAgentLabel('', 'auto', 'Surge/5'),
    ua.formatSubscriptionUserAgentLabel('', 'auto', 'Clash.Meta'),
    ua.formatSubscriptionUserAgentLabel('', 'auto', 'private-marker'),
    ua.formatSubscriptionUserAgentLabel('', 'auto', 'Zero/0.0.3'),
    ua.formatSubscriptionUserAgentLabel('', 'clash-yaml', 'Surge/5'),
    ua.formatSubscriptionUserAgentLabel('', 'uri', 'Surge/5'),
  ];
  for (const blank of [undefined, null, '', '   ']) {
    automaticCases.push(ua.formatSubscriptionUserAgentLabel(blank));
  }
  for (const label of automaticCases) assert.equal(label, auto);
  assert.equal(ua.formatSubscriptionUserAgentLabel(' manual ', 'auto', 'Surge/5'), 'manual');
  assert.equal(ua.DEFAULT_SUBSCRIPTION_USER_AGENT_HINT, '自动选择适合此订阅的客户端标识。');
  assert.deepEqual(
    ua.SUBSCRIPTION_USER_AGENT_PRESETS.map((p) => [p.value, p.label, p.description]),
    [
      ['', '自动', ''],
      ['Clash.Meta', 'Clash Meta / Mihomo', 'Clash.Meta'],
      ['mihomo/1.19.28', 'Mihomo (1.19)', 'mihomo/1.19.28'],
      ['clash-verge/v2.2.3', 'Clash Verge', 'clash-verge/v2.2.3'],
      ['sing-box/1.11.0', 'sing-box', 'sing-box/1.11.0'],
      ['v2rayN/7.0', 'v2rayN', 'v2rayN/7.0'],
      ['Shadowrocket/2099', 'Shadowrocket', 'Shadowrocket/2099'],
      ['Surge/5', 'Surge', 'Surge/5'],
      ['Zero/0.0.3', 'Zero', 'Zero/0.0.3'],
    ],
  );
  // One short hint lives in the row; the auto option must not repeat it.
  assert.equal(ua.SUBSCRIPTION_USER_AGENT_PRESETS[0].description, '');
  assert.match(ua.DEFAULT_SUBSCRIPTION_USER_AGENT_HINT, /^自动选择适合此订阅的客户端标识。$/);
  assert.equal(ua.formatSubscriptionUserAgentLabel('Clash.Meta'), 'Clash Meta / Mihomo（Clash.Meta）');
  assert.equal(ua.formatSubscriptionUserAgentLabel('mihomo/1.19.28'), 'Mihomo (1.19)（mihomo/1.19.28）');
  assert.equal(ua.formatSubscriptionUserAgentLabel('Surge/5'), 'Surge（Surge/5）');
  assert.equal(ua.isSubscriptionUserAgentPreset('mihomo/1.19.28'), true);
  assert.equal(ua.isSubscriptionUserAgentPreset('Surge/5'), true);
  assert.equal(ua.formatSubscriptionUserAgentLabel('CustomClient/9.9'), 'CustomClient/9.9');
  assert.equal(ua.isSubscriptionUserAgentPreset('CustomClient/9.9'), false);
  const { mainDownloadLabel, subscriptionDetail } = await import('../src/lib/features/mobile-v2/subscription-detail.ts');
  assert.equal(mainDownloadLabel({ builtinAgent: 'zero_combo', attempts: 2,
    source: { parsedFormat: 'sing_box', base64Wrapped: false } }),
    '解析分支：sing-box（无 Base64），内置 UA：Zero 组合兼容，尝试 UA 数：2。');
  assert.equal(mainDownloadLabel({ attempts: 1 }, { parsedFormat: 'uri', base64Wrapped: false }),
    '已保存格式：节点 URI（无 Base64），尝试 UA 数：1。');
  assert.equal(mainDownloadLabel({ builtinAgent: 'zero', attempts: 1,
    source: { parsedFormat: 'zero_base64_json', base64Wrapped: true } }),
    '解析分支：Zero JSON（Base64），内置 UA：Zero，尝试 UA 数：1。');
  assert.equal(mainDownloadLabel({ builtinAgent: 'private-marker', attempts: 99,
    source: { parsedFormat: 'auto', base64Wrapped: false } }), undefined);
  assert.equal(subscriptionDetail('subscription_download', { source: 'main', kind: 'deadline' }, false),
    '主订阅下载：已到请求截止时间。');
  assert.equal(subscriptionDetail('subscription_download', { source: 'main', kind: 'private-marker' }, false), undefined);
  const ruleDetail = { source: 'rule', kind: 'rule_option', index: 5, category: 'rule_set', fields: 4 };
  assert.equal(subscriptionDetail('subscription_parse', ruleDetail, false),
    '主订阅第 5 条规则：规则选项不支持（规则集引用），字段数：4。');
  for (const [option, text] of [
    ['no_resolve', '禁用解析'], ['src', '源地址'], ['empty', '空选项'], ['other', '其他选项'],
  ]) {
    assert.equal(subscriptionDetail('subscription_parse', { ...ruleDetail, option }, false),
      '主订阅第 5 条规则：规则选项不支持（规则集引用），字段数：4，选项分类：' + text + '。');
  }
  assert.equal(subscriptionDetail('subscription_parse', { ...ruleDetail, option: 'private-marker' }, false),
    '主订阅第 5 条规则：规则选项不支持（规则集引用），字段数：4。');
  const logicDetail = { ...ruleDetail, kind: 'rule_kind', category: 'logical', fields: 6, condition: 'dst_port', path: [2, 2] };
  assert.equal(subscriptionDetail('subscription_parse', logicDetail, false),
    '主订阅第 5 条规则：规则类型或条件无法转换（逻辑组合），字段数：6，子类型：目标端口，子条件路径：2/2，层级：2。');
  assert.equal(subscriptionDetail('subscription_parse', { ...logicDetail, condition: 'private-marker', path: ['private', 0] }, false),
    '主订阅第 5 条规则：规则类型或条件无法转换（逻辑组合），字段数：6。');
  for (const [kind, text] of [
    ['invalid_value', '条目值无效'], ['unsupported_pattern', '条目模式不支持'],
  ]) {
    const detail = { source: 'rules', index: 1, total: 1,
      failure: { classical: { index: 1, kind, rule: 'ip_cidr', arguments: 0 } } };
    assert.equal(subscriptionDetail('subscription_parse', detail, true),
      '必要规则集（1/1）第 1 条：' + text + '（IP 网段）。');
    assert.equal(subscriptionDetail('subscription_parse', {
      ...detail, failure: { classical: { ...detail.failure.classical, kind: 'private-marker' } },
    }, true), undefined);
  }
});
