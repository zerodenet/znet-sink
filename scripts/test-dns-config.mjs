import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { effectiveConfigDiff } from '../src/lib/services/config-diff.ts';
import { projectClientKernelFeatures } from '../src/lib/services/kernel-capabilities.ts';
import { dnsEndpointOptions, dnsRouteTargetOptions } from '../src/lib/services/dns-route-targets.ts';
import {
  DNS_DETOUR_ROUTE_FINAL,
  checkWireGuardDnsReachability,
  classifyDnsLimitations,
  collectDnsServerReferences,
  createDefaultDnsConfig,
  createRecommendedDnsConfig,
  describeDnsLimitation,
  extractEndpointDnsInjections,
  formatDnsLimitationsDiagnostic,
  parseDnsConfig,
  projectDnsSettings,
  readDnsSettings,
  recommendedDnsAddressFamily,
  removeDnsServerAtomically,
  setDnsMode,
  simulateDnsDispatch,
  validateDnsDraft,
} from '../src/lib/services/dns-config.ts';

const service = readFileSync('src/lib/services/dns-config.ts', 'utf8');
const panel = readFileSync('src/lib/components/settings/DnsSettingsPanel.svelte', 'utf8');
const selectContent = readFileSync('src/lib/components/ui/select/select-content.svelte', 'utf8');
const runtime = readFileSync('src-tauri/src/kernel/zero/runtime.rs', 'utf8');
const compose = readFileSync('src-tauri/src/configuration/compose.rs', 'utf8');
const parsing = readFileSync('src-tauri/src/kernel/zero/parsing.rs', 'utf8');
const guiCore = readFileSync('src-tauri/src/commands/gui_core.rs', 'utf8');
const tunPanel = readFileSync('src/lib/components/settings/TunSettingsPanel.svelte', 'utf8');
const recoveryActions = readFileSync('src/lib/components/core/ErrorRecoveryActions.svelte', 'utf8');
const configService = readFileSync('src/lib/services/config.ts', 'utf8');
const ruleOverlay = readFileSync('src-tauri/src/configuration/dns.rs', 'utf8');
const runtimeApply = readFileSync('src-tauri/src/configuration/runtime_apply.rs', 'utf8');

assert.match(service, /config: clone\(draft\.dns\)/);
assert.match(service, /export function setDnsMode\(/);
assert.match(service, /rule\.server === oldName \? name : rule\.server/);
assert.match(service, /guiValidateDnsConfig\(next\)/);
assert.match(service, /const result = await guiApplyDnsConfig\(next\)/);
assert.match(service, /answer\.exclude_domains = Array\.isArray\(answer\.exclude_domains\)/);
assert.match(service, /policy: \{ address_family: defaults\.addressFamily \?\? 'prefer_ipv4' \}/);
assert.match(service, /servers: \{ system: createDnsServer\('system'\) \}/);
assert.match(service, /default_server: 'system'/);
assert.match(service, /ipv6_cidr: previous\?\.ipv6_cidr/);
assert.match(service, /export function getDnsAddressFamilyPolicy\(dns: DnsConfig\)/);
assert.match(service, /export function setDnsAddressFamilyPolicy\(/);
assert.match(service, /field: 'policy\.address_family'/);
assert.match(service, /routeTargetTags\?: ReadonlySet<string>/);
assert.match(service, /detour !== DNS_DETOUR_ROUTE_FINAL/);
assert.match(service, /policy\.node_server/);
assert.match(service, /policy\.direct_server/);
assert.match(service, /policy\.fallback_servers/);
assert.match(service, /policy\.server_timeout_ms/);
assert.match(service, /节点解析服务器 .* 不能再通过 detour 转发/);
assert.match(service, /当前内核不支持 DoQ 经指定出口转发/);
assert.match(service, /dns_system_upstream_no_egress_binding/);
assert.match(service, /dns_ech_hostname_recovery_unavailable/);
assert.match(service, /dns_encrypted_client_queries_not_intercepted/);
assert.match(service, /reverse_mapping\.max_domains_per_address/);
assert.match(service, /context\.ruleSetTags && !context\.ruleSetTags\.has\(tag\)/);
assert.match(service, /tunDnsSystemAuto\.state === 'unsupported'/);
assert.match(service, /dnsFakeIpDualStack\.state === 'unsupported'/);
assert.match(service, /dnsRealReverseMapping\.state === 'unsupported'/);
assert.match(service, /ipv6_cidr: 'fd00::\/96'/);
assert.match(service, /ipv4Availability === 'available' && ipv6Availability === 'unavailable'/);
assert.match(service, /ipv4Availability === 'unavailable' && ipv6Availability === 'available'/);

for (const protocol of ['udp', 'doh', 'dot', 'doq', 'system']) {
  assert.ok(panel.includes(`value: '${protocol}'`), `DNS panel must expose ${protocol}`);
}
assert.match(panel, /域名分流/);
assert.match(panel, /data-testid="dns-source-policy-bar"/);
assert.match(panel, /dns_encrypted_client_queries_not_intercepted/);
assert.match(panel, /data-testid="dns-capability-notes"/);
assert.match(panel, /classifyDnsLimitations/);
assert.match(panel, /<SegmentedControl\.Root value=\{draft\.mode\}[\s\S]*?aria-label="DNS 基础模式"/);
assert.match(panel, /<SegmentedControl\.Item value=\{item\[0\]\}/);
assert.match(panel, /aria-label="DNS 应答地址族策略"/);
assert.match(panel, /aria-label="DNS 上游经由出站"/);
assert.match(panel, /跟随默认出站/);
assert.match(panel, /aria-label="节点解析服务器"/);
assert.match(panel, /aria-label="直连解析服务器"/);
assert.match(panel, /通用回退链/);
assert.match(panel, /单独超时/);
assert.match(panel, /getConfigProxyNodes/);
assert.match(panel, /getConfigPolicyGroups/);
const endpointOptions = dnsEndpointOptions([
  { tag: 'Starters', directions: { outbound: true }, protocol: { private_key: 'fixture' } },
  { tag: 'listen', directions: { inbound: true } },
  { tag: 'off', enabled: false }, { tag: 'direct' }, null, {},
]);
const picker = dnsRouteTargetOptions([{ tag: 'Starters', protocol: 'wireguard' }], [{ name: 'Proxy' }], endpointOptions);
assert.deepEqual(picker.map(({ tag }) => tag), ['direct', 'off', 'Starters', 'Proxy', 'block']);
assert.deepEqual(picker[2], { tag: 'Starters', label: '端点 · Starters' });
assert.match(picker[1].label, /已停用/);
assert.match(panel, /aria-label="真实地址映射"/);
assert.match(panel, /changeReverseMapping\('max_domains_per_address'/);
assert.match(panel, /getGuiTunStatus/);
assert.match(panel, /automaticAddressFamilyPolicy/);
for (const policy of ['prefer_ipv4', 'prefer_ipv6', 'ipv4_only', 'ipv6_only']) {
  assert.ok(panel.includes(`value: '${policy}'`), `DNS panel must expose ${policy}`);
}
assert.match(panel, /<Dialog\.Title>\{editingServerName \? '编辑 DNS 服务器' : '新增 DNS 服务器'\}<\/Dialog\.Title>/);
assert.match(panel, /<Dialog\.Title>编辑内核原生 DNS JSON<\/Dialog\.Title>/);
assert.match(panel, /应用到表单/);
assert.doesNotMatch(panel, /structuredClone/);
assert.match(panel, /function cloneDnsValue<T>\(value: T\): T/);
assert.match(panel, /function openAddDispatch\(\)/);
assert.match(panel, /function openEditDispatch\(index: number\)/);
assert.match(panel, /class="dispatch-dialog-form"/);
assert.match(panel, /function buildDispatchConditionFromForm\(\): Record<string, unknown>/);
assert.match(panel, /loadEffectiveRuleSetOptions/);
assert.match(panel, /aria-label="DNS 分流规则集"/);
assert.match(panel, /可选活动配置和客户端管理的已就绪规则集/);
assert.match(panel, /<SegmentedControl\.Root value=\{dispatchEditorMode\}[\s\S]*?aria-label="DNS 分流条件编辑方式"/);
assert.match(panel, /switchDispatchEditorMode\(value as 'form' \| 'json'\)/);
assert.match(panel, /<SegmentedControl\.Item value="form"/);
assert.match(panel, /<SegmentedControl\.Item value="json"/);
assert.match(panel, /const condition = \{ type: 'domain', values: \['example\.com'\] \}/);
assert.doesNotMatch(panel, /updateDispatchCondition/);
assert.match(panel, /dispatchConditionSummary\(rule\.condition\)/);
assert.doesNotMatch(panel, /<code>\{JSON\.stringify\(rule\.condition\)\}<\/code>/);
assert.match(panel, /draft\.dns\.answer\.ipv6_cidr/);
assert.match(panel, /最终有效配置/);
assert.match(panel, /高级选项/);
assert.doesNotMatch(panel, /class="config-lineage"/);
assert.match(panel, /guiInspectDnsEffectiveConfig/);
assert.match(panel, /ruleSetSignal\.onChanged/);
assert.match(service, /已不存在或未进入最终有效配置/);
assert.match(panel, /ErrorRecoveryActions/);
assert.match(panel, /\(draft\.dns\.answer\.exclude_domains \?\? \[\]\)\.join\('\\n'\)/);
assert.match(tunPanel, /inspectTunDnsHijackReadiness/);
assert.match(tunPanel, /features\?\.tunDualStack\.state === 'unsupported'/);
assert.match(recoveryActions, /store\.openSettings\('about'\)/);
assert.match(recoveryActions, /预览诊断导出/);
assert.doesNotMatch(recoveryActions, /guiExportDiagnostics/);
assert.match(guiCore, /pub fn gui_inspect_dns_effective_config/);
assert.match(guiCore, /dns_apply::apply/);
assert.match(configService, /ruleSetSignal\.markChanged\(\)/);
assert.match(compose, /json!\(tun\.dns_hijack\)/);
assert.match(runtime, /assert_eq!\(params\["dns_hijack"\], true\)/);
assert.match(parsing, /"original_ip", "originalIp"/);
assert.match(parsing, /"fake_ip_reverse_status", "fakeIpReverseStatus"/);
assert.match(parsing, /"connection_attempts"/);
assert.match(parsing, /"retired_addresses"/);
assert.match(ruleOverlay, /resolve_dns_detours\(config, &mut resolved\)\?/);
assert.match(ruleOverlay, /route_final_dns_detour/);
assert.match(ruleOverlay, /HashSet::from\(\["direct"\.to_owned\(\), "block"\.to_owned\(\)\]\)/);
assert.ok(selectContent.includes('max-h-[min(20rem,calc(100dvh-1rem),var(--bits-floating-available-height,20rem))]'));
assert.ok(selectContent.includes('min-h-0') && selectContent.includes('max-h-72'));
assert.doesNotMatch(selectContent, /--bits-select-/);
assert.ok(
  runtimeApply.includes('compose::build_runtime_config(') &&
    runtimeApply.includes('ApplyStatus::Succeeded'),
  'runtime apply must compose target config through the single deterministic generator',
);

const features = projectClientKernelFeatures({
  available: true,
  features: ['tun_dns_system_auto', 'dns_split_dispatch', 'dns_real_reverse_mapping'],
  buildFeatures: [],
  contracts: { capabilities: { minimumSupported: 1, current: 1 } },
});
assert.equal(features.tunDnsSystemAuto.state, 'supported');
assert.equal(features.dnsSplitDispatch.state, 'supported');
assert.equal(features.dnsFakeIpDualStack.state, 'unsupported');
assert.equal(features.dnsRealReverseMapping.state, 'supported');

const fullFeatures = projectClientKernelFeatures({
  available: true,
  features: [
    'tun_dns_system_auto',
    'dns_split_dispatch',
    'dns_fake_ip_dual_stack',
    'dns_real_reverse_mapping',
  ],
  buildFeatures: [],
  contracts: { capabilities: { minimumSupported: 1, current: 1 } },
});

assert.equal(recommendedDnsAddressFamily('available', 'unavailable'), 'ipv4_only');
assert.equal(recommendedDnsAddressFamily('unavailable', 'available'), 'ipv6_only');
assert.equal(recommendedDnsAddressFamily('available', 'available'), 'prefer_ipv4');
assert.equal(recommendedDnsAddressFamily('unknown', 'unknown'), 'prefer_ipv4');

const capableFakeIp = createDefaultDnsConfig('fake_ip', {
  features: fullFeatures,
  addressFamily: 'ipv4_only',
});
assert.deepEqual(capableFakeIp.answer, {
  type: 'fake_ip',
  cidr: '198.18.0.0/15',
  ipv6_cidr: 'fd00::/96',
  ttl_seconds: 86_400,
  exclude_domains: [],
});
assert.deepEqual(capableFakeIp.reverse_mapping, {
  max_entries: 1024,
  max_domains_per_address: 8,
  max_ttl_seconds: 300,
});
assert.equal(capableFakeIp.policy?.address_family, 'ipv4_only');

const legacyFakeIp = createDefaultDnsConfig('fake_ip');
assert.equal(legacyFakeIp.answer.type, 'fake_ip');
assert.equal(legacyFakeIp.answer.ipv6_cidr, undefined);
assert.equal(legacyFakeIp.reverse_mapping, undefined);

const recommendedDns = createRecommendedDnsConfig('real');
assert.equal(recommendedDns.default_server, 'cloudflare');
assert.deepEqual(Object.keys(recommendedDns.servers), [
  'cloudflare',
  'google',
  'cloudflare-bootstrap',
  'google-bootstrap',
  'alidns',
  '114dns',
]);
assert.equal(recommendedDns.servers.cloudflare.detour, DNS_DETOUR_ROUTE_FINAL);
assert.equal(recommendedDns.servers.google.detour, DNS_DETOUR_ROUTE_FINAL);
assert.deepEqual(recommendedDns.policy?.fallback_servers, ['google', 'alidns']);
assert.equal(recommendedDns.policy?.node_server, 'alidns');
assert.deepEqual(recommendedDns.policy?.node_fallback_servers, ['114dns']);
assert.equal(Object.values(recommendedDns.servers).some((server) => server.type === 'system'), false);
assert.equal(recommendedDns.servers['cloudflare-bootstrap'].detour, DNS_DETOUR_ROUTE_FINAL);
assert.equal(recommendedDns.servers['google-bootstrap'].detour, DNS_DETOUR_ROUTE_FINAL);
assert.deepEqual(recommendedDns.servers.alidns, {
  type: 'doh',
  host: 'dns.alidns.com',
  port: 443,
  path: '/dns-query',
  bootstrap: ['223.5.5.5', '223.6.6.6'],
});
assert.deepEqual(recommendedDns.servers['114dns'], {
  type: 'udp',
  host: '114.114.114.114',
  port: 53,
});
assert.equal(recommendedDns.servers.alidns.detour, undefined);
assert.equal(recommendedDns.servers['114dns'].detour, undefined);

const literalAliDns = {
  servers: {
    alidns: {
      type: 'doh', host: '223.5.5.5', port: 443,
      path: '/dns-query', server_name: 'dns.alidns.com',
    },
  },
  default_server: 'alidns',
  dispatch: [],
  cache: { max_entries: 1024 },
  answer: { type: 'fake_ip', cidr: '198.18.0.0/15', ttl_seconds: 86400, exclude_domains: [] },
  policy: { address_family: 'prefer_ipv4' },
};
const literalAliDraft = readDnsSettings({ dnsHijack: true, config: literalAliDns });
assert.deepEqual(JSON.parse(JSON.stringify(literalAliDraft.dns)), literalAliDns,
  'custom literal DoH must not be replaced with a template');
assert.equal(validateDnsDraft(literalAliDraft).some((issue) => issue.severity === 'error'), false);

const repeatedPrimaryFallback = readDnsSettings({
  dnsHijack: false,
  config: {
    ...recommendedDns,
    policy: { ...recommendedDns.policy, fallback_servers: ['cloudflare'] },
  },
}, false);
assert.equal(
  validateDnsDraft(repeatedPrimaryFallback)
    .some((issue) => issue.field === 'policy.fallback_servers' && issue.severity === 'error'),
  true,
  'the general fallback chain must not repeat the default DNS server',
);

const sourceWithCnameTarget = {
  dnsHijack: true,
  config: {
    ...capableFakeIp,
    dispatch: [{
      condition: { type: 'domain', values: ['open.bigmodel.cn'] },
      server: 'system',
    }],
  },
};
const loaded = readDnsSettings(sourceWithCnameTarget, false);
assert.equal(loaded.mode, 'fake_ip');
assert.equal(loaded.dnsHijack, true);
assert.deepEqual(loaded.dns.dispatch, sourceWithCnameTarget.config.dispatch);
assert.deepEqual(projectDnsSettings(sourceWithCnameTarget, loaded), sourceWithCnameTarget);
assert.deepEqual(parseDnsConfig(sourceWithCnameTarget.config), sourceWithCnameTarget.config);

const followRouteFinalDraft = readDnsSettings({
  dnsHijack: false,
  config: {
    ...capableFakeIp,
    servers: {
      ...capableFakeIp.servers,
      cloudflare: {
        type: 'doh',
        host: 'cloudflare-dns.com',
        port: 443,
        path: '/dns-query',
        bootstrap: ['1.1.1.1'],
        detour: DNS_DETOUR_ROUTE_FINAL,
      },
    },
  },
}, false);
assert.equal(
  validateDnsDraft(followRouteFinalDraft, { routeTargetTags: new Set(['Proxy']) })
    .some((issue) => issue.field === 'servers.cloudflare.detour'),
  false,
  'client-only route.final detour must not be reported as a stale concrete target',
);

const detourTargets = dnsRouteTargetOptions([
  { tag: 'wg-a', protocol: 'wireguard' },
  { tag: 'multi-peer', protocol: 'wireguard' },
  { tag: 'node-a', protocol: 'socks5' },
], [{ name: 'Proxy' }]);
const targetTags = new Set(detourTargets.map(target => target.tag));
assert.deepEqual([...targetTags].sort(), ['Proxy', 'block', 'direct', 'multi-peer', 'node-a', 'wg-a'].sort());
for (const detour of ['wg-a', 'multi-peer', 'node-a', 'Proxy', 'direct', 'block']) {
  const candidate = readDnsSettings({dnsHijack: false, config: {
    servers: {system: {type: 'system'}, private: {type: 'udp', host: '192.168.1.180', detour}},
    default_server: 'system', policy: {node_server: 'system'},
    dispatch: [{condition: {type: 'domain', values: ['office.internal.test']}, server: 'private'}],
  }});
  assert.equal(validateDnsDraft(candidate, {routeTargetTags: targetTags})
    .some(issue => issue.field === 'servers.private.detour'), false, detour);
  assert.equal(projectDnsSettings({dnsHijack: false, config: candidate.dns}, candidate)
    .config.servers.private.detour, detour);
  candidate.dns.servers.private.detour = 'removed-wireguard';
  assert.equal(validateDnsDraft(candidate, {routeTargetTags: targetTags})
    .some(issue => issue.field === 'servers.private.detour' && issue.severity === 'error'), true);
  assert.equal(validateDnsDraft(candidate)
    .some(issue => issue.field === 'servers.private.detour'), false, 'unavailable inventory is not evidence of deletion');
}

const realMode = setDnsMode(loaded, 'real', {
  features: fullFeatures,
  addressFamily: 'ipv4_only',
});
assert.equal(realMode.dns.answer.type, 'real');
assert.equal(realMode.dnsHijack, true);
assert.deepEqual(realMode.dns.dispatch, sourceWithCnameTarget.config.dispatch);

const restoredFakeIp = setDnsMode(realMode, 'fake_ip', {
  features: fullFeatures,
  addressFamily: 'ipv6_only',
});
assert.equal(restoredFakeIp.dns.answer.type, 'fake_ip');
assert.equal(restoredFakeIp.dns.answer.ipv6_cidr, 'fd00::/96');
assert.equal(restoredFakeIp.dns.policy?.address_family, 'ipv6_only');
assert.equal(restoredFakeIp.dnsHijack, true);

const diff = effectiveConfigDiff(
  { runtime: { dns: { enabled: false } } },
  { runtime: { dns: { enabled: true } } },
  [{ id: 'dns', label: '全局 DNS 覆盖', enabled: true, paths: ['runtime.dns'] }],
);
assert.deepEqual(diff, [{
  path: 'runtime.dns.enabled',
  source: '全局 DNS 覆盖',
  before: false,
  after: true,
}]);

const classified = classifyDnsLimitations([
  'dns_doq_detour_unsupported',
  'dns_system_upstream_no_egress_binding',
  'dns_ech_hostname_recovery_unavailable',
  'dns_encrypted_client_queries_not_intercepted',
  'dns_future_experimental_boundary',
]);
assert.equal(classified.all.length, 5);
assert.equal(classified.protocol[0].code, 'dns_doq_detour_unsupported');
assert.equal(classified.egress[0].code, 'dns_system_upstream_no_egress_binding');
assert.match(classified.egress[0].title, /系统解析器/);
assert.equal(classified.diagnostics[0].code, 'dns_ech_hostname_recovery_unavailable');
assert.equal(classified.takeover[0].code, 'dns_encrypted_client_queries_not_intercepted');
assert.equal(classified.other[0].known, false);
assert.equal(classified.other[0].code, 'dns_future_experimental_boundary');
assert.match(classified.other[0].title, /附加 DNS 能力边界/);
assert.match(formatDnsLimitationsDiagnostic(['dns_system_upstream_no_egress_binding']), /dns_system_upstream_no_egress_binding/);

// Ordinary UDP/DoH split dispatch must never be blocked by global DNS capability limitations
const udpSplitWithLimits = readDnsSettings({
  dnsHijack: false,
  config: {
    servers: {
      alidns: { type: 'doh', host: 'dns.alidns.com', port: 443, path: '/dns-query', bootstrap: ['223.5.5.5'] },
      office: { type: 'udp', host: '192.168.1.180', port: 53, detour: 'Starters' },
    },
    default_server: 'alidns',
    policy: { node_server: 'alidns' },
    dispatch: [{ condition: { type: 'domain', values: ['internal.test'] }, server: 'office' }],
  },
});
assert.equal(
  validateDnsDraft(udpSplitWithLimits, {
    routeTargetTags: new Set(['Starters', 'direct', 'block']),
    limitations: [
      'dns_doq_detour_unsupported',
      'dns_system_upstream_no_egress_binding',
      'dns_ech_hostname_recovery_unavailable',
      'dns_encrypted_client_queries_not_intercepted',
    ],
  }).some((issue) => issue.severity === 'error'),
  false,
  'non-DoQ split dispatch must not be blocked by global DNS capability limitations',
);

// DoQ + detour is blocked when limitation is declared, and permitted only when kernel explicitly drops it
const doqDetourDraft = readDnsSettings({
  dnsHijack: false,
  config: {
    servers: {
      alidns: { type: 'udp', host: '223.5.5.5', port: 53 },
      doqProxy: { type: 'doq', host: 'dns.quad9.net', port: 853, bootstrap: ['9.9.9.9'], detour: 'Starters' },
    },
    default_server: 'alidns',
    policy: { node_server: 'alidns' },
    dispatch: [],
  },
});
assert.equal(
  validateDnsDraft(doqDetourDraft, {
    routeTargetTags: new Set(['Starters']),
    limitations: ['dns_doq_detour_unsupported'],
  }).some((issue) => issue.field === 'servers.doqProxy.detour' && issue.severity === 'error'),
  true,
);
assert.equal(
  describeDnsLimitation('dns_doq_detour_unsupported').known,
  true,
);

// C3: Atomic server removal with reference listing, dry-run simulation, WireGuard reachability
const c3Dns = {
  servers: {
    alidns: { type: 'udp', host: '223.5.5.5', port: 53 },
    office: { type: 'udp', host: '192.168.1.180', port: 53, detour: 'Starters' },
  },
  default_server: 'alidns',
  dispatch: [{ condition: { type: 'domain', values: ['corp.internal'] }, server: 'office' }],
  answer: { type: 'real' },
  policy: {
    node_server: 'alidns',
    fallback_servers: ['office'],
    server_timeout_ms: { office: 3000 },
  },
};

const refs = collectDnsServerReferences(c3Dns, 'office');
assert.equal(refs.length, 3);
assert.ok(refs.some((r) => r.kind === 'dispatch'));
assert.ok(refs.some((r) => r.kind === 'fallback_servers'));
assert.ok(refs.some((r) => r.kind === 'server_timeout_ms'));

// Removing referenced server without replacement fails and keeps input immutable
assert.throws(() => removeDnsServerAtomically(c3Dns, 'office'));
assert.equal(Object.hasOwn(c3Dns.servers, 'office'), true);

// Atomic replacement updates dispatch, cleans duplicate fallback against default, and drops timeout
const afterRemove = removeDnsServerAtomically(c3Dns, 'office', 'alidns');
assert.equal(Object.hasOwn(afterRemove.servers, 'office'), false);
assert.equal(afterRemove.dispatch.length, 1);
assert.equal(afterRemove.dispatch[0].server, 'alidns');
assert.deepEqual(afterRemove.policy.fallback_servers, []);
assert.equal(afterRemove.policy.server_timeout_ms.office, undefined);

// Dry-run domain dispatch distinguishes internal (via Starters) vs external (alidns)
const internalDryRun = simulateDnsDispatch(c3Dns, 'git.corp.internal');
assert.equal(internalDryRun.kind, 'dry_run');
assert.equal(internalDryRun.serverName, 'office');
assert.equal(internalDryRun.egress, '经由 Starters');
const externalDryRun = simulateDnsDispatch(c3Dns, 'www.baidu.com');
assert.equal(externalDryRun.serverName, 'alidns');
assert.equal(externalDryRun.egress, '直接连接');

// Dry-run domain_exact matches exact hostname only, never subdomains
const exactDns = {
  ...c3Dns,
  dispatch: [
    { condition: { type: 'domain_exact', values: ['login.example.com'] }, server: 'office' },
  ],
};
assert.equal(simulateDnsDispatch(exactDns, 'login.example.com').serverName, 'office');
assert.equal(simulateDnsDispatch(exactDns, 'sub.login.example.com').serverName, 'alidns');

// WireGuard allowed_ips reachability check
const wgEndpoints = [
  {
    tag: 'Starters',
    enabled: true,
    directions: { inbound: false, outbound: true },
    protocol: { type: 'wireguard', peers: [{ allowed_ips: ['192.168.1.0/24'] }] },
    dns: { servers: ['192.168.1.180'], search_domains: ['corp.internal'], use_as_default: false },
  },
];
assert.equal(checkWireGuardDnsReachability(c3Dns.servers.office, wgEndpoints), null);
assert.match(
  checkWireGuardDnsReachability({ type: 'udp', host: '10.99.0.53', port: 53, detour: 'Starters' }, wgEndpoints),
  /不在 WireGuard 端点「Starters」的 allowed_ips/,
);
const injections = extractEndpointDnsInjections(wgEndpoints);
assert.equal(injections.length, 1);
assert.equal(injections[0].useAsDefault, false);

console.log('dns-config: ok');
