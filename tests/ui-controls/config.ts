import {dnsMigrationSettings} from './dns-migration';
import {profileEditorListing} from './profile-editor';
import {mobileLocationProfiles,mobileLocationNodes,mobileLocationClientSnapshot} from './mobile-location';
// In-memory fixture only: the UI suite must never call Tauri, DNS or a kernel.
import type { CommonRuleBindingInput, RuleSetSummary, RuleSetUpsert } from '../../src/lib/types/domain';
import type { CoreKernelInfo } from '../../src/lib/types/core';

const names = ['私有网络地址', '中国大陆域名', '中国大陆 IP', 'GFW 域名'];
let items: RuleSetSummary[] = names.map((name, index) => ({
  id: String(index), name, enabled: true, builtIn: true, editableRuleCount: 0,
  sourceState: {}, updatedAtUnixMs: 0,
  commonBinding: { enabled: true, action: index === 3 ? 'proxy' : 'direct', order: (index + 1) * 10 },
  artifact: { path: '', majorVersion: 1, minorVersion: 0, checksum: 1, fileSize: 1024, entryCount: index === 1 ? 111868 : 18, builtAtUnixMs: 0 },
}));
export const listRuleSets = async () => new URLSearchParams(location.search).get('fixture')==='rule-migration'
  ? (await import('./rule-migration')).ruleMigrationList() : structuredClone(items);
export const getCommonRuleInjectionStatus = async () => ({ enabled: true, effective: true, eligibleCount: 4, injectedCount: 4 });
export const setCommonRuleInjectionEnabled = getCommonRuleInjectionStatus;
export const setCommonRuleBinding = async ({ ruleSetId, ...commonBinding }: CommonRuleBindingInput) => {
  const item = items.find((item) => item.id === ruleSetId)!;
  item.commonBinding = commonBinding;
  return structuredClone(item);
};
export const getRuleSet = async () => { throw new Error('Full rule content must not be loaded by this suite'); };
export const removeRuleSet = async (id: string) => { items = items.filter((item) => item.id !== id); };
export const upsertRuleSet = async (input: RuleSetUpsert) => {
  window.dispatchEvent(new CustomEvent('fixture-save', { detail: input }));
};
export const updateAllRuleSets = async () => ({ total: 4, updated: 4, unchanged: 0, failed: 0 });
export const updateBuiltinRuleSets = updateAllRuleSets;
export const updateRuleSet = async () => items[0];
export const getAppErrorMessage = (error: unknown, fallback: string) => (error as { message?: string })?.message ?? fallback;
export const getAppErrorInfo = (error: unknown, fallback: string) => ({ code: (error as { code?: string })?.code, message: getAppErrorMessage(error, fallback) });
export const handleAppError = (_error: unknown, _fallback: string) => {};
import { getTunConfig, store } from './tun-state.svelte';
export { applyFixtureTun as applyTunSettings } from './tun-state.svelte';
const endpointConfig = () => ({ localProxy: {
  host: '127.0.0.2', port: 8899,
  sourceProxyConfigId: new URLSearchParams(location.search).has('custom') ? 'custom-profile' : null,
} });
let precedenceOverrides = {listener:false,dns:false,tun:false,urlTest:false,bypass:false,rules:false};
let menuUi: { uiMode: string; hiddenMenuKeys: string[]; endpointsMenuVisible?: boolean } = {
  uiMode: 'pro', hiddenMenuKeys: new URLSearchParams(location.search).has('menu-hidden') ? ['endpoints'] : [],
};
export const getAppConfig = async () => {
  const panel = new URLSearchParams(location.search).get('panel');
  if (panel === 'dns') return { dns: { enabled: true, dnsHijack: false, config: {
    servers: { system: { type: 'system' }, 'wg-a-dns': {
      type: 'udp', host: '192.168.1.180', port: 53, detour: 'wg-a',
    } }, default_server: 'system', answer: { type: 'real' },
    policy: { node_server: 'system' },
    dispatch: [{ condition: new URLSearchParams(location.search).get('mode')?.startsWith('rule-')
      ? { type: 'rule_set', tag: 'dler-domestic' }
      : { type: 'domain', values: ['office.internal.test'] }, server: 'wg-a-dns' }],
  } } };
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
  if (panel === 'settings' || panel === 'logs') return { ...(await getTunConfig()), core: { autoStart: true, autoConnect: true, cleanupProxyOnExit: true }, ui: new URLSearchParams(location.search).get('mode') === 'endpoint-menu' ? structuredClone(menuUi) : { uiMode: 'pro', hiddenMenuKeys: [] }, localProxy: { host: '127.0.0.1', port: 7890, bypass: ['localhost', '127.*'] }, urlTest: { url: 'http://www.gstatic.com/generate_204', toleranceMs: 50 } };
  if (panel === 'url-test') return {urlTest: {url: 'http://www.gstatic.com/generate_204', toleranceMs: 50}};
  if (panel === 'runtime-network') return {runtime: {udpUpstreamIdleTimeoutSeconds: 30}};
  if (panel === 'endpoint') return endpointConfig();
  if (panel === 'desktop-guide') return { ...(await getTunConfig()), core:{kernel:'zero',executablePath:'/fixture/zero',networkProbeUrls:[],autoConnect:false}, ui:{uiMode:'lite',hiddenMenuKeys:[]},localProxy:{host:'127.0.0.1',port:7890,bypass:[]} };
  if (panel === 'kernel') return { core: { kernel: 'zero', executablePath: '/fixture/zero', networkProbeUrls: ['https://example.test'] } };
  return getTunConfig();
};
export const getCoreConfigSnapshot = async (): Promise<CoreKernelInfo> => ({ kernel:'zero', executableExists:true, executablePath:'/fixture/zero', recommendedInstallDir:'/fixture', hasActiveConfig:true, warnings:[] });
export const getCoreProcessStatus = async () => ({ state:isDesktopGuideFixture() ? 'stopped' : 'running' });
import { capabilityFixture, healthFixture } from './kernel-capabilities';
const isCapabilitiesPanel = () => new URLSearchParams(location.search).get('panel') === 'capabilities';
export const getGuiCoreHealth = async () => isCapabilitiesPanel() ? healthFixture() : ({ engineVersion:'0.0.17-rc.1' });
export const updateAppConfig = async (input?: unknown) => {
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
import type { ProxyConfigProfile, SubscriptionProfile } from '../../src/lib/types/domain';
const profiles: ProxyConfigProfile[] = ['main', 'work'].map((id, i) => ({
  id, name: i ? '工作配置' : '日常网络配置', active: !i, kernel: 'zero', format: 'zero', updatedAtUnixMs: 1,
  content: { route: { final: { type: 'outbound', outbound: 'proxy' } } },
  capabilities: {} as ProxyConfigProfile['capabilities'],
}));
if (new URLSearchParams(location.search).get('mode') === 'managed-config') {
  profiles[0].name = '狗梯 - company';
  profiles[0].format = 'json';
  profiles[0].managedSource = {pluginId:'connect',providerId:'provider',remoteSubscriptionId:'company',sourceName:'狗梯'};
}
const isDesktopGuideFixture = () => new URLSearchParams(location.search).get('panel') === 'desktop-guide';
if (isDesktopGuideFixture() && !new URLSearchParams(location.search).has('existing-profile')) profiles.splice(0);
export const listProxyConfigs = async () => { void proxyConfigSignal.revision; if(new URLSearchParams(location.search).get('fixture')==='mobile-location')return mobileLocationProfiles();return new URLSearchParams(location.search).get('fixture')==='rule-migration'
  ? (await import('./rule-migration')).ruleMigrationProfiles() : structuredClone(profileEditorListing(profiles)); };
export const getProxyConfig = async (id: string) => structuredClone(profiles.find(profile => profile.id === id)!);
let catalogSources: SubscriptionProfile[] | null = isDesktopGuideFixture() ? [] : null;
if (new URLSearchParams(location.search).get('mode')?.startsWith('unified')) {
  const base = {name:'远端来源',url:'https://example.test/sub',enabled:true,kernel:'zero',format:'zero',targetProxyConfigId:'work',policySelections:{Proxy:'selected'},updatedAtUnixMs:1};
  catalogSources=[{...base,id:'source-one',name:'来源一',updateIntervalSecs:3600,userAgent:'Custom-UA'},
    {...base,id:'source-two',name:'来源二'},
    {...base,id:'pending',name:'待同步来源',targetProxyConfigId:undefined}];
}
const mixedCards = new URLSearchParams(location.search).get('mode') === 'unified-mixed';
if (mixedCards && catalogSources) {
  catalogSources.push(
    {...catalogSources[2], id:'uncertain-card', name:'未知结果配置', lastError:'结果未确认'},
    {...catalogSources[2], id:'plugin-card', name:'托管配置', managedSource:{pluginId:'connect',providerId:'provider',remoteSubscriptionId:'remote'}},
  );
}
if (new URLSearchParams(location.search).get('mode') === 'unified-preview' && catalogSources) {
  catalogSources[2].name = '旅行备用';
  profiles.push({...profiles[1], id:'remote-office', name:'办公专线'});
  catalogSources.push({...catalogSources[0], id:'office-url', name:'办公专线', targetProxyConfigId:'remote-office',
    updateIntervalSecs:new URLSearchParams(location.search).has('manual-update') ? 0 : 3600,
    usedBytes:18.5 * 2 ** 30, totalBytes:80 * 2 ** 30, lastSyncAtUnixMs:Date.UTC(2026,11,1), expireAtUnixMs:Date.UTC(2026,11,31)});
  catalogSources[0].usedBytes = 32;
  catalogSources[1].usedBytes = 120;
  if (new URLSearchParams(location.search).has('zero')) {
    Object.assign(catalogSources.at(-1)!, {usedBytes:0, expireAtUnixMs:1});
  }
  profiles.push({...profiles[1], id:'lab', name:'实验室 · IPv6 测试环境', managedSource:{pluginId:'connect',providerId:'provider',remoteSubscriptionId:'lab'}});
  profiles.push({...profiles[1], id:'home', name:'家庭网络'});
  profiles.forEach(profile => { profile.updatedAtUnixMs = Date.UTC(2026,10,28); });
}
let managedLastSync = 1;
let syncedSourceTarget: string | undefined;
let recoveredOrdinarySource = false;
window.addEventListener('fixture-subscription-synced', (event) => {
  managedLastSync = (event as CustomEvent<number>).detail;
});
export const listSubscriptions = async (): Promise<SubscriptionProfile[]> => {
  if(catalogSources) return structuredClone(catalogSources);
  const mode = new URLSearchParams(location.search).get('mode');
  if(mode==='quota-facts')return [
    {id:'unknown',name:'额度已提供但用量未知',totalBytes:100},
    {id:'partial',name:'只有上传已采样',uploadBytes:10,totalBytes:100},
    {id:'zero',name:'明确的零用量',uploadBytes:0,downloadBytes:0,totalBytes:100},
    {id:'unsafe',name:'数值无法确认',usedBytes:Number.MAX_SAFE_INTEGER+1,totalBytes:100},
    {id:'paused',name:'自动暂停仍可手动',enabled:false,totalBytes:100,lastError:'source failed https://example.test?token=private-canary'},
    {id:'cache',name:'条件记录损坏',lastError:'订阅条件请求记录无法读取、校验或保存；配置材料未因此删除，请检查本地存储后重试'},
    {id:'uncertain',name:'原运行提交待核对',lastError:'订阅材料准备或运行提交结果未确认；请先核对已保存材料和运行状态，不要自动重放'},
  ].map(item=>({url:'https://example.test/sub',enabled:true,kernel:'zero',format:'zero',targetProxyConfigId:'work',policySelections:{},updatedAtUnixMs:1,...item,
    ...(item.id==='uncertain' && recoveredOrdinarySource ? {lastError:undefined,lastSyncAtUnixMs:2,updatedAtUnixMs:2}: {})}));
  if (mode === 'source-failure') {
    return profiles.map(profile => ({id:`sub-${profile.id}`,name:`订阅-${profile.name}`,url:'https://example.test/sub',enabled:true,kernel:'zero',format:'zero',targetProxyConfigId:profile.id,policySelections:{},updatedAtUnixMs:1}));
  }
  if (mode === 'local-with-subscriptions' || mode === 'managed-config') {
    return [{id:'sub-work',name:'工作订阅',url:'https://example.test/sub',enabled:true,kernel:'zero',format:'zero',targetProxyConfigId:'work',policySelections:{},updatedAtUnixMs:1}];
  }
  if (mode === 'unsynced-source') {
    return [{id:'new-sub',name:'新订阅',url:'https://example.test/sub',enabled:true,kernel:'zero',format:'zero',targetProxyConfigId:syncedSourceTarget,policySelections:{},updatedAtUnixMs:1},
      {id:'disabled-sub',name:'停用订阅',url:'https://example.test/disabled',enabled:false,kernel:'zero',format:'zero',policySelections:{},updatedAtUnixMs:1}];
  }
  if (mode === 'managed-usage') {
    return [{
      id: 'managed-connect', name: '狗梯 / Developer Licenses', url: 'https://example.com', enabled: true,
      kernel: 'zero', format: 'zero', targetProxyConfigId: 'work', policySelections: {}, updatedAtUnixMs: 1,
      lastSyncAtUnixMs: managedLastSync,
      usedBytes: 375, totalBytes: 1000, expireAtUnixMs: 1_800_000_000_000,
      managedSource: { pluginId: 'org.zerodenet.connect.znet-sink', providerId: 'https://example.com', remoteSubscriptionId: '1', sourceName: '狗梯', revision: 'r1' },
    }];
  }
  return [];
};
export const setActiveProxyConfig = async (id: string) => {
  if (new URLSearchParams(location.search).get('mode') === 'source-failure' && id === 'work') throw new Error('配置未通过校验');
  if (mixedCards) window.dispatchEvent(new CustomEvent('fixture-card-command', {detail:['activate',id]}));
  if (isDesktopGuideFixture() && !profiles.some(profile => profile.id === id)) {
    const imported = profileEditorListing(profiles).find(profile => profile.id === id);
    if (imported) profiles.push(imported);
  }
  for (const profile of profiles) profile.active = profile.id === id;
  proxyConfigSignal.markChanged(true);
  return structuredClone(profiles.find(profile => profile.id === id)!);
};
export const importProxyConfig = async () => structuredClone(profiles[0]);
export const upsertProxyConfig = async () => structuredClone(profiles[0]);
export const removeProxyConfig = async () => {};
export const syncSubscription = async (id: string): Promise<SubscriptionProfile> => {
  if(new URLSearchParams(location.search).get('mode')==='quota-facts'){
    window.dispatchEvent(new CustomEvent('fixture-subscription-manual-sync',{detail:id}));
    return {...(await listSubscriptions()).find(sub=>sub.id===id)!,lastSyncAtUnixMs:2};
  }
  if (mixedCards) window.dispatchEvent(new CustomEvent('fixture-card-command', {detail:['sync',id]}));
  if ((isDesktopGuideFixture() || mixedCards) && catalogSources) {
    const source = catalogSources.find(item => item.id === id)!;
    if (new URLSearchParams(location.search).has('sync-error')) throw new Error('来源暂时不可达');
    if (mixedCards && source.targetProxyConfigId) return structuredClone(source);
    profiles.push({id:'guide-profile',name:source.name,active:false,kernel:'zero',format:'zero',
      updatedAtUnixMs:3,content:{},capabilities:{} as ProxyConfigProfile['capabilities']});
    source.targetProxyConfigId = 'guide-profile';
    proxyConfigSignal.markChanged(true);
    return structuredClone(source);
  }
  if(catalogSources) throw new Error('来源暂时不可达');
  if (new URLSearchParams(location.search).get('mode') !== 'unsynced-source' || id !== 'new-sub') throw new Error('No subscription network calls in this fixture');
  profiles.push({...structuredClone(profiles[0]),id:'synced',name:'新订阅配置',active:false});
  syncedSourceTarget = 'synced';
  return {id,name:'新订阅',url:'https://example.test/sub',enabled:true,kernel:'zero',format:'zero',targetProxyConfigId:'synced',policySelections:{},updatedAtUnixMs:1};
};
export const resetSubscriptionConditionalCache=async(id:string,version:number)=>{window.dispatchEvent(new CustomEvent('fixture-subscription-cache-reset',{detail:{id,version}}));return {cleared:true};};
export const reconcileUnknownSubscription=async(id:string,version:number,profileId:string|null):Promise<import('../../src/lib/services/config').SubscriptionReconciliation>=>{
  window.dispatchEvent(new CustomEvent('fixture-subscription-inspection',{detail:{id,version,profileId}}));
  const mode=new URLSearchParams(location.search).get('inspection');
  if(mode==='late')await new Promise<void>(resolve=>window.addEventListener('fixture-release-inspection',()=>resolve(),{once:true}));
  const confirmed=['confirmed','recovery-late','recovery-fail'].includes(mode??'');
  const recorded=confirmed || mode==='prepared' || mode==='stale';
  return {status:confirmed?'local-publication-pending':'result-unknown',source:{id,updatedAtUnixMs:String(version),lastSyncAtUnixMs:null},material:{status:'saved-valid',profileId,updatedAtUnixMs:'1',active:true,validation:'native-schema-only'},evidence:{candidate:recorded?'recorded':'not-recorded',receipt:confirmed || mode==='stale'?'confirmed':'not-recorded'},runtime:{status:'readable',coreInstanceId:'actual-fixture-instance',configRevision:'18446744073709551615',reasonCode:confirmed?'confirmed_receipt_matches':'runtime_identity_only',reason:confirmed?'真实应用回执与当前运行身份一致。':'当前运行身份可读，不代表原操作生效。'},canResolve:confirmed,recoveryId:recorded?'fixture-record':null,reason:confirmed?'原应用已确认，仅本地发布尚未完成。':'没有可核对一致的持久候选材料及应用回执；结果仍未确认。'};
};
export const recoverConfirmedSubscriptionLocal=async(id:string,expectedUpdatedAtUnixMs:string,recoveryId:string):Promise<SubscriptionProfile>=>{
  window.dispatchEvent(new CustomEvent('fixture-subscription-local-recovery',{detail:{id,expectedUpdatedAtUnixMs,recoveryId}}));
  const mode=new URLSearchParams(location.search).get('inspection');
  if(mode==='recovery-late')await new Promise<void>(resolve=>window.addEventListener('fixture-release-recovery',()=>resolve(),{once:true}));
  if(mode==='recovery-fail')throw new Error('Local publication conflict');
  recoveredOrdinarySource=true;
  return (await listSubscriptions()).find(source=>source.id===id)!;
};
export const upsertSubscription = async (input: import('../../src/lib/types/domain').SubscriptionUpsert): Promise<SubscriptionProfile> => {
  if(!catalogSources) throw new Error('No subscription writes in this fixture');
  window.dispatchEvent(new CustomEvent('fixture-save',{detail:input}));
  const existing=catalogSources.find(source=>source.id===input.id);
  const updated={...existing,...input,id:input.id??'created',policySelections:existing?.policySelections??{},updatedAtUnixMs:2} as SubscriptionProfile;
  catalogSources=catalogSources.filter(source=>source.id!==updated.id).concat(updated);
  if (isDesktopGuideFixture()) proxyConfigSignal.markChanged();
  return structuredClone(updated);
};
export const removeSubscription = async (id: string, removeConfig: boolean, onlyWithoutProfile = false) => {
  if(catalogSources) {
    const source=catalogSources.find(source=>source.id===id);
    if(removeConfig&&source?.targetProxyConfigId) profiles.splice(profiles.findIndex(profile=>profile.id===source.targetProxyConfigId),1);
    catalogSources=catalogSources.filter(source=>source.id!==id);
    window.dispatchEvent(new CustomEvent('fixture-save',{detail:{id,removeConfig,...(onlyWithoutProfile ? {onlyWithoutProfile} : {})}}));
  }
  return {removedProxyConfig:removeConfig,removedManagedRuleSetCount:0};
};
export const getSubscriptionRemovalPreview = async (id: string) => {
  const source=(await listSubscriptions()).find(source=>source.id===id);
  const target=profiles.find(profile=>profile.id===source?.targetProxyConfigId);
  return {subscriptionId:id,managedRuleSetCount:0,targetProxyConfig:target?{id:target.id,name:target.name,active:target.active,
    sharedBySubscriptionCount:(await listSubscriptions()).filter(item=>item.id!==id&&item.targetProxyConfigId===target.id).length}:undefined};
};
export const syncAllSubscriptions = async () => ({ total: 0, succeeded: 0, failed: 0 });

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
export const getConfigPolicyGroups = async () => new URLSearchParams(location.search).get('panel') === 'dns'
  ? [{ name: 'Proxy', kind: 'selector', outbounds: [], available: true }] : [];
export const getConfigProxyNodes = async () => {
  const params = new URLSearchParams(location.search);
  if (params.get('panel') !== 'dns' || params.get('mode') === 'missing-target') return [];
  if (params.get('mode') === 'target-read-failure') throw new Error('Cannot read active config');
  return [{ tag: 'wg-a', protocol: 'wireguard', udp: true }, { tag: 'node-a', protocol: 'socks5' }];
};
export const guiInspectDnsEffectiveConfig = async () => { throw new Error('No kernel in UI fixture'); };
export const getGuiZeroCapabilities = async () => isCapabilitiesPanel() ? capabilityFixture() : ({ available: false, globalLimitations: [] });
export const getGuiCapabilitiesSnapshot = async () => ({ management: [], proxyFeatures: [] });
export const getCoreRuntime = async () => null;
export const getCoreStats = async () => null;
export const guiValidateConfig = async () => ({ valid: true, errors: [] });
export const guiApplyConfig = async () => ({ accepted: true });
export const guiPlanApplyConfig = async () => ({ hotReload: [], requiresRestart: [] });
export const guiApplyDnsConfig = async () => { throw new Error('No kernel in UI fixture'); };
export const guiValidateDnsConfig = async () => ({valid: true});

export const getConfigCompositionReport = async () => null;

// Node browsing and scheduled observations remain usable when manual probes are trimmed.
let selectedNode = 'node-a';
const fixtureSelections: Record<string,string> = {proxy:'auto',ai:'node-b',auto:'node-a',standalone:'node-b'};
export const guiSelectPolicy = async (policy: string, tag: string) => {
  selectedNode = tag;
  fixtureSelections[policy] = tag;
  window.dispatchEvent(new CustomEvent('fixture-save', {detail: {selected: tag,policy}}));
  return {accepted: true};
};
export const getNodeScreenSnapshot = async (): Promise<import('../../src/lib/types/gui-api').NodeScreenSnapshot> => {
  if (new URLSearchParams(location.search).get('fixture')==='mobile-location') return mobileLocationNodes();
  const scope = {profileId: 'fixture', configRevision: 1, coreInstanceId: 1};
  const params = new URLSearchParams(location.search);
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
  const tags = compactLayout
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
  return {revision: 1, scope, sourceStatus: 'ready', activeProbeJobs,
    groups: [{id: {profileId:'fixture', configRevision:1, tag:policyTag}, tag:policyTag, kind:compactLayout && !cardContents.length ? 'urltest' : 'selector', selected, memberTags, runtimeAvailable:true, available:true}],
    nodes: [...tags.map((tag,index) => {
      const observation = cardContents[index] ?? { protocol: 'vless', alive: true, latencyMs: 42 + index };
      const observedAtUnixMs = Date.now() - (cardContents[index] ? 60_000 : 0);
      return { id: {profileId:'fixture',configRevision:1,tag}, tag, ...observation,
        groupTags:[policyTag], selectedIn:tag === selected ? [policyTag] : [], runtimeAvailable:true,
        lastObservedAtUnixMs:observedAtUnixMs,lastObservationSource:'scheduled_policy' as const,activeProbeJobIds:[],actionValid:true,
        history:[{scope,jobKind:'scheduled_policy_observation' as const,targetTag:tag,reachable:observation.alive,latencyMs:observation.latencyMs,source:'scheduled_policy' as const,observedAtUnixMs}] };
    }),
      ...(wireguard ? ['wg-a', 'wg-multi'].map((tag, index) => ({
        id: {profileId:'fixture',configRevision:1,tag},tag,protocol:'wireguard',
        server: index === 0 ? '2001:db8::1' : undefined, port: index === 0 ? 51820 : undefined,
        localAddresses: params.has('no-local-address') ? [] : index === 0 ? ['10.0.0.2/32', 'fd00::2/128'] : ['10.1.0.2/32'],
        udp:true, groupTags: groupedWireguard && index === 0 ? [policyTag] : [], selectedIn: tag === selected ? [policyTag] : [],
        runtimeAvailable:true, activeProbeJobIds:[],actionValid:true,history:[],
      })) : []),
    ]};
};

let localFieldEdits: Record<string, unknown> = {};
export const getProfileSettings = async () => {
  if(new URLSearchParams(location.search).get('fixture')==='dns-migration') return dnsMigrationSettings(await getAppConfig());
  if (new URLSearchParams(location.search).has('config-unavailable')) throw new Error('当前配置不可用');
  const defaults = await getAppConfig();
  const settings = JSON.parse(JSON.stringify(defaults));
  const mode = new URLSearchParams(location.search).get('mode');
  if (mode === 'precedence') settings.localProxy = {host:'127.0.0.2',port:7891,bypass:[]};
  for (const [key,value] of Object.entries(localFieldEdits)) {
    const [section,field] = key.split('.');
    if (field) {settings[section] ??= {}; settings[section][field] = value;}
    else settings[section] = value;
  }
  return {profileId:'fixture-profile',settings,editedFields:Object.keys(localFieldEdits)};
};

export const getClientSettings = async () => (await getProfileSettings()).settings;
export const applyProfileSettings = async (profileId: string, changes: Record<string,unknown>, reset: string[] = []) => {
  if (new URLSearchParams(location.search).get('panel') === 'tun') {
    await new Promise(resolve=>setTimeout(resolve,300));
    if (new URLSearchParams(location.search).get('mode') === 'failure') throw new Error('已恢复旧 TUN 配置');
  }
  if (new URLSearchParams(location.search).get('failure') === 'apply') throw new Error('端口占用，已恢复此前状态');
  for (const key of reset) delete localFieldEdits[key];
  Object.assign(localFieldEdits, changes);
  window.dispatchEvent(new CustomEvent('fixture-save',{detail:{profileId,changes,reset}}));
  return {...(await getProfileSettings()), applied: !new URLSearchParams(location.search).has("stopped")};
};

export const closeFlow = async () => { throw new Error('not available in connection fixture'); };
export const guiCloseConnection = closeFlow;
export async function getGuiDebugFrames(query: import('../../src/lib/types/debug').DebugFrameQuery = {}) {
  const items = Array.from({length: 120}, (_, index) => ({
    id: index + 1, atMs: 1789110000000 + index * 1000, direction: 'rx' as const, frameType: 'event',
    payload: { event_type: 'flow.completed', core_instance_id: 'fixture-kernel', payload: {record: {
      flow_id: String(index + 1), network: 'tcp', target: {host: 'records.test', port: 443},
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
