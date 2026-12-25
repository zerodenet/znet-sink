import { checkApply } from '../../src/lib/services/apply-outcome';
import builtinCatalog from '../fixtures/builtin-rule-sets.json';
import { mobileLocationProfiles, mobileLocationNodes, mobileLocationClientSnapshot } from './mobile-location';
import { nodeRecoverySnapshot, sharedProbeSnapshot } from './node-recovery';
// In-memory fixture only: the UI suite must never call Tauri, DNS or a kernel.
import type {
  AddSubscriptionInput,
  ApplyOutcome,
  BuiltinRuleSet,
  CreateProxyConfigInput,
  ImportProxyConfigInput,
  ProxyConfig,
  RemoveProxyConfigInput,
  RemoveProxyConfigOutcome,
  RuleSetUpdateSummary,
  SaveUserRuleSetInput,
  SyncAllOutcome,
  SyncProxyConfigOutcome,
  UpdateProxyConfigInput,
  UserRuleSet,
  UserRuleSetLibrary,
} from '../../src/lib/types/domain';
import type { CoreKernelInfo } from '../../src/lib/types/core';

const builtinRuleSets: BuiltinRuleSet[] = [
  { id: 'private', name: '私有网络地址', artifactSha256: 'a'.repeat(64), entryCount: 18, updatedAtUnixMs: 1, provenance: { repository: 'zerodenet/rules', revision: 'v1', license: 'MPL-2.0', sourceUrl: '', sourceSha256: 'a'.repeat(64), irSha256: 'a'.repeat(64) } },
  { id: 'cn-domain', name: '中国大陆域名', artifactSha256: 'b'.repeat(64), entryCount: 111868, updatedAtUnixMs: 1, provenance: { repository: 'zerodenet/rules', revision: 'v1', license: 'MPL-2.0', sourceUrl: '', sourceSha256: 'b'.repeat(64), irSha256: 'b'.repeat(64) } },
];
export const listBuiltinRuleSets = async (): Promise<BuiltinRuleSet[]> => {
  const params = new URLSearchParams(location.search);
  if (params.has('host-builtin-catalog')) return structuredClone(builtinCatalog);
  if (params.get('mode') === 'rule-read-failure') throw new Error('Rule inventory unavailable');
  if (params.has('many-rules')) {
    return Array.from({ length: 28 }, (_, i) => ({
      id: `builtin-${i + 1}`,
      name: `内置规则集 ${i + 1}`,
      artifactSha256: `${(i + 1).toString(16).padStart(2, '0')}`.repeat(32),
      entryCount: 100 + i * 25,
      updatedAtUnixMs: 1,
      provenance: {
        repository: 'zerodenet/rules',
        revision: 'v1',
        license: 'MPL-2.0',
        sourceUrl: '',
        sourceSha256: 'a'.repeat(64),
        irSha256: 'a'.repeat(64),
      },
    }));
  }
  return structuredClone(builtinRuleSets);
};
export const updateConfigRuleSet = async (configId: string, _tag: string): Promise<[ProxyConfig, ApplyOutcome | null]> => [await getProxyConfig(configId), null];
export const updateAllConfigRuleSets = async (_configId: string): Promise<[RuleSetUpdateSummary, ApplyOutcome | null]> => [{ total: 0, updated: 0, unchanged: 0, failed: 0, errors: [] }, null];
let fixtureUserRuleSets: UserRuleSet[] = [];
let fixtureUserRuleSetsRev = 1;
export const listUserRuleSets = async (): Promise<UserRuleSetLibrary> => ({
  revision: String(fixtureUserRuleSetsRev),
  ruleSets: structuredClone(fixtureUserRuleSets),
});
export const saveUserRuleSet = async (input: SaveUserRuleSetInput): Promise<UserRuleSetLibrary> => {
  const entryCount =
    input.source.kind === 'local'
      ? input.source.rulesText
          .split(/\r?\n/)
          .map((l) => l.trim())
          .filter((l) => l && !l.startsWith('#')).length
      : 12;
  const item: UserRuleSet = {
    tag: input.tag,
    name: input.name || input.tag,
    source: structuredClone(input.source),
    artifactSha256: 'c'.repeat(64),
    entryCount,
    lastUpdatedAtUnixMs: Date.now(),
    lastCheckedAtUnixMs: Date.now(),
    lastError: null,
  };
  const orig = input.originalTag ?? input.tag;
  const idx = fixtureUserRuleSets.findIndex((r) => r.tag === orig);
  if (idx >= 0) fixtureUserRuleSets[idx] = item;
  else fixtureUserRuleSets.push(item);
  fixtureUserRuleSetsRev += 1;
  return listUserRuleSets();
};
export const updateUserRuleSet = async (_tag: string): Promise<UserRuleSetLibrary> => listUserRuleSets();
export const deleteUserRuleSet = async (tag: string): Promise<UserRuleSetLibrary> => {
  fixtureUserRuleSets = fixtureUserRuleSets.filter((r) => r.tag !== tag);
  fixtureUserRuleSetsRev += 1;
  return listUserRuleSets();
};
export const getAppErrorMessage = (error: unknown, fallback: string) => (error as { message?: string })?.message ?? fallback;
export const getAppErrorInfo = (error: unknown, fallback: string) => ({ code: (error as { code?: string })?.code, message: getAppErrorMessage(error, fallback) });
export const handleAppError = (_error: unknown, _fallback: string) => {};
import { applyFixtureTun, getTunConfig, store } from './tun-state.svelte';
export { applyFixtureTun as applyTunSettings } from './tun-state.svelte';
const endpointConfig = () => ({ systemProxy: { localProxy: {
  host: '127.0.0.2', port: 8899,
} } });
let precedenceOverrides = {listener:false,dns:false,tun:false,urlTest:false,bypass:false,rules:false};
let menuUi: { uiMode: string; hiddenMenuKeys: string[]; endpointsMenuVisible?: boolean } = {
  uiMode: 'pro', hiddenMenuKeys: new URLSearchParams(location.search).has('menu-hidden') ? ['endpoints'] : [],
};
const dnsEndpointFixture = () => new URLSearchParams(location.search).has('dns-endpoints');
let fixtureDnsCustomized: boolean | null = null;
let fixtureProxyDnsPreference: import('../../src/lib/types/domain').ProxyDnsPreference | null = null;
const dnsSealedFixture = () => new URLSearchParams(location.search).has('dns-sealed');
const dnsRichShowcaseFixture = () => new URLSearchParams(location.search).has('dns-showcase');
export const getAppConfig = async () => {
  const params = new URLSearchParams(location.search);
  const panel = params.get('panel');
  if (panel === 'endpoints-shell' && dnsEndpointFixture()) return { userEndpoints: [{ tag: 'Starters', enabled: true, directions: { inbound: false, outbound: true }, dns: { servers: ['192.168.1.180'], use_as_default: false } }] };
  if (panel === 'dns') {
    const dnsCustomized = fixtureDnsCustomized ?? params.has('dns-customized');
    if (dnsRichShowcaseFixture()) {
      return {
        activeProxyConfigId: 'main',
        dnsCustomized,
        systemProxy: { tun: { dnsHijack: true } },
        userEndpoints: [
          { tag: 'Mac-home', enabled: true, directions: { inbound: true, outbound: true }, protocol: { type: 'wireguard' } },
          { tag: 'Starters', enabled: true, directions: { inbound: false, outbound: true }, protocol: { type: 'wireguard' } },
        ],
        dns: {
          servers: {
            cloudflare: { type: 'doh', host: '1.1.1.1', port: 443, path: '/dns-query', server_name: 'cloudflare-dns.com', detour: '$route_final' },
            alidns: { type: 'udp', host: '223.5.5.5', port: 53 },
            'office-dns': { type: 'udp', host: '192.168.1.180', port: 53, detour: 'Starters' },
          },
          default_server: 'cloudflare',
          answer: { type: 'fake_ip', cidr: '198.18.0.0/15', ipv6_cidr: 'fc00::/18' },
          policy: { node_server: 'alidns', fallback_servers: ['alidns'] },
          dispatch: [
            { condition: { type: 'domain', values: ['corp.internal', 'git.corp.internal'] }, server: 'office-dns' },
            { condition: { type: 'rule_set', tag: 'cn-domain' }, server: 'alidns' },
          ],
        },
      };
    }
    return { activeProxyConfigId: 'main', dnsCustomized, systemProxy: { tun: { dnsHijack: false } }, userEndpoints: dnsEndpointFixture() ? [
      { tag: 'Mac-home', enabled: true, directions: { inbound: true, outbound: true }, protocol: {type:'wireguard'} },
      { tag: 'Starters', enabled: true, directions: { inbound: false, outbound: true }, protocol: {type:'wireguard'} },
      { tag: 'Listen-only', enabled: true, directions: { inbound: true, outbound: false }, protocol: {type:'wireguard'} },
    ] : [], dns: {
      servers: { system: { type: 'system' }, 'wg-a-dns': {
        type: 'udp', host: '192.168.1.180', port: 53, detour: dnsEndpointFixture() ? undefined : 'wg-a',
      } }, default_server: 'system', answer: { type: 'real' },
      policy: { node_server: 'system' },
      dispatch: [{ condition: params.get('mode')?.startsWith('rule-')
        ? { type: 'rule_set', tag: 'dler-domestic' }
        : { type: 'domain', values: ['office.internal.test'] }, server: 'wg-a-dns' }],
    } };
  }
  if (panel === 'settings' && new URLSearchParams(location.search).get('mode') === 'precedence') {
    return { ...(await getTunConfig()), core: {cleanupProxyOnExit:true}, localProxy: {host:'127.0.0.1',port:7890,bypass:[]},
      overrides:precedenceOverrides, urlTest:{url:'https://client.test/204',toleranceMs:50},
      resolved:[
        {key:'listener',label:'代理入口',source:precedenceOverrides.listener?'客户端显式覆盖':'当前配置',value:precedenceOverrides.listener?'127.0.0.1:7890':'127.0.0.1:7891'},
        {key:'urlTest',label:'公共测速',source:'当前配置',value:'https://source.test/204；2 个策略组另有专用地址'},
        {key:'dns',label:'DNS',source:'当前配置',value:'保留配置中的 DNS 定义'},
        {key:'tun',label:'TUN 参数',source:'客户端缺省值',value:'10.0.85.1/24 · MTU 1500；启停由客户端控制'},
        {key:'bypass',label:'绕过规则',source:'当前配置',value:'保留配置中的绕过规则（含空列表）'},
        {key:'rules',label:'通用规则追加',source:'当前配置',value:'保留配置规则，不追加客户端通用规则'}
      ] };
  }
  if (panel === 'settings' || panel === 'logs') {
    const base = await getTunConfig();
    return {
      ...base,
      core: { ...base.core, urlTest: { url: 'http://www.gstatic.com/generate_204', toleranceMs: 50 } },
      startup: { ...base.startup, autoStart: true, autoConnect: true },
      ui: new URLSearchParams(location.search).get('mode') === 'endpoint-menu' ? structuredClone(menuUi) : { ...base.ui, uiMode: 'pro', hiddenMenuKeys: [] },
    };
  }
  if (panel === 'url-test') return { core: { urlTest: { url: 'http://www.gstatic.com/generate_204', toleranceMs: 50 } } };
  if (panel === 'runtime-network') return {runtime: {udpUpstreamIdleTimeoutSeconds: 30}};
  if (panel === 'endpoint') return endpointConfig();
  if (panel === 'desktop-guide') return { ...(await getTunConfig()), activeProxyConfigId, core:{kernel:'zero',executablePath:'/fixture/zero',networkProbeUrls:[],autoConnect:false}, ui:{uiMode:'lite',hiddenMenuKeys:[]},localProxy:{host:'127.0.0.1',port:7890,bypass:[]} };
  if (panel === 'kernel') return { core: { kernel: 'zero', executablePath: '/fixture/zero', networkProbeUrls: ['https://example.test'] } };
  return { ...(await getTunConfig()), activeProxyConfigId };
};
import { getFixtureKernelState } from './kernel-version';
export const getCoreConfigSnapshot = async (): Promise<CoreKernelInfo> => {
  const kernel = getFixtureKernelState();
  const fileName = kernel.executablePath.split(/[\\/]/).pop() ?? 'zero';
  return { kernel:'zero', executableExists:true, executablePath:kernel.executablePath, fileName, recommendedInstallDir:'/fixture', hasActiveConfig:true, warnings:[] };
};
export const getCoreProcessStatus = async () => ({ state:isDesktopGuideFixture() ? 'stopped' : 'running' });
import { capabilityFixture, healthFixture } from './kernel-capabilities';
const isCapabilitiesPanel = () => new URLSearchParams(location.search).get('panel') === 'capabilities';
export const getGuiCoreHealth = async () => isCapabilitiesPanel() ? healthFixture() : ({ engineVersion: getFixtureKernelState().runningVersion });
export const updateAppConfig = async (input?: unknown) => {
  if (new URLSearchParams(location.search).get('panel') === 'dns') {
    const patch = input as import('../../src/lib/types/app-config').AppConfigPatch;
    if (patch.dnsCustomized !== undefined) fixtureDnsCustomized = patch.dnsCustomized;
    window.dispatchEvent(new CustomEvent('fixture-save', { detail: patch }));
    return { ...await getAppConfig(), ...patch };
  }
  if (new URLSearchParams(location.search).get('mode') === 'endpoint-menu') {
    window.dispatchEvent(new CustomEvent('fixture-save', { detail: input }));
    await new Promise<void>(resolve => window.addEventListener('fixture-finish-menu-write', () => resolve(), { once: true }));
    menuUi = { ...menuUi, ...(input as { ui: typeof menuUi }).ui };
    const declared = new URLSearchParams(location.search).has('menu-declared');
    const visible = !menuUi.hiddenMenuKeys.includes('endpoints') && (menuUi.endpointsMenuVisible ?? declared);
    store.interactionSurface.navigation.set('endpoints', { key: 'endpoints', category: 'navigation', visible, operable: visible, readonly: !visible });
    return getAppConfig();
  }
  if (new URLSearchParams(location.search).get('mode') === 'precedence') {
    precedenceOverrides = {...precedenceOverrides,...(input as {overrides:typeof precedenceOverrides}).overrides};
    window.dispatchEvent(new CustomEvent('fixture-save',{detail:input}));
    return getAppConfig();
  }
  if (new URLSearchParams(location.search).get('panel') === 'tun') {
    const tunPatch = (input as { systemProxy?: { tun?: import('../../src/lib/types/app-config').AppTunConfigPatch } })?.systemProxy?.tun ?? {};
    return applyFixtureTun(tunPatch);
  }
  if (['endpoint', 'url-test'].includes(new URLSearchParams(location.search).get('panel') ?? '')) {
    window.dispatchEvent(new CustomEvent('fixture-save', { detail: input }));
    return input;
  }
  window.dispatchEvent(new Event('fixture-unexpected-config-write'));
  throw new Error('Install must not write app settings a second time');
};
export const guiExportDiagnostics = async () => ({ path: 'fixture' });
export const exportClientKernelSettings = async () => {};
export const importClientKernelSettings = async () => {};
export const restartCoreProcess = async () => { throw new Error('The UI fixture cannot restart a core'); };

export const getCorePolicies = async () => ({ groups: [] });
export const getRuntimePerformanceSnapshot = async () => ({ core: null });
export const getGuiStackStatus = async () => ({ key: 'stack', supported: true, enabled: true });

import { proxyConfigSignal } from '../../src/lib/services/proxy-config-signal.svelte';
let activeProxyConfigId: string | null = 'main';
const profiles: ProxyConfig[] = ['main', 'work'].map((id, i) => ({
  id,
  name: i ? '工作配置' : '日常网络配置',
  position: i,
  content: { route: { final: { type: 'outbound', outbound: 'proxy' } } },
  selections: {},
  ruleSets: [],
  revision: 1,
  createdAtUnixMs: 1,
  updatedAtUnixMs: 1,
  capabilities: { hasProxyNodes: true, hasProxyGroups: true, hasRouteRules: false, hasRuleSets: false, hasSelector: true, hasUrlTest: true, featureKeys: [] },
}));
const isDesktopGuideFixture = () => new URLSearchParams(location.search).get('panel') === 'desktop-guide';
if (isDesktopGuideFixture() && !new URLSearchParams(location.search).has('existing-profile')) {
  profiles.splice(0);
  activeProxyConfigId = null;
}
const buildCountProfiles = (count: number): ProxyConfig[] => {
  const now = Date.now();
  const base: ProxyConfig[] = [
    {
      id: 'main',
      name: '日常网络配置（超长名称用于验证两行截断与自适应卡片宽度不会撑爆整行容器布局测试）',
      position: 0,
      content: { route: { final: { type: 'route', outbound: 'proxy' } } },
      subscription: {
        url: 'https://sub.example.test/daily',
        enabled: true,
        updateIntervalSecs: 3600,
        format: 'auto',
        uploadBytes: 4 * 1024 ** 3,
        downloadBytes: 14.5 * 1024 ** 3,
        totalBytes: 80 * 1024 ** 3,
        expireAtUnixMs: now + 20 * 86400 * 1000,
        lastUpdatedAtUnixMs: now - 3600 * 1000,
      },
      selections: {},
      ruleSets: [],
      revision: 1,
      createdAtUnixMs: now - 86400 * 1000,
      updatedAtUnixMs: now - 3600 * 1000,
      capabilities: { hasProxyNodes: true, hasProxyGroups: true, hasRouteRules: false, hasRuleSets: false, hasSelector: true, hasUrlTest: true, featureKeys: [] },
    },
    {
      id: 'local-clean',
      name: '本地直连配置',
      position: 1,
      content: { route: { final: { type: 'direct' } } },
      selections: {},
      ruleSets: [],
      revision: 1,
      createdAtUnixMs: now - 86400 * 1000,
      updatedAtUnixMs: now - 7200 * 1000,
      capabilities: { hasProxyNodes: false, hasProxyGroups: false, hasRouteRules: false, hasRuleSets: false, hasSelector: false, hasUrlTest: false, featureKeys: [] },
    },
    {
      id: 'sub-expired',
      name: '已到期专线订阅',
      position: 2,
      content: { route: { final: { type: 'route', outbound: 'proxy' } } },
      subscription: {
        url: 'https://sub.example.test/expired',
        enabled: true,
        updateIntervalSecs: 86400,
        format: 'auto',
        uploadBytes: 1024 ** 3,
        downloadBytes: 79 * 1024 ** 3,
        totalBytes: 80 * 1024 ** 3,
        expireAtUnixMs: now - 3 * 86400 * 1000,
        lastUpdatedAtUnixMs: now - 4 * 86400 * 1000,
      },
      selections: {},
      ruleSets: [],
      revision: 1,
      createdAtUnixMs: now - 10 * 86400 * 1000,
      updatedAtUnixMs: now - 4 * 86400 * 1000,
      capabilities: { hasProxyNodes: true, hasProxyGroups: true, hasRouteRules: false, hasRuleSets: false, hasSelector: true, hasUrlTest: true, featureKeys: [] },
    },
    {
      id: 'sub-error',
      name: '更新失败订阅源',
      position: 3,
      content: { route: { final: { type: 'route', outbound: 'proxy' } } },
      subscription: {
        url: 'https://sub.example.test/broken',
        enabled: true,
        updateIntervalSecs: 3600,
        format: 'auto',
        lastUpdatedAtUnixMs: now - 6 * 3600 * 1000,
        lastError: '订阅拉取超时（HTTP 504），已保留上一份可用配置',
      },
      selections: {},
      ruleSets: [],
      revision: 1,
      createdAtUnixMs: now - 5 * 86400 * 1000,
      updatedAtUnixMs: now - 6 * 3600 * 1000,
      capabilities: { hasProxyNodes: true, hasProxyGroups: true, hasRouteRules: false, hasRuleSets: false, hasSelector: true, hasUrlTest: true, featureKeys: [] },
    },
    {
      id: 'sub-pending',
      name: '待拉取新订阅',
      position: 4,
      content: null,
      subscription: {
        url: 'https://sub.example.test/pending',
        enabled: true,
        updateIntervalSecs: 3600,
        format: 'auto',
      },
      selections: {},
      ruleSets: [],
      revision: 1,
      createdAtUnixMs: now - 600 * 1000,
      updatedAtUnixMs: now - 600 * 1000,
      capabilities: { hasProxyNodes: false, hasProxyGroups: false, hasRouteRules: false, hasRuleSets: false, hasSelector: false, hasUrlTest: false, featureKeys: [] },
    },
  ];
  const result = base.slice(0, Math.min(count, base.length));
  for (let i = result.length; i < count; i += 1) {
    result.push({
      id: `extra-${i + 1}`,
      name: i % 3 === 0 ? `办公专线节点配置 #${i + 1}` : `本地工作配置 #${i + 1}`,
      position: i,
      content: { route: { final: { type: 'direct' } } },
      subscription:
        i % 3 === 0
          ? {
              url: `https://sub.example.test/extra-${i + 1}`,
              enabled: true,
              updateIntervalSecs: 3600,
              format: 'auto',
              uploadBytes: 1024 ** 3,
              downloadBytes: 5 * 1024 ** 3,
              totalBytes: 50 * 1024 ** 3,
              lastUpdatedAtUnixMs: now - i * 3600 * 1000,
            }
          : null,
      selections: {},
      ruleSets: [],
      revision: 1,
      createdAtUnixMs: now - i * 86400 * 1000,
      updatedAtUnixMs: now - i * 3600 * 1000,
      capabilities: { hasProxyNodes: true, hasProxyGroups: false, hasRouteRules: false, hasRuleSets: false, hasSelector: false, hasUrlTest: false, featureKeys: [] },
    });
  }
  return result;
};
export const listProxyConfigs = async (): Promise<ProxyConfig[]> => {
  void proxyConfigSignal.revision;
  const params = new URLSearchParams(location.search);
  if (params.get('fixture') === 'mobile-location') return mobileLocationProfiles();
  const countParam = Number(params.get('profile-count'));
  if (Number.isInteger(countParam) && countParam > 0) {
    return buildCountProfiles(countParam);
  }
  return structuredClone(profiles);
};
export const getProxyConfig = async (id: string): Promise<ProxyConfig> => {
  const params = new URLSearchParams(location.search);
  const profile = structuredClone(profiles.find((profile) => profile.id === id) ?? profiles[0]);
  if (dnsEndpointFixture() || dnsRichShowcaseFixture()) {
    profile.name = params.has('dns-long-name')
      ? 'ZBoard 亚洲高速专线订阅（超长名称防挤压验证）'
      : dnsRichShowcaseFixture() ? 'ZBoard 订阅' : 'dog-sub';
    profile.dnsPreference = fixtureProxyDnsPreference ?? (params.get('dns-pref') as import('../../src/lib/types/domain').ProxyDnsPreference | null) ?? 'auto';
    profile.content = {runtime:{dns:{servers:{alidns:{type:'udp',host:'223.5.5.5',port:53}},default_server:'alidns',answer:{type:'real'}}}};
  }
  if (dnsSealedFixture()) {
    profile.name = 'ZBoard 托管订阅';
    profile.dnsPreference = fixtureProxyDnsPreference ?? (params.get('dns-pref') as import('../../src/lib/types/domain').ProxyDnsPreference | null) ?? 'auto';
    profile.content = null;
    profile.managedSource = {
      pluginId: 'org.zerodenet.connect.zboard',
      providerId: 'zboard',
      remoteSubscriptionId: 'sub-001',
      sourceName: 'ZBoard Connect',
      sealed: true,
    };
    profile.capabilities = {
      ...profile.capabilities,
      featureKeys: ['dns'],
    };
  }
  if (params.get('mode') === 'client-dns-rules') {
    profile.ruleSets = [
      {tag:'gui-common-domestic',name:'中国大陆域名',source:{kind:'builtin',id:'cn-domain'},readOnly:true},
      {tag:'gui-common-office',name:'办公域名',source:{kind:'local'},readOnly:false},
      {tag:'subscription-media',name:'订阅媒体',source:{kind:'remote',url:'https://example.test/media',format:'zrs'},readOnly:true},
    ];
  }
  if (params.has('rich-rules')) {
    const now = Date.now();
    profile.name = 'dog-sub';
    profile.ruleSets = [
      {
        tag: 'sub-geosite-ai',
        name: 'AI 服务域名',
        source: { kind: 'remote', url: 'https://rules.example.test/ai.zrs', format: 'zrs' },
        artifactSha256: '1a2b3c4d5e6f'.padEnd(64, '0'),
        entryCount: 412,
        lastUpdatedAtUnixMs: now - 3600 * 1000,
        readOnly: true,
      },
      {
        tag: 'sub-media-broken',
        name: '流媒体远端集',
        source: { kind: 'remote', url: 'https://rules.example.test/media.zrs', format: 'zrs' },
        artifactSha256: '9f8e7d6c5b4a'.padEnd(64, '0'),
        entryCount: 1280,
        lastUpdatedAtUnixMs: now - 86400 * 1000,
        lastError: '远端下载 502 Bad Gateway',
        readOnly: true,
      },
      {
        tag: 'sub-pending-cdn',
        name: '待下载 CDN 列表',
        source: { kind: 'remote', url: 'https://rules.example.test/cdn.zrs', format: 'zrs' },
        readOnly: true,
      },
      {
        tag: 'office-local',
        name: '公司内网域名',
        source: { kind: 'local' },
        artifactSha256: 'abcdef123456'.padEnd(64, '0'),
        entryCount: 16,
        lastUpdatedAtUnixMs: now - 1800 * 1000,
        readOnly: false,
      },
    ];
    profile.content = {
      route: {
        rules: [
          { condition: { type: 'rule_set', tag: 'sub-geosite-ai' }, action: { type: 'route', outbound: 'proxy' } },
          {
            condition: {
              type: 'all',
              conditions: [
                { type: 'rule_set', tag: 'sub-geosite-ai' },
                { type: 'rule_set', tag: 'office-local' },
              ],
            },
            action: { type: 'route', outbound: 'Starters' },
          },
          { condition: { type: 'rule_set', tag: 'cn-domain' }, action: { type: 'direct' } },
        ],
        final: { type: 'route', outbound: 'proxy' },
      },
      runtime: {
        dns: {
          servers: { alidns: { type: 'udp', host: '223.5.5.5', port: 53 } },
          default_server: 'alidns',
          dispatch: [
            { condition: { type: 'rule_set', tag: 'sub-geosite-ai' }, server: 'alidns' },
            { condition: { type: 'rule_set', tag: 'cn-domain' }, server: 'alidns' },
            { condition: { type: 'rule_set', tag: 'sub-media-broken' }, server: 'alidns' },
          ],
        },
      },
    };
  }
  if (params.has('builtin-alias')) {
    profile.ruleSets = [{
      tag: 'private-alias', name: 'Private alias',
      source: { kind: 'builtin', id: builtinCatalog[0].id }, readOnly: true,
    }, {
      tag: 'private-second', name: 'Second alias',
      source: { kind: 'builtin', id: builtinCatalog[0].id }, readOnly: true,
    }];
    profile.content = {
      route: { rules: [{ condition: { type: 'all', conditions: [
        { type: 'rule_set', tag: 'private-alias' }, { type: 'rule_set', tag: 'private-second' },
      ] }, action: { type: 'direct' } }] },
      runtime: { dns: { dispatch: [{ condition: { type: 'rule_set', tag: 'private-alias' }, server: 'alidns' }] } },
    };
  }
  return profile;
};
export const setActiveProxyConfig = async (id: string | null): Promise<ApplyOutcome> => {
  if (new URLSearchParams(location.search).get('mode') === 'source-failure') {
    throw new Error('切换配置失败');
  }
  activeProxyConfigId = id;
  proxyConfigSignal.markChanged(true);
  return { status: 'succeeded', trigger: 'switch-config', profileId: id };
};
export const createProxyConfig = async (input: CreateProxyConfigInput): Promise<[ProxyConfig, ApplyOutcome | null]> => {
  const created: ProxyConfig = {
    id: `cfg-${profiles.length + 1}`,
    name: input.name,
    position: profiles.length,
    content: input.content,
    selections: {},
    ruleSets: [],
    revision: 1,
    createdAtUnixMs: Date.now(),
    updatedAtUnixMs: Date.now(),
    capabilities: { hasProxyNodes: false, hasProxyGroups: false, hasRouteRules: false, hasRuleSets: false, hasSelector: false, hasUrlTest: false, featureKeys: [] },
  };
  profiles.push(created);
  proxyConfigSignal.markChanged(Boolean(input.activate));
  return [structuredClone(created), null];
};
export const importProxyConfig = async (input: ImportProxyConfigInput): Promise<[ProxyConfig, ApplyOutcome | null]> =>
  createProxyConfig({ name: input.name, content: {}, activate: input.activate });
export const updateProxyConfig = async (input: UpdateProxyConfigInput): Promise<[ProxyConfig, ApplyOutcome | null]> => {
  const existing = profiles.find((p) => p.id === input.id) ?? profiles[0];
  if (input.name) existing.name = input.name;
  if (input.content !== undefined) existing.content = input.content;
  existing.revision += 1;
  proxyConfigSignal.markChanged(existing.id === activeProxyConfigId);
  return [structuredClone(existing), null];
};
export const removeProxyConfig = async (input: RemoveProxyConfigInput): Promise<RemoveProxyConfigOutcome> => {
  const idx = profiles.findIndex((p) => p.id === input.id);
  if (idx >= 0) profiles.splice(idx, 1);
  const wasActive = activeProxyConfigId === input.id;
  if (wasActive) activeProxyConfigId = input.replacementId ?? null;
  proxyConfigSignal.markChanged(wasActive);
  return { removedId: input.id, wasActive, nextActiveId: activeProxyConfigId, stoppedRuntime: wasActive && !activeProxyConfigId };
};
export const addSubscriptionConfig = async (input: AddSubscriptionInput): Promise<SyncProxyConfigOutcome> => {
  const [created] = await createProxyConfig({ name: input.name, content: {}, activate: input.activate });
  created.subscription = { url: input.url, enabled: input.enabled ?? true, updateIntervalSecs: input.updateIntervalSecs ?? 3600, format: 'auto' };
  return { config: created, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
};
export const syncSubscriptionConfig = async (id: string): Promise<SyncProxyConfigOutcome> => {
  const mode = new URLSearchParams(location.search).get('mode');
  if (mode === 'sync-rejected') {
    checkApply({ status: 'failed', trigger: 'subscription-updated', message: 'Receive: Io (Component, Unknown)' });
  }
  if (mode === 'sync-rollback-failed') {
    checkApply({
      status: 'failed',
      trigger: 'subscription-updated',
      message: 'inbound bind conflict; proxy rollback failed',
      stage: 'rollback',
      runtimeRollbackStatus: 'failed',
      retryable: false,
      localRolledBack: true,
    });
  }
  return { config: await getProxyConfig(id), contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
};
export const syncAllSubscriptionConfigs = async (): Promise<SyncAllOutcome> => ({
  total: 0,
  succeeded: 0,
  failed: 0,
  errors: [],
});
export const detachSubscriptionConfig = async (id: string): Promise<ProxyConfig> => {
  const cfg = await getProxyConfig(id);
  cfg.subscription = null;
  return cfg;
};
export const getConfigTargetCatalog = async (configId?: string | null) => {
  const app = await getAppConfig();
  const nodes = await getConfigProxyNodes().catch(() => null);
  const groups = await getConfigPolicyGroups().catch(() => null);
  if (nodes === null && groups === null) throw new Error('Target catalog unavailable');
  const targets: import('../../src/lib/types/domain').RouteTargetOption[] = [
    { kind: 'direct', tag: 'direct', label: '直连 (direct)', targetType: 'builtin', source: 'builtin', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available' },
    { kind: 'reject', tag: 'reject', label: '拒绝 (reject)', targetType: 'builtin', source: 'builtin', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available' },
  ];
  for (const ep of (app as { userEndpoints?: Array<Record<string, unknown>> }).userEndpoints ?? []) {
    const tag = typeof ep.tag === 'string' ? ep.tag : '';
    if (!tag) continue;
    const dirs = (ep.directions as { inbound?: boolean; outbound?: boolean } | undefined) ?? { inbound: false, outbound: true };
    const enabled = ep.enabled !== false;
    const inboundOnly = dirs.outbound === false;
    targets.push({
      kind: 'route',
      tag,
      label: `端点 · ${tag}${!enabled ? '（已停用）' : inboundOnly ? '（仅入站）' : ''}`,
      targetType: 'endpoint',
      source: 'local_endpoint',
      protocol: 'wireguard',
      enabled,
      directions: { inbound: Boolean(dirs.inbound), outbound: dirs.outbound !== false },
      outboundUsable: enabled && !inboundOnly,
      inboundUsable: enabled && Boolean(dirs.inbound),
      availability: !enabled ? 'disabled' : inboundOnly ? 'inbound_only' : 'available',
    });
  }
  for (const g of groups ?? []) {
    targets.push({ kind: 'route', tag: g.name, label: `策略组 · ${g.name}`, targetType: 'group', source: 'proxy_config', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available' });
  }
  for (const n of nodes ?? []) {
    if (n.tag === 'direct' || n.tag === 'block') continue;
    targets.push({ kind: 'route', tag: n.tag, label: `出站 · ${n.tag} (${n.protocol})`, targetType: 'outbound', source: 'proxy_config', protocol: n.protocol, enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available' });
  }
  return { configId: configId ?? activeProxyConfigId, configName: 'fixture', targets, conflicts: [] };
};
export const inspectEndpointImpact = async (tag: string) => ({ tag, references: [] });
export const saveProxyConfigDns = async (input: {
  configId: string;
  expectedRevision: number;
  dns: unknown | null;
  dnsPreference?: import('../../src/lib/types/domain').ProxyDnsPreference;
}) => {
  window.dispatchEvent(new CustomEvent('fixture-save', { detail: { proxyDnsSave: input } }));
  if (input.dnsPreference) fixtureProxyDnsPreference = input.dnsPreference;
  const cfg = await getProxyConfig(input.configId);
  const content = (cfg.content ?? {}) as Record<string, unknown>;
  const runtime = ((content.runtime ?? {}) as Record<string, unknown>);
  if (input.dns === null) {
    delete runtime.dns;
  } else {
    runtime.dns = input.dns;
  }
  content.runtime = runtime;
  cfg.content = content;
  cfg.dnsPreference = input.dnsPreference ?? cfg.dnsPreference ?? 'auto';
  cfg.revision = input.expectedRevision + 1;
  return [cfg, { status: 'succeeded', trigger: 'config-edited', profileId: cfg.id }];
};
export const setProxyConfigDnsPreference = async (input: {
  configId: string;
  expectedRevision: number;
  preference: import('../../src/lib/types/domain').ProxyDnsPreference;
}) => {
  window.dispatchEvent(new CustomEvent('fixture-save', { detail: { proxyDnsPreference: input } }));
  fixtureProxyDnsPreference = input.preference;
  const cfg = await getProxyConfig(input.configId);
  cfg.dnsPreference = input.preference;
  cfg.revision = input.expectedRevision + 1;
  return [cfg, { status: 'succeeded', trigger: 'config-edited', profileId: cfg.id }];
};

export const guiLogPaths = async () => ({ logFile: '/fixture/logs/gui.log.jsonl', coreLogFile: '/fixture/logs/core.log.jsonl', logsDir: '/fixture/logs', dataDir: '/fixture' });
export const appendLog = async (_input: unknown) => {};
import type { LogEntry, LogQuery } from '../../src/lib/types/logs';
let logFixture: LogEntry[] | undefined;
const makeLogs = (): LogEntry[] => Array.from({length:5000},(_,i)=>({id:i+1,occurredAtUnixMs:1788697000000+i*10,source:i%3?'core':'app',level:i%10?'info':'error',message:`日志 ${i+1} session finished`,fields:{session_id:i+1,stage:'relay',context:{detail:'示例日志字段'.repeat(80)},bytes_up:500,bytes_down:12000}}));
const designLogs = (): LogEntry[] => [
  { id: 1, source: 'app', level: 'info', message: '系统代理已开启', fields: { host: '127.0.0.1', port: 7890 } },
  { id: 2, source: 'core', level: 'info', message: 'session accepted', fields: { target: 'Domain("chatgpt.com")', port: 443, outbound_tag: '日本 IX [0x01] [Lite]', session_id: 92 } },
  { id: 3, source: 'core', level: 'info', message: 'session finished', fields: { target: 'Domain("api.github.com")', port: 443, outbound_tag: 'direct', duration_ms: 2339, bytes_up: 966, bytes_down: 987386 } },
  { id: 4, source: 'plugin', level: 'info', message: 'Connect 手动同步完成', fields: { pluginId: 'org.zerodenet.connect.znet-sink', componentId: 'subscription', action: 'syncNow' } },
  { id: 5, source: 'core', level: 'warn', message: 'session failed', fields: { target: 'Domain("rank.similarweb.com")', port: 443, outbound_tag: '日本 SS [01] [Lite]', error: '远程主机关闭了连接', session_id: 93 } },
  { id: 6, source: 'app', level: 'error', message: '订阅更新失败：请求超时，请检查网络后重试', fields: { operation: 'subscription.sync', code: 'transport' } },
  { id: 7, source: 'app', level: 'debug', message: '内核 IPC 原始请求（query.policies）', fields: { request_id: 123 } },
  { id: 8, source: 'core', level: 'debug', message: '内核 IPC 原始响应（query.policies）', fields: { request_id: 123 } },
  { id: 9, source: 'core', level: 'info', message: 'session finished', fields: { target: 'Domain("vending.test.starmerx.com")', port: 443, outbound_tag: 'company', duration_ms: 120 } },
  { id: 10, source: 'core', level: 'warn', message: 'tcp receive buffer full, rejecting segment', fields: { network: 'tcp' } },
  { id: 11, source: 'plugin', level: 'warn', message: '同步暂未完成，稍后重试', fields: { pluginId: 'org.zerodenet.connect.znet-sink', componentId: 'very-long-component-name-for-layout-verification', action: 'Subscription.MetadataUpdate' } },
  { id: 12, source: 'app', level: 'info', message: '配置已应用' },
].map((entry) => ({...entry, occurredAtUnixMs: 1791509837208 + entry.id * 1000})) as LogEntry[];
export const getLogs = async (query: LogQuery = {}) => {
  window.dispatchEvent(new CustomEvent('fixture-log-query', {detail:query}));
  logFixture ??= new URLSearchParams(location.search).has("log-design") ? designLogs() : makeLogs();
  const matching=logFixture.filter(e=>(!query.source||e.source===query.source)&&(!query.level||e.level===query.level));
  const items=matching.filter(e=>e.id<(query.beforeId??Infinity)).slice(-(query.limit??400));
  return structuredClone({items,hasMore:!!items.length&&items[0].id>matching[0].id,oldestAvailableId:matching[0]?.id});
};
export const clearLogs = async () => { logFixture = []; };
window.addEventListener('fixture-append-log', () => {
  logFixture ??= makeLogs();
  const id = (logFixture.at(-1)?.id ?? 0) + 1;
  logFixture.push({ id, occurredAtUnixMs: Date.now(), source: 'app', level: 'info', message: `新日志 ${id}`, fields: {stage:'new'} });
});
export const getEffectiveRuleSetOptions = async () => {
  if (new URLSearchParams(location.search).get('mode') === 'rule-read-failure') throw new Error('Rule inventory unavailable');
  if (new URLSearchParams(location.search).get('mode') === 'client-dns-rules') return [
    { tag: 'gui-common-domestic', name: '中国大陆域名', source: 'builtin' },
    { tag: 'gui-common-office', name: '办公域名', source: 'local' },
    { tag: 'subscription-media', name: '订阅媒体', source: 'subscription' },
  ];
  return [];
};
export const getConfigPolicyGroups = async () => {
  const params = new URLSearchParams(location.search);
  if (params.has('failed-groups')) throw new Error('Groups unavailable');
  if (dnsEndpointFixture()) return Array.from({length:17}, (_, i) => ({ name: 'Policy-' + i, kind: 'selector', outbounds: [], available: true }));
  return params.get('panel') === 'dns' ? [{ name: 'Proxy', kind: 'selector', outbounds: [], available: true }] : [];
};
export const getConfigProxyNodes = async () => {
  const params = new URLSearchParams(location.search);
  if (params.get('panel') !== 'dns' || params.get('mode') === 'missing-target') return [];
  if (params.get('mode') === 'target-read-failure') throw new Error('Cannot read active config');
  if (dnsEndpointFixture()) return [
    ...Array.from({length:102}, (_,i) => ({tag:'节点-' + i,protocol:'socks5'})),
    {tag:'direct',protocol:'direct'}, {tag:'block',protocol:'block'},
    {tag:'Mac-home',protocol:'wireguard'}, {tag:'Starters',protocol:'wireguard'},
  ];
  return [{ tag: 'wg-a', protocol: 'wireguard', udp: true }, { tag: 'node-a', protocol: 'socks5' }];
};
export const guiInspectDnsEffectiveConfig = async (input?: {
  config?: unknown;
  dnsHijack?: boolean;
  configId?: string | null;
  scope?: 'proxy' | 'client';
  dnsCustomized?: boolean;
  dnsPreference?: import('../../src/lib/types/domain').ProxyDnsPreference;
}) => {
  const app = await getAppConfig();
  const profile = await getProxyConfig(input?.configId ?? 'main');
  const profileDns = (profile.content as { runtime?: { dns?: unknown } } | null)?.runtime?.dns ?? null;
  const pref = input?.dnsPreference ?? profile.dnsPreference ?? 'auto';
  const customized = input?.dnsCustomized ?? Boolean((app as { dnsCustomized?: boolean }).dnsCustomized);
  const hasProfileDns = profileDns != null || Boolean(profile.capabilities?.featureKeys?.includes('dns'));
  let effectiveDnsSource: 'client-override' | 'profile-override' | 'client-default' = 'client-default';
  if (pref === 'use-client') {
    effectiveDnsSource = customized ? 'client-override' : 'client-default';
  } else if (pref === 'use-profile' && hasProfileDns) {
    effectiveDnsSource = 'profile-override';
  } else if (customized) {
    effectiveDnsSource = 'client-override';
  } else if (hasProfileDns) {
    effectiveDnsSource = 'profile-override';
  }
  const effectiveDnsSourceLabel =
    effectiveDnsSource === 'client-override'
      ? '客户端 DNS'
      : effectiveDnsSource === 'profile-override'
        ? '订阅 DNS'
        : '客户端默认';
  const chosenDns = effectiveDnsSource === 'profile-override' ? (profileDns ?? input?.config) : (input?.config ?? (app as { dns?: unknown }).dns);
  return {
    available: true,
    activeProfileId: profile.id,
    activeProfileName: profile.name,
    effectiveDnsSource,
    effectiveDnsSourceLabel,
    clientDnsCustomized: customized,
    profileDnsPreference: pref,
    profileHasOwnDns: hasProfileDns,
    baseConfig: {
      inbounds: [{ type: 'mixed', listen: '127.0.0.1:7890' }],
      runtime: { dns: profileDns ?? undefined },
    },
    effectiveConfig: {
      inbounds: [{ type: 'mixed', listen: '127.0.0.1:7890' }],
      runtime: {
        dns: chosenDns,
        tun: { enabled: true, dns_hijack: input?.dnsHijack ?? true },
      },
    },
    sources: [
      { id: 'dns', label: 'DNS 配置', enabled: true, paths: ['runtime.dns'] },
      { id: 'hosts', label: 'Hosts 覆盖', enabled: true, count: 2, paths: ['runtime.dns.hosts'] },
      { id: 'tun', label: 'TUN 接管', enabled: Boolean(input?.dnsHijack), paths: ['runtime.tun'] },
    ],
  };
};
export const guiDnsLookup = async (hostname: string, recordType?: 'A' | 'AAAA' | 'BOTH') => {
  const internal = hostname.endsWith('.internal');
  const addresses = internal ? ['192.168.1.50'] : ['110.242.68.66'];
  const server = internal ? 'office' : 'alidns';
  const outbound = internal ? 'Starters' : 'direct';
  return {
    hostname,
    record_type: recordType ?? 'BOTH',
    terminal_status: 'succeeded',
    resolved_addresses: addresses,
    addresses,
    count: addresses.length,
    cache_hit: false,
    cached: false,
    selection_source: internal ? 'dispatch' : 'default',
    selected_server: server,
    server,
    effective_outbound: outbound,
    egress: outbound,
    fallback_used: false,
  };
};
export const getGuiZeroCapabilities = async () => {
  if (isCapabilitiesPanel()) return capabilityFixture();
  const params = new URLSearchParams(location.search);
  if (params.has('dns-limitations')) {
    return {
      available: true,
      apiVersion: 'zero.api.v2',
      schemaVersion: 'zero.event.v2',
      features: ['dns_split_dispatch', 'tun_dns_hijack_udp_tcp', 'tun_dns_system_auto', 'dns_address_family_policy', 'dns_fake_ip_dual_stack', 'dns_real_reverse_mapping'],
      buildFeatures: ['dns'],
      globalLimitations: [
        'dns_doq_detour_unsupported',
        'dns_system_upstream_no_egress_binding',
        'dns_ech_hostname_recovery_unavailable',
        'dns_encrypted_client_queries_not_intercepted',
        'dns_future_unknown_code',
      ],
      contracts: { capabilities: { current: 1, minimumSupported: 1 }, controlApi: { current: 2, minimumSupported: 2 } },
    };
  }
  return { available: false, globalLimitations: [] };
};
export const getGuiCapabilitiesSnapshot = async () => ({ management: [], proxyFeatures: [] });
export const getCoreRuntime = async () => null;
export const getCoreStats = async () => null;
export const getGuiDeviceLoad = async () => null;
export const getGuiRecentDnsQueries = async () => [];
export const guiValidateConfig = async () => ({ valid: true, errors: [] });
export const guiApplyConfig = async () => ({ accepted: true });
export const guiPlanApplyConfig = async () => ({ hotReload: [], requiresRestart: [] });
export const guiApplyDnsConfig = async () => { throw new Error('No kernel in UI fixture'); };
export const guiValidateDnsConfig = async () => ({valid: true});

export const getConfigCompositionReport = async () => null;

// Node browsing and scheduled observations remain usable when manual probes are trimmed.
let selectedNode = 'node-a';
let fixtureConfigRevision = 1;
let fixtureSnapshotRevision = 1;
const fixtureSelections: Record<string,string> = {proxy:'auto',ai:'node-b',auto:'node-a',standalone:'node-b'};
export const guiSelectPolicy = async (policy: string, tag: string) => {
  selectedNode = tag;
  fixtureSelections[policy] = tag;
  const params = new URLSearchParams(location.search);
  if (params.has('bump-revision-on-select')) {
    fixtureConfigRevision += 1;
  }
  fixtureSnapshotRevision += 1;
  window.dispatchEvent(new CustomEvent('fixture-save', {detail: {selected: tag,policy}}));
  return {accepted: true};
};
export const getNodeScreenSnapshot = async (): Promise<import('../../src/lib/types/gui-api').NodeScreenSnapshot> => {
  if (new URLSearchParams(location.search).has("shared-probes")) return sharedProbeSnapshot();
  if (new URLSearchParams(location.search).has('node-recovery')) return nodeRecoverySnapshot();
  if (new URLSearchParams(location.search).get('fixture')==='mobile-location') return mobileLocationNodes();
  const params = new URLSearchParams(location.search);
  const scope = {profileId: 'fixture', configRevision: fixtureConfigRevision, coreInstanceId: 1};
  if (params.get('layout') === 'global') {
    const specialTags = params.has('special') ? ['direct', 'block', 'DIRECT', 'REJECT'] : [];
    const groups = [
      {tag:'proxy',kind:'selector',memberTags:['auto','node-a','node-b']},
      {tag:'ai',kind:'selector',memberTags:['node-a','node-b']},
      {tag:'auto',kind:'url_test',memberTags:['node-a','node-b']},
      {tag:'standalone',kind:'fallback',memberTags:['node-b']},
      {tag:'bad-a',kind:'url_test',memberTags:['bad-b']},
      {tag:'bad-b',kind:'fallback',memberTags:['bad-a']},
      {tag:'empty',kind:'fallback',memberTags:[]},
      {tag:'broken',kind:'url_test',memberTags:['missing']},
    ].map(group=>({...group,id:{...scope,tag:group.tag},available:true,runtimeAvailable:true,selected:fixtureSelections[group.tag]}));
    return {revision:1,scope,sourceStatus:'ready',activeProbeJobs:[],groups,
      nodes:[...specialTags,'node-a','node-b','wg-independent'].map(tag=>({id:{profileId:'fixture',configRevision:1,tag},tag,
        protocol:specialTags.includes(tag)?(tag === 'direct' || tag === 'DIRECT' ? 'direct' : 'block'):tag.startsWith('wg')?'wireguard':'vless',groupTags:groups.filter(group=>group.memberTags.includes(tag)).map(group=>group.tag),
        selectedIn:groups.filter(group=>group.selected===tag).map(group=>group.tag),runtimeAvailable:true,actionValid:true,activeProbeJobIds:[],history:[]}))};
  }
  const compactLayout = params.get('layout') === 'compact';
  const cardContents = params.has('card-contents') ? [
    { protocol: 'shadowsocks', udp: true, alive: true, latencyMs: 483 },
    { protocol: 'shadowsocks', udp: true, alive: false, latencyMs: 0 },
    { protocol: 'mieru', alive: true, latencyMs: 2700 },
    { protocol: 'hysteria2', udp: true, tls: true, network: 'quic', alive: true, latencyMs: 13240 },
    { protocol: 'trojan', alive: false, latencyMs: 0 },
  ] : [];
  const tags = params.has('many-nodes')
    ? Array.from({ length: 36 }, (_, index) => `日本 节点 ${String(index + 1).padStart(2, '0')}`)
    : compactLayout
      ? ['日本 SS [01] [Lite]', '日本 IX [0x01] [Lite]', '日本 ME [01] [Lite]', '日本 HY [01] [Lite]', '日本 TR [01] [Lite]', '日本 VM [01] [Lite]']
      : ['node-a', 'node-b'];
  const policyTag = compactLayout ? 'AI Suite' : 'proxy';
  const wireguard = params.get('endpoints') === 'wireguard' && params.get('version') !== 'v002';
  const groupedWireguard = params.get('mode') === 'wg-in-group';
  const memberTags = groupedWireguard ? [...tags, 'wg-a'] : tags;
  const selected = compactLayout && selectedNode === 'node-a' ? tags[1] : selectedNode;
  const probeFixture = params.get('probe');
  const largeProbeTargets = probeFixture === 'large' || probeFixture === 'mixed'
    ? Array.from({length: 1234}, (_, index) => `probe-node-${index + 1}`)
    : [];
  const activeProbeJobs = largeProbeTargets.length > 0 ? [{
    id: 99, scope, kind: 'outbound' as const, state: 'running' as const,
    targetTags: largeProbeTargets,
    results: largeProbeTargets.slice(0, 987).map(targetTag => ({
      targetTag, reachable: true, latencyMs: 42, source: 'manual_outbound' as const,
      observedAtUnixMs: Date.now(),
    })),
    completed: 987, succeeded: 987, failed: 0,
    startedAtUnixMs: 1, updatedAtUnixMs: 2, deadlineAtUnixMs: 60_000,
  }] : [];
  if (probeFixture === 'single' || probeFixture === 'mixed') activeProbeJobs.push({
    id: 100, scope, kind: 'outbound', state: 'running',
    targetTags: [tags[0]], results: [], completed: 0, succeeded: 0, failed: 0,
    startedAtUnixMs: 1, updatedAtUnixMs: 2, deadlineAtUnixMs: 60_000,
  });
  return {revision: fixtureSnapshotRevision, scope, sourceStatus: 'ready', activeProbeJobs,
    groups: [{id: {profileId:'fixture', configRevision:fixtureConfigRevision, tag:policyTag}, tag:policyTag, kind:compactLayout && !cardContents.length && !params.has('many-nodes') ? 'urltest' : 'selector', selected, memberTags, runtimeAvailable:true, available:true}],
    nodes: [...tags.map((tag,index) => {
      const observation = cardContents[index] ?? { protocol: 'vless', alive: true, latencyMs: 42 + index };
      const observedAtUnixMs = Date.now() - (cardContents[index] ? 60_000 : 0);
      return { id: {profileId:'fixture',configRevision:fixtureConfigRevision,tag}, tag, ...observation,
        groupTags:[policyTag], selectedIn:tag === selected ? [policyTag] : [], runtimeAvailable:true,
        lastObservedAtUnixMs:observedAtUnixMs,lastObservationSource:'scheduled_policy' as const,activeProbeJobIds:[],actionValid:true,
        history:[{scope,selectedTag: params.has('long-target') && index === 5 ? '🇯🇵 日本 IX [0x01] [Pro] 高速线路 123456789' : undefined,jobKind:'scheduled_policy_observation' as const,targetTag:tag,reachable:observation.alive,latencyMs:observation.latencyMs,source:'scheduled_policy' as const,observedAtUnixMs}] };
    }),
      ...(wireguard ? ['wg-a', 'wg-multi'].map((tag, index) => ({
        id: {profileId:'fixture',configRevision:fixtureConfigRevision,tag},tag,protocol:'wireguard',
        server: index === 0 ? '2001:db8::1' : undefined, port: index === 0 ? 51820 : undefined,
        localAddresses: params.has('no-local-address') ? [] : index === 0 ? ['10.0.0.2/32', 'fd00::2/128'] : ['10.1.0.2/32'],
        udp:true, groupTags: groupedWireguard && index === 0 ? [policyTag] : [], selectedIn: tag === selected ? [policyTag] : [],
        runtimeAvailable:true, activeProbeJobIds:[],actionValid:true,history:[],
      })) : []),
    ]};
};

export const getClientSettings = async () => getAppConfig();

export const closeFlow = async () => { throw new Error('not available in connection fixture'); };
export const guiCloseConnection = closeFlow;
export async function getGuiDebugFrames(query: import('../../src/lib/types/debug').DebugFrameQuery = {}) {
  const items = Array.from({length: 120}, (_, index) => ({
    id: index + 1, atMs: 1789110000000 + index * 1000, direction: 'rx' as const, frameType: 'event',
    payload: { event_type: 'flow.completed', core_instance_id: 'fixture-kernel', payload: {record: {
      flow_id: String(index + 1), network: 'tcp',
      target: {host: 'records.test', port: 443, original_ip: '198.18.0.2', host_source: 'fake_ip', fake_ip_reverse_status: 'hit'},
      timing: {started_at_unix_ms: 1789110000000 + index * 1000, ended_at_unix_ms: 1789110000500 + index * 1000},
      result: {outcome: 'success'},
    }}},
  }));
  const eligible = items.filter(item => item.id < (query.beforeId ?? Infinity));
  return {items: eligible.slice(-(query.limit ?? 50)), hasMore: eligible.length > (query.limit ?? 50), oldestAvailableId: 1,
    history: {retainedRecords: 120, matchedRecords: 120, retainedBytes: 1024,
      oldestCapturedAtMs: items[0].atMs, newestCapturedAtMs: items.at(-1)!.atMs,
      recordLimit: 10000, byteLimit: 33554432, maxAgeMs: 2592000000,
      removedSinceClientStart: 3, writeFailuresSinceClientStart: 0, completeness: 'unknown' as const}};
}

// The dedicated workspace panel owns the offline/u64 scenarios. Other settings
// panels retain the source/override/effective baseline used by shared regressions.
import { getConfigWorkspaceSnapshot as getDedicatedWorkspaceSnapshot } from './workspace-core';
export async function getConfigWorkspaceSnapshot(): Promise<import('../../src/lib/types/gui-api').ConfigWorkspaceSnapshot> {
  if (new URLSearchParams(location.search).get('panel') === 'workspace') return getDedicatedWorkspaceSnapshot();
  return {
    profileId: 'main', profileName: '日常网络配置', binding: 'settings-workspace-source',
    sourceUpdatedAtUnixMs: '1', sourceJson: JSON.stringify({ log: { level: 'info' } }, null, 2),
    localEditsJson: JSON.stringify({ 'localProxy.port': 7890 }, null, 2),
    effectiveJson: JSON.stringify({ log: { level: 'info' }, inbounds: [{ tag: 'local', listen: { port: 7890 } }] }, null, 2),
    pendingApply: true,
    composition: { layers: [{ source: 'client', changedPaths: ['/inbounds'] }] },
    runtime: { running: false, effectiveDigest: 'fixture', confirmed: false, reason: 'No kernel in UI fixture' },
  };
}
export { planConfigWorkspace, applyConfigWorkspace, saveConfigWorkspaceLocal, formatConfigWorkspace, validateConfigWorkspace, inspectConfigWorkspaceOperation, discardConfigWorkspacePlan, reviewConfigWorkspaceRecovery, completeConfigWorkspaceLocal } from './workspace-core';
export const guiDiscardDiagnostics = async (_planId: string): Promise<void> => {};

let fixtureClientGeneration: number | undefined = 1;
window.addEventListener('fixture-client-snapshot-generation', event => { fixtureClientGeneration = (event as CustomEvent<number | undefined>).detail; });
export const getClientCoreSnapshot = async () => {
  if (new URLSearchParams(location.search).get('fixture')==='mobile-location') return mobileLocationClientSnapshot();
  if (new URLSearchParams(location.search).has('host-failure')) throw {message:'host snapshot unavailable'};
  return {revision:1,scopeGeneration:fixtureClientGeneration,scope:{profileId:new URLSearchParams(location.search).get('fixture') === 'overview' ? 'main' : 'fixture',configRevision:1,coreInstanceId:1},sourceStatus:'ready',activeProbeJobs:[]};
};
// Explicit metadata reads only; never invoke the operation/Packet fixture gateway.
export { inspectWorkspaceStorage, inspectPacketLedger } from './storage-inspection';
export const startGuiEvents = async () => {};
export const stopGuiEvents = async () => {};
export const getGuiObservationSnapshot = async () => ({
  revision: 1,
  scope: { profileId: 'fixture', configRevision: '1', coreInstanceId: 1 },
  sourceStatus: 'ready',
  activeProbeJobs: [],
  activeToolJobs: [],
  toolRuntime: [],
});
export const getAppBuildInfo = async () => ({
  client: {
    version: '0.0.3-dev.202610131010',
    gitCommit: 'fixture000001',
    gitDirty: false,
    buildTimeUtc: '2026-12-10T00:00:00Z',
    profile: 'debug',
    target: 'x86_64-pc-windows-msvc',
    pid: 1000,
    executablePath: null,
  },
  kernel: {
    version: '0.0.3-dev.202612070823',
    executablePath: null,
    pid: null,
    running: false,
    managed: false,
  },
});

let fixtureHostsConfig: import('../../src/lib/types/hosts').ClientHostsConfig = {
  entries: [],
  mountedFiles: [],
};

function buildFixtureHostsSnapshot(): import('../../src/lib/types/hosts').HostsSnapshot {
  const effectiveMap = new Map<string, import('../../src/lib/types/hosts').EffectiveHostEntry>();
  const mountedFileStatuses: import('../../src/lib/types/hosts').MountedHostsFileStatus[] =
    fixtureHostsConfig.mountedFiles.map((file) => {
      const sampleEntries = file.path.includes('hosts')
        ? [{ pattern: 'sys.internal', addresses: ['127.0.0.1'] }]
        : [];
      if (file.enabled) {
        for (const item of sampleEntries) {
          effectiveMap.set(item.pattern, {
            pattern: item.pattern,
            addresses: [...item.addresses],
            sourceKind: 'mounted_file',
            sourceLabel: `挂载 · ${file.name}`,
            wildcard: item.pattern.startsWith('*.'),
          });
        }
      }
      return {
        id: file.id,
        name: file.name,
        path: file.path,
        enabled: file.enabled,
        readable: true,
        entryCount: sampleEntries.length,
        warningCount: 0,
        warnings: [],
      };
    });

  for (const entry of fixtureHostsConfig.entries) {
    if (!entry.enabled) continue;
    const prev = effectiveMap.get(entry.pattern);
    effectiveMap.set(entry.pattern, {
      pattern: entry.pattern,
      addresses: [...entry.addresses],
      sourceKind: 'manual',
      sourceLabel: '手动覆盖',
      wildcard: entry.pattern.startsWith('*.'),
      ...(prev ? { overriddenSources: [prev.sourceLabel] } : {}),
    });
  }

  const effectiveEntries = Array.from(effectiveMap.values()).sort((a, b) =>
    a.pattern.localeCompare(b.pattern),
  );
  return {
    config: structuredClone(fixtureHostsConfig),
    systemHostsPath: 'C:\\Windows\\System32\\drivers\\etc\\hosts',
    systemHostsReadable: true,
    activeProfileName: '日常网络配置',
    mountedFileStatuses,
    effectiveEntries,
    hasWildcardEntries: effectiveEntries.some((entry) => entry.wildcard),
  };
}

export const getHostsSnapshot = async (): Promise<import('../../src/lib/types/hosts').HostsSnapshot> =>
  buildFixtureHostsSnapshot();

export const saveHostsConfig = async (
  config: import('../../src/lib/types/hosts').ClientHostsConfig,
): Promise<[import('../../src/lib/types/hosts').HostsSnapshot, ApplyOutcome | null]> => {
  fixtureHostsConfig = structuredClone(config);
  window.dispatchEvent(new CustomEvent('fixture-save', { detail: { hosts: config } }));
  return [
    buildFixtureHostsSnapshot(),
    { status: 'succeeded', trigger: 'app_settings_changed' } as unknown as ApplyOutcome,
  ];
};

export const reloadMountedHostsFiles = async (): Promise<
  [import('../../src/lib/types/hosts').HostsSnapshot, ApplyOutcome | null]
> => [
  buildFixtureHostsSnapshot(),
  { status: 'succeeded', trigger: 'app_settings_changed' } as unknown as ApplyOutcome,
];
