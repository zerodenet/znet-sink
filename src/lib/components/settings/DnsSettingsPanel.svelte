<script lang="ts">
  import { optionalMobileNavigation } from '$lib/features/mobile/context';
  import { untrack } from 'svelte';
  const dnsNavigation = untrack(() => optionalMobileNavigation());

  interface EffectiveRuleSetOption {
    tag: string;
    name: string;
    source: 'builtin' | 'remote' | 'local';
  }

  async function loadEffectiveRuleSetOptions(
    active: Awaited<ReturnType<typeof getProxyConfig>> | null,
    userRuleSets: readonly import('$lib/types/domain').UserRuleSet[] = [],
  ) {
    const builtins = await listBuiltinRuleSets();
    const result: EffectiveRuleSetOption[] = [];
    const seen = new Set<string>();
    for (const rs of userRuleSets) {
      if (seen.has(rs.tag)) continue;
      seen.add(rs.tag);
      result.push({
        tag: rs.tag,
        name: `${rs.name}（客户端）`,
        source: rs.source.kind === 'remote' ? 'remote' : 'local',
      });
    }
    if (active) {
      for (const rs of active.ruleSets ?? []) {
        if (seen.has(rs.tag)) continue;
        seen.add(rs.tag);
        result.push({
          tag: rs.tag,
          name: rs.name,
          source: rs.source.kind === 'builtin' ? 'builtin' : rs.source.kind === 'remote' ? 'remote' : 'local',
        });
      }
    }
    for (const b of builtins) {
      if (seen.has(b.id)) continue;
      seen.add(b.id);
      result.push({ tag: b.id, name: b.name, source: 'builtin' });
    }
    return result;
  }

  async function loadDnsReferences(config: ReturnType<typeof getAppConfig>) {
    const app = await config;
    const active = app.activeProxyConfigId ? getProxyConfig(app.activeProxyConfigId) : Promise.resolve(null);
    const [profile, nodes, groups, rules, policyReport] = await Promise.all([
      active.catch(() => null),
      getConfigProxyNodes().catch(() => null),
      getConfigPolicyGroups().catch(() => null),
      active.then((p) => loadEffectiveRuleSetOptions(p, app.userRuleSets ?? [])).then(
        (options) => ({ options, error: '' }),
        (cause) => ({ options: null, error: getAppErrorMessage(cause, '读取规则集引用失败') }),
      ),
      inspectEndpointPolicies(app.activeProxyConfigId ?? undefined).catch(() => null),
    ]);
    const content = profile?.content as { runtime?: { dns?: unknown } } | undefined;
    const rawProxyDns = content?.runtime?.dns;
    const hasProfileDns = rawProxyDns != null || Boolean(profile?.capabilities?.featureKeys?.includes('dns'));
    return {
      activeProfile: profile,
      proxyDns: parseDnsConfig(rawProxyDns),
      profileDnsName: hasProfileDns ? profile?.name ?? '' : '',
      userEndpoints: Array.isArray(app.userEndpoints) ? app.userEndpoints : [],
      policyInspection: policyReport,
      targetsKnown: nodes !== null && groups !== null,
      targets: dnsRouteTargetOptions(nodes ?? [], groups ?? [], dnsEndpointOptions(app.userEndpoints)),
      rules,
    };
  }

  function acceptDnsReferences(refs: Awaited<ReturnType<typeof loadDnsReferences>>) {
    activeProfile = refs.activeProfile;
    proxyOwnDns = refs.proxyDns;
    profileDnsName = refs.profileDnsName;
    userEndpoints = refs.userEndpoints;
    policyInspection = refs.policyInspection;
    routeTargetsKnown = refs.targetsKnown;
    routeTargetOptions = refs.targets;
    ruleSetReferencesKnown = refs.rules.options !== null;
    ruleSetOptions = refs.rules.options ?? [];
    ruleSetReferenceError = refs.rules.error;
  }

  async function loadGlobalDnsSettings(config: ReturnType<typeof getAppConfig>) {
    const appConfig = await config;
    const source: DnsSettingsInput = {
      config: appConfig.dns,
      dnsHijack: appConfig.systemProxy.tun.dnsHijack,
    };
    return {
      source,
      draft: readDnsSettings(source),
      dnsCustomized: Boolean(appConfig.dnsCustomized),
    };
  }

  async function applyGlobalDnsSettings(
    currentSource: DnsSettingsInput,
    nextDraft: DnsSettingsDraft,
    nextCustomized: boolean,
  ) {
    const issues = validateDnsDraft(nextDraft).filter((issue) => issue.severity === 'error');
    if (issues.length) throw new Error(issues.map((issue) => issue.message).join('；'));
    const next = projectDnsSettings(currentSource, nextDraft);
    const [updated, outcome] = await updateAppConfigWithOutcome({
      dns: next.config,
      dnsCustomized: nextCustomized,
      ...(next.dnsHijack !== undefined ? { systemProxy: { tun: { dnsHijack: next.dnsHijack } } } : {}),
    });
    clientDnsCustomized = Boolean(updated.dnsCustomized);
    saveResult = outcome?.status === 'succeeded' ? 'applied' : 'pending';
    return {
      config: updated.dns,
      dnsHijack: updated.systemProxy.tun.dnsHijack,
    };
  }

  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { Textarea } from '$lib/components/ui/textarea';
  import { onMount, onDestroy } from 'svelte';
  import MobileSettingsDraftGuard from '$lib/components/mobile/MobileSettingsDraftGuard.svelte';
  import HostsSettingsSection from './HostsSettingsSection.svelte';
  import { settingsDraftKey, captureSettingsDraftRead, canAcceptSettingsDraftRead } from '$lib/features/mobile/settings-draft';
  import { AlertTriangle, ArrowUpRight, Braces, Check, ChevronDown, ChevronUp, Copy, FileDiff, FlaskConical, Info, Pencil, Plus, RefreshCw, RotateCcw, Server, Trash2 } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import ErrorRecoveryActions from '$lib/components/core/ErrorRecoveryActions.svelte';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Input } from '$lib/components/ui/input';
  import * as Select from '$lib/components/ui/select';
  import { Switch } from '$lib/components/ui/switch';
  import {
    DNS_DETOUR_ROUTE_FINAL,
    checkWireGuardDnsReachability,
    classifyDnsLimitations,
    collectDnsServerReferences,
    createDefaultDnsConfig,
    createRecommendedDnsConfig,
    createDnsServer,
    describeDnsLimitation,
    extractEndpointDnsInjections,
    formatDnsLimitationsDiagnostic,
    getDnsKernelCompatibility,
    getDnsAddressFamilyPolicy,
    parseDnsConfig,
    projectDnsSettings,
    readDnsSettings,
    recommendedDnsAddressFamily,
    removeDnsServerAtomically,
    renameDnsServer,
    setDnsAddressFamilyPolicy,
    setDnsMode,
    simulateDnsDispatch,
    validateDnsDraft,
    type DnsDryRunResult,
    type DnsServerReference,
  } from '$lib/services/dns-config';
  import { getProxyConfig, listBuiltinRuleSets, saveProxyConfigDns, setProxyConfigDnsPreference } from '$lib/services/config';
  import { inspectEndpointPolicies } from '$lib/features/endpoints/client';
  import type { EndpointPoliciesInspection } from '$lib/features/endpoints/library';
  import { dnsEndpointOptions, dnsRouteTargetOptions, type DnsRouteTargetOption } from '$lib/services/dns-route-targets';
  import {
    getAppConfig,
    getAppErrorInfo,
    getAppErrorMessage,
    getConfigPolicyGroups,
    getConfigProxyNodes,
    guiDnsLookup,
    guiInspectDnsEffectiveConfig,
    updateAppConfigWithOutcome,
    type DnsEffectiveConfigInspection,
  } from '$lib/services/core';
  import type { ProxyConfig, ProxyDnsPreference } from '$lib/types/domain';
  import { compactConfigValue, effectiveConfigDiff } from '$lib/services/config-diff';
  import { getGuiTunStatus } from '$lib/services/tun';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { ruleSetSignal } from '$lib/services/rule-set-signal.svelte';
  import { store } from '$lib/services/store.svelte';
  import type { DnsKernelCompatibility } from '$lib/services/dns-config';
  import type { DnsAddressFamilyPolicy, DnsConfig, DnsDispatchConfig, DnsMode, DnsPolicyConfig, DnsServerConfig, DnsServerType, DnsSettingsDraft, DnsSettingsInput } from '$lib/types/dns';

  let loading = $state(true);
  let saving = $state(false);
  let error = $state('');
  let errorCode = $state<string | undefined>(undefined);
  let saveResult = $state<'applied' | 'pending' | null>(null);

  let source = $state<DnsSettingsInput | null>(null);
  let draft = $state<DnsSettingsDraft | null>(null);
  let jsonDialogOpen = $state(false);
  let nativeJson = $state('');
  let nativeError = $state('');
  let serverDialogOpen = $state(false);
  let editingServerName = $state<string | null>(null);
  let serverNameDraft = $state('');
  let serverDraft = $state<DnsServerConfig>(createDnsServer('udp'));
  let serverDialogError = $state('');
  let dispatchDialogOpen = $state(false);
  let editingDispatchIndex = $state<number | null>(null);
  let dispatchEditorMode = $state<'form' | 'json'>('form');
  let dispatchConditionDraft = $state('');
  let dispatchConditionType = $state('domain');
  let dispatchConditionValuesDraft = $state('');
  let dispatchConditionTagDraft = $state('');
  let dispatchConditionBase = $state<Record<string, unknown>>({});
  let dispatchServerDraft = $state('');
  let dispatchDialogError = $state('');
  let compatibility = $state<DnsKernelCompatibility>({ status: 'unknown' });
  let ruleSetOptions = $state<EffectiveRuleSetOption[]>([]);
  let ruleSetReferencesKnown = $state(false);
  let ruleSetReferenceError = $state('');
  let routeTargetOptions = $state<DnsRouteTargetOption[]>([]);
  let activeProfile = $state<ProxyConfig | null>(null);
  let proxyOwnDns = $state<DnsConfig | null>(null);
  let clientDnsCustomized = $state(false);
  let resettingClientToDefault = $state(false);
  let editorScope = $state<'client' | 'proxy'>('client');
  let dnsPanelTab = $state<'dns' | 'hosts'>('dns');
  let creatingProxyDns = $state(false);
  let scopeSwitchNotice = $state('');
  let userEndpoints = $state<unknown[]>([]);
  let policyInspection = $state<EndpointPoliciesInspection | null>(null);
  let profileDnsName = $state('');
  let routeTargetsKnown = $state(false);
  let removeServerDialogOpen = $state(false);
  let removingServerName = $state<string | null>(null);
  let removingServerRefs = $state<DnsServerReference[]>([]);
  let removeServerReplacement = $state('');
  let removeServerError = $state('');
  let pendingTypeSwitch = $state<{ nextType: DnsServerType; lostDetour: string } | null>(null);
  let queryDomain = $state('');
  let queryRecordType = $state<'BOTH' | 'A' | 'AAAA'>('BOTH');
  let queryDialogOpen = $state(false);
  let dryRunResult = $state<DnsDryRunResult | null>(null);
  let liveLookupLoading = $state(false);
  let liveLookupError = $state('');
  let liveLookupResult = $state<Record<string, unknown> | null>(null);
  let clientSourceCache = $state<DnsSettingsInput | null>(null);
  let advancedOpen = $state(false);
  let excludeDomainsOpen = $state(false);
  let scopeInitialized = false;
  let effectiveDialogOpen = $state(false);
  let effectiveLoading = $state(false);
  let effectiveError = $state('');
  let effectiveInspection = $state<DnsEffectiveConfigInspection | null>(null);
  let automaticAddressFamilyPolicy = $state<DnsAddressFamilyPolicy>('prefer_ipv4');
  let acceptedDraft = $state.raw<DnsSettingsDraft | null>(null);
  let readNotice = $state<string | null>(null);
  let alive = true, readGeneration = 0, dnsReferenceGeneration = 0;
  // Creating an override or reverting to automatic DNS changes ownership even with identical values.
  const dirty = $derived(draft !== null && (
    creatingProxyDns || resettingClientToDefault || settingsDraftKey(draft) !== settingsDraftKey(acceptedDraft)
  ));
  $effect(() => {
    if (saving || saveResult !== 'applied') return;
    if (dirty) {
      saveResult = null;
      return;
    }
    const timer = setTimeout(() => { saveResult = null; }, 1800);
    return () => clearTimeout(timer);
  });

  function acceptDraft(next: DnsSettingsDraft) {
    draft = cloneDnsValue(next); acceptedDraft = cloneDnsValue(next);
    nativeJson = JSON.stringify(next.dns, null, 2); readNotice = null;
  }
  function discardDraft() {
    if (acceptedDraft) draft = cloneDnsValue(acceptedDraft);
    nativeJson = draft ? JSON.stringify(draft.dns, null, 2) : '';
    resettingClientToDefault = false;
    creatingProxyDns = false;
    scopeSwitchNotice = '';
    jsonDialogOpen = false; serverDialogOpen = false; dispatchDialogOpen = false;
    error = ''; errorCode = undefined; nativeError = ''; readNotice = null;
  }
  onDestroy(() => { alive = false; readGeneration++; });


  const ruleSetTags = $derived(new Set(ruleSetOptions.map((option) => option.tag)));
  const routeTargetTags = $derived(new Set(routeTargetOptions.map((option) => option.tag)));
  const endpointDnsInjections = $derived(extractEndpointDnsInjections(userEndpoints));
  const proxyReadOnly = $derived(editorScope === 'proxy' && Boolean(activeProfile?.managedSource));
  const profileDnsPreference = $derived<ProxyDnsPreference>(activeProfile?.dnsPreference ?? 'auto');
  const profileHasOwnDns = $derived(
    Boolean(proxyOwnDns) || Boolean(activeProfile?.capabilities?.featureKeys?.includes('dns')),
  );
  const effectiveDnsSource = $derived.by(() => {
    if (!activeProfile) return clientDnsCustomized ? 'client_override' : 'client_fallback';
    if (profileDnsPreference === 'use-client') return 'client_forced';
    if (profileDnsPreference === 'use-profile') {
      return profileHasOwnDns ? 'profile_forced' : 'client_fallback';
    }
    if (clientDnsCustomized) return 'client_override';
    if (profileHasOwnDns) return 'profile_default';
    return 'client_fallback';
  });
  const effectiveScope = $derived<'proxy' | 'client'>(
    effectiveDnsSource === 'profile_forced' || effectiveDnsSource === 'profile_default' ? 'proxy' : 'client',
  );
  const effectiveDnsSourceLabel = $derived.by(() => {
    switch (effectiveDnsSource) {
      case 'client_forced':
      case 'client_override':
        return '客户端 DNS';
      case 'profile_forced':
      case 'profile_default':
        return activeProfile?.name ?? '订阅 DNS';
      default:
        return '客户端默认';
    }
  });
  const proxySealedWithDns = $derived(
    editorScope === 'proxy' && Boolean(activeProfile?.managedSource?.sealed) && profileHasOwnDns,
  );
  const proxyInheriting = $derived(
    editorScope === 'proxy' && Boolean(activeProfile) && !profileHasOwnDns && !creatingProxyDns,
  );
  const serverReachabilityWarning = $derived(checkWireGuardDnsReachability(serverDraft, userEndpoints));
  const issues = $derived(draft && !proxyInheriting ? validateDnsDraft(draft, {
    ruleSetTags: ruleSetReferencesKnown ? ruleSetTags : undefined,
    routeTargetTags: routeTargetsKnown ? routeTargetTags : undefined,
    features: compatibility.features,
    limitations: compatibility.limitations,
  }) : []);
  const classifiedLimitations = $derived(classifyDnsLimitations(compatibility.limitations));
  let copiedLimitations = $state(false);
  async function copyLimitationsDiagnostic() {
    const text = formatDnsLimitationsDiagnostic(compatibility.limitations);
    if (!text) return;
    try {
      await navigator.clipboard?.writeText(text);
      copiedLimitations = true;
      setTimeout(() => { copiedLimitations = false; }, 1800);
    } catch {
      copiedLimitations = false;
    }
  }
  const errors = $derived(issues.filter((issue) => issue.severity === 'error'));
  const warnings = $derived(issues.filter((issue) => issue.severity === 'warning'));
  const danglingRuleTags = $derived(draft && ruleSetReferencesKnown ? draft.dns.dispatch.flatMap((rule) => {
    const condition = rule.condition;
    const rawTag = condition.type === 'rule_set' ? condition.tag : condition.rule_set;
    const tag = typeof rawTag === 'string' ? rawTag.trim() : '';
    return tag && !ruleSetTags.has(tag) ? [tag] : [];
  }).filter((tag, index, items) => items.indexOf(tag) === index) : []);
  const effectiveDiff = $derived(effectiveInspection
    ? effectiveConfigDiff(
        effectiveInspection.baseConfig,
        effectiveInspection.effectiveConfig,
        effectiveInspection.sources,
      )
    : []);
  const usesSystemDns = $derived(draft
    ? Object.values(draft.dns.servers).some((server) => server.type === 'system')
    : false);
  const serverNames = $derived(draft ? Object.keys(draft.dns.servers) : []);
  const directNodeServerNames = $derived(draft
    ? serverNames.filter((name) => !draft?.dns.servers[name]?.detour)
    : []);
  const hasDnsDetour = $derived(draft
    ? Object.values(draft.dns.servers).some((server) => Boolean(server.detour?.trim()))
    : false);
  const addressFamilyPolicy = $derived(draft ? getDnsAddressFamilyPolicy(draft.dns) : 'prefer_ipv4');
  const serverTypeOptions: Array<{ value: DnsServerType; label: string }> = [
    { value: 'udp', label: 'UDP' },
    { value: 'doh', label: 'DoH' },
    { value: 'dot', label: 'DoT' },
    { value: 'doq', label: 'DoQ' },
    { value: 'system', label: 'system' },
  ];
  const addressFamilyOptions: Array<{
    value: DnsAddressFamilyPolicy;
    label: string;
  }> = [
    { value: 'prefer_ipv4', label: '双栈 · IPv4 优先' },
    { value: 'prefer_ipv6', label: '双栈 · IPv6 优先' },
    { value: 'ipv4_only', label: '仅 IPv4' },
    { value: 'ipv6_only', label: '仅 IPv6' },
  ];
  const dispatchConditionOptions = [
    { value: 'domain', label: '域名后缀', placeholder: 'example.com' },
    { value: 'domain_exact', label: '精确域名', placeholder: 'login.example.com' },
    { value: 'domain_keyword', label: '域名关键字', placeholder: 'internal' },
    { value: 'domain_regex', label: '域名正则', placeholder: '(?i)^api\\.example\\.com$' },
    { value: 'rule_set', label: '规则集', placeholder: 'AI-Suite' },
  ] as const;
  const unsetSelection = '__znet_unset__';

  function dnsDetourLabel(detour?: string): string {
    if (!detour) return '直接连接';
    if (detour === DNS_DETOUR_ROUTE_FINAL) return '跟随默认出站';
    if (detour === 'block') return '阻断';
    return routeTargetOptions.find((option) => option.tag === detour)?.label ?? detour;
  }
  type PolicyServerField = 'node_server' | 'direct_server';
  type PolicyFallbackField = 'fallback_servers' | 'node_fallback_servers' | 'direct_fallback_servers';
  type ReverseMappingField = 'max_entries' | 'max_domains_per_address' | 'max_ttl_seconds';

  function cloneDnsValue<T>(value: T): T {
    return JSON.parse(JSON.stringify(value)) as T;
  }

  function isFormConditionType(value: unknown): value is (typeof dispatchConditionOptions)[number]['value'] {
    return typeof value === 'string' && dispatchConditionOptions.some((option) => option.value === value);
  }

  function loadDispatchConditionForm(condition: Record<string, unknown>) {
    let type = condition.type;
    let values = condition.values;
    let tag = condition.tag;
    let base = cloneDnsValue(condition);

    if (!isFormConditionType(type)) {
      const legacyType = dispatchConditionOptions.find((option) => Object.hasOwn(condition, option.value))?.value;
      if (!legacyType) return false;
      type = legacyType;
      if (legacyType === 'rule_set') tag = condition[legacyType];
      else values = condition[legacyType];
      base = {};
    }

    if (!isFormConditionType(type)) return false;
    if (type === 'rule_set') {
      if (typeof tag !== 'string') return false;
      dispatchConditionTagDraft = tag;
      dispatchConditionValuesDraft = '';
    } else {
      if (!Array.isArray(values) || values.some((value) => typeof value !== 'string')) return false;
      dispatchConditionValuesDraft = values.join('\n');
      dispatchConditionTagDraft = '';
    }
    dispatchConditionType = type;
    dispatchConditionBase = base;
    return true;
  }

  function buildDispatchConditionFromForm(): Record<string, unknown> {
    const condition = cloneDnsValue(dispatchConditionBase);
    delete condition.values;
    delete condition.tag;
    delete condition.items;
    for (const option of dispatchConditionOptions) delete condition[option.value];
    condition.type = dispatchConditionType;
    if (dispatchConditionType === 'rule_set') {
      const tag = dispatchConditionTagDraft.trim();
      if (!tag || !ruleSetTags.has(tag)) throw new Error('请选择最终有效配置中的规则集');
      condition.tag = tag;
      return condition;
    }
    const values = dispatchConditionValuesDraft
      .split('\n')
      .map((value) => value.trim())
      .filter(Boolean);
    if (values.length === 0) throw new Error('请至少输入一个匹配值');
    condition.values = values;
    return condition;
  }

  function dispatchConditionSummary(condition: Record<string, unknown>): string {
    const labels: Record<string, string> = {
      domain: '域名',
      domain_exact: '精确域名',
      domain_keyword: '域名关键字',
      domain_regex: '域名正则',
      ip: 'IP / CIDR',
      geoip: 'GeoIP',
      sni: 'SNI',
      inbound: '入站',
      rule_set: '规则集',
      and: '同时满足',
      or: '满足任一',
      not: '排除',
    };
    const explicitType = typeof condition.type === 'string' ? condition.type : '';
    const type = explicitType || dispatchConditionOptions.find((option) => Object.hasOwn(condition, option.value))?.value || '';
    if (type === 'rule_set') {
      const tag = String(condition.tag ?? condition.rule_set ?? '').trim();
      const name = ruleSetOptions.find((option) => option.tag === tag)?.name;
      return `${labels[type]} · ${name || tag || '未选择'}`;
    }
    if (type === 'and' || type === 'or') {
      const items = condition.items ?? condition.conditions ?? condition.values;
      const count = Array.isArray(items) ? items.length : 0;
      return `${labels[type]} · ${count ? `${count} 个` : '多个'}条件`;
    }
    if (type === 'not') return labels[type];
    const rawValues = explicitType ? condition.values : condition[type];
    if (Array.isArray(rawValues)) {
      const values = rawValues.filter((value): value is string => typeof value === 'string');
      const visible = values.slice(0, 2).join('、');
      const more = values.length > 2 ? ` 等 ${values.length} 项` : '';
      return `${labels[type] ?? '匹配条件'} · ${visible || '未填写'}${more}`;
    }
    return labels[type] ?? '高级条件';
  }

  function ruleSetSourceLabel(ruleSetSource: EffectiveRuleSetOption['source']): string {
    return ({
      builtin: '内置',
      remote: '远端',
      local: '本地',
    } as const)[ruleSetSource];
  }

  function limitationLabel(code: string): string {
    return describeDnsLimitation(code).title;
  }

  function changeDispatchConditionType(value: string) {
    if (!isFormConditionType(value)) return;
    dispatchConditionType = value;
    dispatchConditionBase = {};
    dispatchDialogError = '';
  }

  function switchDispatchEditorMode(mode: 'form' | 'json') {
    if (mode === dispatchEditorMode) return;
    dispatchDialogError = '';
    if (mode === 'json') {
      try {
        dispatchConditionDraft = JSON.stringify(buildDispatchConditionFromForm(), null, 2);
        dispatchEditorMode = 'json';
      } catch (cause) {
        dispatchDialogError = cause instanceof Error ? cause.message : '表单条件无效';
      }
      return;
    }
    try {
      const parsed = JSON.parse(dispatchConditionDraft);
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('分流条件必须是 JSON 对象');
      if (!loadDispatchConditionForm(parsed as Record<string, unknown>)) {
        throw new Error('该条件包含复合或暂不支持的结构，请继续使用 JSON 模式');
      }
      dispatchEditorMode = 'form';
    } catch (cause) {
      dispatchDialogError = cause instanceof Error ? cause.message : '分流条件不是有效的 JSON 对象';
    }
  }

  function touch() {
    if (draft) draft = JSON.parse(JSON.stringify(draft)) as DnsSettingsDraft;
    resettingClientToDefault = false;
    error = '';
    errorCode = undefined;
    nativeError = '';
  }

  function syncNativeJson() {
    if (draft) nativeJson = JSON.stringify(draft.dns, null, 2);
    nativeError = '';
  }

  function openJsonEditor() {
    syncNativeJson();
    jsonDialogOpen = true;
    error = '';
    errorCode = undefined;
  }

  function closeJsonEditor() {
    jsonDialogOpen = false;
    nativeError = '';
  }

  function applyNativeJson() {
    if (!draft) return;
    let parsed: unknown;
    try {
      parsed = JSON.parse(nativeJson);
    } catch (cause) {
      nativeError = cause instanceof Error ? cause.message : 'JSON 格式无效';
      return;
    }
    const config = parseDnsConfig(parsed);
    if (!config) {
      nativeError = '必须提供有效的 DNS 对象，至少包含 servers 和 default_server';
      return;
    }
    draft = readDnsSettings({
      config,
      dnsHijack: draft.dnsHijack,
    });
    nativeJson = JSON.stringify(draft.dns, null, 2);
    resettingClientToDefault = false;
    error = '';
    nativeError = '';
    jsonDialogOpen = false;
  }

  async function load() {
    const generation = ++readGeneration;
    const referenceGeneration = ++dnsReferenceGeneration;
    const read = captureSettingsDraftRead(acceptedDraft, draft);
    loading = true;
    ruleSetReferenceError = '';
    error = '';
    errorCode = undefined;
    try {
      const config = getAppConfig();
      const [result, kernelCompatibility, tunStatus, refs] = await Promise.all([
        loadGlobalDnsSettings(config),
        getDnsKernelCompatibility(),
        getGuiTunStatus().catch(() => null),
        loadDnsReferences(config),
      ]);
      if (!alive || generation !== readGeneration) return false;
      if (dirty || !canAcceptSettingsDraftRead(read, acceptedDraft, draft)) {
        readNotice = '来源已刷新，未覆盖未保存草稿；请继续编辑或明确放弃。';
        return false;
      }
      automaticAddressFamilyPolicy = recommendedDnsAddressFamily(
        tunStatus?.ipv4Egress.availability ?? 'unknown',
        tunStatus?.ipv6Egress.availability ?? 'unknown',
      );
      const clientDraft = result.source.config
        ? result.draft
        : {
            ...result.draft,
            dns: createRecommendedDnsConfig(
              result.draft.mode === 'fake_ip' ? 'fake_ip' : 'real',
              { features: kernelCompatibility.features, addressFamily: automaticAddressFamilyPolicy },
            ),
          };
      clientSourceCache = result.source;
      clientDnsCustomized = result.dnsCustomized;
      resettingClientToDefault = false;
      compatibility = kernelCompatibility;
      if (referenceGeneration === dnsReferenceGeneration) acceptDnsReferences(refs);

      const urlScope = typeof window !== 'undefined' ? new URLSearchParams(window.location.search).get('scope') : null;
      const requestedScope = store.preferredDnsScope ?? (urlScope === 'proxy' ? 'proxy' : urlScope === 'client' ? 'client' : null);
      if (store.preferredDnsScope) store.preferredDnsScope = null;
      const loadedPreference = refs.activeProfile?.dnsPreference ?? 'auto';
      const loadedHasProxyDns = Boolean(refs.proxyDns)
        || Boolean(refs.activeProfile?.capabilities?.featureKeys?.includes('dns'));
      const loadedEffectiveIsProxy = Boolean(refs.activeProfile)
        && loadedHasProxyDns
        && (loadedPreference === 'use-profile' || (loadedPreference === 'auto' && !result.dnsCustomized));
      // Default to whichever scope is actually in effect for the active profile
      // so users land directly on the live DNS settings.
      const initialScope: 'client' | 'proxy' =
        requestedScope === 'proxy' && refs.activeProfile
          ? 'proxy'
          : requestedScope === 'client'
            ? 'client'
            : !scopeInitialized
              ? (loadedEffectiveIsProxy ? 'proxy' : 'client')
              : (editorScope === 'proxy' && refs.activeProfile ? 'proxy' : 'client');
      scopeInitialized = true;
      editorScope = initialScope;
      creatingProxyDns = false;
      scopeSwitchNotice = '';

      if (initialScope === 'proxy' && refs.proxyDns) {
        const proxyDraft = readDnsSettings({ config: refs.proxyDns, dnsHijack: result.source.dnsHijack });
        source = { config: refs.proxyDns, dnsHijack: result.source.dnsHijack };
        acceptDraft(proxyDraft);
        nativeJson = JSON.stringify(refs.proxyDns, null, 2);
      } else {
        source = result.source;
        acceptDraft(clientDraft);
        nativeJson = JSON.stringify(result.source.config ?? clientDraft.dns, null, 2);
      }
      jsonDialogOpen = false;
      nativeError = '';
      saveResult = null;
      return true;
    } catch (cause) {
      if (!alive || generation !== readGeneration) return false;
      const info = getAppErrorInfo(cause, '加载 DNS 配置失败');
      errorCode = info.code;
      error = getAppErrorMessage(cause, info.message);
      return false;
    } finally {
      if (alive && generation === readGeneration) loading = false;
    }
  }

  function changeMode(mode: DnsMode) {
    if (!draft) return;
    const next = setDnsMode(draft, mode, source?.config ? {} : {
      features: compatibility.features,
      addressFamily: automaticAddressFamilyPolicy,
    });
    // A profile can change its DNS answer mode, but only the client owns system DNS capture.
    if (editorScope === 'proxy') next.dnsHijack = draft.dnsHijack;
    draft = next;
    resettingClientToDefault = false;
    error = '';
  }

  function changeDefaultServer(value: string) {
    if (!draft) return;
    draft.dns.default_server = value;
    touch();
  }

  async function refreshDnsReferences() {
    const generation = readGeneration;
    const request = ++dnsReferenceGeneration;
    const current = () => alive && generation === readGeneration && request === dnsReferenceGeneration;
    try {
      const refs = await loadDnsReferences(getAppConfig());
      if (current()) acceptDnsReferences(refs);
    } catch (cause) {
      if (!current()) return;
      profileDnsName = '';
      routeTargetsKnown = false;
      routeTargetOptions = [];
      ruleSetReferencesKnown = false;
      ruleSetReferenceError = getAppErrorMessage(cause, '读取规则集引用失败');
    }
  }

  function manageRuleSets() {
    if (dnsNavigation) {
      const sourceKey = dnsNavigation.current?.key;
      dnsNavigation.open('rules');
      // A denied dirty/busy transition keeps its editor and original draft.
      if (dnsNavigation.current?.key !== sourceKey) {
        serverDialogOpen = false; dispatchDialogOpen = false; jsonDialogOpen = false;
      }
    } else store.openTab('rules');
  }

  function resetToAutomaticDefault() {
    if (!draft) return;
    const resetMode = draft.mode === 'fake_ip' ? 'fake_ip' : 'real';
    draft.dns = createRecommendedDnsConfig(resetMode, {
      features: compatibility.features,
      addressFamily: automaticAddressFamilyPolicy,
    });
    if (editorScope === 'client' && draft.mode === 'fake_ip') {
      draft.dnsHijack = compatibility.features?.tunDnsSystemAuto.state !== 'unsupported';
    }
    touch();
    if (editorScope === 'client') {
      resettingClientToDefault = true;
    }
  }

  function disableDnsHijackForCompatibility() {
    if (!draft) return;
    draft.dnsHijack = false;
    touch();
  }

  function switchScope(nextScope: 'client' | 'proxy') {
    if (saving || nextScope === editorScope) return;
    if (nextScope === 'proxy' && !activeProfile) return;
    if (dirty) {
      scopeSwitchNotice = '当前作用域有未保存修改；请先保存或放弃当前草稿再切换作用域。';
      return;
    }
    scopeSwitchNotice = '';
    editorScope = nextScope;
    creatingProxyDns = false;
    saveResult = null;
    error = '';
    errorCode = undefined;
    dryRunResult = null;
    if (nextScope === 'proxy') {
      if (proxyOwnDns) {
        const nextDraft = readDnsSettings({ config: proxyOwnDns, dnsHijack: clientSourceCache?.dnsHijack ?? false });
        source = { config: proxyOwnDns, dnsHijack: clientSourceCache?.dnsHijack ?? false };
        acceptDraft(nextDraft);
      } else if (clientSourceCache) {
        const inherited = readDnsSettings(clientSourceCache);
        source = clientSourceCache;
        acceptDraft(inherited);
      }
    } else if (clientSourceCache) {
      const clientDraft = readDnsSettings(clientSourceCache);
      source = clientSourceCache;
      acceptDraft(clientDraft);
    }
  }

  function createProxyOwnDns() {
    if (!activeProfile || proxyReadOnly) return;
    const base = clientSourceCache ? readDnsSettings(clientSourceCache) : draft ?? readDnsSettings({});
    creatingProxyDns = true;
    draft = cloneDnsValue(base);
    nativeJson = JSON.stringify(draft.dns, null, 2);
    error = '';
  }

  async function changeProfileDnsPreference(nextPref: ProxyDnsPreference) {
    if (!activeProfile || saving || nextPref === profileDnsPreference) return;
    if (dirty) {
      scopeSwitchNotice = '当前作用域有未保存修改；请先保存或放弃当前草稿再切换 DNS 来源策略。';
      return;
    }
    saving = true;
    scopeSwitchNotice = '';
    error = '';
    errorCode = undefined;
    saveResult = null;
    try {
      const [updated, outcome] = await setProxyConfigDnsPreference({
        configId: activeProfile.id,
        expectedRevision: activeProfile.revision,
        preference: nextPref,
      });
      if (!alive) return;
      activeProfile = updated;
      const updatedRawDns = (updated.content as { runtime?: { dns?: unknown } } | undefined)?.runtime?.dns;
      proxyOwnDns = parseDnsConfig(updatedRawDns);
      profileDnsName = (updatedRawDns != null || Boolean(updated.capabilities?.featureKeys?.includes('dns')))
        ? updated.name
        : '';
      saveResult = outcome?.status === 'succeeded' ? 'applied' : 'pending';
    } catch (cause) {
      const info = getAppErrorInfo(cause, '切换当前配置的 DNS 来源策略失败');
      errorCode = info.code;
      error = getAppErrorMessage(cause, info.message);
      if (activeProfile) {
        const refreshed = await getProxyConfig(activeProfile.id).catch(() => null);
        if (alive && refreshed) activeProfile = refreshed;
      }
    } finally {
      saving = false;
    }
  }

  function runDryRun() {
    if (!draft) return;
    const host = queryDomain.trim();
    if (!host) return;
    dryRunResult = simulateDnsDispatch(draft.dns, host);
  }

  async function runLiveLookup() {
    const host = queryDomain.trim();
    if (!host || liveLookupLoading) return;
    liveLookupLoading = true;
    liveLookupError = '';
    liveLookupResult = null;
    try {
      liveLookupResult = await guiDnsLookup(host, queryRecordType);
    } catch (cause) {
      liveLookupError = getAppErrorMessage(cause, '运行中内核 DNS 查询失败');
    } finally {
      liveLookupLoading = false;
    }
  }

  async function openEffectiveConfig() {
    if (!draft) return;
    effectiveDialogOpen = true;
    effectiveLoading = true;
    effectiveError = '';
    effectiveInspection = null;
    try {
      const input = JSON.parse(JSON.stringify({
        config: draft.dns,
        dnsHijack: draft.dnsHijack,
        configId: activeProfile?.id ?? null,
        scope: editorScope,
        restoreInherit: proxyInheriting,
        dnsCustomized: editorScope === 'client'
          ? (dirty ? !resettingClientToDefault : clientDnsCustomized)
          : clientDnsCustomized,
        dnsPreference: editorScope === 'proxy' && !proxyInheriting && dirty
          ? 'use-profile'
          : profileDnsPreference,
      })) as DnsSettingsInput & {
        configId?: string | null;
        scope?: 'proxy' | 'client';
        restoreInherit?: boolean;
        dnsCustomized?: boolean;
        dnsPreference?: ProxyDnsPreference;
      };
      effectiveInspection = await guiInspectDnsEffectiveConfig(input);
    } catch (cause) {
      effectiveError = getAppErrorMessage(cause, '生成最终有效配置失败');
    } finally {
      effectiveLoading = false;
    }
  }

  function changeAddressFamilyPolicy(value: string) {
    if (!draft) return;
    const option = addressFamilyOptions.find((candidate) => candidate.value === value);
    if (!option) return;
    draft.dns = setDnsAddressFamilyPolicy(draft.dns, option.value);
    touch();
  }

  function ensurePolicy(): DnsPolicyConfig | null {
    if (!draft) return null;
    draft.dns.policy ??= {};
    return draft.dns.policy;
  }

  function changePolicyTimeout(value: string) {
    const policy = ensurePolicy();
    if (!policy) return;
    policy.timeout_ms = value ? Number(value) : undefined;
    touch();
  }

  function changeServerTimeout(name: string, value: string) {
    const policy = ensurePolicy();
    if (!policy) return;
    const timeouts = { ...(policy.server_timeout_ms ?? {}) };
    if (value) timeouts[name] = Number(value);
    else delete timeouts[name];
    policy.server_timeout_ms = Object.keys(timeouts).length > 0 ? timeouts : undefined;
    touch();
  }

  function changePolicyServer(field: PolicyServerField, value: string) {
    const policy = ensurePolicy();
    if (!policy) return;
    policy[field] = value === unsetSelection ? undefined : value;
    touch();
  }

  function policyPrimaryFor(field: PolicyFallbackField): string | undefined {
    if (!draft?.dns.policy) return undefined;
    if (field === 'fallback_servers') return draft.dns.default_server;
    if (field === 'node_fallback_servers') return draft.dns.policy.node_server;
    if (field === 'direct_fallback_servers') return draft.dns.policy.direct_server;
    return undefined;
  }

  function addPolicyFallback(field: PolicyFallbackField) {
    const policy = ensurePolicy();
    if (!policy) return;
    const current = policy[field] ?? [];
    const primary = policyPrimaryFor(field);
    const options = field === 'node_fallback_servers' ? directNodeServerNames : serverNames;
    const candidate = options.find((name) => name !== primary && !current.includes(name));
    if (!candidate) {
      error = '没有可添加的 DNS 回退服务器';
      return;
    }
    policy[field] = [...current, candidate];
    touch();
  }

  function changePolicyFallback(field: PolicyFallbackField, index: number, value: string) {
    const policy = ensurePolicy();
    if (!policy) return;
    const values = [...(policy[field] ?? [])];
    values[index] = value;
    policy[field] = values;
    touch();
  }

  function movePolicyFallback(field: PolicyFallbackField, index: number, direction: -1 | 1) {
    const policy = ensurePolicy();
    if (!policy) return;
    const values = [...(policy[field] ?? [])];
    const target = index + direction;
    if (target < 0 || target >= values.length) return;
    [values[index], values[target]] = [values[target], values[index]];
    policy[field] = values;
    touch();
  }

  function removePolicyFallback(field: PolicyFallbackField, index: number) {
    const policy = ensurePolicy();
    if (!policy) return;
    policy[field] = (policy[field] ?? []).filter((_, current) => current !== index);
    touch();
  }

  function changeRejectedCidrs(value: string) {
    const policy = ensurePolicy();
    if (!policy) return;
    policy.reject_address_cidrs = value.split('\n').map((item) => item.trim()).filter(Boolean);
    touch();
  }

  function toggleReverseMapping(enabled: boolean) {
    if (!draft) return;
    draft.dns.reverse_mapping = enabled
      ? draft.dns.reverse_mapping ?? {
          max_entries: 1024,
          max_domains_per_address: 8,
          max_ttl_seconds: 300,
        }
      : undefined;
    touch();
  }

  function changeReverseMapping(field: ReverseMappingField, value: string) {
    if (!draft?.dns.reverse_mapping) return;
    draft.dns.reverse_mapping[field] = Number(value);
    touch();
  }

  function applyServerDraftType(type: DnsServerType) {
    const previous = serverDraft;
    const next = createDnsServer(type);
    if (type !== 'system' && previous.type !== 'system') {
      next.host = previous.host;
      next.bootstrap = previous.bootstrap;
      next.server_name = previous.server_name;
      if (type !== 'doq') next.detour = previous.detour;
    }
    pendingTypeSwitch = null;
    serverDraft = next;
  }

  function changeServerDraftType(type: DnsServerType) {
    if (type === serverDraft.type) return;
    if ((type === 'doq' || type === 'system') && serverDraft.detour?.trim()) {
      pendingTypeSwitch = { nextType: type, lostDetour: serverDraft.detour.trim() };
      return;
    }
    applyServerDraftType(type);
  }

  function nextServerName() {
    if (!draft) return;
    let index = 1;
    let name = 'server';
    while (Object.hasOwn(draft.dns.servers, name)) name = `server-${++index}`;
    return name;
  }

  function openAddServer() {
    serverDialogError = '';
    pendingTypeSwitch = null;
    editingServerName = null;
    serverNameDraft = nextServerName() ?? 'server';
    serverDraft = createDnsServer('udp');
    serverDialogOpen = true;
  }

  function openEditServer(name: string) {
    if (!draft) return;
    serverDialogError = '';
    pendingTypeSwitch = null;
    editingServerName = name;
    serverNameDraft = name;
    serverDraft = cloneDnsValue(draft.dns.servers[name]);
    serverDialogOpen = true;
  }

  function closeServerDialog() {
    serverDialogOpen = false;
    serverDialogError = '';
    pendingTypeSwitch = null;
  }

  function saveServerDialog() {
    if (!draft) return;
    const nextName = serverNameDraft.trim();
    if (!nextName) {
      serverDialogError = '请输入服务器名称';
      return;
    }
    if (nextName !== editingServerName && Object.hasOwn(draft.dns.servers, nextName)) {
      serverDialogError = `服务器“${nextName}”已存在`;
      return;
    }
    if (serverDraft.type !== 'system' && !serverDraft.host?.trim()) {
      serverDialogError = '请输入服务器 Host';
      return;
    }
    if (serverDraft.type === 'system' || serverDraft.type === 'doq') delete serverDraft.detour;
    else if (serverDraft.detour) serverDraft.detour = serverDraft.detour.trim() || undefined;

    try {
      if (editingServerName && nextName !== editingServerName) {
        draft.dns = renameDnsServer(draft.dns, editingServerName, nextName);
      }
      draft.dns.servers[nextName] = cloneDnsValue(serverDraft);
      if (!draft.dns.default_server) draft.dns.default_server = nextName;
      if (serverDraft.detour?.trim() && !draft.dns.policy?.node_server) {
        advancedOpen = true;
      }
      touch();
      serverDialogOpen = false;
      editingServerName = null;
    } catch (cause) {
      serverDialogError = getAppErrorMessage(cause, '保存服务器失败');
    }
  }

  function describeServer(server: DnsServerConfig) {
    if (server.type === 'system') return '系统解析器';
    const endpoint = `${server.host || '未设置 Host'}${server.port ? `:${server.port}` : ''}`;
    const address = server.type === 'doh' ? `${endpoint}${server.path || '/dns-query'}` : endpoint;
    if (!server.detour) return address;
    const detour = server.detour === DNS_DETOUR_ROUTE_FINAL ? '默认出站' : server.detour;
    return `${address} · ${detour}`;
  }

  function removeServer(name: string) {
    if (!draft || saving) return;
    const remaining = Object.keys(draft.dns.servers).filter((key) => key !== name);
    if (remaining.length === 0) {
      error = '至少保留一个 DNS 服务器';
      return;
    }
    const refs = collectDnsServerReferences(draft.dns, name);
    removingServerName = name;
    removingServerRefs = refs;
    removeServerReplacement = remaining[0] ?? '';
    removeServerError = '';
    removeServerDialogOpen = true;
  }

  function cancelRemoveServer() {
    removeServerDialogOpen = false;
    removingServerName = null;
    removingServerRefs = [];
    removeServerError = '';
  }

  function confirmRemoveServer() {
    if (!draft || !removingServerName) return;
    try {
      draft.dns = removeDnsServerAtomically(
        draft.dns,
        removingServerName,
        removingServerRefs.length > 0 ? removeServerReplacement : undefined,
      );
      touch();
      cancelRemoveServer();
    } catch (cause) {
      removeServerError = getAppErrorMessage(cause, '删除 DNS 服务器失败');
    }
  }

  function renameServer(name: string) {
    openEditServer(name);
  }

  function openAddDispatch() {
    if (!draft) return;
    editingDispatchIndex = null;
    const condition = { type: 'domain', values: ['example.com'] };
    loadDispatchConditionForm(condition);
    dispatchConditionDraft = JSON.stringify(condition, null, 2);
    dispatchEditorMode = 'form';
    dispatchServerDraft = draft.dns.default_server || serverNames[0] || '';
    dispatchDialogError = '';
    dispatchDialogOpen = true;
  }

  function openEditDispatch(index: number) {
    if (!draft) return;
    const rule = draft.dns.dispatch[index];
    if (!rule) return;
    editingDispatchIndex = index;
    dispatchConditionDraft = JSON.stringify(rule.condition, null, 2);
    dispatchEditorMode = loadDispatchConditionForm(rule.condition) ? 'form' : 'json';
    dispatchServerDraft = rule.server;
    dispatchDialogError = '';
    dispatchDialogOpen = true;
  }

  function closeDispatchDialog() {
    dispatchDialogOpen = false;
    dispatchDialogError = '';
  }

  function saveDispatchDialog() {
    if (!draft) return;
    try {
      const condition = dispatchEditorMode === 'form'
        ? buildDispatchConditionFromForm()
        : JSON.parse(dispatchConditionDraft);
      if (!condition || typeof condition !== 'object' || Array.isArray(condition)) {
        throw new Error('分流条件必须是有效的 JSON 对象');
      }
      if (!dispatchServerDraft || !Object.hasOwn(draft.dns.servers, dispatchServerDraft)) {
        dispatchDialogError = '请选择有效的 DNS 服务器';
        return;
      }
      const previous = editingDispatchIndex === null
        ? {}
        : cloneDnsValue(draft.dns.dispatch[editingDispatchIndex] ?? {});
      const nextRule: DnsDispatchConfig = {
        ...previous,
        condition: condition as Record<string, unknown>,
        server: dispatchServerDraft,
      };
      if (editingDispatchIndex === null) {
        draft.dns.dispatch.push(nextRule);
      } else {
        draft.dns.dispatch[editingDispatchIndex] = nextRule;
      }
      touch();
      dispatchDialogOpen = false;
      editingDispatchIndex = null;
    } catch (cause) {
      dispatchDialogError = cause instanceof Error ? cause.message : '分流条件必须是有效的 JSON 对象';
    }
  }

  function moveDispatch(index: number, direction: -1 | 1) {
    if (!draft) return;
    const target = index + direction;
    if (target < 0 || target >= draft.dns.dispatch.length) return;
    const rules = [...draft.dns.dispatch];
    [rules[index], rules[target]] = [rules[target], rules[index]];
    draft.dns.dispatch = rules;
    touch();
  }

  function removeDispatch(index: number) {
    if (!draft) return;
    draft.dns.dispatch = draft.dns.dispatch.filter((_, current) => current !== index);
    touch();
  }

  async function save() {
    if (!dirty || !draft || !source || saving || loading || proxyReadOnly || proxyInheriting) return;
    scopeSwitchNotice = '';
    saving = true;
    saveResult = null;
    error = '';
    errorCode = undefined;
    nativeError = '';
    try {
      const submittedKey = settingsDraftKey(draft);
      const nextDraft = cloneDnsValue(draft);
      if (nextDraft.mode === 'fake_ip' && compatibility.status === 'unsupported') {
        throw new Error("当前内核不支持此 DNS 设置，请先更新内核后再应用");
      }
      if (editorScope === 'proxy') {
        if (!activeProfile) throw new Error('当前没有选中的代理配置');
        const validationErrors = validateDnsDraft(nextDraft, {
          ruleSetTags: ruleSetReferencesKnown ? ruleSetTags : undefined,
          routeTargetTags: routeTargetsKnown ? routeTargetTags : undefined,
          features: compatibility.features,
          limitations: compatibility.limitations,
        }).filter((issue) => issue.severity === 'error');
        if (validationErrors.length) throw new Error(validationErrors.map((issue) => issue.message).join('；'));
        const [updatedProfile, outcome] = await saveProxyConfigDns({
          configId: activeProfile.id,
          expectedRevision: activeProfile.revision,
          dns: cloneDnsValue(nextDraft.dns),
          dnsPreference: 'use-profile',
        });
        if (!alive) return;
        activeProfile = updatedProfile;
        const savedDns = parseDnsConfig((updatedProfile.content as { runtime?: { dns?: unknown } } | undefined)?.runtime?.dns) ?? nextDraft.dns;
        proxyOwnDns = savedDns;
        profileDnsName = updatedProfile.name;
        creatingProxyDns = false;
        saveResult = outcome?.status === 'succeeded' ? 'applied' : 'pending';
        source = { config: savedDns, dnsHijack: clientSourceCache?.dnsHijack ?? false };
        const confirmedDraft = readDnsSettings(source);
        acceptedDraft = cloneDnsValue(confirmedDraft);
        if (settingsDraftKey(draft) === submittedKey) acceptDraft(confirmedDraft);
      } else {
        const nextCustomized = !resettingClientToDefault;
        source = await applyGlobalDnsSettings(source, nextDraft, nextCustomized);
        clientSourceCache = source;
        resettingClientToDefault = false;
        if (!alive) return;
        const confirmedDraft = readDnsSettings(source);
        acceptedDraft = cloneDnsValue(confirmedDraft);
        if (settingsDraftKey(draft) === submittedKey) acceptDraft(confirmedDraft);
      }
    } catch (cause) {
      const info = getAppErrorInfo(cause, '保存 DNS 配置失败，已保留上次可用配置');
      errorCode = info.code;
      error = getAppErrorMessage(cause, info.message);
      if (editorScope === 'proxy' && activeProfile) {
        const refreshed = await getProxyConfig(activeProfile.id).catch(() => null);
        if (alive && refreshed) activeProfile = refreshed;
      }
    } finally {
      saving = false;
    }
  }

  onMount(() => {
    void load();
    const refresh = () => void refreshDnsReferences();
    const offRules = ruleSetSignal.onChanged(refresh);
    const offProfile = proxyConfigSignal.onActiveChanged(refresh);
    return () => { offRules(); offProfile(); };
  });
</script>
<MobileSettingsDraftGuard {dirty} busy={saving} label="DNS 设置" onDiscard={discardDraft} />
<div class="dns-shell">
<div class="dns-topbar">
  <div class="dns-topbar-left">
    <div data-testid="dns-panel-subtab">
      <SegmentedControl.Root
        value={dnsPanelTab}
        onValueChange={(value) => { if (value === 'dns' || value === 'hosts') dnsPanelTab = value; }}
        aria-label="域名解析子模块"
      >
        <SegmentedControl.Item value="dns">DNS</SegmentedControl.Item>
        <SegmentedControl.Item value="hosts">Hosts</SegmentedControl.Item>
      </SegmentedControl.Root>
    </div>

    {#if dnsPanelTab === 'dns'}
      <div class="scope-inline" role="group" aria-label="DNS 配置作用域">
        <button
          data-slot="surface-button"
          type="button"
          class="scope-chip"
          class:active={editorScope === 'proxy'}
          aria-pressed={editorScope === 'proxy'}
          disabled={!activeProfile}
          title={activeProfile ? activeProfile.name : undefined}
          onclick={() => switchScope('proxy')}
        >
          <span class="scope-dot" class:live={effectiveScope === 'proxy'}></span>
          <span class="scope-chip-name">{activeProfile ? activeProfile.name : '无配置'}</span>
        </button>
        <span class="scope-sep">/</span>
        <button
          data-slot="surface-button"
          type="button"
          class="scope-chip"
          class:active={editorScope === 'client'}
          aria-pressed={editorScope === 'client'}
          onclick={() => switchScope('client')}
        >
          <span class="scope-dot" class:live={effectiveScope === 'client'}></span>
          <span>客户端 DNS</span>
        </button>
      </div>
    {/if}
  </div>

  {#if dnsPanelTab === 'dns'}
    <div class="head-actions">
      <Button variant="ghost" size="sm" onclick={() => { queryDialogOpen = true; }} disabled={loading || !draft}>
        <FlaskConical />测试域名
      </Button>
      <Button variant="ghost" size="sm" onclick={openEffectiveConfig} disabled={loading || !draft}>
        <FileDiff />生效配置
      </Button>
      <Button variant="ghost" size="icon-sm" onclick={resetToAutomaticDefault} disabled={loading || saving || !draft || proxyReadOnly || proxyInheriting} aria-label="恢复自动默认" title="恢复自动默认">
        <RotateCcw />
      </Button>
      <Button variant="ghost" size="icon-sm" onclick={load} disabled={loading || saving} aria-label="重新加载 DNS 配置" title="重新加载">
        <RefreshCw class={loading ? 'spin' : ''} />
      </Button>
    </div>
  {/if}
</div>

{#if dnsPanelTab === 'hosts'}
  <HostsSettingsSection />
{:else}
{#if readNotice}<div class="dns-notice" role="status">{readNotice}</div>{/if}
<fieldset class="dns-editor" disabled={saving}>

{#if dirty && scopeSwitchNotice}
  <div class="issues warning" role="status">{scopeSwitchNotice}</div>
{/if}

{#if activeProfile}
  <div class="dns-source-row" role="status" data-testid="dns-source-policy-bar">
    <span class="dns-source-label">
      <span>来源策略</span>
      <span class="dns-source-pill" title={effectiveDnsSourceLabel}>{effectiveDnsSourceLabel}</span>
    </span>
    <div class="dns-source-control">
      <SegmentedControl.Root
        value={profileDnsPreference}
        onValueChange={(value) => {
          if (value === 'auto' || value === 'use-client' || value === 'use-profile') {
            void changeProfileDnsPreference(value);
          }
        }}
        aria-label="当前配置的 DNS 来源策略"
      >
        <SegmentedControl.Item value="auto">自动</SegmentedControl.Item>
        <SegmentedControl.Item value="use-client">客户端</SegmentedControl.Item>
        <SegmentedControl.Item value="use-profile" disabled={!profileHasOwnDns}>订阅</SegmentedControl.Item>
      </SegmentedControl.Root>
    </div>
  </div>
{/if}

{#if loading}
  <div class="state">加载配置中…</div>
{:else if error && !draft}
  <div class="load-error" role="alert">
    <AlertTriangle />
    <span>{error}</span>
    <ErrorRecoveryActions code={errorCode} context="dns" onretry={async()=>{await load();}} />
  </div>
{:else if proxySealedWithDns && activeProfile}
  <section class="group-card inherit-card" data-testid="proxy-dns-sealed-banner">
    <div class="inherit-copy">
      <strong>「{activeProfile.name}」DNS 已加密保护</strong>
    </div>
    <div class="inline-actions">
      <Button type="button" variant="outline" size="sm" onclick={() => switchScope('client')}>编辑客户端 DNS</Button>
    </div>
  </section>
{:else if proxyInheriting && activeProfile}
  <section class="group-card inherit-card" data-testid="proxy-dns-inherit-banner">
    <div class="inherit-copy">
      <strong>「{activeProfile.name}」未包含独立 DNS</strong>
    </div>
    <div class="inline-actions">
      <Button type="button" variant="outline" size="sm" onclick={() => switchScope('client')}>编辑客户端 DNS</Button>
      {#if !proxyReadOnly}
        <Button type="button" size="sm" onclick={createProxyOwnDns}>创建覆盖</Button>
      {/if}
    </div>
  </section>
{:else if draft}
  {#if compatibility.status === 'unsupported' && draft.mode === 'fake_ip'}
    <div class="issues warning" role="status">
      <div>当前内核不支持 Fake-IP，请切换为 Real DNS 或升级内核。</div>
      {#if compatibility.engineVersion || compatibility.apiVersion}<small>内核 {compatibility.engineVersion ?? '未知版本'} · API {compatibility.apiVersion ?? '未知'}</small>{/if}
    </div>
  {:else if compatibility.status === 'unknown' && draft.mode === 'fake_ip'}
    <div class="issues warning" role="status">无法确认当前内核的 Fake-IP 能力，保存时会先做兼容校验。</div>
  {/if}

  {#if draft.dnsHijack && usesSystemDns && compatibility.features?.tunDnsSystemAuto.state === 'unsupported'}
    <div class="issues error" role="alert">
      <div>当前内核无法在 TUN DNS 劫持时自动排除 system DNS，保存已被阻止。</div>
      <div class="inline-actions">
        {#if editorScope === 'client'}
          <Button variant="outline" size="sm" onclick={disableDnsHijackForCompatibility}>关闭 DNS 劫持</Button>
        {:else}
          <Button variant="outline" size="sm" onclick={() => switchScope('client')}>编辑客户端 DNS</Button>
        {/if}
        <Button variant="outline" size="sm" onclick={() => store.openSettings('core')}>升级内核</Button>
      </div>
    </div>
  {/if}

  {#if (policyInspection?.conflicts ?? []).some((c) => c.scope === 'dns' || c.scope === 'policy')}
    <div class="issues warning" role="status">
      {(policyInspection?.conflicts ?? []).filter((c) => c.scope === 'dns' || c.scope === 'policy').map((c) => c.message).join('；')}
    </div>
  {/if}

  {#if ruleSetReferenceError}
    <div class="issues warning" role="status">
      <div>规则集引用暂未确认：{ruleSetReferenceError}</div>
      <div class="inline-actions">
        <Button variant="outline" size="sm" onclick={manageRuleSets}>管理规则集</Button>
        <Button variant="ghost" size="sm" onclick={refreshDnsReferences}>重试</Button>
      </div>
    </div>
  {/if}
  {#if danglingRuleTags.length > 0}
    <div class="issues error" role="alert">
      <div>以下 DNS 分流规则集已失效：{danglingRuleTags.join('、')}。</div>
      <div class="inline-actions">
        <Button variant="outline" size="sm" onclick={manageRuleSets}>管理规则集</Button>
        <Button variant="ghost" size="sm" onclick={refreshDnsReferences}>刷新</Button>
      </div>
    </div>
  {/if}

  <!-- Group 1: 常规（Surge 风格紧凑卡片分组） -->
  <section class="dns-group">
    <div class="group-header">
      <span class="group-title">常规</span>
    </div>
    <div class="group-card">
      <div class="setting-row">
        <div class="setting-copy">
          <strong>解析模式</strong>
        </div>
        <SegmentedControl.Root value={draft.mode} onValueChange={(value) => changeMode(value as DnsMode)} aria-label="DNS 基础模式">
          {#each [
            ['real', 'Real DNS'],
            ['fake_ip', 'Fake-IP'],
          ] as item}
            <SegmentedControl.Item value={item[0]}>{item[1]}</SegmentedControl.Item>
          {/each}
        </SegmentedControl.Root>
      </div>

      <div class="setting-row">
        {#if editorScope === 'client'}
          <div class="setting-copy">
            <strong>接管系统 DNS</strong>
            {#if draft.dnsHijack && classifiedLimitations.takeover.some((item) => item.code === 'dns_encrypted_client_queries_not_intercepted')}
              <span class="setting-hint">浏览器或应用自带加密 DNS 会绕过本机 53 端口劫持</span>
            {/if}
          </div>
          <Switch checked={draft.dnsHijack} onCheckedChange={(checked) => { if (draft) { draft.dnsHijack = checked; touch(); } }} disabled={compatibility.features?.tunDnsHijack.state === 'unsupported'} aria-label="DNS 劫持" />
        {:else}
          <div class="setting-copy">
            <strong>接管系统 DNS</strong>
          </div>
          <div class="setting-inline-val">
            <span>{draft.dnsHijack ? '已开启' : '未开启'}</span>
            <Button type="button" variant="ghost" size="xs" onclick={() => switchScope('client')}>全局设置</Button>
          </div>
        {/if}
      </div>

      <div class="setting-row">
        <div class="setting-copy">
          <strong>地址偏好</strong>
        </div>
        <Select.Root
          type="single"
          value={addressFamilyPolicy}
          disabled={compatibility.features?.dnsAddressFamilyPolicy.state === 'unsupported'}
          onValueChange={(value) => { if (value) changeAddressFamilyPolicy(value); }}
        >
          <Select.Trigger aria-label="DNS 应答地址族策略">
            {addressFamilyOptions.find((option) => option.value === addressFamilyPolicy)?.label ?? addressFamilyPolicy}
          </Select.Trigger>
          <Select.Content>
            {#each addressFamilyOptions as option}
              <Select.Item value={option.value} label={option.label}>{option.label}</Select.Item>
            {/each}
          </Select.Content>
        </Select.Root>
      </div>

      {#if draft.mode === 'fake_ip' && draft.dns.answer.type === 'fake_ip'}
        {@const excludeCount = (draft.dns.answer.exclude_domains ?? []).length}
        <div class="setting-row-expandable">
          <button
            data-slot="surface-button"
            type="button"
            class="setting-row-btn"
            aria-expanded={excludeDomainsOpen || excludeCount > 0}
            onclick={() => { excludeDomainsOpen = !excludeDomainsOpen; }}
          >
            <div class="setting-copy setting-copy-inline">
              <strong>跳过 Fake-IP</strong>
              {#if excludeCount > 0}<span class="count-pill">{excludeCount}</span>{/if}
            </div>
            <ChevronDown class={excludeDomainsOpen || excludeCount > 0 ? 'size-4 rotate-180 transition-transform text-muted-foreground' : 'size-4 transition-transform text-muted-foreground'} />
          </button>
          {#if excludeDomainsOpen || excludeCount > 0}
            <div class="exclude-body">
              <Textarea
                class="font-mono min-h-[60px]"
                placeholder="每行一个域名，例如 local.company.com"
                value={(draft.dns.answer.exclude_domains ?? []).join('\n')}
                oninput={(event) => { if (draft?.dns.answer.type === 'fake_ip') { draft.dns.answer.exclude_domains = event.currentTarget.value.split('\n').map((value) => value.trim()).filter(Boolean); touch(); } }}
              ></Textarea>
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </section>

  <!-- Group 2: 上游 DNS 服务器（Surge 风格表格行） -->
  <section class="dns-group">
    <div class="group-header">
      <div class="group-title-wrap">
        <span class="group-title">DNS 服务器</span>
        <span class="count-pill">{serverNames.length + endpointDnsInjections.length}</span>
      </div>
      <Button variant="ghost" size="xs" onclick={openAddServer} disabled={proxyReadOnly}><Plus />添加</Button>
    </div>
    <div class="group-card list-card" data-testid="endpoint-dns-injections">
      {#each endpointDnsInjections as item (item.endpointTag)}
        {@const dispatch = policyInspection?.derivedDnsDispatches.find((d) => d.endpointTag === item.endpointTag)}
        <div class="list-row endpoint-row">
          <span class="proto-tag endpoint">端点</span>
          <div class="row-primary">
            <strong>{item.endpointTag}</strong>
            {#if !item.active}
              <span class="mini-tag muted">未启用</span>
            {:else if item.useAsDefault}
              <span class="mini-tag primary">默认</span>
            {/if}
          </div>
          <span class="row-mono">
            {item.servers.map((ip) => `${ip}:53`).join(', ')}{dispatch && dispatch.domains.length > 0 ? ` · ${dispatch.domains.join(', ')}` : ''}
          </span>
          <div class="row-actions">
            <Button type="button" variant="ghost" size="xs" onclick={() => store.openEndpointPolicyEditor(item.endpointTag)}>
              端点<ArrowUpRight class="size-3" />
            </Button>
          </div>
        </div>
      {/each}

      {#each serverNames as name (name)}
        {@const server = draft.dns.servers[name]}
        {@const isDefault = draft.dns.default_server === name}
        <div class="list-row" class:is-default={isDefault}>
          <span class="proto-tag">{serverTypeOptions.find((option) => option.value === server.type)?.label ?? server.type}</span>
          <div class="row-primary">
            <strong>{name}</strong>
            {#if isDefault}<span class="mini-tag primary"><Check class="size-2.5" />默认</span>{/if}
          </div>
          <span class="row-mono" title={describeServer(server)}>{describeServer(server)}</span>
          <div class="row-actions">
            {#if !isDefault && !proxyReadOnly}
              <Button variant="ghost" size="xs" onclick={() => changeDefaultServer(name)}>设为默认</Button>
            {/if}
            <Button variant="ghost" size="icon-xs" onclick={() => openEditServer(name)} aria-label={`编辑 ${name}`} disabled={proxyReadOnly}><Pencil /></Button>
            <Button variant="ghost" size="icon-xs" onclick={() => removeServer(name)} aria-label={`删除 ${name}`} disabled={proxyReadOnly}><Trash2 /></Button>
          </div>
        </div>
      {/each}
    </div>
  </section>

  <!-- Group 3: 特定域名 DNS / 分流映射 -->
  <section class="dns-group">
    <div class="group-header">
      <div class="group-title-wrap">
        <span class="group-title">域名分流</span>
        <span class="count-pill">{draft.dns.dispatch.length + (policyInspection?.derivedDnsDispatches.length ?? 0)}</span>
      </div>
      <Button variant="ghost" size="xs" aria-label="新增 DNS 分流" onclick={openAddDispatch} disabled={proxyReadOnly || compatibility.features?.dnsSplitDispatch.state === 'unsupported'}><Plus />添加</Button>
    </div>
    <div class="group-card list-card">
      {#each policyInspection?.derivedDnsDispatches ?? [] as derived (derived.endpointTag)}
        <div class="list-row endpoint-row">
          <span class="proto-tag endpoint">优先</span>
          <span class="row-match">{derived.domains.join('、')}</span>
          <span class="row-target">→ 端点 · {derived.endpointTag}</span>
          <div class="row-actions">
            <Button type="button" variant="ghost" size="xs" onclick={() => store.openEndpointPolicyEditor(derived.endpointTag)}>
              端点<ArrowUpRight class="size-3" />
            </Button>
          </div>
        </div>
      {/each}
      {#each draft.dns.dispatch as rule, index (index)}
        <div class="list-row">
          <span class="row-index">#{index + 1}</span>
          <span class="row-match" title={dispatchConditionSummary(rule.condition)}>{dispatchConditionSummary(rule.condition)}</span>
          <span class="row-target" title={rule.server}>→ {rule.server}</span>
          <div class="row-actions">
            <Button variant="ghost" size="icon-xs" onclick={() => moveDispatch(index, -1)} disabled={proxyReadOnly || index === 0} aria-label="上移"><ChevronUp /></Button>
            <Button variant="ghost" size="icon-xs" onclick={() => moveDispatch(index, 1)} disabled={proxyReadOnly || index === draft.dns.dispatch.length - 1} aria-label="下移"><ChevronDown /></Button>
            <Button variant="ghost" size="icon-xs" onclick={() => openEditDispatch(index)} aria-label={`编辑第 ${index + 1} 条分流规则`} disabled={proxyReadOnly}><Pencil /></Button>
            <Button variant="ghost" size="icon-xs" onclick={() => removeDispatch(index)} aria-label="删除分流规则" disabled={proxyReadOnly}><Trash2 /></Button>
          </div>
        </div>
      {/each}
      {#if draft.dns.dispatch.length === 0 && (policyInspection?.derivedDnsDispatches.length ?? 0) === 0}
        <div class="list-empty">暂无分流规则</div>
      {/if}
    </div>
  </section>

  <!-- Group 4: 高级选项（默认折叠） -->
  <section class="advanced-toggle">
    <button data-slot="surface-button" type="button" aria-expanded={advancedOpen} onclick={() => (advancedOpen = !advancedOpen)}>
      <span><strong>高级选项</strong></span>
      <ChevronDown class={advancedOpen ? 'expanded' : ''} />
    </button>
    {#if advancedOpen}
      <div class="advanced-actions">
        <Button variant="ghost" size="xs" onclick={openEffectiveConfig}><FileDiff />最终配置</Button>
        <Button variant="ghost" size="xs" onclick={openJsonEditor}><Braces />JSON</Button>
      </div>
    {/if}
  </section>

  {#if advancedOpen}
    {#if draft.mode === 'fake_ip' && draft.dns.answer.type === 'fake_ip'}
      <section class="section">
        <div class="section-head"><div class="section-title">Fake-IP 网段</div></div>
        <div class="field-grid">
          <label><span>IPv4 CIDR</span><Input bind:value={draft.dns.answer.cidr} oninput={touch} /></label>
          <label><span>IPv6 CIDR</span><Input value={draft.dns.answer.ipv6_cidr ?? ''} placeholder="fd00::/96" disabled={compatibility.features?.dnsFakeIpDualStack.state === 'unsupported'} oninput={(event) => { if (draft?.dns.answer.type === 'fake_ip') { draft.dns.answer.ipv6_cidr = event.currentTarget.value.trim() || undefined; touch(); } }} /></label>
          <label><span>TTL（秒）</span><Input type="number" bind:value={draft.dns.answer.ttl_seconds} oninput={touch} /></label>
          <label><span>最大映射数</span><Input type="number" value={draft.dns.answer.max_entries ?? ''} oninput={(event) => { if (draft?.dns.answer.type === 'fake_ip') { draft.dns.answer.max_entries = event.currentTarget.value ? Number(event.currentTarget.value) : undefined; touch(); } }} /></label>
        </div>
      </section>
    {/if}

    <section class="section policy-section">
      <div class="section-head"><div class="section-title">解析策略</div></div>
      {#if hasDnsDetour}
        <div class="policy-note"><AlertTriangle />检测到 DNS 上游通过出站转发，节点解析链须指定直连服务器避免循环解析。</div>
      {/if}
      <div class="field-grid policy-grid">
        <label>
          <span>默认查询超时（毫秒）</span>
          <Input type="number" min="1" max="120000" value={draft.dns.policy?.timeout_ms ?? 5000} oninput={(event) => changePolicyTimeout(event.currentTarget.value)} />
        </label>
        <label class="wide">
          <span>拒绝响应地址（每行一个 CIDR）</span>
          <Textarea class="font-mono" value={(draft.dns.policy?.reject_address_cidrs ?? []).join('\n')} placeholder="例如 0.0.0.0/32" oninput={(event) => changeRejectedCidrs(event.currentTarget.value)}></Textarea>
          <small>仅过滤真实 DNS 上游返回的污染地址并继续回退；不会影响 Fake-IP 或 TUN 绕过。</small>
        </label>
      </div>

      <div class="policy-block">
        <div class="policy-block-head">
          <strong>通用回退链</strong>
          <Button variant="outline" size="sm" onclick={() => addPolicyFallback('fallback_servers')}><Plus />添加</Button>
        </div>
        <div class="fallback-list">
          {#each draft.dns.policy?.fallback_servers ?? [] as server, index (`fallback-${index}`)}
            <div class="fallback-row">
              <span class="fallback-order">#{index + 1}</span>
              <Select.Root type="single" value={server} onValueChange={(value) => { if (value) changePolicyFallback('fallback_servers', index, value); }}>
                <Select.Trigger aria-label={`通用回退服务器 ${index + 1}`}>{server}</Select.Trigger>
                <Select.Content>{#each serverNames as name}<Select.Item value={name} label={name}>{name}</Select.Item>{/each}</Select.Content>
              </Select.Root>
              <Button variant="ghost" size="icon-xs" onclick={() => movePolicyFallback('fallback_servers', index, -1)} disabled={index === 0}><ChevronUp /></Button>
              <Button variant="ghost" size="icon-xs" onclick={() => movePolicyFallback('fallback_servers', index, 1)} disabled={index === (draft.dns.policy?.fallback_servers?.length ?? 0) - 1}><ChevronDown /></Button>
              <Button variant="ghost" size="icon-xs" onclick={() => removePolicyFallback('fallback_servers', index)} aria-label="删除通用回退服务器"><Trash2 /></Button>
            </div>
          {/each}
          {#if (draft.dns.policy?.fallback_servers?.length ?? 0) === 0}<div class="empty compact">未配置通用回退。</div>{/if}
        </div>
      </div>

      <div class="policy-role-grid">
        <div class="policy-block">
          <div class="policy-block-head">
            <strong>节点解析</strong>
            <Button variant="outline" size="sm" onclick={() => addPolicyFallback('node_fallback_servers')} disabled={!draft.dns.policy?.node_server}><Plus />回退</Button>
          </div>
          <label class="policy-primary">
            <span>主服务器</span>
            <Select.Root type="single" value={draft.dns.policy?.node_server ?? unsetSelection} onValueChange={(value) => { if (value) changePolicyServer('node_server', value); }}>
              <Select.Trigger aria-label="节点解析服务器">{draft.dns.policy?.node_server ?? '沿用默认分流'}</Select.Trigger>
              <Select.Content>
                <Select.Item value={unsetSelection} label="沿用默认分流">沿用默认分流</Select.Item>
                {#each directNodeServerNames as name}<Select.Item value={name} label={name}>{name}</Select.Item>{/each}
              </Select.Content>
            </Select.Root>
          </label>
          <div class="fallback-list">
            {#each draft.dns.policy?.node_fallback_servers ?? [] as server, index (`node-${index}`)}
              <div class="fallback-row">
                <span class="fallback-order">#{index + 1}</span>
                <Select.Root type="single" value={server} onValueChange={(value) => { if (value) changePolicyFallback('node_fallback_servers', index, value); }}>
                  <Select.Trigger aria-label={`节点回退服务器 ${index + 1}`}>{server}</Select.Trigger>
                  <Select.Content>{#each directNodeServerNames as name}<Select.Item value={name} label={name}>{name}</Select.Item>{/each}</Select.Content>
                </Select.Root>
                <Button variant="ghost" size="icon-xs" onclick={() => movePolicyFallback('node_fallback_servers', index, -1)} disabled={index === 0}><ChevronUp /></Button>
                <Button variant="ghost" size="icon-xs" onclick={() => movePolicyFallback('node_fallback_servers', index, 1)} disabled={index === (draft.dns.policy?.node_fallback_servers?.length ?? 0) - 1}><ChevronDown /></Button>
                <Button variant="ghost" size="icon-xs" onclick={() => removePolicyFallback('node_fallback_servers', index)} aria-label="删除节点回退服务器"><Trash2 /></Button>
              </div>
            {/each}
          </div>
        </div>

        <div class="policy-block">
          <div class="policy-block-head">
            <strong>直连解析</strong>
            <Button variant="outline" size="sm" onclick={() => addPolicyFallback('direct_fallback_servers')} disabled={!draft.dns.policy?.direct_server}><Plus />回退</Button>
          </div>
          <label class="policy-primary">
            <span>主服务器</span>
            <Select.Root type="single" value={draft.dns.policy?.direct_server ?? unsetSelection} onValueChange={(value) => { if (value) changePolicyServer('direct_server', value); }}>
              <Select.Trigger aria-label="直连解析服务器">{draft.dns.policy?.direct_server ?? '沿用默认分流'}</Select.Trigger>
              <Select.Content>
                <Select.Item value={unsetSelection} label="沿用默认分流">沿用默认分流</Select.Item>
                {#each serverNames as name}<Select.Item value={name} label={name}>{name}</Select.Item>{/each}
              </Select.Content>
            </Select.Root>
          </label>
          <div class="fallback-list">
            {#each draft.dns.policy?.direct_fallback_servers ?? [] as server, index (`direct-${index}`)}
              <div class="fallback-row">
                <span class="fallback-order">#{index + 1}</span>
                <Select.Root type="single" value={server} onValueChange={(value) => { if (value) changePolicyFallback('direct_fallback_servers', index, value); }}>
                  <Select.Trigger aria-label={`直连回退服务器 ${index + 1}`}>{server}</Select.Trigger>
                  <Select.Content>{#each serverNames as name}<Select.Item value={name} label={name}>{name}</Select.Item>{/each}</Select.Content>
                </Select.Root>
                <Button variant="ghost" size="icon-xs" onclick={() => movePolicyFallback('direct_fallback_servers', index, -1)} disabled={index === 0}><ChevronUp /></Button>
                <Button variant="ghost" size="icon-xs" onclick={() => movePolicyFallback('direct_fallback_servers', index, 1)} disabled={index === (draft.dns.policy?.direct_fallback_servers?.length ?? 0) - 1}><ChevronDown /></Button>
                <Button variant="ghost" size="icon-xs" onclick={() => removePolicyFallback('direct_fallback_servers', index)} aria-label="删除直连回退服务器"><Trash2 /></Button>
              </div>
            {/each}
          </div>
        </div>
      </div>

      <div class="policy-block timeout-block">
        <div class="policy-block-head"><strong>单独超时</strong></div>
        <div class="timeout-grid">
          {#each serverNames as name}
            <label><span>{name}</span><Input type="number" min="1" max="120000" value={draft.dns.policy?.server_timeout_ms?.[name] ?? ''} placeholder={`${draft.dns.policy?.timeout_ms ?? 5000}`} oninput={(event) => changeServerTimeout(name, event.currentTarget.value)} /></label>
          {/each}
        </div>
      </div>
    </section>

    <section class="section">
      <div class="section-head"><div class="section-title">DNS 缓存</div></div>
      <div class="field-grid">
        <label><span>最大缓存条目</span><Input type="number" value={draft.dns.cache?.max_entries ?? 1024} oninput={(event) => { if (draft) { draft.dns.cache = { ...draft.dns.cache, max_entries: Number(event.currentTarget.value) }; touch(); } }} /></label>
        <label><span>最大 TTL（秒）</span><Input type="number" value={draft.dns.cache?.max_ttl_seconds ?? ''} oninput={(event) => { if (draft?.dns.cache) { draft.dns.cache.max_ttl_seconds = event.currentTarget.value ? Number(event.currentTarget.value) : undefined; touch(); } }} /></label>
      </div>
    </section>

    <section class="section">
      <div class="section-head">
        <div class="section-title">真实地址映射</div>
        <Switch checked={Boolean(draft.dns.reverse_mapping)} disabled={compatibility.features?.dnsRealReverseMapping.state === 'unsupported'} onCheckedChange={toggleReverseMapping} aria-label="真实地址映射" />
      </div>
      {#if draft.dns.reverse_mapping}
        <div class="field-grid reverse-grid">
          <label><span>最大地址数</span><Input type="number" min="1" value={draft.dns.reverse_mapping.max_entries} oninput={(event) => changeReverseMapping('max_entries', event.currentTarget.value)} /></label>
          <label><span>每个地址的候选域名数</span><Input type="number" min="2" value={draft.dns.reverse_mapping.max_domains_per_address} oninput={(event) => changeReverseMapping('max_domains_per_address', event.currentTarget.value)} /></label>
          <label><span>最长保留时间（秒）</span><Input type="number" min="1" value={draft.dns.reverse_mapping.max_ttl_seconds} oninput={(event) => changeReverseMapping('max_ttl_seconds', event.currentTarget.value)} /></label>
        </div>
      {/if}
    </section>

    {#if classifiedLimitations.all.length > 0}
      <details class="capability-notes" data-testid="dns-capability-notes">
        <summary>
          <span class="capability-summary-title">
            <Info class="h-3.5 w-3.5 shrink-0" />
            <strong>内核能力边界说明（{classifiedLimitations.all.length} 项）</strong>
          </span>
          <span class="capability-summary-hint">
            {draft.dnsHijack && classifiedLimitations.takeover.some((item) => item.code === 'dns_encrypted_client_queries_not_intercepted')
              ? '浏览器自带 DoH/DoT 会绕过 53 端口劫持'
              : '仅说明运行内核能力边界'}
          </span>
        </summary>
        <div class="capability-notes-body">
          <div class="capability-notes-toolbar">
            <span>以下声明来自运行中内核，仅在命中对应协议或开关时生效。</span>
            <Button type="button" variant="outline" size="xs" onclick={copyLimitationsDiagnostic}>
              <Copy class="h-3 w-3" />{copiedLimitations ? '已复制诊断码' : '复制诊断码'}
            </Button>
          </div>
          <ul class="capability-notes-list">
            {#each classifiedLimitations.all as item (item.code)}
              <li class="capability-note-item">
                <div class="capability-note-head">
                  <span class="capability-note-category">{item.categoryLabel}</span>
                  <strong>{item.title}</strong>
                  <code class="capability-note-code">{item.code}</code>
                </div>
                <p>{item.summary}</p>
                <small>建议：{item.suggestion}</small>
              </li>
            {/each}
          </ul>
        </div>
      </details>
    {/if}
  {/if}

  {#if warnings.length}<div class="issues warning">{#each warnings as issue}<div>{issue.message}</div>{/each}</div>{/if}
  {#if errors.length}<div class="issues error">{#each errors as issue}<div>{issue.field}：{issue.message}</div>{/each}</div>{/if}
{/if}

{#if draft && !loading}
  {#if error}
    <div class="issues error" role="alert">
      <div class="runtime-error-head">
        <strong>保存或校验失败</strong>
        {#if errorCode}<code class="capability-note-code">{errorCode}</code>{/if}
      </div>
      <div>{error}</div>
      <ErrorRecoveryActions code={errorCode} context="dns" onretry={dirty ? save : undefined} />
    </div>
  {/if}

  {#if dirty && !proxySealedWithDns && !proxyInheriting}
    <div class="actions">
      <Button type="button" variant="ghost" onclick={discardDraft} disabled={saving}>放弃</Button>
      <Button onclick={save} disabled={saving || errors.length > 0 || proxyReadOnly}>
        {saving ? '保存中…' : resettingClientToDefault ? '恢复默认' : '保存并应用'}
      </Button>
    </div>
  {/if}
{/if}

{#if !dirty && (saving || saveResult)}
  <div class="save-result" role="status">
    {#if saving}
      保存中…
    {:else if saveResult === 'pending'}
      已保存，待内核确认
    {:else}
      <Check aria-hidden="true" size={16} />已应用
    {/if}
  </div>
{/if}
</fieldset>
{/if}
</div>

<Dialog.Root bind:open={queryDialogOpen}>
  <Dialog.Content class="sm:max-w-[640px]">
    <Dialog.Header>
      <Dialog.Title>测试域名解析</Dialog.Title>
      <Dialog.Description>验证草稿分流命中，或直接向运行中的内核发起真实 DNS 查询。</Dialog.Description>
    </Dialog.Header>
    <Dialog.Body class="server-dialog-body" data-testid="dns-query-tester">
      <div class="dns-test-bar">
        <Input
          bind:value={queryDomain}
          placeholder="输入域名，例如 office.internal.test 或 www.baidu.com"
          aria-label="试算或查询域名"
          onkeydown={(event) => { if (event.key === 'Enter') { event.preventDefault(); runDryRun(); } }}
        />
        <SegmentedControl.Root value={queryRecordType} onValueChange={(v) => { if (v === 'A' || v === 'AAAA' || v === 'BOTH') queryRecordType = v; }} aria-label="查询记录类型">
          <SegmentedControl.Item value="BOTH">A+AAAA</SegmentedControl.Item>
          <SegmentedControl.Item value="A">A</SegmentedControl.Item>
          <SegmentedControl.Item value="AAAA">AAAA</SegmentedControl.Item>
        </SegmentedControl.Root>
      </div>
      <div class="inline-actions">
        <Button type="button" variant="outline" size="sm" onclick={runDryRun} disabled={!queryDomain.trim()}>本地试算</Button>
        <Button type="button" size="sm" onclick={runLiveLookup} disabled={!queryDomain.trim() || liveLookupLoading}>
          {liveLookupLoading ? '查询中…' : '真实查询'}
        </Button>
      </div>
      {#if dryRunResult}
        <div class="dns-test-result" data-testid="dns-dry-run-result">
          <div class="dns-test-result-head">
            <span class="capability-note-category">草稿试算 · 非真实出站</span>
            <strong>{dryRunResult.hostname}</strong>
          </div>
          <div>命中：{dryRunResult.matchedReason}</div>
          <div>目标服务器：<code>{dryRunResult.serverName}</code>（{dryRunResult.serverSummary}） · {dryRunResult.egress}</div>
          {#if dryRunResult.fallbackChain.length > 0}
            <small>回退链：{dryRunResult.fallbackChain.join(' → ')}</small>
          {/if}
          {#if dryRunResult.skippedRuleSets.length > 0}
            <small>未展开规则集（{dryRunResult.skippedRuleSets.join('、')}），请使用“真实查询”确认最终结果。</small>
          {/if}
        </div>
      {/if}
      {#if liveLookupError}
        <div class="issues error" role="alert">
          <strong>真实查询失败</strong>
          <div>{liveLookupError}</div>
        </div>
      {:else if liveLookupResult}
        {@const addresses = Array.isArray(liveLookupResult.resolved_addresses) ? liveLookupResult.resolved_addresses.map(String) : []}
        {@const selectedServer = typeof liveLookupResult.selected_server === 'string' ? liveLookupResult.selected_server : null}
        {@const effectiveOutbound = typeof liveLookupResult.effective_outbound === 'string' ? liveLookupResult.effective_outbound : null}
        {@const selectionSource = typeof liveLookupResult.selection_source === 'string' ? liveLookupResult.selection_source : null}
        {@const cacheHit = typeof liveLookupResult.cache_hit === 'boolean' ? liveLookupResult.cache_hit : null}
        {@const fallbackUsed = typeof liveLookupResult.fallback_used === 'boolean' ? liveLookupResult.fallback_used : null}
        {@const lookupErr = typeof liveLookupResult.error === 'string' ? liveLookupResult.error : null}
        <div class="dns-test-result" data-testid="dns-live-result">
          <div class="dns-test-result-head">
            <span class="capability-note-category">
              内核真实查询{typeof liveLookupResult.record_type === 'string' ? ` · ${liveLookupResult.record_type}` : ''}
              {selectionSource === 'hosts' ? ' · 静态 Hosts' : cacheHit === true ? ' · 命中缓存' : cacheHit === false ? ' · 实时出站' : ''}
            </span>
            <strong>{typeof liveLookupResult.hostname === 'string' ? liveLookupResult.hostname : queryDomain.trim()}</strong>
          </div>
          {#if addresses.length > 0}
            <div>解析结果：<code>{addresses.join(', ')}</code></div>
          {:else if lookupErr}
            <div>查询失败：{lookupErr}</div>
          {/if}
          {#if selectedServer || effectiveOutbound || selectionSource}
            <div>
              {#if selectedServer}服务器：<code>{selectedServer}</code>{/if}
              {#if effectiveOutbound} · 出站：<code>{effectiveOutbound}</code>{/if}
              {#if selectionSource} · 来源：<code>{selectionSource}</code>{/if}
              {#if fallbackUsed === true} · 已回退{/if}
            </div>
          {/if}
          <details class="live-result-raw">
            <summary>原始诊断数据</summary>
            <pre class="live-result-pre">{JSON.stringify(liveLookupResult, null, 2)}</pre>
          </details>
        </div>
      {/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button type="button" variant="outline" onclick={() => { queryDialogOpen = false; }}>关闭</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
<Dialog.Root bind:open={serverDialogOpen}>
  <Dialog.Content class="sm:max-w-[560px]">
    <form
      class="server-dialog-form"
      onsubmit={(event) => {
        event.preventDefault();
        saveServerDialog();
      }}
    >
      <Dialog.Header>
        <Dialog.Title>{editingServerName ? '编辑 DNS 服务器' : '新增 DNS 服务器'}</Dialog.Title>
        <Dialog.Description>配置 DNS 地址和连接方式。</Dialog.Description>
      </Dialog.Header>
      <Dialog.Body class="server-dialog-body">
        <div class="dialog-field-grid">
          <label>
            <span>服务器名称</span>
            <Input bind:value={serverNameDraft} placeholder="例如 cloudflare" autofocus />
          </label>
          <label>
            <span>协议</span>
            <Select.Root
              type="single"
              value={serverDraft.type}
              onValueChange={(value) => { if (value) changeServerDraftType(value as DnsServerType); }}
            >
              <Select.Trigger class="w-full" aria-label="DNS 服务器协议">
                {serverTypeOptions.find((option) => option.value === serverDraft.type)?.label ?? serverDraft.type}
              </Select.Trigger>
              <Select.Content>
                {#each serverTypeOptions as option}
                  <Select.Item value={option.value} label={option.label}>{option.label}</Select.Item>
                {/each}
              </Select.Content>
            </Select.Root>
          </label>
        </div>

        {#if pendingTypeSwitch}
          <div class="issues warning" role="alert" data-testid="dns-type-switch-confirm">
            <div>切换协议为 <strong>{pendingTypeSwitch.nextType.toUpperCase()}</strong> 将清除当前连接方式「<code>{pendingTypeSwitch.lostDetour}</code>」，因为该协议不支持指定出口。</div>
            <div class="inline-actions">
              <Button type="button" variant="outline" size="xs" onclick={() => { pendingTypeSwitch = null; }}>保持原协议</Button>
              <Button type="button" size="xs" onclick={() => applyServerDraftType(pendingTypeSwitch!.nextType)}>确认切换并清除连接方式</Button>
            </div>
          </div>
        {/if}

        {#if serverReachabilityWarning}
          <div class="issues warning" role="status" data-testid="dns-wg-reachability-warning">
            <div>{serverReachabilityWarning}</div>
          </div>
        {/if}

        {#if serverDraft.type === 'system'}
          <div class="system-note">
            <strong>系统解析器由操作系统选择出口</strong>：无法绑定到指定 WireGuard 端点或代理出站。如需通过指定端点访问内网或特定 DNS，请改用显式 UDP、DoH 或 DoT 上游。
          </div>
        {:else}
          <div class="dialog-field-grid">
            <label>
              <span>Host</span>
              <Input
                value={serverDraft.host ?? ''}
                oninput={(event) => { serverDraft = { ...serverDraft, host: event.currentTarget.value }; }}
                placeholder="1.1.1.1 或 dns.example"
              />
            </label>
            <label>
              <span>端口</span>
              <Input
                type="number"
                value={serverDraft.port ?? ''}
                oninput={(event) => { serverDraft = { ...serverDraft, port: event.currentTarget.value ? Number(event.currentTarget.value) : undefined }; }}
              />
            </label>
            {#if serverDraft.type === 'doh'}
              <label>
                <span>Path</span>
                <Input
                  value={serverDraft.path ?? '/dns-query'}
                  oninput={(event) => { serverDraft = { ...serverDraft, path: event.currentTarget.value }; }}
                  placeholder="/dns-query"
                />
              </label>
            {/if}
            {#if serverDraft.type !== 'udp'}
              <label>
                <span>Server Name <small>可选</small></span>
                <Input
                  value={serverDraft.server_name ?? ''}
                  oninput={(event) => { serverDraft = { ...serverDraft, server_name: event.currentTarget.value || undefined }; }}
                  placeholder="TLS 服务器名称"
                />
              </label>
            {/if}
            <label class="wide">
              <span>Bootstrap IP <small>逗号分隔</small></span>
              <Input
                value={(serverDraft.bootstrap ?? []).join(', ')}
                oninput={(event) => { serverDraft = { ...serverDraft, bootstrap: event.currentTarget.value.split(',').map((value) => value.trim()).filter(Boolean) }; }}
                placeholder="1.1.1.1, 1.0.0.1"
              />
                <small>Host 为域名时，可填写用于首次连接的 IP。</small>
            </label>
            {#if serverDraft.type !== 'doq'}
              <label class="wide">
              <span>连接方式</span>
                <Select.Root
                  type="single"
                  value={serverDraft.detour ?? unsetSelection}
                  onValueChange={(value) => { if (value) serverDraft = { ...serverDraft, detour: value === unsetSelection ? undefined : value }; }}
                >
                  <Select.Trigger class="w-full" aria-label="DNS 上游经由出站">{dnsDetourLabel(serverDraft.detour)}</Select.Trigger>
                  <Select.Content>
                    <Select.Item value={unsetSelection} label="直接连接">直接连接</Select.Item>
                    <Select.Item value={DNS_DETOUR_ROUTE_FINAL} label="跟随默认出站">跟随默认出站</Select.Item>
                    {#each routeTargetOptions.filter((target) => target.tag !== 'direct') as target}
                      <Select.Item value={target.tag} label={target.label}>
                        {target.label}
                      </Select.Item>
                    {/each}
                    {#if serverDraft.detour === 'direct'}
                      <Select.Item value="direct" label="直接连接">直接连接</Select.Item>
                    {:else if serverDraft.detour && serverDraft.detour !== DNS_DETOUR_ROUTE_FINAL && !routeTargetTags.has(serverDraft.detour)}
                      {@const missingLabel = `${serverDraft.detour}（${routeTargetsKnown ? '已失效' : '待确认'}）`}
                      <Select.Item value={serverDraft.detour} label={missingLabel}>{missingLabel}</Select.Item>
                    {/if}
                  </Select.Content>
                </Select.Root>
                <small>连接方式决定如何访问这台 DNS 服务器。哪些域名使用它由默认服务器和分流规则决定。</small>
                {#if !routeTargetsKnown}<small>出站或策略组读取不完整，仅显示已读取的选项。</small>{/if}
              </label>
            {:else}
              <div class="system-note wide">
                <strong>当前内核不支持 DoQ 经指定出口转发</strong>（<code>dns_doq_detour_unsupported</code>）：使用 DoQ 时将直接连接；如需经由指定端点或出站转发，请改用 UDP、DoH 或 DoT。
              </div>
            {/if}
          </div>
        {/if}

        {#if serverDialogError}<div class="dialog-error" role="alert">{serverDialogError}</div>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button type="button" variant="outline" onclick={closeServerDialog}>取消</Button>
        <Button type="submit">{editingServerName ? '保存修改' : '添加服务器'}</Button>
      </Dialog.Footer>
    </form>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={dispatchDialogOpen}>
  <Dialog.Content class="sm:max-w-[620px]">
    <form
      class="dispatch-dialog-form"
      onsubmit={(event) => {
        event.preventDefault();
        saveDispatchDialog();
      }}
    >
      <Dialog.Header>
        <Dialog.Title>{editingDispatchIndex === null ? '新增 DNS 分流' : '编辑 DNS 分流'}</Dialog.Title>
        <Dialog.Description>按顺序匹配，命中后使用指定 DNS。</Dialog.Description>
      </Dialog.Header>
      <Dialog.Body class="dispatch-dialog-body">
        <SegmentedControl.Root value={dispatchEditorMode} onValueChange={(value) => switchDispatchEditorMode(value as 'form' | 'json')} aria-label="DNS 分流条件编辑方式">
          <SegmentedControl.Item value="form">表单</SegmentedControl.Item>
          <SegmentedControl.Item value="json">高级 JSON</SegmentedControl.Item>
        </SegmentedControl.Root>
        {#if dispatchEditorMode === 'form'}
          <div class="dispatch-condition-form">
            <label class="dispatch-dialog-field">
              <span>条件类型</span>
              <Select.Root type="single" value={dispatchConditionType} onValueChange={(value) => { if (value) changeDispatchConditionType(value); }}>
                <Select.Trigger aria-label="DNS 分流条件类型">{dispatchConditionOptions.find((option) => option.value === dispatchConditionType)?.label ?? dispatchConditionType}</Select.Trigger>
                <Select.Content>
                  {#each dispatchConditionOptions as option}
                    <Select.Item value={option.value} label={option.label}>{option.label}</Select.Item>
                  {/each}
                </Select.Content>
              </Select.Root>
            </label>
            {#if dispatchConditionType === 'rule_set'}
              <label class="dispatch-dialog-field">
                <span>规则集</span>
                {#if ruleSetOptions.length > 0}
                  <Select.Root
                    type="single"
                    value={dispatchConditionTagDraft}
                    onValueChange={(value) => { if (value) dispatchConditionTagDraft = value; }}
                  >
                    <Select.Trigger aria-label="DNS 分流规则集">
                      {(ruleSetOptions.find((option) => option.tag === dispatchConditionTagDraft)?.name ?? dispatchConditionTagDraft) || '选择规则集'}
                    </Select.Trigger>
                    <Select.Content>
                      {#each ruleSetOptions as option (option.tag)}
                        <Select.Item value={option.tag} label={`${option.name} · ${ruleSetSourceLabel(option.source)}`}>
                          {option.name} · {ruleSetSourceLabel(option.source)} · {option.tag}
                        </Select.Item>
                      {/each}
                    </Select.Content>
                  </Select.Root>
                  <small>可选活动配置和客户端管理的已就绪规则集；DNS 引用不依赖公共路由规则开关。</small>
                  <Button type="button" variant="outline" size="sm" onclick={manageRuleSets}>管理规则集</Button>
                  {#if ruleSetReferencesKnown && dispatchConditionTagDraft && !ruleSetTags.has(dispatchConditionTagDraft)}
                    <div class="reference-warning">当前引用 {dispatchConditionTagDraft} 已失效，请重新选择。</div>
                  {/if}
                {:else}
                  <div class="empty-reference">
                    <span>{ruleSetReferencesKnown ? '暂无可用规则集，请在规则页添加或更新规则资源。' : '规则集列表暂未读取成功，现有引用尚未确认。'}</span>
                    <Button type="button" variant="outline" size="sm" onclick={manageRuleSets}>前往规则页</Button>
                  </div>
                {/if}
              </label>
            {:else}
              <label class="dispatch-dialog-field">
                <span>匹配值 <small>每行一个</small></span>
                <Textarea
                  class="font-mono min-h-28"
                  bind:value={dispatchConditionValuesDraft}
                  placeholder={dispatchConditionOptions.find((option) => option.value === dispatchConditionType)?.placeholder ?? ''}
                ></Textarea>
              </label>
            {/if}
          </div>
        {:else}
          <label class="dispatch-dialog-field">
            <span>匹配条件 JSON</span>
            <Textarea class="font-mono min-h-40" bind:value={dispatchConditionDraft} spellcheck="false"></Textarea>
            <small>支持 <code>and</code> / <code>or</code> 复合条件以及新版内核字段。</small>
          </label>
        {/if}
        <label class="dispatch-dialog-field">
          <span>DNS 服务器</span>
          <Select.Root
            type="single"
            value={dispatchServerDraft}
            onValueChange={(value) => { if (value) dispatchServerDraft = value; }}
          >
            <Select.Trigger aria-label="分流 DNS 服务器">{dispatchServerDraft || '选择服务器'}</Select.Trigger>
            <Select.Content>
              {#each serverNames as name}
                <Select.Item value={name} label={name}>{name}</Select.Item>
              {/each}
            </Select.Content>
          </Select.Root>
        </label>
        {#if dispatchDialogError}<div class="dialog-error" role="alert">{dispatchDialogError}</div>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button type="button" variant="outline" onclick={closeDispatchDialog}>取消</Button>
        <Button type="submit">{editingDispatchIndex === null ? '添加分流' : '保存修改'}</Button>
      </Dialog.Footer>
    </form>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={effectiveDialogOpen}>
  <Dialog.Content class="sm:max-w-[1000px]">
    <Dialog.Header>
      <Dialog.Title>生效配置</Dialog.Title>
    </Dialog.Header>
    <Dialog.Body class="effective-dialog-body">
      {#if effectiveLoading}
        <div class="state">加载中…</div>
      {:else if effectiveError}
        <div class="dialog-error" role="alert">{effectiveError}</div>
      {:else if effectiveInspection?.reason === 'no_active_proxy_profile'}
        <div class="state">暂无活动代理配置</div>
      {:else if effectiveInspection}
        <div class="effective-meta">
          <span>{effectiveInspection.activeProfileName ?? '未知配置'}</span>
          {#if effectiveInspection.effectiveDnsSourceLabel}
            <span class="source-enabled">DNS：{effectiveInspection.effectiveDnsSourceLabel}</span>
          {/if}
          {#each effectiveInspection.sources as configSource (configSource.id)}
            <span class:source-enabled={configSource.enabled}>{configSource.label}{configSource.count !== undefined ? ` · ${configSource.count}` : ''}</span>
          {/each}
        </div>
        <section class="diff-section">
          <div class="section-title">字段差异（{effectiveDiff.length}）</div>
          {#if effectiveDiff.length > 0}
            <div class="diff-list">
              {#each effectiveDiff as item (item.path)}
                <div class="diff-item">
                  <div><code>{item.path}</code><span>{item.source}</span></div>
                  <small title={compactConfigValue(item.before)}>基础：{compactConfigValue(item.before)}</small>
                  <small title={compactConfigValue(item.after)}>最终：{compactConfigValue(item.after)}</small>
                </div>
              {/each}
            </div>
          {:else}
            <div class="state compact">本次组合没有改变当前基础配置。</div>
          {/if}
        </section>
        <div class="config-preview-grid">
          <section><strong>基础配置</strong><pre>{JSON.stringify(effectiveInspection.baseConfig, null, 2)}</pre></section>
          <section><strong>最终有效配置</strong><pre>{JSON.stringify(effectiveInspection.effectiveConfig, null, 2)}</pre></section>
        </div>
      {/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button type="button" variant="outline" onclick={() => (effectiveDialogOpen = false)}>关闭</Button>
      <Button type="button" onclick={openEffectiveConfig} disabled={effectiveLoading}><RefreshCw />重新生成</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={removeServerDialogOpen}>
  <Dialog.Content class="sm:max-w-[520px]">
    <Dialog.Header>
      <Dialog.Title>删除 DNS 服务器「{removingServerName ?? ''}」？</Dialog.Title>
      <Dialog.Description>删除前请核对所有引用，确认后会原子更新全部引用；取消则保持原草稿不变。</Dialog.Description>
    </Dialog.Header>
    <Dialog.Body class="server-dialog-body">
      {#if removingServerRefs.length > 0}
        <div class="issues warning">
          <strong>当前服务器被以下 {removingServerRefs.length} 处配置引用：</strong>
          <ul class="remove-ref-list">
            {#each removingServerRefs as refItem}
              <li>{refItem.label}</li>
            {/each}
          </ul>
        </div>
        <label class="dispatch-dialog-field">
          <span>替换为其他 DNS 服务器</span>
          <Select.Root
            type="single"
            value={removeServerReplacement}
            onValueChange={(value) => { if (value) removeServerReplacement = value; }}
          >
            <Select.Trigger aria-label="删除服务器替换目标">{removeServerReplacement || '选择替换服务器'}</Select.Trigger>
            <Select.Content>
              {#each serverNames.filter((n) => n !== removingServerName) as candidate}
                <Select.Item value={candidate} label={candidate}>{candidate}</Select.Item>
              {/each}
            </Select.Content>
          </Select.Root>
          <small>将同步替换默认服务器、关联分流、解析策略与回退链，并清理该服务器的单独超时设置。</small>
        </label>
      {:else}
        <p class="state compact">该服务器未被默认服务器、分流规则或策略链引用，可直接删除。</p>
      {/if}
      {#if removeServerError}<div class="dialog-error" role="alert">{removeServerError}</div>{/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button type="button" variant="outline" onclick={cancelRemoveServer}>取消</Button>
      <Button type="button" variant="destructive" onclick={confirmRemoveServer}>
        {removingServerRefs.length > 0 ? '确认替换并删除' : '确认删除'}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={jsonDialogOpen}>
  <Dialog.Content class="sm:max-w-[760px]">
    <Dialog.Header>
      <Dialog.Title>编辑内核原生 DNS JSON</Dialog.Title>
      <Dialog.Description>应用后会更新表单草稿；仍需在主页面点击“保存并应用”才会提交到内核。</Dialog.Description>
    </Dialog.Header>
    <Dialog.Body class="json-dialog-body">
      <Textarea class="font-mono min-h-[min(54vh,480px)] resize-none" bind:value={nativeJson} spellcheck="false" aria-label="内核原生 DNS JSON 配置"></Textarea>
      {#if nativeError}<div class="dialog-error" role="alert">{nativeError}</div>{/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button type="button" variant="outline" onclick={closeJsonEditor}>取消</Button>
      <Button type="button" onclick={applyNativeJson}>应用到表单</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  .dns-shell {
    container-type: inline-size;
    container-name: dns-panel;
    max-width: 780px;
    width: 100%;
    min-width: 0;
    margin: 0 auto;
  }

  .dns-editor { min-width:0; width: 100%; margin:0; padding:0; border:0; }

  .dns-topbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px 10px;
    flex-wrap: wrap;
    margin-bottom: 12px;
  }

  .dns-topbar-left {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    min-width: 0;
    max-width: 100%;
  }

  .scope-inline {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    max-width: 100%;
    padding: 3px 6px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: color-mix(in srgb, var(--muted) 28%, transparent);
    font-size: 12px;
  }

  .scope-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    flex-shrink: 0;
    padding: 2px 7px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--muted-foreground);
    font: inherit;
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
    transition: background-color 120ms ease, color 120ms ease;
  }

  .scope-chip-name {
    max-width: 132px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .scope-chip:hover:not(:disabled) {
    color: var(--foreground);
  }

  .scope-chip.active {
    background: var(--card);
    color: var(--foreground);
    box-shadow: 0 1px 2px rgba(15, 23, 42, 0.06);
  }

  .scope-chip:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .scope-sep {
    color: var(--border);
    font-size: 11px;
    user-select: none;
  }

  .scope-dot {
    width: 6px;
    height: 6px;
    border-radius: 999px;
    background: var(--muted-foreground);
    opacity: 0.45;
  }

  .scope-dot.live {
    background: #16a34a;
    opacity: 1;
  }

  .dns-source-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px 12px;
    flex-wrap: wrap;
    margin-bottom: 14px;
    padding: 0 2px;
  }

  .dns-source-label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    color: var(--muted-foreground);
    font-size: 12px;
    font-weight: 500;
    white-space: nowrap;
  }

  .dns-source-pill {
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 2px 8px;
    border-radius: 999px;
    background: color-mix(in srgb, #16a34a 11%, transparent);
    color: #15803d;
    font-size: 11.5px;
    font-weight: 500;
  }

  .dns-source-control {
    flex-shrink: 0;
  }

  :global(.dark) .dns-source-pill {
    background: color-mix(in srgb, #4ade80 14%, transparent);
    color: #86efac;
  }

  .setting-copy.setting-copy-inline {
    flex-direction: row;
    align-items: center;
    gap: 6px;
  }

  .setting-inline-val {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    color: var(--muted-foreground);
    font-size: 12px;
  }

  .dns-notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    margin-bottom: 12px;
    padding: 8px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: color-mix(in srgb, var(--muted) 30%, transparent);
    color: var(--muted-foreground);
    font-size: 12px;
    line-height: 1.45;
  }

  .dns-group {
    margin-bottom: 16px;
  }

  .group-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 6px;
    padding: 0 2px;
  }

  .group-title-wrap {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex-wrap: wrap;
  }

  .group-title {
    color: var(--muted-foreground);
    font-size: 12px;
    font-weight: 600;
  }

  .group-card {
    border: 1px solid var(--border);
    border-radius: 11px;
    background: var(--card);
    overflow: hidden;
  }

  .section-head,
  .head-actions,
  .setting-row,
  .actions,
  .save-result {
    display: flex;
    align-items: center;
  }

  .section-head,
  .setting-row {
    justify-content: space-between;
  }

  .section-head {
    gap: 12px;
    margin-bottom: 10px;
  }

  .count-pill {
    padding: 0 6px;
    border-radius: 999px;
    background: var(--muted);
    color: var(--muted-foreground);
    font-size: 10.5px;
    font-variant-numeric: tabular-nums;
  }

  .head-actions {
    flex: none;
    gap: 2px;
    flex-wrap: wrap;
  }

  .head-actions :global(svg),
  .row-actions :global(svg) {
    width: 14px;
    height: 14px;
  }

  .setting-row {
    gap: 16px;
    padding: 11px 14px;
    border-bottom: 1px solid color-mix(in srgb, var(--border) 68%, transparent);
  }

  .setting-row:last-child {
    border-bottom: 0;
  }

  .setting-row-expandable {
    border-top: 1px solid color-mix(in srgb, var(--border) 68%, transparent);
  }

  .setting-row-btn {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    width: 100%;
    padding: 11px 14px;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .setting-row-btn:hover {
    background: color-mix(in srgb, var(--muted) 25%, transparent);
  }

  .exclude-body {
    padding: 0 14px 12px;
  }

  .setting-copy {
    display: flex;
    min-width: 0;
    flex: 1;
    flex-direction: column;
    gap: 2px;
  }

  .setting-copy strong {
    font-size: 13px;
    font-weight: 500;
    color: var(--foreground);
  }

  .setting-copy span {
    color: var(--muted-foreground);
    font-size: 11.5px;
    line-height: 1.4;
  }

  .setting-row :global([data-slot=select-trigger]) {
    min-width: 170px;
  }

  .list-card {
    display: flex;
    flex-direction: column;
  }

  .list-row {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 44px;
    padding: 7px 12px;
    border-bottom: 1px solid color-mix(in srgb, var(--border) 62%, transparent);
    transition: background-color 110ms ease;
  }

  .list-row:last-child {
    border-bottom: 0;
  }

  .list-row:hover {
    background: color-mix(in srgb, var(--muted) 24%, transparent);
  }

  .list-row.is-default {
    background: color-mix(in srgb, var(--primary) 3.5%, var(--card));
  }

  .list-row.endpoint-row {
    background: color-mix(in srgb, var(--muted) 16%, transparent);
  }

  .proto-tag {
    flex: none;
    min-width: 42px;
    text-align: center;
    padding: 2px 6px;
    border-radius: 5px;
    background: var(--muted);
    color: var(--muted-foreground);
    font-family: ui-monospace, monospace;
    font-size: 10.5px;
    font-weight: 600;
  }

  .proto-tag.endpoint {
    background: color-mix(in srgb, var(--primary) 12%, var(--background));
    color: var(--primary);
    font-family: inherit;
  }

  .row-primary {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex: 0 1 auto;
  }

  .row-primary strong {
    font-size: 12.5px;
    font-weight: 500;
    white-space: nowrap;
  }

  .mini-tag {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 1px 5px;
    border-radius: 999px;
    font-size: 10px;
    font-weight: 500;
    white-space: nowrap;
  }

  .mini-tag.primary {
    background: color-mix(in srgb, var(--primary) 12%, var(--background));
    color: var(--primary);
  }

  .mini-tag.muted {
    background: var(--muted);
    color: var(--muted-foreground);
  }

  .row-mono {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--muted-foreground);
    font-family: ui-monospace, monospace;
    font-size: 11.5px;
  }

  .row-index {
    flex: none;
    width: 24px;
    color: var(--muted-foreground);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }

  .row-match {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--foreground);
  }

  .row-target {
    flex: none;
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--muted-foreground);
    font-size: 11.5px;
  }

  .row-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
  }

  .list-empty {
    padding: 14px;
    color: var(--muted-foreground);
    font-size: 12px;
    text-align: center;
  }

  .effective-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 10px;
  }

  .effective-meta span {
    padding: 3px 7px;
    border: 1px solid var(--border);
    border-radius: 999px;
    color: var(--muted-foreground);
    font-size: 10px;
  }

  .effective-meta span.source-enabled {
    border-color: color-mix(in srgb, var(--primary) 35%, var(--border));
    color: var(--primary);
  }

  .inline-actions { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 7px; }

  .reference-warning,
  .empty-reference {
    margin-top: 7px;
    padding: 8px 9px;
    border: 1px solid rgba(239, 68, 68, .3);
    border-radius: 7px;
    color: var(--destructive);
    font-size: 11px;
  }

  .empty-reference { display: flex; align-items: center; justify-content: space-between; gap: 8px; color: var(--muted-foreground); border-color: var(--border); }

  .diff-section { display: flex; flex-direction: column; gap: 7px; }
  .diff-list { display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 7px; }
  .diff-item { min-width: 0; padding: 8px 9px; border: 1px solid var(--border); border-radius: 7px; background: color-mix(in srgb, var(--muted) 22%, transparent); }
  .diff-item > div { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin-bottom: 5px; }
  .diff-item code { overflow-wrap: anywhere; color: var(--foreground); font-size: 10.5px; }
  .diff-item span { flex: none; color: var(--primary); font-size: 9.5px; }
  .diff-item small { display: block; overflow: hidden; color: var(--muted-foreground); font-family: var(--font-mono); font-size: 9.5px; text-overflow: ellipsis; white-space: nowrap; }
  .config-preview-grid { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 10px; }
  .config-preview-grid section { min-width: 0; }
  .config-preview-grid strong { display: block; margin-bottom: 5px; font-size: 11px; }
  .config-preview-grid pre { max-height: 360px; overflow: auto; margin: 0; padding: 10px; border: 1px solid var(--border); border-radius: 7px; background: color-mix(in srgb, var(--muted) 30%, transparent); font-size: 9.5px; line-height: 1.45; white-space: pre; }
  .state.compact { min-height: 0; padding: 10px; }

  .section {
    padding: 14px 0;
    border-top: 1px solid var(--border);
  }

  .section-title {
    color: var(--foreground);
    font-size: 13px;
    font-weight: 600;
    letter-spacing: 0;
  }

  .system-note {
    color: var(--muted-foreground);
    font-size: 11px;
    line-height: 1.45;
  }

  .advanced-toggle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: 4px;
    padding: 5px 6px 5px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: color-mix(in srgb, var(--muted) 20%, transparent);
  }

  .advanced-toggle > button {
    display: flex;
    min-width: 0;
    flex: 1;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 2px 0;
    border: 0;
    background: transparent;
    color: var(--foreground);
    cursor: pointer;
    font: inherit;
    text-align: left;
  }

  .advanced-toggle > button span {
    display: flex;
    min-width: 0;
    flex-direction: column;
    gap: 2px;
  }

  .advanced-toggle strong {
    font-size: 11.5px;
  }

  .advanced-toggle > button :global(svg) {
    width: 14px;
    height: 14px;
    flex: none;
    transition: transform .15s ease;
  }

  .advanced-toggle > button :global(svg.expanded) {
    transform: rotate(180deg);
  }

  .advanced-actions {
    display: flex;
    flex: none;
    gap: 2px;
  }

  .advanced-actions :global(svg) {
    width: 13px;
    height: 13px;
  }

  .field-grid label span,
  .dialog-field-grid label > span {
    color: var(--muted-foreground);
    font-size: 11px;
  }

  .field-grid,
  .dialog-field-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 9px;
  }

  .field-grid {
    margin-top: 10px;
  }

  .reverse-grid {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }

  .field-grid label,
  .dialog-field-grid label {
    display: flex;
    min-width: 0;
    flex-direction: column;
    gap: 5px;
  }

  .field-grid .wide,
  .dialog-field-grid .wide {
    grid-column: 1 / -1;
  }

  .policy-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .policy-note {
    display: flex;
    align-items: flex-start;
    gap: 7px;
    padding: 9px 10px;
    border: 1px solid color-mix(in srgb, #f59e0b 35%, var(--border));
    border-radius: 8px;
    background: color-mix(in srgb, #f59e0b 8%, transparent);
    color: var(--muted-foreground);
    font-size: 10.5px;
    line-height: 1.45;
  }

  .policy-note :global(svg) {
    width: 14px;
    height: 14px;
    flex: none;
    color: #f59e0b;
  }

  .policy-grid {
    margin-top: 0;
  }

  .policy-block {
    min-width: 0;
    padding: 10px;
    border: 1px solid var(--border);
    border-radius: 9px;
    background: color-mix(in srgb, var(--muted) 20%, transparent);
  }

  .policy-block-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 8px;
  }

  .policy-block-head strong {
    font-size: 11.5px;
  }

  .policy-primary > span,
  .timeout-grid label > span {
    color: var(--muted-foreground);
    font-size: 10px;
    line-height: 1.4;
  }

  .policy-role-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }

  .policy-primary {
    display: grid;
    grid-template-columns: 72px minmax(0, 1fr);
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
  }

  .policy-primary :global([data-slot=select-trigger]),
  .fallback-row :global([data-slot=select-trigger]) {
    width: 100%;
  }

  .fallback-list {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .fallback-row {
    display: grid;
    grid-template-columns: 25px minmax(0, 1fr) auto auto auto;
    align-items: center;
    gap: 3px;
  }

  .fallback-order {
    color: var(--muted-foreground);
    font-size: 10px;
  }

  .empty.compact {
    min-height: 0;
    padding: 6px 0 1px;
    text-align: left;
  }

  .timeout-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
    gap: 7px;
  }

  .timeout-grid label {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .server-dialog-form,
  .dispatch-dialog-form {
    display: contents;
  }

  :global(.server-dialog-body),
  :global(.dispatch-dialog-body),
  :global(.effective-dialog-body),
  :global(.json-dialog-body) {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  :global(.effective-dialog-body) { max-height: min(72vh, 760px); overflow: auto; }

  :global(.server-dialog-body),
  :global(.dispatch-dialog-body) {
    max-height: min(68dvh, 640px);
    padding-right: 3px;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .dialog-field-grid + .dialog-field-grid {
    padding-top: 2px;
  }

  .dialog-field-grid small {
    color: var(--muted-foreground);
    font-size: 10px;
    font-weight: 400;
    line-height: 1.4;
  }

  .dispatch-dialog-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .dispatch-condition-form {
    display: grid;
    grid-template-columns: minmax(150px, .65fr) minmax(0, 1.35fr);
    gap: 12px;
  }

  .dispatch-condition-form :global([data-slot=select-trigger]) {
    width: 100%;
  }

  .dispatch-dialog-field > span {
    color: var(--muted-foreground);
    font-size: 10.5px;
  }

  .dispatch-dialog-field small {
    color: var(--muted-foreground);
    font-size: 10px;
  }

  .system-note {
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: color-mix(in srgb, var(--muted) 28%, transparent);
  }

  .dialog-error {
    padding: 9px 10px;
    border: 1px solid rgba(239, 68, 68, .3);
    border-radius: 8px;
    color: var(--destructive);
    font-size: 11.5px;
  }

  .empty,
  .state {
    padding: 20px;
    color: var(--muted-foreground);
    font-size: 12px;
    text-align: center;
  }

  .load-error {
    display: flex;
    min-height: 120px;
    align-items: center;
    justify-content: center;
    gap: 9px;
    padding: 20px;
    color: var(--destructive);
    font-size: 12px;
    text-align: center;
  }

  .load-error :global(svg) {
    width: 16px;
    flex: none;
  }

  .load-error span {
    max-width: 440px;
    overflow-wrap: anywhere;
  }

  .issues {
    display: block;
    gap: 7px;
    margin-top: 12px;
    padding: 9px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    color: var(--muted-foreground);
    font-size: 11.5px;
  }

  .capability-notes {
    margin-top: 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    font-size: 12px;
  }

  .capability-notes summary {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    padding: 9px 12px;
    cursor: pointer;
    list-style: none;
  }

  .capability-summary-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--foreground);
  }

  .capability-summary-hint {
    color: var(--muted-foreground);
    font-size: 11px;
  }

  .capability-notes-body {
    border-top: 1px solid var(--border);
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .capability-notes-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    color: var(--muted-foreground);
    font-size: 11.5px;
  }

  .capability-notes-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .capability-note-item {
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--card);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .capability-note-head {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .capability-note-category {
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--muted);
    color: var(--muted-foreground);
    font-size: 10.5px;
    font-weight: 500;
  }

  .capability-note-code {
    font-family: var(--font-mono);
    font-size: 10.5px;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--muted);
    color: var(--muted-foreground);
  }

  .capability-note-item p {
    margin: 0;
    color: var(--foreground);
    line-height: 1.45;
  }

  .capability-note-item small {
    color: var(--muted-foreground);
    line-height: 1.4;
  }

  .runtime-error-head {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .inherit-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    flex-wrap: wrap;
    padding: 16px;
  }

  .inherit-copy {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .inherit-copy strong {
    font-size: 13px;
    font-weight: 600;
  }

  .dns-test-bar {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .dns-test-result {
    padding: 9px 11px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    font-size: 12px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .dns-test-result-head {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .live-result-pre {
    margin: 4px 0 0;
    padding: 8px;
    border-radius: 6px;
    background: var(--background);
    font-size: 11px;
    overflow: auto;
    max-height: 180px;
  }

  .remove-ref-list {
    margin: 6px 0 0 18px;
    padding: 0;
    list-style: disc;
  }

  .issues.warning {
    border-color: rgba(245, 158, 11, .3);
    color: #b7791f;
  }

  .issues.error {
    border-color: rgba(239, 68, 68, .3);
    color: var(--destructive);
  }

  .actions,
  .save-result {
    position: sticky;
    bottom: 0;
    z-index: 2;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 8px;
    padding-block: 8px;
    background: var(--card);
  }

  .save-result {
    gap: 4px;
    color: var(--muted-foreground);
    font-size: 12px;
  }

  @media (max-width: 780px) {
    .config-preview-grid { grid-template-columns: 1fr; }

    .field-grid,
    .dialog-field-grid,
    .dispatch-condition-form,
    .policy-role-grid,
    .reverse-grid {
      grid-template-columns: 1fr;
    }

    .field-grid .wide,
    .dialog-field-grid .wide {
      grid-column: auto;
    }
  }

  @container dns-panel (max-width: 560px) {
    .head-actions {
      margin-left: auto;
    }

    .scope-chip-name {
      max-width: 104px;
    }

    .setting-row :global([data-slot=select-trigger]) {
      min-width: 148px;
    }

    .list-row {
      flex-wrap: wrap;
      gap: 4px 8px;
      padding: 9px 12px;
    }

    .row-match {
      flex: 1 0 calc(100% - 36px);
    }

    .row-actions {
      margin-left: auto;
    }

    .row-mono {
      flex: 1 0 100%;
      order: 3;
      padding-left: 44px;
    }

    .row-target {
      flex: 1 1 auto;
      max-width: none;
      order: 3;
      padding-left: 32px;
    }

    .row-target + .row-actions {
      order: 4;
    }
  }

  @container dns-panel (max-width: 340px) {
    .setting-row {
      align-items: stretch;
      flex-direction: column;
      gap: 8px;
    }

    .setting-row :global([data-slot=select-trigger]) {
      min-width: 0;
      width: 100%;
    }

    .setting-inline-val {
      justify-content: space-between;
    }

    .inherit-card {
      align-items: stretch;
      flex-direction: column;
      gap: 10px;
    }

    .advanced-toggle {
      align-items: stretch;
      flex-direction: column;
    }

    .advanced-actions {
      justify-content: flex-end;
    }
  }
</style>
