import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { register, stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';

register('./lib-alias-loader.mjs', import.meta.url);

const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
const coreSrc = readFileSync('src/lib/services/core.ts', 'utf8');
const dnsConfigSrc = readFileSync('src/lib/services/dns-config.ts', 'utf8');
const bypassDefaults = JSON.parse(readFileSync('src/lib/constants/bypass-defaults.json', 'utf8'));

const staticExitSource = readFileSync('src/lib/features/mobile-v2/static-exit-draft.svelte.ts', 'utf8');
const loadStaticExitOwner = new Function(
  '$state',
  'localStorage',
  stripTypeScriptTypes(staticExitSource.replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, ''))
    + '\nreturn { STATIC_EXIT_DRAFT_STORAGE_KEY, STATIC_EXIT_MODES, STATIC_EXIT_PROTOCOLS, STATIC_EXIT_RELAY_STRATEGIES, STATIC_EXIT_SCOPES, createDefaultStaticExitDraft, createNextStaticExitProxyEntry, sanitizeStaticExitDraft, formatStaticExitSummary, getStaticExitProtocolPatch, validateStaticExitDraft, buildStaticExitTopology, staticExitDraftStore };',
);

function loadStaticExitDraft(initialRaw = null) {
  const key = 'zero.mobile.staticExitDraft.v1';
  const storage = new Map([[key, initialRaw]]);
  // The store's persistence is independent of Svelte reactivity.
  const owner = loadStaticExitOwner((value) => value, {
    getItem: (key) => storage.get(key) ?? null,
    setItem: (key, value) => storage.set(key, value),
  });
  return { ...owner, readRaw: () => storage.get(key) };
}

function loadPureCoreMappers() {
  const mapStart = coreSrc.indexOf('export function mapProxyModeStatus(');
  const mapEnd = coreSrc.indexOf('function mapCoreOverview(');
  assert.ok(mapStart >= 0 && mapEnd > mapStart, 'mapProxyModeStatus must exist in core.ts');
  const helperStart = coreSrc.indexOf('function objectFrom(');
  const helperEnd = coreSrc.indexOf('function uptimeFromProcess(');
  assert.ok(helperStart >= 0 && helperEnd > helperStart, 'core mapper helpers must exist in core.ts');
  const combined = `${coreSrc.slice(helperStart, helperEnd)}\n${coreSrc
    .slice(mapStart, mapEnd)
    .replace(/\bexport\s+(?=function\b)/g, '')}`;
  const js = stripTypeScriptTypes(combined, { mode: 'strip' });
  return new Function(`${js}\nreturn { mapProxyModeStatus };`)();
}

function loadPureCoreErrorHelpers() {
  const startMarker = 'export function getAppErrorInfo(';
  const endMarker = 'export function handleAppError(';
  const start = coreSrc.indexOf(startMarker);
  const end = coreSrc.indexOf(endMarker);
  assert.ok(start >= 0 && end > start, 'getAppErrorInfo must exist in core.ts');
  const errorHelpersJs = stripTypeScriptTypes(
    coreSrc.slice(start, end).replace(/\bexport\s+(?=function\b)/g, ''),
    { mode: 'strip' },
  );
  return new Function(
    `${errorHelpersJs}\nreturn { getAppErrorInfo, getAppErrorMessage };`,
  )();
}

function loadPureDnsConfigHelpers() {
  const startMarker = "export const DNS_DETOUR_ROUTE_FINAL = '$route_final';";
  const endMarker = 'export async function loadGlobalDnsSettings(';
  const start = dnsConfigSrc.indexOf(startMarker);
  const end = dnsConfigSrc.indexOf(endMarker);
  assert.ok(start >= 0 && end > start, 'pure DNS config section must exist in dns-config.ts');
  const tsSlice = dnsConfigSrc
    .slice(start, end)
    .replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, '');
  const jsSlice = stripTypeScriptTypes(tsSlice, { mode: 'strip' });
  const factory = new Function(
    `${jsSlice}\nreturn { DNS_DETOUR_ROUTE_FINAL, createRecommendedDnsConfig, getDnsAddressFamilyPolicy, projectDnsSettings, readDnsSettings, setDnsAddressFamilyPolicy, setDnsMode, validateDnsDraft };`,
  );
  return factory();
}

function loadPureHelpersFromState(dnsConfigHelpers, coreErrorHelpers) {
  const startMarker = 'export type RemoteDnsValidationResult =';
  const endMarker = 'function hasTauriBackend(): boolean {';
  const start = stateSrc.indexOf(startMarker);
  const end = stateSrc.indexOf(endMarker);
  assert.ok(start >= 0 && end > start, 'pure helper section must exist in state.svelte.ts');
  const tsSlice = stateSrc
    .slice(start, end)
    .replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, '');
  const jsSlice = stripTypeScriptTypes(tsSlice, { mode: 'strip' });
  const factory = new Function(
    'bypassDefaults',
    'createRecommendedDnsConfig',
    'getDnsAddressFamilyPolicy',
    'projectDnsSettings',
    'readDnsSettings',
    'setDnsAddressFamilyPolicy',
    'setDnsMode',
    'validateDnsDraft',
    'getAppErrorInfo',
    `${jsSlice}\nreturn { CONNECTION_DOG_OPTIONS, isConnectionDogStyle, getConnectionDogLabel, validateRemoteDnsInput, validateOptionalDnsInput, formatDnsServerToRemoteDns, parseDnsExcludeDomains, formatMobileDnsSummary, readMobileDnsFromConfig, createRecommendedMobileDnsDraft, buildMobileDnsDraft, computeDnsSnapshotDigest, checkDnsConcurrency, buildMobileDnsPatch, readEffectiveTunDualStack, readEffectiveTunMtu, readEffectiveTunSniff, readEffectiveTunSniffOverrideDestination, readTunBypassLanFromConfig, mergeBypassLanRules, DEFAULT_URL_TEST_URL, DEFAULT_URL_TEST_TOLERANCE_MS, DEFAULT_LOCAL_PROXY_HOST, DEFAULT_LOCAL_PROXY_PORT, DEFAULT_TUN_MTU, MIN_TUN_MTU, MAX_TUN_MTU, URL_TEST_PRESETS, validateUrlTestUrl, validateUrlTestTolerance, formatUrlTestHostSubtitle, isValidLocalProxyHost, validateLocalProxyEndpoint, buildLocalProxyPartialPatch, buildUrlTestPartialPatch, formatLocalProxyEndpoint, formatMixedEndpointSummary, validateTunMtu, parseCustomBypassRules, extractCustomBypassRules, buildBypassConfigWithCustomRules, OVERVIEW_MBPS_TO_BPS, overviewRateMbToBps, extractMobileSpeedSeries, validateProfileWebsiteUrl, validateSubscriptionHttpUrl, buildSubscriptionImportPayload, formatFlowCloseError, summarizeFlowCloseReceipt, resolvePowerOrbTapAction, summarizeCloseConnectionsOutcome, isDnsConflictError, validateDnsSavePreconditions, validateBatchCloseInventoryId, formatMobileErrorMessage, resolveDisconnectFailureDisposition, resolveMobileLivePollingScope, resolveMobileSessionBytes, resolveMobileConnectionVisualState, shouldApplyLiveSessionUpdate, isNoActiveProxyConfigMessage, resolveMobileProxyMode, resolveMobileProxyModeUnconfirmed, shouldMobilePowerToggleDisconnect, resolveMobilePowerOpAction, commitPlatformSnapshot, MOBILE_TOAST_DURATION_MS, inferMobileToastTone, createMobileToastPayload, resolveMobileToastIconTone, resolveAndroidTunToggleOutcome, applySubscriptionReceiptToProfile, mergeProxyConfigsWithSubscriptions, resolveNodeProbeTargets, resolveNodeProbeBannerState, resolveMobileSystemProxySupported, resolveAndroidSystemProxyToggleOutcome, SUBSCRIPTION_SYNC_PROGRESS_EVENT, shouldAutoActivateImportedSubscription, resolveFallbackActivatableProfileId, isAutomaticPolicyGroupKind, resolveNextProgressToastState, formatSubscriptionSyncStageLabel, UNEXPECTED_DISCONNECT_MESSAGE, evaluateUnexpectedDisconnectTransition, resolveMobileUptimeSeconds, createVisibilityPausedInterval };`,
  );
  return factory(
    bypassDefaults,
    dnsConfigHelpers.createRecommendedDnsConfig,
    dnsConfigHelpers.getDnsAddressFamilyPolicy,
    dnsConfigHelpers.projectDnsSettings,
    dnsConfigHelpers.readDnsSettings,
    dnsConfigHelpers.setDnsAddressFamilyPolicy,
    dnsConfigHelpers.setDnsMode,
    dnsConfigHelpers.validateDnsDraft,
    coreErrorHelpers.getAppErrorInfo,
  );
}

function loadDemoDataModule() {
  const demoSrc = readFileSync('src/lib/features/mobile-v2/demo-data.ts', 'utf8');
  const stripped = demoSrc.replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, '');
  const jsSlice = stripTypeScriptTypes(stripped, { mode: 'strip' });
  const factory = new Function(
    `${jsSlice}\nreturn { DEMO_PROFILES, DEMO_CONNECTIONS, getDemoConnectionCounts, getDemoConnectionsForMode };`,
  );
  return factory();
}

const coreMappers = loadPureCoreMappers();
const coreErrorHelpers = loadPureCoreErrorHelpers();
const dnsConfigHelpers = loadPureDnsConfigHelpers();
const helpers = loadPureHelpersFromState(dnsConfigHelpers, coreErrorHelpers);
const demoModule = loadDemoDataModule();

test('F3: validateRemoteDnsInput & validateOptionalDnsInput accept IPv4, IPv6, DoH, DoT, DoQ, UDP, system and reject invalid inputs', () => {
  const ipv4 = helpers.validateRemoteDnsInput('8.8.8.8');
  assert.equal(ipv4.ok, true);
  assert.deepEqual(ipv4.server, { type: 'udp', host: '8.8.8.8', port: 53 });
  assert.equal(ipv4.normalized, '8.8.8.8');

  const ipv4Port = helpers.validateRemoteDnsInput('1.1.1.1:5353');
  assert.equal(ipv4Port.ok, true);
  assert.deepEqual(ipv4Port.server, { type: 'udp', host: '1.1.1.1', port: 5353 });
  assert.equal(ipv4Port.normalized, '1.1.1.1:5353');

  const ipv6 = helpers.validateRemoteDnsInput('2606:4700:4700::1111');
  assert.equal(ipv6.ok, true);
  assert.deepEqual(ipv6.server, { type: 'udp', host: '2606:4700:4700::1111', port: 53 });

  const doh = helpers.validateRemoteDnsInput('https://dns.google/dns-query');
  assert.equal(doh.ok, true);
  assert.deepEqual(doh.server, {
    type: 'doh',
    host: 'dns.google',
    port: 443,
    path: '/dns-query',
  });
  assert.equal(doh.normalized, 'https://dns.google/dns-query');

  const dot = helpers.validateRemoteDnsInput('tls://1.1.1.1:853');
  assert.equal(dot.ok, true);
  assert.deepEqual(dot.server, { type: 'dot', host: '1.1.1.1', port: 853 });
  assert.equal(dot.normalized, 'tls://1.1.1.1');

  const doq = helpers.validateRemoteDnsInput('quic://dns.adguard-dns.com:853');
  assert.equal(doq.ok, true);
  assert.deepEqual(doq.server, { type: 'doq', host: 'dns.adguard-dns.com', port: 853 });
  assert.equal(doq.normalized, 'quic://dns.adguard-dns.com');

  const sys = helpers.validateRemoteDnsInput('SYSTEM');
  assert.equal(sys.ok, true);
  assert.deepEqual(sys.server, { type: 'system' });
  assert.equal(sys.normalized, 'system');

  const emptyOpt = helpers.validateOptionalDnsInput('   ');
  assert.deepEqual(emptyOpt, { ok: true, empty: true, normalized: '', server: undefined });

  const filledOpt = helpers.validateOptionalDnsInput('223.5.5.5');
  assert.equal(filledOpt.ok, true);
  assert.equal(filledOpt.empty, false);
  assert.deepEqual(filledOpt.server, { type: 'udp', host: '223.5.5.5', port: 53 });

  for (const invalid of ['', '   ', 'abc', '999.999.1.1', 'http://1.1.1.1/dns-query', '1.1.1.1:99999', '1.1.1.1 bad']) {
    const res = helpers.validateRemoteDnsInput(invalid);
    assert.equal(res.ok, false, `expected "${invalid}" to be rejected`);
  }
});

test('F3: canonical 3-mode DNS (fake_ip / real / disabled), dnsHijack, servers, address_family, Fake-IP fields, and untouched desktop preservation', () => {
  const existing = {
    enabled: true,
    dnsHijack: false,
    config: {
      servers: {
        cloudflare: {
          type: 'doh',
          host: 'cloudflare-dns.com',
          port: 443,
          path: '/dns-query',
          bootstrap: ['1.1.1.1'],
          detour: '$route_final',
        },
        alidns: {
          type: 'doh',
          host: 'dns.alidns.com',
          port: 443,
          path: '/dns-query',
          bootstrap: ['223.5.5.5'],
        },
        corp: {
          type: 'udp',
          host: '10.0.0.53',
          port: 53,
        },
      },
      default_server: 'cloudflare',
      dispatch: [
        { condition: { type: 'domain', values: ['cn'] }, server: 'alidns' },
        { condition: { type: 'domain', values: ['corp.internal'] }, server: 'corp' },
      ],
      cache: { max_entries: 2048, max_ttl_seconds: 600 },
      reverse_mapping: { max_entries: 1024, max_domains_per_address: 8, max_ttl_seconds: 300 },
      policy: {
        timeout_ms: 4500,
        fallback_servers: ['alidns'],
        node_server: 'alidns',
        direct_server: 'alidns',
        address_family: 'prefer_ipv4',
        reject_address_cidrs: ['0.0.0.0/32'],
      },
      answer: {
        type: 'fake_ip',
        cidr: '198.18.0.0/16',
        ipv6_cidr: 'fc00::/64',
        ttl_seconds: 43200,
        max_entries: 4096,
        exclude_domains: ['local.test'],
      },
    },
  };

  // 1. Read canonical config into mobile snapshot
  const initial = helpers.readMobileDnsFromConfig(existing);
  assert.deepEqual(initial, {
    mode: 'fake_ip',
    defaultServer: 'https://cloudflare-dns.com/dns-query',
    directServer: 'https://dns.alidns.com/dns-query',
    nodeServer: 'https://dns.alidns.com/dns-query',
    addressFamily: 'prefer_ipv4',
    fakeIpExcludeDomains: ['local.test'],
  });

  // 2. Update default/direct/node servers, address_family, and Fake-IP fields in fake_ip mode
  const fakeIpPatchResult = helpers.buildMobileDnsDraft(existing, {
    mode: 'fake_ip',
    defaultServer: 'https://dns.google/dns-query',
    directServer: '223.5.5.5',
    nodeServer: 'https://dns.alidns.com/dns-query',
    addressFamily: 'prefer_ipv6',
    fakeIpExcludeDomains: 'local.test, *.lan\nprinter.home, local.test',
  });
  assert.equal(fakeIpPatchResult.ok, true, fakeIpPatchResult.error);
  const fakeIpPatch = fakeIpPatchResult.projected;

  assert.equal(fakeIpPatch.enabled, true);
  assert.equal(fakeIpPatch.dnsHijack, false);
  assert.equal(fakeIpPatch.config.default_server, 'cloudflare');
  assert.equal(fakeIpPatch.config.servers.cloudflare.host, 'dns.google');
  assert.equal(fakeIpPatch.config.servers.cloudflare.detour, '$route_final');
  // alidns is referenced by dispatch & node_server, so editing direct_server must NOT overwrite alidns
  assert.deepEqual(fakeIpPatch.config.servers.alidns, existing.config.servers.alidns);
  assert.deepEqual(fakeIpPatch.config.servers.corp, existing.config.servers.corp);
  assert.equal(fakeIpPatch.config.policy.direct_server, 'direct');
  assert.deepEqual(fakeIpPatch.config.servers.direct, { type: 'udp', host: '223.5.5.5', port: 53 });
  assert.equal(fakeIpPatch.config.policy.node_server, 'alidns');
  assert.equal(fakeIpPatch.config.policy.address_family, 'prefer_ipv6');
  assert.equal(fakeIpPatch.config.policy.timeout_ms, 4500);
  assert.deepEqual(fakeIpPatch.config.policy.reject_address_cidrs, ['0.0.0.0/32']);
  assert.deepEqual(fakeIpPatch.config.dispatch, existing.config.dispatch);
  assert.deepEqual(fakeIpPatch.config.cache, existing.config.cache);
  assert.deepEqual(fakeIpPatch.config.reverse_mapping, existing.config.reverse_mapping);
  assert.equal(fakeIpPatch.config.answer.type, 'fake_ip');
  assert.equal(fakeIpPatch.config.answer.cidr, '198.18.0.0/16');
  assert.equal(fakeIpPatch.config.answer.ipv6_cidr, 'fc00::/64');
  assert.equal(fakeIpPatch.config.answer.ttl_seconds, 43200);
  assert.equal(fakeIpPatch.config.answer.max_entries, 4096);
  assert.deepEqual(fakeIpPatch.config.answer.exclude_domains, ['local.test', '*.lan', 'printer.home']);

  const afterFakeIp = helpers.readMobileDnsFromConfig(fakeIpPatch);
  assert.deepEqual(afterFakeIp, {
    mode: 'fake_ip',
    defaultServer: 'https://dns.google/dns-query',
    directServer: '223.5.5.5',
    nodeServer: 'https://dns.alidns.com/dns-query',
    addressFamily: 'prefer_ipv6',
    fakeIpExcludeDomains: ['local.test', '*.lan', 'printer.home'],
  });

  // 3. Switch to real IP mode without changing capture, using ipv4_only, and cleared directServer
  const realPatchResult = helpers.buildMobileDnsDraft(fakeIpPatch, {
    mode: 'real',
    defaultServer: 'https://dns.google/dns-query',
    directServer: '',
    nodeServer: '119.29.29.29',
    addressFamily: 'ipv4_only',
    fakeIpExcludeDomains: '',
  });
  assert.equal(realPatchResult.ok, true, realPatchResult.error);
  const realPatch = realPatchResult.projected;
  assert.equal(realPatch.enabled, true);
  assert.equal(realPatch.dnsHijack, false);
  assert.equal(realPatch.config.answer.type, 'real');
  assert.equal(realPatch.config.policy.address_family, 'ipv4_only');
  assert.equal(realPatch.config.policy.direct_server, undefined);
  assert.equal(realPatch.config.policy.node_server, 'node');
  assert.deepEqual(realPatch.config.servers.node, { type: 'udp', host: '119.29.29.29', port: 53 });
  assert.deepEqual(realPatch.config.dispatch, existing.config.dispatch);

  const afterReal = helpers.readMobileDnsFromConfig(realPatch);
  assert.equal(afterReal.mode, 'real');
  assert.equal(afterReal.directServer, '');
  assert.equal(afterReal.nodeServer, '119.29.29.29');
  assert.equal(afterReal.addressFamily, 'ipv4_only');

  // 4. Switch to disabled mode: turns off enabled & dnsHijack while preserving servers, dispatch, and policy
  const disabledPatchResult = helpers.buildMobileDnsDraft(realPatch, {
    mode: 'disabled',
    defaultServer: '9.9.9.9',
    directServer: '',
    nodeServer: '119.29.29.29',
    addressFamily: 'ipv6_only',
    fakeIpExcludeDomains: '',
  });
  assert.equal(disabledPatchResult.ok, true, disabledPatchResult.error);
  const disabledPatch = disabledPatchResult.projected;
  assert.equal(disabledPatch.enabled, false);
  assert.equal(disabledPatch.dnsHijack, false);
  assert.equal(disabledPatch.config.policy.address_family, 'ipv6_only');
  assert.deepEqual(disabledPatch.config.dispatch, existing.config.dispatch);
  assert.deepEqual(disabledPatch.config.servers.corp, existing.config.servers.corp);
  const afterDisabled = helpers.readMobileDnsFromConfig(disabledPatch);
  assert.equal(afterDisabled.mode, 'disabled');
  assert.equal(afterDisabled.defaultServer, '9.9.9.9');
});

test('F3: canonical validateDnsDraft catches invalid Fake-IP CIDR, invalid IPv6 CIDR, and missing node_server with detour', () => {
  const recommended = helpers.createRecommendedMobileDnsDraft('fake_ip');
  assert.equal(recommended.snapshot.mode, 'fake_ip');
  assert.equal(recommended.snapshot.defaultServer, 'https://cloudflare-dns.com/dns-query');
  assert.equal(recommended.snapshot.directServer, '');
  assert.equal(recommended.snapshot.nodeServer, 'https://dns.alidns.com/dns-query');
  assert.equal(recommended.snapshot.addressFamily, 'prefer_ipv4');

  const input = recommended.snapshot;
  assert.equal(helpers.buildMobileDnsDraft(recommended.baseConfig, input).ok, true);
  for (const [ranges, field] of [
    [{ cidr: '198.18.0.0' }, 'answer.cidr'],
    [{ ipv6_cidr: '198.18.0.0/15' }, 'answer.ipv6_cidr'],
  ]) {
    const imported = structuredClone(recommended.baseConfig);
    Object.assign(imported.config.answer, ranges);
    const result = helpers.buildMobileDnsDraft(imported, input);
    assert.equal(result.ok, false);
    assert.ok(result.issues.some((issue) => issue.field === field));
  }
  const missingNode = helpers.buildMobileDnsDraft(recommended.baseConfig, { ...input, nodeServer: '' });
  assert.equal(missingNode.ok, false);
  assert.ok(missingNode.issues.some((issue) => issue.field === 'policy.node_server'));

  for (const ipv6 of [undefined, 'fd42::/96']) {
    const imported = structuredClone(recommended.baseConfig);
    imported.config.answer.cidr = '198.19.0.0/16';
    imported.config.answer.ipv6_cidr = ipv6;
    const edit = helpers.buildMobileDnsDraft(imported, { ...input, addressFamily: 'prefer_ipv6' });
    assert.equal(edit.ok, true);
    assert.equal(edit.projected.config.answer.cidr, '198.19.0.0/16');
    assert.equal(edit.projected.config.answer.ipv6_cidr, ipv6);
    const reset = helpers.createRecommendedMobileDnsDraft('fake_ip', imported);
    assert.equal(reset.baseConfig.config.answer.cidr, '198.19.0.0/16');
    assert.equal(reset.baseConfig.config.answer.ipv6_cidr, ipv6);
  }

  // Recommended real mode has dnsHijack=false and real answer
  const recommendedReal = helpers.createRecommendedMobileDnsDraft('real');
  assert.equal(recommendedReal.snapshot.mode, 'real');
  assert.equal(recommendedReal.baseConfig.config.answer.type, 'real');
});

test('F3: formatMobileDnsSummary displays all 3 modes and active remote/direct DNS cleanly', () => {
  assert.deepEqual(
    helpers.formatMobileDnsSummary('fake_ip', 'https://cloudflare-dns.com/dns-query', ''),
    {
      modeLabel: 'Fake-IP',
      subtitle: '远程 https://cloudflare-dns.com/dns-query',
    },
  );
  assert.deepEqual(
    helpers.formatMobileDnsSummary('real', 'https://1.1.1.1/dns-query', '223.5.5.5'),
    {
      modeLabel: '真实 IP',
      subtitle: '远程 1.1.1.1 · 直连 223.5.5.5',
    },
  );
  assert.deepEqual(
    helpers.formatMobileDnsSummary('disabled', '1.1.1.1', '223.5.5.5'),
    {
      modeLabel: '已停用',
      subtitle: '跟随系统解析',
    },
  );
});

test('F3: mergeBypassLanRules preserves existing custom bypass rules when toggling LAN bypass on/off', () => {
  const existingWithCustom = {
    localNetworks: false,
    rules: [...bypassDefaults, 'corp.internal', '100.64.0.0/10'],
  };

  assert.equal(helpers.readTunBypassLanFromConfig(existingWithCustom), true);

  // Turning LAN bypass OFF removes ONLY default LAN entries and keeps custom rules intact
  const disabled = helpers.mergeBypassLanRules(existingWithCustom, false);
  assert.equal(disabled.localNetworks, false);
  assert.deepEqual(disabled.rules, ['corp.internal', '100.64.0.0/10']);
  assert.equal(helpers.readTunBypassLanFromConfig(disabled), false);

  // Turning LAN bypass ON restores default LAN entries while preserving custom rules without duplicates
  const reenabled = helpers.mergeBypassLanRules(disabled, true);
  assert.equal(reenabled.localNetworks, true);
  assert.ok(reenabled.rules.includes('corp.internal'));
  assert.ok(reenabled.rules.includes('100.64.0.0/10'));
  for (const entry of bypassDefaults) {
    assert.ok(reenabled.rules.includes(entry), `missing default LAN entry ${entry}`);
  }
  assert.equal(reenabled.rules.length, bypassDefaults.length + 2);
  assert.equal(helpers.readTunBypassLanFromConfig(reenabled), true);

  // Toggling from legacy localNetworks:true + custom rules also preserves custom rules
  const legacyEnabled = { localNetworks: true, rules: ['intranet.example', '192.168.0.0/16'] };
  const legacyDisabled = helpers.mergeBypassLanRules(legacyEnabled, false);
  assert.deepEqual(legacyDisabled, { localNetworks: false, rules: ['intranet.example'] });
});

test('F3/F5/F6/F9/F12/F13: settings views and state.svelte.ts honor data honesty, touch targets, and disabled styling', () => {
  const dnsView = readFileSync('src/lib/components/mobile-v2/settings/DnsView.svelte', 'utf8');
  const tunView = readFileSync('src/lib/components/mobile-v2/home/TunDetailView.svelte', 'utf8');
  const batteryView = readFileSync('src/lib/components/mobile-v2/settings/BatteryView.svelte', 'utf8');
  const logsView = readFileSync('src/lib/components/mobile-v2/settings/LogsView.svelte', 'utf8');
  const mixedPortView = readFileSync('src/lib/components/mobile-v2/settings/MixedPortView.svelte', 'utf8');
  const appBypassView = readFileSync('src/lib/components/mobile-v2/settings/AppBypassView.svelte', 'utf8');
  const aboutView = readFileSync('src/lib/components/mobile-v2/settings/AboutView.svelte', 'utf8');
  const settingsView = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');

  // F3: state.svelte.ts never sends bypass rules: [] and aligns with canonical dns-config.ts
  assert.doesNotMatch(stateSrc, /bypass:\s*\{\s*localNetworks:\s*enabled,\s*rules:\s*\[\]\s*\}/);
  assert.match(stateSrc, /from '\$lib\/services\/dns-config'/);
  assert.match(stateSrc, /readDnsSettings\(/);
  assert.match(stateSrc, /projectDnsSettings\(/);
  assert.match(stateSrc, /setDnsMode\(/);
  assert.match(stateSrc, /setDnsAddressFamilyPolicy\(/);
  assert.match(stateSrc, /validateDnsDraft\(/);
  assert.match(stateSrc, /createRecommendedDnsConfig\(/);
  assert.match(stateSrc, /buildMobileDnsDraft\(/);
  assert.match(stateSrc, /mergeBypassLanRules\(/);
  assert.match(dnsView, /validateRemoteDnsInput\(/);
  assert.match(dnsView, /validateOptionalDnsInput\(/);
  assert.match(dnsView, /buildMobileDnsDraft\(/);
  assert.match(dnsView, /createRecommendedMobileDnsDraft\(/);
  assert.match(dnsView, /value="fake_ip"/);
  assert.match(dnsView, /value="real"/);
  assert.match(dnsView, /value="disabled"/);
  assert.doesNotMatch(tunView, /接管 VPN 内的 DNS|setTunDnsHijack/);
  assert.match(dnsView, /默认 DNS/);
  assert.match(dnsView, /国内直连 DNS/);
  assert.match(dnsView, /IP 版本/);
  assert.match(dnsView, /IPv4 优先/);
  assert.match(dnsView, /IPv6 优先/);
  assert.match(dnsView, /仅 IPv4/);
  assert.match(dnsView, /仅 IPv6/);
  assert.match(dnsView, /高级选项/);
  assert.match(dnsView, /代理节点 DNS/);
  assert.match(dnsView, /from '\$lib\/components\/ui\/select'/);
  assert.match(dnsView, /from '\$lib\/components\/ui\/textarea'/);
  assert.match(dnsView, /恢复推荐配置/);
  assert.match(settingsView, /formatMobileDnsSummary\(/);

  // F5: BatteryView & SettingsView use real Android system integration (no fake placebo toasts)
  assert.doesNotMatch(batteryView, /showToast\(/);
  assert.match(batteryView, /openBatteryOptimizationSettings\(\)/);
  assert.match(batteryView, /refreshMobileSystemStatus\(\)/);
  assert.match(batteryView, /visibilitychange/);
  assert.match(batteryView, /电池优化状态：已忽略（后台保活已就绪）/);
  assert.match(batteryView, /电池优化状态：未忽略（锁屏后可能被系统限制）/);
  assert.match(batteryView, /前往系统开启电池豁免/);
  assert.match(batteryView, /openOemBatterySettings\(\)/);
  assert.match(batteryView, /ZNet Sink/);
  assert.match(settingsView, /mobileApp\.setAutoStartEnabled/);
  assert.match(settingsView, /mobileApp\.openAutoStartSettings/);
  assert.match(settingsView, /mobileApp\.ignoringBatteryOptimizations/);
  assert.match(settingsView, /重启自动启动，前往系统开启权限/);
  assert.match(settingsView, /重启自动启动，需在系统设置中开启/);
  assert.doesNotMatch(settingsView, /系统重启后自动恢复运行/);
  assert.match(stateSrc, /getMobileSystemIntegrationStatus\(\)/);
  assert.match(stateSrc, /setNativeAutoStartEnabled\(/);
  assert.match(stateSrc, /openNativeBatteryOptimizationSettings\(\)/);
  assert.match(stateSrc, /openNativeOemBatterySettings\(\)/);
  assert.match(stateSrc, /openNativeAutoStartSettings\(\)/);

  // F6: LogsView uses unified native clipboard service and reports failure honestly
  assert.match(logsView, /await copyTextToClipboard\(/);
  assert.doesNotMatch(logsView, /navigator\.clipboard/);
  assert.match(logsView, /复制失败，请手动长按复制/);
  assert.match(logsView, /filteredLogs\.length > 0/);

  // F12: disabled styling on action buttons
  for (const [name, src] of [
    ['DnsView', dnsView],
    ['MixedPortView', mixedPortView],
    ['LogsView', logsView],
    ['BatteryView', batteryView],
  ]) {
    assert.match(src, /disabled:text-m-disabled-fg/, `${name} must include disabled:text-m-disabled-fg`);
    assert.match(src, /disabled:cursor-not-allowed/, `${name} must include disabled:cursor-not-allowed`);
  }

  // F13: AppBypassView supports 3-state Select (all/direct/proxy), real app states, and search miss
  assert.match(appBypassView, /Select\.Root/);
  assert.match(appBypassView, /未找到匹配的应用/);
  assert.match(appBypassView, /暂未检测到已安装应用/);
  assert.match(appBypassView, /\{#if mode === 'all'\}/);

  // F9: no data-mobile-compact shrinking buttons in non-chip settings/* (LogsView uses compact chips with 44px pseudo-target & non-overlapping wrap spacing)
  assert.match(logsView, /data-mobile-compact/);
  assert.match(logsView, /gap-y-3/);
  assert.match(logsView, /after:-inset-y-1\.5/);
  for (const [name, src] of [
    ['DnsView', dnsView],
    ['BatteryView', batteryView],
    ['LogsView', logsView],
    ['MixedPortView', mixedPortView],
    ['AppBypassView', appBypassView],
    ['AboutView', aboutView],
    ['SettingsView', settingsView],
  ]) {
    if (name !== 'LogsView') {
      assert.doesNotMatch(src, /data-mobile-compact/, `${name} must not use data-mobile-compact`);
    }
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /\bdemoMode\b/, `${name} must not branch on demoMode`);
  }

  // Non-breaking helpers in state.svelte.ts
  assert.match(stateSrc, /get probeAborted\(\): boolean/);
  assert.match(stateSrc, /async createEmptyLocalProfile\([\s\S]*?name: string/);
  assert.match(stateSrc, /async updateProfileAutoUpdate\(id: string, hours: number\)/);
  assert.match(stateSrc, /async renameProfile\(id: string, name: string, url\?: string\): Promise<boolean>/);
  assert.match(stateSrc, /async importLocalConfig\([\s\S]*?content: string,[\s\S]*?name\?: string/);
  assert.match(stateSrc, /get tunSubtitle\(\): string/);
  assert.match(stateSrc, /clearToast\(\)/);
});

test('P0-1 & P2-1: overviewRateMbToBps and extractMobileSpeedSeries convert MB/s to B/s across 60 samples', () => {
  assert.equal(helpers.OVERVIEW_MBPS_TO_BPS, 1_000_000);
  assert.equal(helpers.overviewRateMbToBps(8.62), 8_620_000);
  assert.equal(helpers.overviewRateMbToBps(0.001), 1_000);
  assert.equal(helpers.overviewRateMbToBps(0), 0);
  assert.equal(helpers.overviewRateMbToBps(-2.5), 0);
  assert.equal(helpers.overviewRateMbToBps(undefined), 0);
  assert.equal(helpers.overviewRateMbToBps(Number.NaN), 0);

  const history = Array.from({ length: 75 }, (_, i) => ({
    down: (i + 1) * 0.5,
    up: (i + 1) * 0.1,
  }));
  const downSeries = helpers.extractMobileSpeedSeries(history, 'down', 60);
  const upSeries = helpers.extractMobileSpeedSeries(history, 'up', 60);
  assert.equal(downSeries.length, 60);
  assert.equal(upSeries.length, 60);
  // First element of 60-sample tail from 75 items is index 15 -> value 16 * 0.5 MB/s = 8_000_000 B/s
  assert.equal(downSeries[0], 8_000_000);
  assert.equal(downSeries.at(-1), 37_500_000);
  assert.equal(Math.round(upSeries.at(-1)), 7_500_000);
});

test('P0-4: buildSubscriptionImportPayload forwards updateIntervalSecs and userAgent cleanly', () => {
  const full = helpers.buildSubscriptionImportPayload(
    '  https://sub.example.net/api/v1/feed?token=abc  ',
    '  主力订阅  ',
    { updateIntervalSecs: 21600, userAgent: '  Zero/0.0.3  ' },
  );
  assert.deepEqual(full, {
    name: '主力订阅',
    url: 'https://sub.example.net/api/v1/feed?token=abc',
    enabled: true,
    updateIntervalSecs: 21600,
    userAgent: 'Zero/0.0.3',
  });

  // Omits invalid/zero interval and blank userAgent, derives name from URL hostname
  const minimal = helpers.buildSubscriptionImportPayload('https://alpha.example.org/sub', '', {
    updateIntervalSecs: 0,
    userAgent: '   ',
  });
  assert.deepEqual(minimal, {
    name: 'alpha',
    url: 'https://alpha.example.org/sub',
    enabled: true,
  });
  assert.equal('updateIntervalSecs' in minimal, false);
  assert.equal('userAgent' in minimal, false);
});

test('P2-13: summarizeCloseConnectionsOutcome counts fulfilled, rejected, and closed:false honestly', () => {
  const allOk = helpers.summarizeCloseConnectionsOutcome([
    { status: 'fulfilled', value: { flowId: 'f1', closed: true } },
    { status: 'fulfilled', value: { flowId: 'f2', closed: true } },
  ]);
  assert.deepEqual(allOk, { closed: 2, failed: 0, message: '已关闭全部活动连接' });

  const partial = helpers.summarizeCloseConnectionsOutcome([
    { status: 'fulfilled', value: { flowId: 'f1', closed: true } },
    { status: 'rejected', reason: new Error('timeout') },
    { status: 'fulfilled', value: { flowId: 'f3', closed: false } },
  ]);
  assert.deepEqual(partial, {
    closed: 1,
    failed: 2,
    message: '已关闭 1 条，2 条断开失败',
  });
});

test('Demo data & MobileAppShell contracts: mode counts, profile kinds, sheet mounting, and root tnum removal', () => {
  assert.deepEqual(demoModule.getDemoConnectionCounts('rule'), { total: 42, proxy: 28, direct: 14 });
  assert.deepEqual(demoModule.getDemoConnectionCounts('global'), { total: 42, proxy: 42, direct: 0 });
  assert.deepEqual(demoModule.getDemoConnectionCounts('direct'), { total: 42, proxy: 0, direct: 42 });
  assert.deepEqual(demoModule.getDemoConnectionCounts('rule', 0, 9), { total: 0, proxy: 0, direct: 0 });

  const globalConns = demoModule.getDemoConnectionsForMode('global');
  assert.equal(globalConns.filter((c) => c.isDirect).length, 0);
  const directConns = demoModule.getDemoConnectionsForMode('direct');
  assert.equal(directConns.filter((c) => !c.isDirect).length, 0);

  const selfHosted = demoModule.DEMO_PROFILES.find((p) => p.name === '自建落地');
  const backup = demoModule.DEMO_PROFILES.find((p) => p.name === '备份源');
  assert.equal(selfHosted?.kind, 'subscription');
  assert.equal(backup?.kind, 'local');

  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  assert.doesNotMatch(shellSrc, /class="[^"]*\btnum\b[^"]*bg-m-bg/);
  assert.match(shellSrc, /mobileNav\.sheet\.kind === 'profile-add'/);
  assert.match(shellSrc, /mobileNav\.sheet\.kind === 'profile-more'/);
  assert.match(shellSrc, /mobileApp\.clearToast\(\{\s*preserveProgress:\s*true\s*\}\)/);
  assert.doesNotMatch(shellSrc, /<style\b/);
  assert.doesNotMatch(shellSrc, /backdrop-filter|backdrop-blur/);
});

test('PC Parity: UrlTest validation, preset URLs, tolerance, and host subtitle formatting', () => {
  assert.equal(helpers.DEFAULT_URL_TEST_URL, 'http://cp.cloudflare.com/generate_204');
  assert.equal(helpers.URL_TEST_PRESETS.length, 3);
  assert.deepEqual(
    helpers.URL_TEST_PRESETS.map((p) => p.label),
    ['Cloudflare', 'Google', 'Apple'],
  );

  for (const preset of helpers.URL_TEST_PRESETS) {
    const res = helpers.validateUrlTestUrl(preset.url);
    assert.equal(res.ok, true, `preset ${preset.label} must be valid`);
  }

  // The bundled Core only executes HTTP probes. Existing HTTPS addresses are not rewritten.
  assert.equal(helpers.validateUrlTestUrl('https://cp.cloudflare.com/generate_204').ok, false);
  for (const bad of [
    '',
    '   ',
    'ftp://example.com/204',
    'gstatic.com/generate_204',
    'https://user:pass@example.com/204',
    'https://user@example.com/204',
    'https://example.com/204#frag',
    'javascript:alert(1)',
  ]) {
    const res = helpers.validateUrlTestUrl(bad);
    assert.equal(res.ok, false, `expected "${bad}" to be rejected`);
  }

  // Tolerance validation: integer >= 0
  assert.deepEqual(helpers.validateUrlTestTolerance('0'), { ok: true, value: 0 });
  assert.deepEqual(helpers.validateUrlTestTolerance('50'), { ok: true, value: 50 });
  assert.deepEqual(helpers.validateUrlTestTolerance(120), { ok: true, value: 120 });
  for (const badTol of ['', '   ', '-1', '12.5', 'abc', '50ms']) {
    const res = helpers.validateUrlTestTolerance(badTol);
    assert.equal(res.ok, false, `expected tolerance "${badTol}" to be rejected`);
  }

  // Subtitle formatting strips scheme and leading www., defaults to Cloudflare
  assert.equal(
    helpers.formatUrlTestHostSubtitle(''),
    'cp.cloudflare.com/generate_204',
  );
  assert.equal(
    helpers.formatUrlTestHostSubtitle('http://www.gstatic.com/generate_204'),
    'gstatic.com/generate_204',
  );
  assert.equal(
    helpers.formatUrlTestHostSubtitle('https://cp.cloudflare.com/generate_204'),
    'cp.cloudflare.com/generate_204',
  );
  assert.equal(
    helpers.formatUrlTestHostSubtitle('http://captive.apple.com/hotspot-detect.html'),
    'captive.apple.com/hotspot-detect.html',
  );
});

test('PC Parity: MixedPort endpoint validation (host + port 1-65535) and summary formatting', () => {
  assert.deepEqual(helpers.validateLocalProxyEndpoint('127.0.0.1', '7890'), {
    ok: true,
    host: '127.0.0.1',
    port: 7890,
  });
  assert.deepEqual(helpers.validateLocalProxyEndpoint('0.0.0.0', 1), {
    ok: true,
    host: '0.0.0.0',
    port: 1,
  });
  assert.deepEqual(helpers.validateLocalProxyEndpoint('192.168.1.20', '65535'), {
    ok: true,
    host: '192.168.1.20',
    port: 65535,
  });

  const emptyHost = helpers.validateLocalProxyEndpoint('   ', '7890');
  assert.equal(emptyHost.ok, false);
  assert.equal(emptyHost.field, 'host');

  const spacedHost = helpers.validateLocalProxyEndpoint('127.0.0.1 bad', '7890');
  assert.equal(spacedHost.ok, false);
  assert.equal(spacedHost.field, 'host');

  for (const badPort of ['', '0', '-1', '65536', '99999', '78.9', 'abc']) {
    const res = helpers.validateLocalProxyEndpoint('127.0.0.1', badPort);
    assert.equal(res.ok, false, `expected port "${badPort}" to be rejected`);
    assert.equal(res.field, 'port');
  }

  assert.equal(helpers.formatMixedEndpointSummary('127.0.0.1', 7890), '7890');
  assert.equal(helpers.formatMixedEndpointSummary('0.0.0.0', 7890), '0.0.0.0:7890');
  assert.equal(helpers.formatMixedEndpointSummary('192.168.1.5', 7891), '192.168.1.5:7891');
});

test('PC Parity: TUN MTU (1280-9000) & custom bypass rules preserve LAN defaults', () => {
  assert.deepEqual(helpers.validateTunMtu('1280'), { ok: true, value: 1280 });
  assert.deepEqual(helpers.validateTunMtu('1500'), { ok: true, value: 1500 });
  assert.deepEqual(helpers.validateTunMtu(9000), { ok: true, value: 9000 });
  for (const badMtu of ['', '576', '1279', '9001', '1500.5', 'abc']) {
    const res = helpers.validateTunMtu(badMtu);
    assert.equal(res.ok, false, `expected MTU "${badMtu}" to be rejected`);
  }

  const withLan = helpers.buildBypassConfigWithCustomRules(
    true,
    'corp.internal\n100.64.0.0/10\ncorp.internal\n  ',
  );
  assert.equal(withLan.localNetworks, true);
  assert.equal(helpers.readTunBypassLanFromConfig(withLan), true);
  assert.deepEqual(helpers.extractCustomBypassRules(withLan), ['corp.internal', '100.64.0.0/10']);
  for (const entry of bypassDefaults) {
    assert.ok(withLan.rules.includes(entry), `must preserve default LAN entry ${entry}`);
  }

  const withoutLan = helpers.buildBypassConfigWithCustomRules(false, 'corp.internal\n100.64.0.0/10');
  assert.equal(withoutLan.localNetworks, false);
  assert.deepEqual(withoutLan.rules, ['corp.internal', '100.64.0.0/10']);
  assert.deepEqual(helpers.extractCustomBypassRules(withoutLan), ['corp.internal', '100.64.0.0/10']);
});

test('PC Parity & Plan A Contracts: UrlTestView, MixedPortView, SettingsView, TunDetailView, navigation, and state', () => {
  const urlTestView = readFileSync('src/lib/components/mobile-v2/settings/UrlTestView.svelte', 'utf8');
  const mixedPortView = readFileSync('src/lib/components/mobile-v2/settings/MixedPortView.svelte', 'utf8');
  const settingsView = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  const tunDetailView = readFileSync('src/lib/components/mobile-v2/home/TunDetailView.svelte', 'utf8');
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');

  // Navigation & Shell route registration
  assert.match(navSrc, /'url-test'/);
  assert.match(shellSrc, /(?:import UrlTestView from '\.\/settings\/UrlTestView\.svelte'|const loadUrlTestView = \(\) =>\s*import\('\.\/settings\/UrlTestView\.svelte'\))/);
  assert.match(shellSrc, /activeRoute\.page === 'url-test'/);
  assert.match(shellSrc, /activeRoute\.page === 'url-test'\}\s*(?:<UrlTestView\b|<LazyMobileView\s+loader=\{loadUrlTestView\})/);

  // State wiring with ProfileSettings + AppConfig
  assert.match(stateSrc, /getProfileSettings\(\)/);
  assert.match(stateSrc, /saveProfileSettings\(/);
  assert.match(stateSrc, /restoreProfileSettings\(/);
  assert.match(stateSrc, /isLocallyEdited\(/);
  assert.match(stateSrc, /updateAppConfig\(\{\s*core:\s*\{\s*autoConnect:\s*enabled\s*\}\s*\}\)/);
  assert.match(stateSrc, /async setAutoConnectEnabled\(/);
  assert.match(stateSrc, /async saveUrlTestSettings\(/);
  assert.match(stateSrc, /async restoreUrlTestSettings\(/);
  assert.match(stateSrc, /async saveMixedEndpoint\(/);
  assert.match(stateSrc, /async restoreMixedEndpoint\(/);

  // UrlTestView contract (dropdown 测速源 with preset read-only URL + 自定义 editable input + conditional restore)
  assert.match(urlTestView, /validateUrlTestUrl\(/);
  assert.match(urlTestView, /validateUrlTestTolerance\(/);
  assert.match(urlTestView, /URL_TEST_PRESETS/);
  assert.match(urlTestView, /from '\$lib\/components\/ui\/select'/);
  assert.match(urlTestView, /测速源/);
  assert.match(urlTestView, /自定义/);
  assert.doesNotMatch(urlTestView, /<select\b/);
  assert.match(urlTestView, /INLINE_INPUT_CLASS/);
  assert.match(urlTestView, /新节点比当前节点快出这个值才切换，0 表示总选最快。默认 50 ms。/);
  assert.doesNotMatch(urlTestView, /来自配置 · 缺失项使用默认值/);
  assert.match(urlTestView, /恢复配置值/);
  assert.match(urlTestView, /mobileApp\.restoreUrlTestSettings\(\)/);
  assert.match(urlTestView, /disabled:text-m-disabled-fg/);
  assert.match(urlTestView, /disabled:cursor-not-allowed/);

  // MixedPortView contract (Kiro Opus 5.5 oil-ui single 本地入站 card + inline rows + conditional restore)
  assert.match(mixedPortView, /本地入站/);
  assert.match(mixedPortView, /INLINE_INPUT_CLASS/);
  assert.match(mixedPortView, /允许局域网连接/);
  assert.match(mixedPortView, /0\.0\.0\.0/);
  assert.match(mixedPortView, /127\.0\.0\.1/);
  assert.match(mixedPortView, /监听地址/);
  assert.match(mixedPortView, />端口</);
  assert.match(mixedPortView, /恢复配置值/);
  assert.match(mixedPortView, /mobileApp\.saveMixedEndpoint\(/);
  assert.match(mixedPortView, /mobileApp\.restoreMixedEndpoint\(\)/);

  // SettingsView parity + Android-CJK typography & header spec + 代理设置 & 高级设置 entries
  const advancedView = readFileSync('src/lib/components/mobile-v2/settings/AdvancedSettingsView.svelte', 'utf8');
  assert.match(settingsView, /SlidersHorizontal/);
  assert.match(settingsView, /mobileNav\.open\('tun-detail'\)/);
  assert.match(settingsView, /代理设置/);
  assert.match(settingsView, /TUN 虚拟网卡、绕过局域网、IPv6 与分应用代理/);
  assert.match(settingsView, /TUN 已开启/);
  assert.match(settingsView, /mobileApp\.systemProxyEnabled/);
  assert.doesNotMatch(settingsView, /aria-label="IPv6"/);
  assert.doesNotMatch(settingsView, /mobileApp\.ipv6Enabled/);
  assert.match(settingsView, /mobileNav\.open\('url-test'\)/);
  assert.match(settingsView, /测速设置/);
  assert.match(settingsView, /测速源链接与自动选节点延迟容差/);
  assert.doesNotMatch(settingsView, /formatUrlTestHostSubtitle\(/);
  assert.doesNotMatch(settingsView, /dnsSummary\.subtitle/);
  assert.match(settingsView, /Fake-IP 模式、远程与直连上游服务器/);
  assert.match(settingsView, /本机监听地址、端口与局域网代理共享/);
  assert.match(settingsView, /设置全部、直连绕过或指定应用代理/);
  assert.match(settingsView, /formatMixedEndpointSummary\(/);
  assert.match(settingsView, /启动后自动连接/);
  assert.match(settingsView, /mobileApp\.autoConnectEnabled/);
  assert.match(settingsView, /mobileApp\.setAutoConnectEnabled/);
  assert.match(
    settingsView,
    /<header[\s\S]*?shrink-0 bg-m-bg px-4 pt-\[env\(safe-area-inset-top,0px\)\][\s\S]*?>\s*<div class="relative flex h-\[48px\] items-center justify-center">\s*<h1 class="truncate text-center text-\[17px\] leading-\[22px\] font-semibold tracking-\[-0\.015em\] text-m-text">设置<\/h1>\s*<\/div>\s*<\/header>/,
  );
  assert.match(settingsView, /\[&::-webkit-scrollbar\]:hidden \[scrollbar-width:none\]/);
  assert.doesNotMatch(settingsView, /(?:^|[\s"'`])font-bold\b/m);
  assert.doesNotMatch(settingsView, /\btracking-tight\b/);

  // TunDetailView 代理设置 header + 系统代理, TUN 模式, 绕过局域网, IPv6 switches (MTU & bypass moved to AdvancedSettingsView)
  assert.match(tunDetailView, /<MobileSubHeader title="代理设置" \/>/);
  assert.match(tunDetailView, /aria-label="系统代理"/);
  assert.match(tunDetailView, /mobileApp\.systemProxyEnabled/);
  assert.match(tunDetailView, /mobileApp\.setSystemProxyEnabled/);
  assert.match(tunDetailView, /mobileApp\.systemProxySubtitle/);
  assert.match(tunDetailView, /aria-label="TUN 模式"/);
  assert.match(tunDetailView, /aria-label="绕过局域网"/);
  assert.match(tunDetailView, /aria-label="IPv6"/);
  assert.match(tunDetailView, /mobileApp\.ipv6Enabled/);
  assert.match(tunDetailView, /mobileApp\.setIpv6Enabled/);
  assert.match(tunDetailView, /mobileApp\.tunSubtitle/);
  assert.doesNotMatch(tunDetailView, /mobile-tun-mtu-input|自定义绕过规则|MTU 与绕过规则/);
  assert.match(tunDetailView, /TUN 虚拟网卡/);
  assert.match(tunDetailView, /本地代理端口/);
  assert.match(stateSrc, /get systemProxySupported\(\): boolean/);
  assert.match(stateSrc, /get systemProxyEnabled\(\): boolean/);
  assert.match(stateSrc, /get systemProxySubtitle\(\): string/);
  assert.match(stateSrc, /async setSystemProxyEnabled\(enabled: boolean\)/);

  // Zero occurrences of "系统 VPN" / "系统VPN" anywhere under mobile-v2 components & features
  const walkFiles = (dir) => {
    const out = [];
    for (const entry of readdirSync(dir)) {
      const full = join(dir, entry);
      if (statSync(full).isDirectory()) out.push(...walkFiles(full));
      else out.push(full);
    }
    return out;
  };
  for (const dir of ['src/lib/components/mobile-v2', 'src/lib/features/mobile-v2']) {
    for (const file of walkFiles(dir)) {
      const text = readFileSync(file, 'utf8');
      assert.doesNotMatch(text, /系统\s*VPN/, `${file} must not contain "系统 VPN" copy`);
    }
  }
  assert.match(advancedView, /validateTunMtu\(/);
  assert.match(advancedView, /mobileApp\.saveTunMtu\(/);
  assert.match(advancedView, /自定义绕过规则/);
  assert.match(advancedView, /from '\$lib\/components\/ui\/textarea'/);
  assert.match(advancedView, /恢复绕过配置/);
  assert.match(advancedView, /mobileApp\.restoreTunBypassSettings\(\)/);
  assert.match(advancedView, /mobileApp\.saveTunBypassRules\(/);

  // Strict Plan A guard on all owned Svelte views
  const clientUpdateView = readFileSync('src/lib/components/mobile-v2/settings/ClientUpdateView.svelte', 'utf8');
  const profileDeleteSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDeleteSheet.svelte', 'utf8');
  const connDetailView = readFileSync('src/lib/components/mobile-v2/connections/ConnectionDetailView.svelte', 'utf8');
  const connsView = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');
  const homeView = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  for (const [name, src] of [
    ['UrlTestView', urlTestView],
    ['MixedPortView', mixedPortView],
    ['SettingsView', settingsView],
    ['TunDetailView', tunDetailView],
    ['ClientUpdateView', clientUpdateView],
    ['ProfileDeleteSheet', profileDeleteSheet],
    ['ConnectionDetailView', connDetailView],
    ['ConnectionsView', connsView],
    ['HomeView', homeView],
  ]) {
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /\bdemoMode\b/, `${name} must not branch on demoMode`);
    assert.doesNotMatch(src, /<(?:input|textarea|select)\b/, `${name} must not use raw HTML form inputs`);
  }
});

test('P0-1: Mobile DNS preserves desktop dispatch rules, extra servers, and policy from effective ClientSettings and uses host CAS', () => {
  const effectiveDesktopDns = {
    enabled: true,
    dnsHijack: true,
    config: {
      servers: {
        primary: {
          type: 'doh',
          host: 'cloudflare-dns.com',
          port: 443,
          path: '/dns-query',
          bootstrap: ['1.1.1.1'],
          detour: '$route_final',
        },
        alidns: {
          type: 'doh',
          host: 'dns.alidns.com',
          port: 443,
          path: '/dns-query',
          bootstrap: ['223.5.5.5'],
        },
        corp_dns: {
          type: 'udp',
          host: '10.10.0.53',
          port: 53,
        },
        backup_google: {
          type: 'doh',
          host: 'dns.google',
          port: 443,
          path: '/dns-query',
          bootstrap: ['8.8.8.8'],
        },
      },
      default_server: 'primary',
      dispatch: [
        { condition: { type: 'domain', values: ['corp.internal'] }, server: 'corp_dns' },
        { condition: { type: 'rule_set', tag: 'geosite-cn' }, server: 'alidns' },
      ],
      cache: { max_entries: 4096, max_ttl_seconds: 900 },
      reverse_mapping: { max_entries: 2048, max_domains_per_address: 8, max_ttl_seconds: 600 },
      policy: {
        timeout_ms: 3500,
        server_timeout_ms: { corp_dns: 1500 },
        fallback_servers: ['backup_google'],
        node_server: 'alidns',
        node_fallback_servers: ['corp_dns'],
        direct_server: 'alidns',
        direct_fallback_servers: ['corp_dns'],
        address_family: 'prefer_ipv4',
        reject_address_cidrs: ['127.0.0.0/8'],
      },
      answer: {
        type: 'fake_ip',
        cidr: '198.18.0.0/15',
        ipv6_cidr: 'fd00::/96',
        ttl_seconds: 86400,
        exclude_domains: ['intranet.corp'],
      },
    },
  };

  // Saving a single mobile DNS field (address_family) preserves all desktop servers, dispatch rules, cache, and policy
  const snap = helpers.readMobileDnsFromConfig(effectiveDesktopDns);
  const patchedResult = helpers.buildMobileDnsDraft(effectiveDesktopDns, {
    mode: snap.mode,
    defaultServer: snap.defaultServer,
    directServer: snap.directServer,
    nodeServer: snap.nodeServer,
    addressFamily: 'prefer_ipv6',
    fakeIpExcludeDomains: snap.fakeIpExcludeDomains,
  });
  assert.equal(patchedResult.ok, true, patchedResult.error);
  const patched = patchedResult.projected;

  assert.deepEqual(patched.config.servers, effectiveDesktopDns.config.servers);
  assert.deepEqual(patched.config.dispatch, effectiveDesktopDns.config.dispatch);
  assert.deepEqual(patched.config.cache, effectiveDesktopDns.config.cache);
  assert.deepEqual(patched.config.reverse_mapping, effectiveDesktopDns.config.reverse_mapping);
  assert.equal(patched.config.policy.timeout_ms, 3500);
  assert.deepEqual(patched.config.policy.server_timeout_ms, { corp_dns: 1500 });
  assert.deepEqual(patched.config.policy.fallback_servers, ['backup_google']);
  assert.deepEqual(patched.config.policy.node_fallback_servers, ['corp_dns']);
  assert.deepEqual(patched.config.policy.direct_fallback_servers, ['corp_dns']);
  assert.deepEqual(patched.config.policy.reject_address_cidrs, ['127.0.0.0/8']);
  assert.equal(patched.config.policy.address_family, 'prefer_ipv6');

  // The host CAS is the single live read/write authority.
  const dnsView = readFileSync('src/lib/components/mobile-v2/settings/DnsView.svelte', 'utf8');
  assert.match(stateSrc, /invokeMobileEffectiveDnsSnapshot\(\)/);
  assert.match(stateSrc, /invokeMobileSaveEffectiveDnsCas\(nextDns, expectedDigest\)/);
  assert.match(stateSrc, /this\.dnsLoadState !== 'loaded'/);
  assert.doesNotMatch(stateSrc, /syncDnsStateFromConfig\(cfg\.dns\)/);
  assert.match(dnsView, /mobileApp\.refreshEffectiveDns\(\)/);
  assert.match(dnsView, /重新加载 DNS 配置/);
  assert.match(dnsView, /expectedDigest:/);
});

test('P2-1: Editing default_server when referenced by dispatch rule or fallback_servers mints a fresh key without mutating shared target', () => {
  const sharedByDispatch = {
    enabled: true,
    dnsHijack: true,
    config: {
      servers: {
        shared_cf: {
          type: 'doh',
          host: 'cloudflare-dns.com',
          port: 443,
          path: '/dns-query',
          bootstrap: ['1.1.1.1'],
        },
        alidns: {
          type: 'udp',
          host: '223.5.5.5',
          port: 53,
        },
      },
      default_server: 'shared_cf',
      dispatch: [
        { condition: { type: 'domain', values: ['github.com'] }, server: 'shared_cf' },
      ],
      policy: {
        address_family: 'prefer_ipv4',
      },
      answer: { type: 'real' },
    },
  };

  const dispatchPatchedResult = helpers.buildMobileDnsDraft(sharedByDispatch, {
    mode: 'real',
    defaultServer: 'https://dns.google/dns-query',
    directServer: '',
    nodeServer: '',
    addressFamily: 'prefer_ipv4',
    fakeIpExcludeDomains: '',
  });
  assert.equal(dispatchPatchedResult.ok, true, dispatchPatchedResult.error);
  const dispatchPatched = dispatchPatchedResult.projected;

  // Original shared_cf server MUST NOT be mutated; dispatch rule keeps pointing at unmodified shared_cf
  assert.deepEqual(dispatchPatched.config.servers.shared_cf, sharedByDispatch.config.servers.shared_cf);
  assert.equal(dispatchPatched.config.dispatch[0].server, 'shared_cf');
  assert.notEqual(dispatchPatched.config.default_server, 'shared_cf');
  const mintedDispatchKey = dispatchPatched.config.default_server;
  assert.equal(dispatchPatched.config.servers[mintedDispatchKey].host, 'dns.google');

  // Also test when default_server is referenced by fallback_servers / direct_fallback_servers / node_fallback_servers
  const sharedByFallback = {
    enabled: true,
    dnsHijack: false,
    config: {
      servers: {
        remote: {
          type: 'udp',
          host: '1.1.1.1',
          port: 53,
        },
        cn_primary: {
          type: 'udp',
          host: '223.5.5.5',
          port: 53,
        },
      },
      default_server: 'remote',
      dispatch: [],
      policy: {
        direct_server: 'cn_primary',
        direct_fallback_servers: ['remote'],
        address_family: 'prefer_ipv4',
      },
      answer: { type: 'real' },
    },
  };

  const fallbackPatchedResult = helpers.buildMobileDnsDraft(sharedByFallback, {
    mode: 'real',
    defaultServer: '9.9.9.9',
    directServer: '223.5.5.5',
    nodeServer: '',
    addressFamily: 'prefer_ipv4',
    fakeIpExcludeDomains: '',
  });
  assert.equal(fallbackPatchedResult.ok, true, fallbackPatchedResult.error);
  const fallbackPatched = fallbackPatchedResult.projected;

  assert.deepEqual(fallbackPatched.config.servers.remote, sharedByFallback.config.servers.remote);
  assert.deepEqual(fallbackPatched.config.policy.direct_fallback_servers, ['remote']);
  assert.notEqual(fallbackPatched.config.default_server, 'remote');
  assert.equal(fallbackPatched.config.servers[fallbackPatched.config.default_server].host, '9.9.9.9');
});

test('P1-2: Mobile connection close uses real flow-close client, checks receipts, and stays on detail view on failure', () => {
  // Single close outcomes
  const singleClosed = helpers.summarizeFlowCloseReceipt(
    { planId: 'p1', state: 'finished', items: [{ flowId: '42', outcome: 'closed', reason: 'ok' }], counts: { closed: 1, ended: 0, rejected: 0, unknown: 0, stale: 0, notSubmitted: 0 } },
    ['42'],
  );
  assert.equal(singleClosed.ok, true);
  assert.equal(singleClosed.closed, 1);

  const singleRejected = helpers.summarizeFlowCloseReceipt(
    { planId: 'p2', state: 'finished', items: [{ flowId: '42', outcome: 'rejected', reason: '权限不足' }], counts: { closed: 0, ended: 0, rejected: 1, unknown: 0, stale: 0, notSubmitted: 0 } },
    ['42'],
  );
  assert.equal(singleRejected.ok, false);
  assert.equal(singleRejected.failed, 1);
  assert.equal(singleRejected.message, '权限不足');

  // Truncated bulk close reports truncated scope honestly
  const bulkTruncated = helpers.summarizeFlowCloseReceipt(
    {
      planId: 'p3',
      state: 'finished',
      items: [
        { flowId: '1', outcome: 'closed', reason: 'ok' },
        { flowId: '2', outcome: 'ended', reason: 'already ended' },
      ],
      counts: { closed: 1, ended: 1, rejected: 0, unknown: 0, stale: 0, notSubmitted: 0 },
    },
    ['1', '2'],
    { truncated: true, limit: 500 },
  );
  assert.equal(bulkTruncated.ok, true);
  assert.match(bulkTruncated.message, /列表已截断/);
  assert.doesNotMatch(bulkTruncated.message, /全部/);

  assert.match(helpers.formatFlowCloseError({ code: 'unsupported' }), /未接入真实连接关闭能力/);
  assert.match(helpers.formatFlowCloseError({ code: 'mode_restricted' }), /没有关闭连接的权限/);

  const detailSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionDetailView.svelte', 'utf8');
  const connsSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');

  assert.doesNotMatch(stateSrc, /\bguiCloseConnection\b/);
  assert.doesNotMatch(stateSrc, /gui_close_connection/);
  assert.match(stateSrc, /from '\$lib\/features\/flow-close\/client'/);
  assert.match(stateSrc, /flowClosePorts\.inventory\(\)/);
  assert.match(stateSrc, /flowClosePorts\.preview\(/);
  assert.match(stateSrc, /flowClosePorts\.submit\(/);
  assert.doesNotMatch(detailSrc, /断开此连接|暂不支持手动断开连接/);
  assert.match(detailSrc, /返回连接列表/);
  assert.doesNotMatch(connsSrc, /关闭全部|批量关闭|connections-close-all/);
});

test('P1-3: Profile deletion uses canonical RemovalSession supporting replacing or stopping the last active profile', () => {
  const deleteSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDeleteSheet.svelte', 'utf8');

  assert.match(stateSrc, /from '\$lib\/features\/profile-removal\/client'/);
  assert.match(stateSrc, /createProfileRemovalGateway\(\)/);
  assert.match(stateSrc, /finalizeProfileRemoval\(/);
  assert.doesNotMatch(stateSrc, /\bremoveProxyConfig\b/);
  assert.doesNotMatch(stateSrc, /请先切换到其他配置再删除当前配置/);

  assert.match(deleteSheetSrc, /from '\$lib\/features\/profile-removal\/session'/);
  assert.match(deleteSheetSrc, /new RemovalSession\(/);
  assert.match(deleteSheetSrc, /切换为其他配置并删除/);
  assert.match(deleteSheetSrc, /停止代理并删除/);
  assert.match(deleteSheetSrc, /session\.reconcile\(\)/);
});

test('P1-4: Android client update entry is reachable via Settings -> 检查更新 -> native Mobile v2 ClientUpdateView', () => {
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const settingsSrc = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  const updateViewSrc = readFileSync('src/lib/components/mobile-v2/settings/ClientUpdateView.svelte', 'utf8');

  assert.match(navSrc, /'client-update'/);
  assert.match(shellSrc, /(?:import ClientUpdateView from '\.\/settings\/ClientUpdateView\.svelte'|const loadClientUpdateView = \(\) =>\s*import\('\.\/settings\/ClientUpdateView\.svelte'\))/);
  assert.match(shellSrc, /activeRoute\.page === 'client-update'/);
  assert.match(shellSrc, /activeRoute\.page === 'client-update'\}\s*(?:<ClientUpdateView\b|<LazyMobileView\s+loader=\{loadClientUpdateView\})/);
  assert.match(settingsSrc, /mobileNav\.open\('client-update'\)/);
  assert.match(settingsSrc, />检查更新</);
  assert.match(settingsSrc, /检查客户端与内核新版本、切换发布通道/);
  assert.doesNotMatch(settingsSrc, /客户端升级/);

  // Native Mobile v2 ClientUpdateView structure & real backend services
  assert.match(updateViewSrc, /<MobileSubHeader title="检查更新" \/>/);
  assert.match(updateViewSrc, /MobileReleaseBrowser/);
  assert.match(updateViewSrc, /MobileReleasePreferences/);
  assert.match(updateViewSrc, /AndroidUpdateController/);
  assert.match(updateViewSrc, /handleCheckUpdates/);
  assert.match(updateViewSrc, /检查更新/);
  assert.match(updateViewSrc, /下载更新/);
  assert.match(updateViewSrc, /<AndroidUpdateDialog/);
  assert.match(updateViewSrc, /更新偏好/);
  assert.match(updateViewSrc, /更新渠道/);
  assert.match(updateViewSrc, /稳定版/);
  assert.match(updateViewSrc, /测试版/);
  assert.match(updateViewSrc, /开发版/);
  assert.match(updateViewSrc, /自动检查更新/);
  assert.match(updateViewSrc, /打开应用时自动检查新版本/);
  assert.match(updateViewSrc, /查看更新日志/);
  assert.match(updateViewSrc, /版本 \{appVersionDisplay\}/);
  assert.doesNotMatch(updateViewSrc, /<div>Core \{coreVersionDisplay\}<\/div>/);
  assert.doesNotMatch(updateViewSrc, /RotateCw/);
  assert.doesNotMatch(updateViewSrc, /RefreshCw/);
  assert.match(updateViewSrc, /操作/);
  assert.match(updateViewSrc, /hasConditionalPrimaryAction/);
  assert.doesNotMatch(updateViewSrc, /shortVersionLabel/);
  assert.doesNotMatch(updateViewSrc, /'—'/);
  assert.match(updateViewSrc, /saved-awaiting-confirm/);
  assert.match(updateViewSrc, /reviewBinding/);
  assert.match(updateViewSrc, /!preferenceState\.confirmAttempted/);
  assert.match(updateViewSrc, /preferences\.confirm\(\)/);
  assert.match(updateViewSrc, /关于内核/);
  assert.match(updateViewSrc, /当前版本/);
  assert.match(updateViewSrc, /最新版本/);
  assert.match(updateViewSrc, /切换版本/);
  assert.match(updateViewSrc, /aria-label="刷新最新内核版本"/);
  const kernelRefreshLabelIdx = updateViewSrc.indexOf('aria-label="刷新最新内核版本"');
  const kernelRefreshBtnStart = updateViewSrc.lastIndexOf('<button', kernelRefreshLabelIdx);
  const kernelRefreshBtnEnd = updateViewSrc.indexOf('</button>', kernelRefreshLabelIdx);
  assert.ok(
    kernelRefreshLabelIdx > 0 && kernelRefreshBtnStart >= 0 && kernelRefreshBtnEnd > kernelRefreshLabelIdx,
    'ClientUpdateView must render kernel refresh button',
  );
  const kernelRefreshBtn = updateViewSrc.slice(kernelRefreshBtnStart, kernelRefreshBtnEnd + '</button>'.length);
  assert.match(kernelRefreshBtn, /disabled=\{kernelRefreshAnimating\}/);
  assert.doesNotMatch(kernelRefreshBtn, /disabled=\{kernelChecking\}/);
  assert.match(kernelRefreshBtn, /data-animating=\{kernelRefreshAnimating \? 'true' : 'false'\}/);
  assert.match(kernelRefreshBtn, /\{kernelRefreshAnimating \? 'is-checking' : ''\}/);
  assert.doesNotMatch(kernelRefreshBtn, /data-animating=\{kernelChecking/);
  assert.doesNotMatch(kernelRefreshBtn, /\{kernelChecking \? 'is-checking'/);
  assert.match(kernelRefreshBtn, /data-icon="nodes-intake"/);
  assert.match(kernelRefreshBtn, /fill="#B9D2FF"/);
  assert.match(kernelRefreshBtn, /fill="#7EAEFF"/);
  assert.match(kernelRefreshBtn, /stroke="#0A66FF"/);
  assert.match(kernelRefreshBtn, /fill="#D7E6FF"/);
  assert.match(kernelRefreshBtn, /data-part="node-left"/);
  assert.match(kernelRefreshBtn, /data-part="node-center"/);
  assert.match(kernelRefreshBtn, /data-part="node-right"/);
  assert.match(kernelRefreshBtn, /data-part="arrow"/);
  assert.match(kernelRefreshBtn, /data-part="tray"/);
  assert.doesNotMatch(kernelRefreshBtn, /RotateCw/);
  assert.doesNotMatch(kernelRefreshBtn, /animate-spin/);
  // Animation state must only activate after user clicks the refresh button, never on auto-checks
  assert.match(updateViewSrc, /const kernelRefreshAnimating = \$derived\(kernelChecking && kernelManualCheckRequested\)/);
  assert.match(updateViewSrc, /if \(value\.phase !== 'checking'\)\s*\{\s*kernelManualCheckRequested = false;\s*\}/);
  const handleKernelFnMatch = updateViewSrc.match(
    /async function handleCheckKernelUpdates\(\)[\s\S]*?\n\t\}/,
  );
  assert.ok(handleKernelFnMatch, 'ClientUpdateView must define handleCheckKernelUpdates');
  assert.match(
    handleKernelFnMatch[0],
    /if \(kernelChecking\)\s*\{\s*kernelManualCheckRequested = true;\s*return;\s*\}/,
  );
  const kernelSelectMatch = updateViewSrc.match(
    /bind:value=\{selectedKernelTag\}[\s\S]*?<Select\.Trigger aria-label="切换版本"/,
  );
  assert.ok(kernelSelectMatch, 'ClientUpdateView must render 切换版本 select');
  assert.match(kernelSelectMatch[0], /void kernelBrowser\.check\(\)/);
  assert.doesNotMatch(kernelSelectMatch[0], /handleCheckKernelUpdates/);
  // 操作 -> 检查更新 button uses Kubai line sync icon with currentColor and checking-only animate-spin
  const clientCheckBtnMatch = updateViewSrc.match(
    /onclick=\{\(event\) => void handleCheckUpdates\(event.currentTarget\)\}[\s\S]*?<\/button>/,
  );
  assert.ok(clientCheckBtnMatch, 'ClientUpdateView must render 操作 -> 检查更新 button');
  const clientCheckBtn = clientCheckBtnMatch[0];
  assert.match(clientCheckBtn, /data-icon="kubai-sync"/);
  assert.match(clientCheckBtn, /viewBox="0 0 24 24"/);
  assert.match(clientCheckBtn, /width="20"/);
  assert.match(clientCheckBtn, /height="20"/);
  assert.match(clientCheckBtn, /stroke="currentColor"/);
  assert.match(clientCheckBtn, /stroke-width="2"/);
  assert.match(clientCheckBtn, /stroke-linecap="round"/);
  assert.match(clientCheckBtn, /stroke-linejoin="round"/);
  assert.match(clientCheckBtn, /M4\.279 11\.325A7\.75 7\.75 0 0 1 16\.445 5\.652/);
  assert.match(clientCheckBtn, /M15\.297 2\.345L16\.445 5\.652L13\.139 6\.8/);
  assert.match(clientCheckBtn, /M19\.721 12\.675A7\.75 7\.75 0 0 1 7\.555 18\.348/);
  assert.match(clientCheckBtn, /M8\.703 21\.655L7\.555 18\.348L10\.861 17\.2/);
  assert.match(clientCheckBtn, /\{checking \? 'animate-spin' : ''\}/);
  assert.doesNotMatch(clientCheckBtn, /<RotateCw\b/);
  assert.doesNotMatch(clientCheckBtn, /nodes-intake/);
  assert.doesNotMatch(clientCheckBtn, /stroke="#/);
  const appCssForNodesIntake = readFileSync('src/app.css', 'utf8');
  assert.match(appCssForNodesIntake, /@keyframes m-nodes-intake-arrow/);
  assert.match(appCssForNodesIntake, /@keyframes m-nodes-intake-dot-center/);
  assert.match(appCssForNodesIntake, /@keyframes m-nodes-intake-dot-left/);
  assert.match(appCssForNodesIntake, /@keyframes m-nodes-intake-dot-right/);
  assert.match(appCssForNodesIntake, /\.m-nodes-intake-tray\s*\{\s*transform:\s*none;/);
  assert.match(updateViewSrc, /void kernelBrowser\.check\(\)/);
  assert.match(updateViewSrc, /aria-label="更新渠道"/);
  assert.match(updateViewSrc, /from '\$lib\/components\/ui\/select'/);
  assert.match(updateViewSrc, /new MobileReleaseBrowser\([\s\S]*?'kernel'/);
  assert.doesNotMatch(updateViewSrc, /AppSegmentedControl/);
  assert.doesNotMatch(updateViewSrc, /<select\b/);
  assert.doesNotMatch(updateViewSrc, /<MobileVersions\b/);

  // ZERO robotic / engineering jargon phrases
  for (const banned of [
    /待设备验收/,
    /重新核对版本/,
    /候选版对应 preview/,
    /自动检查意图/,
    /保存后由宿主在前台执行/,
    /保存发行偏好/,
    /放弃草稿并重新读取发行偏好/,
    /此处为宿主实际状态/,
    /\bfont-bold\b/,
    /data-mobile-compact/,
    /<style\b/,
    /backdrop-filter|backdrop-blur/,
    /\bdemoMode\b/,
  ]) {
    assert.doesNotMatch(updateViewSrc, banned, `ClientUpdateView must not contain ${banned}`);
  }
});

test('P1-5 & P2-3: PowerOrb never blocks disconnecting when profiles list is empty, and BatteryView distinguishes OEM vs fallback target', () => {
  // Connected with 0 profiles MUST still toggle power (disconnect), NEVER open import sheet
  assert.equal(
    helpers.resolvePowerOrbTapAction({ isConnected: true, isBusy: false, profileCount: 0 }),
    'toggle-power',
  );
  // Connecting/busy with 0 profiles MUST NOT jump to import sheet
  assert.equal(
    helpers.resolvePowerOrbTapAction({ isConnected: false, isBusy: true, profileCount: 0 }),
    'toggle-power',
  );
  // Disconnected, idle, and 0 profiles opens import sheet
  assert.equal(
    helpers.resolvePowerOrbTapAction({ isConnected: false, isBusy: false, profileCount: 0 }),
    'open-import',
  );
  // Disconnected with profiles toggles power
  assert.equal(
    helpers.resolvePowerOrbTapAction({ isConnected: false, isBusy: false, profileCount: 1 }),
    'toggle-power',
  );

  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const batterySrc = readFileSync('src/lib/components/mobile-v2/settings/BatteryView.svelte', 'utf8');

  assert.match(homeSrc, /resolvePowerOrbTapAction\(/);
  assert.match(homeSrc, /mobileNav\.openProfileAddSheet\('remote'\)/);
  assert.doesNotMatch(homeSrc, /mobileNav\.openProfiles\(\{ openAdd: true/);
  const shellSrcForImport = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  assert.match(shellSrcForImport, /mobileNav\.openProfileAddSheet\(tab \?\? 'remote'\)/);
  assert.doesNotMatch(shellSrcForImport, /mobileNav\.openProfiles\(\{ openAdd: true/);
  assert.match(stateSrc, /if \(!this\.isConnected && !this\.isConnecting && this\.profiles\.length === 0\)/);
  assert.match(batterySrc, /lastBatterySettingsTarget === 'oem'/);
  assert.match(batterySrc, /已打开系统电池\/应用设置，请手动设为无限制/);
});

function loadPureMobileThemeHelpers() {
  const themeSrc = readFileSync('src/lib/features/mobile-v2/theme.svelte.ts', 'utf8');
  const startMarker = "export const MOBILE_THEME_STORAGE_KEY = 'zero.mobile.theme';";
  const endMarker = 'function readStoredMobileThemePref(): MobileThemePref {';
  const start = themeSrc.indexOf(startMarker);
  const end = themeSrc.indexOf(endMarker);
  assert.ok(start >= 0 && end > start, 'pure mobile theme helper section must exist in theme.svelte.ts');
  const tsSlice = themeSrc
    .slice(start, end)
    .replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, '');
  const jsSlice = stripTypeScriptTypes(tsSlice, { mode: 'strip' });
  const factory = new Function(
    `${jsSlice}\nreturn { MOBILE_THEME_STORAGE_KEY, MOBILE_THEME_BAR_STYLES, isMobileThemePref, resolveMobileTheme, getMobileSystemBarStyle, getMobileThemeLabel, getMobileThemeHelper, readNativeSystemDarkMode, readSystemThemeEventDark };`,
  );
  return factory();
}

test('Mobile v2 7-Theme System: pure helpers resolve system/light/dark/orange/pink/lavender/mint/peach, bar colors, labels, and helper copy', () => {
  const theme = loadPureMobileThemeHelpers();
  assert.equal(theme.MOBILE_THEME_STORAGE_KEY, 'zero.mobile.theme');

  for (const valid of ['system', 'light', 'dark', 'orange', 'pink', 'lavender', 'mint', 'peach']) {
    assert.equal(theme.isMobileThemePref(valid), true, `expected ${valid} to be valid`);
  }
  for (const invalid of ['', 'auto', 'blue', null, undefined, 42, {}]) {
    assert.equal(theme.isMobileThemePref(invalid), false, `expected ${String(invalid)} to be invalid`);
  }

  assert.equal(theme.resolveMobileTheme('system', false), 'light');
  assert.equal(theme.resolveMobileTheme('system', true), 'dark');
  assert.equal(theme.resolveMobileTheme('light', true), 'light');
  assert.equal(theme.resolveMobileTheme('dark', false), 'dark');
  assert.equal(theme.resolveMobileTheme('orange', true), 'orange');
  assert.equal(theme.resolveMobileTheme('pink', true), 'pink');
  assert.equal(theme.resolveMobileTheme('pink', false), 'pink');
  assert.equal(theme.resolveMobileTheme('lavender', true), 'lavender');
  assert.equal(theme.resolveMobileTheme('lavender', false), 'lavender');
  assert.equal(theme.resolveMobileTheme('mint', true), 'mint');
  assert.equal(theme.resolveMobileTheme('mint', false), 'mint');
  assert.equal(theme.resolveMobileTheme('peach', true), 'peach');
  assert.equal(theme.resolveMobileTheme('peach', false), 'peach');

  assert.deepEqual(theme.getMobileSystemBarStyle('light'), { dark: false, barColor: '#F2F2F7', navBarColor: '#FFFFFF' });
  assert.deepEqual(theme.getMobileSystemBarStyle('dark'), { dark: true, barColor: '#0A0A0C', navBarColor: '#151518' });
  assert.deepEqual(theme.getMobileSystemBarStyle('orange'), { dark: false, barColor: '#F3EFEA', navBarColor: '#FFFFFF' });
  assert.deepEqual(theme.getMobileSystemBarStyle('pink'), { dark: false, barColor: '#FBF1F4', navBarColor: '#FFFFFF' });
  assert.deepEqual(theme.getMobileSystemBarStyle('lavender'), { dark: false, barColor: '#F1EEF9', navBarColor: '#FFFFFF' });
  assert.deepEqual(theme.getMobileSystemBarStyle('mint'), { dark: false, barColor: '#E3F3EC', navBarColor: '#FFFFFF' });
  assert.deepEqual(theme.getMobileSystemBarStyle('peach'), { dark: false, barColor: '#F6EEF7', navBarColor: '#FFFFFF' });
  assert.equal(theme.MOBILE_THEME_BAR_STYLES.pink.barColor, '#FBF1F4');
  assert.equal(theme.MOBILE_THEME_BAR_STYLES.lavender.barColor, '#F1EEF9');
  assert.equal(theme.MOBILE_THEME_BAR_STYLES.mint.barColor, '#E3F3EC');
  assert.equal(theme.MOBILE_THEME_BAR_STYLES.peach.barColor, '#F6EEF7');
  assert.equal(theme.MOBILE_THEME_BAR_STYLES.dark.navBarColor, '#151518');

  assert.equal(theme.getMobileThemeLabel('system'), '跟随系统');
  assert.equal(theme.getMobileThemeLabel('light'), '浅色');
  assert.equal(theme.getMobileThemeLabel('dark'), '深色');
  assert.equal(theme.getMobileThemeLabel('orange'), '暖橙');
  assert.equal(theme.getMobileThemeLabel('pink'), '樱粉');
  assert.equal(theme.getMobileThemeLabel('lavender'), '雾紫');
  assert.equal(theme.getMobileThemeLabel('mint'), '青绿');
  assert.equal(theme.getMobileThemeLabel('peach'), '桃紫');

  assert.equal(theme.getMobileThemeHelper('system', 'dark'), '跟随系统 · 当前深色');
  assert.equal(theme.getMobileThemeHelper('system', 'light'), '跟随系统 · 当前浅色');
  assert.ok(theme.getMobileThemeHelper('light', 'light').includes('浅色'));
  assert.ok(theme.getMobileThemeHelper('dark', 'dark').includes('深色'));
  assert.ok(theme.getMobileThemeHelper('orange', 'orange').includes('暖橙'));
  assert.ok(theme.getMobileThemeHelper('pink', 'pink').includes('樱粉'));
  assert.ok(theme.getMobileThemeHelper('lavender', 'lavender').includes('雾紫'));
  assert.ok(theme.getMobileThemeHelper('mint', 'mint').includes('青绿'));
  assert.ok(theme.getMobileThemeHelper('peach', 'peach').includes('桃紫'));
});

test('Mobile v2 7-Theme System: ThemeSettingsView (Switch + 2+3+2 grid), SettingsView entry, anti-flash, CSS tokens, zero dark:, and Plan A compliance', () => {
  const appHtml = readFileSync('src/app.html', 'utf8');
  const appCss = readFileSync('src/app.css', 'utf8');
  const themeStoreSrc = readFileSync('src/lib/features/mobile-v2/theme.svelte.ts', 'utf8');
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const settingsSrc = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  const themeViewSrc = readFileSync('src/lib/components/mobile-v2/settings/ThemeSettingsView.svelte', 'utf8');
  const powerOrbSrc = readFileSync('src/lib/components/mobile-v2/shared/PowerOrb.svelte', 'utf8');
  const clientUpdateSrc = readFileSync('src/lib/components/mobile-v2/settings/ClientUpdateView.svelte', 'utf8');

  // Anti-flash script in app.html
  assert.match(appHtml, /localStorage\.getItem\('zero\.mobile\.theme'\)/);
  assert.match(appHtml, /'pink'/);
  assert.match(appHtml, /'lavender'/);
  assert.match(appHtml, /'mint'/);
  assert.match(appHtml, /'peach'/);
  assert.match(appHtml, /document\.documentElement\.dataset\.mobileTheme/);

  // CSS variants & exact palette tokens in app.css
  assert.match(appCss, /@custom-variant m-dark/);
  assert.match(appCss, /@custom-variant m-orange/);
  assert.match(appCss, /@custom-variant m-pink/);
  assert.match(appCss, /@custom-variant m-lavender/);
  assert.match(appCss, /@custom-variant m-mint/);
  assert.match(appCss, /@custom-variant m-peach/);
  assert.match(appCss, /:root\[data-mobile-theme="dark"\]/);
  assert.match(appCss, /--m-bg:\s*#0A0A0C;/);
  assert.match(appCss, /--m-card:\s*#151518;/);
  assert.match(appCss, /--m-blue:\s*#3D9BFF;/);
  assert.match(appCss, /--m-accent-solid:\s*#1A6AE0;/);
  assert.match(appCss, /:root\[data-mobile-theme="orange"\]/);
  assert.match(appCss, /--m-bg:\s*#F3EFEA;/);
  assert.match(appCss, /--m-blue:\s*#BF3F0A;/);
  assert.match(appCss, /--m-accent-vivid:\s*#F2561D;/);
  assert.match(appCss, /:root\[data-mobile-theme="pink"\]/);
  assert.match(appCss, /--m-bg:\s*#FBF1F4;/);
  assert.match(appCss, /--m-blue:\s*#B0245A;/);
  assert.match(appCss, /--m-accent-solid:\s*#B0245A;/);
  assert.match(appCss, /--m-accent-vivid:\s*#E9547F;/);
  assert.match(appCss, /:root\[data-mobile-theme="lavender"\]/);
  assert.match(appCss, /--m-bg:\s*#F1EEF9;/);
  assert.match(appCss, /--m-blue:\s*#5242B8;/);
  assert.match(appCss, /--m-accent-solid:\s*#5242B8;/);
  assert.match(appCss, /--m-accent-vivid:\s*#7B6CE0;/);
  assert.match(appCss, /:root\[data-mobile-theme="mint"\]/);
  assert.match(appCss, /--m-bg:\s*#E3F3EC;/);
  assert.match(appCss, /--m-blue:\s*#158263;/);
  assert.match(appCss, /--m-accent-solid:\s*#158263;/);
  assert.match(appCss, /:root\[data-mobile-theme="peach"\]/);
  assert.match(appCss, /--m-bg:\s*#F6EEF7;/);
  assert.match(appCss, /--m-blue:\s*#0EA7F7;/);
  assert.match(appCss, /--m-accent-vivid:\s*#0EA7F7;/);
  assert.match(appCss, /::view-transition-old\(root\)/);
  assert.match(appCss, /data-mobile-theme-switching/);

  // Theme alignment: mint and peach follow the same flat-ground + solid-white-card + system-icon-tile contract as orange/pink/lavender
  const darkBlockForTiles = appCss.slice(appCss.indexOf(':root[data-mobile-theme="dark"]'), appCss.indexOf(':root[data-mobile-theme="orange"]'));
  const mintBlockForAlign = appCss.slice(appCss.indexOf(':root[data-mobile-theme="mint"]'), appCss.indexOf(':root[data-mobile-theme="peach"]'));
  const peachBlockForAlign = appCss.slice(appCss.indexOf(':root[data-mobile-theme="peach"]'), appCss.indexOf('[data-mobile-theme-bridge]'));
  assert.doesNotMatch(appCss, /--m-bg-image/, 'mint/peach must use flat --m-bg without decorative --m-bg-image gradients');
  assert.doesNotMatch(appCss, /header\.bg-m-bg\s*\{\s*background-color:\s*transparent;/, 'mint/peach must not override header.bg-m-bg to transparent');
  assert.match(mintBlockForAlign, /--m-card:\s*#FFFFFF;/, 'mint cards must be solid #FFFFFF');
  assert.match(peachBlockForAlign, /--m-card:\s*#FFFFFF;/, 'peach cards must be solid #FFFFFF');
  assert.match(mintBlockForAlign, /--m-switch-off:\s*#CBE2D9;/, 'mint off-switch track keeps ground-matched tint');
  assert.match(peachBlockForAlign, /--m-switch-off:\s*#E0D7EC;/, 'peach off-switch track keeps ground-matched tint');
  assert.doesNotMatch(mintBlockForAlign, /--m-tile-/, 'mint must keep system colorful icon tiles');
  assert.doesNotMatch(peachBlockForAlign, /--m-tile-/, 'peach must keep system colorful icon tiles');
  assert.match(darkBlockForTiles, /--m-tile-blue:\s*#0A84FF;/, 'dark theme keeps its own icon tile overrides');

  const homeViewSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  assert.doesNotMatch(homeViewSrc, /m-peach:bg-/, 'HomeView summary cards must not apply peach-only pastel backgrounds');
  assert.doesNotMatch(homeViewSrc, /m-mint:bg-/, 'HomeView summary cards must not apply mint-only backgrounds');
  assert.doesNotMatch(themeViewSrc, /linear-gradient\(/, 'ThemeSettingsView tiles must use flat solid grounds');
  assert.doesNotMatch(themeViewSrc, /pastelSwatches/, 'ThemeSettingsView peach tile must match the standard tile structure');
  assert.match(themeViewSrc, /id:\s*'mint'[\s\S]*?ground:\s*'#E3F3EC'[\s\S]*?card:\s*'#FFFFFF'/);
  assert.match(themeViewSrc, /id:\s*'peach'[\s\S]*?ground:\s*'#F6EEF7'[\s\S]*?card:\s*'#FFFFFF'/);

  // Theme store wiring
  assert.match(themeStoreSrc, /setMobileSystemBarStyle\(/);
  assert.match(themeStoreSrc, /startViewTransition/);
  assert.match(themeStoreSrc, /prefers-reduced-motion:\s*reduce/);
  assert.match(themeStoreSrc, /prefers-color-scheme:\s*dark/);

  // Navigation & shell wiring
  assert.match(navSrc, /'theme-settings'/);
  assert.match(shellSrc, /(?:import ThemeSettingsView from '\.\/settings\/ThemeSettingsView\.svelte'|const loadThemeSettingsView = \(\) =>\s*import\('\.\/settings\/ThemeSettingsView\.svelte'\))/);
  assert.match(shellSrc, /activeRoute\.page === 'theme-settings'/);
  assert.match(shellSrc, /activeRoute\.page === 'theme-settings'\}\s*(?:<ThemeSettingsView\b|<LazyMobileView\s+loader=\{loadThemeSettingsView\})/);
  assert.match(shellSrc, /mobileTheme\.init\(\)/);

  // SettingsView 外观 card: Row 1 主题设置 above Row 2 节点图标
  const themeIdx = settingsSrc.indexOf('主题设置');
  const iconIdx = settingsSrc.indexOf('节点图标');
  assert.ok(themeIdx > 0 && iconIdx > themeIdx, '主题设置 must appear above 节点图标 in SettingsView');
  assert.match(settingsSrc, /Palette/);
  assert.match(settingsSrc, /bg-m-tile-purple/);
  assert.match(settingsSrc, /支持浅色、深色等 7 套配色/);
  assert.match(settingsSrc, /mobileTheme\.label/);
  assert.match(settingsSrc, /mobileNav\.open\('theme-settings'\)/);

  // ThemeSettingsView contract (跟随系统 Switch + 2+3+2 7-theme visual preview grid) & Plan A compliance
  assert.match(themeViewSrc, /<MobileSubHeader title="主题设置" \/>/);
  assert.match(themeViewSrc, /aria-label="跟随系统"/);
  assert.match(themeViewSrc, /选择主题/);
  assert.match(themeViewSrc, /grid-cols-6/);
  assert.match(themeViewSrc, /RadioGroup\.Root/);
  assert.match(themeViewSrc, /RadioGroup\.Item/);
  assert.match(themeViewSrc, /跟随系统/);
  assert.match(themeViewSrc, /浅色/);
  assert.match(themeViewSrc, /深色/);
  assert.match(themeViewSrc, /暖橙/);
  assert.match(themeViewSrc, /樱粉/);
  assert.match(themeViewSrc, /雾紫/);
  assert.match(themeViewSrc, /青绿/);
  assert.match(themeViewSrc, /桃紫/);
  assert.match(themeViewSrc, /当前效果预览/);
  assert.doesNotMatch(themeViewSrc, /<style\b/);
  assert.doesNotMatch(themeViewSrc, /backdrop-filter|backdrop-blur/);
  assert.doesNotMatch(themeViewSrc, /\bdemoMode\b/);
  assert.doesNotMatch(themeViewSrc, /<(?:input|textarea|select)\b/);
  assert.doesNotMatch(themeViewSrc, /data-mobile-compact/);
  assert.doesNotMatch(themeViewSrc, /\bfont-bold\b/);

  // PowerOrb & native Mobile v2 ClientUpdateView theme adaptation
  assert.match(powerOrbSrc, /DARK_CONNECTED/);
  assert.match(powerOrbSrc, /DARK_OFF/);
  assert.match(powerOrbSrc, /ORANGE_OFF/);
  assert.match(powerOrbSrc, /PINK_OFF/);
  assert.match(powerOrbSrc, /LAVENDER_OFF/);
  assert.match(powerOrbSrc, /MINT_OFF/);
  assert.match(powerOrbSrc, /PEACH_OFF/);
  assert.match(powerOrbSrc, /mobileTheme\.resolved/);
  assert.match(clientUpdateSrc, /bg-m-accent-solid/);
  assert.match(clientUpdateSrc, /m-dark:ring-1/);

  // Zero Tailwind `dark:` utility anywhere under src/lib/components/mobile-v2/
  const walkFiles = (dir) => {
    const out = [];
    for (const entry of readdirSync(dir)) {
      const full = join(dir, entry);
      if (statSync(full).isDirectory()) out.push(...walkFiles(full));
      else out.push(full);
    }
    return out;
  };
  for (const file of walkFiles('src/lib/components/mobile-v2')) {
    const text = readFileSync(file, 'utf8');
    assert.doesNotMatch(text, /(?:^|[\s"'`])dark:/m, `${file} must never use Tailwind dark: utility (use --m-* or m-dark:)`);
    assert.doesNotMatch(text, /<style\b/, `${file} must not contain <style>`);
    assert.doesNotMatch(text, /backdrop-filter|backdrop-blur/, `${file} must not use backdrop-filter`);
  }
});

test('AboutView: displays real repository/runtime metadata, refined 开源与支持 rows, MPL-2.0 only, and no redundant update card', () => {
  const aboutSrc = readFileSync('src/lib/components/mobile-v2/settings/AboutView.svelte', 'utf8');

  assert.match(aboutSrc, /from '@tauri-apps\/api\/app'/);
  assert.match(aboutSrc, /getName\(\)/);
  assert.match(aboutSrc, /getVersion\(\)/);
  assert.match(aboutSrc, /from '\$lib\/services\/platform'/);
  assert.match(aboutSrc, /openExternalUrl\(/);
  assert.match(aboutSrc, /零域网络代理客户端/);
  assert.match(aboutSrc, /官网地址/);
  assert.match(aboutSrc, /zerodenet\.org/);
  assert.doesNotMatch(aboutSrc, /构建标识/);
  assert.doesNotMatch(aboutSrc, /org\.zerodenet\.znetsink/);
  assert.match(aboutSrc, /zerodenet\/znet-sink/);
  assert.match(aboutSrc, /zerodenet\/core/);
  assert.match(aboutSrc, /支持/);
  assert.match(aboutSrc, /觉得不错，Star 一下！/);
  assert.doesNotMatch(aboutSrc, /支持开源/);
  assert.match(aboutSrc, /项目源码/);
  assert.match(aboutSrc, /内核源码/);
  assert.match(aboutSrc, /开源许可/);
  assert.match(aboutSrc, /MPL-2\.0/);
  assert.match(aboutSrc, /ArrowUpRight/);
  assert.match(aboutSrc, /ZeroDenet\. All rights reserved\./);
  assert.doesNotMatch(aboutSrc, /mobileNav\.open\('client-update'\)/);
  assert.doesNotMatch(aboutSrc, /检查更新/);
  assert.doesNotMatch(aboutSrc, /支持一下/);
  assert.doesNotMatch(aboutSrc, /去 Star/);
  assert.doesNotMatch(aboutSrc, /bg-\[#FF9500\]/);
  assert.doesNotMatch(aboutSrc, /Phosphor/);
  assert.doesNotMatch(aboutSrc, /图标许可/);
  assert.doesNotMatch(aboutSrc, /Mozilla Public License 2\.0/);
  assert.doesNotMatch(aboutSrc, /\bfont-bold\b/);
  assert.doesNotMatch(aboutSrc, /<style\b/);
  assert.doesNotMatch(aboutSrc, /backdrop-filter|backdrop-blur/);
  assert.doesNotMatch(aboutSrc, /data-mobile-compact/);
  assert.match(aboutSrc, /<MobileSubHeader title="关于我们" \/>/);
  assert.doesNotMatch(aboutSrc, /关于 ZNet Sink/);
  assert.match(aboutSrc, /target="_blank"/);
  assert.match(aboutSrc, /rel="noopener noreferrer"/);
  assert.doesNotMatch(aboutSrc, /window\.open\(/);

  const settingsSrc = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  assert.match(settingsSrc, />关于我们</);
  assert.doesNotMatch(settingsSrc, /关于 ZNet Sink/);
  assert.match(settingsSrc, /split\(\/\[\-\+\]\/\)/);
  assert.match(settingsSrc, /\/\^\\d\/\.test\(stripped\)/);
  assert.match(settingsSrc, /max-w-\[96px\]/);

  // Option A Docked Bottom Nav + System Nav Bar Fusion contracts
  const bottomNavSrc = readFileSync('src/lib/components/mobile-v2/shared/FloatingBottomNav.svelte', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const nodesSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  const connsSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');
  const runtimeSrc = readFileSync('src/lib/features/mobile/runtime.ts', 'utf8');

  assert.match(bottomNavSrc, /border-t-\[0\.5px\] border-m-line bg-m-card/);
  assert.match(bottomNavSrc, /\bh-14\b/);
  assert.match(bottomNavSrc, /\bsize-5\b/);
  assert.match(bottomNavSrc, /gap-\[3px\]/);
  assert.match(bottomNavSrc, /text-\[13px\] leading-\[16px\]/);
  assert.equal((bottomNavSrc.match(/size=\{20\}/g) ?? []).length, 4);
  assert.match(bottomNavSrc, /<Home size=\{20\}/);
  assert.match(bottomNavSrc, /<NodesNetIcon size=\{20\}/);
  assert.match(bottomNavSrc, /<Activity size=\{20\}/);
  assert.match(bottomNavSrc, /<Settings size=\{20\}/);
  assert.doesNotMatch(bottomNavSrc, /size=\{24\}/);
  assert.doesNotMatch(bottomNavSrc, /\bsize-6\b/);
  assert.doesNotMatch(bottomNavSrc, /text-\[11px\]/);
  assert.match(bottomNavSrc, /text-m-sub/);
  assert.doesNotMatch(bottomNavSrc, /\babsolute\b/);
  assert.doesNotMatch(bottomNavSrc, /rounded-\[28px\]/);
  assert.doesNotMatch(bottomNavSrc, /h-\[92px\]/);
  assert.doesNotMatch(bottomNavSrc, /bg-m-nav-active/);

  for (const [name, src] of [
    ['HomeView', homeSrc],
    ['NodesView', nodesSrc],
    ['ConnectionsView', connsSrc],
    ['SettingsView', settingsSrc],
  ]) {
    assert.match(src, /\bpb-6\b/, `${name} must use reclaimed pb-6 bottom padding`);
    assert.doesNotMatch(src, /112px/, `${name} must not keep old 112px floating nav clearance`);
  }

  assert.match(shellSrc, /mobileTheme\.syncSystemBars\(/);
  assert.match(shellSrc, /top-\[calc\(env\(safe-area-inset-top,0px\)\+10px\)\]/);
  assert.match(runtimeSrc, /navBarColor/);
});

test('Re-verification Audit Fixes: DNS CAS conflict, strict batch-close planId, mobile flow-close gating, platform_unknown deletion, Android 10+ auto-start, native night mode, back guard, and desktop theme isolation', () => {
  const theme = loadPureMobileThemeHelpers();
  const themeStoreSrc = readFileSync('src/lib/features/mobile-v2/theme.svelte.ts', 'utf8');
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const clientUpdateSrc = readFileSync('src/lib/components/mobile-v2/settings/ClientUpdateView.svelte', 'utf8');
  const settingsSrc = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  const connsSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');
  const connDetailSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionDetailView.svelte', 'utf8');
  const profileDeleteSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDeleteSheet.svelte', 'utf8');
  const appHtml = readFileSync('src/app.html', 'utf8');
  const pageSvelte = readFileSync('src/routes/+page.svelte', 'utf8');

  // 1. P0-1: DNS CAS conflict detection & atomic command wiring
  assert.equal(helpers.isDnsConflictError('DNS_CONFLICT: stale digest'), true);
  assert.equal(helpers.isDnsConflictError({ code: 'DNS_CONFLICT', message: 'stale' }), true);
  assert.equal(helpers.isDnsConflictError(new Error('conflict detected')), true);
  assert.equal(helpers.isDnsConflictError(new Error('network timeout')), false);
  assert.equal(helpers.isDnsConflictError(null), false);
  assert.match(stateSrc, /mobile_get_effective_dns_snapshot/);
  assert.match(stateSrc, /mobile_save_effective_dns_cas/);
  assert.match(stateSrc, /isDnsConflictError\(err\)/);

  // 2. P1-2 + Batch Close Race: strict expectedPlanId validation (zero silent refetch) + mobile gating
  assert.deepEqual(helpers.validateBatchCloseInventoryId('inv-1', 'inv-1'), { ok: true, inventoryId: 'inv-1' });
  assert.equal(helpers.validateBatchCloseInventoryId('', 'inv-1').ok, false);
  assert.equal(helpers.validateBatchCloseInventoryId(null, 'inv-1').ok, false);
  assert.equal(helpers.validateBatchCloseInventoryId('inv-1', 'inv-2').ok, false);
  assert.equal(helpers.validateBatchCloseInventoryId('inv-1', null).ok, false);
  assert.match(helpers.validateBatchCloseInventoryId('inv-1', 'inv-2').message, /连接清单已过期，请重新核对后再关闭/);

  const closeAllFnStart = stateSrc.indexOf('async closeAllConnections(');
  const closeAllFnEnd = stateSrc.indexOf('private setDemoEditedSection(');
  assert.ok(closeAllFnStart > 0 && closeAllFnEnd > closeAllFnStart);
  const closeAllFnSlice = stateSrc.slice(closeAllFnStart, closeAllFnEnd);
  assert.doesNotMatch(closeAllFnSlice, /flowClosePorts\.inventory\(/, 'closeAllConnections must never silently refetch inventory');
  assert.match(closeAllFnSlice, /validateBatchCloseInventoryId\(/);
  assert.match(stateSrc, /get flowCloseSupported\(\): boolean/);
  assert.doesNotMatch(connsSrc, /批量关闭|connections-close-all|暂不支持手动断开连接/);
  assert.doesNotMatch(connDetailSrc, /断开此连接|暂不支持手动断开连接/);
  assert.match(connDetailSrc, /返回连接列表/);

  // 3. P1-3: Active-profile deletion on mobile (platform_unknown)
  assert.match(profileDeleteSrc, /runtime\.state === 'platform_unknown'/);
  assert.match(profileDeleteSrc, /请先切换到其他配置后再删除当前配置。/);
  assert.match(profileDeleteSrc, /disabled=\{view\.busy \|\| stopActionBlocked\}/);
  assert.match(stateSrc, /preview\.runtime\.state === 'platform_unknown'/);

  // 4. P1-6 & P2-3: Android 10+ auto-start switch disable & openAutoStartSettings target feedback
  assert.match(settingsSrc, /disabled=\{!autoStartSupported \|\| autoStartBackgroundLaunchRestricted\}/);
  assert.match(stateSrc, /if \(this\.autoStartBackgroundLaunchRestricted\)/);
  assert.match(stateSrc, /Android 10\+ 限制后台拉起界面，请使用系统自启动管理/);
  assert.match(stateSrc, /res\.target === 'oem'/);
  assert.match(stateSrc, /res\.target === 'app_details'/);
  assert.match(stateSrc, /未检测到系统自启动直达页，已打开应用详情，请手动检查自启动权限/);

  // 5. NEW P1: Real Android system night mode integration
  assert.equal(theme.readNativeSystemDarkMode({ systemDarkMode: true }), true);
  assert.equal(theme.readNativeSystemDarkMode({ systemDarkMode: false }), false);
  assert.equal(theme.readNativeSystemDarkMode({}), null);
  assert.equal(theme.readSystemThemeEventDark({ detail: { dark: true } }), true);
  assert.equal(theme.readSystemThemeEventDark({ detail: { dark: false } }), false);
  assert.equal(theme.readSystemThemeEventDark({ detail: {} }), null);
  assert.match(themeStoreSrc, /mobile:system-theme-change/);
  assert.match(themeStoreSrc, /getMobileSystemIntegrationStatus\(/);
  assert.match(themeStoreSrc, /removeEventListener\('mobile:system-theme-change'/);

  // 6. NEW P2: Unified leave-guard infrastructure for Android back & Escape, and immediate-save ClientUpdateView
  assert.match(navSrc, /registerBackGuard\(/);
  assert.match(navSrc, /runBackGuard\(/);
  assert.match(shellSrc, /mobileNav\.runBackGuard\(\)/);
  assert.doesNotMatch(clientUpdateSrc, /MobileSettingsDraftGuard/);

  // 7. NEW P2: Exact 640px breakpoint match & wide desktop isolation for data-mobile-theme
  assert.match(appHtml, /\(max-width: 640px\)/);
  assert.doesNotMatch(appHtml, /window\.innerWidth <= 840/);
  assert.match(pageSvelte, /delete document\.documentElement\.dataset\.mobileTheme/);
  assert.match(pageSvelte, /delete document\.documentElement\.dataset\.mobileThemeSwitching/);

  // Execute the actual inline mobile-theme script from src/app.html across viewports & platforms
  const scriptMatches = [...appHtml.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  const mobileThemeScript = scriptMatches.find((m) => m[1].includes('zero.mobile.theme'))?.[1];
  assert.ok(mobileThemeScript, 'src/app.html must contain the mobile theme anti-flash inline script');

  const runAntiFlashScript = ({ width, userAgent, platform = 'MacIntel', maxTouchPoints = 0, storedTheme = 'dark', prefersDark = true }) => {
    const dataset = {};
    const mockDocument = { documentElement: { dataset } };
    const mockWindow = {
      innerWidth: width,
      matchMedia(query) {
        if (query === '(max-width: 640px)') return { matches: width <= 640 };
        if (query === '(prefers-color-scheme: dark)') return { matches: prefersDark };
        return { matches: false };
      },
    };
    const mockNavigator = { userAgent, platform, maxTouchPoints };
    const mockStorage = {
      getItem(key) {
        return key === 'zero.mobile.theme' ? storedTheme : null;
      },
    };
    new Function('window', 'navigator', 'document', 'localStorage', mobileThemeScript)(
      mockWindow,
      mockNavigator,
      mockDocument,
      mockStorage,
    );
    return dataset.mobileTheme;
  };

  // 768px desktop viewport MUST NOT get data-mobile-theme
  assert.equal(
    runAntiFlashScript({
      width: 768,
      userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36',
      platform: 'MacIntel',
      maxTouchPoints: 0,
      storedTheme: 'dark',
    }),
    undefined,
  );
  // 640px narrow viewport gets data-mobile-theme
  assert.equal(
    runAntiFlashScript({
      width: 640,
      userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36',
      platform: 'MacIntel',
      maxTouchPoints: 0,
      storedTheme: 'dark',
    }),
    'dark',
  );
  // iPadOS touch device at 768px gets data-mobile-theme
  assert.equal(
    runAntiFlashScript({
      width: 768,
      userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/17.0 Safari/605.1.15',
      platform: 'MacIntel',
      maxTouchPoints: 5,
      storedTheme: 'orange',
    }),
    'orange',
  );
  // Android tablet at 1024px gets data-mobile-theme
  assert.equal(
    runAntiFlashScript({
      width: 1024,
      userAgent: 'Mozilla/5.0 (Linux; Android 14; Pixel Tablet) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36',
      platform: 'Linux armv8l',
      maxTouchPoints: 5,
      storedTheme: 'pink',
    }),
    'pink',
  );
  // New mint and peach themes also resolve cleanly in anti-flash inline script
  assert.equal(
    runAntiFlashScript({
      width: 390,
      userAgent: 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/120.0.0.0 Mobile Safari/537.36',
      platform: 'Linux armv8l',
      maxTouchPoints: 5,
      storedTheme: 'mint',
    }),
    'mint',
  );
  assert.equal(
    runAntiFlashScript({
      width: 390,
      userAgent: 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/120.0.0.0 Mobile Safari/537.36',
      platform: 'Linux armv8l',
      maxTouchPoints: 5,
      storedTheme: 'peach',
    }),
    'peach',
  );

  // 8. P0-1 Final Sliver: Same-read form snapshot + strict expectedDigest & baseDns validation
  const sampleBaseDns = { enabled: true, dnsHijack: true, config: { default_server: 'cf', servers: {} } };
  // Empty / null / undefined expectedDigest MUST be rejected and NEVER substitute storeDigest
  for (const missingDigest of ['', '   ', null, undefined]) {
    const res = helpers.validateDnsSavePreconditions({
      dnsLoadState: 'loaded',
      expectedDigest: missingDigest,
      storeDigest: 'sha256:latest-store-digest',
      baseDns: sampleBaseDns,
    });
    assert.equal(res.ok, false, `expected missing digest (${String(missingDigest)}) to be rejected`);
    assert.equal(res.conflict, false);
    assert.match(res.error, /快照版本/);
  }
  // Mismatched expectedDigest MUST be rejected as conflict and NEVER substitute storeDigest
  const staleRes = helpers.validateDnsSavePreconditions({
    dnsLoadState: 'loaded',
    expectedDigest: 'sha256:stale-digest',
    storeDigest: 'sha256:latest-store-digest',
    baseDns: sampleBaseDns,
  });
  assert.equal(staleRes.ok, false);
  assert.equal(staleRes.conflict, true);
  assert.match(staleRes.error, /已被其他页面修改/);

  // Missing baseDns MUST be rejected
  const missingBaseRes = helpers.validateDnsSavePreconditions({
    dnsLoadState: 'loaded',
    expectedDigest: 'sha256:same-digest',
    storeDigest: 'sha256:same-digest',
    baseDns: undefined,
  });
  assert.equal(missingBaseRes.ok, false);

  // Unloaded state MUST be rejected
  const unloadedRes = helpers.validateDnsSavePreconditions({
    dnsLoadState: 'loading',
    expectedDigest: 'sha256:same-digest',
    storeDigest: 'sha256:same-digest',
    baseDns: sampleBaseDns,
  });
  assert.equal(unloadedRes.ok, false);

  // Matching same-read snapshot passes
  const validRes = helpers.validateDnsSavePreconditions({
    dnsLoadState: 'loaded',
    expectedDigest: 'sha256:same-digest',
    storeDigest: 'sha256:same-digest',
    baseDns: sampleBaseDns,
  });
  assert.equal(validRes.ok, true);
  assert.equal(validRes.expectedDigest, 'sha256:same-digest');
  assert.equal(validRes.baseDns, sampleBaseDns);

  // Source contracts for DnsView.svelte & state.svelte.ts same-read snapshot discipline
  const dnsViewSrc = readFileSync('src/lib/components/mobile-v2/settings/DnsView.svelte', 'utf8');
  assert.match(dnsViewSrc, /initialReadDone/);
  assert.match(dnsViewSrc, /loadedBaseDns/);
  assert.match(dnsViewSrc, /hydrateFromSnapshot/);
  assert.match(dnsViewSrc, /const formDisabled = \$derived\(!initialReadDone \|\| loadingEffectiveDns \|\| saving\)/);
  assert.match(dnsViewSrc, /baseDns: baseBeforeSave/);
  assert.match(dnsViewSrc, /expectedDigest: digestBeforeSave/);
  assert.doesNotMatch(dnsViewSrc, /loadedDigest \?\? mobileApp\.dnsEffectiveDigest/);
  assert.match(stateSrc, /validateDnsSavePreconditions\(/);
  assert.doesNotMatch(stateSrc, /options\?\.expectedDigest \?\? this\.dnsEffectiveDigest/);
});

test('Subscription useProxy: payload persistence, Mobile v2 ProfileAddSheet / ProfileDetailView / ImportLinkView & PC SubscriptionEditor contracts, Plan A guards, zero dark:', () => {
  // 1. Pure buildSubscriptionImportPayload persists explicit boolean useProxy and omits when unspecified
  const withProxyOn = helpers.buildSubscriptionImportPayload('https://sub.example.com/a', 'Sub A', {
    updateIntervalSecs: 43200,
    useProxy: true,
  });
  assert.equal(withProxyOn.useProxy, true);
  assert.equal(withProxyOn.updateIntervalSecs, 43200);

  const withProxyOff = helpers.buildSubscriptionImportPayload('https://sub.example.com/b', 'Sub B', {
    useProxy: false,
  });
  assert.equal(withProxyOff.useProxy, false);

  const legacyOmitted = helpers.buildSubscriptionImportPayload('https://sub.example.com/c', 'Sub C');
  assert.equal('useProxy' in legacyOmitted, false);

  // 2. Domain & MobileProfileItem types
  const domainSrc = readFileSync('src/lib/types/domain.ts', 'utf8');
  const demoDataSrc = readFileSync('src/lib/features/mobile-v2/demo-data.ts', 'utf8');
  assert.match(domainSrc, /useProxy\?:\s*boolean;/);
  assert.match(demoDataSrc, /useProxy\?:\s*boolean;/);

  // 3. Mobile state persistence across refreshAll, updateSubscriptionOptions, importSubscriptionLink, and updateProfileAutoUpdate
  assert.match(stateSrc, /useProxy:\s*linkedSub\?\.useProxy/);
  assert.match(stateSrc, /async updateSubscriptionOptions\(/);
  assert.match(stateSrc, /useProxy:\s*typeof options\.useProxy === 'boolean' \? options\.useProxy : existingSub\.useProxy/);
  assert.match(stateSrc, /useProxy:\s*existing\.useProxy/);

  // 4. ProfileAddSheet.svelte contract: manual useProxy toggle removed (mobile defaults to auto direct-first + proxy fallback)
  const addSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  assert.doesNotMatch(addSheetSrc, /let useProxy = \$state\(/);
  assert.doesNotMatch(addSheetSrc, /aria-label="使用代理拉取订阅"/);
  assert.doesNotMatch(addSheetSrc, /使用代理拉取订阅/);
  assert.doesNotMatch(addSheetSrc, /更新通道/);

  // 5. ProfileDetailView.svelte contract: manual useProxy toggle removed (auto policy handled by host)
  const detailViewSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');
  assert.doesNotMatch(detailViewSrc, /let draftUseProxy = \$state\(/);
  assert.doesNotMatch(detailViewSrc, /aria-label="使用代理拉取订阅"/);
  assert.doesNotMatch(detailViewSrc, /使用代理拉取订阅/);

  // 6. ImportLinkView.svelte contract: manual useProxy toggle removed (auto policy handled by host)
  const importLinkSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');
  assert.doesNotMatch(importLinkSrc, /let useProxy = \$state\(/);
  assert.doesNotMatch(importLinkSrc, /aria-label="使用代理拉取订阅"/);
  assert.doesNotMatch(importLinkSrc, /使用代理拉取订阅/);

  // 7. Plan A + 4-theme guards across modified mobile-v2 profile components
  for (const [name, src] of [
    ['ProfileAddSheet.svelte', addSheetSrc],
    ['ProfileDetailView.svelte', detailViewSrc],
    ['ImportLinkView.svelte', importLinkSrc],
  ]) {
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /(?:^|[\s"'`])dark:/m, `${name} must not use Tailwind dark:`);
  }

  // 8. PC parity in SubscriptionEditor.svelte
  const pcEditorSrc = readFileSync('src/lib/components/configuration/SubscriptionEditor.svelte', 'utf8');
  assert.match(pcEditorSrc, /let useProxy = \$state\(false\);/);
  assert.match(pcEditorSrc, /useProxy = source\?\.useProxy \?\? false;/);
  assert.match(pcEditorSrc, /<label class="flex gap-2"><Choice bind:checked=\{useProxy\} disabled=\{saving \|\| !!savedId\} \/>使用代理拉取订阅（关闭则直连）<\/label>/);
});

test('Re-audit P1 + P2 fixes: partial-field saves, initialLoaded gate, stale-route back guard, strict raw numeric validation, and API 24-25 nav bar contrast', () => {
  // 1. P1: Partial localProxy & urlTest patches only emit edited fields
  assert.deepEqual(helpers.buildLocalProxyPartialPatch({ port: '7891' }), {
    ok: true,
    patch: { port: 7891 },
    empty: false,
  });
  assert.deepEqual(helpers.buildLocalProxyPartialPatch({ host: '0.0.0.0' }), {
    ok: true,
    patch: { host: '0.0.0.0' },
    empty: false,
  });
  assert.deepEqual(helpers.buildLocalProxyPartialPatch({}), {
    ok: true,
    patch: {},
    empty: true,
  });

  assert.deepEqual(helpers.buildUrlTestPartialPatch({ toleranceMs: '80' }), {
    ok: true,
    patch: { toleranceMs: 80 },
    empty: false,
  });
  assert.deepEqual(
    helpers.buildUrlTestPartialPatch({ url: 'http://cp.cloudflare.com/generate_204' }),
    {
      ok: true,
      patch: { url: 'http://cp.cloudflare.com/generate_204' },
      empty: false,
    },
  );
  assert.deepEqual(helpers.buildUrlTestPartialPatch({}), {
    ok: true,
    patch: {},
    empty: true,
  });

  // 2. P2-2: Strict raw numeric validation rejects -1, 12.5, abc, 99999 without silent stripping
  for (const badPort of ['-1', '12.5', 'abc', '0', '65536', '99999', '7890a']) {
    const res = helpers.buildLocalProxyPartialPatch({ port: badPort });
    assert.equal(res.ok, false, `expected invalid port "${badPort}" to be rejected`);
    assert.equal(res.field, 'port');
  }
  for (const badTol of ['-1', '12.5', 'abc', '50ms', '']) {
    const res = helpers.buildUrlTestPartialPatch({ toleranceMs: badTol });
    assert.equal(res.ok, false, `expected invalid tolerance "${badTol}" to be rejected`);
    assert.equal(res.field, 'toleranceMs');
  }

  // 3. Source contracts on MixedPortView.svelte & UrlTestView.svelte
  const mixedSrc = readFileSync('src/lib/components/mobile-v2/settings/MixedPortView.svelte', 'utf8');
  const urlTestSrc = readFileSync('src/lib/components/mobile-v2/settings/UrlTestView.svelte', 'utf8');

  // P1: initialLoaded gate + loadAuthoritativeProfileSettings + per-field dirty flags
  assert.match(mixedSrc, /let initialLoaded = \$state\(false\);/);
  assert.match(mixedSrc, /loadAuthoritativeProfileSettings\(\)/);
  assert.match(mixedSrc, /const controlsDisabled = \$derived\(busy \|\| !initialLoaded\);/);
  assert.match(mixedSrc, /let hostDirty = \$state\(false\);/);
  assert.match(mixedSrc, /let portDirty = \$state\(false\);/);
  assert.match(urlTestSrc, /let initialLoaded = \$state\(false\);/);
  assert.match(urlTestSrc, /loadAuthoritativeProfileSettings\(\)/);
  assert.match(urlTestSrc, /const controlsDisabled = \$derived\(busy \|\| !initialLoaded\);/);
  assert.match(urlTestSrc, /let urlDirty = \$state\(false\);/);
  assert.match(urlTestSrc, /let toleranceDirty = \$state\(false\);/);

  // P2-1: activeInstance + currentRoute page guard before mobileNav.back()
  assert.match(mixedSrc, /let activeInstance = true;/);
  assert.match(mixedSrc, /if \(!activeInstance\) return;/);
  assert.match(mixedSrc, /mobileNav\.currentRoute\?\.page === 'mixed-port'/);
  assert.match(urlTestSrc, /let activeInstance = true;/);
  assert.match(urlTestSrc, /if \(!activeInstance\) return;/);
  assert.match(urlTestSrc, /mobileNav\.currentRoute\?\.page === 'url-test'/);

  // P2-2: No silent numeric sanitizers stripping '-' or non-digits
  assert.doesNotMatch(mixedSrc, /sanitizePortInput/);
  assert.doesNotMatch(mixedSrc, /\.replace\(\/\\D\/g/);
  assert.doesNotMatch(urlTestSrc, /sanitizeToleranceInput/);
  assert.doesNotMatch(urlTestSrc, /\.replace\(\/\\D\/g/);

  // P2-3: API 24-25 light-theme nav bar contrast guard in NativeSystemIntegration.kt
  const nativeSysSrc = readFileSync(
    'src-tauri/crates/native-io/android/src/main/java/org/zerodenet/znetsink/nativeio/NativeSystemIntegration.kt',
    'utf8',
  );
  assert.match(nativeSysSrc, /fun resolveEffectiveNavBarColor\(/);
  assert.match(nativeSysSrc, /Build\.VERSION_CODES\.O/);
});

test('Real-device Bug 1: strict localProxy host validation rejects -1/garbage/port-in-host and accepts IPv4, IPv6, bracketed IPv6, and localhost', () => {
  const validCases = [
    { raw: '127.0.0.1', normalized: '127.0.0.1' },
    { raw: '0.0.0.0', normalized: '0.0.0.0' },
    { raw: '::1', normalized: '::1' },
    { raw: '::', normalized: '::' },
    { raw: 'localhost', normalized: 'localhost' },
    { raw: 'LOCALHOST', normalized: 'localhost' },
    { raw: '[::1]', normalized: '::1' },
    { raw: '[::]', normalized: '::' },
    { raw: '192.168.1.5', normalized: '192.168.1.5' },
    { raw: '2001:db8::1', normalized: '2001:db8::1' },
  ];

  for (const { raw, normalized } of validCases) {
    assert.equal(helpers.isValidLocalProxyHost(raw), true, `expected host "${raw}" to be valid`);
    assert.deepEqual(helpers.validateLocalProxyEndpoint(raw, '7890'), {
      ok: true,
      host: normalized,
      port: 7890,
    });
    assert.deepEqual(helpers.buildLocalProxyPartialPatch({ host: raw }), {
      ok: true,
      patch: { host: normalized },
      empty: false,
    });
  }

  const invalidCases = [
    '-1',
    'abc',
    '999.0.0.1',
    '127.0.0.1:7890',
    ':::',
    '01.2.3.4',
    '+1.2.3.4',
    '[127.0.0.1]',
    '[localhost]',
    '[::1',
    '::1]',
    '[::1]:7890',
  ];

  for (const badHost of invalidCases) {
    assert.equal(helpers.isValidLocalProxyHost(badHost), false, `expected host "${badHost}" to be invalid`);
    const endpointRes = helpers.validateLocalProxyEndpoint(badHost, '7890');
    assert.deepEqual(endpointRes, {
      ok: false,
      field: 'host',
      error: '监听地址必须是有效的 IP 地址或 localhost',
    });
    const patchRes = helpers.buildLocalProxyPartialPatch({ host: badHost });
    assert.deepEqual(patchRes, {
      ok: false,
      field: 'host',
      error: '监听地址必须是有效的 IP 地址或 localhost',
    });
  }
});

test('Real-device Bug 2: consumer Mobile UI v2 uses clean formatMobileErrorMessage without [invalid_argument] prefix and supports no-profile state cleanly', () => {
  // 1. Verify getAppErrorInfo from core.ts strips technical error codes while getAppErrorMessage prepends them
  const { getAppErrorInfo, getAppErrorMessage } = coreErrorHelpers;
  const backendErr = { code: 'invalid_argument', message: '尚未导入任何配置' };
  assert.equal(getAppErrorInfo(backendErr, '读取设置失败，请重试').message, '尚未导入任何配置');
  assert.doesNotMatch(getAppErrorInfo(backendErr, '读取设置失败，请重试').message, /\[invalid_argument\]/);
  assert.match(getAppErrorMessage(backendErr, '读取设置失败，请重试'), /^\[invalid_argument\]/);

  // 2. Verify all 5 settings methods in state.svelte.ts use formatMobileErrorMessage instead of getAppErrorMessage
  assert.match(stateSrc, /\bgetAppErrorInfo,/);
  assert.doesNotMatch(stateSrc, /\bgetAppErrorMessage\b/);
  const sliceBetween = (startNeedle, endNeedle) => {
    const s = stateSrc.indexOf(startNeedle);
    const e = stateSrc.indexOf(endNeedle, s);
    assert.ok(s >= 0 && e > s, `could not locate section ${startNeedle} .. ${endNeedle}`);
    return stateSrc.slice(s, e);
  };

  const loadAuthSlice = sliceBetween('async loadAuthoritativeProfileSettings()', 'async refreshAll()');
  assert.match(loadAuthSlice, /formatMobileErrorMessage\(err,\s*'读取设置失败，请重试'\)/);
  assert.doesNotMatch(loadAuthSlice, /getAppErrorMessage\(/);

  const localProxyAndUrlTestSlice = sliceBetween(
    'async saveLocalProxySettings(',
    'async setAutoConnectEnabled(',
  );
  assert.match(localProxyAndUrlTestSlice, /formatMobileErrorMessage\(err,\s*'保存代理端口配置失败'\)/);
  assert.match(localProxyAndUrlTestSlice, /formatMobileErrorMessage\(err,\s*'保存测速设置失败'\)/);
  assert.match(localProxyAndUrlTestSlice, /formatMobileErrorMessage\([\s\S]*?'恢复配置值失败'[\s\S]*?'恢复默认值失败'[\s\S]*?\)/);
  assert.doesNotMatch(localProxyAndUrlTestSlice, /getAppErrorMessage\(/);

  // 3. Verify syncFromProfileSettings & hasActiveProfile handle profileId === '' cleanly
  const syncSlice = sliceBetween('private syncFromProfileSettings(', 'get dnsEffectiveSnapshot()');
  assert.match(syncSlice, /profileId:\s*typeof snapshot\.profileId === 'string' \? snapshot\.profileId : ''/);
  assert.match(syncSlice, /editedFields:\s*Array\.isArray\(snapshot\.editedFields\) \? snapshot\.editedFields : \[\]/);
  assert.match(stateSrc, /get hasActiveProfile\(\): boolean/);
  assert.match(stateSrc, /this\.profileSettingsSnapshot\.profileId\.trim\(\)\.length > 0/);

  // 4. Verify UrlTestView & MixedPortView no-profile footnotes/buttons and strict Plan A guards
  const urlTestSrc = readFileSync('src/lib/components/mobile-v2/settings/UrlTestView.svelte', 'utf8');
  const mixedPortSrc = readFileSync('src/lib/components/mobile-v2/settings/MixedPortView.svelte', 'utf8');
  for (const [name, src] of [
    ['UrlTestView.svelte', urlTestSrc],
    ['MixedPortView.svelte', mixedPortSrc],
  ]) {
    assert.match(src, /mobileApp\.hasActiveProfile/, `${name} must read mobileApp.hasActiveProfile`);
    assert.match(src, /恢复默认值/, `${name} must offer 恢复默认值 when no profile is active`);
    assert.match(src, /恢复配置值/, `${name} must offer 恢复配置值 when a profile is active`);
    assert.match(src, /当前使用客户端默认值。/, `${name} must show honest default footnote when no profile is active`);
    assert.match(src, /当前值来自配置文件，修改后在本机覆盖/, `${name} must show profile footnote when a profile is active`);
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /(?:^|[\s"'`])dark:/m, `${name} must not use dark:`);
    assert.doesNotMatch(src, /(?:^|[\s"'`])font-bold\b/m, `${name} must not use unscoped font-bold`);
    assert.doesNotMatch(src, /<(?:input|select)\b/, `${name} must not use raw <input>/<select>`);
  }
});

test('Dual-audit fixes: multicast localProxy host rejection, bracketed IPv6 endpoint formatting, unified formatMobileErrorMessage, and ZERO getAppErrorMessage gate', () => {
  // 1. Multicast IPv4, IPv6, and IPv4-mapped IPv6 (dotted & hex) MUST be rejected cleanly
  const multicastCases = [
    '224.0.0.1',
    '239.255.255.250',
    'ff00::',
    'ff02::1',
    '[ff02::1]',
    'ffff::1',
    '::ffff:224.0.0.1',
    '::ffff:239.255.255.255',
    '[::ffff:224.0.0.1]',
    '::ffff:e000:0',
    '::ffff:e000:1',
    '::ffff:efff:ffff',
    '0:0:0:0:0:ffff:224.0.0.1',
    '::FFFF:E000:1',
  ];

  for (const host of multicastCases) {
    assert.equal(helpers.isValidLocalProxyHost(host), false, `expected multicast host "${host}" to be rejected`);
    assert.deepEqual(helpers.validateLocalProxyEndpoint(host, '7890'), {
      ok: false,
      field: 'host',
      error: '监听地址不能使用组播地址',
    });
    assert.deepEqual(helpers.buildLocalProxyPartialPatch({ host }), {
      ok: false,
      field: 'host',
      error: '监听地址不能使用组播地址',
    });
  }

  // Non-multicast boundary IPs remain accepted
  for (const { raw, normalized } of [
    { raw: '223.255.255.255', normalized: '223.255.255.255' },
    { raw: 'fe80::1', normalized: 'fe80::1' },
    { raw: '[fe80::1]', normalized: 'fe80::1' },
    { raw: '::ffff:127.0.0.1', normalized: '::ffff:127.0.0.1' },
    { raw: '::ffff:dfff:ffff', normalized: '::ffff:dfff:ffff' },
  ]) {
    assert.equal(helpers.isValidLocalProxyHost(raw), true, `expected non-multicast host "${raw}" to be valid`);
    assert.deepEqual(helpers.validateLocalProxyEndpoint(raw, '7890'), {
      ok: true,
      host: normalized,
      port: 7890,
    });
  }

  // 2. Bracketed IPv6 formatting in formatMixedEndpointSummary & formatLocalProxyEndpoint & saveLocalProxySettings
  assert.equal(helpers.formatMixedEndpointSummary('::1', 7890), '[::1]:7890');
  assert.equal(helpers.formatMixedEndpointSummary('::', 7890), '[::]:7890');
  assert.equal(helpers.formatMixedEndpointSummary('[::1]', 7890), '[::1]:7890');
  assert.equal(helpers.formatMixedEndpointSummary('2001:db8::1', 8080), '[2001:db8::1]:8080');
  assert.equal(helpers.formatMixedEndpointSummary('127.0.0.1', 7890), '7890');
  assert.equal(helpers.formatMixedEndpointSummary('0.0.0.0', 7890), '0.0.0.0:7890');

  assert.equal(helpers.formatLocalProxyEndpoint('127.0.0.1', 7890), '127.0.0.1:7890');
  assert.equal(helpers.formatLocalProxyEndpoint('::1', 7890), '[::1]:7890');
  assert.equal(helpers.formatLocalProxyEndpoint('::', 7890), '[::]:7890');
  assert.equal(helpers.formatLocalProxyEndpoint('[::1]', 7890), '[::1]:7890');

  const saveProxyStart = stateSrc.indexOf('async saveLocalProxySettings(');
  const saveProxyEnd = stateSrc.indexOf('async saveMixedEndpoint(', saveProxyStart);
  assert.ok(saveProxyStart >= 0 && saveProxyEnd > saveProxyStart, 'saveLocalProxySettings must exist');
  const saveProxySlice = stateSrc.slice(saveProxyStart, saveProxyEnd);
  assert.match(saveProxySlice, /formatLocalProxyEndpoint\(this\.localProxyHost,\s*this\.mixedPort\)/);
  assert.doesNotMatch(saveProxySlice, /\$\{this\.localProxyHost\}:\$\{this\.mixedPort\}/);

  // 3. formatMobileErrorMessage handles Tauri AppError objects, Error instances, strings, and empty values without [code]
  assert.equal(
    helpers.formatMobileErrorMessage(
      { code: 'invalid_argument', message: '监听地址不能是组播地址' },
      '保存代理端口配置失败',
    ),
    '监听地址不能是组播地址',
  );
  assert.doesNotMatch(
    helpers.formatMobileErrorMessage(
      { code: 'invalid_argument', message: '监听地址不能是组播地址' },
      '保存代理端口配置失败',
    ),
    /\[invalid_argument\]/,
  );
  assert.equal(
    helpers.formatMobileErrorMessage(
      { code: 'mode_restricted', message: '高级 DNS 配置' },
      '操作失败',
    ),
    '该功能仅在专业模式下可用：高级 DNS 配置',
  );
  assert.equal(
    helpers.formatMobileErrorMessage(
      { code: 'ipc_error', details: { error: { code: 'bad_cfg', message: '内核校验未通过' } } },
      '操作失败',
    ),
    '内核校验未通过',
  );
  assert.equal(
    helpers.formatMobileErrorMessage({ code: 'invalid_argument', message: '   ' }, '保存失败'),
    '保存失败',
  );
  assert.equal(
    helpers.formatMobileErrorMessage(new Error('连接超时'), '操作失败'),
    '连接超时',
  );
  assert.equal(
    helpers.formatMobileErrorMessage(new Error('   '), '操作失败'),
    '操作失败',
  );
  assert.equal(
    helpers.formatMobileErrorMessage('远端返回 502', '更新失败'),
    '远端返回 502',
  );
  assert.equal(helpers.formatMobileErrorMessage('', '默认兜底'), '默认兜底');
  assert.equal(helpers.formatMobileErrorMessage('   ', '默认兜底'), '默认兜底');
  assert.equal(helpers.formatMobileErrorMessage(null, '默认兜底'), '默认兜底');
  assert.equal(helpers.formatMobileErrorMessage(undefined, '默认兜底'), '默认兜底');

  // 4. Verify ProfileDeleteSheet and all formerly-leaky profile/settings catch blocks use formatMobileErrorMessage
  const deleteSheetSrc = readFileSync(
    'src/lib/components/mobile-v2/profiles/ProfileDeleteSheet.svelte',
    'utf8',
  );
  assert.match(deleteSheetSrc, /formatMobileErrorMessage\(view\.error,\s*'删除预检或提交失败'\)/);
  assert.doesNotMatch(deleteSheetSrc, /\bgetAppErrorMessage\b/);

  for (const [startNeedle, endNeedle] of [
    ['async selectProfile(', 'async updateProfileSubscription('],
    ['async updateProfileSubscription(', 'async renameProfile('],
    ['async updateSubscriptionOptions(', 'createProfileRemovalGateway('],
    ['async createEmptyLocalProfile(', 'async updateProfileAutoUpdate('],
  ]) {
    const s = stateSrc.indexOf(startNeedle);
    const e = stateSrc.indexOf(endNeedle, s);
    assert.ok(s >= 0 && e > s, `could not locate ${startNeedle} .. ${endNeedle}`);
    const slice = stateSrc.slice(s, e);
    assert.match(slice, /formatMobileErrorMessage\(/, `${startNeedle} must use formatMobileErrorMessage`);
    assert.doesNotMatch(slice, /err instanceof Error/, `${startNeedle} must not drop Tauri AppError with instanceof Error`);
  }

  // 5. Static gate: ZERO getAppErrorMessage usage across src/lib/components/mobile-v2/ and src/lib/features/mobile-v2/
  const walkFiles = (dir) => {
    const out = [];
    for (const entry of readdirSync(dir)) {
      const fullPath = join(dir, entry);
      const st = statSync(fullPath);
      if (st.isDirectory()) {
        out.push(...walkFiles(fullPath));
      } else {
        out.push(fullPath);
      }
    }
    return out;
  };
  const mobileV2Files = [
    ...walkFiles('src/lib/components/mobile-v2'),
    ...walkFiles('src/lib/features/mobile-v2'),
  ];
  assert.ok(mobileV2Files.length > 0, 'mobile-v2 directories must contain files');
  for (const filePath of mobileV2Files) {
    const content = readFileSync(filePath, 'utf8');
    assert.doesNotMatch(
      content,
      /\bgetAppErrorMessage\b/,
      `${filePath} must not reference getAppErrorMessage (use formatMobileErrorMessage instead)`,
    );
  }
});

test('DnsView Oil-UI Refactor: preset mapping, non-destructive custom fallback, plain copy, zero gray boxes, and Plan A contract', () => {
  const dnsView = readFileSync('src/lib/components/mobile-v2/settings/DnsView.svelte', 'utf8');

  // 1. Extract and execute pure preset mapping helpers from DnsView.svelte
  const startMarker = "const CUSTOM_PRESET = '__custom__';";
  const endMarker = 'const INLINE_INPUT_CLASS =';
  const start = dnsView.indexOf(startMarker);
  const end = dnsView.indexOf(endMarker);
  assert.ok(start >= 0 && end > start, 'preset helper block must exist in DnsView.svelte');
  const presetJs = stripTypeScriptTypes(dnsView.slice(start, end), { mode: 'strip' });
  const presetHelpers = new Function(
    `${presetJs}\nreturn { CUSTOM_PRESET, FOLLOW_DEFAULT_PRESET, DEFAULT_DNS_PRESETS, DIRECT_DNS_PRESETS, NODE_DNS_PRESETS, resolveDnsPresetChoice, resolveDnsPresetLabel, resolveDnsServerFromChoice };`,
  )();

  // Default DNS preset exact matches
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('https://cloudflare-dns.com/dns-query', presetHelpers.DEFAULT_DNS_PRESETS),
    'https://cloudflare-dns.com/dns-query',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetLabel('https://cloudflare-dns.com/dns-query', presetHelpers.DEFAULT_DNS_PRESETS),
    'Cloudflare',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('https://dns.google/dns-query', presetHelpers.DEFAULT_DNS_PRESETS),
    'https://dns.google/dns-query',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('https://dns.quad9.net/dns-query', presetHelpers.DEFAULT_DNS_PRESETS),
    'https://dns.quad9.net/dns-query',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('system', presetHelpers.DEFAULT_DNS_PRESETS),
    'system',
  );

  // Non-exact existing default DNS values (like https://1.1.1.1/dns-query or 8.8.8.8) MUST fall back to 自定义 without silent rewrite
  for (const existingCustom of ['https://1.1.1.1/dns-query', '8.8.8.8', 'tls://1.1.1.1', '']) {
    const choice = presetHelpers.resolveDnsPresetChoice(existingCustom, presetHelpers.DEFAULT_DNS_PRESETS);
    assert.equal(choice, presetHelpers.CUSTOM_PRESET, `expected "${existingCustom}" to fall back to custom`);
    assert.equal(presetHelpers.resolveDnsPresetLabel(choice, presetHelpers.DEFAULT_DNS_PRESETS), '自定义');
    assert.equal(
      presetHelpers.resolveDnsServerFromChoice(choice, existingCustom, existingCustom),
      existingCustom,
    );
  }

  // Direct DNS preset exact matches & 跟随默认 ("")
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('', presetHelpers.DIRECT_DNS_PRESETS, true),
    presetHelpers.FOLLOW_DEFAULT_PRESET,
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('   ', presetHelpers.DIRECT_DNS_PRESETS, true),
    presetHelpers.FOLLOW_DEFAULT_PRESET,
  );
  assert.equal(
    presetHelpers.resolveDnsPresetLabel(presetHelpers.FOLLOW_DEFAULT_PRESET, presetHelpers.DIRECT_DNS_PRESETS),
    '跟随默认',
  );
  assert.equal(
    presetHelpers.resolveDnsServerFromChoice(presetHelpers.FOLLOW_DEFAULT_PRESET, '223.5.5.5', '223.5.5.5'),
    '',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('https://dns.alidns.com/dns-query', presetHelpers.DIRECT_DNS_PRESETS, true),
    'https://dns.alidns.com/dns-query',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('https://doh.pub/dns-query', presetHelpers.DIRECT_DNS_PRESETS, true),
    'https://doh.pub/dns-query',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('system', presetHelpers.DIRECT_DNS_PRESETS, true),
    'system',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('223.5.5.5', presetHelpers.DIRECT_DNS_PRESETS, true),
    presetHelpers.CUSTOM_PRESET,
  );

  // Node DNS preset exact matches & custom fallback
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('', presetHelpers.NODE_DNS_PRESETS, true),
    presetHelpers.FOLLOW_DEFAULT_PRESET,
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('223.5.5.5', presetHelpers.NODE_DNS_PRESETS, true),
    '223.5.5.5',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetLabel('223.5.5.5', presetHelpers.NODE_DNS_PRESETS),
    '阿里 DNS (223.5.5.5)',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('119.29.29.29', presetHelpers.NODE_DNS_PRESETS, true),
    '119.29.29.29',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetLabel('119.29.29.29', presetHelpers.NODE_DNS_PRESETS),
    '腾讯 DNSPod (119.29.29.29)',
  );
  assert.equal(
    presetHelpers.resolveDnsPresetChoice('https://dns.alidns.com/dns-query', presetHelpers.NODE_DNS_PRESETS, true),
    presetHelpers.CUSTOM_PRESET,
  );

  // 2. Oil-UI visual skeleton, plain-language copy, zero gray boxes, and Plan A contract
  assert.match(dnsView, /INLINE_INPUT_CLASS/);
  assert.match(dnsView, /Select\.Root/);
  assert.match(dnsView, /Select\.Trigger/);
  assert.match(dnsView, /Select\.Content/);
  assert.match(dnsView, /Select\.Item/);
  assert.match(dnsView, /连接更快、防污染更稳，推荐日常使用。/);
  assert.match(dnsView, /先查出真实地址再连接，适合对虚拟地址敏感的联机游戏或应用。/);
  assert.match(dnsView, /不使用内置 DNS，所有域名交由系统或节点默认处理。/);
  assert.match(dnsView, /国内网站走直连 DNS，其余网站走默认 DNS。/);
  assert.match(dnsView, /支持 IP、https:\/\/ \(DoH\)、tls:\/\/ \(DoT\)、quic:\/\/ \(DoQ\) 或 system。/);
  assert.match(dnsView, /输入 IP 或 https:\/\/、tls:\/\/ 地址/);
  assert.match(dnsView, /输入国内 DNS 地址/);
  assert.match(dnsView, /aria-label="代理节点 DNS"/);
  assert.doesNotMatch(dnsView, /接管全局 DNS|Fake-IPv[46] 网段/);
  assert.match(dnsView, /Fake-IP 排除域名/);
  assert.match(dnsView, /每行或逗号分隔，如 \*\.lan, local\.test/);
  assert.match(dnsView, /代理节点 DNS 只用于解析代理节点的域名。/);
  assert.match(dnsView, /syncPresetSelections\(\)/);
  assert.match(dnsView, /\[&::-webkit-scrollbar\]:hidden \[scrollbar-width:none\]/);

  // Banned legacy gray boxes, jargon previews, and Plan A violations
  for (const banned of [
    /bg-m-bg\/70/,
    /节点解析与 Fake-IP/,
    /节点解析与规则/,
    /DNS 劫持/,
    /DNS 应答地址族/,
    /默认 \/ 远程 DNS/,
    /直连 \/ 国内 DNS/,
    /双栈 · IPv4 优先/,
    /双栈 · IPv6 优先/,
    /恢复推荐 DNS 配置/,
    /<style\b/,
    /backdrop-filter|backdrop-blur/,
    /(?:^|[\s"'`])dark:/m,
    /\bfont-bold\b/,
    /<(?:input|select|textarea)\b/,
  ]) {
    assert.doesNotMatch(dnsView, banned, `DnsView.svelte must not contain ${banned}`);
  }
});

test('Profiles UX polish: URL auto-fills empty name intelligently (<=32 chars) & NodesView 2A unified tree replaces ProfilesView', () => {
  const helpersSrc = readFileSync('src/lib/features/mobile-v2/helpers.ts', 'utf8');
  const bytesStart = helpersSrc.indexOf('export function formatMobileBytes(');
  const bytesEnd = helpersSrc.indexOf('export function formatMobileBytesSplit(');
  const start = helpersSrc.indexOf('export const MAX_PROFILE_NAME_LENGTH = 32;');
  const end = helpersSrc.indexOf('export function maskSubscriptionUrl');
  assert.ok(bytesStart >= 0 && bytesEnd > bytesStart, 'formatMobileBytes must exist in helpers.ts');
  assert.ok(start >= 0 && end > start, 'profile helpers block must exist in helpers.ts');
  const combinedTs = `${helpersSrc.slice(bytesStart, bytesEnd)}\n${helpersSrc.slice(start, end)}`;
  const js = stripTypeScriptTypes(combinedTs, { mode: 'strip' }).replace(
    /\bexport\s+(?=(?:function|const)\b)/g,
    '',
  );
  const {
    MAX_PROFILE_NAME_LENGTH,
    clampProfileName,
    getProfileAvatarSpec,
    formatSubscriptionTraffic,
    formatGroupKindLabel,
    deriveSubscriptionNameFromUrl,
  } = new Function(
    `${js}\nreturn { MAX_PROFILE_NAME_LENGTH, clampProfileName, getProfileAvatarSpec, formatSubscriptionTraffic, formatGroupKindLabel, deriveSubscriptionNameFromUrl };`,
  )();

  assert.equal(MAX_PROFILE_NAME_LENGTH, 32);
  assert.equal(clampProfileName('a'.repeat(40)).length, 32);

  // Smart subscription name derivation + 32-char truncation
  assert.equal(deriveSubscriptionNameFromUrl('https://sub.example.com/subscription/ipnWZrrboHl9wCoaFNEFv-_EBfrO7bLjRFGO9vHqJ_I'), 'sub.example.com');
  assert.equal(deriveSubscriptionNameFromUrl('https://www.example.com/api/v1/client/subscribe?token=deadbeef'), 'example.com');
  assert.equal(deriveSubscriptionNameFromUrl('https://example.com/sub#%E9%A6%99%E6%B8%AF%E4%B8%BB%E5%8A%9B'), '香港主力');
  assert.equal(deriveSubscriptionNameFromUrl('https://example.com/sub?name=HK%20VIP.yaml'), 'HK VIP');
  assert.equal(deriveSubscriptionNameFromUrl('https://example.com/configs/my-nodes.yaml'), 'my-nodes');
  assert.equal(
    Array.from(
      deriveSubscriptionNameFromUrl(
        'https://example.com/sub?name=' + encodeURIComponent('超长订阅名称测试一二三四五六七八九十一二三四五六七八九十零一二三四五'),
      ),
    ).length,
    32,
  );
  assert.equal(deriveSubscriptionNameFromUrl('not-a-url'), '');
  assert.equal(deriveSubscriptionNameFromUrl('ftp://example.com/file.yaml'), '');

  // Deterministic profile avatar spec & zero dark:
  const specA1 = getProfileAvatarSpec('profile-alpha');
  const specA2 = getProfileAvatarSpec('profile-alpha');
  assert.deepEqual(specA1, specA2);
  assert.ok(['rocket', 'compass', 'globe', 'shield', 'zap', 'sparkles', 'cloud', 'radio'].includes(specA1.icon));
  assert.doesNotMatch(`${specA1.bgClass} ${specA1.fgClass}`, /(?:^|\s)dark:/);

  // formatSubscriptionTraffic: null when absent or local, exact thresholds (<70% blue, 70-90% amber, >90% red)
  assert.equal(formatSubscriptionTraffic(null), null);
  assert.equal(formatSubscriptionTraffic({ kind: 'local', uploadBytes: 50, downloadBytes: 50, totalBytes: 200 }), null);
  assert.equal(formatSubscriptionTraffic({ kind: 'subscription' }), null);
  const lowTraffic = formatSubscriptionTraffic({
    kind: 'subscription',
    uploadBytes: 10_000_000_000,
    downloadBytes: 40_000_000_000,
    totalBytes: 100_000_000_000,
    expireAtUnixMs: Date.UTC(2026, 11, 31, 12, 0, 0),
  });
  assert.equal(lowTraffic?.barColorClass, 'bg-m-blue');
  assert.equal(lowTraffic?.usageLabel, '50.00 GB / 100.00 GB');
  assert.equal(lowTraffic?.expireLabel, '2026/12/31');

  const warnTraffic = formatSubscriptionTraffic({
    kind: 'subscription',
    uploadBytes: 20_000_000_000,
    downloadBytes: 60_000_000_000,
    totalBytes: 100_000_000_000,
  });
  assert.equal(warnTraffic?.barColorClass, 'bg-m-amber');

  const dangerTraffic = formatSubscriptionTraffic({
    kind: 'subscription',
    uploadBytes: 5_000_000_000,
    downloadBytes: 90_000_000_000,
    totalBytes: 100_000_000_000,
  });
  assert.equal(dangerTraffic?.barColorClass, 'bg-m-red');

  const usedOnlyTraffic = formatSubscriptionTraffic({
    kind: 'subscription',
    uploadBytes: 2_500_000_000,
    downloadBytes: 10_000_000_000,
  });
  assert.equal(usedOnlyTraffic?.usageLabel, '已用 12.50 GB');
  assert.equal(usedOnlyTraffic?.clampedPercent, null);

  // Chinese group kind labels
  assert.equal(formatGroupKindLabel('SELECTOR'), '手动选择');
  assert.equal(formatGroupKindLabel('URLTEST'), '自动测速');
  assert.equal(formatGroupKindLabel('FALLBACK'), '故障转移');

  // Reactive auto-fill wiring in ProfileAddSheet & ImportLinkView
  const addSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const importLink = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');
  assert.match(addSheet, /deriveSubscriptionNameFromUrl/);
  assert.match(addSheet, /syncRemoteNameFromSource\(remoteSource\)/);
  assert.match(addSheet, /lastAutoFilledRemoteName = ''/);
  assert.match(importLink, /deriveSubscriptionNameFromUrl/);
  assert.match(importLink, /syncNameFromSource\(source\)/);
  assert.match(importLink, /lastAutoFilledName = ''/);

  // Obsolete ProfilesView deleted & NodesView 2A unified tree contract
  assert.equal(existsSync('src/lib/components/mobile-v2/profiles/ProfilesView.svelte'), false);
  const nodesView = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  assert.match(nodesView, /activeTreeCollapsed/);
  assert.match(nodesView, /shadow-\(--m-card-shadow\)/);
  assert.match(nodesView, /shadow-\(--m-card-current-shadow\)/);
  assert.doesNotMatch(nodesView, /bg-m-blue-soft\/35/);
  assert.match(nodesView, /ProfileAvatar/);
  assert.match(nodesView, /RefreshArrowIcon/);
  assert.match(nodesView, /Ellipsis/);
  assert.match(nodesView, /formatSubscriptionTraffic/);
  assert.match(nodesView, /formatGroupKindLabel/);
  assert.match(nodesView, /rounded-\[var\(--m-r-row\)\]/);
  assert.match(nodesView, /查看全部 \{allMembers\.length\} 个/);
  assert.match(nodesView, /handleSelectProfile\(profile\.id\)/);
  assert.match(nodesView, /mobileNav\.openProfileAddSheet\('remote'\)/);
  assert.doesNotMatch(nodesView, /RefreshCw/);
});

test('DeepSeek QA fixes (#1, #2, #3, #4, #6, #7), AppBypassView segmented height, and NodeDetailView removal', () => {
  // Task A: NodeDetailView completely removed
  assert.equal(
    existsSync('src/lib/components/mobile-v2/nodes/NodeDetailView.svelte'),
    false,
    'NodeDetailView.svelte must be deleted',
  );
  for (const file of [
    'src/lib/features/mobile-v2/navigation.svelte.ts',
    'src/lib/components/mobile-v2/MobileAppShell.svelte',
    'src/lib/components/mobile-v2/nodes/NodesView.svelte',
    'src/lib/components/mobile-v2/nodes/NodeSearchView.svelte',
    'src/lib/components/mobile-v2/nodes/GroupDetailView.svelte',
    'src/lib/components/mobile-v2/home/TrafficStatsView.svelte',
  ]) {
    const src = readFileSync(file, 'utf8');
    assert.doesNotMatch(src, /node-detail/, `${file} must not reference node-detail route`);
    assert.doesNotMatch(src, /NodeDetailView/, `${file} must not reference NodeDetailView`);
  }
  for (const file of [
    'src/lib/components/mobile-v2/nodes/NodesView.svelte',
    'src/lib/components/mobile-v2/nodes/NodeSearchView.svelte',
    'src/lib/components/mobile-v2/nodes/GroupDetailView.svelte',
  ]) {
    const src = readFileSync(file, 'utf8');
    assert.doesNotMatch(src, /<Info\b/, `${file} must not render redundant Info button`);
  }

  // #1: Eliminate String(e) -> "[object Object]" and harden mapLogEntries + formatRelativeTime
  const coreEventsSrc = readFileSync('src/lib/services/core-events.svelte.ts', 'utf8');
  const telemetrySrc = readFileSync('src/lib/services/telemetry.ts', 'utf8');
  const storeSrc = readFileSync('src/lib/services/store.svelte.ts', 'utf8');
  const updaterSrc = readFileSync('src/lib/services/updater.svelte.ts', 'utf8');
  const nodeSelectorSrc = readFileSync('src/lib/components/NodeSelector.svelte', 'utf8');
  assert.doesNotMatch(coreEventsSrc, /this\.lastError\s*=\s*String\(e\)/);
  assert.doesNotMatch(telemetrySrc, /String\(event\.reason\)/);
  assert.doesNotMatch(storeSrc, /String\(e\)/);
  assert.doesNotMatch(updaterSrc, /String\(e\)/);
  assert.doesNotMatch(nodeSelectorSrc, /String\(e\)/);

  const helpersSrc = readFileSync('src/lib/features/mobile-v2/helpers.ts', 'utf8');
  const relStart = helpersSrc.indexOf('export function formatRelativeTime(');
  const relEnd = helpersSrc.indexOf('export function formatRelativeUpdated(');
  assert.ok(relStart >= 0 && relEnd > relStart, 'formatRelativeTime must exist in helpers.ts');
  const relJs = stripTypeScriptTypes(
    helpersSrc.slice(relStart, relEnd).replace(/export function /g, 'function '),
    { mode: 'strip' },
  );
  const { formatRelativeTime } = new Function(`${relJs}\nreturn { formatRelativeTime };`)();
  const now = Date.now();
  assert.equal(formatRelativeTime(now - 10_000), '刚刚');
  assert.equal(formatRelativeTime(now - 5 * 60_000), '5 分钟前');
  assert.equal(formatRelativeTime(now - 2 * 3600_000), '2 小时前');
  assert.equal(formatRelativeTime(now - 25 * 3600_000), '昨天');
  assert.equal(formatRelativeTime(now - 3 * 86400_000), '3 天前');
  assert.doesNotMatch(formatRelativeTime(now - 60_000), /更新/);
  assert.match(stateSrc, /timeLabel:\s*formatRelativeTime\(entry\.occurredAtUnixMs\)/);

  const logStart = stateSrc.indexOf('function extractReadableLogFields(');
  const logEnd = stateSrc.indexOf('export function formatMobileErrorMessage(');
  assert.ok(logStart >= 0 && logEnd > logStart, 'formatMobileLogSummary must exist in state.svelte.ts');
  const logJs = stripTypeScriptTypes(
    stateSrc.slice(logStart, logEnd).replace(/export function /g, 'function '),
    { mode: 'strip' },
  );
  const { formatMobileLogSummary } = new Function(`${logJs}\nreturn { formatMobileLogSummary };`)();
  assert.equal(formatMobileLogSummary('正常日志消息'), '正常日志消息');
  assert.equal(formatMobileLogSummary('[object Object]', { message: '网络超时' }), '网络超时');
  assert.equal(formatMobileLogSummary('更新检查失败: [object Object]', { detail: '证书校验失败' }), '更新检查失败：证书校验失败');
  assert.equal(formatMobileLogSummary({ message: '对象消息' }), '对象消息');
  assert.equal(formatMobileLogSummary('[object Object]'), '无详细日志内容');
  assert.doesNotMatch(formatMobileLogSummary({ code: 'E_NET' }), /\[object Object\]/);

  // #2: Filter upstream Android cold-start about:blank notification permission rejection without weakening capabilities
  const telHelperStart = telemetrySrc.indexOf('export function serializeRejectionFallback(');
  const telHelperEnd = telemetrySrc.indexOf('let globalHandlersInstalled = false;');
  assert.ok(telHelperStart >= 0 && telHelperEnd > telHelperStart, 'telemetry rejection helpers must exist');
  const telJs = stripTypeScriptTypes(
    telemetrySrc.slice(telHelperStart, telHelperEnd).replace(/export function /g, 'function '),
    { mode: 'strip' },
  );
  const { serializeRejectionFallback, isKnownNotificationInitRace } = new Function(
    `${telJs}\nreturn { serializeRejectionFallback, isKnownNotificationInitRace };`,
  )();
  assert.equal(
    isKnownNotificationInitRace(
      'notification.is_permission_granted not allowed. Permissions associated with this command: notification:default (URL: about:blank)',
    ),
    true,
  );
  assert.equal(
    isKnownNotificationInitRace('notification.is_permission_granted not allowed (URL: http://tauri.localhost/)'),
    false,
  );
  assert.equal(isKnownNotificationInitRace('TypeError: undefined is not a function'), false);
  assert.equal(serializeRejectionFallback({ code: 'E', message: '具体错误' }), '具体错误');
  assert.doesNotMatch(serializeRejectionFallback({ code: 'E_ONLY' }), /\[object Object\]/);
  assert.match(telemetrySrc, /if \(isKnownNotificationInitRace\(message\)\)\s*\{\s*event\.preventDefault\(\);\s*return;\s*\}/);

  // #3: ProfileDeleteSheet non-contradictory blocked state, plain-language copy, single close button
  const deleteSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDeleteSheet.svelte', 'utf8');
  assert.match(deleteSheet, /\{:else if view\.preview\?\.blockedReason\}[\s\S]*暂时无法直接删除/);
  assert.match(deleteSheet, /当前配置正在使用中，请先切换到其他配置后再删除。/);
  assert.match(deleteSheet, /\{#if view\.preview\?\.blockedReason\}[\s\S]*知道了[\s\S]*\{:else\}/);
  assert.doesNotMatch(deleteSheet, /原生运行状态|原生停止状态/);

  // #4: Wrap text-wrap: balance / pretty in @layer base so .truncate wins in Tailwind v4
  const appCss = readFileSync('src/app.css', 'utf8');
  assert.match(
    appCss,
    /@layer\s+base\s*\{\s*h1,\s*h2,\s*h3,\s*h4\s*\{\s*text-wrap:\s*balance;\s*\}\s*p\s*\{\s*text-wrap:\s*pretty;\s*\}\s*\}/,
  );

  // #6: Plain-language copy & AppBypassView 3-state Select (replaces legacy unimplemented placeholder)
  const appBypassView = readFileSync('src/lib/components/mobile-v2/settings/AppBypassView.svelte', 'utf8');
  assert.doesNotMatch(appBypassView, /SegmentedControl\.Item[^>]*\bh-11\b/);
  assert.match(appBypassView, /全部应用走代理/);
  assert.match(appBypassView, /APP_BYPASS_MODE_OPTIONS/);
  assert.match(appBypassView, /mobileApp\.loadInstalledApps/);
  assert.doesNotMatch(appBypassView, /Android 原生应用列表桥接|待内核支持|分应用代理暂未开放/);

  const connsView = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');
  const connDetailView = readFileSync('src/lib/components/mobile-v2/connections/ConnectionDetailView.svelte', 'utf8');
  assert.doesNotMatch(connsView, /Android 原生连接断开能力待内核接入/, 'ConnectionsView must not contain dev jargon');
  assert.doesNotMatch(connDetailView, /Android 原生连接断开能力待内核接入|断开此连接|暂不支持手动断开连接/);
  assert.doesNotMatch(stateSrc, /Android 原生连接断开能力待内核接入/, 'state.svelte.ts must not contain dev jargon');
  assert.match(stateSrc, /暂不支持手动断开连接/, 'state.svelte.ts must use plain-language disconnect copy');

  // #7: ProfileDetailView local profile uses 导入 suffix & formatMobileErrorMessage
  const profileDetailView = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');
  assert.match(
    profileDetailView,
    /formatProfileTimestamp\(profile\.updatedAtMs, profile\.createdAtMs\)/,
  );
  assert.match(
    profileDetailView,
    /createdAtMs && createdAtMs > 0 \? createdAtMs : updatedAtMs/,
    'local profile import time must prefer the persisted creation time and fall back to the last update time',
  );
  assert.match(
    profileDetailView,
    /return formatLocalProfileImportTime\(/,
    'local profile import time must render as an absolute date-time, subscriptions stay relative',
  );
  assert.match(profileDetailView, /return formatRelativeUpdated\(updatedAtMs\);/);
  assert.match(profileDetailView, /formatMobileErrorMessage\(err,/);
});

test('Profile Advanced Options (8 remote + 2 local): payload forwarding, validation, zero pending placeholders, and Plan A compliance', () => {
  // 1. Pure buildSubscriptionImportPayload forwards the remote advanced options accurately
  const allOptions = helpers.buildSubscriptionImportPayload(
    '  https://sub.example.com/feed?token=xyz  ',
    '  主力机场  ',
    {
      updateIntervalSecs: 43200,
      userAgent: 'Zero/0.0.3',
      useProxy: true,
      nodeFilter: '  香港|日本,!过期  ',
      websiteUrl: '  https://portal.example.com  ',
      decryptPassword: 's3cr3t-password',
      reloadAfterUpdate: true,
      probeAfterUpdate: true,
      sendDeviceId: true,
      preserveRules: false,
      preferProfileDns: true,
    },
  );
  assert.deepEqual(allOptions, {
    name: '主力机场',
    url: 'https://sub.example.com/feed?token=xyz',
    enabled: true,
    updateIntervalSecs: 43200,
    userAgent: 'Zero/0.0.3',
    useProxy: true,
    nodeFilter: '香港|日本,!过期',
    websiteUrl: 'https://portal.example.com',
    decryptPassword: 's3cr3t-password',
    reloadAfterUpdate: true,
    probeAfterUpdate: true,
    sendDeviceId: true,
    preserveRules: false,
    preferProfileDns: true,
  });

  // The removed failed-node pruning option is no longer part of the payload.
  const removedOption = helpers.buildSubscriptionImportPayload('https://sub.example.com/a', 'A', {
    probeAfterUpdate: true,
    removeFailedNodesAfterProbe: true,
  });
  assert.equal('removeFailedNodesAfterProbe' in removedOption, false);
  assert.equal(removedOption.probeAfterUpdate, true);

  // Blank optional strings are omitted cleanly
  const blankStrings = helpers.buildSubscriptionImportPayload('https://sub.example.com/c', 'C', {
    nodeFilter: '   ',
    websiteUrl: '   ',
    decryptPassword: '   ',
  });
  assert.equal('nodeFilter' in blankStrings, false);
  assert.equal('websiteUrl' in blankStrings, false);
  assert.equal('decryptPassword' in blankStrings, false);

  // 2. validateProfileWebsiteUrl accepts empty, http://, https:// and rejects non-HTTP schemes
  assert.deepEqual(helpers.validateProfileWebsiteUrl(''), { ok: true, normalized: undefined });
  assert.deepEqual(helpers.validateProfileWebsiteUrl('   '), { ok: true, normalized: undefined });
  assert.deepEqual(helpers.validateProfileWebsiteUrl('  https://example.com/panel  '), {
    ok: true,
    normalized: 'https://example.com/panel',
  });
  assert.deepEqual(helpers.validateProfileWebsiteUrl('http://192.168.1.1:8080'), {
    ok: true,
    normalized: 'http://192.168.1.1:8080',
  });
  for (const badUrl of ['example.com', 'ftp://example.com', 'javascript:alert(1)', 'https://bad url']) {
    const res = helpers.validateProfileWebsiteUrl(badUrl);
    assert.equal(res.ok, false, `expected websiteUrl "${badUrl}" to be rejected`);
  }

  // 3. Domain & MobileProfileItem types include all 8 remote + 2 local camelCase fields
  const domainSrc = readFileSync('src/lib/types/domain.ts', 'utf8');
  const demoDataSrc = readFileSync('src/lib/features/mobile-v2/demo-data.ts', 'utf8');
  for (const field of [
    'nodeFilter?: string;',
    'websiteUrl?: string;',
    'hasDecryptPassword?: boolean;',
    'reloadAfterUpdate?: boolean;',
    'probeAfterUpdate?: boolean;',
    'sendDeviceId?: boolean;',
    'preserveRules?: boolean;',
    'preferProfileDns?: boolean;',
  ]) {
    assert.ok(domainSrc.includes(field), `domain.ts must declare ${field}`);
    assert.ok(demoDataSrc.includes(field), `demo-data.ts MobileProfileItem must declare ${field}`);
  }
  assert.ok(domainSrc.includes('decryptPassword?: string;'), 'domain.ts SubscriptionUpsert must declare decryptPassword');
  assert.ok(domainSrc.includes('clearDecryptPassword?: boolean;'), 'domain.ts SubscriptionUpsert must declare clearDecryptPassword');

  // 4. state.svelte.ts maps and forwards all 8 remote + 2 local fields
  for (const token of [
    'nodeFilter: linkedSub?.nodeFilter',
    'websiteUrl: linkedSub?.websiteUrl',
    'hasDecryptPassword: linkedSub?.hasDecryptPassword',
    'reloadAfterUpdate: linkedSub?.reloadAfterUpdate',
    'probeAfterUpdate: linkedSub?.probeAfterUpdate',
    'sendDeviceId: linkedSub?.sendDeviceId',
    'preserveRules: linkedSub ? linkedSub.preserveRules : p.preserveRules',
    'preferProfileDns: linkedSub ? linkedSub.preferProfileDns : p.preferProfileDns',
    'clearDecryptPassword',
  ]) {
    assert.ok(stateSrc.includes(token), `state.svelte.ts must include ${token}`);
  }

  // 5. ProfileAddSheet.svelte & ProfileDetailView.svelte: ZERO 待客户端支持 placeholders + all 8 remote & 2 local real controls + Plan A guards
  const addSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const detailViewSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');

  for (const [name, src] of [
    ['ProfileAddSheet.svelte', addSheetSrc],
    ['ProfileDetailView.svelte', detailViewSrc],
  ]) {
    assert.doesNotMatch(src, /待客户端支持/, `${name} must have ZERO 待客户端支持 placeholders`);
    assert.doesNotMatch(src, /UNSUPPORTED_ADVANCED_ROWS|UNSUPPORTED_ADVANCED_SWITCHES/, `${name} must remove legacy unsupported arrays`);
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /(?:^|[\s"'`])dark:/m, `${name} must not use Tailwind dark:`);
    assert.doesNotMatch(src, /(?:^|[\s"'`])font-bold\b/m, `${name} must not use unscoped font-bold`);
    assert.doesNotMatch(src, /<(?:input|select|textarea)\b/, `${name} must not use raw <input>/<select>/<textarea>`);

    // All 8 remote controls + 2 local controls present
    for (const label of [
      '节点过滤',
      '官网',
      '解密密码',
      '更新后重新加载',
      '更新后测延迟',
      '发送设备标识',
      '保留订阅自带分流规则',
      '优先使用配置自带 DNS',
      '保留配置自带分流规则',
    ]) {
      assert.ok(src.includes(label), `${name} must render real control for "${label}"`);
    }
    assert.match(src, /type="password"[\s\S]*?autocomplete="new-password"/, `${name} must use type="password" + autocomplete="new-password"`);
    assert.match(src, /handleProbeAfterUpdateChange/, `${name} must wire probeAfterUpdate handler`);
    // The 自动移除延迟失败的节点 switch was removed from the Android profile pages
    assert.ok(
      !src.includes('自动移除延迟失败的节点'),
      `${name} must not render the 自动移除延迟失败的节点 control anymore`,
    );
    assert.doesNotMatch(
      src,
      /handleRemoveFailedNodesChange|removeFailedNodesAfterProbe/,
      `${name} must not reference removeFailedNodesAfterProbe anymore`,
    );
  }

  // ProfileAddSheet specific checks: local options forwarded to importLocalConfig, URL auto-fill & formatMobileErrorMessage preserved
  assert.match(addSheetSrc, /importLocalConfig\(pickedFile\.content,\s*name,\s*\{[\s\S]*?preserveRules:\s*localPreserveRules[\s\S]*?preferProfileDns:\s*localPreferProfileDns/);
  assert.match(addSheetSrc, /formatMobileErrorMessage\(/);

  // ProfileDetailView specific checks: clickable 官网 row using openExternalUrl, password keep/clear UX, collapsible 高级选项
  assert.match(detailViewSrc, /import \{ openExternalUrl \} from '\$lib\/services\/platform'/);
  assert.match(detailViewSrc, /await openExternalUrl\(url\)/);
  assert.match(detailViewSrc, /已设置，留空保持不变/);
  assert.match(detailViewSrc, /清除密码/);
  assert.match(detailViewSrc, /clearDecryptPassword/);
  assert.match(detailViewSrc, /let advancedOpen = \$state\(false\);/);
});

test('Merged 2A, Site ICO, 32-char limit, sing-box UpdateView, and Dual-Audit Frontend Fixes (B-03/B-04/B-08 + GPT #9)', () => {
  // 1. Dead 'profiles' route & ProfilesView fully removed; openProfiles routes to 'nodes' tab root
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const qrSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportQrView.svelte', 'utf8');
  const switchSheetSrc = readFileSync('src/lib/components/mobile-v2/home/ProfileSwitchSheet.svelte', 'utf8');
  assert.equal(existsSync('src/lib/components/mobile-v2/profiles/ProfilesView.svelte'), false);
  assert.doesNotMatch(navSrc, /'profiles'/);
  assert.match(navSrc, /openProfiles\([\s\S]*?this\.activeTab = 'nodes';[\s\S]*?this\.syncHistory\(prevDepth\);/);
  assert.doesNotMatch(shellSrc, /ProfilesView|'profiles'/);
  assert.doesNotMatch(homeSrc, /open\('profiles'\)/);
  assert.match(homeSrc, /mobileNav\.openProfiles\(\)/);
  assert.doesNotMatch(qrSrc, /replace\('profiles'/);
  assert.match(qrSrc, /mobileNav\.openProfiles\(\{ openAdd: true, tab: 'remote' \}\)/);
  assert.doesNotMatch(switchSheetSrc, /open\('profiles'\)/);
  assert.match(switchSheetSrc, /mobileNav\.openProfiles\(\)/);

  // 2. Site ICO switch, 32-char limit, traffic card, and RotateCw in profile forms
  const domainSrc = readFileSync('src/lib/types/domain.ts', 'utf8');
  const demoSrc = readFileSync('src/lib/features/mobile-v2/demo-data.ts', 'utf8');
  const addSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const detailViewSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');
  const importLinkSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');
  const avatarSrc = readFileSync('src/lib/components/mobile-v2/shared/ProfileAvatar.svelte', 'utf8');

  assert.ok(domainSrc.includes('fetchSiteIcon?: boolean;'));
  assert.ok(domainSrc.includes('siteIconDataUrl?: string | null;'));
  assert.ok(demoSrc.includes('fetchSiteIcon?: boolean;'));
  assert.ok(demoSrc.includes('siteIconDataUrl?: string | null;'));
  assert.ok(demoSrc.includes('totalBytes?: number;'));
  assert.ok(demoSrc.includes('expireAtUnixMs?: number;'));
  assert.match(avatarSrc, /startsWith\('data:image\/'\)/);
  assert.match(avatarSrc, /onerror/);

  for (const [name, src] of [
    ['ProfileAddSheet', addSheetSrc],
    ['ProfileDetailView', detailViewSrc],
    ['ImportLinkView', importLinkSrc],
  ]) {
    assert.match(src, /maxlength=\{MAX_PROFILE_NAME_LENGTH\}/, `${name} must enforce maxlength=32`);
    assert.match(src, /\/ \{MAX_PROFILE_NAME_LENGTH\}/, `${name} must display live char counter`);
  }
  for (const [name, src] of [
    ['ProfileAddSheet', addSheetSrc],
    ['ProfileDetailView', detailViewSrc],
  ]) {
    assert.match(src, /获取网站图标/, `${name} must include fetchSiteIcon switch`);
    assert.match(src, /开启后自动获取订阅网站图标，失败时使用默认图标/, `${name} must show fetchSiteIcon helper copy`);
  }
  assert.match(detailViewSrc, /订阅流量/);
  assert.match(detailViewSrc, /formatSubscriptionTraffic\(profile\)/);
  assert.match(detailViewSrc, /RefreshArrowIcon/);
  assert.doesNotMatch(detailViewSrc, /RefreshCw/);

  // 3. validateProfileWebsiteUrl rejects credentials and >2048 chars
  assert.equal(helpers.validateProfileWebsiteUrl('https://user:pass@example.com').ok, false);
  assert.equal(helpers.validateProfileWebsiteUrl('https://user@example.com/panel').ok, false);
  assert.equal(
    helpers.validateProfileWebsiteUrl(`https://example.com/${'a'.repeat(2050)}`).ok,
    false,
  );
  assert.equal(helpers.validateProfileWebsiteUrl('https://example.com/panel').ok, true);

  // 4. buildSubscriptionImportPayload forwards fetchSiteIcon & existingSubscriptionId and clamps name <= 32
  const withIcon = helpers.buildSubscriptionImportPayload(
    'https://sub.example.com/feed',
    '一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十一二三四五',
    { fetchSiteIcon: true, existingSubscriptionId: 'sub-retry-1' },
  );
  assert.equal(withIcon.fetchSiteIcon, true);
  assert.equal(withIcon.id, 'sub-retry-1');
  assert.equal(Array.from(withIcon.name).length, 32);

  // 5. state.svelte.ts: explicit "" clearing, no stale existingCfg.preferProfileDns, retry dedup, honest lastProbeAtMs
  assert.match(stateSrc, /const explicitNodeFilter =\s*options\.nodeFilter !== undefined \? options\.nodeFilter\.trim\(\) : undefined;/);
  assert.match(stateSrc, /const explicitWebsiteUrl =\s*options\.websiteUrl !== undefined \? \(normalizedWebsiteUrl \?\? ''\) : undefined;/);
  assert.doesNotMatch(stateSrc, /preferProfileDns:\s*existingCfg\.preferProfileDns,\s*\}\);\s*\}\s*\} else \{/);
  assert.match(stateSrc, /pendingImportSubscriptionByUrl/);
  assert.match(stateSrc, /existingSubscriptionId:\s*createdSubscriptionId/);
  assert.match(
    stateSrc,
    /lastProbeAtMs:\s*Math\.max\(previousGroupByName\.get\(g\.name\)\?\.lastProbeAtMs \?\? 0,\s*restoredLastProbeAtMs\)/,
  );
  assert.doesNotMatch(stateSrc, /lastProbeAtMs:\s*Date\.now\(\),\s*members,/);

  // 6. +page.svelte: desktop-only initializeRuntime / coreEvents & store.loadError fallback
  const pageSrc = readFileSync('src/routes/+page.svelte', 'utf8');
  assert.match(pageSrc, /const isDesktopRuntime = mobilePlatform\.runtimePlatform === 'desktop';/);
  assert.match(pageSrc, /if \(isDesktopRuntime\) \{\s*void initializeRuntime\(abortController\.signal\);/);
  assert.match(pageSrc, /\{#if mobilePlatform\.isMobileLayout\}[\s\S]*?store\.loadError/);

  // 7. Portless connections: never render trailing colon when port is absent or <= 0
  const connRequestCardSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionRequestCard.svelte', 'utf8');
  const connDetailSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionDetailView.svelte', 'utf8');
  for (const [name, src] of [
    ['ConnectionRequestCard', connRequestCardSrc],
    ['ConnectionDetailView', connDetailSrc],
  ]) {
    assert.match(src, /typeof [^&]+port === 'number' && [^}]+port > 0/, `${name} must guard port > 0 before rendering colon`);
  }

  // 8. Import subviews & ProfileAddSheet local mode polish
  const importFileSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportFileView.svelte', 'utf8');
  const importClipSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportClipboardView.svelte', 'utf8');
  assert.match(addSheetSrc, /const isRemoteUrlMode = \$derived\(!detected \|\| detected\.kind === 'url'\);/);
  assert.match(addSheetSrc, /\{#if isRemoteUrlMode\}[\s\S]*?节点过滤/);
  assert.match(addSheetSrc, /mobileNav\.open\('import-clipboard',\s*\{\s*preserveRules:/);
  assert.match(importFileSrc, /保留配置自带分流规则/);
  assert.match(importFileSrc, /优先使用配置自带 DNS/);
  assert.match(importFileSrc, /importLocalConfig\(content,\s*selectedFile\.name,\s*\{\s*preserveRules,\s*preferProfileDns/);
  assert.match(importClipSrc, /保留配置自带分流规则/);
  assert.match(importClipSrc, /优先使用配置自带 DNS/);
  assert.match(importClipSrc, /detectMobileImportSourceFormat/);

  // 9. Desktop 'uri' format & anti-overwrite preservation
  const catalogSrc = readFileSync('src/lib/features/configuration/catalog.ts', 'utf8');
  const subEditorSrc = readFileSync('src/lib/components/configuration/SubscriptionEditor.svelte', 'utf8');
  const subSourcesSrc = readFileSync('src/lib/components/configuration/SubscriptionSources.svelte', 'utf8');
  assert.match(catalogSrc, /'uri'/);
  assert.match(subEditorSrc, /value:\s*'uri'/);
  assert.match(subEditorSrc, /nodeFilter:\s*source\?\.nodeFilter/);
  assert.match(subEditorSrc, /websiteUrl:\s*source\?\.websiteUrl/);
  assert.match(subEditorSrc, /fetchSiteIcon:\s*source\?\.fetchSiteIcon/);
  assert.match(subSourcesSrc, /value:\s*'uri'/);
  assert.match(subSourcesSrc, /nodeFilter:\s*sub\.nodeFilter/);
  assert.match(subSourcesSrc, /nodeFilter:\s*existing\?\.nodeFilter/);
  assert.match(subSourcesSrc, /useProxy:\s*existing\?\.useProxy/);

  // 10. Global ui/progress and ui/sheet primitives default to desktop tokens and support variant="mobile"
  const progressSrc = readFileSync('src/lib/components/ui/progress/progress.svelte', 'utf8');
  const sheetContentSrc = readFileSync('src/lib/components/ui/sheet/sheet-content.svelte', 'utf8');
  assert.match(progressSrc, /variant = "default"/);
  assert.match(progressSrc, /bg-secondary/);
  assert.match(progressSrc, /bg-primary/);
  assert.match(progressSrc, /variant === "mobile" \? "bg-m-fill" : "bg-secondary"/);
  assert.match(sheetContentSrc, /variant = "default"/);
  assert.match(sheetContentSrc, /bg-background/);
  assert.match(sheetContentSrc, /border-border/);
  assert.match(sheetContentSrc, /variant === "mobile" \? "bg-m-scrim"/);

  for (const sheetCaller of [
    'src/lib/components/mobile-v2/home/ErrorSheet.svelte',
    'src/lib/components/mobile-v2/home/ProfileSwitchSheet.svelte',
    'src/lib/components/mobile-v2/nodes/NodeSortSheet.svelte',
    'src/lib/components/mobile-v2/connections/ConnectionFilterSheet.svelte',
    'src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte',
    'src/lib/components/mobile-v2/profiles/ProfileMoreSheet.svelte',
    'src/lib/components/mobile-v2/profiles/ProfileDeleteSheet.svelte',
  ]) {
    assert.match(readFileSync(sheetCaller, 'utf8'), /<Sheet\.Content[^>]*variant="mobile"/, `${sheetCaller} must pass variant="mobile"`);
  }
  for (const progressCaller of [
    'src/lib/components/mobile-v2/home/TrafficStatsView.svelte',
  ]) {
    assert.match(readFileSync(progressCaller, 'utf8'), /<Progress[^>]*variant="mobile"/, `${progressCaller} must pass variant="mobile"`);
  }
});

test('Security Leak Check (DNS + Proxy + WebRTC + BrowserLeaks), Static Exit Proxy Prototype, and Mainstream UA Presets', async () => {
  // 1. Pure leak-check.ts logic
  const leakCheck = await import('../src/lib/features/mobile-v2/leak-check.ts');
  assert.equal(leakCheck.BROWSERLEAKS_URLS.dns, 'https://browserleaks.com/dns');
  assert.equal(leakCheck.BROWSERLEAKS_URLS.webrtc, 'https://browserleaks.com/webrtc');
  assert.equal(leakCheck.BROWSERLEAKS_URLS.ip, 'https://browserleaks.com/ip');

  const healthyDns = leakCheck.evaluateDnsLeakAudit({
    isConnected: true,
    tunEnabled: true,
    systemProxyEnabled: false,
    dnsMode: 'fake_ip',
    dnsHijack: true,
    remoteDns: 'https://cloudflare-dns.com/dns-query',
    directDns: 'https://dns.alidns.com/dns-query',
  });
  assert.equal(healthyDns.overallTone, 'ok');
  assert.equal(healthyDns.headline, '配置检查：防泄漏项已就绪');
  assert.equal(healthyDns.needsDnsSettings, false);
  assert.equal(healthyDns.risks.length, 0);
  assert.ok(healthyDns.rows.every((r) => r.tone === 'neutral'));

  const healthyProxy = leakCheck.evaluateProxyLeakAudit({
    isConnected: true,
    proxyMode: 'rule',
    tunEnabled: true,
    systemProxyEnabled: false,
    excludedBypassCount: 0,
  });
  assert.equal(healthyProxy.overallTone, 'ok');
  assert.equal(healthyProxy.headline, '配置检查：代理接管已就绪');
  assert.ok(!healthyProxy.headline.includes('WebRTC'));
  assert.ok(healthyProxy.rows.every((r) => r.tone === 'neutral'));

  const disabledDns = leakCheck.evaluateDnsLeakAudit({
    isConnected: true,
    tunEnabled: true,
    systemProxyEnabled: false,
    dnsMode: 'disabled',
    dnsHijack: false,
    remoteDns: 'https://cloudflare-dns.com/dns-query',
    directDns: '',
  });
  assert.equal(disabledDns.overallTone, 'risk');
  assert.equal(disabledDns.needsDnsSettings, true);
  assert.ok(disabledDns.risks.some((r) => r.includes('内置 DNS 已关闭')));

  const tunWithoutHijack = leakCheck.evaluateDnsLeakAudit({
    isConnected: true,
    tunEnabled: true,
    systemProxyEnabled: false,
    dnsMode: 'real',
    dnsHijack: false,
    remoteDns: 'https://cloudflare-dns.com/dns-query',
    directDns: '',
  });
  assert.equal(tunWithoutHijack.overallTone, 'risk');
  assert.equal(tunWithoutHijack.needsDnsSettings, false);
  assert.ok(tunWithoutHijack.risks.some((r) => r.includes('未开启 DNS 劫持')));

  const disconnectedProxy = leakCheck.evaluateProxyLeakAudit({
    isConnected: false,
    proxyMode: 'rule',
    tunEnabled: false,
    systemProxyEnabled: false,
    excludedBypassCount: 2,
  });
  assert.equal(disconnectedProxy.overallTone, 'risk');
  assert.ok(disconnectedProxy.risks.some((r) => r.includes('2 个分应用绕过项')));

  // DNS lookup extraction & Fake-IP detection
  assert.equal(leakCheck.isFakeIpAddress('198.18.0.12'), true);
  assert.equal(leakCheck.isFakeIpAddress('198.19.255.1'), true);
  assert.equal(leakCheck.isFakeIpAddress('fd00::1234'), true);
  assert.equal(leakCheck.isFakeIpAddress('203.0.113.53'), false);

  const lookupSummary = leakCheck.summarizeDnsLookupResult('example.com', '海外代表域名', {
    resolved_addresses: ['198.18.0.12'],
    attempts: [{ server_tag: 'cloudflare', outbound: 'proxy', success: true }],
    elapsedMs: 18,
  });
  assert.equal(lookupSummary.status, 'ok');
  assert.equal(lookupSummary.hasFakeIp, true);
  assert.equal(lookupSummary.resolverLabel, 'cloudflare');
  assert.equal(lookupSummary.outboundLabel, 'proxy');

  // WebRTC ICE parsing & classification
  const mdnsCand = leakCheck.parseIceCandidateLine(
    'candidate:1 1 udp 2122260223 abcdef12-3456.local 54321 typ host generation 0',
  );
  assert.equal(mdnsCand?.kind, 'mdns');
  assert.equal(mdnsCand?.candidateType, 'host');

  const privCand = leakCheck.parseIceCandidateLine(
    'candidate:2 1 udp 2122260223 192.168.1.42 54322 typ host generation 0',
  );
  assert.equal(privCand?.kind, 'private');

  const pubCand = leakCheck.parseIceCandidateLine(
    'candidate:3 1 udp 1686052607 198.51.100.99 54323 typ srflx raddr 0.0.0.0 rport 0',
  );
  assert.equal(pubCand?.kind, 'public');
  assert.equal(pubCand?.candidateType, 'srflx');

  const mismatchWebRtc = leakCheck.summarizeWebRtcCandidates([mdnsCand, privCand, pubCand], '203.0.113.10', {
    isProxyConnected: true,
    captureVerified: true,
  });
  assert.equal(mismatchWebRtc.tone, 'risk');
  assert.deepEqual(mismatchWebRtc.mdnsHosts, ['abcdef12-3456.local']);
  assert.deepEqual(mismatchWebRtc.privateIps, ['192.168.1.42']);
  assert.deepEqual(mismatchWebRtc.publicIps, ['198.51.100.99']);

  const matchedWebRtc = leakCheck.summarizeWebRtcCandidates([mdnsCand, pubCand], '198.51.100.99', {
    isProxyConnected: true,
    captureVerified: true,
  });
  assert.equal(matchedWebRtc.tone, 'ok');

  const emptyWebRtc = leakCheck.summarizeWebRtcCandidates([], null);
  assert.equal(emptyWebRtc.tone, 'neutral');
  assert.equal(emptyWebRtc.headline, '未获取到 ICE 候选');
  assert.match(emptyWebRtc.detail, /可能已被系统或代理策略阻止/);
  assert.match(emptyWebRtc.detail, /当前环境未返回候选/);

  const mdnsOnlyWebRtc = leakCheck.summarizeWebRtcCandidates([mdnsCand], null, {
    isProxyConnected: true,
    captureVerified: true,
  });
  assert.equal(mdnsOnlyWebRtc.tone, 'ok');

  // 2. Static exit draft owner (multi-proxy, four selectable protocols, topology)
  const se = loadStaticExitDraft();

  assert.equal(se.STATIC_EXIT_DRAFT_STORAGE_KEY, 'zero.mobile.staticExitDraft.v1');
  assert.deepEqual(
    se.STATIC_EXIT_MODES.map((m) => m.label),
    ['代理模式', '国内直连', '链式代理'],
  );
  assert.deepEqual(
    se.STATIC_EXIT_PROTOCOLS.map(({ value, label, defaultPort }) => [value, label, defaultPort]),
    [['http', 'HTTP', '8080'], ['https', 'HTTPS', '443'], ['socks5', 'SOCKS5', '1080'], ['ssh', 'SSH', '22']],
  );
  assert.deepEqual(
    se.STATIC_EXIT_RELAY_STRATEGIES.map((r) => r.label),
    ['自动选择最快节点', '跟随当前已选节点', '指定中转分组'],
  );
  assert.deepEqual(
    se.STATIC_EXIT_SCOPES.map((s) => s.label),
    ['仅 AI 服务', 'AI + 流媒体 / 自定义域名', '全部代理流量'],
  );

  const defDraft = se.createDefaultStaticExitDraft();
  assert.equal(defDraft.enabled, false);
  assert.equal(defDraft.mode, 'chained');
  assert.equal(defDraft.scope, 'ai-only');
  assert.deepEqual(defDraft.proxies, []);
  assert.equal(defDraft.selectedProxyId, '');
  assert.equal(se.validateStaticExitDraft(defDraft).ok, false, 'empty draft is a starting state, not a saveable configuration');
  assert.deepEqual(se.buildStaticExitTopology(defDraft).edges, []);
  assert.equal(se.formatStaticExitSummary(defDraft), '未启用');
  const invalidEmpty = se.sanitizeStaticExitDraft({ enabled: true, proxies: [], selectedProxyId: 'missing' });
  assert.deepEqual(invalidEmpty.proxies, []);
  assert.equal(invalidEmpty.selectedProxyId, '');
  assert.equal(invalidEmpty.enabled, false);
  const first = se.createNextStaticExitProxyEntry(defDraft.proxies);
  assert.equal(first.id, 'proxy-1');
  const configured = { ...defDraft, enabled: true, proxies: [first], selectedProxyId: first.id };
  assert.equal(se.formatStaticExitSummary(configured), '链式 · 原型');
  assert.equal(se.formatStaticExitSummary({ ...configured, mode: 'direct-cn' }), '直连 · 原型');
  assert.equal(se.formatStaticExitSummary({ ...configured, mode: 'proxy' }), '代理 · 原型');

  // Legacy single-entry v1 draft migrates cleanly and maps legacy mode 'direct' -> 'proxy'
  const v1 = loadStaticExitDraft(JSON.stringify({
    enabled: true,
    mode: 'direct',
    protocol: 'shadowsocks',
    name: '旧出口',
    host: 'exit.example.net',
    port: '08388',
  }));
  const migrated = v1.staticExitDraftStore.draft;
  assert.equal(migrated.mode, 'proxy');
  assert.equal(migrated.proxies.length, 1);
  assert.equal(migrated.proxies[0].protocol, 'shadowsocks');
  assert.equal(migrated.proxies[0].port, '08388');
  assert.equal(migrated.proxies[0].name, '旧出口');
  assert.equal(migrated.selectedProxyId, migrated.proxies[0].id);
  assert.equal(v1.staticExitDraftStore.save(migrated), true);
  assert.deepEqual(loadStaticExitDraft(v1.readRaw()).staticExitDraftStore.draft.proxies, migrated.proxies);

  // Exercise real load/save/reload for all supported values and legacy-only values.
  const legacyProtocols = [
    ['shadowsocks', '8388'], ['trojan', '443'], ['vmess', '443'], ['vless', '443'],
    ['hysteria2', '443'], ['mieru', '8080'], ['wireguard', '51820'],
  ];
  for (const [protocol, port] of [
    ...se.STATIC_EXIT_PROTOCOLS.map(({ value, defaultPort }) => [value, defaultPort]),
    ...legacyProtocols,
    ['wireguard', ''], ['wireguard', ' 51337 '],
  ]) {
    const entry = { ...first, protocol, port, host: 'exit.example.net' };
    const draft = { ...defDraft, proxies: [entry], selectedProxyId: entry.id };
    const loaded = loadStaticExitDraft(JSON.stringify(draft));
    assert.deepEqual(loaded.staticExitDraftStore.draft.proxies, [entry]);
    assert.equal(se.validateStaticExitDraft(loaded.staticExitDraftStore.draft).ok, true);
    assert.equal(loaded.staticExitDraftStore.save(loaded.staticExitDraftStore.draft), true);
    const roundTrip = loadStaticExitDraft(loaded.readRaw()).staticExitDraftStore.draft;
    assert.deepEqual(roundTrip.proxies, [entry]);
    assert.equal(roundTrip.selectedProxyId, entry.id);
  }
  for (const [protocol, defaultPort] of legacyProtocols) {
    const legacy = loadStaticExitDraft(JSON.stringify({ protocol })).staticExitDraftStore.draft.proxies[0];
    assert.equal(legacy.port, defaultPort, 'a missing legacy port retains its historical fallback');
    assert.equal(se.getStaticExitProtocolPatch(first, protocol), undefined, 'cannot select a legacy protocol');
    assert.deepEqual(se.getStaticExitProtocolPatch(legacy, 'http'), { protocol: 'http', port: defaultPort });
  }
  assert.deepEqual(se.getStaticExitProtocolPatch(first, 'ssh'), { protocol: 'ssh', port: '22' });
  assert.deepEqual(se.getStaticExitProtocolPatch({ protocol: 'https', port: '' }, 'http'), { protocol: 'http', port: '8080' });
  assert.deepEqual(se.getStaticExitProtocolPatch({ protocol: 'http', port: '443' }, 'https'), { protocol: 'https', port: '443' });
  assert.equal(se.getStaticExitProtocolPatch(first, 'socks5'), undefined);
  assert.equal(se.getStaticExitProtocolPatch(first, 'unknown'), undefined);
  const invalidProtocol = loadStaticExitDraft(JSON.stringify({ protocol: 'unknown' })).staticExitDraftStore.draft.proxies[0];
  assert.equal(invalidProtocol.protocol, 'socks5');

  // Multi-proxy addition and per-entry validation
  const second = se.createNextStaticExitProxyEntry([first]);
  const addedEntry = se.createNextStaticExitProxyEntry([first, second]);
  const multiDraft = {
    ...defDraft,
    enabled: true,
    proxies: [
      { ...first, host: '10.0.0.1', port: '1080' },
      { ...second, protocol: 'http', host: '10.0.0.2', port: '8080' },
      { ...addedEntry, protocol: 'ssh', name: 'SSH 出口 C', host: '10.0.0.3', port: '22' },
    ],
    selectedProxyId: addedEntry.id,
  };
  assert.equal(se.validateStaticExitDraft(multiDraft).ok, true);
  const badPortRes = se.validateStaticExitDraft({
    ...multiDraft,
    proxies: multiDraft.proxies.map((p, i) => (i === 2 ? { ...p, port: '99999' } : p)),
  });
  assert.equal(badPortRes.ok, false);
  assert.equal(badPortRes.invalidProxyId, addedEntry.id);
  const invalidJson = loadStaticExitDraft('{broken json');
  assert.deepEqual(invalidJson.staticExitDraftStore.draft, defDraft);
  assert.equal(invalidJson.readRaw(), '{broken json');

  // Topology shows only names and flow direction (never host/port), marks sample data
  const topo = se.buildStaticExitTopology(multiDraft);
  assert.equal(topo.isSampleData, true);
  assert.equal(topo.proxyCount, 3);
  assert.equal(topo.proxyNodes.length, 3);
  const topoJson = JSON.stringify(topo);
  assert.equal(topoJson.includes('10.0.0.'), false, 'topology must never expose server address');
  assert.equal(topoJson.includes(':1080') || topoJson.includes(':8080'), false, 'topology must never expose port');
  assert.equal(/clash|karing/i.test(topoJson), false, 'topology must never include Clash or Karing brand');

  // 3. Shared mainstream User-Agent presets & custom UA preservation
  const helpersSrc = readFileSync('src/lib/features/mobile-v2/helpers.ts', 'utf8');
  const uaStart = helpersSrc.indexOf('export interface SubscriptionUserAgentPreset {');
  const uaEnd = helpersSrc.indexOf('export function clampProfileName(');
  assert.ok(uaStart >= 0 && uaEnd > uaStart, 'SUBSCRIPTION_USER_AGENT_PRESETS must exist in helpers.ts');
  const uaJs = stripTypeScriptTypes(
    helpersSrc.slice(uaStart, uaEnd).replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, ''),
    { mode: 'strip' },
  );
  const ua = new Function(
    `${uaJs}\nreturn { AUTO_SUBSCRIPTION_USER_AGENT_CLIENTS, AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY, SUBSCRIPTION_USER_AGENT_PRESETS, predictAutoSubscriptionUserAgent, isSubscriptionUserAgentPreset, formatSubscriptionUserAgentLabel };`,
  )();

  assert.deepEqual(ua.AUTO_SUBSCRIPTION_USER_AGENT_CLIENTS, [
    'Clash.Meta',
    'Mihomo',
    'Clash Verge',
    'sing-box',
    'v2rayN',
    'Shadowrocket',
    'Surge',
    'Zero',
  ]);
  assert.equal(
    ua.AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY,
    'Clash.Meta · Mihomo · Clash Verge · sing-box · v2rayN · Shadowrocket · Surge · Zero',
  );
  assert.deepEqual(
    ua.SUBSCRIPTION_USER_AGENT_PRESETS.map((p) => [p.value, p.label, p.description]),
    [
      ['', '自动（智能识别主流客户端）', `可识别：${ua.AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY}`],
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
  assert.equal(ua.predictAutoSubscriptionUserAgent(''), 'Clash.Meta');
  assert.equal(
    ua.predictAutoSubscriptionUserAgent('https://sub.example.com/api?target=singbox&token=demo'),
    'sing-box/1.11.0',
  );
  assert.equal(
    ua.predictAutoSubscriptionUserAgent('https://sub.example.com/sing-box/profile'),
    'sing-box/1.11.0',
  );
  assert.equal(
    ua.predictAutoSubscriptionUserAgent('https://sub.example.com/api?id=1&sb'),
    'sing-box/1.11.0',
  );
  assert.equal(
    ua.predictAutoSubscriptionUserAgent('https://sub.example.com/api?sub=v2ray'),
    'v2rayN/7.0',
  );
  assert.equal(
    ua.predictAutoSubscriptionUserAgent('https://sub.example.com/api?token=demo&b64'),
    'v2rayN/7.0',
  );
  assert.equal(
    ua.predictAutoSubscriptionUserAgent('https://sub.example.com/shadowrocket/sub'),
    'Shadowrocket/2099',
  );
  assert.equal(
    ua.predictAutoSubscriptionUserAgent('https://sub.example.com/surge/profile.conf'),
    'Surge/5',
  );
  assert.equal(
    ua.predictAutoSubscriptionUserAgent('https://sub.example.com/api?token=sbox-plain'),
    'Clash.Meta',
  );
  assert.equal(ua.formatSubscriptionUserAgentLabel(''), '自动（智能识别主流客户端）');
  assert.equal(
    ua.formatSubscriptionUserAgentLabel('', { url: '' }),
    '自动 · 默认优先 Clash.Meta',
  );
  assert.equal(
    ua.formatSubscriptionUserAgentLabel('', { url: 'https://sub.example.com/sub' }),
    '自动 · 优先 Clash.Meta',
  );
  assert.equal(
    ua.formatSubscriptionUserAgentLabel('', { url: 'https://sub.example.com/api?target=singbox' }),
    '自动 · 优先 sing-box/1.11.0',
  );
  assert.equal(
    ua.formatSubscriptionUserAgentLabel('', {
      url: 'https://sub.example.com/sub',
      lastResolvedUserAgent: 'Clash.Meta',
    }),
    '自动 · 已识别 Clash.Meta',
  );
  assert.equal(ua.formatSubscriptionUserAgentLabel('Clash.Meta'), 'Clash Meta / Mihomo（Clash.Meta）');
  assert.equal(ua.formatSubscriptionUserAgentLabel('mihomo/1.19.28'), 'Mihomo (1.19)（mihomo/1.19.28）');
  assert.equal(ua.formatSubscriptionUserAgentLabel('Surge/5'), 'Surge（Surge/5）');
  assert.equal(ua.isSubscriptionUserAgentPreset('mihomo/1.19.28'), true);
  assert.equal(ua.isSubscriptionUserAgentPreset('Surge/5'), true);
  assert.equal(ua.formatSubscriptionUserAgentLabel('CustomClient/9.9'), 'CustomClient/9.9');
  assert.equal(ua.isSubscriptionUserAgentPreset('CustomClient/9.9'), false);

  // 4. Component & Routing Contracts + 5-Theme / Zero dark: / Plan A Guards
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const settingsSrc = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  const leakViewSrc = readFileSync('src/lib/components/mobile-v2/settings/LeakCheckView.svelte', 'utf8');
  const staticExitViewSrc = readFileSync('src/lib/components/mobile-v2/settings/StaticExitProxyView.svelte', 'utf8');
  const addSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const detailViewSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');
  const importLinkSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');

  // Navigation & Shell registration
  assert.match(navSrc, /'leak-check'/);
  assert.match(navSrc, /'static-exit-proxy'/);
  assert.match(shellSrc, /(?:import LeakCheckView from '\.\/settings\/LeakCheckView\.svelte'|const loadLeakCheckView = \(\) =>\s*import\('\.\/settings\/LeakCheckView\.svelte'\))/);
  assert.match(shellSrc, /(?:import StaticExitProxyView from '\.\/settings\/StaticExitProxyView\.svelte'|const loadStaticExitProxyView = \(\) =>\s*import\('\.\/settings\/StaticExitProxyView\.svelte'\))/);
  assert.match(shellSrc, /activeRoute\.page === 'leak-check'/);
  assert.match(shellSrc, /activeRoute\.page === 'static-exit-proxy'/);
  assert.match(shellSrc, /activeRoute\.page === 'leak-check'\}\s*(?:<LeakCheckView\b|<LazyMobileView\s+loader=\{loadLeakCheckView\})/);
  assert.match(shellSrc, /activeRoute\.page === 'static-exit-proxy'\}\s*(?:<StaticExitProxyView\b|<LazyMobileView\s+loader=\{loadStaticExitProxyView\})/);

  // SettingsView entries
  assert.match(settingsSrc, /静态出口代理/);
  assert.match(settingsSrc, /链式或直连固定落地出口，适配 AI 场景/);
  assert.match(settingsSrc, /mobileNav\.open\('static-exit-proxy'\)/);
  assert.match(settingsSrc, /staticExitDraftStore\.summary/);
  assert.match(settingsSrc, /<!-- 工具 -->/);
  assert.match(settingsSrc, /DNS 泄漏检测/);
  assert.match(settingsSrc, /mobileNav\.open\('leak-check', \{ tab: 'dns' \}\)/);
  assert.match(settingsSrc, /代理泄漏检测/);
  assert.match(settingsSrc, /mobileNav\.open\('leak-check', \{ tab: 'proxy' \}\)/);

  // LeakCheckView honesty, single header-right trigger (no top tab switcher or full-width blue CTA), unified reading order, real probes, WebRTC cleanup, BrowserLeaks external verification
  assert.match(leakViewSrc, /<MobileSubHeader title="泄漏检测" right=\{probeActionBtn\} scrolled=\{bodyScrolled\} \/>/);
  assert.doesNotMatch(leakViewSrc, /全部检测|retestBtn/);
  assert.doesNotMatch(leakViewSrc, /SegmentedControl|泄漏检测类型|>DNS 泄漏<|>代理泄漏</);
  assert.doesNotMatch(leakViewSrc, /bg-m-accent-solid/);
  assert.doesNotMatch(leakViewSrc, /点击上方/);
  assert.match(leakViewSrc, /\{#snippet probeActionBtn\(\)\}[\s\S]*?text-m-blue-text[\s\S]*?<RotateCw[\s\S]*?\{currentTabTriggerLabel\}/);
  assert.match(leakViewSrc, /const activeTab = \$derived<LeakCheckTab>\(normalizeTab\(initialTab\)\);/);
  assert.match(leakViewSrc, /演示模式 · 当前为 RFC 5737 示例数据/);
  assert.doesNotMatch(leakViewSrc, /演示模式模拟数据|非真实内核解析/);
  assert.match(leakViewSrc, /当前为演示数据，接入内核并连接后才能执行真实核对/);
  assert.match(leakViewSrc, /whitespace-nowrap[^>]*>出口：\{item\.outboundLabel\}/);
  assert.match(leakViewSrc, /isStackedDetailRow/);
  assert.doesNotMatch(leakViewSrc, /\bfont-mono\b/);
  // Unified reading order on both tabs: 状态摘要 -> 实测证据 -> 配置明细 -> 第三方深度复验
  const dnsBranchStart = leakViewSrc.indexOf("{#if activeTab === 'dns'}");
  const proxyBranchStart = leakViewSrc.indexOf('<!-- PROXY TAB:', dnsBranchStart);
  assert.ok(dnsBranchStart > 0 && proxyBranchStart > dnsBranchStart);
  const dnsBranch = leakViewSrc.slice(dnsBranchStart, proxyBranchStart);
  const proxyBranch = leakViewSrc.slice(proxyBranchStart);
  assert.ok(
    dnsBranch.indexOf('状态摘要') < dnsBranch.indexOf('域名解析探测') &&
      dnsBranch.indexOf('域名解析探测') < dnsBranch.indexOf('配置明细') &&
      dnsBranch.indexOf('配置明细') < dnsBranch.indexOf('第三方深度复验'),
    'DNS tab must follow unified order: 状态摘要 -> 域名解析探测 -> 配置明细 -> 第三方深度复验',
  );
  assert.ok(
    proxyBranch.indexOf('状态摘要') < proxyBranch.indexOf('出口 IP 探测') &&
      proxyBranch.indexOf('出口 IP 探测') < proxyBranch.indexOf('WebRTC ICE 探测') &&
      proxyBranch.indexOf('WebRTC ICE 探测') < proxyBranch.indexOf('配置明细') &&
      proxyBranch.indexOf('配置明细') < proxyBranch.indexOf('第三方深度复验'),
    'Proxy tab must follow unified order: 状态摘要 -> 出口 IP 探测 -> WebRTC ICE 探测 -> 配置明细 -> 第三方深度复验',
  );
  assert.match(leakViewSrc, /guiDnsLookup/);
  assert.match(leakViewSrc, /guiNetworkProbe/);
  assert.match(leakViewSrc, /getGuiDiagnostics/);
  assert.match(leakViewSrc, /RTCPeerConnection/);
  assert.match(leakViewSrc, /pc\.close\(\)/);
  assert.match(leakViewSrc, /finally\s*\{[\s\S]*?pc\.close\(\)/);
  assert.match(leakViewSrc, /需连接代理后执行实时解析探测/);
  assert.match(leakViewSrc, /当前 WebView 不支持 WebRTC 探测/);
  assert.match(leakViewSrc, /去 DNS 设置/);
  assert.match(leakViewSrc, /第三方深度复验/);
  assert.match(leakViewSrc, /openExternalUrl/);
  assert.match(leakViewSrc, /BrowserLeaks DNS 检测/);
  assert.match(leakViewSrc, /BrowserLeaks WebRTC 检测/);
  assert.match(leakViewSrc, /BrowserLeaks IP 检测/);

  // StaticExitProxyView redesigned prototype honesty, dropdowns, multi-proxy list & bottom topology
  assert.match(staticExitViewSrc, /<MobileSubHeader title="静态出口代理" right=\{saveBtn\} \/>/);
  assert.match(staticExitViewSrc, /界面原型 · 方案确认后接入内核生效/);
  assert.doesNotMatch(staticExitViewSrc, /保存原型草稿/);
  assert.doesNotMatch(staticExitViewSrc, /链路预览|chainHops|ArrowDown|ArrowRight/);
  assert.doesNotMatch(staticExitViewSrc, /STATIC_EXIT_SAMPLES|applySample|RFC 5737|198\.51\.100|203\.0\.113|美国住宅|日本家宽/);
  assert.doesNotMatch(staticExitViewSrc, /链式出口|直连出口|SegmentedControl/);
  assert.doesNotMatch(staticExitViewSrc, /Clash|Karing/i);
  assert.doesNotMatch(staticExitViewSrc, /\bfont-mono\b/);
  assert.match(staticExitViewSrc, /启用静态出口代理/);
  assert.match(staticExitViewSrc, /出口模式/);
  assert.match(staticExitViewSrc, /STATIC_EXIT_MODES/);
  assert.match(staticExitViewSrc, /静态代理/);
  assert.match(staticExitViewSrc, /添加代理/);
  assert.match(staticExitViewSrc, /STATIC_EXIT_PROTOCOLS/);
  // Protocol dropdown hangs above the protocol row without 320px/288px cap or scroll arrows; shared select defaults stay intact for DNS
  const selectContentSrc = readFileSync('src/lib/components/ui/select/select-content.svelte', 'utf8');
  assert.match(selectContentSrc, /showScrollButtons\s*=\s*true/);
  assert.match(selectContentSrc, /max-h-72/);
  assert.match(staticExitViewSrc, /side="top"/);
  assert.match(staticExitViewSrc, /showScrollButtons=\{false\}/);
  assert.match(staticExitViewSrc, /max-h-\[none\]/);
  assert.doesNotMatch(staticExitViewSrc, /side="bottom"/);
  assert.doesNotMatch(staticExitViewSrc, /max-h-\[220px\]/);
  assert.match(staticExitViewSrc, /前置中转/);
  assert.match(staticExitViewSrc, /\{#if mode === 'chained'\}/);
  assert.match(staticExitViewSrc, /mobileApp\.groups/);
  assert.match(staticExitViewSrc, /生效范围/);
  assert.match(staticExitViewSrc, /STATIC_EXIT_SCOPES/);
  assert.match(staticExitViewSrc, /网络拓扑/);
  assert.match(staticExitViewSrc, /示例数据/);
  // Save remains reachable so submission can reveal errors on a collapsed row. The browser
  // regression verifies that invalid input opens that row without writing anything to storage.
  assert.match(staticExitViewSrc, /type="submit"\s+form=\{formId\}/);
  assert.doesNotMatch(staticExitViewSrc, /disabled=\{!validation\.ok\}/);
  assert.match(staticExitViewSrc, /草稿已保存（不含密码）/);
  assert.match(staticExitViewSrc, /本地存储不可用，当前仅本次会话保留/);
  assert.match(staticExitViewSrc, /密码仅本次会话保留，不会写入本地草稿/);

  // UA presets shared across all 3 profile views
  for (const [name, src] of [
    ['ProfileAddSheet', addSheetSrc],
    ['ProfileDetailView', detailViewSrc],
    ['ImportLinkView', importLinkSrc],
  ]) {
    assert.match(src, /SUBSCRIPTION_USER_AGENT_PRESETS/, `${name} must reuse SUBSCRIPTION_USER_AGENT_PRESETS`);
    assert.match(src, /formatSubscriptionUserAgentLabel/, `${name} must reuse formatSubscriptionUserAgentLabel`);
    assert.match(src, /AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY/, `${name} must display AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY`);
    assert.match(src, /可识别：\{AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY\}/, `${name} must show recognizable clients directly`);
    assert.match(src, /\{preset\.description\}/, `${name} must show each preset actual UA string or auto chain`);
  }
  assert.match(detailViewSrc, /lastResolvedUserAgent/);
  assert.match(detailViewSrc, /isSubscriptionUserAgentPreset/);
  assert.match(detailViewSrc, /当前自定义：/);

  // 5-theme zero dark:, zero <style>, zero backdrop-blur, zero font-bold, zero demoMode, zero raw controls
  for (const [name, src] of [
    ['LeakCheckView', leakViewSrc],
    ['StaticExitProxyView', staticExitViewSrc],
    ['SettingsView', settingsSrc],
    ['ProfileAddSheet', addSheetSrc],
    ['ProfileDetailView', detailViewSrc],
    ['ImportLinkView', importLinkSrc],
  ]) {
    assert.doesNotMatch(src, /(?:^|[\s"'`])dark:/m, `${name} must never use Tailwind dark:`);
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /(?:^|[\s"'`])font-bold\b/m, `${name} must not use unscoped font-bold`);
    assert.doesNotMatch(src, /\bdemoMode\b/, `${name} must not branch on demoMode`);
    assert.doesNotMatch(src, /<(?:input|select|textarea)\b/, `${name} must not use raw form elements`);
    assert.doesNotMatch(src, /data-mobile-compact/, `${name} must not use data-mobile-compact`);
  }
  assert.match(leakViewSrc, /m-lavender:/);
  assert.match(leakViewSrc, /m-mint:/);
  assert.match(leakViewSrc, /m-peach:/);
  assert.match(staticExitViewSrc, /bg-m-note-bg/);
});

test('A-10 / A-12 / A-13 Frontend Blockers & Dual-Mode QR Scanner Integration', async () => {
  // ── A-10: Atomic history transitions & seq/kind/depth verification ──────────
  const switchSheetSrc = readFileSync('src/lib/components/mobile-v2/home/ProfileSwitchSheet.svelte', 'utf8');
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const settingsSrc = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');

  // ProfileSwitchSheet must NEVER call closeSheet() before open('import')
  assert.doesNotMatch(
    switchSheetSrc,
    /mobileNav\.closeSheet\(\)\s*;\s*mobileNav\.open\(/,
    'ProfileSwitchSheet must not call closeSheet() immediately before open()',
  );
  assert.match(switchSheetSrc, /mobileNav\.open\('import'\)/);

  // navigation.svelte.ts atomic history synchronization (push / replace / pop)
  assert.match(navSrc, /onReplaceHistory:\s*\(\(meta: MobileHistoryEntryMeta\) => void\) \| null/);
  assert.match(navSrc, /private syncHistory\(prevDepth: number\)/);
  assert.match(navSrc, /dismissSheetAndBack\(ifPage\?: MobileV2Page\)/);
  assert.doesNotMatch(
    navSrc,
    /openProfiles\([\s\S]*?this\.popToRoot\('nodes'\)[\s\S]*?this\.selectTab\('nodes'\)/,
    'openProfiles must not chain multiple separate pop/select/push calls',
  );
  assert.doesNotMatch(
    settingsSrc,
    /mobileNav\.popToRoot\('home'\)\s*;\s*mobileNav\.selectTab\('home'\)/,
    'SettingsView must use atomic selectTab with resetStack instead of chained popToRoot + selectTab',
  );
  assert.match(settingsSrc, /mobileNav\.selectTab\('home', \{ resetStack: true \}\)/);
  assert.match(stateSrc, /mobileNav\.dismissSheetAndBack\('profile-detail'\)/);
  assert.doesNotMatch(
    stateSrc,
    /mobileNav\.closeSheet\(\)\s*;\s*if \(mobileNav\.currentRoute\?\.page === 'profile-detail'\) mobileNav\.back\(\)/,
  );

  // MobileAppShell + history-sync tags history.state with full snapshots (mobileNavSeq / kind / depth / tab / stack / sheet)
  const historySyncSrc = readFileSync('src/lib/features/mobile-v2/history-sync.ts', 'utf8');
  assert.match(historySyncSrc, /mobileNavSeq:\s*meta\.mobileNavSeq/);
  assert.match(historySyncSrc, /mobileNavKind:\s*meta\.kind/);
  assert.match(historySyncSrc, /mobileNavDepth:\s*meta\.depth/);
  assert.match(shellSrc, /window\.history\.replaceState\(/);
  assert.match(shellSrc, /mobileNav\.onReplaceHistory\s*=/);
  assert.match(shellSrc, /createMobileHistorySync\(mobileNav,/);
  assert.match(shellSrc, /historySync\.handlePopState\(event\.state \?\? window\.history\.state\)/);

  // ── A-12: LeakCheckView demo STUN guard, honest WebRTC phases, safe settle ──
  const leakCheck = await import('../src/lib/features/mobile-v2/leak-check.ts');
  const leakViewSrc = readFileSync('src/lib/components/mobile-v2/settings/LeakCheckView.svelte', 'utf8');

  const pubCand = leakCheck.parseIceCandidateLine(
    'candidate:3 1 udp 1686052607 198.51.100.99 54323 typ srflx raddr 0.0.0.0 rport 0',
  );
  const disconnectedWebRtc = leakCheck.summarizeWebRtcCandidates([pubCand], '198.51.100.99', {
    isProxyConnected: false,
  });
  assert.equal(disconnectedWebRtc.tone, 'neutral');
  assert.equal(disconnectedWebRtc.sampledWhileConnected, false);
  assert.equal(disconnectedWebRtc.headline, '应用代理未连接（当前系统网络路径）');
  assert.match(disconnectedWebRtc.detail, /应用代理未连接；结果反映当前系统网络路径/);
  assert.doesNotMatch(disconnectedWebRtc.detail, /本机直连/);

  const timedOutEmptyWebRtc = leakCheck.summarizeWebRtcCandidates([], null, {
    isProxyConnected: true,
    timedOut: true,
  });
  assert.equal(timedOutEmptyWebRtc.tone, 'neutral');
  assert.equal(timedOutEmptyWebRtc.headline, '探测超时');
  assert.match(timedOutEmptyWebRtc.detail, /不代表未暴露/);

  // Demo guard MUST run before RTCPeerConnection construction inside runWebRtcProbe
  const runWebRtcStart = leakViewSrc.indexOf('async function runWebRtcProbe(');
  const runWebRtcEnd = leakViewSrc.indexOf('async function runProxyProbes(');
  assert.ok(runWebRtcStart > 0 && runWebRtcEnd > runWebRtcStart);
  const runWebRtcBody = leakViewSrc.slice(runWebRtcStart, runWebRtcEnd);
  const demoCheckIdx = runWebRtcBody.indexOf('if (isDemoPreview)');
  const rtcCreateIdx = runWebRtcBody.indexOf('new window.RTCPeerConnection');
  assert.ok(demoCheckIdx > 0 && rtcCreateIdx > demoCheckIdx, 'isDemoPreview must short-circuit before RTCPeerConnection');

  // WebRTC phases, honest labels, disconnected proxy label, and unmount settlement
  for (const token of [
    "'demo'",
    "'sampled'",
    "'empty'",
    "'timeout'",
    '演示模式未发起真实 STUN 探测',
    '探测超时',
    '探测失败',
    '应用代理未连接；结果反映当前系统网络路径',
    'sampledWhileConnected',
    'activeWebRtcSettle',
    'cancelActiveWebRtcProbe()',
  ]) {
    assert.ok(leakViewSrc.includes(token), `LeakCheckView must include ${token}`);
  }
  assert.match(leakViewSrc, /onDestroy\(\(\) => \{\s*mounted = false;\s*cancelActiveWebRtcProbe\(\);\s*\}\);/);

  // ── A-13: StaticExitProxy never persists password & handles save failures ───
  const staticExitViewSrc = readFileSync('src/lib/components/mobile-v2/settings/StaticExitProxyView.svelte', 'utf8');
  const se = loadStaticExitDraft();

  const baseDraft = se.createDefaultStaticExitDraft();
  const first = se.createNextStaticExitProxyEntry([]);
  const second = se.createNextStaticExitProxyEntry([first]);
  const draftWithSecret = {
    ...baseDraft,
    enabled: true,
    selectedProxyId: second.id,
    proxies: [first, second].map((entry, idx) => ({
      ...entry,
      host: idx === 0 ? '198.51.100.24' : '203.0.113.88',
      username: `res_user_${idx}`,
      password: `super-secret-password-999-${idx}`,
    })),
  };
  assert.equal(se.staticExitDraftStore.save(draftWithSecret), true);
  const serialized = se.readRaw();
  const persistedObj = JSON.parse(serialized);
  assert.equal('password' in persistedObj, false, 'local draft must omit top-level password');
  assert.equal(
    persistedObj.proxies.every((entry) => !('password' in entry)),
    true,
    'local draft must omit password on every proxy entry',
  );
  assert.equal(loadStaticExitDraft(serialized).staticExitDraftStore.draft.selectedProxyId, second.id);
  assert.equal(serialized.includes('super-secret-password-999'), false, 'serialized localStorage draft must not contain password value');

  for (const raw of [
    { enabled: true, protocol: 'trojan', host: 'exit.example.net', port: '8443', password: 'old-demo-only' },
    { enabled: true, proxies: [{ ...first, protocol: 'trojan', port: '8443', password: 'old-demo-only' }] },
  ]) {
    const loaded = loadStaticExitDraft(JSON.stringify(raw));
    assert.equal(loaded.staticExitDraftStore.draft.proxies[0].password, '');
    assert.equal(loaded.readRaw().includes('password'), false, 'hydration must scrub storage too');
    assert.equal(JSON.parse(loaded.readRaw()).proxies[0].protocol, 'trojan');
    assert.equal(JSON.parse(loaded.readRaw()).proxies[0].port, '8443');
  }

  assert.match(staticExitViewSrc, /const saved = staticExitDraftStore\.save\(currentDraft\);/);
  assert.match(staticExitViewSrc, /if \(saved\) \{\s*mobileApp\.showToast\('草稿已保存（不含密码）'\);/);
  assert.match(staticExitViewSrc, /本地存储不可用，当前仅本次会话保留/);
  assert.match(staticExitViewSrc, /密码仅本次会话保留，不会写入本地草稿/);

  // ── Dual-Mode QR Scanner & Enhanced Format Detection ────────────────────────
  const qrScanner = await import('../src/lib/features/mobile-v2/qr-scanner.ts');
  assert.equal(typeof qrScanner.isBarcodeDetectorSupported(), 'boolean');
  assert.equal(qrScanner.hasNativeQrScannerBridge(), false);
  const nativeUnavailable = await qrScanner.invokeNativeQrScanner();
  assert.equal(nativeUnavailable.ok, false);

  // sanitizeDecodedQrText trims, bounds size <= 256 KiB, rejects empty
  assert.equal(qrScanner.sanitizeDecodedQrText('   ').ok, false);
  assert.equal(qrScanner.sanitizeDecodedQrText('x'.repeat(qrScanner.MAX_QR_TEXT_BYTES + 1)).ok, false);
  assert.deepEqual(
    qrScanner.sanitizeDecodedQrText('  https://sub.example.com/feed?token=1  '),
    { ok: true, text: 'https://sub.example.com/feed?token=1' },
  );

  // decodeQrFromImageFile validates size / MIME / BarcodeDetector availability honestly
  const emptyFile = new File([], 'empty.png', { type: 'image/png' });
  assert.equal((await qrScanner.decodeQrFromImageFile(emptyFile)).ok, false);
  const wrongMime = new File(['hello'], 'notes.txt', { type: 'text/plain' });
  assert.equal((await qrScanner.decodeQrFromImageFile(wrongMime)).ok, false);
  const samplePng = new File([new Uint8Array([137, 80, 78, 71])], 'qr.png', { type: 'image/png' });
  const noDetectorRes = await qrScanner.decodeQrFromImageFile(samplePng);
  assert.equal(noDetectorRes.ok, false);
  assert.match(noDetectorRes.error, /不支持本地二维码解码/);

  // detectMobileImportSourceFormat supports URL, Clash YAML, sing-box JSON, Zero JSON, Surge INI, URIs, Base64
  assert.equal(qrScanner.detectMobileImportSourceFormat('https://sub.example.com/api')?.kind, 'url');
  const singboxFmt = qrScanner.detectMobileImportSourceFormat(
    JSON.stringify({ outbounds: [{ type: 'vless', tag: 'hk', server: '198.51.100.1', server_port: 443 }] }),
  );
  assert.equal(singboxFmt?.kind, 'singbox');
  assert.equal(singboxFmt?.valid, true);
  assert.match(singboxFmt?.label ?? '', /sing-box JSON/);

  const zeroJsonFmt = qrScanner.detectMobileImportSourceFormat(
    JSON.stringify({ outbound_groups: [], outbounds: [{ tag: 'hk', protocol: { type: 'vless' } }] }),
  );
  assert.equal(zeroJsonFmt?.kind, 'json');
  assert.equal(zeroJsonFmt?.valid, true);

  const surgeFmt = qrScanner.detectMobileImportSourceFormat(
    '[General]\nloglevel = notify\n\n[Proxy]\nHK = ss, 198.51.100.2, 8388, encrypt-method=aes-256-gcm, password=demo\n',
  );
  assert.equal(surgeFmt?.kind, 'surge');
  assert.equal(surgeFmt?.valid, true);
  assert.match(surgeFmt?.label ?? '', /Surge 配置 · 1 个节点/);

  const uriFmt = qrScanner.detectMobileImportSourceFormat(
    'vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443#HK\ntrojan://pass@198.51.100.2:443#JP',
  );
  assert.equal(uriFmt?.kind, 'uri');
  assert.equal(uriFmt?.valid, true);

  const base64Fmt = qrScanner.detectMobileImportSourceFormat(
    Buffer.from('ss://YWVzLTI1Ni1nY206cGFzcw@198.51.100.5:8388#SG\n', 'utf8').toString('base64'),
  );
  assert.equal(base64Fmt?.kind, 'base64');
  assert.equal(base64Fmt?.valid, true);

  // Component wiring & cleanup contracts for QrScanSheet, ProfileAddSheet, ImportLinkView
  const qrSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/QrScanSheet.svelte', 'utf8');
  const addSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const importLinkSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');

  assert.match(qrSheetSrc, /<Sheet\.Content[^>]*variant="mobile"/);
  assert.match(qrSheetSrc, /facingMode:\s*\{\s*ideal:\s*'environment'\s*\}/);
  assert.match(qrSheetSrc, /track\.stop\(\)/);
  assert.match(qrSheetSrc, /cancelAnimationFrame\(/);
  assert.match(qrSheetSrc, /clearTimeout\(/);
  assert.match(qrSheetSrc, /onDestroy\(\(\) => \{\s*mounted = false;\s*invalidateSheetSession\(\);\s*\}\);/);
  assert.match(qrSheetSrc, /从相册识别二维码/);
  assert.match(qrSheetSrc, /accept="image\/\*"/);
  assert.match(qrSheetSrc, /已识别二维码/);
  assert.doesNotMatch(qrSheetSrc, /(?:^|[\s"'`])dark:/m);
  assert.doesNotMatch(qrSheetSrc, /<style\b/);
  assert.doesNotMatch(qrSheetSrc, /backdrop-filter|backdrop-blur/);
  assert.doesNotMatch(qrSheetSrc, /(?:^|[\s"'`])font-bold\b/m);
  assert.doesNotMatch(qrSheetSrc, /<(?:input|select|textarea)\b/);

  for (const [name, src] of [
    ['ProfileAddSheet', addSheetSrc],
    ['ImportLinkView', importLinkSrc],
  ]) {
    assert.match(src, /import QrScanSheet from '\.\/QrScanSheet\.svelte'/, `${name} must import QrScanSheet`);
    assert.match(src, /aria-label="扫码添加订阅"/, `${name} must render accessible QR scan button`);
    assert.match(src, /<QrCode\b/, `${name} must use QrCode icon for QR scan button`);
    assert.match(src, /<QrScanSheet\b[^>]*onDetected=\{handleQrDetected\}/, `${name} must mount QrScanSheet with onDetected`);
  }
  assert.match(addSheetSrc, /支持订阅链接、Clash YAML、sing-box、Surge、节点链接与 Base64/);
});

test('Round-2 Dual-Review Blockers: QR-1/QR-2/QR-3, Carbon B-01..B-03, A-10 Forward/Back History Sync, and A-12 Honest Snapshot', async () => {
  // ── 1. QR-1 & QR-2 & QR-3 (B-01): QrScanSheet effect isolation, play() cleanup, session guard, honest unsupported degradation, ImportHub/ImportQr wiring ──
  const qrSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/QrScanSheet.svelte', 'utf8');
  const importHubSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportHubView.svelte', 'utf8');
  const importQrSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportQrView.svelte', 'utf8');

  // QR-1: keep the ref out of reactive startup, and release the current stream when preview startup fails.
  assert.doesNotMatch(qrSheetSrc, /let videoEl = \$state/);
  assert.match(qrSheetSrc, /let videoEl:\s*HTMLVideoElement \| null = null;/);
  assert.match(qrSheetSrc, /\$effect\(\(\) => \{\s*const isOpen = open;/);
  assert.match(qrSheetSrc, /untrack\(\(\) => \{[\s\S]*?startCameraScan\(activeSheetSession, activeCamSession\)/);
  assert.match(qrSheetSrc, /await tick\(\);/);
  assert.match(
    qrSheetSrc,
    /await startQrCameraPreview\(videoEl, startup\.signal\);\s*\}\s*catch\s*\{\s*if \(!isCameraSessionActive\(sheetSession, camSession\)\) return false;\s*stopCameraResources\(false\);\s*cameraState = 'error';/,
  );

  // QR-2: separated sheetSessionId / cameraSessionId / galleryTaskId / nativeTaskId checked across camera, gallery, native bridge, and handleScanSuccess
  assert.match(qrSheetSrc, /let sheetSessionId = 0;/);
  assert.match(qrSheetSrc, /let cameraSessionId = 0;/);
  assert.match(qrSheetSrc, /let galleryTaskId = 0;/);
  assert.match(qrSheetSrc, /let nativeTaskId = 0;/);
  assert.match(qrSheetSrc, /function isSheetSessionActive\(session: number\): boolean \{\s*return mounted && open && session === sheetSessionId;/);
  assert.match(qrSheetSrc, /function handleScanSuccess\(text: string, sheetSession: number\) \{\s*if \(!isSheetSessionActive\(sheetSession\)\) return;/);
  assert.match(
    qrSheetSrc,
    /async function handleImageFileChange[\s\S]*?const sheetSession = sheetSessionId;[\s\S]*?const taskId = \+\+galleryTaskId;[\s\S]*?await decodeQrFromImageFile\(file\);[\s\S]*?if \(!isSheetSessionActive\(sheetSession\) \|\| taskId !== galleryTaskId\) return;/,
  );
  assert.match(
    qrSheetSrc,
    /async function handleNativeBridgeScan[\s\S]*?const sheetSession = sheetSessionId;[\s\S]*?const taskId = \+\+nativeTaskId;[\s\S]*?await invokeNativeQrScanner\(\);[\s\S]*?if \(!isSheetSessionActive\(sheetSession\) \|\| taskId !== nativeTaskId\) return;/,
  );

  // QR-3 / Carbon B-01: showCameraFallbackPrimary excludes 'unsupported'; gallery button only enabled/shown when BarcodeDetector is available
  const fallbackMatch = qrSheetSrc.match(/const showCameraFallbackPrimary = \$derived\(([\s\S]*?)\);/);
  assert.ok(fallbackMatch, 'showCameraFallbackPrimary must exist in QrScanSheet');
  assert.doesNotMatch(fallbackMatch[1], /'unsupported'/, "showCameraFallbackPrimary must not include 'unsupported'");
  assert.match(qrSheetSrc, /const canUseGalleryDecode = \$derived\(localDecoderAvailable === true\);/);
  assert.match(qrSheetSrc, /\{#if canUseGalleryDecode\}[\s\S]*?disabled=\{decodingImage \|\| !canUseGalleryDecode\}[\s\S]*?从相册识别二维码/);
  assert.match(qrSheetSrc, /当前系统不支持本地识别二维码/);

  // QR-3: ImportHubView & ImportQrView eliminate placeholder copy and wire directly to QrScanSheet + detectMobileImportSourceFormat
  for (const [name, src] of [
    ['ImportHubView', importHubSrc],
    ['ImportQrView', importQrSrc],
  ]) {
    assert.doesNotMatch(src, /待客户端接入|原生相机扫码暂未接入/, `${name} must not contain placeholder QR copy`);
    assert.match(src, /import QrScanSheet from '\.\/QrScanSheet\.svelte'/, `${name} must import QrScanSheet`);
    assert.match(src, /detectMobileImportSourceFormat/, `${name} must route detected QR content via detectMobileImportSourceFormat`);
    assert.match(src, /importSubscriptionLink/, `${name} must import URL QR payloads as subscriptions`);
    assert.match(src, /importLocalConfig/, `${name} must import non-URL valid QR payloads as local config`);
    assert.match(src, /<QrScanSheet\b/, `${name} must mount QrScanSheet`);
  }

  // ── 2. Carbon B-02: ImportLinkView <Textarea> + multi-format routing + demoMode HTTP(S) validation ──
  const importLinkSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');
  assert.match(importLinkSrc, /import \{ Textarea \} from '\$lib\/components\/ui\/textarea'/);
  assert.match(importLinkSrc, /<Textarea[\s\S]*?id="mobile-import-sub-url"/);
  assert.doesNotMatch(importLinkSrc, /<Input[\s\S]*?id="mobile-import-sub-url"[\s\S]*?type="url"/);
  assert.match(importLinkSrc, /detectMobileImportSourceFormat\(source\)/);
  assert.match(importLinkSrc, /if \(detected\.kind === 'url'\) \{[\s\S]*?importSubscriptionLink/);
  assert.match(importLinkSrc, /\} else \{[\s\S]*?importLocalConfig/);
  assert.match(importLinkSrc, /onclick=\{\(\) => void handleSubmit\(\)\}/);
  assert.match(importLinkSrc, /onsubmit=\{handleSubmit\}/);

  // validateSubscriptionHttpUrl & state.svelte.ts enforcement BEFORE demoMode
  assert.equal(helpers.validateSubscriptionHttpUrl('https://sub.example.com/feed?token=abc').ok, true);
  assert.equal(helpers.validateSubscriptionHttpUrl('http://198.51.100.10:8080/sub').ok, true);
  for (const badUrl of [
    '',
    '   ',
    'vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443#HK',
    'vmess://eyJhZGQiOiIxOTguNTEuMTAwLjEifQ==',
    'ftp://example.com/sub.yaml',
    'not-a-url-at-all',
    'https://example.com/sub\nvless://abc@1.1.1.1:443',
    'https://exa mple.com/sub',
  ]) {
    const res = helpers.validateSubscriptionHttpUrl(badUrl);
    assert.equal(res.ok, false, `validateSubscriptionHttpUrl must reject "${badUrl}"`);
  }

  const importSubStart = stateSrc.indexOf('async importSubscriptionLink(');
  const importSubEnd = stateSrc.indexOf('async importLocalConfig(', importSubStart);
  assert.ok(importSubStart > 0 && importSubEnd > importSubStart);
  const importSubBody = stateSrc.slice(importSubStart, importSubEnd);
  const validateIdx = importSubBody.indexOf('validateSubscriptionHttpUrl(url)');
  const demoIdx = importSubBody.indexOf('if (this.demoMode)');
  assert.ok(
    validateIdx > 0 && demoIdx > validateIdx,
    'importSubscriptionLink must validate HTTP(S) URL BEFORE branching into demoMode',
  );

  // ── 3. Carbon B-03: detectMobileImportSourceFormat Base64 Zero JSON / sing-box / Clash YAML / Surge / line-wrapped MIME Base64 / UTF-8 ──
  const qrScanner = await import('../src/lib/features/mobile-v2/qr-scanner.ts');
  const wrapMimeBase64 = (text, width = 64) => {
    const b64 = Buffer.from(text, 'utf8').toString('base64');
    const chunks = [];
    for (let i = 0; i < b64.length; i += width) {
      chunks.push(b64.slice(i, i + width));
    }
    return chunks.join('\r\n');
  };

  // Base64 Zero JSON (wrapped at 64 cols + UTF-8 tag)
  const b64ZeroJson = qrScanner.detectMobileImportSourceFormat(
    wrapMimeBase64(
      JSON.stringify({
        outbound_groups: [{ tag: 'Proxy', type: 'selector', outbounds: ['香港节点'] }],
        outbounds: [{ tag: '香港节点', protocol: { type: 'vless', server: '198.51.100.1', port: 443 } }],
      }),
      64,
    ),
  );
  assert.equal(b64ZeroJson?.kind, 'json');
  assert.equal(b64ZeroJson?.valid, true);
  assert.match(b64ZeroJson?.label ?? '', /Base64 · Zero JSON · 1 个节点/);

  // Base64 sing-box JSON (wrapped at 76 cols)
  const b64Singbox = qrScanner.detectMobileImportSourceFormat(
    wrapMimeBase64(
      JSON.stringify({
        outbounds: [
          { type: 'vless', tag: '日本节点', server: '198.51.100.2', server_port: 443 },
          { type: 'trojan', tag: '新加坡节点', server: '198.51.100.3', server_port: 443 },
        ],
      }),
      76,
    ),
  );
  assert.equal(b64Singbox?.kind, 'singbox');
  assert.equal(b64Singbox?.valid, true);
  assert.match(b64Singbox?.label ?? '', /Base64 · sing-box JSON · 2 个出站/);

  // Base64 Clash YAML (wrapped at 64 cols + UTF-8 names)
  const b64Clash = qrScanner.detectMobileImportSourceFormat(
    wrapMimeBase64(
      'proxies:\n  - name: "香港专线 01"\n    type: vless\n    server: 198.51.100.4\n    port: 443\n  - name: "美国专线 02"\n    type: trojan\n    server: 198.51.100.5\n    port: 443\n',
      64,
    ),
  );
  assert.equal(b64Clash?.kind, 'yaml');
  assert.equal(b64Clash?.valid, true);
  assert.match(b64Clash?.label ?? '', /Base64 · Clash YAML · 2 个节点/);

  // Base64 Surge INI (wrapped at 76 cols)
  const b64Surge = qrScanner.detectMobileImportSourceFormat(
    wrapMimeBase64(
      '[General]\nloglevel = notify\n\n[Proxy]\n香港 01 = ss, 198.51.100.6, 8388, encrypt-method=aes-256-gcm, password=demo\n',
      76,
    ),
  );
  assert.equal(b64Surge?.kind, 'surge');
  assert.equal(b64Surge?.valid, true);
  assert.match(b64Surge?.label ?? '', /Base64 · Surge 配置 · 1 个节点/);

  // Base64 URI list (wrapped at 64 cols + UTF-8 fragment)
  const b64UriWrapped = qrScanner.detectMobileImportSourceFormat(
    wrapMimeBase64(
      'vless://11111111-1111-1111-1111-111111111111@198.51.100.7:443#香港节点\ntrojan://secret@198.51.100.8:443#日本节点\n',
      64,
    ),
  );
  assert.equal(b64UriWrapped?.kind, 'base64');
  assert.equal(b64UriWrapped?.valid, true);
  assert.match(b64UriWrapped?.label ?? '', /Base64 订阅 · 2 个节点/);

  // Invalid non-UTF-8 binary Base64 must be rejected (fatal UTF-8 decoder)
  const invalidBinaryB64 = Buffer.from([0xff, 0xfe, 0xfd, 0x80, 0x81, 0x90, 0xa0, 0xb0, 0xc0, 0xc1, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xfb, 0xfc]).toString('base64');
  const binaryRes = qrScanner.detectMobileImportSourceFormat(invalidBinaryB64);
  assert.equal(binaryRes?.valid, false);
  assert.equal(binaryRes?.kind, 'unknown');

  // ImportClipboardView reuses detectMobileImportSourceFormat
  const importClipSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportClipboardView.svelte', 'utf8');
  assert.match(importClipSrc, /import \{ detectMobileImportSourceFormat \} from '\$lib\/features\/mobile-v2\/qr-scanner'/);
  assert.match(importClipSrc, /const detected = \$derived\(detectMobileImportSourceFormat\(clipText\)\);/);

  // ── 4. A-10: Simulated History Forward/Back Closed Loop (切换配置 -> 导入 -> 后退 -> 前进) ──
  const historySyncMod = await import('../src/lib/features/mobile-v2/history-sync.ts');
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  assert.match(navSrc, /restoreFromHistorySnapshot\(snapshot: MobileHistorySnapshot\)/);

  // Build an in-memory simulated browser History + NavStore mirroring navigation.svelte.ts
  class SimulatedNav {
    activeTab = 'home';
    stacks = { home: [], nodes: [], connections: [], settings: [] };
    sheet = null;
    seq = 0;
    historySeq = 0;
    onPushHistory = null;
    onReplaceHistory = null;
    onPopHistory = null;

    get currentStack() { return this.stacks[this.activeTab]; }
    get isAtRoot() { return this.stacks[this.activeTab].length === 0; }
    get currentDepth() { return this.stacks[this.activeTab].length + (this.sheet !== null ? 1 : 0); }

    buildHistoryMeta(advanceSeq = true) {
      return this.buildHistoryMetaAtDepth(this.currentDepth, advanceSeq);
    }

    buildHistoryMetaAtDepth(depth, advanceSeq = true) {
      const activeStack = this.stacks[this.activeTab];
      const clamped = Math.max(0, Math.min(depth, activeStack.length + (this.sheet !== null ? 1 : 0)));
      const includeSheet = this.sheet !== null && clamped > activeStack.length;
      const stack = activeStack
        .slice(0, includeSheet ? activeStack.length : clamped)
        .map((r) => historySyncMod.cloneRouteSnapshot(r));
      const sheet = includeSheet ? historySyncMod.cloneSheetSnapshot(this.sheet) : null;
      return {
        mobileNavSeq: advanceSeq ? ++this.historySeq : this.historySeq,
        kind: sheet !== null ? 'sheet' : stack.length > 0 ? 'page' : 'root',
        depth: stack.length + (sheet !== null ? 1 : 0),
        tab: this.activeTab,
        stack,
        sheet,
        page: stack.at(-1)?.page,
        sheetKind: sheet?.kind,
      };
    }

    restoreFromHistorySnapshot(snapshot) {
      this.activeTab = snapshot.tab;
      this.stacks[snapshot.tab] = snapshot.stack.map((item) => ({
        key: ++this.seq,
        page: item.page,
        ...(item.params ? { params: { ...item.params } } : {}),
      }));
      this.sheet = historySyncMod.cloneSheetSnapshot(snapshot.sheet);
      if (snapshot.mobileNavSeq > this.historySeq) {
        this.historySeq = snapshot.mobileNavSeq;
      }
    }

    syncHistory(prevDepth) {
      const nextDepth = this.currentDepth;
      if (nextDepth > prevDepth) {
        for (let d = prevDepth + 1; d <= nextDepth; d += 1) {
          this.onPushHistory?.(this.buildHistoryMetaAtDepth(d, true));
        }
        return;
      }
      const meta = this.buildHistoryMeta(true);
      if (nextDepth < prevDepth) {
        this.onPopHistory?.(prevDepth - nextDepth, meta);
        return;
      }
      this.onReplaceHistory?.(meta);
    }

    openSheet(sheet) {
      const prevDepth = this.currentDepth;
      this.sheet = sheet;
      this.syncHistory(prevDepth);
    }

    open(page, params) {
      const prevDepth = this.currentDepth;
      this.sheet = null;
      this.stacks[this.activeTab] = [...this.stacks[this.activeTab], { key: ++this.seq, page, params }];
      this.syncHistory(prevDepth);
    }

    selectTab(tab, options) {
      const prevDepth = this.currentDepth;
      this.sheet = null;
      if (options?.resetStack) {
        this.stacks[this.activeTab] = [];
        this.stacks[tab] = [];
      }
      this.activeTab = tab;
      this.syncHistory(prevDepth);
    }

    back(options) {
      const prevDepth = this.currentDepth;
      if (this.sheet) {
        this.sheet = null;
        if (!options?.fromPopState) this.syncHistory(prevDepth);
        return true;
      }
      const list = this.stacks[this.activeTab];
      if (list.length === 0) return false;
      this.stacks[this.activeTab] = list.slice(0, -1);
      if (!options?.fromPopState) this.syncHistory(prevDepth);
      return true;
    }
  }

  const browserEntries = [null];
  let browserIdx = 0;
  let controller;

  const host = {
    getState: () => browserEntries[browserIdx],
    pushState: (state) => {
      // Structured-clone check: throws if any non-cloneable callback (e.g. onRetry) leaks into state
      const cloned = structuredClone(state);
      browserEntries.splice(browserIdx + 1);
      browserEntries.push(cloned);
      browserIdx = browserEntries.length - 1;
    },
    replaceState: (state) => {
      browserEntries[browserIdx] = structuredClone(state);
    },
    back: () => {
      assert.ok(browserIdx > 0, 'history.back() must not underflow');
      browserIdx -= 1;
      controller.handlePopState(browserEntries[browserIdx]);
    },
    go: (delta) => {
      const next = browserIdx + delta;
      assert.ok(next >= 0 && next < browserEntries.length, `history.go(${delta}) out of bounds`);
      browserIdx = next;
      controller.handlePopState(browserEntries[browserIdx]);
    },
  };

  const nav = new SimulatedNav();
  controller = historySyncMod.createMobileHistorySync(nav, host);
  nav.onPushHistory = (meta) => controller.handlePush(meta);
  nav.onReplaceHistory = (meta) => controller.handleReplace(meta);
  nav.onPopHistory = (count, nextMeta) => controller.handlePop(count, nextMeta);
  controller.init();

  // Closed loop: home root -> 切换配置 -> 导入 -> 订阅链接 -> 浏览器后退 x2 -> 浏览器前进 x2 -> 应用内返回 -> 浏览器前进
  nav.openSheet({ kind: 'profile-switch' });
  assert.equal(browserIdx, 1);
  assert.equal(nav.sheet?.kind, 'profile-switch');

  nav.open('import');
  assert.equal(browserIdx, 1, 'replacing sheet with import page keeps depth 1');
  assert.equal(nav.sheet, null);
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import']);

  nav.open('import-link', { draftId: 'draft-round2-test' });
  assert.equal(browserIdx, 2);
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-link']);

  // User clicks Browser Back #1 -> import
  browserIdx -= 1;
  assert.equal(controller.handlePopState(browserEntries[browserIdx]), 'restored');
  assert.equal(nav.activeTab, 'home');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import']);
  assert.equal(nav.sheet, null);

  // User clicks Browser Back #2 -> home root
  browserIdx -= 1;
  assert.equal(controller.handlePopState(browserEntries[browserIdx]), 'restored');
  assert.equal(nav.activeTab, 'home');
  assert.deepEqual(nav.currentStack, []);
  assert.equal(nav.sheet, null);

  // User clicks Browser Forward #1 -> import (previously broken!)
  browserIdx += 1;
  assert.equal(controller.handlePopState(browserEntries[browserIdx]), 'restored');
  assert.equal(nav.activeTab, 'home');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import']);
  assert.equal(nav.sheet, null);

  // User clicks Browser Forward #2 -> import-link with preserved opaque draftId param
  browserIdx += 1;
  assert.equal(controller.handlePopState(browserEntries[browserIdx]), 'restored');
  assert.equal(nav.activeTab, 'home');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-link']);
  assert.equal(nav.currentStack[1].params?.draftId, 'draft-round2-test');

  // Programmatic in-app back consumes matching mobileNavSeq without breaking forward entry
  nav.back();
  assert.equal(browserIdx, 1);
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import']);

  // User clicks Browser Forward after programmatic back -> import-link restored again
  browserIdx += 1;
  assert.equal(controller.handlePopState(browserEntries[browserIdx]), 'restored');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-link']);

  // Error sheet with non-cloneable onRetry callback must serialize cleanly without DataCloneError
  nav.openSheet({
    kind: 'error',
    title: '导入失败',
    message: '网络异常',
    onRetry: () => Promise.resolve(),
  });
  assert.equal(browserIdx, 3);
  assert.equal(browserEntries[3].sheet?.kind, 'error');
  assert.equal('onRetry' in browserEntries[3].sheet, false);

  // Multi-step programmatic pop via selectTab(resetStack: true) -> settings root at index 0
  nav.selectTab('settings', { resetStack: true });
  assert.equal(browserIdx, 0);
  assert.equal(nav.activeTab, 'settings');
  assert.deepEqual(nav.currentStack, []);
  assert.equal(nav.sheet, null);
  assert.equal(browserEntries[0].tab, 'settings');

  // ── 5. A-12: LeakCheckView & leak-check.ts honest disconnected system network path + sampledWhileConnected snapshot ──
  const leakCheckSrc = readFileSync('src/lib/features/mobile-v2/leak-check.ts', 'utf8');
  const leakViewSrc = readFileSync('src/lib/components/mobile-v2/settings/LeakCheckView.svelte', 'utf8');
  const leakCheckMod = await import('../src/lib/features/mobile-v2/leak-check.ts');

  assert.doesNotMatch(leakCheckSrc, /本机直连/, 'leak-check.ts must never claim 本机直连');
  assert.doesNotMatch(leakViewSrc, /本机直连/, 'LeakCheckView.svelte must never claim 本机直连');
  assert.match(leakCheckSrc, /应用代理未连接；结果反映当前系统网络路径/);
  assert.match(leakViewSrc, /应用代理未连接；结果反映当前系统网络路径/);

  // Verify snapshot fields exist and LeakCheckView never relabels old samples from live mobileApp.isConnected
  assert.doesNotMatch(leakViewSrc, /const isDisconnectedLiveProxy\b/);
  assert.match(leakViewSrc, /interface ExitIpProbeSample \{[\s\S]*?sampledWhileConnected: boolean;/);
  assert.match(leakViewSrc, /interface WebRtcProbeSample \{[\s\S]*?sampledWhileConnected: boolean;/);
  assert.match(leakViewSrc, /const ipSampledWhileDisconnected = \$derived\([\s\S]*?!ipProbeResult\.sampledWhileConnected/);
  assert.match(leakViewSrc, /isProxyConnected:\s*webrtcSample\?\.sampledWhileConnected \?\? false/);

  // Pure leak-check summary preserves sampledWhileConnected snapshot independently
  const sampleCand = leakCheckMod.parseIceCandidateLine(
    'candidate:3 1 udp 1686052607 198.51.100.99 54323 typ srflx raddr 0.0.0.0 rport 0',
  );
  const disconnectedSummary = leakCheckMod.summarizeWebRtcCandidates([sampleCand], '198.51.100.99', {
    isProxyConnected: false,
  });
  const connectedSummary = leakCheckMod.summarizeWebRtcCandidates([sampleCand], '198.51.100.99', {
    isProxyConnected: true,
    captureVerified: true,
  });
  assert.equal(disconnectedSummary.sampledWhileConnected, false);
  assert.equal(connectedSummary.sampledWhileConnected, true);
  assert.equal(connectedSummary.captureVerified, true);
  assert.match(disconnectedSummary.detail, /应用代理未连接；结果反映当前系统网络路径/);
  assert.equal(connectedSummary.tone, 'ok');

  // ── 6. 5-theme zero dark:, zero <style>, zero backdrop-blur, zero font-bold, zero raw controls across all touched components ──
  for (const [name, src] of [
    ['QrScanSheet', qrSheetSrc],
    ['ImportHubView', importHubSrc],
    ['ImportQrView', importQrSrc],
    ['ImportLinkView', importLinkSrc],
    ['ImportClipboardView', importClipSrc],
    ['LeakCheckView', leakViewSrc],
  ]) {
    assert.doesNotMatch(src, /(?:^|[\s"'`])dark:/m, `${name} must never use Tailwind dark:`);
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /(?:^|[\s"'`])font-bold\b/m, `${name} must not use unscoped font-bold`);
    assert.doesNotMatch(src, /<(?:input|select|textarea)\b/, `${name} must not use raw form elements`);
  }
});

test('Round-3 Final Polish (5 Boundary Fixes): QR-2 busy reset, QR-3 file input gating, A-10(a) async back queue, A-10(b) in-memory import draft, and A-12 capture-verified leak check', async () => {
  // ── 1. QR-2: Separated sheetSessionId / cameraSessionId & guaranteed busy reset across camera retry ──
  const qrSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/QrScanSheet.svelte', 'utf8');
  assert.doesNotMatch(qrSheetSrc, /\bscanSessionId\b/, 'QrScanSheet must split scanSessionId into sheetSessionId and cameraSessionId');
  assert.match(qrSheetSrc, /let sheetSessionId = 0;/);
  assert.match(qrSheetSrc, /let cameraSessionId = 0;/);
  assert.match(qrSheetSrc, /let galleryTaskId = 0;/);
  assert.match(qrSheetSrc, /let nativeTaskId = 0;/);

  // stopCameraResources must ONLY bump cameraSessionId (never sheetSessionId/galleryTaskId/nativeTaskId)
  const stopCamStart = qrSheetSrc.indexOf('function stopCameraResources(');
  const stopCamEnd = qrSheetSrc.indexOf('function invalidateSheetSession(', stopCamStart);
  assert.ok(stopCamStart > 0 && stopCamEnd > stopCamStart);
  const stopCamBody = qrSheetSrc.slice(stopCamStart, stopCamEnd);
  assert.match(stopCamBody, /cameraSessionId \+= 1;/);
  assert.doesNotMatch(stopCamBody, /sheetSessionId|galleryTaskId|nativeTaskId/);

  // Camera retry button calls startCameraScan() which only bumps cameraSessionId; gallery/native finally checks taskId
  assert.match(qrSheetSrc, /function invalidateSheetSession\(\) \{[\s\S]*?sheetSessionId \+= 1;[\s\S]*?galleryTaskId \+= 1;[\s\S]*?nativeTaskId \+= 1;[\s\S]*?decodingImage = false;[\s\S]*?nativeScanning = false;/);
  assert.match(qrSheetSrc, /finally\s*\{\s*if \(taskId === galleryTaskId\)\s*\{\s*decodingImage = false;\s*\}/);
  assert.match(qrSheetSrc, /finally\s*\{\s*if \(taskId === nativeTaskId\)\s*\{\s*nativeScanning = false;\s*\}/);

  // ── 2. QR-3 / B-01: <Input type="file"> must live strictly inside {#if canUseGalleryDecode} ──
  const galleryBlockStart = qrSheetSrc.indexOf('{#if canUseGalleryDecode}');
  const galleryBlockEnd = qrSheetSrc.indexOf('{/if}', galleryBlockStart);
  assert.ok(galleryBlockStart > 0 && galleryBlockEnd > galleryBlockStart);
  const beforeGalleryBlock = qrSheetSrc.slice(0, galleryBlockStart);
  const insideGalleryBlock = qrSheetSrc.slice(galleryBlockStart, galleryBlockEnd);
  assert.doesNotMatch(beforeGalleryBlock, /type="file"/, 'File input must NOT exist outside {#if canUseGalleryDecode}');
  assert.match(insideGalleryBlock, /<Input[\s\S]*?type="file"[\s\S]*?accept="image\/\*"/);
  assert.match(insideGalleryBlock, /从相册识别二维码/);

  // ── 3. A-10(a): Async programmatic back queues subsequent push/replace/pop so late popstate never overwrites new page ──
  const historySyncMod = await import('../src/lib/features/mobile-v2/history-sync.ts');

  class AsyncSimulatedNav {
    activeTab = 'home';
    stacks = { home: [], nodes: [], connections: [], settings: [] };
    sheet = null;
    seq = 0;
    historySeq = 0;
    onPushHistory = null;
    onReplaceHistory = null;
    onPopHistory = null;

    get currentStack() { return this.stacks[this.activeTab]; }
    get isAtRoot() { return this.stacks[this.activeTab].length === 0; }
    get currentDepth() { return this.stacks[this.activeTab].length + (this.sheet !== null ? 1 : 0); }

    buildHistoryMeta(advanceSeq = true) {
      const stack = this.stacks[this.activeTab].map((r) => historySyncMod.cloneRouteSnapshot(r));
      const sheet = historySyncMod.cloneSheetSnapshot(this.sheet);
      return {
        mobileNavSeq: advanceSeq ? ++this.historySeq : this.historySeq,
        kind: sheet !== null ? 'sheet' : stack.length > 0 ? 'page' : 'root',
        depth: stack.length + (sheet !== null ? 1 : 0),
        tab: this.activeTab,
        stack,
        sheet,
        page: stack.at(-1)?.page,
        sheetKind: sheet?.kind,
      };
    }

    restoreFromHistorySnapshot(snapshot) {
      this.activeTab = snapshot.tab;
      this.stacks[snapshot.tab] = snapshot.stack.map((item) => ({
        key: ++this.seq,
        page: item.page,
        ...(item.params ? { params: { ...item.params } } : {}),
      }));
      this.sheet = historySyncMod.cloneSheetSnapshot(snapshot.sheet);
      if (snapshot.mobileNavSeq > this.historySeq) {
        this.historySeq = snapshot.mobileNavSeq;
      }
    }

    syncHistory(prevDepth) {
      const nextDepth = this.currentDepth;
      const meta = this.buildHistoryMeta(true);
      if (nextDepth > prevDepth) {
        this.onPushHistory?.(meta);
        return;
      }
      if (nextDepth < prevDepth) {
        this.onPopHistory?.(prevDepth - nextDepth, meta);
        return;
      }
      this.onReplaceHistory?.(meta);
    }

    open(page, params) {
      const prevDepth = this.currentDepth;
      this.sheet = null;
      this.stacks[this.activeTab] = [...this.stacks[this.activeTab], { key: ++this.seq, page, params }];
      this.syncHistory(prevDepth);
    }

    replace(page, params) {
      const prevDepth = this.currentDepth;
      const list = this.stacks[this.activeTab];
      const next = { key: ++this.seq, page, params };
      this.stacks[this.activeTab] = list.length > 0 ? [...list.slice(0, -1), next] : [next];
      this.syncHistory(prevDepth);
    }

    back(options) {
      const prevDepth = this.currentDepth;
      const list = this.stacks[this.activeTab];
      if (list.length === 0) return false;
      this.stacks[this.activeTab] = list.slice(0, -1);
      if (!options?.fromPopState) this.syncHistory(prevDepth);
      return true;
    }
  }

  const asyncEntries = [null];
  let asyncIdx = 0;
  const deferredPopStates = [];
  let asyncController;

  const asyncHost = {
    getState: () => asyncEntries[asyncIdx],
    pushState: (state) => {
      const cloned = structuredClone(state);
      asyncEntries.splice(asyncIdx + 1);
      asyncEntries.push(cloned);
      asyncIdx = asyncEntries.length - 1;
    },
    replaceState: (state) => {
      asyncEntries[asyncIdx] = structuredClone(state);
    },
    back: () => {
      assert.ok(asyncIdx > 0);
      asyncIdx -= 1;
      const stateAtTarget = asyncEntries[asyncIdx];
      deferredPopStates.push(() => asyncController.handlePopState(stateAtTarget));
    },
    go: (delta) => {
      const next = asyncIdx + delta;
      assert.ok(next >= 0 && next < asyncEntries.length);
      asyncIdx = next;
      const stateAtTarget = asyncEntries[asyncIdx];
      deferredPopStates.push(() => asyncController.handlePopState(stateAtTarget));
    },
  };

  const asyncNav = new AsyncSimulatedNav();
  asyncController = historySyncMod.createMobileHistorySync(asyncNav, asyncHost, {
    programmaticPopTimeoutMs: 500,
  });
  asyncNav.onPushHistory = (meta) => asyncController.handlePush(meta);
  asyncNav.onReplaceHistory = (meta) => asyncController.handleReplace(meta);
  asyncNav.onPopHistory = (count, nextMeta) => asyncController.handlePop(count, nextMeta);
  asyncController.init();

  // Navigate: home -> import -> import-link
  asyncNav.open('import');
  asyncNav.open('import-link');
  assert.equal(asyncIdx, 2);
  assert.deepEqual(asyncNav.currentStack.map((r) => r.page), ['import', 'import-link']);

  // Trigger in-app Back from import-link (async history.back() has NOT fired popstate yet)
  asyncNav.back();
  assert.equal(deferredPopStates.length, 1);
  assert.equal(asyncController.getPendingPopCount(), 1);
  assert.deepEqual(asyncNav.currentStack.map((r) => r.page), ['import']);

  // Immediately open import-file BEFORE the delayed popstate arrives
  asyncNav.open('import-file');
  assert.equal(asyncController.getPendingPopCount(), 1);
  assert.equal(asyncController.getQueuedOpCount(), 1);
  assert.deepEqual(asyncNav.currentStack.map((r) => r.page), ['import', 'import-file']);
  // Browser history must NOT have been pushed out of order yet
  assert.equal(asyncIdx, 1);

  // Now the delayed popstate from the earlier back() arrives
  const popOutcome = deferredPopStates.shift()();
  assert.equal(popOutcome, 'programmatic');
  assert.equal(asyncController.getPendingPopCount(), 0);
  assert.equal(asyncController.getQueuedOpCount(), 0);
  // Critical assertion: late popstate MUST NOT overwrite import-file back to import!
  assert.deepEqual(asyncNav.currentStack.map((r) => r.page), ['import', 'import-file']);
  assert.equal(asyncIdx, 2);
  assert.equal(asyncEntries[2]?.mobileNavPage, 'import-file');
  assert.equal(asyncEntries[1]?.mobileNavPage, 'import');

  // Verify subsequent Browser Back -> import, Browser Forward -> import-file work cleanly
  asyncIdx -= 1;
  assert.equal(asyncController.handlePopState(asyncEntries[asyncIdx]), 'restored');
  assert.deepEqual(asyncNav.currentStack.map((r) => r.page), ['import']);
  asyncIdx += 1;
  assert.equal(asyncController.handlePopState(asyncEntries[asyncIdx]), 'restored');
  assert.deepEqual(asyncNav.currentStack.map((r) => r.page), ['import', 'import-file']);
  asyncController.dispose();

  // Fallback timeout test: if a non-browser host never fires popstate, queued push still flushes cleanly
  const silentEntries = [null];
  let silentIdx = 0;
  const silentNav = new AsyncSimulatedNav();
  const silentHost = {
    getState: () => silentEntries[silentIdx],
    pushState: (state) => {
      silentEntries.splice(silentIdx + 1);
      silentEntries.push(structuredClone(state));
      silentIdx = silentEntries.length - 1;
    },
    replaceState: (state) => {
      silentEntries[silentIdx] = structuredClone(state);
    },
    back: () => {
      silentIdx = Math.max(0, silentIdx - 1);
      // Intentionally never fires popstate
    },
    go: (delta) => {
      silentIdx = Math.max(0, Math.min(silentEntries.length - 1, silentIdx + delta));
    },
  };
  const silentController = historySyncMod.createMobileHistorySync(silentNav, silentHost, {
    programmaticPopTimeoutMs: 25,
  });
  silentNav.onPushHistory = (meta) => silentController.handlePush(meta);
  silentNav.onReplaceHistory = (meta) => silentController.handleReplace(meta);
  silentNav.onPopHistory = (count, nextMeta) => silentController.handlePop(count, nextMeta);
  silentController.init();
  silentNav.open('import');
  silentNav.open('import-link');
  silentNav.back();
  silentNav.open('import-file');
  assert.equal(silentController.getPendingPopCount(), 1);
  assert.equal(silentController.getQueuedOpCount(), 1);
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.equal(silentController.getPendingPopCount(), 0);
  assert.equal(silentController.getQueuedOpCount(), 0);
  assert.equal(silentEntries[silentIdx]?.mobileNavPage, 'import-file');
  silentController.dispose();

  // ── 4. A-10(b): Raw QR fallback text stays in memory (draftId only in params & history.state; source stripped) ──
  const importDraftMod = await import('../src/lib/features/mobile-v2/import-draft.ts');
  importDraftMod.clearPendingImportDrafts();
  const secretQrText = 'https://user:super-secret-token@sub.example.com/feed?key=xyz123';
  const draftId = importDraftMod.setPendingImportDraft(secretQrText);
  assert.ok(draftId && typeof draftId === 'string');
  assert.equal(draftId.includes('super-secret-token'), false);
  assert.equal(draftId.includes('sub.example.com'), false);
  assert.equal(importDraftMod.takePendingImportDraft(draftId), secretQrText);
  assert.equal(importDraftMod.takePendingImportDraft(draftId), null, 'draft must be consumed once');
  assert.equal(importDraftMod.takePendingImportDraft('nonexistent'), null);

  // history-sync explicitly strips `source` from route params AND existing history state
  const sanitizedRoute = historySyncMod.cloneRouteSnapshot({
    page: 'import-link',
    params: { draftId: 'draft-42', source: secretQrText },
  });
  assert.deepEqual(sanitizedRoute, { page: 'import-link', params: { draftId: 'draft-42' } });
  const sanitizedPayload = historySyncMod.buildHistoryStatePayload(
    { source: secretQrText, customMarker: 'keep' },
    {
      mobileNavSeq: 7,
      kind: 'page',
      depth: 1,
      tab: 'home',
      stack: [{ page: 'import-link', params: { draftId: 'draft-42', source: secretQrText } }],
      sheet: null,
    },
  );
  const serializedPayload = JSON.stringify(sanitizedPayload);
  assert.equal(serializedPayload.includes('super-secret-token'), false);
  assert.equal('source' in sanitizedPayload, false);
  assert.equal(sanitizedPayload.stack[0].params?.draftId, 'draft-42');
  assert.equal('source' in (sanitizedPayload.stack[0].params ?? {}), false);

  const importHubSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportHubView.svelte', 'utf8');
  const importQrSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportQrView.svelte', 'utf8');
  const importLinkSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  assert.match(importHubSrc, /setPendingImportDraft\(trimmed\)/);
  assert.match(importHubSrc, /mobileNav\.open\('import-link', \{ draftId \}\)/);
  assert.doesNotMatch(importHubSrc, /mobileNav\.open\('import-link', \{ source:/);
  assert.match(importQrSrc, /setPendingImportDraft\(trimmed\)/);
  assert.match(importQrSrc, /mobileNav\.replace\('import-link', \{ draftId \}\)/);
  assert.doesNotMatch(importQrSrc, /mobileNav\.replace\('import-link', \{ source:/);
  assert.match(importLinkSrc, /takePendingImportDraft\(mobileNav\.currentRoute\?\.params\?\.draftId\)/);
  assert.doesNotMatch(importLinkSrc, /params\?\.source/);
  assert.match(shellSrc, /historySync\.dispose\(\)/);
  assert.match(shellSrc, /clearPendingImportDrafts\(\)/);

  // ── 5. A-12: Runtime snapshot, mid-probe invalidation, and unverified-capture honesty ──
  const leakCheckMod = await import('../src/lib/features/mobile-v2/leak-check.ts');
  const leakViewSrc = readFileSync('src/lib/components/mobile-v2/settings/LeakCheckView.svelte', 'utf8');

  const verifiedCtx = leakCheckMod.buildProxyProbeRuntimeContext({
    isLiveBackend: true,
    isConnected: true,
    proxyMode: 'rule',
    tunActiveConfirmed: true,
    tunEnabled: true,
    systemProxyEnabled: false,
    processPid: 4242,
    startedAtUnixMs: 1700000000000,
    networkGeneration: 3,
    activeProfileId: 'prof-1',
  });
  assert.equal(verifiedCtx.startedConnected, true);
  assert.equal(verifiedCtx.captureVerified, true);

  // Connected with system proxy only (TUN NOT confirmed active) MUST NOT be captureVerified
  const unverifiedSysProxyCtx = leakCheckMod.buildProxyProbeRuntimeContext({
    isLiveBackend: true,
    isConnected: true,
    proxyMode: 'rule',
    tunActiveConfirmed: false,
    tunEnabled: false,
    systemProxyEnabled: true,
    processPid: 4242,
    startedAtUnixMs: 1700000000000,
    networkGeneration: 3,
    activeProfileId: 'prof-1',
  });
  assert.equal(unverifiedSysProxyCtx.startedConnected, true);
  assert.equal(unverifiedSysProxyCtx.captureVerified, false);
  assert.equal(leakCheckMod.isProxyProbeRuntimeConsistent(verifiedCtx, unverifiedSysProxyCtx), false);

  // Direct mode MUST NOT be captureVerified even when TUN is active
  const directModeCtx = leakCheckMod.buildProxyProbeRuntimeContext({
    isLiveBackend: true,
    isConnected: true,
    proxyMode: 'direct',
    tunActiveConfirmed: true,
    tunEnabled: true,
    systemProxyEnabled: false,
  });
  assert.equal(directModeCtx.captureVerified, false);

  // Disconnecting mid-probe invalidates runtime consistency
  const disconnectedCtx = leakCheckMod.buildProxyProbeRuntimeContext({
    isLiveBackend: true,
    isConnected: false,
    proxyMode: 'rule',
    tunActiveConfirmed: false,
    tunEnabled: true,
    systemProxyEnabled: false,
    processPid: null,
    startedAtUnixMs: null,
    networkGeneration: 3,
    activeProfileId: 'prof-1',
  });
  assert.equal(leakCheckMod.isProxyProbeRuntimeConsistent(verifiedCtx, disconnectedCtx), false);

  // Unverified capture with identical HTTP & STUN public IPs MUST NOT claim green pass / 与代理出口一致 / 未发现绕过
  const pubCand = leakCheckMod.parseIceCandidateLine(
    'candidate:3 1 udp 1686052607 198.51.100.99 54323 typ srflx raddr 0.0.0.0 rport 0',
  );
  const unverifiedSameIp = leakCheckMod.summarizeWebRtcCandidates([pubCand], '198.51.100.99', {
    isProxyConnected: true,
    captureVerified: false,
  });
  assert.notEqual(unverifiedSameIp.tone, 'ok');
  assert.equal(unverifiedSameIp.captureVerified, false);
  assert.equal(unverifiedSameIp.headline, '系统网络路径出口对比（未确认由应用代理接管）');
  assert.doesNotMatch(unverifiedSameIp.headline, /与代理出口一致|未发现绕过/);
  assert.doesNotMatch(unverifiedSameIp.detail, /与代理出口一致|未发现绕过/);

  // Fail-closed default when captureVerified option is omitted
  const omittedCaptureFlag = leakCheckMod.summarizeWebRtcCandidates([pubCand], '198.51.100.99', {
    isProxyConnected: true,
  });
  assert.notEqual(omittedCaptureFlag.tone, 'ok');
  assert.equal(omittedCaptureFlag.captureVerified, false);
  assert.equal(omittedCaptureFlag.headline, '系统网络路径出口对比（未确认由应用代理接管）');

  // Mid-probe state change invalidates the round cleanly
  const invalidatedSummary = leakCheckMod.summarizeWebRtcCandidates([pubCand], '198.51.100.99', {
    isProxyConnected: true,
    captureVerified: true,
    invalidatedByStateChange: true,
  });
  assert.equal(invalidatedSummary.tone, 'warn');
  assert.equal(invalidatedSummary.invalidatedByStateChange, true);
  assert.equal(invalidatedSummary.headline, '探测期间连接状态已变化，请重新检测');
  assert.doesNotMatch(invalidatedSummary.headline, /与代理出口一致|未发现绕过/);

  // LeakCheckView source contracts: snapshot before probe, consistency check on finish, never relabel with post-await mobileApp.isConnected
  assert.match(leakViewSrc, /const startedContext = captureProxyRuntimeContext\(\);/);
  assert.match(leakViewSrc, /isProxyProbeRuntimeConsistent\(startedContext, finishedContext\)/);
  assert.match(leakViewSrc, /markProxyRunInvalidated\(seq\)/);
  assert.match(leakViewSrc, /探测期间连接状态已变化，请重新检测/);
  assert.match(leakViewSrc, /系统网络路径公网 IP（未确认由应用代理接管）/);
  assert.doesNotMatch(leakViewSrc, /const sampledWhileConnected = mobileApp\.isConnected;/);
});

test('Round-4 Final Closure (2 Edge Fixes): A-10(a) late popstate after timeout ignored without rollback & A-12 latched A->B->A runtime invalidation', async () => {
  // ── 1. A-10(a): Back -> queued open('import-file') -> timeout commits import-file -> late old import popstate is ignored; subsequent physical Back still works ──
  const historySyncMod = await import('../src/lib/features/mobile-v2/history-sync.ts');

  class Round4SimulatedNav {
    activeTab = 'home';
    stacks = { home: [], nodes: [], connections: [], settings: [] };
    sheet = null;
    seq = 0;
    historySeq = 0;
    onPushHistory = null;
    onReplaceHistory = null;
    onPopHistory = null;

    get currentStack() { return this.stacks[this.activeTab]; }
    get isAtRoot() { return this.stacks[this.activeTab].length === 0; }
    get currentDepth() { return this.stacks[this.activeTab].length + (this.sheet !== null ? 1 : 0); }

    buildHistoryMeta(advanceSeq = true) {
      const stack = this.stacks[this.activeTab].map((r) => historySyncMod.cloneRouteSnapshot(r));
      const sheet = historySyncMod.cloneSheetSnapshot(this.sheet);
      return {
        mobileNavSeq: advanceSeq ? ++this.historySeq : this.historySeq,
        kind: sheet !== null ? 'sheet' : stack.length > 0 ? 'page' : 'root',
        depth: stack.length + (sheet !== null ? 1 : 0),
        tab: this.activeTab,
        stack,
        sheet,
        page: stack.at(-1)?.page,
        sheetKind: sheet?.kind,
      };
    }

    restoreFromHistorySnapshot(snapshot) {
      this.activeTab = snapshot.tab;
      this.stacks[snapshot.tab] = snapshot.stack.map((item) => ({
        key: ++this.seq,
        page: item.page,
        ...(item.params ? { params: { ...item.params } } : {}),
      }));
      this.sheet = historySyncMod.cloneSheetSnapshot(snapshot.sheet);
      if (snapshot.mobileNavSeq > this.historySeq) {
        this.historySeq = snapshot.mobileNavSeq;
      }
    }

    syncHistory(prevDepth, includeNextMeta = true) {
      const nextDepth = this.currentDepth;
      const meta = this.buildHistoryMeta(true);
      if (nextDepth > prevDepth) {
        this.onPushHistory?.(meta);
        return;
      }
      if (nextDepth < prevDepth) {
        this.onPopHistory?.(prevDepth - nextDepth, includeNextMeta ? meta : undefined);
        return;
      }
      this.onReplaceHistory?.(meta);
    }

    open(page, params) {
      const prevDepth = this.currentDepth;
      this.sheet = null;
      this.stacks[this.activeTab] = [...this.stacks[this.activeTab], { key: ++this.seq, page, params }];
      this.syncHistory(prevDepth);
    }

    back(options) {
      const prevDepth = this.currentDepth;
      const list = this.stacks[this.activeTab];
      if (list.length === 0) return false;
      this.stacks[this.activeTab] = list.slice(0, -1);
      if (!options?.fromPopState) this.syncHistory(prevDepth, options?.includeNextMeta ?? true);
      return true;
    }
  }

  const entries = [null];
  let idx = 0;
  const deferredPopStates = [];
  let controller;

  const host = {
    getState: () => entries[idx],
    pushState: (state) => {
      entries.splice(idx + 1);
      entries.push(structuredClone(state));
      idx = entries.length - 1;
    },
    replaceState: (state) => {
      entries[idx] = structuredClone(state);
    },
    back: () => {
      assert.ok(idx > 0);
      idx -= 1;
      const staleSnapshotAtPopTime = structuredClone(entries[idx]);
      deferredPopStates.push(() => controller.handlePopState(staleSnapshotAtPopTime));
    },
    go: (delta) => {
      const next = idx + delta;
      assert.ok(next >= 0 && next < entries.length);
      idx = next;
      const staleSnapshotAtPopTime = structuredClone(entries[idx]);
      deferredPopStates.push(() => controller.handlePopState(staleSnapshotAtPopTime));
    },
  };

  const nav = new Round4SimulatedNav();
  controller = historySyncMod.createMobileHistorySync(nav, host, {
    programmaticPopTimeoutMs: 25,
  });
  nav.onPushHistory = (meta) => controller.handlePush(meta);
  nav.onReplaceHistory = (meta) => controller.handleReplace(meta);
  nav.onPopHistory = (count, nextMeta) => controller.handlePop(count, nextMeta);
  controller.init();

  // Navigate: home -> import (S1) -> import-link
  nav.open('import');
  const importSeqS1 = entries[idx]?.mobileNavSeq;
  nav.open('import-link');
  assert.equal(idx, 2);

  // Programmatic Back (expects import/S1), then immediately queue open('import-file') (S2)
  nav.back();
  nav.open('import-file');
  assert.equal(deferredPopStates.length, 1);
  assert.equal(controller.getPendingPopCount(), 1);
  assert.equal(controller.getQueuedOpCount(), 1);

  // Wait for programmaticPopTimeoutMs so queued import-file (S2) is committed
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.equal(controller.getPendingPopCount(), 0);
  assert.equal(controller.getQueuedOpCount(), 0);
  assert.equal(controller.getTimedOutPopCount(), 1);
  assert.equal(idx, 2);
  assert.equal(entries[idx]?.mobileNavPage, 'import-file');
  const importFileSeqS2 = entries[idx]?.mobileNavSeq;
  assert.ok(importFileSeqS2 > importSeqS1);
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-file']);

  // Late stale popstate carrying old import/S1 arrives AFTER timeout committed import-file/S2
  const lateOutcome = deferredPopStates.shift()();
  assert.equal(lateOutcome, 'ignored', 'late stale popstate after timeout must be ignored');
  assert.equal(controller.getTimedOutPopCount(), 0);
  // Critical: UI and browser history must both stay on import-file (never rolled back to import)
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-file']);
  assert.equal(idx, 2);
  assert.equal(entries[idx]?.mobileNavPage, 'import-file');
  assert.equal(entries[idx]?.mobileNavSeq, importFileSeqS2);

  // Subsequent genuine physical user Back still restores import cleanly, and Forward restores import-file
  idx -= 1;
  assert.equal(controller.handlePopState(entries[idx]), 'restored');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import']);
  idx += 1;
  assert.equal(controller.handlePopState(entries[idx]), 'restored');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-file']);
  controller.dispose();

  // Also verify: if late popstate NEVER arrives (even without replaceMeta so entry 1 still holds S1),
  // a subsequent genuine physical user Back (host.getState() actually moves to S1) still restores import.
  const noLateEntries = [null];
  let noLateIdx = 0;
  const noLateNav = new Round4SimulatedNav();
  const noLateHost = {
    getState: () => noLateEntries[noLateIdx],
    pushState: (state) => {
      noLateEntries.splice(noLateIdx + 1);
      noLateEntries.push(structuredClone(state));
      noLateIdx = noLateEntries.length - 1;
    },
    replaceState: (state) => {
      noLateEntries[noLateIdx] = structuredClone(state);
    },
    back: () => {
      noLateIdx = Math.max(0, noLateIdx - 1);
      // Never delivers popstate
    },
    go: (delta) => {
      noLateIdx = Math.max(0, Math.min(noLateEntries.length - 1, noLateIdx + delta));
    },
  };
  const noLateController = historySyncMod.createMobileHistorySync(noLateNav, noLateHost, {
    programmaticPopTimeoutMs: 25,
  });
  noLateNav.onPushHistory = (meta) => noLateController.handlePush(meta);
  noLateNav.onReplaceHistory = (meta) => noLateController.handleReplace(meta);
  noLateNav.onPopHistory = (count, nextMeta) => noLateController.handlePop(count, nextMeta);
  noLateController.init();
  noLateNav.open('import');
  noLateNav.open('import-link');
  noLateNav.back({ includeNextMeta: false });
  noLateNav.open('import-file');
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.equal(noLateController.getTimedOutPopCount(), 1);
  assert.equal(noLateEntries[noLateIdx]?.mobileNavPage, 'import-file');
  // Genuine user physical Back moves browser history back to entry 1 (same S1 seq)
  noLateIdx -= 1;
  assert.equal(noLateController.handlePopState(noLateEntries[noLateIdx]), 'restored');
  assert.deepEqual(noLateNav.currentStack.map((r) => r.page), ['import']);
  assert.equal(noLateController.getTimedOutPopCount(), 0);
  noLateController.dispose();

  // ── 2. A-12: Real-time reactive subscription in LeakCheckView latches first drift (A -> B -> A) and cancels WebRTC immediately ──
  const leakCheckMod = await import('../src/lib/features/mobile-v2/leak-check.ts');
  const leakViewSrc = readFileSync('src/lib/components/mobile-v2/settings/LeakCheckView.svelte', 'utf8');

  // Verify LeakCheckView reactive $effect, latch state, immediate WebRTC cancellation, and reset-only-on-new-run
  assert.match(leakViewSrc, /import \{ onDestroy, onMount, untrack \} from 'svelte';/);
  assert.match(leakViewSrc, /let activeProxyRunContext = \$state(?:\.raw)?<ProxyProbeRuntimeContext \| null>\(null\);/);
  assert.match(leakViewSrc, /const exitIpLoading = \$derived\(ipProbePhase === 'running'\);/);
  assert.match(leakViewSrc, /const webRtcLoading = \$derived\(webrtcPhase === 'running'\);/);
  assert.match(
    leakViewSrc,
    /\$effect\(\(\) => \{[\s\S]*?const runSeq = activeProxyRunSeq;[\s\S]*?const startedContext = activeProxyRunContext;[\s\S]*?if \(runSeq <= 0 \|\| !startedContext \|\| !\(exitIpLoading \|\| webRtcLoading\)\)[\s\S]*?const currentContext = captureProxyRuntimeContext\(\);[\s\S]*?if \(!isProxyProbeRuntimeConsistent\(startedContext, currentContext\)\) \{[\s\S]*?untrack\(\(\) => \{[\s\S]*?invalidatedProxyRunSeq = runSeq;[\s\S]*?markProxyRunInvalidated\(runSeq\);[\s\S]*?cancelActiveWebRtcProbe\(\);[\s\S]*?\}\);/,
  );
  // invalidatedProxyRunSeq is only reset to null inside runProxyProbes() when starting a new round
  const resetMatches = leakViewSrc.match(/invalidatedProxyRunSeq\s*=\s*null;/g) ?? [];
  assert.equal(resetMatches.length, 1, 'invalidatedProxyRunSeq must only reset to null when starting a brand new proxy probe run');
  assert.match(
    leakViewSrc,
    /async function runProxyProbes\(\) \{[\s\S]*?activeProxyRunSeq = seq;[\s\S]*?activeProxyRunContext = startedContext;[\s\S]*?invalidatedProxyRunSeq = null;/,
  );
  // 5-theme / zero dark: guard
  assert.doesNotMatch(leakViewSrc, /(?:^|[\s"'`])dark:/m);

  // Behavioral A -> B -> A round-trip regression: mid-probe drift latches invalidation irreversibly even when end snapshot equals start snapshot
  const stateA = {
    isLiveBackend: true,
    isConnected: true,
    proxyMode: 'rule',
    tunActiveConfirmed: true,
    tunEnabled: true,
    systemProxyEnabled: false,
    processPid: 4242,
    startedAtUnixMs: 1700000000000,
    networkGeneration: 3,
    activeProfileId: 'prof-1',
  };
  const stateB = {
    ...stateA,
    proxyMode: 'direct',
  };

  let currentRuntime = stateA;
  let simActiveRunSeq = 0;
  let simActiveRunContext = null;
  let simInvalidatedRunSeq = null;
  let simExitIpLoading = false;
  let simWebRtcLoading = false;
  let simIpPhase = 'idle';
  let simWebRtcPhase = 'idle';
  let webRtcClosedCount = 0;

  const observeReactiveEffect = () => {
    const runSeq = simActiveRunSeq;
    const startedContext = simActiveRunContext;
    if (runSeq <= 0 || !startedContext || !(simExitIpLoading || simWebRtcLoading)) return;
    const currentContext = leakCheckMod.buildProxyProbeRuntimeContext(currentRuntime);
    if (simInvalidatedRunSeq === runSeq) return;
    if (!leakCheckMod.isProxyProbeRuntimeConsistent(startedContext, currentContext)) {
      simInvalidatedRunSeq = runSeq;
      simIpPhase = 'invalidated';
      simWebRtcPhase = 'invalidated';
      simExitIpLoading = false;
      simWebRtcLoading = false;
      webRtcClosedCount += 1;
    }
  };

  // Start round 1 at state A
  simActiveRunSeq = 1;
  simActiveRunContext = leakCheckMod.buildProxyProbeRuntimeContext(currentRuntime);
  simInvalidatedRunSeq = null;
  simExitIpLoading = true;
  simWebRtcLoading = true;
  simIpPhase = 'running';
  simWebRtcPhase = 'running';
  observeReactiveEffect();
  assert.equal(simInvalidatedRunSeq, null);
  assert.equal(webRtcClosedCount, 0);

  // Mid-probe transition A -> B triggers immediate latch and closes WebRTC handle
  currentRuntime = stateB;
  observeReactiveEffect();
  assert.equal(simInvalidatedRunSeq, 1, 'first drift A -> B must latch invalidatedProxyRunSeq immediately');
  assert.equal(webRtcClosedCount, 1, 'active RTCPeerConnection must be cancelled immediately on first drift');
  assert.equal(simIpPhase, 'invalidated');
  assert.equal(simWebRtcPhase, 'invalidated');

  // Mid-probe transition B -> A restores identical runtime state before async HTTP probe resolves
  currentRuntime = stateA;
  observeReactiveEffect();
  const finishedCtxAfterRoundTrip = leakCheckMod.buildProxyProbeRuntimeContext(currentRuntime);
  // Start and end snapshots look identical, proving naive start/end comparison would fail without latch!
  assert.equal(
    leakCheckMod.isProxyProbeRuntimeConsistent(simActiveRunContext, finishedCtxAfterRoundTrip),
    true,
  );
  // Latched invalidation stays sticky and prevents green pass!
  assert.equal(simInvalidatedRunSeq, 1, 'B -> A recovery must NOT clear latched invalidation');
  const pubCand = leakCheckMod.parseIceCandidateLine(
    'candidate:3 1 udp 1686052607 198.51.100.99 54323 typ srflx raddr 0.0.0.0 rport 0',
  );
  const roundTripSummary = leakCheckMod.summarizeWebRtcCandidates([pubCand], '198.51.100.99', {
    isProxyConnected: simActiveRunContext.startedConnected,
    captureVerified: simActiveRunContext.captureVerified,
    invalidatedByStateChange: simInvalidatedRunSeq === simActiveRunSeq || simWebRtcPhase === 'invalidated',
  });
  assert.notEqual(roundTripSummary.tone, 'ok', 'A -> B -> A round-trip must NEVER produce green ok verdict');
  assert.equal(roundTripSummary.tone, 'warn');
  assert.equal(roundTripSummary.invalidatedByStateChange, true);
  assert.equal(roundTripSummary.headline, '探测期间连接状态已变化，请重新检测');
  assert.doesNotMatch(roundTripSummary.headline, /与代理出口一致|未发现绕过/);
  assert.doesNotMatch(roundTripSummary.detail, /与代理出口一致|未发现绕过/);

  // Starting a brand new round (run 2) resets latch and succeeds when runtime remains stable at A
  simActiveRunSeq = 2;
  simActiveRunContext = leakCheckMod.buildProxyProbeRuntimeContext(currentRuntime);
  simInvalidatedRunSeq = null;
  simExitIpLoading = true;
  simWebRtcLoading = true;
  observeReactiveEffect();
  assert.equal(simInvalidatedRunSeq, null);
  const cleanRound2Summary = leakCheckMod.summarizeWebRtcCandidates([pubCand], '198.51.100.99', {
    isProxyConnected: simActiveRunContext.startedConnected,
    captureVerified: simActiveRunContext.captureVerified,
    invalidatedByStateChange: simInvalidatedRunSeq === simActiveRunSeq,
  });
  assert.equal(cleanRound2Summary.tone, 'ok');
});

test('Phase 1 Round 5: A-10(a) delayed host back+popstate reconciliation and A-12 same-batch Svelte A->B->A revision guard', async () => {
  // ── 1. A-10(a): Real browser async traversal where BOTH host pointer move AND popstate arrive after timeout ──
  const historySyncMod = await import('../src/lib/features/mobile-v2/history-sync.ts');

  class Round5SimulatedNav {
    activeTab = 'home';
    stacks = { home: [], nodes: [], connections: [], settings: [] };
    sheet = null;
    seq = 0;
    historySeq = 0;
    onPushHistory = null;
    onReplaceHistory = null;
    onPopHistory = null;

    get currentStack() { return this.stacks[this.activeTab]; }
    get isAtRoot() { return this.stacks[this.activeTab].length === 0; }
    get currentDepth() { return this.stacks[this.activeTab].length + (this.sheet !== null ? 1 : 0); }

    buildHistoryMeta(advanceSeq = true) {
      const stack = this.stacks[this.activeTab].map((r) => historySyncMod.cloneRouteSnapshot(r));
      const sheet = historySyncMod.cloneSheetSnapshot(this.sheet);
      return {
        mobileNavSeq: advanceSeq ? ++this.historySeq : this.historySeq,
        kind: sheet !== null ? 'sheet' : stack.length > 0 ? 'page' : 'root',
        depth: stack.length + (sheet !== null ? 1 : 0),
        tab: this.activeTab,
        stack,
        sheet,
        page: stack.at(-1)?.page,
        sheetKind: sheet?.kind,
      };
    }

    restoreFromHistorySnapshot(snapshot) {
      this.activeTab = snapshot.tab;
      this.stacks[snapshot.tab] = snapshot.stack.map((item) => ({
        key: ++this.seq,
        page: item.page,
        ...(item.params ? { params: { ...item.params } } : {}),
      }));
      this.sheet = historySyncMod.cloneSheetSnapshot(snapshot.sheet);
      if (snapshot.mobileNavSeq > this.historySeq) {
        this.historySeq = snapshot.mobileNavSeq;
      }
    }

    syncHistory(prevDepth, includeNextMeta = true) {
      const nextDepth = this.currentDepth;
      const meta = this.buildHistoryMeta(true);
      if (nextDepth > prevDepth) {
        this.onPushHistory?.(meta);
        return;
      }
      if (nextDepth < prevDepth) {
        this.onPopHistory?.(prevDepth - nextDepth, includeNextMeta ? meta : undefined);
        return;
      }
      this.onReplaceHistory?.(meta);
    }

    open(page, params) {
      const prevDepth = this.currentDepth;
      this.sheet = null;
      this.stacks[this.activeTab] = [...this.stacks[this.activeTab], { key: ++this.seq, page, params }];
      this.syncHistory(prevDepth);
    }

    back(options) {
      const prevDepth = this.currentDepth;
      const list = this.stacks[this.activeTab];
      if (list.length === 0) return false;
      this.stacks[this.activeTab] = list.slice(0, -1);
      if (!options?.fromPopState) this.syncHistory(prevDepth, options?.includeNextMeta ?? true);
      return true;
    }
  }

  // Model A: Delayed host traversal jumps browser pointer back to target entry `import` AND dispatches popstate(import)
  // AFTER programmaticPopTimeoutMs has already flushed and committed `import-file`.
  // At delivery time, host.getState() === event.state (both are `import`).
  const asyncEntries = [null];
  let asyncIdx = 0;
  const deferredHostTraversals = [];
  let controller;

  const delayedBrowserHost = {
    getState: () => asyncEntries[asyncIdx],
    pushState: (state) => {
      asyncEntries.splice(asyncIdx + 1);
      asyncEntries.push(structuredClone(state));
      asyncIdx = asyncEntries.length - 1;
    },
    replaceState: (state) => {
      asyncEntries[asyncIdx] = structuredClone(state);
    },
    back: () => {
      // Real browser async model: do NOT move asyncIdx synchronously!
      const targetIdxAtRequest = Math.max(0, asyncIdx - 1);
      deferredHostTraversals.push(() => {
        asyncIdx = targetIdxAtRequest;
        return controller.handlePopState(structuredClone(asyncEntries[asyncIdx]));
      });
    },
    go: (delta) => {
      const targetIdxAtRequest = Math.max(0, Math.min(asyncEntries.length - 1, asyncIdx + delta));
      deferredHostTraversals.push(() => {
        asyncIdx = targetIdxAtRequest;
        return controller.handlePopState(structuredClone(asyncEntries[asyncIdx]));
      });
    },
  };

  const nav = new Round5SimulatedNav();
  controller = historySyncMod.createMobileHistorySync(nav, delayedBrowserHost, {
    programmaticPopTimeoutMs: 25,
  });
  nav.onPushHistory = (meta) => controller.handlePush(meta);
  nav.onReplaceHistory = (meta) => controller.handleReplace(meta);
  nav.onPopHistory = (count, nextMeta) => controller.handlePop(count, nextMeta);
  controller.init();

  // Navigate: home -> import -> import-link
  nav.open('import');
  nav.open('import-link');
  assert.equal(asyncIdx, 2);
  assert.equal(delayedBrowserHost.getState()?.mobileNavPage, 'import-link');

  // Programmatic back() (host has NOT moved pointer yet!), then immediately open import-file
  nav.back();
  nav.open('import-file');
  assert.equal(asyncIdx, 2, 'real async browser must not move pointer synchronously on back()');
  assert.equal(deferredHostTraversals.length, 1);
  assert.equal(controller.getPendingPopCount(), 1);
  assert.equal(controller.getQueuedOpCount(), 1);

  // Wait for timeout so queued import-file is committed while browser still hasn't executed back()
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.equal(controller.getPendingPopCount(), 0);
  assert.equal(controller.getQueuedOpCount(), 0);
  assert.equal(controller.getTimedOutPopCount(), 1);
  assert.equal(delayedBrowserHost.getState()?.mobileNavPage, 'import-file');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-file']);

  // Now the delayed host back() executes: pointer moves back to `import` AND popstate(import) fires
  // (host.getState() === event.state === import!).
  const delayedOutcome = deferredHostTraversals.shift()();
  assert.equal(
    delayedOutcome,
    'ignored',
    'delayed host back() + popstate arriving after timeout commit must be ignored, not restored',
  );
  assert.equal(controller.getTimedOutPopCount(), 0);
  // Both UI AND browser history must stay reconciled on `import-file`!
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-file']);
  assert.equal(delayedBrowserHost.getState()?.mobileNavPage, 'import-file');
  assert.equal(asyncIdx, 2);
  assert.equal(asyncEntries[1]?.mobileNavPage, 'import');

  // Subsequent real user physical Back -> import, and Forward -> import-file must work cleanly!
  asyncIdx -= 1;
  assert.equal(controller.handlePopState(asyncEntries[asyncIdx]), 'restored');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import']);
  asyncIdx += 1;
  assert.equal(controller.handlePopState(asyncEntries[asyncIdx]), 'restored');
  assert.deepEqual(nav.currentStack.map((r) => r.page), ['import', 'import-file']);
  controller.dispose();

  // Model B: Delayed relative delta (-1) host traversal (moves pointer from import-file to previous entry)
  const relEntries = [null];
  let relIdx = 0;
  const relDeferred = [];
  let relController;
  const relHost = {
    getState: () => relEntries[relIdx],
    pushState: (state) => {
      relEntries.splice(relIdx + 1);
      relEntries.push(structuredClone(state));
      relIdx = relEntries.length - 1;
    },
    replaceState: (state) => {
      relEntries[relIdx] = structuredClone(state);
    },
    back: () => {
      relDeferred.push(() => {
        relIdx = Math.max(0, relIdx - 1);
        return relController.handlePopState(structuredClone(relEntries[relIdx]));
      });
    },
    go: (delta) => {
      relDeferred.push(() => {
        relIdx = Math.max(0, Math.min(relEntries.length - 1, relIdx + delta));
        return relController.handlePopState(structuredClone(relEntries[relIdx]));
      });
    },
  };
  const relNav = new Round5SimulatedNav();
  relController = historySyncMod.createMobileHistorySync(relNav, relHost, {
    programmaticPopTimeoutMs: 25,
  });
  relNav.onPushHistory = (meta) => relController.handlePush(meta);
  relNav.onReplaceHistory = (meta) => relController.handleReplace(meta);
  relNav.onPopHistory = (count, nextMeta) => relController.handlePop(count, nextMeta);
  relController.init();
  relNav.open('import');
  relNav.open('import-link');
  relNav.back({ includeNextMeta: false });
  relNav.open('import-file');
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.equal(relHost.getState()?.mobileNavPage, 'import-file');
  assert.equal(relDeferred.shift()(), 'ignored');
  assert.deepEqual(relNav.currentStack.map((r) => r.page), ['import', 'import-file']);
  assert.equal(relHost.getState()?.mobileNavPage, 'import-file');
  relController.dispose();

  // ── 2. A-12: Real Svelte 5 compiled same-batch A -> B -> A oscillation cannot evade runtimeContextRevision ──
  const { compileModule } = await import('svelte/compiler');
  const leakCheckMod = await import('../src/lib/features/mobile-v2/leak-check.ts');

  // Verify source-level wiring across state.svelte.ts, gui-state.svelte.ts, leak-check.ts, LeakCheckView.svelte
  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
  const guiStateSrc = readFileSync('src/lib/services/gui-state.svelte.ts', 'utf8');
  const leakCheckSrc = readFileSync('src/lib/features/mobile-v2/leak-check.ts', 'utf8');
  const leakViewSrc = readFileSync('src/lib/components/mobile-v2/settings/LeakCheckView.svelte', 'utf8');
  assert.match(stateSrc, /get runtimeContextRevision\(\): number/);
  assert.match(stateSrc, /subscribeRuntimeContextChange\(/);
  assert.match(stateSrc, /guiState\.subscribeRuntimeMutation\(/);
  assert.match(guiStateSrc, /subscribeRuntimeMutation\(/);
  assert.match(leakCheckSrc, /runtimeContextRevision\?: number \| null/);
  assert.match(leakCheckSrc, /started\.runtimeContextRevision === current\.runtimeContextRevision/);
  assert.match(leakViewSrc, /runtimeContextRevision = mobileApp\.runtimeContextRevision/);
  assert.match(leakViewSrc, /mobileApp\.subscribeRuntimeContextChange\(/);
  assert.doesNotMatch(leakViewSrc, /(?:^|[\s"'`])dark:/m);

  // Compile and execute a REAL Svelte 5 runes module with $state + $derived + $effect.root + flushSync
  // to verify same-batch synchronous A -> B -> A oscillation is 100% caught by both the monotonic
  // revision inside Svelte's batched $effect AND the synchronous listener!
  const svelteHarnessSource = `
    import { flushSync, untrack } from 'svelte';
    import {
      buildProxyProbeRuntimeContext,
      isProxyProbeRuntimeConsistent,
    } from '${new URL('../src/lib/features/mobile-v2/leak-check.ts', import.meta.url).href}';

    export function runSameBatchAbaHarness() {
      let _proxyMode = $state('rule');
      let _connected = $state(true);
      let _tunConfirmed = $state(true);
      let _runtimeContextRevision = $state(0);
      let lastFingerprint = '';
      const listeners = new Set();

      const fingerprint = () =>
        [_connected ? '1' : '0', _tunConfirmed ? '1' : '0', _proxyMode].join('|');
      lastFingerprint = fingerprint();

      const syncRevision = () => {
        const next = fingerprint();
        if (next === lastFingerprint) return;
        lastFingerprint = next;
        _runtimeContextRevision += 1;
        for (const fn of listeners) fn(_runtimeContextRevision);
      };

      const store = {
        get proxyMode() { return _proxyMode; },
        set proxyMode(v) { _proxyMode = v; syncRevision(); },
        get connected() { return _connected; },
        set connected(v) { _connected = v; syncRevision(); },
        get runtimeContextRevision() { return _runtimeContextRevision; },
        subscribe(fn) {
          listeners.add(fn);
          return () => listeners.delete(fn);
        },
      };

      const capture = () => buildProxyProbeRuntimeContext({
        isLiveBackend: true,
        isConnected: store.connected,
        proxyMode: store.proxyMode,
        tunActiveConfirmed: _tunConfirmed,
        tunEnabled: true,
        systemProxyEnabled: false,
        processPid: 4242,
        startedAtUnixMs: 1700000000000,
        networkGeneration: 3,
        activeProfileId: 'prof-1',
        runtimeContextRevision: store.runtimeContextRevision,
      });

      // Part A: Pure Svelte $effect batching test (WITHOUT synchronous listener!) proving
      // runtimeContextRevision alone defeats same-batch A -> B -> A!
      let activeProxyRunSeq = $state(0);
      let activeProxyRunContext = $state.raw(null);
      let invalidatedProxyRunSeq = $state(null);
      let ipProbePhase = $state('idle');
      let webrtcPhase = $state('idle');
      const exitIpLoading = $derived(ipProbePhase === 'running');
      const webRtcLoading = $derived(webrtcPhase === 'running');
      let effectWebRtcCancelCount = 0;

      const cleanupEffectOnly = $effect.root(() => {
        $effect(() => {
          const runSeq = activeProxyRunSeq;
          const startedContext = activeProxyRunContext;
          if (runSeq <= 0 || !startedContext || !(exitIpLoading || webRtcLoading)) {
            return;
          }
          const currentContext = capture();
          if (invalidatedProxyRunSeq === runSeq) return;
          if (!isProxyProbeRuntimeConsistent(startedContext, currentContext)) {
            untrack(() => {
              invalidatedProxyRunSeq = runSeq;
              ipProbePhase = 'invalidated';
              webrtcPhase = 'invalidated';
              effectWebRtcCancelCount += 1;
            });
          }
        });
      });

      // Start probe run 1 at state A (proxyMode='rule', revision=0)
      const startedRun1 = capture();
      activeProxyRunSeq = 1;
      activeProxyRunContext = startedRun1;
      invalidatedProxyRunSeq = null;
      ipProbePhase = 'running';
      webrtcPhase = 'running';
      flushSync();

      // Re-assigning identical state A -> A (simulating healthy polling) must NOT bump revision or invalidate!
      store.proxyMode = 'rule';
      flushSync();
      const revAfterNoopPoll = store.runtimeContextRevision;
      const invalidatedAfterNoopPoll = invalidatedProxyRunSeq;

      // Same Svelte batch synchronous A -> B -> A BEFORE flushSync()!
      store.proxyMode = 'direct';
      store.proxyMode = 'rule';
      flushSync();

      const revAfterBatchAba = store.runtimeContextRevision;
      const finishedRun1 = capture();
      const run1ConsistentAtEnd = isProxyProbeRuntimeConsistent(startedRun1, finishedRun1);
      const run1InvalidatedSeq = invalidatedProxyRunSeq;
      const run1IpPhase = ipProbePhase;
      const run1WebRtcPhase = webrtcPhase;
      cleanupEffectOnly();

      // Part B: Synchronous listener cancels WebRTC at the exact synchronous instant B occurs (before B -> A)
      let syncCancelledAtRev = null;
      let syncCancelCount = 0;
      const startedRun2 = capture();
      const unsub = store.subscribe((rev) => {
        if (syncCancelCount === 0 && !isProxyProbeRuntimeConsistent(startedRun2, capture())) {
          syncCancelledAtRev = rev;
          syncCancelCount += 1;
        }
      });
      store.proxyMode = 'direct'; // synchronous B
      const cancelledImmediatelyAtB = syncCancelCount === 1;
      store.proxyMode = 'rule';   // synchronous return to A in same tick
      unsub();

      return {
        revAfterNoopPoll,
        invalidatedAfterNoopPoll,
        revAfterBatchAba,
        run1ConsistentAtEnd,
        run1InvalidatedSeq,
        run1IpPhase,
        run1WebRtcPhase,
        effectWebRtcCancelCount,
        cancelledImmediatelyAtB,
        syncCancelledAtRev,
        syncCancelCount,
        startedRun1,
      };
    }
  `;

  const compiled = compileModule(svelteHarnessSource, {
    filename: 'round5-aba-harness.svelte.js',
    generate: 'client',
  });
  const svelteClientUrl = import.meta.resolve('svelte/internal/client');
  const sveltePublicUrl = svelteClientUrl.replace('/internal/client/index.js', '/index-client.js');
  const rewrittenCode = compiled.js.code
    .replaceAll("'svelte/internal/client'", JSON.stringify(svelteClientUrl))
    .replaceAll('"svelte/internal/client"', JSON.stringify(svelteClientUrl))
    .replaceAll("'svelte'", JSON.stringify(sveltePublicUrl))
    .replaceAll('"svelte"', JSON.stringify(sveltePublicUrl));

  const harnessMod = await import(`data:text/javascript;base64,${Buffer.from(rewrittenCode).toString('base64')}`);
  const result = harnessMod.runSameBatchAbaHarness();

  // Healthy identical poll A -> A keeps revision 0 and does not invalidate
  assert.equal(result.revAfterNoopPoll, 0);
  assert.equal(result.invalidatedAfterNoopPoll, null);

  // Same-batch synchronous A -> B -> A advances revision 0 -> 1 -> 2, triggers Svelte $effect,
  // cancels WebRTC, latches invalidatedProxyRunSeq = 1, and fails end-of-probe consistency check!
  assert.equal(result.revAfterBatchAba, 2, 'same-batch A -> B -> A must advance monotonic revision twice (0 -> 1 -> 2)');
  assert.equal(result.run1ConsistentAtEnd, false, 'end snapshot must NOT match start snapshot after same-batch A -> B -> A');
  assert.equal(result.run1InvalidatedSeq, 1, 'Svelte batched $effect must latch invalidatedProxyRunSeq on same-batch A -> B -> A');
  assert.equal(result.effectWebRtcCancelCount, 1, 'Svelte batched $effect must cancel WebRTC on same-batch A -> B -> A');
  assert.equal(result.run1IpPhase, 'invalidated');
  assert.equal(result.run1WebRtcPhase, 'invalidated');

  // Synchronous subscription cancels WebRTC immediately at B (before return to A)
  assert.equal(result.cancelledImmediatelyAtB, true);
  assert.equal(result.syncCancelledAtRev, 3);
  assert.equal(result.syncCancelCount, 1);

  // Never emits green ok verdict after same-batch A -> B -> A
  const pubCand = leakCheckMod.parseIceCandidateLine(
    'candidate:9 1 udp 1686052607 198.51.100.99 54329 typ srflx raddr 0.0.0.0 rport 0',
  );
  const summary = leakCheckMod.summarizeWebRtcCandidates([pubCand], '198.51.100.99', {
    isProxyConnected: result.startedRun1.startedConnected,
    captureVerified: result.startedRun1.captureVerified,
    invalidatedByStateChange: result.run1InvalidatedSeq === 1 || result.run1WebRtcPhase === 'invalidated',
  });
  assert.notEqual(summary.tone, 'ok', 'same-batch A -> B -> A must NEVER emit green ok verdict');
  assert.equal(summary.tone, 'warn');
  assert.equal(summary.invalidatedByStateChange, true);
});

test('Phase 1 Round 6: A-10(a) real navigation.svelte.ts store maintains strict controller/browser invariant across Model A & Model B', async () => {
  const { compileModule } = await import('svelte/compiler');
  const historySyncMod = await import('../src/lib/features/mobile-v2/history-sync.ts');
  const historySyncUrl = new URL('../src/lib/features/mobile-v2/history-sync.ts', import.meta.url).href;
  const svelteClientUrl = import.meta.resolve('svelte/internal/client');

  const navTsSource = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const navJsSource = stripTypeScriptTypes(navTsSource, { mode: 'strip' });
  const compiledNav = compileModule(navJsSource, {
    filename: 'navigation.svelte.js',
    generate: 'client',
  });
  const rewrittenNavCode = compiledNav.js.code
    .replaceAll("'./history-sync'", JSON.stringify(historySyncUrl))
    .replaceAll('"./history-sync"', JSON.stringify(historySyncUrl))
    .replaceAll("'svelte/internal/client'", JSON.stringify(svelteClientUrl))
    .replaceAll('"svelte/internal/client"', JSON.stringify(svelteClientUrl));

  let storeNonce = 0;
  const loadRealMobileNav = async () => {
    storeNonce += 1;
    const mod = await import(
      `data:text/javascript;base64,${Buffer.from(`${rewrittenNavCode}\n// instance-${storeNonce}`).toString('base64')}`
    );
    return mod.mobileNav;
  };

  // ── 1. Model A (target-index delayed traversal) with REAL navigation.svelte.ts (replaceMeta enabled) ──
  {
    const mobileNav = await loadRealMobileNav();
    const browserEntries = [null];
    let browserIdx = 0;
    const deferredTraversals = [];
    let controller;

    const host = {
      getState: () => browserEntries[browserIdx],
      pushState: (state) => {
        browserEntries.splice(browserIdx + 1);
        browserEntries.push(structuredClone(state));
        browserIdx = browserEntries.length - 1;
      },
      replaceState: (state) => {
        browserEntries[browserIdx] = structuredClone(state);
      },
      back: () => {
        const targetIdx = Math.max(0, browserIdx - 1);
        deferredTraversals.push(() => {
          browserIdx = targetIdx;
          return controller.handlePopState(structuredClone(browserEntries[browserIdx]));
        });
      },
      go: (delta) => {
        const targetIdx = Math.max(0, Math.min(browserEntries.length - 1, browserIdx + delta));
        deferredTraversals.push(() => {
          browserIdx = targetIdx;
          return controller.handlePopState(structuredClone(browserEntries[browserIdx]));
        });
      },
    };

    controller = historySyncMod.createMobileHistorySync(mobileNav, host, {
      programmaticPopTimeoutMs: 25,
    });
    mobileNav.onPushHistory = (meta) => controller.handlePush(meta);
    mobileNav.onReplaceHistory = (meta) => controller.handleReplace(meta);
    mobileNav.onPopHistory = (count, nextMeta) => controller.handlePop(count, nextMeta);
    controller.init();

    // home -> import -> import-link
    mobileNav.open('import');
    mobileNav.open('import-link');
    assert.equal(browserIdx, 2);
    assert.equal(controller.getCursor(), 2);

    // Real mobileNav.back() (emits replaceMeta!) + mobileNav.open('import-file')
    mobileNav.back();
    mobileNav.open('import-file');
    assert.equal(deferredTraversals.length, 1);

    // Timeout fires while browser is still at index 2 (hostTraversalPending === true)
    await new Promise((resolve) => setTimeout(resolve, 60));
    assert.equal(controller.getPendingPopCount(), 0);
    assert.equal(controller.getQueuedOpCount(), 0);
    assert.equal(controller.getTimedOutPopCount(), 1);
    assert.equal(browserIdx, 2);
    assert.equal(controller.getCursor(), 2);
    assert.deepEqual(
      controller.getEntries().slice(0, controller.getCursor() + 1),
      browserEntries.slice(0, browserIdx + 1).map((e) => e?.mobileNavSeq),
      'timeout commit must preserve strict entries[0..=cursor] === browser[0..=idx] invariant',
    );
    assert.deepEqual(
      browserEntries.slice(0, browserIdx + 1).map((e) => e?.mobileNavPage),
      [null, 'import', 'import-file'],
    );

    // Delayed Model A popstate(import) arrives -> ignored & reconciled back onto import-file without cursor drift!
    assert.equal(deferredTraversals.shift()(), 'ignored');
    assert.equal(controller.getTimedOutPopCount(), 0);
    assert.deepEqual(mobileNav.currentStack.map((r) => r.page), ['import', 'import-file']);
    assert.equal(browserIdx, 2);
    assert.equal(controller.getCursor(), 2, 'Model A recovery must NOT drift cursor by +1');
    assert.deepEqual(
      controller.getEntries().slice(0, controller.getCursor() + 1),
      browserEntries.slice(0, browserIdx + 1).map((e) => e?.mobileNavSeq),
    );

    // Immediately run a NORMAL (non-timeout) back() + open('import-qr')!
    mobileNav.back();
    mobileNav.open('import-qr');
    assert.equal(deferredTraversals.length, 1);
    assert.equal(deferredTraversals.shift()(), 'programmatic', 'normal back() after Model A recovery must match expectedSeq cleanly');
    assert.deepEqual(
      mobileNav.currentStack.map((r) => r.page),
      ['import', 'import-qr'],
      'normal back() + open(import-qr) after Model A recovery must stay on [import, import-qr] without rollback',
    );
    assert.equal(browserIdx, 2);
    assert.equal(controller.getCursor(), 2);
    assert.equal(host.getState()?.mobileNavPage, 'import-qr');

    // 2 consecutive physical Back presses -> ['import'] -> [] (home)
    browserIdx -= 1;
    assert.equal(controller.handlePopState(structuredClone(browserEntries[browserIdx])), 'restored');
    assert.deepEqual(mobileNav.currentStack.map((r) => r.page), ['import']);
    browserIdx -= 1;
    assert.equal(controller.handlePopState(structuredClone(browserEntries[browserIdx])), 'restored');
    assert.deepEqual(mobileNav.currentStack.map((r) => r.page), []);
    assert.equal(mobileNav.activeTab, 'home');
    controller.dispose();
  }

  // ── 2. Model B (relative -1 delayed traversal) with REAL navigation.svelte.ts (replaceMeta enabled) ──
  {
    const mobileNav = await loadRealMobileNav();
    const browserEntries = [null];
    let browserIdx = 0;
    const deferredTraversals = [];
    let controller;

    const host = {
      getState: () => browserEntries[browserIdx],
      pushState: (state) => {
        browserEntries.splice(browserIdx + 1);
        browserEntries.push(structuredClone(state));
        browserIdx = browserEntries.length - 1;
      },
      replaceState: (state) => {
        browserEntries[browserIdx] = structuredClone(state);
      },
      back: () => {
        deferredTraversals.push(() => {
          browserIdx = Math.max(0, browserIdx - 1);
          return controller.handlePopState(structuredClone(browserEntries[browserIdx]));
        });
      },
      go: (delta) => {
        deferredTraversals.push(() => {
          browserIdx = Math.max(0, Math.min(browserEntries.length - 1, browserIdx + delta));
          return controller.handlePopState(structuredClone(browserEntries[browserIdx]));
        });
      },
    };

    controller = historySyncMod.createMobileHistorySync(mobileNav, host, {
      programmaticPopTimeoutMs: 25,
    });
    mobileNav.onPushHistory = (meta) => controller.handlePush(meta);
    mobileNav.onReplaceHistory = (meta) => controller.handleReplace(meta);
    mobileNav.onPopHistory = (count, nextMeta) => controller.handlePop(count, nextMeta);
    controller.init();

    // home -> import -> import-link
    mobileNav.open('import');
    mobileNav.open('import-link');
    assert.equal(browserIdx, 2);

    // Real mobileNav.back() (emits replaceMeta!) + mobileNav.open('import-file')
    mobileNav.back();
    mobileNav.open('import-file');

    // Wait for timeout while relative back(-1) has not executed yet
    await new Promise((resolve) => setTimeout(resolve, 60));
    assert.equal(controller.getTimedOutPopCount(), 1);
    assert.deepEqual(
      browserEntries.slice(0, browserIdx + 1).map((e) => e?.mobileNavPage),
      [null, 'import', 'import-file'],
      'Model B timeout commit must replace slot 2 in place with zero duplicate import or import-link',
    );

    // Delayed relative back(-1) executes -> lands on index 1 (import), ignored & reconciled onto import-file!
    assert.equal(deferredTraversals.shift()(), 'ignored');
    assert.equal(controller.getTimedOutPopCount(), 0);
    assert.deepEqual(mobileNav.currentStack.map((r) => r.page), ['import', 'import-file']);
    assert.equal(browserIdx, 2);
    assert.equal(controller.getCursor(), 2);

    // Host history stack must have ZERO duplicate `import` and ZERO `import-link`!
    const activePages = browserEntries.slice(0, browserIdx + 1).map((e) => e?.mobileNavPage);
    assert.deepEqual(activePages, [null, 'import', 'import-file']);
    assert.equal(activePages.filter((p) => p === 'import').length, 1);
    assert.equal(activePages.includes('import-link'), false);
    assert.deepEqual(
      controller.getEntries().slice(0, controller.getCursor() + 1),
      browserEntries.slice(0, browserIdx + 1).map((e) => e?.mobileNavSeq),
    );

    // 2 consecutive physical Back presses -> 1st reaches ['import'], 2nd goes directly to [] ('home')!
    browserIdx -= 1;
    assert.equal(controller.handlePopState(structuredClone(browserEntries[browserIdx])), 'restored');
    assert.deepEqual(mobileNav.currentStack.map((r) => r.page), ['import']);
    browserIdx -= 1;
    assert.equal(controller.handlePopState(structuredClone(browserEntries[browserIdx])), 'restored');
    assert.deepEqual(mobileNav.currentStack.map((r) => r.page), []);
    assert.equal(mobileNav.activeTab, 'home');
    controller.dispose();
  }

  // ── 3. No-queued-push delayed back() with REAL navigation.svelte.ts: stays on import, 1 Back to home ──
  {
    const mobileNav = await loadRealMobileNav();
    const browserEntries = [null];
    let browserIdx = 0;
    const deferredTraversals = [];
    let controller;

    const host = {
      getState: () => browserEntries[browserIdx],
      pushState: (state) => {
        browserEntries.splice(browserIdx + 1);
        browserEntries.push(structuredClone(state));
        browserIdx = browserEntries.length - 1;
      },
      replaceState: (state) => {
        browserEntries[browserIdx] = structuredClone(state);
      },
      back: () => {
        deferredTraversals.push(() => {
          browserIdx = Math.max(0, browserIdx - 1);
          return controller.handlePopState(structuredClone(browserEntries[browserIdx]));
        });
      },
      go: (delta) => {
        deferredTraversals.push(() => {
          browserIdx = Math.max(0, Math.min(browserEntries.length - 1, browserIdx + delta));
          return controller.handlePopState(structuredClone(browserEntries[browserIdx]));
        });
      },
    };

    controller = historySyncMod.createMobileHistorySync(mobileNav, host, {
      programmaticPopTimeoutMs: 25,
    });
    mobileNav.onPushHistory = (meta) => controller.handlePush(meta);
    mobileNav.onReplaceHistory = (meta) => controller.handleReplace(meta);
    mobileNav.onPopHistory = (count, nextMeta) => controller.handlePop(count, nextMeta);
    controller.init();

    mobileNav.open('import');
    mobileNav.open('import-link');
    mobileNav.back();

    await new Promise((resolve) => setTimeout(resolve, 60));
    assert.equal(browserIdx, 2);
    assert.equal(controller.getCursor(), 2);

    // Delayed back() lands on index 1 (`import`) while UI is already on `import` -> ignored, NO push, cursor=1!
    assert.equal(deferredTraversals.shift()(), 'ignored');
    assert.equal(browserIdx, 1);
    assert.equal(controller.getCursor(), 1);
    assert.deepEqual(
      controller.getEntries(),
      browserEntries.slice(0, 2).map((e) => e?.mobileNavSeq),
    );
    assert.deepEqual(mobileNav.currentStack.map((r) => r.page), ['import']);

    // Single physical Back returns straight to home!
    browserIdx -= 1;
    assert.equal(controller.handlePopState(structuredClone(browserEntries[browserIdx])), 'restored');
    assert.deepEqual(mobileNav.currentStack.map((r) => r.page), []);
    assert.equal(mobileNav.activeTab, 'home');
    controller.dispose();
  }
});

test('LIVE-BUG-4: mobile live polling runs only when connected and foregrounded, and session bytes reflect live VPN counters immediately', () => {
  assert.deepEqual(
    helpers.resolveMobileLivePollingScope({
      isLiveBackend: true,
      isConnected: true,
      pageVisible: true,
      activeTab: 'home',
      activeRoutePage: null,
    }),
    { traffic: true, connections: true, nodes: true },
  );

  assert.deepEqual(
    helpers.resolveMobileLivePollingScope({
      isLiveBackend: true,
      isConnected: true,
      pageVisible: true,
      activeTab: 'connections',
      activeRoutePage: null,
    }),
    { traffic: true, connections: true, nodes: false },
  );

  assert.deepEqual(
    helpers.resolveMobileLivePollingScope({
      isLiveBackend: true,
      isConnected: true,
      pageVisible: true,
      activeTab: 'nodes',
      activeRoutePage: null,
    }),
    { traffic: false, connections: false, nodes: true },
  );

  assert.deepEqual(
    helpers.resolveMobileLivePollingScope({
      isLiveBackend: true,
      isConnected: true,
      pageVisible: true,
      activeTab: 'home',
      activeRoutePage: 'traffic-stats',
    }),
    { traffic: true, connections: true, nodes: false },
  );

  assert.deepEqual(
    helpers.resolveMobileLivePollingScope({
      isLiveBackend: true,
      isConnected: true,
      pageVisible: true,
      activeTab: 'home',
      activeRoutePage: 'traffic-detail',
    }),
    { traffic: true, connections: true, nodes: false },
  );

  assert.deepEqual(
    helpers.resolveMobileLivePollingScope({
      isLiveBackend: true,
      isConnected: true,
      pageVisible: true,
      activeTab: 'home',
      activeRoutePage: 'traffic-requests',
    }),
    { traffic: false, connections: true, nodes: false },
  );

  assert.deepEqual(
    helpers.resolveMobileLivePollingScope({
      isLiveBackend: true,
      isConnected: true,
      pageVisible: true,
      activeTab: 'connections',
      activeRoutePage: 'connection-app-requests',
    }),
    { traffic: false, connections: true, nodes: false },
  );

  assert.deepEqual(
    helpers.resolveMobileLivePollingScope({
      isLiveBackend: true,
      isConnected: true,
      pageVisible: true,
      activeTab: 'connections',
      activeRoutePage: 'connection-rule-requests',
    }),
    { traffic: false, connections: true, nodes: false },
  );

  // Stops completely when backgrounded, disconnected, or in demo mode.
  for (const stoppedCase of [
    { isLiveBackend: true, isConnected: true, pageVisible: false, activeTab: 'home', activeRoutePage: null },
    { isLiveBackend: true, isConnected: false, pageVisible: true, activeTab: 'home', activeRoutePage: null },
    { isLiveBackend: false, isConnected: true, pageVisible: true, activeTab: 'home', activeRoutePage: null },
  ]) {
    assert.deepEqual(helpers.resolveMobileLivePollingScope(stoppedCase), {
      traffic: false,
      connections: false,
      nodes: false,
    });
  }

  // Mobile session bytes reflect cumulative tunnel bytes immediately on first sample, and zero out on disconnect.
  assert.equal(
    helpers.resolveMobileSessionBytes({
      isMobileRuntime: true,
      isConnected: true,
      captureSessionBytes: 0,
      totalBytes: 2307,
    }),
    2307,
  );
  assert.equal(
    helpers.resolveMobileSessionBytes({
      isMobileRuntime: true,
      isConnected: false,
      captureSessionBytes: 1024,
      totalBytes: 2307,
    }),
    0,
  );
  // Desktop runtime preserves captureSessionBytes semantics untouched.
  assert.equal(
    helpers.resolveMobileSessionBytes({
      isMobileRuntime: false,
      isConnected: true,
      captureSessionBytes: 512,
      totalBytes: 99_999,
    }),
    512,
  );

  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  assert.ok(shellSrc.includes('resolveMobileLivePollingScope'), 'MobileAppShell must gate live polling via resolveMobileLivePollingScope');
  assert.ok(shellSrc.includes('visibilitychange'), 'MobileAppShell must pause live polling when backgrounded');
  assert.ok(shellSrc.includes('refreshLiveTraffic()'), 'MobileAppShell must poll live traffic on mobile');
  assert.ok(shellSrc.includes('refreshLiveConnections()'), 'MobileAppShell must poll live connections on mobile');
  assert.ok(shellSrc.includes('refreshLiveNodes()'), 'MobileAppShell must refresh live nodes on mobile');
  assert.ok(shellSrc.includes('resetLiveSessionTelemetry()'), 'MobileAppShell must clear stale telemetry on disconnect');
});

test('Android SystemWebView BarcodeDetector crash guard & mobile connect/uptime state closure', async () => {
  const qrScanner = await import('../src/lib/features/mobile-v2/qr-scanner.ts');

  const androidWvUa =
    'Mozilla/5.0 (Linux; Android 12; 23116PN5BC Build/V417IR; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/124.0.6367.219 Mobile Safari/537.36';
  const androidGenericUa =
    'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Mobile Safari/537.36';
  const desktopChromeUa =
    'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36';

  assert.equal(qrScanner.isUnsafeAndroidWebViewBarcodeDetector(androidWvUa, { hasTauriInternals: false }), true);
  assert.equal(qrScanner.isUnsafeAndroidWebViewBarcodeDetector(androidGenericUa, { hasTauriInternals: true }), true);
  assert.equal(qrScanner.isUnsafeAndroidWebViewBarcodeDetector(androidGenericUa, { hasTauriInternals: false }), false);
  assert.equal(qrScanner.isUnsafeAndroidWebViewBarcodeDetector(desktopChromeUa, { hasTauriInternals: true }), false);

  // Verify that on Android WebView UA, isQrBarcodeDetectorAvailable() & createQrBarcodeDetector()
  // never invoke globalThis.BarcodeDetector or its getSupportedFormats() (which crashes Chrome_InProcGpuThread).
  const prevBarcodeDetector = globalThis.BarcodeDetector;
  const prevNavigatorDesc = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  let formatsCalled = 0;
  let ctorCalled = 0;
  try {
    Object.defineProperty(globalThis, 'navigator', {
      configurable: true,
      value: { userAgent: androidWvUa },
    });
    globalThis.BarcodeDetector = class FakeCrashyDetector {
      static async getSupportedFormats() {
        formatsCalled += 1;
        throw new Error('GMS crash');
      }
      constructor() {
        ctorCalled += 1;
      }
    };
    assert.equal(qrScanner.isBarcodeDetectorSupported(), false);
    // In headless Node without canvas, detector is null; with a browser/WebView canvas it falls back to pure TS decoder without touching GMS BarcodeDetector.
    assert.equal(await qrScanner.isQrBarcodeDetectorAvailable(), false);
    assert.equal(qrScanner.createQrBarcodeDetector(), null);
    assert.equal(formatsCalled, 0, 'must never invoke BarcodeDetector.getSupportedFormats on Android WebView');
    assert.equal(ctorCalled, 0, 'must never construct BarcodeDetector on Android WebView');

    const prevDocument = globalThis.document;
    try {
      globalThis.document = {
        createElement(tag) {
          assert.equal(tag, 'canvas');
          return { width: 0, height: 0, getContext: () => null };
        },
      };
      assert.equal(qrScanner.isBarcodeDetectorSupported(), false);
      assert.equal(await qrScanner.isQrBarcodeDetectorAvailable(), true);
      const localDetector = qrScanner.createQrBarcodeDetector();
      assert.ok(localDetector && typeof localDetector.detect === 'function');
      assert.equal(formatsCalled, 0, 'pure TS fallback must never touch GMS BarcodeDetector.getSupportedFormats');
      assert.equal(ctorCalled, 0, 'pure TS fallback must never construct GMS BarcodeDetector');
    } finally {
      if (prevDocument === undefined) delete globalThis.document;
      else globalThis.document = prevDocument;
    }
  } finally {
    if (prevBarcodeDetector === undefined) delete globalThis.BarcodeDetector;
    else globalThis.BarcodeDetector = prevBarcodeDetector;
    if (prevNavigatorDesc) Object.defineProperty(globalThis, 'navigator', prevNavigatorDesc);
    else delete globalThis.navigator;
  }

  // Verify mobile connect/disconnect release token-scoped lock before checking this.isConnected and compute live uptime.
  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
  assert.match(
    stateSrc,
    /await guiConnect\(\);\s*if \(this\.activeMobileOpToken !== opToken\) \{\s*return false;\s*\}\s*await Promise\.allSettled\(\[guiState\.refreshAll\(\), this\.refreshAll\(\)\]\);\s*if \(this\.activeMobileOpToken !== opToken\) \{\s*return false;\s*\}\s*this\.activeMobileOpToken = null;\s*this\.activeMobileOpKind = null;\s*if \(!this\.isConnected\)/,
    'mobile togglePower connect must guard preemption and release token lock before evaluating this.isConnected',
  );
  assert.match(
    stateSrc,
    /await guiDisconnect\(\);\s*this\.bumpLiveSessionEpoch\(\);\s*await Promise\.allSettled\(\[guiState\.refreshAll\(\), this\.refreshAll\(\)\]\);\s*if \(this\.activeMobileOpToken !== opToken\) \{\s*return false;\s*\}\s*this\.activeMobileOpToken = null;\s*this\.activeMobileOpKind = null;/,
    'mobile togglePower disconnect must guard preemption and release token lock before evaluating this.isConnected',
  );
  assert.ok(
    stateSrc.includes('guiState.connection?.startedAtUnixMs'),
    'uptimeSeconds must compute live elapsed time from startedAtUnixMs on 1s ticks',
  );
});

test('GPT B8 + Carbon NB-1: VPN revocation sync, stale-cache isolation, liveSessionEpoch guard, and token-scoped op lock', () => {
  // 1. Stale cached platform.vpnState === "taken-over" must NEVER override refreshed disconnected status.
  assert.equal(
    helpers.resolveMobileConnectionVisualState({
      demoMode: false,
      demoConnState: 'disconnected',
      mobileConnecting: false,
      guiIsConnecting: false,
      guiIsConnected: false,
      guiConnectionState: 'disconnected',
      platform: { mobile: true, vpnSupported: true, vpnState: 'taken-over' },
    }),
    'disconnected',
  );

  // 2. Immediate system revocation (platform.vpnState === "not-authorized") exits connected even if guiState lags.
  assert.equal(
    helpers.resolveMobileConnectionVisualState({
      demoMode: false,
      demoConnState: 'disconnected',
      mobileConnecting: false,
      guiIsConnecting: false,
      guiIsConnected: true,
      guiConnectionState: 'connected',
      platform: { mobile: true, vpnSupported: true, vpnState: 'not-authorized' },
    }),
    'disconnected',
  );

  // 3. Jointly confirmed connected state yields "connected".
  assert.equal(
    helpers.resolveMobileConnectionVisualState({
      demoMode: false,
      demoConnState: 'disconnected',
      mobileConnecting: false,
      guiIsConnecting: false,
      guiIsConnected: true,
      guiConnectionState: 'connected',
      platform: { mobile: true, vpnSupported: true, vpnState: 'taken-over' },
    }),
    'connected',
  );

  // 4. liveSessionEpoch guard drops stale responses from previous sessions or disconnected states.
  assert.equal(
    helpers.shouldApplyLiveSessionUpdate({ capturedEpoch: 3, currentEpoch: 3, isConnected: true }),
    true,
  );
  assert.equal(
    helpers.shouldApplyLiveSessionUpdate({ capturedEpoch: 3, currentEpoch: 4, isConnected: true }),
    false,
  );
  assert.equal(
    helpers.shouldApplyLiveSessionUpdate({ capturedEpoch: 3, currentEpoch: 3, isConnected: false }),
    false,
  );

  // 5. Shell refreshes authoritative VPN status on foreground resume and connected low-frequency poll.
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  assert.ok(
    shellSrc.includes('refreshAuthoritativeVpnStatus()'),
    'MobileAppShell must refresh authoritative VPN status on visibilitychange and connected poll',
  );
  assert.match(
    shellSrc,
    /visibilitychange[\s\S]*refreshAuthoritativeVpnStatus/,
    'MobileAppShell visibilitychange handler must call refreshAuthoritativeVpnStatus()',
  );

  // 6. Token-based mobile op lock only clears matching opToken in finally, and error catch awaits readback before releasing.
  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
  assert.ok(stateSrc.includes('const opToken = ++this.mobileOpSeq;'), 'togglePower must allocate monotonic opToken');
  assert.ok(stateSrc.includes('this.activeMobileOpToken === opToken'), 'finally must only release matching opToken');
  assert.match(
    stateSrc,
    /catch \(err\)\s*\{\s*if \(this\.activeMobileOpToken !== opToken\) \{\s*return false;\s*\}\s*await Promise\.allSettled\(\[guiState\.refreshConnectionStatus\(\), this\.refreshAll\(\)\]\);\s*if \(this\.activeMobileOpToken !== opToken\) \{\s*return false;\s*\}/,
    'error branch must guard preemption and complete async readback before releasing activeMobileOpToken',
  );
});

test('GPT R2-7: commitPlatformSnapshot fences stale pre-connect and pre-revoke snapshots by epoch and requestSeq', () => {
  const offSnap = { mobile: true, vpnSupported: true, vpnState: 'off' };
  const takenOverSnap = { mobile: true, vpnSupported: true, vpnState: 'taken-over' };
  const revokedSnap = { mobile: true, vpnSupported: true, vpnState: 'not-authorized' };

  // Scenario (a): pre-connect `off` snapshot (epoch 0, seq 1) arrives AFTER new connection `taken-over` (epoch 1, seq 2).
  let current = { currentEpoch: 1, lastCommittedSeq: 0, platform: null };
  const connectCommit = helpers.commitPlatformSnapshot(current, takenOverSnap, 1, 2);
  assert.equal(connectCommit.committed, true);
  assert.equal(connectCommit.platform.vpnState, 'taken-over');
  assert.equal(connectCommit.lastCommittedSeq, 2);

  current = { currentEpoch: 1, lastCommittedSeq: connectCommit.lastCommittedSeq, platform: connectCommit.platform };
  const staleOffCommit = helpers.commitPlatformSnapshot(current, offSnap, 0, 1);
  assert.equal(staleOffCommit.committed, false);
  assert.equal(staleOffCommit.platform.vpnState, 'taken-over');
  assert.equal(staleOffCommit.lastCommittedSeq, 2);

  // Also test same-epoch out-of-order seq (seq 1 arriving after seq 2 committed).
  const outOfOrderSameEpoch = helpers.commitPlatformSnapshot(current, offSnap, 1, 1);
  assert.equal(outOfOrderSameEpoch.committed, false);
  assert.equal(outOfOrderSameEpoch.platform.vpnState, 'taken-over');

  // Scenario (b): pre-revoke `taken-over` snapshot (epoch 1, seq 3) arrives AFTER revocation (epoch 2, seq 4).
  const revokeCommit = helpers.commitPlatformSnapshot(
    { currentEpoch: 1, lastCommittedSeq: 2, platform: takenOverSnap },
    revokedSnap,
    1,
    4,
  );
  assert.equal(revokeCommit.committed, true);
  assert.equal(revokeCommit.platform.vpnState, 'not-authorized');
  // resetLiveSessionTelemetry() bumps epoch to 2 after detecting revocation.
  const postRevokeState = {
    currentEpoch: 2,
    lastCommittedSeq: revokeCommit.lastCommittedSeq,
    platform: revokeCommit.platform,
  };
  const staleTakenOverCommit = helpers.commitPlatformSnapshot(postRevokeState, takenOverSnap, 1, 3);
  assert.equal(staleTakenOverCommit.committed, false);
  assert.equal(staleTakenOverCommit.platform.vpnState, 'not-authorized');
  assert.equal(staleTakenOverCommit.lastCommittedSeq, 4);

  // Source-level contract: both refreshAll() and refreshAuthoritativeVpnStatus() route writes through commitPlatformSnapshot.
  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
  const directAssignments = stateSrc.match(/this\.platform\s*=\s*platRes\.value/g) || [];
  assert.equal(directAssignments.length, 0, 'refreshAll and refreshAuthoritativeVpnStatus must never assign this.platform = platRes.value directly');
  const commitCalls = stateSrc.match(/this\.commitPlatformSnapshot\(platRes\.value,\s*epoch,\s*platformSeq\)/g) || [];
  assert.equal(commitCalls.length, 2, 'both refreshAll and refreshAuthoritativeVpnStatus must call this.commitPlatformSnapshot(platRes.value, epoch, platformSeq)');
});

test('GPT R3-5: mapProxyModeStatus and mobileApp.proxyMode preserve null (unconfirmed) without fabricating rule', () => {
  // 1. Backend returns { currentMode: null, requiresReconnect: true } -> mapped currentMode stays null.
  const mappedCamel = coreMappers.mapProxyModeStatus({
    currentMode: null,
    requiresReconnect: true,
    reason: '运行态代理模式切换结果未确认',
  });
  assert.equal(mappedCamel.currentMode, null);
  assert.equal(mappedCamel.requiresReconnect, true);
  assert.equal(mappedCamel.message, '运行态代理模式切换结果未确认');

  // 2. Backend Rust GuiProxyModeStatus shape { mode: null, requires_reconnect: true } -> also stays null.
  const mappedRust = coreMappers.mapProxyModeStatus({
    mode: null,
    requires_reconnect: true,
  });
  assert.equal(mappedRust.currentMode, null);
  assert.equal(mappedRust.requiresReconnect, true);

  // 3. Frontend mobileApp.proxyMode derivation preserves null (never falls back to 'rule').
  assert.equal(
    helpers.resolveMobileProxyMode({
      demoMode: false,
      demoProxyMode: 'rule',
      proxyModeStatus: mappedCamel,
    }),
    null,
  );
  assert.equal(
    helpers.resolveMobileProxyMode({
      demoMode: false,
      demoProxyMode: 'rule',
      proxyModeStatus: null,
    }),
    null,
  );

  // Confirmed modes still map faithfully.
  const mappedGlobal = coreMappers.mapProxyModeStatus({
    mode: 'global',
    global_outbound: 'proxy-hk',
    requires_reconnect: false,
  });
  assert.equal(mappedGlobal.currentMode, 'global');
  assert.equal(mappedGlobal.globalOutbound, 'proxy-hk');
  assert.equal(
    helpers.resolveMobileProxyMode({
      demoMode: false,
      demoProxyMode: 'rule',
      proxyModeStatus: mappedGlobal,
    }),
    'global',
  );

  // 3b. Idle cold-start / no active profile defaults cleanly to 'rule' (never shows "no active proxy config").
  assert.equal(
    helpers.resolveMobileProxyMode({
      demoMode: false,
      demoProxyMode: 'rule',
      proxyModeStatus: { currentMode: null, message: 'no active proxy config' },
      hasActiveProfile: false,
      isConnected: false,
    }),
    'rule',
  );
  assert.equal(
    helpers.resolveMobileProxyMode({
      demoMode: false,
      demoProxyMode: 'rule',
      proxyModeStatus: null,
      hasActiveProfile: false,
      isConnected: false,
    }),
    'rule',
  );
  assert.equal(
    helpers.resolveMobileProxyModeUnconfirmed({
      demoMode: false,
      proxyModeStatus: { currentMode: null, message: 'no active proxy config' },
      hasActiveProfile: false,
      isConnected: false,
    }),
    false,
  );
  // Active profile or live connection with unconfirmed mode still fails closed (null + unconfirmed=true).
  assert.equal(
    helpers.resolveMobileProxyMode({
      demoMode: false,
      demoProxyMode: 'rule',
      proxyModeStatus: { currentMode: null, message: 'route parse error' },
      hasActiveProfile: true,
      isConnected: false,
    }),
    null,
  );
  assert.equal(
    helpers.resolveMobileProxyModeUnconfirmed({
      demoMode: false,
      proxyModeStatus: { currentMode: null, message: 'route parse error' },
      hasActiveProfile: true,
      isConnected: false,
    }),
    true,
  );
  assert.equal(
    helpers.resolveMobileProxyMode({
      demoMode: false,
      demoProxyMode: 'rule',
      proxyModeStatus: { currentMode: null, message: 'no active proxy config' },
      hasActiveProfile: false,
      isConnected: true,
    }),
    null,
  );
  assert.equal(
    helpers.resolveMobileProxyModeUnconfirmed({
      demoMode: false,
      proxyModeStatus: { currentMode: null, message: 'no active proxy config' },
      hasActiveProfile: false,
      isConnected: true,
    }),
    true,
  );
  assert.equal(
    helpers.formatMobileErrorMessage('no active proxy config', 'fallback'),
    '尚未导入可用配置',
  );

  // HomeView binds empty string when null (highlighting no fake segment) and displays "未确认".
  const homeViewSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  assert.match(homeViewSrc, /\(\)\s*=>\s*mobileApp\.proxyMode\s*\?\?\s*''/);
  assert.match(homeViewSrc, /mobileApp\.proxyModeUnconfirmed/);
  assert.match(homeViewSrc, /未确认/);
});

test('Carbon R3-B1: mobile togglePower treats Recovering / Starting / Stopping VPN states as disconnectable', () => {
  // Normal idle/off state -> connect path (false).
  assert.equal(
    helpers.shouldMobilePowerToggleDisconnect({
      isConnected: false,
      isConnecting: false,
      vpnState: 'off',
      connectionStage: 'disconnected',
    }),
    false,
  );

  // Recovering platform VPN state -> MUST enter disconnect path so user can always release VPN.
  assert.equal(
    helpers.shouldMobilePowerToggleDisconnect({
      isConnected: false,
      isConnecting: false,
      vpnState: 'recovering',
      connectionStage: 'disconnected',
    }),
    true,
  );
  // Starting platform VPN state -> disconnectable.
  assert.equal(
    helpers.shouldMobilePowerToggleDisconnect({
      isConnected: false,
      isConnecting: false,
      vpnState: 'starting',
      connectionStage: 'disconnected',
    }),
    true,
  );
  // Connection stage recovering or stopping -> disconnectable.
  assert.equal(
    helpers.shouldMobilePowerToggleDisconnect({
      isConnected: false,
      isConnecting: false,
      vpnState: 'off',
      connectionStage: 'recovering',
    }),
    true,
  );
  assert.equal(
    helpers.shouldMobilePowerToggleDisconnect({
      isConnected: false,
      isConnecting: false,
      vpnState: 'off',
      connectionStage: 'stopping',
    }),
    true,
  );
});

test('Round-4 #3: in-flight connect can be preempted by one-tap disconnect, blocking duplicate stop and dropping late connect results/errors', async () => {
  // Pure state-machine transition rules
  assert.equal(
    helpers.resolveMobilePowerOpAction({
      mobileCanDisconnect: false,
      activeOpToken: null,
      activeOpKind: null,
    }),
    'connect',
  );
  assert.equal(
    helpers.resolveMobilePowerOpAction({
      mobileCanDisconnect: true,
      activeOpToken: 1,
      activeOpKind: 'connect',
    }),
    'disconnect',
  );
  assert.equal(
    helpers.resolveMobilePowerOpAction({
      mobileCanDisconnect: false,
      activeOpToken: 1,
      activeOpKind: 'connect',
    }),
    'disconnect',
  );
  assert.equal(
    helpers.resolveMobilePowerOpAction({
      mobileCanDisconnect: true,
      activeOpToken: 2,
      activeOpKind: 'disconnect',
    }),
    'ignore',
  );
  assert.equal(
    helpers.resolveMobilePowerOpAction({
      mobileCanDisconnect: false,
      activeOpToken: 2,
      activeOpKind: 'disconnect',
    }),
    'ignore',
  );

  // Full async operation-flow simulation mirroring togglePower()
  let mobileOpSeq = 0;
  let activeMobileOpToken = null;
  let activeMobileOpKind = null;
  let liveSessionEpoch = 0;
  let isConnected = false;
  let lastActionError = null;
  const openedErrorSheets = [];
  const calls = [];

  let resolveConnect;
  let rejectConnect;
  const connectPromise = new Promise((res, rej) => {
    resolveConnect = res;
    rejectConnect = rej;
  });
  let resolveDisconnect;
  const disconnectPromise = new Promise((res) => {
    resolveDisconnect = res;
  });

  async function runTogglePower() {
    const isConnecting = activeMobileOpToken !== null;
    const mobileCanDisconnect = helpers.shouldMobilePowerToggleDisconnect({
      isConnected,
      isConnecting,
      vpnState: isConnected ? 'taken-over' : 'off',
      connectionStage: isConnected ? 'connected' : 'disconnected',
    });
    const opAction = helpers.resolveMobilePowerOpAction({
      mobileCanDisconnect,
      activeOpToken: activeMobileOpToken,
      activeOpKind: activeMobileOpKind,
    });
    if (opAction === 'ignore') return false;
    if (opAction === 'disconnect') {
      const opToken = ++mobileOpSeq;
      activeMobileOpToken = opToken;
      activeMobileOpKind = 'disconnect';
      liveSessionEpoch += 1;
      try {
        calls.push('gui_disconnect');
        await disconnectPromise;
        isConnected = false;
        liveSessionEpoch += 1;
        if (activeMobileOpToken !== opToken) return false;
        activeMobileOpToken = null;
        activeMobileOpKind = null;
        return !isConnected;
      } finally {
        if (activeMobileOpToken === opToken) {
          activeMobileOpToken = null;
          activeMobileOpKind = null;
        }
      }
    }
    const opToken = ++mobileOpSeq;
    activeMobileOpToken = opToken;
    activeMobileOpKind = 'connect';
    liveSessionEpoch += 1;
    try {
      calls.push('gui_connect');
      await connectPromise;
      if (activeMobileOpToken !== opToken) return false;
      activeMobileOpToken = null;
      activeMobileOpKind = null;
      return isConnected;
    } catch (err) {
      if (activeMobileOpToken !== opToken) return false;
      lastActionError = String(err?.message ?? err);
      openedErrorSheets.push(lastActionError);
      return false;
    } finally {
      if (activeMobileOpToken === opToken) {
        activeMobileOpToken = null;
        activeMobileOpKind = null;
      }
    }
  }

  // 1st tap: starts connect (stays pending)
  const firstTap = runTogglePower();
  assert.deepEqual(calls, ['gui_connect']);
  assert.equal(activeMobileOpToken, 1);
  assert.equal(activeMobileOpKind, 'connect');

  // 2nd tap while connect is pending: preempts with disconnect!
  const secondTap = runTogglePower();
  assert.deepEqual(calls, ['gui_connect', 'gui_disconnect']);
  assert.equal(activeMobileOpToken, 2);
  assert.equal(activeMobileOpKind, 'disconnect');

  // 3rd tap while disconnect is pending: ignored (NO duplicate gui_disconnect)
  const thirdTapResult = await runTogglePower();
  assert.equal(thirdTapResult, false);
  assert.deepEqual(calls, ['gui_connect', 'gui_disconnect']);
  assert.equal(activeMobileOpToken, 2);
  assert.equal(activeMobileOpKind, 'disconnect');

  // Disconnect resolves cleanly
  resolveDisconnect();
  assert.equal(await secondTap, true);
  assert.equal(activeMobileOpToken, null);
  assert.equal(activeMobileOpKind, null);

  // Preempted gui_connect finally rejects late: silently discarded, no error sheet, no lastActionError
  rejectConnect(new Error('vpn-prepare-cancelled'));
  assert.equal(await firstTap, false);
  assert.equal(lastActionError, null);
  assert.deepEqual(openedErrorSheets, []);
  assert.equal(activeMobileOpToken, null);
  assert.equal(activeMobileOpKind, null);
  assert.ok(liveSessionEpoch >= 3);
  void resolveConnect;
});

test('UI Polish Blueprint, Settings Grouping & Zero Core Traffic Sniffing Contracts', () => {
  const platformSrc = readFileSync('src/lib/features/mobile/platform.svelte.ts', 'utf8');
  const appCss = readFileSync('src/app.css', 'utf8');
  const segRoot = readFileSync('src/lib/components/AppSegmentedControl/Root.svelte', 'utf8');
  const segItem = readFileSync('src/lib/components/AppSegmentedControl/Item.svelte', 'utf8');
  const sheetContent = readFileSync('src/lib/components/ui/sheet/sheet-content.svelte', 'utf8');
  const addSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const settingsView = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  const tunDetailView = readFileSync('src/lib/components/mobile-v2/home/TunDetailView.svelte', 'utf8');
  const advancedView = readFileSync('src/lib/components/mobile-v2/settings/AdvancedSettingsView.svelte', 'utf8');
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const historySyncSrc = readFileSync('src/lib/features/mobile-v2/history-sync.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');

  // 1. Platform attribute + m-android custom variant + 5-theme --m-card-active-ring + @layer base mobile touch rules
  assert.match(platformSrc, /document\.documentElement\.dataset\.znetPlatform = runtimePlatform;/);
  assert.match(appCss, /@custom-variant m-android \(&:where\(\[data-znet-platform="android"\], \[data-znet-platform="android"\] \*\)\);/);
  assert.doesNotMatch(appCss, /@import\s+["']@fontsource-variable\//);
  assert.match(appCss, /--font-sans:\s*system-ui,\s*-apple-system,\s*BlinkMacSystemFont,\s*sans-serif;/);
  assert.match(appCss, /--font-num:\s*system-ui,\s*-apple-system,\s*BlinkMacSystemFont,\s*sans-serif;/);
  assert.equal((appCss.match(/--m-card-active-ring:/g) ?? []).length, 7);
  assert.match(appCss, /@layer base \{\s*:root\[data-znet-presentation="mobile"\]/);

  // 2. AppSegmentedControl & Sheet.Content weight cap (<= 600) + concentric radii
  assert.match(segRoot, /rounded-\[12px\] bg-m-seg p-\[3px\]/);
  assert.match(segItem, /h-\[38px\][^']*text-\[15px\][^']*data-\[state=on\]:font-medium/);
  assert.match(sheetContent, /text-center text-\[17px\] leading-\[22px\] font-semibold tracking-\[-0\.015em\]/);

  // 3. ProfileAddSheet dynamic outer-shadow blue ring, zero clipping scroll container, dynamic sticky footer border
  assert.doesNotMatch(addSheet, /border-m-blue\/45/);
  assert.doesNotMatch(addSheet, /bg-m-bg\/95/);
  assert.match(addSheet, /shadow-\(--m-card-active-ring\)/);
  assert.match(addSheet, /data-active-card=\{activeCard === 'remote-source' \? 'true' : undefined\}/);
  assert.match(addSheet, /data-active-card=\{activeCard === 'remote-name' \? 'true' : undefined\}/);
  assert.match(addSheet, /data-active-card=\{activeCard === 'remote-interval' \? 'true' : undefined\}/);
  assert.doesNotMatch(addSheet, /data-active-card=\{activeCard === 'remote-proxy' \? 'true' : undefined\}/);
  assert.match(addSheet, /data-active-card=\{activeCard === 'remote-advanced' \? 'true' : undefined\}/);
  assert.match(addSheet, /return tab === 'local' \? null : 'remote-source';/);
  assert.doesNotMatch(addSheet, /data-active-card=\{activeCard === 'local-source'/);
  assert.match(addSheet, /data-active-card=\{activeCard === 'local-name' \? 'true' : undefined\}/);
  assert.match(addSheet, /data-active-card=\{activeCard === 'local-advanced' \? 'true' : undefined\}/);
  assert.match(addSheet, /-mx-2 min-h-0 flex-1 overflow-y-auto px-2 pt-1\.5 pb-8/);
  assert.match(addSheet, /bg-m-sheet pt-3/);
  assert.match(addSheet, /rounded-\[var\(--m-r-cta\)\][^"]*font-semibold/);
  assert.doesNotMatch(addSheet, /onpointerdown/i);

  // 4. SettingsView: Logs moved into Tools group, inline node-icon subtitle (no external footnote), no grayed-out Sniff row, Advanced Settings entry in Network group
  const networkIdx = settingsView.indexOf('<!-- 网络 -->');
  const toolsIdx = settingsView.indexOf('<!-- 工具 -->');
  const systemIdx = settingsView.indexOf('<!-- 系统 -->');
  const aboutIdx = settingsView.indexOf('<!-- 关于 -->');
  const logsIdx = settingsView.indexOf("mobileNav.open('logs')");
  const advancedIdx = settingsView.indexOf("mobileNav.open('settings-advanced')");
  assert.ok(networkIdx > 0 && toolsIdx > networkIdx && systemIdx > toolsIdx && aboutIdx > systemIdx);
  assert.ok(logsIdx > toolsIdx && logsIdx < systemIdx, '日志 must reside inside 工具 group, not 关于');
  assert.ok(advancedIdx > networkIdx && advancedIdx < toolsIdx, '高级设置 must reside at bottom of 网络 group');
  assert.doesNotMatch(settingsView, /暂未开放|待内核支持|认不出地区的节点，会显示默认小图标/);
  assert.match(settingsView, /字母或国旗，未识别显示默认图标/);
  assert.match(settingsView, /流量嗅探、MTU 与自定义绕过网段/);

  // 5. AdvancedSettingsView route + real Zero Core sniffing controls + MTU & bypass
  assert.match(navSrc, /'settings-advanced'/);
  assert.match(historySyncSrc, /'settings-advanced'/);
  assert.match(shellSrc, /(?:import AdvancedSettingsView from '\.\/settings\/AdvancedSettingsView\.svelte'|const loadAdvancedSettingsView = \(\) =>\s*import\('\.\/settings\/AdvancedSettingsView\.svelte'\))/);
  assert.match(shellSrc, /activeRoute\.page === 'settings-advanced'/);
  assert.match(shellSrc, /activeRoute\.page === 'settings-advanced'\}\s*(?:<AdvancedSettingsView\b|<LazyMobileView\s+loader=\{loadAdvancedSettingsView\})/);
  assert.match(advancedView, /<MobileSubHeader title="高级设置" \/>/);

  // 6. Plan C: Compact X-style centered 48px headers on Nodes / Connections / Settings with safe-area-inset-top
  const nodesViewSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  const connsViewSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');
  for (const [label, src] of [
    ['NodesView', nodesViewSrc],
    ['ConnectionsView', connsViewSrc],
    ['SettingsView', settingsView],
  ]) {
    assert.match(src, /pt-\[env\(safe-area-inset-top,0px\)\]/, `${label} must honor safe-area-inset-top`);
    assert.match(src, /h-\[48px\]/, `${label} must use compact 48px top header`);
    assert.match(
      src,
      /text-center text-\[17px\] leading-\[22px\] font-semibold/,
      `${label} must use centered 17px Plan C title`,
    );
    assert.doesNotMatch(src, /text-\[22px\] leading-\[28px\]/, `${label} must not keep old large left-aligned title`);
  }
  assert.match(advancedView, /aria-label="流量嗅探"/);
  assert.match(advancedView, /aria-label="嗅探结果覆盖目标地址"/);
  assert.match(advancedView, /mobileApp\.setTunSniffEnabled/);
  assert.match(advancedView, /mobileApp\.setTunSniffOverrideDestination/);
  assert.doesNotMatch(advancedView, /(?:^|[\s"'`])dark:/m);
  assert.doesNotMatch(advancedView, /(?:^|[\s"'`])font-bold\b/m);
  assert.doesNotMatch(advancedView, /<style\b/);
  assert.doesNotMatch(advancedView, /<(?:input|select|textarea)\b/);

  // 6. TunDetailView simplified & honest Android interface label
  assert.doesNotMatch(tunDetailView, /MTU 与绕过规则|mobile-tun-mtu-input|自定义绕过规则/);
  assert.match(tunDetailView, /本地代理端口/);

  // 7. Effective clientEdits precedence for tun.dualStack, tun.mtu, tun.sniff, tun.sniffOverrideDestination
  const cfgWithEdits = {
    tun: { dualStack: true, mtu: 1500, sniff: true, sniffOverrideDestination: true },
    clientEdits: {
      'tun.dualStack': false,
      'tun.mtu': 1400,
      'tun.sniff': false,
      'tun.sniffOverrideDestination': false,
    },
  };
  assert.equal(helpers.readEffectiveTunDualStack(cfgWithEdits), false);
  assert.equal(helpers.readEffectiveTunMtu(cfgWithEdits), 1400);
  assert.equal(helpers.readEffectiveTunSniff(cfgWithEdits), false);
  assert.equal(helpers.readEffectiveTunSniffOverrideDestination(cfgWithEdits), false);

  const legacyCfg = { tun: { dualStack: true, mtu: 1500 } };
  assert.equal(helpers.readEffectiveTunDualStack(legacyCfg), true);
  assert.equal(helpers.readEffectiveTunMtu(legacyCfg), 1500);
  assert.equal(helpers.readEffectiveTunSniff(legacyCfg), true);
  assert.equal(helpers.readEffectiveTunSniffOverrideDestination(legacyCfg), true);
});

test('Audit-sol fixes #3-#8: focus ring, WCAG contrast tokens, disabled children, wrap gap, outbound identity, and near-action feedback', () => {
  const appCss = readFileSync('src/app.css', 'utf8');
  const nodeSearchSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodeSearchView.svelte', 'utf8');
  const nodesViewSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  const addSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const logsViewSrc = readFileSync('src/lib/components/mobile-v2/settings/LogsView.svelte', 'utf8');
  const connsViewSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');
  const connDetailSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionDetailView.svelte', 'utf8');
  const rulesViewSrc = readFileSync('src/lib/components/mobile-v2/rules/RulesView.svelte', 'utf8');
  const profileDetailSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');

  // #3: NodeSearchView resting shadow differs from :focus-visible ring + explicit outline
  assert.match(nodeSearchSrc, /shadow-\(--m-card-shadow\)[\s\S]*?focus-visible:shadow-\(--m-card-active-ring\)[\s\S]*?focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue/);

  // #4: Contrast tokens (WCAG 4.5:1) & expand chevrons (>= 3:1 via text-m-muted)
  const hexLum = (hex) => {
    const rgb = [0, 2, 4].map((i) => parseInt(hex.slice(1 + i, 3 + i), 16) / 255);
    const lin = rgb.map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
  };
  const contrast = (a, b) => {
    const la = hexLum(a);
    const lb = hexLum(b);
    return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
  };
  const lightBlock = appCss.slice(appCss.indexOf('/* Zero Mobile UI v2 light tokens */'), appCss.indexOf(':root[data-mobile-theme="dark"]'));
  const darkBlock = appCss.slice(appCss.indexOf(':root[data-mobile-theme="dark"]'), appCss.indexOf(':root[data-mobile-theme="orange"]'));
  const orangeBlock = appCss.slice(appCss.indexOf(':root[data-mobile-theme="orange"]'), appCss.indexOf(':root[data-mobile-theme="pink"]'));
  const mintBlock = appCss.slice(appCss.indexOf(':root[data-mobile-theme="mint"]'), appCss.indexOf(':root[data-mobile-theme="peach"]'));
  const peachBlock = appCss.slice(appCss.indexOf(':root[data-mobile-theme="peach"]'), appCss.indexOf('[data-mobile-theme-bridge]'));
  const readToken = (block, name) => {
    const m = block.match(new RegExp(`${name}:\\s*(#[0-9A-Fa-f]{6});`));
    assert.ok(m, `missing ${name}`);
    return m[1];
  };
  assert.ok(contrast('#FFFFFF', readToken(lightBlock, '--m-accent-solid')) >= 4.5, 'light --m-accent-solid must reach >= 4.5:1 with white');
  assert.ok(contrast('#FFFFFF', readToken(mintBlock, '--m-accent-solid')) >= 4.5, 'mint --m-accent-solid must reach >= 4.5:1 with white');
  assert.ok(contrast('#FFFFFF', readToken(peachBlock, '--m-accent-solid')) >= 4.5, 'peach --m-accent-solid must reach >= 4.5:1 with white');
  for (const [label, block] of [
    ['light', lightBlock],
    ['dark', darkBlock],
    ['orange', orangeBlock],
  ]) {
    const ph = readToken(block, '--m-placeholder');
    for (const bgToken of ['--m-card', '--m-fill', '--m-seg']) {
      const bg = readToken(block, bgToken);
      assert.ok(contrast(ph, bg) >= 4.5, `${label} --m-placeholder (${ph}) on ${bgToken} (${bg}) must reach >= 4.5:1`);
    }
  }
  for (const [label, block] of [
    ['mint', mintBlock],
    ['peach', peachBlock],
  ]) {
    const ph = readToken(block, '--m-placeholder');
    for (const bgToken of ['--m-card', '--m-bg', '--m-fill', '--m-seg']) {
      const bg = readToken(block, bgToken);
      assert.ok(contrast(ph, bg) >= 4.5, `${label} --m-placeholder (${ph}) on ${bgToken} (${bg}) must reach >= 4.5:1`);
    }
  }
  assert.match(nodesViewSrc, /<ChevronDown size=\{16\} strokeWidth=\{2\} class="flex-none text-m-muted"/);
  assert.match(nodesViewSrc, /<ChevronUp size=\{16\} strokeWidth=\{2\} class="flex-none text-m-muted"/);
  assert.match(nodesViewSrc, /class="flex-none text-m-muted transition-transform duration-150 \{expanded \? 'rotate-180' : 'rotate-0'\}"/);
  assert.match(addSheetSrc, /<ChevronDown size=\{16\} strokeWidth=\{2\} class="flex-none text-m-muted" aria-hidden="true" \/>\s*<\/button>\s*<!-- Expanded Advanced Options Card -->/);

  // #5: Solid-disabled buttons propagate muted color to descendants and mute colored tiles
  assert.match(appCss, /button\[class\*="disabled:text-m-disabled-fg"\]:disabled \* \{\s*color: var\(--m-disabled-fg\);/);
  assert.match(appCss, /button\[class\*="disabled:text-m-disabled-fg"\]:disabled \[class\*="bg-m-tile-"\] \{\s*background-color: var\(--m-fill\);\s*color: var\(--m-disabled-fg\);/);

  // #6: Compact filter chips prevent wrapped pseudo-element vertical overlap (6px + 6px <= 12px gap-y-3)
  assert.match(logsViewSrc, /flex-wrap gap-x-2 gap-y-3 px-4 pt-1\.5 pb-3/);
  assert.match(rulesViewSrc, /flex-wrap items-center gap-x-1\.5 gap-y-3 px-4 pt-0\.5 pb-2/);

  // #7: ConnectionRequestCard uses real hop resolution and connections-stage preserves region fallback
  const connReqCardSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionRequestCard.svelte', 'utf8');
  const connStageSrc = readFileSync('src/lib/features/mobile-v2/connections-stage.ts', 'utf8');
  assert.match(connReqCardSrc, /resolveConnectionHops\(conn\)/);
  assert.match(connStageSrc, /extractNodeRegion\(trimmed\)\.code \|\| trimmed/);
  assert.match(connDetailSrc, /formatConnectionNodeLabel\(/);

  // #8: Save error & unsupported disconnect notice appear above scroll containers near header actions
  const detailHeaderIdx = profileDetailSrc.indexOf('<MobileSubHeader title={profile?.name ?? \'配置详情\'} right={saveBtn} />');
  const detailSaveErrorIdx = profileDetailSrc.indexOf('{#if saveError}');
  const detailScrollIdx = profileDetailSrc.indexOf('overflow-y-auto');
  assert.ok(
    detailHeaderIdx > 0 && detailSaveErrorIdx > detailHeaderIdx && detailSaveErrorIdx < detailScrollIdx,
    'ProfileDetailView saveError alert must be placed between header and scroll container',
  );

  assert.doesNotMatch(
    connsViewSrc,
    /批量关闭|connections-close-all|暂不支持手动断开连接/,
    'ConnectionsView must not display batch close action or orphaned disconnect notice',
  );
});

test('HomeView plain side-by-side System Proxy + TUN toggles and independent power/capture lifecycle', () => {
  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
  const androidVpnSrc = readFileSync('src-tauri/src/mobile_host/android_vpn.rs', 'utf8');
  const vpnServiceSrc = readFileSync(
    'src-tauri/crates/native-io/android/src/main/java/org/zerodenet/znetsink/nativeio/ZNetVpnService.kt',
    'utf8',
  );

  // 1. Plain no-icon side-by-side pair: left = 系统代理, right = TUN 模式
  assert.doesNotMatch(homeSrc, /\bShield\b/, 'HomeView must not render the old Shield icon tile');
  assert.doesNotMatch(homeSrc, /bg-m-tile-/, 'HomeView capture cards must not render colored icon blocks');
  const pairStart = homeSrc.indexOf('grid-cols-2');
  const trafficStart = homeSrc.indexOf('<!-- Live Traffic Card');
  assert.ok(pairStart > 0 && trafficStart > pairStart, 'HomeView must render 2-column toggle grid above Live Traffic');
  const pairSection = homeSrc.slice(pairStart, trafficStart);
  const sysIdx = pairSection.indexOf('系统代理');
  const tunIdx = pairSection.indexOf('TUN 模式');
  assert.ok(sysIdx > 0 && tunIdx > sysIdx, '系统代理 card must be on the left and TUN 模式 card on the right');
  assert.match(pairSection, /mobileApp\.systemProxyEnabled/);
  assert.match(pairSection, /mobileApp\.setSystemProxyEnabled/);
  assert.match(pairSection, /mobileApp\.tunEnabled/);
  assert.match(pairSection, /mobileApp\.setTunEnabled/);
  assert.match(pairSection, /disabled=\{systemProxyUnsupported \|\| mobileApp\.isSwitchingSystemProxy\}/);
  assert.match(pairSection, /disabled=\{vpnUnsupported \|\| mobileApp\.isSwitchingTun\}/);
  assert.match(homeSrc, /systemProxyUnsupported[\s\S]*?'需 Android 10\+'[\s\S]*?'暂不支持'/);
  assert.doesNotMatch(pairSection, /ChevronRight/, 'plain capture cards must not show chevrons');

  // 2. Frontend independence: tunEnabled reflects runtime only; togglePower never calls desktop Lite guiState.connect/disconnect
  assert.match(
    stateSrc,
    /get tunEnabled\(\): boolean \{\s*if \(this\.demoMode\) return this\.demoTunEnabled;\s*return Boolean\(guiState\.tunStatus\?\.enabled\);\s*\}/,
    'mobileApp.tunEnabled must not merge savedTunEnabled',
  );
  assert.doesNotMatch(
    stateSrc,
    /\bguiState\.(connect|disconnect)\(/,
    'mobileApp.togglePower must never invoke desktop Lite combined-capture guiState.connect()/disconnect()',
  );
  assert.match(stateSrc, /await stopCoreProcess\(\)/, 'non-Android togglePower OFF must stop core process cleanly');
  assert.match(stateSrc, /await guiState\.startCore\(\)/, 'non-Android togglePower ON must start proxy core only');
  assert.match(stateSrc, /await enableAndroidTun\(\)/, 'Android setTunEnabled(true) must call native gui_tun_enable directly');
  assert.match(stateSrc, /await disableAndroidTun\(\)/, 'Android setTunEnabled(false) must call native gui_tun_disable directly');

  // 3. Visual connection state tracks proxy runtime independently of TUN/VPN takeover
  assert.equal(
    helpers.resolveMobileConnectionVisualState({
      demoMode: false,
      demoConnState: 'disconnected',
      mobileConnecting: false,
      guiIsConnecting: false,
      guiIsConnected: false,
      guiConnectionState: 'connected',
      platform: { mobile: true, vpnSupported: true, kernelState: 'ready', vpnState: 'off' },
    }),
    'connected',
  );
  assert.equal(
    helpers.resolveMobileConnectionVisualState({
      demoMode: false,
      demoConnState: 'disconnected',
      mobileConnecting: false,
      guiIsConnecting: false,
      guiIsConnected: false,
      guiConnectionState: 'connected',
      platform: { mobile: true, vpnSupported: true, kernelState: 'ready', vpnState: 'not-authorized' },
    }),
    'connected',
  );
  assert.equal(
    helpers.resolveMobileConnectionVisualState({
      demoMode: false,
      demoConnState: 'disconnected',
      mobileConnecting: false,
      guiIsConnecting: false,
      guiIsConnected: false,
      guiConnectionState: 'disconnected',
      platform: { mobile: true, vpnSupported: true, kernelState: 'unavailable', vpnState: 'off' },
    }),
    'disconnected',
  );
  assert.equal(
    helpers.resolveMobileConnectionVisualState({
      demoMode: false,
      demoConnState: 'disconnected',
      mobileConnecting: false,
      guiIsConnecting: false,
      guiIsConnected: false,
      guiProcessRunning: true,
      guiConnectionState: 'disconnected',
      platform: { mobile: false, vpnSupported: false, vpnState: 'off' },
    }),
    'connected',
  );

  // 4. Android native layer independence
  assert.match(androidVpnSrc, /\.vpn_start_proxy\(&start_request\)/, 'android_vpn::connect must start proxy-only runtime');
  assert.match(androidVpnSrc, /\.vpn_detach_tun\(\)/, 'android_vpn::tun_disable must detach TUN without stopping proxy');
  assert.match(vpnServiceSrc, /fun requestStartProxy\(/, 'ZNetVpnService must support proxy-only startup');
  assert.match(vpnServiceSrc, /fun requestDetachTun\(/, 'ZNetVpnService must support TUN-only detach');
  assert.match(vpnServiceSrc, /override fun onRevoke\(\)[\s\S]*?detachTunnelOnly\(revoked = true\)/, 'onRevoke must only detach TUN');
});

test('Kubai top status toast: tone inference, 3s lifecycle, top-center visual contract, and connect/disconnect/proxy/TUN triggers', () => {
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const appCss = readFileSync('src/app.css', 'utf8');

  // 1. Pure toast helper semantics & 3s auto-dismiss duration
  assert.equal(helpers.MOBILE_TOAST_DURATION_MS, 3000);
  assert.equal(helpers.inferMobileToastTone('已连接'), 'success');
  assert.equal(helpers.inferMobileToastTone('代理连接已建立'), 'success');
  assert.equal(helpers.inferMobileToastTone('已断开'), 'off');
  assert.equal(helpers.inferMobileToastTone('代理连接已断开'), 'off');
  assert.equal(helpers.inferMobileToastTone('已停止节点延迟测速'), 'off');
  assert.equal(helpers.inferMobileToastTone('节点延迟测速已完成'), 'info');
  assert.equal(helpers.inferMobileToastTone('节点延迟测速未成功'), 'error');
  assert.equal(helpers.inferMobileToastTone('节点延迟测速已超时'), 'error');
  assert.equal(helpers.inferMobileToastTone('系统代理已开启'), 'info');
  assert.equal(helpers.inferMobileToastTone('系统代理已关闭'), 'off');
  assert.equal(helpers.inferMobileToastTone('TUN 模式已开启'), 'info');
  assert.equal(helpers.inferMobileToastTone('TUN 模式已关闭'), 'off');
  assert.equal(helpers.inferMobileToastTone('系统代理切换失败'), 'error');
  assert.equal(helpers.inferMobileToastTone('未能确认 TUN 已开启，请重试'), 'error');
  assert.equal(helpers.inferMobileToastTone('请先导入配置文件'), 'error');
  assert.equal(helpers.inferMobileToastTone('已复制订阅链接'), 'info');
  assert.equal(helpers.inferMobileToastTone('已关闭 1 条，2 条断开失败'), 'error');

  assert.deepEqual(helpers.createMobileToastPayload(1, '代理连接已建立', { tone: 'success' }), {
    id: 1,
    message: '代理连接已建立',
    tone: 'success',
  });
  assert.deepEqual(helpers.createMobileToastPayload(2, '已切换配置为', '主力订阅'), {
    id: 2,
    message: '已切换配置为',
    highlight: '主力订阅',
    tone: 'info',
  });
  assert.deepEqual(helpers.createMobileToastPayload(3, '自定义错误', { tone: 'error' }), {
    id: 3,
    message: '自定义错误',
    tone: 'error',
  });

  // 1b. Proxy-disconnected toast resolves to the dedicated theme-adaptive 'disconnect' icon tone while preserving tone === 'off'
  assert.equal(
    helpers.resolveMobileToastIconTone({ tone: 'off', message: '代理连接已断开' }),
    'disconnect',
  );
  assert.equal(
    helpers.resolveMobileToastIconTone({ tone: 'off', message: ' 代理连接已断开 ' }),
    'disconnect',
  );
  for (const otherOffMessage of [
    '系统代理已关闭',
    'TUN 模式已关闭',
    '配置或内核变更，测速已中断',
    '当前分组暂无可测速节点',
    '已停止测速 (2/5)',
    '已断开该连接',
    '该连接已结束',
    '已关闭流量嗅探',
    '已关闭自动更新',
    '已关闭启动后自动连接',
    '已关闭开机自启',
  ]) {
    assert.equal(
      helpers.resolveMobileToastIconTone({ tone: 'off', message: otherOffMessage }),
      'off',
      `other off toast "${otherOffMessage}" must keep the off power icon`,
    );
  }
  assert.equal(helpers.resolveMobileToastIconTone({ tone: 'error', message: '请先导入配置文件' }), 'error');
  assert.equal(helpers.resolveMobileToastIconTone({ tone: 'error', message: '系统代理切换失败' }), 'error');
  assert.equal(helpers.resolveMobileToastIconTone({ tone: 'success', message: '代理连接已建立' }), 'success');
  assert.equal(helpers.resolveMobileToastIconTone({ tone: 'info', message: '系统代理已开启' }), 'info');
  assert.equal(helpers.resolveMobileToastIconTone({ tone: 'progress', message: '正在更新订阅...' }), 'progress');

  // 2. MobileAppShell top-centered Kubai card visuals, enter-from-top motion, no buttons, single-slot key
  assert.match(shellSrc, /data-slot="mobile-status-toast"/);
  assert.match(shellSrc, /data-toast-tone=\{activeToast\.tone\}/);
  assert.match(shellSrc, /\{@const iconTone = resolveMobileToastIconTone\(activeToast\)\}/);
  assert.match(shellSrc, /MOBILE_TOAST_TILE_CLASSES\[iconTone\]/);
  assert.match(shellSrc, /disconnect:\s*'bg-m-toast-disconnect-bg text-m-toast-disconnect-fg'/);
  assert.match(shellSrc, /\{#if iconTone === 'off'\}/);
  assert.match(shellSrc, /\{:else if iconTone === 'error' \|\| iconTone === 'disconnect'\}/);
  assert.match(shellSrc, /: activeToast\.tone === 'error'\s*\?\s*'line-clamp-2 break-words'/);
  assert.match(shellSrc, /top-\[calc\(env\(safe-area-inset-top,0px\)\+10px\)\]/);
  assert.doesNotMatch(shellSrc, /bottom-\[calc\(72px\+env\(safe-area-inset-bottom,0px\)\)\]/);
  assert.doesNotMatch(shellSrc, /from '@lucide\/svelte'/, 'MobileAppShell toast must replace lucide Info icon');
  assert.match(shellSrc, /\{#key activeToast\.id\}/);
  assert.match(shellSrc, /animate-m-toast-in/);
  assert.match(shellSrc, /min-w-\[164px\]/);
  assert.match(shellSrc, /rounded-\[16px\]/);
  assert.match(shellSrc, /from-\[#FFFFFF\] to-\[#F7F9FC\]/);
  assert.match(shellSrc, /border-\[rgba\(214,219,227,0\.95\)\]/);
  assert.match(shellSrc, /bg-\[#E7F8EE\] text-\[#1F9D4D\]/);
  assert.match(shellSrc, /bg-\[#E8F1FF\] text-\[#007AFF\]/);
  assert.match(shellSrc, /bg-\[#EDF0F5\] text-\[#647082\]/);
  assert.match(shellSrc, /bg-\[#FFECEA\] text-\[#D70015\]/);
  assert.match(shellSrc, /M5 12\.5l4\.2 4\.2L19 7\.2/);
  assert.match(shellSrc, /M12 3\.5v7\.5/, 'off toast must render Power icon stem instead of dash');
  assert.match(shellSrc, /M17\.2 6\.6a7\.5 7\.5 0 1 1-10\.4 0/, 'off toast must render Power icon arc');
  assert.match(shellSrc, /M12 7\.2v5\.8/, 'disconnect/error toast must reuse the existing exclamation stem');
  assert.match(shellSrc, /cx="12" cy="16\.8" r="1\.35"/, 'disconnect/error toast must reuse the existing exclamation dot');
  assert.doesNotMatch(shellSrc, /M6\.5 12h11/, 'off toast must no longer render raw horizontal dash');
  assert.match(appCss, /@keyframes m-toast-in/);
  assert.match(appCss, /translateY\(-12px\)/);

  // 2b. Theme-adaptive disconnect toast variables exist across all 7 themes with >= 3:1 icon contrast
  assert.match(appCss, /--color-m-toast-disconnect-bg:\s*var\(--m-toast-disconnect-bg\);/);
  assert.match(appCss, /--color-m-toast-disconnect-fg:\s*var\(--m-toast-disconnect-fg\);/);
  assert.equal((appCss.match(/--m-toast-disconnect-bg:/g) ?? []).length, 7, 'all 7 themes must define --m-toast-disconnect-bg');
  assert.equal((appCss.match(/--m-toast-disconnect-fg:/g) ?? []).length, 7, 'all 7 themes must define --m-toast-disconnect-fg');

  const parseHexRgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  const rgbLum = (rgb) => {
    const lin = rgb.map((v) => {
      const s = v / 255;
      return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
  };
  const rgbContrast = (a, b) => {
    const la = rgbLum(a);
    const lb = rgbLum(b);
    return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
  };
  const compositeOver = (fg, alpha, bg) => fg.map((c, i) => c * alpha + bg[i] * (1 - alpha));
  const readVar = (block, name) => {
    const m = block.match(new RegExp(`${name}:\\s*([^;]+);`));
    assert.ok(m, `missing ${name}`);
    return m[1].trim();
  };
  const resolveColor = (block, expr) => {
    if (expr.startsWith('#')) return { rgb: parseHexRgb(expr), alpha: 1 };
    const varRef = expr.match(/^var\((--m-[a-z0-9-]+)\)$/);
    if (varRef) return resolveColor(block, readVar(block, varRef[1]));
    const rgbaMatch = expr.match(/^rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([0-9.]+)\s*\)$/);
    if (rgbaMatch) {
      return {
        rgb: [Number(rgbaMatch[1]), Number(rgbaMatch[2]), Number(rgbaMatch[3])],
        alpha: Number(rgbaMatch[4]),
      };
    }
    const mixMatch = expr.match(/^color-mix\(\s*in srgb\s*,\s*([^\s,]+)\s+([0-9.]+)%\s*,\s*transparent\s*\)$/);
    if (mixMatch) {
      const base = resolveColor(block, mixMatch[1]);
      return { rgb: base.rgb, alpha: base.alpha * (Number(mixMatch[2]) / 100) };
    }
    throw new Error(`Unsupported color expression: ${expr}`);
  };
  const disconnectThemeBlocks = [
    ['light', appCss.slice(appCss.indexOf('/* Zero Mobile UI v2 light tokens */'), appCss.indexOf(':root[data-mobile-theme="dark"]')), ['#FFFFFF', '#F7F9FC']],
    ['dark', appCss.slice(appCss.indexOf(':root[data-mobile-theme="dark"]'), appCss.indexOf(':root[data-mobile-theme="orange"]')), ['#25252A', '#1D1D22']],
    ['orange', appCss.slice(appCss.indexOf(':root[data-mobile-theme="orange"]'), appCss.indexOf(':root[data-mobile-theme="pink"]')), ['#FFFFFF', '#F7F9FC']],
    ['pink', appCss.slice(appCss.indexOf(':root[data-mobile-theme="pink"]'), appCss.indexOf(':root[data-mobile-theme="lavender"]')), ['#FFFFFF', '#F7F9FC']],
    ['lavender', appCss.slice(appCss.indexOf(':root[data-mobile-theme="lavender"]'), appCss.indexOf(':root[data-mobile-theme="mint"]')), ['#FFFFFF', '#F7F9FC']],
    ['mint', appCss.slice(appCss.indexOf(':root[data-mobile-theme="mint"]'), appCss.indexOf(':root[data-mobile-theme="peach"]')), ['#FFFFFF', '#F7F9FC']],
    ['peach', appCss.slice(appCss.indexOf(':root[data-mobile-theme="peach"]'), appCss.indexOf('[data-mobile-theme-bridge]')), ['#FFFFFF', '#F7F9FC']],
  ];
  for (const [themeName, block, pillStops] of disconnectThemeBlocks) {
    const bgExpr = readVar(block, '--m-toast-disconnect-bg');
    const fgExpr = readVar(block, '--m-toast-disconnect-fg');
    const bg = resolveColor(block, bgExpr);
    const fg = resolveColor(block, fgExpr);
    assert.equal(fg.alpha, 1, `${themeName} --m-toast-disconnect-fg must be opaque`);
    if (themeName === 'light') {
      assert.equal(bgExpr, '#FFECEA', 'light --m-toast-disconnect-bg must match the light error tile background');
      assert.equal(fgExpr, '#D70015', 'light --m-toast-disconnect-fg must match the light error icon colour');
    } else if (themeName === 'dark') {
      assert.equal(bgExpr, '#2B2D35', 'dark --m-toast-disconnect-bg must match the original dark off tile background');
      assert.equal(fgExpr, '#AEB6C4', 'dark --m-toast-disconnect-fg must match the original dark off icon colour');
    }
    for (const pillStop of pillStops) {
      const compositedBg = compositeOver(bg.rgb, bg.alpha, parseHexRgb(pillStop));
      const ratio = rgbContrast(fg.rgb, compositedBg);
      assert.ok(
        ratio >= 3,
        `${themeName} disconnect icon (${fgExpr}) on ${bgExpr} over ${pillStop} must reach >= 3:1 (got ${ratio.toFixed(2)}:1)`,
      );
    }
  }

  const toastStart = shellSrc.indexOf('data-slot="mobile-status-toast"');
  const toastEnd = shellSrc.indexOf('<!-- Active root tab or pushed subpage -->');
  assert.ok(toastStart > 0 && toastEnd > toastStart);
  const toastMarkup = shellSrc.slice(toastStart, toastEnd);
  assert.doesNotMatch(toastMarkup, /<button\b/, 'Kubai status toast must contain no buttons');

  // 3. Connect / disconnect / system proxy / TUN success & preserved failure toasts in state.svelte.ts
  assert.match(stateSrc, /this\.showToast\('代理连接已建立', \{ tone: 'success' \}\)/);
  assert.match(stateSrc, /this\.showToast\('代理连接已断开', \{ tone: 'off' \}\)/);
  assert.doesNotMatch(stateSrc, /this\.showToast\('(?:已断开|已连接|测速完成|测速失败|测速超时|已停止测速)'/);
  assert.match(stateSrc, /enabled \? '系统代理已开启' : '系统代理已关闭'/);
  assert.match(stateSrc, /enabled \? 'TUN 模式已开启' : 'TUN 模式已关闭'/);
  assert.match(stateSrc, /this\.showToast\(res\.message \|\| '系统代理切换失败', \{ tone: 'error' \}\)/);
  assert.match(stateSrc, /this\.showToast\(res\.message \|\| 'TUN 切换失败', \{ tone: 'error' \}\)/);
  assert.match(stateSrc, /formatMobileErrorMessage\(err, enabled \? '开启 TUN 失败' : '关闭 TUN 失败'\)/);
  assert.match(stateSrc, /MOBILE_TOAST_DURATION_MS/);
});

test('HomeView profile info card, inline refresh beside name, conditional traffic bar, and under-power compact node summary', () => {
  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const helpersSrc = readFileSync('src/lib/features/mobile-v2/helpers.ts', 'utf8');
  const regionBadgeSrc = readFileSync('src/lib/components/mobile-v2/shared/RegionBadge.svelte', 'utf8');
  const avatarSrc = readFileSync('src/lib/components/mobile-v2/shared/ProfileAvatar.svelte', 'utf8');

  // 1. formatProfileTimestamp & managed-source helpers distinguish subscription sync time, local save time, and managed sources
  const tsStart = helpersSrc.indexOf('export function formatRelativeUpdated(');
  const tsEnd = helpersSrc.indexOf('export const MAX_PROFILE_NAME_LENGTH');
  assert.ok(tsStart >= 0 && tsEnd > tsStart, 'formatRelativeUpdated + formatProfileTimestamp block must exist');
  const tsJs = stripTypeScriptTypes(helpersSrc.slice(tsStart, tsEnd), { mode: 'strip' }).replace(
    /\bexport\s+(?=(?:function|const)\b)/g,
    '',
  );
  const {
    formatProfileTimestamp,
    formatLocalProfileImportTime,
    canRefreshProfileSubscription,
  } = new Function(
    `${tsJs}\nreturn { formatProfileTimestamp, formatLocalProfileImportTime, canRefreshProfileSubscription };`,
  )();
  const twoMinAgo = Date.now() - 2 * 60 * 1000;
  const twoHoursAgo = Date.now() - 2 * 60 * 60 * 1000;
  assert.equal(
    formatProfileTimestamp({ kind: 'subscription', updatedAtMs: twoHoursAgo, lastSyncAtMs: twoMinAgo }),
    '2 分钟前同步',
  );
  assert.equal(
    formatProfileTimestamp({ kind: 'subscription', updatedAtMs: twoMinAgo, lastSyncAtMs: null }),
    '未同步',
  );
  assert.equal(formatProfileTimestamp({ kind: 'local', updatedAtMs: twoMinAgo }), '2 分钟前保存');
  assert.equal(formatProfileTimestamp({ kind: 'local', updatedAtMs: null }), '本地配置');
  // 1b. Local config import time renders as an absolute local date-time (App date style + H:mm)
  const localImportAt = new Date(2026, 11, 7, 14, 32, 5).getTime();
  assert.equal(formatLocalProfileImportTime(localImportAt), '2026/12/7 14:32');
  assert.equal(
    formatLocalProfileImportTime(new Date(2026, 0, 1, 9, 5, 0).getTime()),
    '2026/1/1 9:05',
  );
  assert.equal(formatLocalProfileImportTime(null), '本地导入');
  assert.equal(formatLocalProfileImportTime(Number.NaN), '本地导入');
  assert.equal(formatLocalProfileImportTime(0), '本地导入');
  // 1c. The detail page prefers the persisted creation time and only falls back
  // to the last update time for records that predate it.
  const detailImportTime = (createdAtMs, updatedAtMs) =>
    formatLocalProfileImportTime(createdAtMs && createdAtMs > 0 ? createdAtMs : updatedAtMs);
  assert.equal(detailImportTime(localImportAt, twoMinAgo), '2026/12/7 14:32');
  const renamedAt = new Date(2026, 11, 20, 8, 0, 0).getTime();
  assert.equal(detailImportTime(0, renamedAt), '2026/12/20 8:00');
  assert.equal(detailImportTime(undefined, undefined), '本地导入');
  // 1d. Backend creation time is carried through the TS type, the mapper and demo data.
  const domainSrc = readFileSync('src/lib/types/domain.ts', 'utf8');
  assert.match(domainSrc, /createdAtUnixMs: number;/);
  const demoDataSrc = readFileSync('src/lib/features/mobile-v2/demo-data.ts', 'utf8');
  assert.match(demoDataSrc, /createdAtMs\?: number;/);
  assert.match(
    demoDataSrc,
    /createdAtMs: Date\.now\(\) - 12 \* 24 \* 60 \* 60 \* 1000/,
    'demo local backup profile needs a real creation time older than its update time',
  );
  assert.equal(canRefreshProfileSubscription({ kind: 'subscription' }), true);
  assert.equal(canRefreshProfileSubscription({ kind: 'local' }), false);
  assert.equal(canRefreshProfileSubscription(null), false);
  assert.doesNotMatch(helpersSrc, /managedSource|isManagedProfileSource/);

  // 2. Compact node basic info sits under PowerOrb and ABOVE the profile card, with old node row removed from profile card
  const powerIdx = homeSrc.indexOf('<PowerOrb');
  const nodeSummaryIdx = homeSrc.indexOf('data-home-node-summary');
  const profileCardIdx = homeSrc.indexOf('data-tour-target="profile"');
  const modeIdx = homeSrc.indexOf('data-tour-target="mode"');
  assert.ok(
    powerIdx > 0 && nodeSummaryIdx > powerIdx && profileCardIdx > nodeSummaryIdx && modeIdx > profileCardIdx,
    'HomeView order must be PowerOrb -> compact node summary -> profile info card -> proxy mode',
  );
  const nodeSummarySection = homeSrc.slice(nodeSummaryIdx, profileCardIdx);
  const profileCardSection = homeSrc.slice(profileCardIdx, modeIdx);

  assert.match(nodeSummarySection, /<RegionBadge\s+name=\{currentNode\.tag\}\s+size="xs"\s*\/>/);
  assert.match(nodeSummarySection, /\{currentNodeName\} · \{currentNodeProto\}/);
  assert.match(nodeSummarySection, /\{Math\.round\(currentNode\.delayMs\)\} ms/);
  assert.doesNotMatch(nodeSummarySection, /\b(server|host|port|address)\b/i, 'node summary must not show server address or port');

  assert.doesNotMatch(profileCardSection, /<RegionBadge\b/, 'profile card must not keep the old node row below config');
  assert.doesNotMatch(profileCardSection, /上次延迟/, 'profile card must not keep old latency row');

  // 3. Profile info card: avatar, name + fusion subscription-list download icon beside name (remote subscriptions only), only ChevronRight on right
  assert.match(profileCardSection, /<ProfileAvatar[\s\S]*?seed=\{activeProfile\.id\}[\s\S]*?size="lg"/);
  assert.match(
    profileCardSection,
    /\{activeProfile\.name\}[\s\S]*?\{#if canRefreshActiveProfile\}[\s\S]*?data-home-profile-refresh[\s\S]*?<svg[\s\S]*?viewBox="0 0 24 24"[\s\S]*?#D7E6FF[\s\S]*?#B7D0FF[\s\S]*?#8FB4FF[\s\S]*?#0A66FF/,
    'fusion subscription-update SVG icon must sit right beside activeProfile.name and only render for remote subscriptions',
  );
  assert.match(homeSrc, /canRefreshProfileSubscription\(activeProfile\)/);
  assert.doesNotMatch(homeSrc, /isManagedProfileSource|插件托管/);
  assert.match(homeSrc, /formatProfileTimestamp\(activeProfile\)/);
  assert.match(profileCardSection, /<ChevronRight\b/);
  assert.doesNotMatch(
    homeSrc,
    /\b(ChevronDown|ChevronUp|Ellipsis|RefreshCw|RotateCw)\b/,
    'HomeView must not render dropdown chevrons, three-dot menus, RefreshCw, or RotateCw',
  );

  // 4. Separate click targets: card jump opens profiles/nodes; refresh button stops propagation and guards against local configs
  assert.match(profileCardSection, /data-home-profile-jump[\s\S]*?onclick=\{\(\) => mobileNav\.openProfiles\(\)\}/);
  assert.match(profileCardSection, /e\.stopPropagation\(\);\s*void handleUpdateActiveProfile\(activeProfile\);/);
  assert.match(homeSrc, /if \(!canRefreshProfileSubscription\(profile\) \|\| mobileApp\.isUpdatingProfile\(profile\.id\)\) return;/);
  assert.match(homeSrc, /await mobileApp\.updateProfileSubscription\(profile\.id\);/);

  // 5. Traffic usage / expiry / progress bar strictly conditional on activeProfileTraffic (hidden when no traffic info)
  assert.match(homeSrc, /formatSubscriptionTraffic\(activeProfile\)/);
  assert.match(
    profileCardSection,
    /\{#if activeProfileTraffic\}[\s\S]*?activeProfileTraffic\.usageLabel[\s\S]*?activeProfileTraffic\.expireLabel[\s\S]*?activeProfileTraffic\.clampedPercent !== null[\s\S]*?activeProfileTraffic\.barColorClass/,
  );

  // 6. Shared badge/avatar size variants + zero forbidden branding / dark: / <style>
  assert.match(regionBadgeSrc, /\bxs:\s*'h-\[24px\]/);
  assert.match(avatarSrc, /size === 'lg'/);
  assert.doesNotMatch(homeSrc, /(?:^|\s)dark:/, 'HomeView must use m-dark: tokens, never dark:');
  assert.doesNotMatch(homeSrc, /Clash|Karing/i, 'HomeView must not contain Clash or Karing branding');
});

test('ConnectionsView deplastic dog path stage, 按应用/按规则/按请求 flows, sorting, activity time, static/chained/mixed-hop scenes, and Settings 连接动画', async () => {
  const connsViewSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');
  const ratePairSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionRatePair.svelte', 'utf8');
  const reqCardSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionRequestCard.svelte', 'utf8');
  const appTabsListSrc = readFileSync('src/lib/components/AppTabs/List.svelte', 'utf8');
  const appReqsSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionAppRequestsView.svelte', 'utf8');
  const ruleReqsSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionRuleRequestsView.svelte', 'utf8');
  const sortBarSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionSortBar.svelte', 'utf8');
  const dogStageSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionDogStage.svelte', 'utf8');
  const appIconSrc = readFileSync('src/lib/components/mobile-v2/connections/AppServiceIcon.svelte', 'utf8');
  const connDetailSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionDetailView.svelte', 'utf8');
  const settingsSrc = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const historySyncSrc = readFileSync('src/lib/features/mobile-v2/history-sync.ts', 'utf8');
  const appCss = readFileSync('src/app.css', 'utf8');

  // 0. Plan A strict guards on new & updated connection views
  for (const [name, src] of [
    ['ConnectionsView', connsViewSrc],
    ['ConnectionRatePair', ratePairSrc],
    ['ConnectionRequestCard', reqCardSrc],
    ['ConnectionAppRequestsView', appReqsSrc],
    ['ConnectionRuleRequestsView', ruleReqsSrc],
    ['ConnectionSortBar', sortBarSrc],
    ['ConnectionDogStage', dogStageSrc],
    ['ConnectionDetailView', connDetailSrc],
  ]) {
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /\bdemoMode\b/, `${name} must not branch on demoMode`);
  }

  // 1. ConnectionsView keeps centered 48px "连接" header, blinking live dot only when connected, 按应用/按规则/按请求 tabs (no 按节点), and sort bar
  assert.match(connsViewSrc, /<div class="relative flex h-\[48px\] items-center justify-center">/);
  assert.match(
    connsViewSrc,
    /<h1 class="truncate text-center text-\[17px\] leading-\[22px\] font-semibold tracking-\[-0\.015em\] text-m-text">连接<\/h1>/,
  );
  assert.doesNotMatch(connsViewSrc, /批量关闭|connections-close-all|CloseAllConnectionsSheet|closeAllConnections|暂不支持手动断开连接/);
  assert.doesNotMatch(connsViewSrc, /connection-filter|按节点|按会话|按密钥|Clash|Karing|示例数据|演示数据|AnyTLS|TUIC/);
  assert.doesNotMatch(connsViewSrc, /条活动连接|\} 条\b/);
  assert.match(connsViewSrc, /个活动连接/);
  assert.match(connsViewSrc, /bg-\[var\(--m-live-dot\)\] m-live-dot-blink/);
  assert.doesNotMatch(connsViewSrc, /rgba\(52,199,89,0\.16\)/);
  assert.match(connsViewSrc, /数据信息/);
  assert.match(connsViewSrc, /id: 'app', label: '按应用'/);
  assert.match(connsViewSrc, /id: 'rule', label: '按规则'/);
  assert.match(connsViewSrc, /id: 'request', label: '按请求'/);
  assert.match(connsViewSrc, /<ConnectionSortBar/);
  assert.match(connsViewSrc, /data-app-aggregate-card=""/);
  assert.match(connsViewSrc, /data-rule-aggregate-card=""/);
  assert.match(connsViewSrc, /mobileNav\.open\('connection-app-requests'/);
  assert.match(connsViewSrc, /mobileNav\.open\('connection-rule-requests'/);
  assert.match(connsViewSrc, /mobileNav\.open\('connection-detail', \{ flowId: conn\.flowId \}\)/);
  assert.match(connsViewSrc, /<ConnectionDogStage/);
  assert.match(appReqsSrc, /<ConnectionSortBar/);
  assert.match(appReqsSrc, /mobileNav\.open\('connection-detail', \{ flowId: item\.flowId \}\)/);
  assert.match(ruleReqsSrc, /<ConnectionSortBar/);
  assert.match(ruleReqsSrc, /filterConnectionsByRuleKey\(/);
  assert.match(ruleReqsSrc, /mobileNav\.open\('connection-detail', \{ flowId: item\.flowId \}\)/);
  assert.match(shellSrc, /activeRoute\.page === 'connection-app-requests'/);
  assert.match(shellSrc, /activeRoute\.page === 'connection-rule-requests'/);
  assert.match(navSrc, /'connection-app-requests'/);
  assert.match(navSrc, /'connection-rule-requests'/);
  assert.match(historySyncSrc, /'connection-app-requests'/);
  assert.match(historySyncSrc, /'connection-rule-requests'/);

  // 1a. Sort bar contract: 排序 + 最新请求 / 连接数 / 流量 (hidden double-click toggles ↓/↑, no 最少 button)
  assert.match(sortBarSrc, />排序</);
  assert.match(sortBarSrc, /id: 'latest', label: '最新请求'/);
  assert.match(sortBarSrc, /id: 'count', label: '连接数'/);
  assert.match(sortBarSrc, /id: 'traffic', label: '流量'/);
  assert.match(sortBarSrc, /ondblclick=\{opt\.id === 'traffic' \? handleTrafficDblClick : undefined\}/);
  assert.match(sortBarSrc, /trafficDirection === 'asc' \? '↑' : '↓'/);
  assert.doesNotMatch(sortBarSrc, /最少/);

  // 1b. Deplastic live-blink animation & 7-theme semantic tokens + frameless rounded rate icons
  assert.match(appCss, /@keyframes m-live-blink\s*\{\s*0%, 100% \{\s*opacity: 1;\s*\}\s*50% \{\s*opacity: 0\.22;\s*\}\s*\}/);
  assert.match(appCss, /animation: m-live-blink 1\.2s ease-in-out infinite;/);
  assert.match(appCss, /--m-rate-down: #2563EB;/);
  assert.match(appCss, /--m-rate-up: #16964B;/);
  assert.equal((appCss.match(/--m-rate-down:/g) ?? []).length, 7, 'all 7 themes must define --m-rate-down');
  assert.equal((appCss.match(/--m-rate-up:/g) ?? []).length, 7, 'all 7 themes must define --m-rate-up');
  assert.equal((appCss.match(/--m-live-dot:/g) ?? []).length, 7, 'all 7 themes must define --m-live-dot');
  assert.equal((appCss.match(/--m-stage-active-border:/g) ?? []).length, 7, 'all 7 themes must define --m-stage-active-border');
  assert.match(connsViewSrc, /<ConnectionRatePair[\s\S]*variant="strip"/);
  assert.match(connsViewSrc, /<ConnectionRatePair[\s\S]*variant="stacked"/);
  assert.match(reqCardSrc, /<ConnectionRatePair[\s\S]*variant="stacked"/);
  assert.match(ratePairSrc, /w-\[82px\]/);
  assert.match(ratePairSrc, /data-rate-icon="down"/);
  assert.match(ratePairSrc, /data-rate-icon="up"/);
  assert.match(ratePairSrc, /<span class="sr-only">下载 <\/span>/);
  assert.match(ratePairSrc, /<span class="sr-only">上传 <\/span>/);
  assert.match(connsViewSrc, /text-m-blue-text/);
  assert.match(sortBarSrc, /text-m-blue-text/);
  assert.doesNotMatch(sortBarSrc, /after:bg-m-text/, 'secondary sort bar must not duplicate the primary filter tab underline');
  assert.match(
    appTabsListSrc,
    /:not\(\.znet-tabs-list-transparent\)\[data-variant='default'\]\s+\[data-slot='tabs-trigger'\]\.znet-tabs-trigger:is\(\[data-state='active'\], \[data-active\]\)/,
    'AppTabs transparent surface must not apply opaque segment-active background to active triggers',
  );

  // 2. ConnectionDogStage keeps yellow/black dogs untouched, adds leg-fixed third dog ('brown'), removes pink/purple halos & redundant rule/relay subtitles, and renders count on all chained landing cards (including direct)
  assert.match(dogStageSrc, /data-dog-style=\{dogStyle\}/);
  assert.match(dogStageSrc, /data-dog-meat=""/);
  assert.match(dogStageSrc, /znet-bone-pure-grad/);
  assert.match(dogStageSrc, /znet-meat-rich-grad/);
  assert.match(dogStageSrc, /#E3A154/); // yellow-white crown
  assert.match(dogStageSrc, /#343C4D/); // black-white skull mask
  assert.match(dogStageSrc, /znet-red-collar-grad/); // third dog crimson collar
  assert.match(dogStageSrc, /znet-cocoa-patch-grad/); // third dog warm cocoa back/tail patch
  assert.match(dogStageSrc, /znet-eye-patch-grad/); // third dog warm cocoa eye patch
  assert.match(dogStageSrc, /znet-near-leg-grad/); // third dog leg-fix near leg gradient
  assert.match(dogStageSrc, /#945B3E/); // third dog cocoa drop ear
  assert.match(dogStageSrc, /#EEE5DC/); // third dog leg-fix shaded far leg bottom
  assert.match(dogStageSrc, /farStrokeWidth:\s*'0\.82'/);
  assert.match(dogStageSrc, /nearStrokeWidth:\s*'0\.86'/);
  assert.match(dogStageSrc, /个连接/);
  assert.match(dogStageSrc, /border-\[var\(--m-stage-active-border\)\]/);
  assert.doesNotMatch(dogStageSrc, /rgba\(255,45,85,|rgba\(88,86,214,|rgba\(255,0,51,|stroke-opacity="0\.18"/);
  assert.doesNotMatch(dogStageSrc, />规则<\/span>/, 'rule stage card must not repeat "规则" inside the box');
  assert.doesNotMatch(dogStageSrc, />中转<\/span>/, 'relay stage card must not repeat "中转" below node name');
  assert.doesNotMatch(dogStageSrc, /isChainedDirectCard/, 'chained direct landing card must use unified landing template with count');
  assert.doesNotMatch(dogStageSrc, /justify-between/, 't442: app card single-line row must not stretch gap with justify-between');
  assert.match(dogStageSrc, /justify-start gap-\[3px\]/, 't442: app card single-line row keeps app name and count tight');
  assert.doesNotMatch(dogStageSrc, /--m-bar-track|sharePercent|h-\[3px\]/, 'non-chained node stage card must not render a bottom horizontal bar');
  assert.doesNotMatch(dogStageSrc, /Clash|Karing|示例数据|演示数据|Zero 枢纽|条\b|AnyTLS|TUIC/);
  assert.match(appIconSrc, /icons\/youtube\.svg/);

  // 3. ConnectionDetailView removes disconnect button & unsupported notice, places 活动时间 directly above 持续时长 (only when timestamp exists)
  assert.doesNotMatch(connDetailSrc, /mobileApp\.closeConnection/);
  assert.doesNotMatch(connDetailSrc, /断开此连接/);
  assert.doesNotMatch(connDetailSrc, /暂不支持手动断开连接/);
  assert.match(connDetailSrc, /返回连接列表/);
  assert.match(connDetailSrc, /<MobileSubHeader title="连接详情" \/>/);
  assert.match(connDetailSrc, /formatConnectionActivityTime\(conn\?\.startedAtUnixMs\)/);
  assert.match(connDetailSrc, /\{#if activityTime\}[\s\S]*?>活动时间<[\s\S]*?\{\/if\}/);
  const detailActIdx = connDetailSrc.indexOf('>活动时间<');
  const detailDurIdx = connDetailSrc.indexOf('>持续时长<');
  assert.ok(detailActIdx > 0 && detailDurIdx > detailActIdx, '活动时间 must appear directly above 持续时长 in ConnectionDetailView');
  assert.match(reqCardSrc, /formatConnectionActivityTime\(conn\.startedAtUnixMs\)/);
  assert.match(stateSrc, /startedAtUnixMs,/);
  assert.match(stateSrc, /deriveSampledConnectionRates\(/);
  assert.match(stateSrc, /connectionsSortMode = \$state<ConnectionSortMode>\('latest'\);/);
  assert.match(stateSrc, /connectionsTrafficSortDir = \$state<ConnectionTrafficDirection>\('desc'\);/);

  // 4. SettingsView places 连接动画 directly below 节点图标 under 外观 as a standalone entry row (no segmented control), routing to ConnectionAnimationSettingsView with Yellow / Black / Cocoa persisted via localStorage
  const animViewSrc = readFileSync('src/lib/components/mobile-v2/settings/ConnectionAnimationSettingsView.svelte', 'utf8');
  const dogFrontSrc = readFileSync('src/lib/components/mobile-v2/settings/ConnectionDogFront.svelte', 'utf8');

  const iconIdx = settingsSrc.indexOf('节点图标');
  const animIdx = settingsSrc.indexOf('连接动画');
  const aboutIdx = settingsSrc.indexOf('<!-- 关于 -->');
  assert.ok(iconIdx > 0 && animIdx > iconIdx && animIdx < aboutIdx, '连接动画 must appear directly below 节点图标 inside 外观');
  assert.match(settingsSrc, /选择连接页的跑动动画/);
  assert.match(settingsSrc, /mobileNav\.open\('connection-animation-settings'\)/);
  assert.match(settingsSrc, /getConnectionDogLabel\(mobileApp\.connectionDogStyle\)/);
  assert.match(settingsSrc, /bg-m-tile-orange/);
  assert.match(settingsSrc, /<Dog\b/);
  assert.doesNotMatch(settingsSrc, /连接页小狗|黑白狗|默认小黄狗|小黄狗|小黑狗|棕耳狗/);
  assert.doesNotMatch(settingsSrc, /aria-label="连接动画"/, '连接动画 row must not render an inline segmented control');
  // 节点图标 row stays untouched with 字母 / 国旗
  assert.match(settingsSrc, /aria-label="节点图标"/);
  assert.match(settingsSrc, /value="letter">字母</);
  assert.match(settingsSrc, /value="flag">国旗</);

  // Navigation, history sync, and MobileAppShell wiring
  assert.match(navSrc, /'connection-animation-settings'/);
  assert.match(historySyncSrc, /'connection-animation-settings'/);
  assert.match(shellSrc, /(?:import ConnectionAnimationSettingsView from '\.\/settings\/ConnectionAnimationSettingsView\.svelte'|const loadConnectionAnimationSettingsView = \(\) =>\s*import\('\.\/settings\/ConnectionAnimationSettingsView\.svelte'\))/);
  assert.match(shellSrc, /activeRoute\.page === 'connection-animation-settings'/);
  assert.match(shellSrc, /<ConnectionAnimationSettingsView \/>/);
  assert.match(
    shellSrc,
    /activeRoute\.page === 'connection-animation-settings'\}\s*<ConnectionAnimationSettingsView\b|function getConnectionAnimationSettingsView\(\)\s*\{\s*return \(animSettingsPromise \?\?= loadConnectionAnimationSettingsView\(\)\);\s*\}[\s\S]*?activeRoute\.page === 'connection-animation-settings'\}\s*\{#await getConnectionAnimationSettingsView\(\) then mod\}\s*\{@const ConnectionAnimationSettingsView = mod\.default\}\s*<ConnectionAnimationSettingsView\b/,
  );

  // Standalone ConnectionAnimationSettingsView contract
  assert.match(animViewSrc, /<MobileSubHeader title="连接动画" \/>/);
  assert.match(animViewSrc, /选择动画/);
  assert.match(animViewSrc, /RadioGroup\.Root/);
  assert.match(animViewSrc, /RadioGroup\.Item/);
  assert.match(animViewSrc, /grid-cols-2 gap-3/);
  assert.doesNotMatch(animViewSrc, /grid-cols-3|gap-x-3\.5|gap-y-4/);
  assert.match(animViewSrc, /aspect-\[102\/115\]/);
  assert.doesNotMatch(animViewSrc, /aspect-square/);
  assert.match(animViewSrc, /absolute top-2 right-2 z-10 grid size-\[19px\]/);
  assert.doesNotMatch(animViewSrc, /top-2\.5|right-2\.5|size-\[20px\]/);
  assert.match(animViewSrc, /<ConnectionDogFront\b/);
  assert.match(animViewSrc, /mobileApp\.connectionDogStyle/);
  assert.match(animViewSrc, /mobileApp\.setConnectionDogStyle/);
  assert.match(animViewSrc, /ring-2 ring-m-blue/);
  assert.match(animViewSrc, /<Check\b/);
  assert.doesNotMatch(animViewSrc, /当前效果预览|3D|寄居蟹|小黄狗|小黑狗|棕耳狗|ConnectionDogStage|Clash|Karing|示例数据|演示数据/);
  assert.doesNotMatch(animViewSrc, /<style\b|backdrop-filter|backdrop-blur|\bdemoMode\b|data-mobile-compact|\bfont-bold\b/);
  assert.doesNotMatch(dogFrontSrc, /<style\b|backdrop-filter|backdrop-blur|ConnectionDogStage/);
  assert.match(dogFrontSrc, /crab-front\.png/);
  assert.match(dogFrontSrc, /data-crab-front-portrait=""/);
  assert.match(dogStageSrc, /data-crab-layer="nocup"/);
  assert.match(dogStageSrc, /data-crab-layer="cup"/);
  assert.match(dogStageSrc, /crab-nocup-idle\.png/);
  assert.match(dogStageSrc, /crab-cup-idle\.png/);

  // Pure options & label mapping (2x2: Yellow, Black, Cocoa, Crab)
  assert.deepEqual(
    helpers.CONNECTION_DOG_OPTIONS.map((o) => [o.id, o.label]),
    [
      ['yellow', 'Yellow'],
      ['black', 'Black'],
      ['brown', 'Cocoa'],
      ['crab', 'Crab'],
    ],
  );
  assert.equal(helpers.getConnectionDogLabel('yellow'), 'Yellow');
  assert.equal(helpers.getConnectionDogLabel('black'), 'Black');
  assert.equal(helpers.getConnectionDogLabel('brown'), 'Cocoa');
  assert.equal(helpers.getConnectionDogLabel('crab'), 'Crab');
  assert.equal(helpers.isConnectionDogStyle('yellow'), true);
  assert.equal(helpers.isConnectionDogStyle('black'), true);
  assert.equal(helpers.isConnectionDogStyle('brown'), true);
  assert.equal(helpers.isConnectionDogStyle('crab'), true);
  assert.equal(helpers.isConnectionDogStyle('invalid'), false);

  assert.match(stateSrc, /const PREF_CONNECTION_DOG_KEY = 'zero\.mobile\.connectionDogStyle';/);
  assert.match(stateSrc, /export type ConnectionDogStyle = 'yellow' \| 'black' \| 'brown' \| 'crab';/);
  assert.match(stateSrc, /connectionDogStyle = \$state<ConnectionDogStyle>\('yellow'\);/);
  assert.match(stateSrc, /if \(dog === 'yellow' \|\| dog === 'black' \|\| dog === 'brown' \|\| dog === 'crab'\) this\.connectionDogStyle = dog;/);
  assert.match(stateSrc, /setConnectionDogStyle\(style: ConnectionDogStyle\)/);
  assert.match(stateSrc, /if \(style !== 'yellow' && style !== 'black' && style !== 'brown' && style !== 'crab'\) return;/);

  // 5. Pure connections-stage & dog-kinematics unit tests
  const stageMod = await import('../src/lib/features/mobile-v2/connections-stage.ts');
  const kinMod = await import('../src/lib/features/mobile-v2/dog-kinematics.ts');

  // Never fabricate app name when processName is absent; recognize YouTube icon from host
  const ytNoProc = stageMod.resolveConnectionAppIdentity({ host: 'youtube.com' });
  assert.equal(ytNoProc.processLabel, null);
  assert.equal(ytNoProc.stageLabel, 'youtube.com');
  assert.equal(ytNoProc.stageIconId, 'youtube');
  assert.equal(ytNoProc.cardIconId, 'youtube');

  // Preserve real processName when present
  const ytWithProc = stageMod.resolveConnectionAppIdentity({ host: 'youtube.com', processName: 'com.google.android.youtube' });
  assert.equal(ytWithProc.processLabel, 'YouTube');
  assert.equal(ytWithProc.stageIconId, 'youtube');

  // Unknown host without processName has no icon and shows real address
  const unknown = stageMod.resolveConnectionAppIdentity({ host: 'cdn.example.net' });
  assert.equal(unknown.processLabel, null);
  assert.equal(unknown.stageIconId, null);
  assert.equal(unknown.cardIconId, null);

  // Activity time formatting: HH:MM:SS for valid start timestamp; null when absent/invalid (never fabricated)
  const localTimeSample = new Date(2026, 11, 9, 23, 24, 12).getTime();
  assert.equal(stageMod.formatConnectionActivityTime(localTimeSample), '23:24:12');
  assert.equal(stageMod.formatConnectionActivityTime(undefined), null);
  assert.equal(stageMod.formatConnectionActivityTime(0), null);
  assert.equal(stageMod.formatConnectionActivityTime(Number.NaN), null);

  // Per-connection ~1s delta rate sampling: never fabricates on first poll, derives delta/interval on next poll, preserves explicit backend rates
  const firstPoll = stageMod.deriveSampledConnectionRates(
    [
      { flowId: 's1', bytesDown: 100_000, bytesUp: 10_000, startedAtUnixMs: 1_700_000_000_000 },
      { flowId: 's2', bytesDown: 500_000, bytesUp: 20_000, throughputDownBps: 250_000, throughputUpBps: 12_000, startedAtUnixMs: 1_700_000_000_000 },
    ],
    new Map(),
    10_000,
  );
  assert.equal(firstPoll.rates.get('s1')?.downBps, undefined, 'first sample without explicit rate must not fabricate from cumulative bytes');
  assert.equal(firstPoll.rates.get('s2')?.downBps, 250_000, 'explicit backend throughput must be preserved');

  const secondPoll = stageMod.deriveSampledConnectionRates(
    [
      { flowId: 's1', bytesDown: 300_000, bytesUp: 25_000, startedAtUnixMs: 1_700_000_000_000 },
      { flowId: 's2', bytesDown: 700_000, bytesUp: 30_000, throughputDownBps: 180_000, throughputUpBps: 9_000, startedAtUnixMs: 1_700_000_000_000 },
    ],
    firstPoll.nextSamples,
    11_000,
  );
  assert.equal(secondPoll.rates.get('s1')?.downBps, 200_000);
  assert.equal(secondPoll.rates.get('s1')?.upBps, 15_000);
  assert.equal(secondPoll.rates.get('s2')?.downBps, 180_000);

  // Reused flowId with a different startedAtUnixMs must not diff against prior lifetime
  const reusedPoll = stageMod.deriveSampledConnectionRates(
    [{ flowId: 's1', bytesDown: 400_000, bytesUp: 40_000, startedAtUnixMs: 1_700_000_099_000 }],
    secondPoll.nextSamples,
    12_000,
  );
  assert.equal(reusedPoll.rates.get('s1')?.downBps, undefined);

  // Honest rate summarization: prefer real throughputDownBps/throughputUpBps; never fabricate when absent
  const noRates = stageMod.summarizeConnectionRates(
    [{ flowId: '1', host: 'a.test', protocol: 'TCP', matchedRule: 'route', outboundNode: '香港 01', outboundGroup: '自动选择', isDirect: false, durationSec: 10, downloadBytes: 1000, uploadBytes: 200 }],
    0,
    0,
    false,
  );
  assert.deepEqual(noRates, { downBps: null, upBps: null });

  const t12 = new Date(2026, 11, 9, 23, 24, 12).getTime();
  const t07 = new Date(2026, 11, 9, 23, 24, 7).getTime();
  const t51 = new Date(2026, 11, 9, 23, 23, 51).getTime();
  const t40 = new Date(2026, 11, 9, 23, 23, 40).getTime();

  const sampleFlows = [
    // YouTube: 2 conns, latest 23:24:12, down rate sum 1_800_000 (lower cumulative bytes than Chrome!)
    { flowId: 'f1', host: 'youtube.com', protocol: 'TCP', processName: 'YouTube', matchedRule: '流媒体', outboundNode: '香港 01', outboundGroup: '流媒体', isDirect: false, durationSec: 42, downloadBytes: 2_200_000, uploadBytes: 312_000, throughputDownBps: 1_200_000, throughputUpBps: 30_000, startedAtUnixMs: t12 },
    { flowId: 'f2', host: 'quic.googlevideo.com', protocol: 'UDP', processName: 'YouTube', matchedRule: '流媒体', outboundNode: '日本 02', outboundGroup: '流媒体', isDirect: false, durationSec: 25, downloadBytes: 1_000_000, uploadBytes: 120_000, throughputDownBps: 600_000, throughputUpBps: 16_000, startedAtUnixMs: t07 },
    // Instagram: 1 conn, latest 23:24:07, down rate 860_000
    { flowId: 'f3', host: 'instagram.com', protocol: 'TCP', processName: 'Instagram', matchedRule: '流媒体', outboundNode: '日本 02', outboundGroup: '流媒体', isDirect: false, durationSec: 15, downloadBytes: 1_500_000, uploadBytes: 40_000, throughputDownBps: 860_000, throughputUpBps: 32_000, startedAtUnixMs: t07 },
    // Chrome: 3 conns (highest count & HUGE cumulative bytes, lowest current download rate 124_000!)
    { flowId: 'f4', host: 'api.github.com', protocol: 'TCP', processName: 'Chrome', matchedRule: '自动选择', outboundNode: '新加坡 01', outboundGroup: '自动选择', isDirect: false, durationSec: 10, downloadBytes: 80_000_000, uploadBytes: 20_000, throughputDownBps: 64_000, throughputUpBps: 10_000, startedAtUnixMs: t51 },
    { flowId: 'f5', host: 'docs.example.com', protocol: 'TCP', processName: 'Chrome', matchedRule: '自动选择', outboundNode: '新加坡 01', outboundGroup: '自动选择', isDirect: false, durationSec: 12, downloadBytes: 40_000_000, uploadBytes: 10_000, throughputDownBps: 40_000, throughputUpBps: 5_000, startedAtUnixMs: t40 },
    { flowId: 'f6', host: 'static.example.com', protocol: 'TCP', processName: 'Chrome', matchedRule: '自动选择', outboundNode: '新加坡 01', outboundGroup: '自动选择', isDirect: false, durationSec: 20, downloadBytes: 30_000_000, uploadBytes: 5_000, throughputDownBps: 20_000, throughputUpBps: 3_000, startedAtUnixMs: t40 },
    // Telegram: 1 conn, NO startedAtUnixMs, down rate 210_000 (higher rate than Chrome's 124_000!)
    { flowId: 'f7', host: 'web.telegram.org', protocol: 'TCP', processName: 'Telegram', matchedRule: 'direct', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 18, downloadBytes: 400_000, uploadBytes: 16_000, throughputDownBps: 210_000, throughputUpBps: 16_000 },
  ];

  // App aggregation: default latest (groups with start time first, newest first; Telegram without time last)
  const appLatest = stageMod.buildAppConnectionSummaries(sampleFlows, 'latest');
  assert.deepEqual(appLatest.map((g) => g.label), ['YouTube', 'Instagram', 'Chrome', 'Telegram']);
  assert.equal(appLatest[0].count, 2);
  assert.equal(appLatest[0].downBps, 1_800_000);
  assert.equal(appLatest[0].upBps, 46_000);
  assert.equal(appLatest[0].latestStartedAtUnixMs, t12);
  assert.equal(appLatest[3].latestStartedAtUnixMs, null);

  // App aggregation: sort by connection count (desc: Chrome 3, YouTube 2, Instagram 1, Telegram 1)
  const appByCount = stageMod.buildAppConnectionSummaries(sampleFlows, 'count');
  assert.deepEqual(appByCount.map((g) => g.label), ['Chrome', 'YouTube', 'Instagram', 'Telegram']);

  // App aggregation: sort by traffic uses current download rate sum (NOT cumulative downloadBytes!)
  const appTrafficDesc = stageMod.buildAppConnectionSummaries(sampleFlows, 'traffic', 'desc');
  assert.deepEqual(appTrafficDesc.map((g) => g.label), ['YouTube', 'Instagram', 'Telegram', 'Chrome']);
  const appTrafficAsc = stageMod.buildAppConnectionSummaries(sampleFlows, 'traffic', 'asc');
  assert.deepEqual(appTrafficAsc.map((g) => g.label), ['Chrome', 'Telegram', 'Instagram', 'YouTube']);

  // App isolation: filterConnectionsByAppKey returns strictly only that app's requests
  const ytReqs = stageMod.filterConnectionsByAppKey(sampleFlows, appLatest[0].groupKey, 'latest');
  assert.deepEqual(ytReqs.map((c) => c.flowId), ['f1', 'f2']);
  assert.ok(ytReqs.every((c) => c.processName === 'YouTube'));

  // Rule aggregation: same structure as app aggregation, grouped by normalized rule label
  const ruleLatest = stageMod.buildRuleConnectionSummaries(sampleFlows, 'latest');
  assert.deepEqual(ruleLatest.map((g) => g.label), ['流媒体', '自动选择', '直连']);
  assert.equal(ruleLatest[0].count, 3);
  assert.equal(ruleLatest[0].downBps, 2_660_000);
  assert.equal(ruleLatest[0].latestStartedAtUnixMs, t12);
  assert.equal(ruleLatest[1].count, 3);
  assert.equal(ruleLatest[1].downBps, 124_000);
  assert.equal(ruleLatest[2].count, 1);
  assert.equal(ruleLatest[2].downBps, 210_000);
  assert.equal(ruleLatest[2].latestStartedAtUnixMs, null);

  // Rule aggregation: traffic desc (流媒体 2.66M > 直连 210K > 自动选择 124K) & asc reversed
  const ruleTrafficDesc = stageMod.buildRuleConnectionSummaries(sampleFlows, 'traffic', 'desc');
  assert.deepEqual(ruleTrafficDesc.map((g) => g.label), ['流媒体', '直连', '自动选择']);
  const ruleTrafficAsc = stageMod.buildRuleConnectionSummaries(sampleFlows, 'traffic', 'asc');
  assert.deepEqual(ruleTrafficAsc.map((g) => g.label), ['自动选择', '直连', '流媒体']);

  // Rule subpage filter returns strictly that rule's requests and supports traffic asc/desc
  const mediaRuleReqs = stageMod.filterConnectionsByRuleKey(sampleFlows, ruleLatest[0].ruleKey, 'latest');
  assert.deepEqual(mediaRuleReqs.map((c) => c.flowId), ['f1', 'f3', 'f2']);
  const mediaRuleTrafficAsc = stageMod.filterConnectionsByRuleKey(sampleFlows, ruleLatest[0].ruleKey, 'traffic', 'asc');
  assert.deepEqual(mediaRuleTrafficAsc.map((c) => c.flowId), ['f2', 'f3', 'f1']);

  // Unaggregated by-request list: latest, count (does not fabricate counts), traffic desc & asc (uses current downBps, not cumulative bytes)
  const byReqLatest = stageMod.buildConnectionsByRequest(sampleFlows, 'latest');
  assert.equal(byReqLatest.length, 7);
  assert.equal(byReqLatest[0].flowId, 'f1');
  assert.equal(byReqLatest[byReqLatest.length - 1].flowId, 'f7');
  const byReqCount = stageMod.buildConnectionsByRequest(sampleFlows, 'count');
  assert.deepEqual(byReqCount.map((c) => c.flowId), byReqLatest.map((c) => c.flowId));
  const byReqTrafficDesc = stageMod.buildConnectionsByRequest(sampleFlows, 'traffic', 'desc');
  assert.deepEqual(byReqTrafficDesc.map((c) => c.flowId), ['f1', 'f3', 'f2', 'f7', 'f4', 'f5', 'f6']);
  const byReqTrafficAsc = stageMod.buildConnectionsByRequest(sampleFlows, 'traffic', 'asc');
  assert.deepEqual(byReqTrafficAsc.map((c) => c.flowId), ['f6', 'f5', 'f4', 'f7', 'f2', 'f3', 'f1']);

  // 3-column normal layout (unfocused default must NOT lock onto a single activeFlow)
  const normalModel = stageMod.buildConnectionsStageModel([
    { flowId: 'n1', host: 'youtube.com', protocol: 'TCP', processName: 'YouTube', matchedRule: '流媒体', outboundNode: '香港 01', outboundGroup: '流媒体', isDirect: false, durationSec: 20, downloadBytes: 4_000_000, uploadBytes: 100_000, throughputDownBps: 1_200_000, throughputUpBps: 30_000 },
    { flowId: 'n2', host: 'cdn.example.net', protocol: 'TCP', matchedRule: 'direct', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 12, downloadBytes: 500_000, uploadBytes: 20_000 },
  ]);
  assert.equal(normalModel.isChainedLayout, false);
  assert.equal(normalModel.hasStaticExit, false);
  assert.deepEqual(normalModel.columnCaptions.map((c) => c.label), ['应用', '规则', '节点']);
  assert.ok(normalModel.nodes.every((n) => !('sharePercent' in n)), 'stage node cards must not carry unused sharePercent');
  assert.equal(normalModel.activeFlowId, null, 'default stage must not lock activeFlowId when unfocused');
  assert.equal(normalModel.activeSegments.length, 0);
  assert.equal(normalModel.activeWires.length, 0);
  assert.equal(normalModel.flowRoutes.n1.segments.length, 2);
  assert.deepEqual(normalModel.flowRoutes.n1.stationIds, ['proc:youtube', 'rule:流媒体', 'node:香港 01']);
  assert.equal(normalModel.flowRoutes.n1.isDirect, false);
  assert.equal(normalModel.flowRoutes.n2.segments.length, 2);
  assert.deepEqual(normalModel.flowRoutes.n2.stationIds, ['host:example.net', 'rule:直连', 'node:direct']);
  assert.equal(normalModel.flowRoutes.n2.isDirect, true);

  // 4-column chained layout with static exit landing + mixed-hop node (香港 01 as BOTH relay and direct exit) + direct landing with count
  const mixedChainFlows = [
    { flowId: 'c1', host: 'chat.openai.com', protocol: 'TCP', processName: 'Chrome', matchedRule: 'AI 服务', outboundNode: '新加坡 静态出口', outboundGroup: 'AI 服务', isDirect: false, durationSec: 30, downloadBytes: 6_000_000, uploadBytes: 200_000, throughputDownBps: 1_500_000, throughputUpBps: 50_000, relayChain: ['香港 01', '新加坡 静态出口'], startedAtUnixMs: t12 },
    { flowId: 'c2', host: 'google.com', protocol: 'TCP', processName: 'Chrome', matchedRule: '自动选择', outboundNode: '香港 01', outboundGroup: '自动选择', isDirect: false, durationSec: 20, downloadBytes: 2_000_000, uploadBytes: 80_000, throughputDownBps: 600_000, throughputUpBps: 20_000, startedAtUnixMs: t07 },
    { flowId: 'c3', host: 'cdn.example.net', protocol: 'TCP', matchedRule: 'direct', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 12, downloadBytes: 500_000, uploadBytes: 20_000, startedAtUnixMs: t51 },
  ];
  const chainedModel = stageMod.buildConnectionsStageModel(mixedChainFlows, { stageWidth: 374 });
  assert.equal(chainedModel.isChainedLayout, true);
  assert.deepEqual(chainedModel.columnCaptions.map((c) => c.label), ['应用', '规则', '中转', '落地']);
  assert.equal(chainedModel.apps[0].width, 118, 't442: tightened app column leaves room for rule, relay, and landing');
  assert.equal(chainedModel.rules[0].width, 66);
  assert.equal(chainedModel.relays[0].width, 54);
  assert.equal(chainedModel.nodes[0].width, 77);
  assert.equal(chainedModel.relays.length, 1);
  assert.equal(chainedModel.relays[0].label, '香港 01');
  // Same node 香港 01 appears in BOTH relays (for GPT) and nodes (for Google), never dropped or merged
  const staticLanding = chainedModel.nodes.find((n) => n.isStaticExit);
  const directExitHk = chainedModel.nodes.find((n) => !n.isStaticExit && !n.isDirect && n.label === '香港 01');
  const directLanding = chainedModel.nodes.find((n) => n.isDirect);
  assert.ok(staticLanding, 'static exit landing card must be present');
  assert.equal(staticLanding.label, '静态出口');
  assert.equal(staticLanding.count, 1);
  assert.ok(staticLanding.width > chainedModel.relays[0].width && staticLanding.height > chainedModel.relays[0].height, 'landing card must be larger than relay card');
  assert.ok(directExitHk, 'HK node acting as non-chained exit must remain in landing/exit column');
  assert.ok(directLanding, 'direct landing card must be present in landing column');
  assert.equal(directLanding.count, 1);
  assert.equal(directLanding.countLabel, '1 个连接');
  assert.equal(directLanding.width, staticLanding.width, 'chained direct landing card aligns with landing column width');
  assert.equal(chainedModel.activeFlowId, null, 'unfocused chained stage does not lock onto one active flow');
  assert.equal(chainedModel.flowRoutes.c1.segments.length, 3);
  assert.deepEqual(chainedModel.flowRoutes.c1.stationIds, ['proc:chrome', 'rule:AI 服务', 'relay:香港 01', 'node:新加坡 静态出口']);
  assert.equal(chainedModel.flowRoutes.c2.segments.length, 2, 'non-chained proxy on 4-col stage must not fabricate a relay');
  assert.deepEqual(chainedModel.flowRoutes.c2.stationIds, ['proc:chrome', 'rule:自动选择', 'node:香港 01']);
  assert.equal(chainedModel.flowRoutes.c3.segments.length, 2, 'direct flow on 4-col stage must run directly without a relay');
  assert.deepEqual(chainedModel.flowRoutes.c3.stationIds, ['host:example.net', 'rule:直连', 'node:direct']);

  // Focusing the non-chained Google flow through 香港 01 still preserves tap-to-focus (2 segments, no fake relay)
  const focusedDirectExit = stageMod.buildConnectionsStageModel(mixedChainFlows, {
    stageWidth: 374,
    focus: { column: 'node', id: 'node:香港 01' },
  });
  assert.equal(focusedDirectExit.activeFlowId, 'c2');
  assert.equal(focusedDirectExit.activeSegments.length, 2);
  assert.equal(focusedDirectExit.activeStationIds.length, 3);

  // Static exit 3-column scenes: proxy mode ("直接转发") & direct-cn mode ("直接落地" + "国内 N 个连接")
  const staticProxyModel = stageMod.buildConnectionsStageModel(
    [
      { flowId: 'sp1', host: 'youtube.com', protocol: 'TCP', processName: 'YouTube', matchedRule: '流媒体', outboundNode: '新加坡 静态出口', outboundGroup: '静态出口', isDirect: false, durationSec: 20, downloadBytes: 4_000_000, uploadBytes: 100_000, staticExitMode: 'proxy' },
      { flowId: 'sp2', host: 'baidu.com', protocol: 'TCP', matchedRule: 'direct', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 12, downloadBytes: 500_000, uploadBytes: 20_000 },
    ],
    { stageWidth: 366 },
  );
  assert.equal(staticProxyModel.isChainedLayout, false);
  assert.equal(staticProxyModel.hasStaticExit, true);
  assert.deepEqual(staticProxyModel.columnCaptions.map((c) => c.label), ['应用', '规则', '出口']);
  assert.equal(staticProxyModel.nodes[0].label, '静态出口');
  assert.equal(staticProxyModel.nodes[0].secondaryLabel, '直接转发');
  assert.equal(staticProxyModel.nodes[0].countLabel, '1 个连接');
  assert.equal(staticProxyModel.nodes[1].countLabel, '1 个连接');

  const staticDirectModel = stageMod.buildConnectionsStageModel(
    [
      { flowId: 'sd1', host: 'youtube.com', protocol: 'TCP', processName: 'YouTube', matchedRule: '流媒体', outboundNode: '新加坡 静态出口', outboundGroup: '静态出口', isDirect: false, durationSec: 20, downloadBytes: 4_000_000, uploadBytes: 100_000, staticExitMode: 'direct-cn' },
      { flowId: 'sd2', host: 'baidu.com', protocol: 'TCP', matchedRule: 'direct', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 12, downloadBytes: 500_000, uploadBytes: 20_000 },
    ],
    { stageWidth: 366 },
  );
  assert.equal(staticDirectModel.isChainedLayout, false);
  assert.equal(staticDirectModel.hasStaticExit, true);
  assert.deepEqual(staticDirectModel.columnCaptions.map((c) => c.label), ['应用', '规则', '出口']);
  assert.equal(staticDirectModel.nodes[0].label, '静态出口');
  assert.equal(staticDirectModel.nodes[0].secondaryLabel, '直接落地');
  assert.equal(staticDirectModel.nodes[1].countLabel, '国内 1 个连接');

  // Shared animation-agnostic phase kinematics across Yellow, Black, and Cocoa ('brown'):
  // outbound carries clean white bone, waiting rests at destination with glow, returning carries meat bone & departs on completion
  assert.equal(kinMod.getStageAnimationLegDurationMs(2), 2400);
  assert.equal(kinMod.getStageAnimationLegDurationMs(3), 3600);

  const outYellow = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'outbound', 0.21, 'yellow');
  assert.equal(outYellow.showDog, true);
  assert.equal(outYellow.facing, 1);
  assert.equal(outYellow.hasMeat, false);
  assert.equal(outYellow.phaseDone, false);
  assert.equal(outYellow.done, false);
  assert.ok(outYellow.stride?.legs.ff.fill.startsWith('M '));
  assert.ok(outYellow.stride?.legs.fh.fill.startsWith('M '));
  assert.match(outYellow.stride?.earTransform ?? '', /^translate\(2\.5, /);

  const outArrived = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'outbound', 1, 'yellow');
  assert.equal(outArrived.phaseDone, true, 'outbound arrival marks phaseDone so state machine transitions to waiting or returning');
  assert.equal(outArrived.done, false, 'outbound arrival must NOT end the run immediately');
  assert.equal(outArrived.showDog, true, 'actor remains visible at destination wire end on outbound arrival');
  assert.equal(outArrived.opacity, 1);
  assert.equal(outArrived.hasMeat, false);
  assert.ok(outArrived.stationGlows[2] > 0.5, 'destination station glows smoothly upon outbound arrival');

  const waitYellow0 = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'waiting', 0, 'yellow', { waitElapsedMs: 0 });
  const waitYellow = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'waiting', 0, 'yellow', { waitElapsedMs: 60_000 });
  assert.equal(waitYellow.showDog, true, 'waiting dog must remain visible at destination');
  assert.equal(waitYellow.opacity, 1);
  assert.equal(waitYellow.facing, 1);
  assert.equal(waitYellow.hasMeat, false, 'waiting dog keeps clean white bone until return data arrives');
  assert.ok(waitYellow.stride?.legs.ff.fill.startsWith('M '));
  assert.equal(waitYellow.actorTransform, outArrived.actorTransform, 'outbound arrival hands off seamlessly into waiting position');
  assert.equal(waitYellow.actorTransform, waitYellow0.actorTransform, 'waiting dog stays stationary without pacing or jumping');
  assert.deepEqual(waitYellow.stride, waitYellow0.stride, 'waiting dog holds calm 4-paw stance without stepping');
  assert.equal(waitYellow.phaseDone, false, 'waiting must never expire on a timer');
  assert.equal(waitYellow.done, false);
  assert.ok(waitYellow.stationGlows[2] > 0.3, 'destination station holds waiting glow while awaiting return data');
  const lastNormalSeg = normalModel.flowRoutes.n1.segments[normalModel.flowRoutes.n1.segments.length - 1];
  const waitYellowMatch = waitYellow.actorTransform.match(/^translate\(([-\d.]+),\s*([-\d.]+)\)/);
  assert.ok(waitYellowMatch, 'waiting dog transform must expose coordinates');
  const waitYellowX = Number(waitYellowMatch[1]);
  assert.ok(
    waitYellowX > lastNormalSeg[0].x && waitYellowX < lastNormalSeg[3].x - 1,
    `waiting dog x=${waitYellowX} must sit on the final wire outside the destination card [${lastNormalSeg[0].x}, ${lastNormalSeg[3].x - 1}]`,
  );

  // Returning starts directly from the exact waiting spot with opacity 1, facing left, carrying meat bone
  const retYellowStart = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 0, 'yellow');
  assert.equal(retYellowStart.showDog, true);
  assert.equal(retYellowStart.opacity, 1);
  assert.equal(retYellowStart.facing, -1);
  assert.equal(retYellowStart.hasMeat, true);
  const retYellowStartMatch = retYellowStart.actorTransform.match(/^translate\(([-\d.]+),\s*([-\d.]+)\)/);
  assert.ok(retYellowStartMatch);
  assert.equal(retYellowStartMatch[1], waitYellowMatch[1], 'returning starts from exact waiting x');
  assert.equal(retYellowStartMatch[2], waitYellowMatch[2], 'returning starts from exact waiting y');

  const waitBlack = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'waiting', 0, 'black', { waitElapsedMs: 15_000 });
  assert.equal(waitBlack.showDog, true);
  assert.equal(waitBlack.opacity, 1);
  assert.equal(waitBlack.hasMeat, false);
  assert.match(waitBlack.stride?.earTransform ?? '', /^translate\(2\.4, /);

  const retBlack = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 0.21, 'black');
  assert.equal(retBlack.showDog, true);
  assert.equal(retBlack.facing, -1);
  assert.equal(retBlack.hasMeat, true);
  assert.equal(retBlack.phaseDone, false);
  assert.equal(retBlack.done, false);
  assert.match(retBlack.stride?.earTransform ?? '', /^translate\(2\.4, /);

  const retDone = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 1, 'black');
  assert.equal(retDone.showDog, false);
  assert.equal(retDone.phaseDone, true);
  assert.equal(retDone.done, true, 'return completion marks current cycle done for queue transition');

  const chainReturn = kinMod.computeStageAnimationFrame(chainedModel.flowRoutes.c1.segments, 'returning', 0.7, 'yellow');
  assert.equal(chainReturn.facing, -1);
  assert.equal(chainReturn.hasMeat, true);

  // Third dog ('brown' / Cocoa) leg-fixed kinematics preserved intact across outbound, waiting, and returning
  const outBrown = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'outbound', 0.21, 'brown');
  assert.equal(outBrown.showDog, true);
  assert.equal(outBrown.facing, 1);
  assert.equal(outBrown.hasMeat, false);
  assert.match(outBrown.stride?.earTransform ?? '', /^translate\(2\.0, /);
  assert.equal((outBrown.stride?.legs.ff.fill.match(/ Q /g) ?? []).length, 4, 'third dog front leg must use leg-fixed rounded joints on both sides');
  assert.equal((outBrown.stride?.legs.fh.fill.match(/ Q /g) ?? []).length, 4, 'third dog hind leg must use leg-fixed rounded joints on both sides');
  assert.notEqual(outBrown.stride?.legs.fh.fill, outYellow.stride?.legs.fh.fill, 'third dog uses leg-fixed kinematics without modifying yellow/black');

  const waitBrown = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'waiting', 0, 'brown', { waitElapsedMs: 20_000 });
  assert.equal(waitBrown.showDog, true, 'waiting Cocoa dog must remain visible at destination');
  assert.equal(waitBrown.opacity, 1);
  assert.equal(waitBrown.hasMeat, false);
  assert.match(waitBrown.stride?.earTransform ?? '', /^translate\(2\.0, /);
  assert.equal((waitBrown.stride?.legs.ff.fill.match(/ Q /g) ?? []).length, 4);

  const retBrown = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 0.71, 'brown');
  assert.equal(retBrown.showDog, true);
  assert.equal(retBrown.facing, -1);
  assert.equal(retBrown.hasMeat, true);
  assert.match(retBrown.stride?.earTransform ?? '', /^translate\(2\.0, /);

  const chainBrown = kinMod.computeStageAnimationFrame(chainedModel.flowRoutes.c1.segments, 'returning', 0.3, 'brown');
  assert.equal(chainBrown.facing, -1);
  assert.equal(chainBrown.hasMeat, true);

  // Fourth connection animation ('crab' / Crab): outbound without cup, waiting visibly at destination without cup, return with cup, upright front-3/4 walking (no jump, no rotation)
  const outCrab = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'outbound', 0.21, 'crab');
  assert.equal(outCrab.showDog, true);
  assert.equal(outCrab.facing, 1);
  assert.equal(outCrab.hasMeat, false);
  assert.equal(outCrab.stride, null);
  assert.deepEqual(outCrab.crab, { pose: 'walk1', hasCup: false });
  assert.match(outCrab.actorTransform, /^translate\([^)]+\) scale\(1, 1\)$/, 'crab stays upright front-3/4 outbound without tilt');
  assert.doesNotMatch(outCrab.actorTransform, /rotate\(/);

  const outCrabArrived = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'outbound', 1, 'crab');
  assert.equal(outCrabArrived.showDog, true);
  assert.equal(outCrabArrived.opacity, 1);
  assert.deepEqual(outCrabArrived.crab, { pose: 'idle', hasCup: false });
  assert.equal(outCrabArrived.phaseDone, true);
  assert.equal(outCrabArrived.done, false);

  const waitCrab0 = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'waiting', 0, 'crab', { waitElapsedMs: 0 });
  const waitCrab = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'waiting', 0, 'crab', { waitElapsedMs: 12_000 });
  assert.equal(waitCrab.showDog, true, 'waiting crab must stay visible at destination');
  assert.equal(waitCrab.opacity, 1);
  assert.equal(waitCrab.facing, 1);
  assert.equal(waitCrab.hasMeat, false);
  assert.equal(waitCrab.stride, null);
  assert.deepEqual(waitCrab.crab, { pose: 'idle', hasCup: false }, 'waiting crab stays cup-less and stationary');
  assert.match(waitCrab.actorTransform, /^translate\([^)]+\) scale\(1, 1\)$/);
  assert.doesNotMatch(waitCrab.actorTransform, /rotate\(/);
  assert.equal(waitCrab.actorTransform, outCrabArrived.actorTransform, 'outbound arrival matches waiting spot continuously');
  assert.equal(waitCrab.actorTransform, waitCrab0.actorTransform, 'waiting crab never paces or jumps while waiting');
  assert.equal(waitCrab.phaseDone, false);
  assert.equal(waitCrab.done, false);
  assert.ok(waitCrab.stationGlows[2] > 0.3);
  const waitCrabMatch = waitCrab.actorTransform.match(/^translate\(([-\d.]+),\s*([-\d.]+)\)/);
  assert.ok(waitCrabMatch);
  const waitCrabX = Number(waitCrabMatch[1]);
  assert.ok(
    waitCrabX + 10.75 <= lastNormalSeg[3].x - 1 && waitCrabX - 10.5 >= lastNormalSeg[0].x + 1,
    `waiting crab x=${waitCrabX} must stay fully outside destination card inside [${lastNormalSeg[0].x + 1}, ${lastNormalSeg[3].x - 1}]`,
  );

  const retCrabStart = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 0, 'crab');
  assert.equal(retCrabStart.showDog, true);
  assert.equal(retCrabStart.opacity, 1);
  assert.equal(retCrabStart.facing, -1);
  assert.deepEqual(retCrabStart.crab, { pose: 'idle', hasCup: true });
  const retCrabStartMatch = retCrabStart.actorTransform.match(/^translate\(([-\d.]+),\s*([-\d.]+)\)/);
  assert.ok(retCrabStartMatch);
  assert.equal(retCrabStartMatch[1], waitCrabMatch[1], 'crab return starts from exact waiting x');
  assert.equal(retCrabStartMatch[2], waitCrabMatch[2], 'crab return starts from exact waiting y');

  const retCrab = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 0.21, 'crab');
  assert.equal(retCrab.showDog, true);
  assert.equal(retCrab.facing, -1);
  assert.equal(retCrab.hasMeat, false);
  assert.equal(retCrab.stride, null);
  assert.deepEqual(retCrab.crab, { pose: 'walk1', hasCup: true });
  assert.match(retCrab.actorTransform, /^translate\([^)]+\) scale\(-1, 1\)$/, 'crab mirrors horizontally front-3/4 on return without tilt');
  assert.doesNotMatch(retCrab.actorTransform, /rotate\(/);

  const retCrabDone = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 1, 'crab');
  assert.equal(retCrabDone.phaseDone, true);
  assert.equal(retCrabDone.done, true);
  assert.equal(retCrabDone.crab, null);

  // Crab walk cycle covers idle -> walk1 -> idle -> walk2 cleanly with zero jump
  const crabPoses = new Set(
    [0.05, 0.25, 0.55, 0.85].map((u) => kinMod.computeCrabWalkPose(u * Math.PI * 2)),
  );
  assert.deepEqual([...crabPoses].sort(), ['idle', 'walk1', 'walk2']);

  // Reduced motion for crab preserves cup-less outbound, visible cup-less wait, & with-cup return
  const rmCrabOut = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'outbound', 0.4, 'crab', { reducedMotion: true });
  assert.equal(rmCrabOut.showDog, true);
  assert.equal(rmCrabOut.opacity, 1);
  assert.deepEqual(rmCrabOut.crab, { pose: 'idle', hasCup: false });
  const rmCrabWait = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'waiting', 0, 'crab', { reducedMotion: true, waitElapsedMs: 10_000 });
  assert.equal(rmCrabWait.showDog, true);
  assert.equal(rmCrabWait.opacity, 1);
  assert.deepEqual(rmCrabWait.crab, { pose: 'idle', hasCup: false });
  assert.equal(rmCrabWait.stationGlows[2], 0.65);
  const rmCrabRet = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 0.4, 'crab', { reducedMotion: true });
  assert.deepEqual(rmCrabRet.crab, { pose: 'idle', hasCup: true });
  assert.equal(rmCrabRet.facing, -1);

  // Reduced motion preserves outbound -> visible waiting (steady glow, white bone) -> returning (with meat) -> done
  const rmOut = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'outbound', 0.4, 'brown', { reducedMotion: true });
  assert.equal(rmOut.showDog, true);
  assert.equal(rmOut.hasMeat, false);
  const rmWait = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'waiting', 0, 'brown', { reducedMotion: true, waitElapsedMs: 10_000 });
  assert.equal(rmWait.showDog, true);
  assert.equal(rmWait.opacity, 1);
  assert.equal(rmWait.hasMeat, false);
  assert.ok(rmWait.stride !== null);
  assert.equal(rmWait.phaseDone, false);
  assert.equal(rmWait.done, false);
  assert.equal(rmWait.stationGlows[2], 0.65);
  const rmRet = kinMod.computeStageAnimationFrame(normalModel.flowRoutes.n1.segments, 'returning', 0.4, 'brown', { reducedMotion: true });
  assert.equal(rmRet.showDog, true);
  assert.equal(rmRet.hasMeat, true);
  assert.equal(rmRet.facing, -1);

  // 5b. Per-flow real-data bidirectional outbound -> wait -> return -> repeat-while-transferring state machine (shared for all animations)
  assert.equal(stageMod.hasConnectionReturnData({ downloadBytes: 0, throughputDownBps: 0 }, 0), false);
  assert.equal(stageMod.hasConnectionReturnData({ downloadBytes: 0, throughputDownBps: undefined }, 0), false);
  assert.equal(stageMod.hasConnectionReturnData({ downloadBytes: 512, throughputDownBps: 0 }, 0), true);
  assert.equal(stageMod.hasConnectionReturnData({ bytesDown: 256 }, 0), true);
  assert.equal(stageMod.hasConnectionReturnData({ downloadBytes: 0, throughputDownBps: 128 }, 0), true);

  assert.equal(stageMod.readConnectionUploadBytes({ uploadBytes: 1024 }), 1024);
  assert.equal(stageMod.readConnectionUploadBytes({ bytesUp: 768 }), 768);
  assert.equal(
    stageMod.hasConnectionOngoingTransfer(
      { downloadBytes: 2048, uploadBytes: 512, throughputDownBps: 0, throughputUpBps: 0 },
      2048,
      512,
    ),
    false,
  );
  assert.equal(
    stageMod.hasConnectionOngoingTransfer(
      { downloadBytes: 4096, uploadBytes: 512, throughputDownBps: 0, throughputUpBps: 0 },
      2048,
      512,
    ),
    true,
  );
  assert.equal(
    stageMod.hasConnectionOngoingTransfer(
      { bytesDown: 2048, bytesUp: 1024, throughputDownBps: 0, throughputUpBps: 0 },
      2048,
      512,
    ),
    true,
  );
  assert.equal(
    stageMod.hasConnectionOngoingTransfer(
      { downloadBytes: 2048, uploadBytes: 512, throughputDownBps: 512, throughputUpBps: 0 },
      2048,
      512,
    ),
    true,
  );
  assert.equal(
    stageMod.hasConnectionOngoingTransfer(
      { downloadBytes: 2048, uploadBytes: 512, throughputDownBps: 0, throughputUpBps: 256 },
      2048,
      512,
    ),
    true,
  );

  const runQueue = stageMod.createStageAnimationQueue();
  // Initial page entry seeds pre-existing connections without replaying animations
  assert.deepEqual(stageMod.detectNewConnectionFlows(runQueue, mixedChainFlows, { ready: true, visible: true }), []);
  assert.equal(runQueue.runs.length, 0);

  // Scenario A: New connection with NO return data goes outbound, waits visibly at destination, ignores upload-only updates,
  // returns on real download data, then starts trip 2 outbound when data continues transferring, waits again if paused,
  // returns on next download data, and leaves cleanly once transfer stops (never loops on a fixed timer)
  const waitFlow0 = {
    flowId: 'wait-flow-1',
    host: 'baidu.com',
    protocol: 'TCP',
    processName: 'Chrome',
    matchedRule: 'direct',
    outboundNode: '直连',
    outboundGroup: '直连',
    isDirect: true,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 512,
    throughputDownBps: 0,
    throughputUpBps: 512,
    startedAtUnixMs: t12 + 1000,
  };
  const batchA = [...mixedChainFlows, waitFlow0];
  const freshA = stageMod.detectNewConnectionFlows(runQueue, batchA, { ready: true, visible: true });
  assert.deepEqual(freshA.map((c) => c.flowId), ['wait-flow-1']);
  const modelA = stageMod.buildConnectionsStageModel(batchA, { stageWidth: 374, activeRunFlowIds: ['wait-flow-1'] });
  const spawnedA = stageMod.enqueueStageAnimationRuns(runQueue, freshA, modelA.flowRoutes, 1000);
  assert.equal(spawnedA.length, 1);
  assert.equal(spawnedA[0].phase, 'outbound');
  assert.equal(spawnedA[0].tripCount, 1);
  assert.equal(spawnedA[0].returnReady, false);
  assert.deepEqual(spawnedA[0].stationIds, ['proc:chrome', 'rule:直连', 'node:direct']);
  const trip1LockedSpeedA = spawnedA[0].speedMultiplier;
  const trip1LockedSegMsA = spawnedA[0].lockedSegmentDurationMs;
  const trip1LockedLegMsA = spawnedA[0].outboundDurationMs;
  assert.equal(spawnedA[0].returnDurationMs, trip1LockedLegMsA, 'outbound and return lock to identical leg duration at trip start');

  // Upload-only traffic increase mid-outbound must NOT trigger return and must NOT alter this trip's locked speed
  const batchAUploadOnly = [
    ...mixedChainFlows,
    { ...waitFlow0, uploadBytes: 4096, throughputUpBps: 3584, downloadBytes: 0, throughputDownBps: 0 },
  ];
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchAUploadOnly, 2000), false);
  assert.equal(runQueue.runs[0].returnReady, false);
  assert.equal(runQueue.runs[0].phase, 'outbound');
  assert.equal(runQueue.runs[0].speedMultiplier, trip1LockedSpeedA, 'mid-outbound rate increase must keep trip speed locked');
  assert.equal(runQueue.runs[0].lockedSegmentDurationMs, trip1LockedSegMsA);
  assert.equal(runQueue.runs[0].outboundDurationMs, trip1LockedLegMsA);

  // Slow outbound finishes at exact locked departure duration (1000 + 4120 = 5120ms, never early), then enters 'waiting'
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 3400), false);
  assert.equal(runQueue.runs[0].phase, 'outbound');
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 1000 + trip1LockedLegMsA - 20), false);
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 1000 + trip1LockedLegMsA), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'waiting');
  assert.equal(runQueue.runs[0].returnReady, false);
  assert.equal(runQueue.runs[0].speedMultiplier, trip1LockedSpeedA);

  // Even 30 seconds later with no return data, must STILL wait at destination (never returns on a fixed timer)
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchAUploadOnly, 35_200), false);
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 35_200), false);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'waiting');

  // Return data arrives (downloadBytes increases 0 -> 2048, rates 0): transitions waiting -> returning at the EXACT SAME trip-1 locked speed
  const batchAReturnData = [
    ...mixedChainFlows,
    { ...waitFlow0, downloadBytes: 2048, uploadBytes: 4096, throughputDownBps: 0, throughputUpBps: 0 },
  ];
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchAReturnData, 36_000), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'returning');
  assert.equal(runQueue.runs[0].tripCount, 1);
  assert.equal(runQueue.runs[0].returnReady, true);
  assert.equal(runQueue.runs[0].continueTransferring, false);
  assert.equal(runQueue.runs[0].phaseStartedAtMs, 36_000);
  assert.equal(runQueue.runs[0].speedMultiplier, trip1LockedSpeedA, 'return leg must keep Trip 1 locked starting speed');
  assert.equal(runQueue.runs[0].returnDurationMs, trip1LockedLegMsA);
  assert.deepEqual(runQueue.runs[0].stationIds, ['proc:chrome', 'rule:直连', 'node:direct']);

  // Mid-return more download bytes arrive at higher rate: must NOT restart returning, MUST mark continueTransferring = true, and MUST NOT alter Trip 1 speed
  const batchAMoreData = [
    ...mixedChainFlows,
    { ...waitFlow0, downloadBytes: 8192, uploadBytes: 4096, throughputDownBps: 6144, throughputUpBps: 0 },
  ];
  assert.deepEqual(stageMod.detectNewConnectionFlows(runQueue, batchAMoreData, { ready: true, visible: true }), []);
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchAMoreData, 37_000), true);
  assert.equal(runQueue.runs[0].phase, 'returning');
  assert.equal(runQueue.runs[0].continueTransferring, true);
  assert.equal(runQueue.runs[0].phaseStartedAtMs, 36_000);
  assert.equal(runQueue.runs[0].speedMultiplier, trip1LockedSpeedA, 'mid-return rate jump must NOT accelerate Trip 1');
  assert.equal(runQueue.runs[0].returnDurationMs, trip1LockedLegMsA);

  // Return finishes at exact locked duration (36_000 + trip1LockedLegMsA) while transferring -> launches Trip 2 outbound and NOW samples Trip 2 starting speed (6144 B/s)
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 36_000 + trip1LockedLegMsA - 20), false);
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 36_000 + trip1LockedLegMsA), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'outbound');
  assert.equal(runQueue.runs[0].tripCount, 2);
  assert.equal(runQueue.runs[0].returnReady, false);
  assert.equal(runQueue.runs[0].baselineDownloadBytes, 8192);
  assert.deepEqual(runQueue.runs[0].stationIds, ['proc:chrome', 'rule:直连', 'node:direct']);
  const trip2StartA = runQueue.runs[0].phaseStartedAtMs;
  const trip2LockedSpeedA = runQueue.runs[0].speedMultiplier;
  const trip2LockedLegMsA = runQueue.runs[0].outboundDurationMs;
  assert.ok(trip2LockedSpeedA > trip1LockedSpeedA, 'Trip 2 locks faster starting speed from current 6144 B/s rate');
  assert.equal(runQueue.runs[0].returnDurationMs, trip2LockedLegMsA);

  // Trip 2 outbound with paused download (8192 unchanged, rates drop to 0): keeps Trip 2 locked speed (no braking!), arrives and WAITS visibly at destination
  const batchATrip2Paused = [
    ...mixedChainFlows,
    { ...waitFlow0, downloadBytes: 8192, uploadBytes: 4096, throughputDownBps: 0, throughputUpBps: 0 },
  ];
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchATrip2Paused, trip2StartA + 1000), false);
  assert.equal(runQueue.runs[0].returnReady, false);
  assert.equal(runQueue.runs[0].speedMultiplier, trip2LockedSpeedA, 'mid-outbound drop to 0 B/s must NOT slow Trip 2');
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, trip2StartA + trip2LockedLegMsA), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'waiting');
  assert.equal(runQueue.runs[0].tripCount, 2);

  // New download arrives on Trip 2 (8192 -> 12288, rates 0): transitions waiting -> returning (Trip 2) at Trip 2's locked speed
  const batchATrip2Return = [
    ...mixedChainFlows,
    { ...waitFlow0, downloadBytes: 12_288, uploadBytes: 4096, throughputDownBps: 0, throughputUpBps: 0 },
  ];
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchATrip2Return, 46_000), true);
  assert.equal(runQueue.runs[0].phase, 'returning');
  assert.equal(runQueue.runs[0].tripCount, 2);
  assert.equal(runQueue.runs[0].continueTransferring, false);
  assert.equal(runQueue.runs[0].speedMultiplier, trip2LockedSpeedA, 'Trip 2 return keeps Trip 2 locked speed');
  assert.equal(runQueue.runs[0].returnDurationMs, trip2LockedLegMsA);

  // Trip 2 return finishes (46_000 + trip2LockedLegMsA) with NO further transfer -> departs cleanly (proves NO fixed-timer loop!)
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 46_000 + trip2LockedLegMsA - 20), false);
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 46_000 + trip2LockedLegMsA), true);
  assert.equal(runQueue.runs.length, 0);
  assert.deepEqual(stageMod.detectNewConnectionFlows(runQueue, batchATrip2Return, { ready: true, visible: true }), []);

  // Scenario A2: Upload-only continuation during returning launches trip 2 outbound, which then waits for download data
  const uploadContFlow = {
    flowId: 'upload-cont-1b',
    host: 'baidu.com',
    protocol: 'TCP',
    processName: 'Chrome',
    matchedRule: 'direct',
    outboundNode: '直连',
    outboundGroup: '直连',
    isDirect: true,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 256,
    throughputDownBps: 0,
    throughputUpBps: 0,
    startedAtUnixMs: t12 + 1500,
  };
  const batchA2 = [...batchATrip2Return, uploadContFlow];
  const freshA2 = stageMod.detectNewConnectionFlows(runQueue, batchA2, { ready: true, visible: true });
  const modelA2 = stageMod.buildConnectionsStageModel(batchA2, { stageWidth: 374, activeRunFlowIds: ['upload-cont-1b'] });
  stageMod.enqueueStageAnimationRuns(runQueue, freshA2, modelA2.flowRoutes, 51_000);
  stageMod.advanceStageAnimationRuns(runQueue, 55_400);
  assert.equal(runQueue.runs[0].phase, 'waiting');
  // Return triggered with bytesDown increase and 0 rates
  stageMod.reconcileStageAnimationRuns(
    runQueue,
    [...batchATrip2Return, { ...uploadContFlow, downloadBytes: 1024, uploadBytes: 256, throughputDownBps: 0, throughputUpBps: 0 }],
    56_000,
  );
  assert.equal(runQueue.runs[0].phase, 'returning');
  assert.equal(runQueue.runs[0].continueTransferring, false);
  // Upload increases during return (download unchanged, rates 0) -> marks continueTransferring = true
  assert.equal(
    stageMod.reconcileStageAnimationRuns(
      runQueue,
      [...batchATrip2Return, { ...uploadContFlow, downloadBytes: 1024, uploadBytes: 2048, throughputDownBps: 0, throughputUpBps: 0 }],
      57_000,
    ),
    true,
  );
  assert.equal(runQueue.runs[0].continueTransferring, true);
  // Return finishes at 60_400 (56_000 + 4400) -> starts Trip 2 outbound!
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 60_400), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'outbound');
  assert.equal(runQueue.runs[0].tripCount, 2);
  assert.equal(runQueue.runs[0].returnReady, false);
  // Trip 2 arrives at 64_800 (60_400 + 4400) with no new download -> waits at destination (not auto-returning!)
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 64_800), true);
  assert.equal(runQueue.runs[0].phase, 'waiting');
  // Flow closes while waiting on Trip 2 without new return data -> leaves cleanly without faking return
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchATrip2Return, 65_000), true);
  assert.equal(runQueue.runs.length, 0);

  // Scenario B: Return data arrives MID-OUTBOUND (via throughputDownBps > 0) -> must NOT U-turn mid-way AND must NOT accelerate Trip 1;
  // finishes Trip 1 outbound & return at locked 0 B/s speed (6600ms each), then Trip 2 locks 100 KB/s (~3600ms each) and leaves cleanly once idle
  const earlyDataFlow = {
    flowId: 'early-data-2',
    host: 'chat.openai.com',
    protocol: 'TCP',
    processName: 'Chrome',
    matchedRule: 'AI 服务',
    outboundNode: '新加坡 静态出口',
    outboundGroup: 'AI 服务',
    isDirect: false,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 256,
    throughputDownBps: 0,
    throughputUpBps: 0,
    relayChain: ['香港 01', '新加坡 静态出口'],
    startedAtUnixMs: t12 + 2000,
  };
  const batchB0 = [...batchATrip2Return, earlyDataFlow];
  const freshB = stageMod.detectNewConnectionFlows(runQueue, batchB0, { ready: true, visible: true });
  const modelB = stageMod.buildConnectionsStageModel(batchB0, { stageWidth: 374, activeRunFlowIds: ['early-data-2'] });
  stageMod.enqueueStageAnimationRuns(runQueue, freshB, modelB.flowRoutes, 70_000);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].outboundDurationMs, 6600, '3-segment chained route at 0 B/s locks slow bound (3 * 2200ms)');
  assert.equal(runQueue.runs[0].returnDurationMs, 6600, 'return leg locks identical duration to outbound');
  assert.equal(runQueue.runs[0].phase, 'outbound');
  const bTrip1Speed = runQueue.runs[0].speedMultiplier;

  // At t=71_000, throughputDownBps=100_000 arrives: latch returnReady, stay 'outbound', and keep Trip 1 locked at 6600ms (NO mid-trip speed up!)
  const batchB1 = [...batchATrip2Return, { ...earlyDataFlow, throughputDownBps: 100_000 }];
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchB1, 71_000), true);
  assert.equal(runQueue.runs[0].returnReady, true);
  assert.equal(runQueue.runs[0].phase, 'outbound', 'must NOT U-turn mid-way when return data arrives during outbound');
  assert.equal(runQueue.runs[0].speedMultiplier, bTrip1Speed, 'mid-outbound 100 KB/s must NOT accelerate Trip 1');
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 74_800), false);
  assert.equal(runQueue.runs[0].phase, 'outbound');

  // Outbound completes at exact locked duration (70_000 + 6600 = 76_600), transitioning outbound -> returning at SAME locked speed
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 76_600), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'returning');
  assert.equal(runQueue.runs[0].continueTransferring, true);
  assert.equal(runQueue.runs[0].speedMultiplier, bTrip1Speed, 'Trip 1 return must preserve Trip 1 departure speed');
  assert.equal(runQueue.runs[0].returnDurationMs, 6600);
  const bReturnStart = runQueue.runs[0].phaseStartedAtMs;
  // Return finishes at +6600ms (never early at +3620ms) while throughputDownBps=100_000 -> launches Trip 2 outbound and NOW locks 100 KB/s (~3601ms)
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, bReturnStart + 3620), false);
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, bReturnStart + 6600), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'outbound');
  assert.equal(runQueue.runs[0].tripCount, 2);
  assert.deepEqual(runQueue.runs[0].stationIds, ['proc:chrome', 'rule:AI 服务', 'relay:香港 01', 'node:新加坡 静态出口']);
  const bTrip2Speed = runQueue.runs[0].speedMultiplier;
  const bTrip2LegMs = runQueue.runs[0].outboundDurationMs;
  assert.ok(bTrip2Speed > bTrip1Speed * 1.7, 'Trip 2 re-locks faster speed at 100 KB/s departure');
  assert.equal(runQueue.runs[0].returnDurationMs, bTrip2LegMs);

  // Mid-outbound on Trip 2, throughputDownBps > 0 arrives (still no U-turn) -> arrives -> returning at Trip 2's locked speed
  const bTrip2Start = runQueue.runs[0].phaseStartedAtMs;
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchB1, bTrip2Start + 800), true);
  assert.equal(runQueue.runs[0].phase, 'outbound');
  assert.equal(runQueue.runs[0].returnReady, true);
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, bTrip2Start + bTrip2LegMs), true);
  assert.equal(runQueue.runs[0].phase, 'returning');
  assert.equal(runQueue.runs[0].continueTransferring, true);
  assert.equal(runQueue.runs[0].speedMultiplier, bTrip2Speed);

  // Mid-return on Trip 2, rates drop to 0 -> continueTransferring becomes false, Trip 2 return keeps its locked ~3601ms speed and departs cleanly
  const bTrip2RetStart = runQueue.runs[0].phaseStartedAtMs;
  const batchBIdle = [...batchATrip2Return, { ...earlyDataFlow, throughputDownBps: 0, throughputUpBps: 0 }];
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchBIdle, bTrip2RetStart + 1000), true);
  assert.equal(runQueue.runs[0].continueTransferring, false);
  assert.equal(runQueue.runs[0].speedMultiplier, bTrip2Speed, 'mid-return drop to 0 B/s must NOT slow Trip 2 return');
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, bTrip2RetStart + bTrip2LegMs - 20), false);
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, bTrip2RetStart + bTrip2LegMs), true);
  assert.equal(runQueue.runs.length, 0);

  // Scenario C: Closing connection while waiting (no return data), while returning, and while outbound (no return data)
  const closedNoDataFlow = {
    flowId: 'closed-nodata-3',
    host: 'timeout.example.net',
    protocol: 'TCP',
    processName: 'Chrome',
    matchedRule: '自动选择',
    outboundNode: '香港 01',
    outboundGroup: '自动选择',
    isDirect: false,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 128,
    startedAtUnixMs: t12 + 3000,
  };
  const batchC = [...batchBIdle, closedNoDataFlow];
  const freshC = stageMod.detectNewConnectionFlows(runQueue, batchC, { ready: true, visible: true });
  const modelC = stageMod.buildConnectionsStageModel(batchC, { stageWidth: 374, activeRunFlowIds: ['closed-nodata-3'] });
  stageMod.enqueueStageAnimationRuns(runQueue, freshC, modelC.flowRoutes, 90_000);
  stageMod.advanceStageAnimationRuns(runQueue, 92_400);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'waiting');
  // Connection disappears from active list without downloadBytes ever increasing
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchBIdle, 93_000), true);
  assert.equal(runQueue.runs.length, 0, 'closed flow with no return data must clean up without faking return');

  // C2: Connection closes mid-returning -> finishes current returning leg at locked speed, then leaves cleanly without starting a new outbound trip
  const closedMidReturnFlow = {
    flowId: 'closed-mid-return-4',
    host: 'baidu.com',
    protocol: 'TCP',
    processName: 'Chrome',
    matchedRule: 'direct',
    outboundNode: '直连',
    outboundGroup: '直连',
    isDirect: true,
    durationSec: 1,
    downloadBytes: 4096,
    uploadBytes: 256,
    throughputDownBps: 100_000,
    throughputUpBps: 25_000,
    startedAtUnixMs: t12 + 3200,
  };
  const batchC2 = [...batchBIdle, closedMidReturnFlow];
  const freshC2 = stageMod.detectNewConnectionFlows(runQueue, batchC2, { ready: true, visible: true });
  const modelC2 = stageMod.buildConnectionsStageModel(batchC2, { stageWidth: 374, activeRunFlowIds: ['closed-mid-return-4'] });
  stageMod.enqueueStageAnimationRuns(runQueue, freshC2, modelC2.flowRoutes, 95_000);
  const c2LegMs = runQueue.runs[0].outboundDurationMs;
  stageMod.advanceStageAnimationRuns(runQueue, 95_000 + c2LegMs);
  assert.equal(runQueue.runs[0].phase, 'returning');
  assert.equal(runQueue.runs[0].continueTransferring, true);
  const c2RetSpeedBeforeClose = runQueue.runs[0].speedMultiplier;
  // Connection closes mid-return: preserves locked speed, finishes leg, then departs without starting Trip 2
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchBIdle, 95_000 + c2LegMs + 500), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'returning');
  assert.equal(runQueue.runs[0].flowClosed, true);
  assert.equal(runQueue.runs[0].continueTransferring, false);
  assert.equal(runQueue.runs[0].speedMultiplier, c2RetSpeedBeforeClose, 'closing mid-leg must preserve locked trip speed');
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 95_000 + c2LegMs * 2), true);
  assert.equal(runQueue.runs.length, 0, 'closed flow must finish current returning leg and never start a new outbound trip');

  // C3: Connection closes mid-outbound without return data -> finishes current outbound leg, then departs cleanly (no wait, no fake return)
  const closedMidOutFlow = {
    flowId: 'closed-mid-out-5',
    host: 'baidu.com',
    protocol: 'TCP',
    processName: 'Chrome',
    matchedRule: 'direct',
    outboundNode: '直连',
    outboundGroup: '直连',
    isDirect: true,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 256,
    throughputDownBps: 0,
    throughputUpBps: 100_000,
    startedAtUnixMs: t12 + 3400,
  };
  const batchC3 = [...batchBIdle, closedMidOutFlow];
  const freshC3 = stageMod.detectNewConnectionFlows(runQueue, batchC3, { ready: true, visible: true });
  const modelC3 = stageMod.buildConnectionsStageModel(batchC3, { stageWidth: 374, activeRunFlowIds: ['closed-mid-out-5'] });
  stageMod.enqueueStageAnimationRuns(runQueue, freshC3, modelC3.flowRoutes, 100_000);
  assert.equal(stageMod.reconcileStageAnimationRuns(runQueue, batchBIdle, 101_000), true);
  assert.equal(runQueue.runs.length, 1);
  assert.equal(runQueue.runs[0].phase, 'outbound');
  assert.equal(runQueue.runs[0].flowClosed, true);
  assert.equal(stageMod.advanceStageAnimationRuns(runQueue, 102_500), true);
  assert.equal(runQueue.runs.length, 0, 'closed flow mid-outbound without return data departs upon arrival without waiting or faking return');

  // Scenario D: Burst of 10 new flows caps strictly at MAX_CONCURRENT_STAGE_ANIMATIONS (8), evicting oldest
  const burstNewFlows = Array.from({ length: 10 }, (_, idx) => ({
    flowId: `burst-${idx + 1}`,
    host: idx % 2 === 0 ? 'youtube.com' : 'baidu.com',
    protocol: 'TCP',
    processName: idx % 2 === 0 ? 'YouTube' : 'Chrome',
    matchedRule: idx % 2 === 0 ? '流媒体' : 'direct',
    outboundNode: idx % 2 === 0 ? '香港 01' : '直连',
    outboundGroup: idx % 2 === 0 ? '流媒体' : '直连',
    isDirect: idx % 2 !== 0,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 64,
    startedAtUnixMs: t12 + 4000 + idx * 10,
  }));
  const batchD = [...batchBIdle, ...burstNewFlows];
  const freshD = stageMod.detectNewConnectionFlows(runQueue, batchD, { ready: true, visible: true });
  const modelD = stageMod.buildConnectionsStageModel(batchD, {
    stageWidth: 374,
    activeRunFlowIds: [...freshD].reverse().map((f) => f.flowId),
  });
  stageMod.enqueueStageAnimationRuns(runQueue, freshD, modelD.flowRoutes, 110_000);
  assert.equal(runQueue.runs.length, stageMod.MAX_CONCURRENT_STAGE_ANIMATIONS);
  assert.deepEqual(
    runQueue.runs.map((r) => r.flowId),
    ['burst-3', 'burst-4', 'burst-5', 'burst-6', 'burst-7', 'burst-8', 'burst-9', 'burst-10'],
  );

  // 5c. Per-trip speed lock: starting speed curve, strict constant speed & gait across outbound+return, next-trip re-lock, byte-delta fallback, and reduced motion
  const sampleRates = [0, 512, 2_000, 10_000, 32_000, 100_000, 256_000, 500_000, 1_000_000, 2_000_000, 5_000_000, 10_000_000, 25_000_000, 100_000_000];
  const segDurations = sampleRates.map((bps) => kinMod.getStageAnimationSegmentDurationMs(bps));
  for (let i = 1; i < segDurations.length; i += 1) {
    assert.ok(
      segDurations[i] < segDurations[i - 1],
      `segment duration must strictly decrease as rate grows: ${sampleRates[i - 1]} (${segDurations[i - 1]}ms) -> ${sampleRates[i]} (${segDurations[i]}ms)`,
    );
  }
  assert.equal(Math.round(kinMod.getStageAnimationSegmentDurationMs(100_000)), 1200, 'medium ~100 KB/s stays right around 1200ms/seg');
  assert.equal(kinMod.getStageAnimationSegmentDurationMs(undefined), 1200, 'unknown rate defaults to neutral 1200ms/seg');
  assert.equal(kinMod.getStageAnimationSegmentDurationMs(0), kinMod.STAGE_MAX_SEGMENT_DURATION_MS, '0 B/s uses lower speed bound (never frozen)');
  assert.ok(
    kinMod.getStageAnimationSegmentDurationMs(10_000_000_000) >= kinMod.STAGE_MIN_SEGMENT_DURATION_MS,
    'extreme rate stays above upper speed cap (never unreadable)',
  );
  assert.ok(
    kinMod.getStageAnimationSegmentDurationMs(2_000) / kinMod.getStageAnimationSegmentDurationMs(10_000_000) > 3.2,
    'slow (2 KB/s) vs fast (10 MB/s) shows >3.2x clear speed difference',
  );

  // Trip start rate resolution combines active up + down throughput and returns null when both are absent
  assert.equal(stageMod.resolveTripStartRateBps(null, null), null);
  assert.equal(stageMod.resolveTripStartRateBps(0, 50_000), 50_000);
  assert.equal(stageMod.resolveTripStartRateBps(5_000_000, 0), 5_000_000);
  assert.equal(stageMod.resolveTripStartRateBps(5_000_000, 80_000), 5_080_000);
  assert.equal(stageMod.resolveTripStartRateBps(null, 2_000_000), 2_000_000);
  assert.equal(stageMod.resolveTripStartRateBps(2_000_000, null), 2_000_000);
  assert.equal(stageMod.resolveTripStartRateBps(0, 0), 0);

  // Two simultaneous connections lock strictly to their own departure speeds (slow starts slow, fast starts fast)
  const speedQueue = stageMod.createStageAnimationQueue();
  stageMod.detectNewConnectionFlows(speedQueue, mixedChainFlows, { ready: true, visible: true });
  const slowConn = {
    flowId: 'speed-slow-1',
    host: 'baidu.com',
    protocol: 'TCP',
    processName: 'Chrome',
    matchedRule: 'direct',
    outboundNode: '直连',
    outboundGroup: '直连',
    isDirect: true,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 1024,
    throughputDownBps: 0,
    throughputUpBps: 2_000,
    startedAtUnixMs: t12 + 5000,
  };
  const fastConn = {
    flowId: 'speed-fast-2',
    host: 'youtube.com',
    protocol: 'TCP',
    processName: 'YouTube',
    matchedRule: '流媒体',
    outboundNode: '香港 01',
    outboundGroup: '流媒体',
    isDirect: false,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 4096,
    throughputDownBps: 0,
    throughputUpBps: 10_000_000,
    startedAtUnixMs: t12 + 5010,
  };
  const speedBatch0 = [...mixedChainFlows, slowConn, fastConn];
  const speedFresh = stageMod.detectNewConnectionFlows(speedQueue, speedBatch0, { ready: true, visible: true });
  const speedModel = stageMod.buildConnectionsStageModel(speedBatch0, {
    stageWidth: 374,
    activeRunFlowIds: ['speed-slow-1', 'speed-fast-2'],
  });
  stageMod.enqueueStageAnimationRuns(speedQueue, speedFresh, speedModel.flowRoutes, 1000);
  const slowRun = speedQueue.runs.find((r) => r.flowId === 'speed-slow-1');
  const fastRun = speedQueue.runs.find((r) => r.flowId === 'speed-fast-2');
  assert.ok(slowRun && fastRun);
  const slowLockedSpeed = slowRun.speedMultiplier;
  const slowLockedSegMs = slowRun.lockedSegmentDurationMs;
  const slowLockedLegMs = slowRun.outboundDurationMs;
  const fastLockedSpeed = fastRun.speedMultiplier;
  const fastLockedSegMs = fastRun.lockedSegmentDurationMs;
  const fastLockedLegMs = fastRun.outboundDurationMs;
  assert.equal(slowRun.returnDurationMs, slowLockedLegMs);
  assert.equal(fastRun.returnDurationMs, fastLockedLegMs);

  const slowAt350 = stageMod.evaluateStageRunMotion(slowRun, 1350);
  const fastAt350 = stageMod.evaluateStageRunMotion(fastRun, 1350);
  assert.ok(
    fastAt350.progress > slowAt350.progress * 3,
    `fast flow progress (${fastAt350.progress.toFixed(3)}) must outpace slow flow (${slowAt350.progress.toFixed(3)}) by >3x over the same 350ms`,
  );

  // Gait cadence & crab walking poses scale with locked trip speed across all 4 styles
  for (const style of ['yellow', 'black', 'brown', 'crab']) {
    const slowFrame = kinMod.computeStageAnimationFrame(slowRun.segments, 'outbound', slowAt350.progress, style);
    const fastFrame = kinMod.computeStageAnimationFrame(fastRun.segments, 'outbound', fastAt350.progress, style);
    assert.equal(slowFrame.showDog, true, `${style} slow actor visible on wire 1 at 350ms`);
    assert.equal(fastFrame.showDog, true, `${style} fast actor visible on wire 1 at 350ms`);
    assert.ok(
      fastFrame.gaitPhaseRad > slowFrame.gaitPhaseRad * 3,
      `${style} gait phase at 350ms must scale proportionally with locked speed (${fastFrame.gaitPhaseRad.toFixed(2)} vs ${slowFrame.gaitPhaseRad.toFixed(2)})`,
    );
    if (style === 'crab') {
      let slowTransitions = 0;
      let fastTransitions = 0;
      let prevSlow = '';
      let prevFast = '';
      for (let t = 1000; t <= 1420; t += 15) {
        const sp = stageMod.evaluateStageRunMotion(slowRun, t).progress;
        const fp = stageMod.evaluateStageRunMotion(fastRun, t).progress;
        const sc = kinMod.computeStageAnimationFrame(slowRun.segments, 'outbound', sp, 'crab').crab?.pose ?? '';
        const fc = kinMod.computeStageAnimationFrame(fastRun.segments, 'outbound', fp, 'crab').crab?.pose ?? '';
        if (sc && prevSlow && sc !== prevSlow) slowTransitions += 1;
        if (fc && prevFast && fc !== prevFast) fastTransitions += 1;
        prevSlow = sc;
        prevFast = fc;
      }
      assert.ok(
        fastTransitions > slowTransitions * 2,
        `crab stepping cadence must match locked speed (${fastTransitions} vs ${slowTransitions} transitions in 420ms)`,
      );
    }
  }

  // Mid-trip extreme speed surge on slowFlow (2 KB/s -> 20 MB/s) & extreme drop on fastFlow (10 MB/s -> 500 B/s):
  // NEITHER connection may accelerate or decelerate mid-outbound, and BOTH must keep constant d(progress)/dt & d(gaitPhase)/dt
  const expectedSlowDpPer20ms = 20 / slowLockedLegMs;
  const expectedFastDpPer20ms = 20 / fastLockedLegMs;
  const expectedSlowDgaitPer20ms = (20 / slowLockedLegMs) * Math.PI * 2 * 6;

  stageMod.reconcileStageAnimationRuns(
    speedQueue,
    [
      ...mixedChainFlows,
      { ...slowConn, throughputUpBps: 20_000_000, throughputDownBps: 0 },
      { ...fastConn, throughputUpBps: 500, throughputDownBps: 0 },
    ],
    1400,
  );
  assert.equal(slowRun.speedMultiplier, slowLockedSpeed, 'mid-outbound 2 KB/s -> 20 MB/s surge must NOT change locked speed');
  assert.equal(slowRun.lockedSegmentDurationMs, slowLockedSegMs);
  assert.equal(fastRun.speedMultiplier, fastLockedSpeed, 'mid-outbound 10 MB/s -> 500 B/s drop must NOT change locked speed');
  assert.equal(fastRun.lockedSegmentDurationMs, fastLockedSegMs);

  for (let t = 1400; t < 1700; t += 20) {
    const s0 = stageMod.evaluateStageRunMotion(slowRun, t);
    const s1 = stageMod.evaluateStageRunMotion(slowRun, t + 20);
    assert.equal(s0.speedMultiplier, slowLockedSpeed);
    assert.equal(s1.speedMultiplier, slowLockedSpeed);
    assert.ok(
      Math.abs((s1.progress - s0.progress) - expectedSlowDpPer20ms) < 1e-12,
      `slow flow outbound velocity must remain strictly constant at t=${t}`,
    );
    for (const style of ['yellow', 'black', 'brown', 'crab']) {
      const f0 = kinMod.computeStageAnimationFrame(slowRun.segments, 'outbound', s0.progress, style);
      const f1 = kinMod.computeStageAnimationFrame(slowRun.segments, 'outbound', s1.progress, style);
      if (f0.gaitPhaseRad > 0 && f1.gaitPhaseRad > 0) {
        assert.ok(
          Math.abs((f1.gaitPhaseRad - f0.gaitPhaseRad) - expectedSlowDgaitPer20ms) < 1e-9,
          `${style} gait cadence must remain strictly constant during mid-trip speed surge at t=${t}`,
        );
      }
    }
    if (t + 20 < 1000 + fastLockedLegMs) {
      const fa0 = stageMod.evaluateStageRunMotion(fastRun, t);
      const fa1 = stageMod.evaluateStageRunMotion(fastRun, t + 20);
      assert.equal(fa0.speedMultiplier, fastLockedSpeed);
      assert.ok(
        Math.abs((fa1.progress - fa0.progress) - expectedFastDpPer20ms) < 1e-12,
        `fast flow outbound velocity must remain strictly constant during mid-trip speed drop at t=${t}`,
      );
    }
  }

  // Fast flow arrives at destination & waits while slow flow is still outbound; then BOTH get opposite-speed return data!
  assert.equal(stageMod.advanceStageAnimationRuns(speedQueue, 1000 + fastLockedLegMs), true);
  assert.equal(fastRun.phase, 'waiting');
  assert.equal(slowRun.phase, 'outbound');

  // Slow flow finishes outbound at exact 1000 + slowLockedLegMs (never sped up by 20 MB/s!)
  assert.equal(stageMod.advanceStageAnimationRuns(speedQueue, 1000 + slowLockedLegMs - 20), false);
  assert.equal(stageMod.advanceStageAnimationRuns(speedQueue, 1000 + slowLockedLegMs), true);
  assert.equal(slowRun.phase, 'waiting');

  // Return data arrives: slow flow gets 25 MB/s download, fast flow gets 1 KB/s download ->
  // BOTH must STILL return at their own Trip 1 locked starting speeds!
  const returnTriggerT = 6000;
  stageMod.reconcileStageAnimationRuns(
    speedQueue,
    [
      ...mixedChainFlows,
      { ...slowConn, downloadBytes: 4_000_000, throughputDownBps: 25_000_000, throughputUpBps: 0 },
      { ...fastConn, downloadBytes: 2_048, throughputDownBps: 1_000, throughputUpBps: 0 },
    ],
    returnTriggerT,
  );
  assert.equal(slowRun.phase, 'returning');
  assert.equal(fastRun.phase, 'returning');
  assert.equal(slowRun.speedMultiplier, slowLockedSpeed, 'slow flow return must keep Trip 1 locked slow speed despite 25 MB/s download');
  assert.equal(slowRun.returnDurationMs, slowLockedLegMs);
  assert.equal(fastRun.speedMultiplier, fastLockedSpeed, 'fast flow return must keep Trip 1 locked fast speed despite 1 KB/s download');
  assert.equal(fastRun.returnDurationMs, fastLockedLegMs);

  // Verify constant return velocity & gait cadence matching outbound across all 4 styles even with another mid-return spike/drop
  stageMod.reconcileStageAnimationRuns(
    speedQueue,
    [
      ...mixedChainFlows,
      { ...slowConn, downloadBytes: 12_000_000, throughputDownBps: 15_000_000, throughputUpBps: 0 },
      { ...fastConn, downloadBytes: 4_096, throughputDownBps: 2_000, throughputUpBps: 0 },
    ],
    returnTriggerT + 200,
  );
  for (let dt = 220; dt < 460; dt += 20) {
    const r0 = stageMod.evaluateStageRunMotion(slowRun, returnTriggerT + dt);
    const r1 = stageMod.evaluateStageRunMotion(slowRun, returnTriggerT + dt + 20);
    assert.equal(r0.speedMultiplier, slowLockedSpeed);
    assert.ok(
      Math.abs((r1.progress - r0.progress) - expectedSlowDpPer20ms) < 1e-12,
      `return velocity must match outbound velocity at dt=${dt}`,
    );
    for (const style of ['yellow', 'black', 'brown', 'crab']) {
      const f0 = kinMod.computeStageAnimationFrame(slowRun.segments, 'returning', r0.progress, style);
      const f1 = kinMod.computeStageAnimationFrame(slowRun.segments, 'returning', r1.progress, style);
      if (f0.gaitPhaseRad > 0 && f1.gaitPhaseRad > 0) {
        assert.ok(
          Math.abs((f1.gaitPhaseRad - f0.gaitPhaseRad) - expectedSlowDgaitPer20ms) < 1e-9,
          `${style} return gait cadence must match outbound cadence exactly at dt=${dt}`,
        );
      }
    }
  }

  // Next trip re-locks to the connection's current rate at Trip 2 departure:
  // fastRun finishes Trip 1 return first -> starts Trip 2 locked at its now-slow 2 KB/s rate!
  assert.equal(stageMod.advanceStageAnimationRuns(speedQueue, returnTriggerT + fastLockedLegMs), true);
  assert.equal(fastRun.tripCount, 2);
  assert.equal(fastRun.phase, 'outbound');
  assert.equal(
    fastRun.speedMultiplier,
    kinMod.getStageAnimationSpeedMultiplier(2_000),
    'fast flow Trip 2 re-locks to current 2 KB/s rate at Trip 2 departure',
  );
  assert.equal(fastRun.returnDurationMs, fastRun.outboundDurationMs);

  // slowRun finishes Trip 1 return later -> starts Trip 2 locked at its now-fast 15 MB/s rate!
  assert.equal(stageMod.advanceStageAnimationRuns(speedQueue, returnTriggerT + slowLockedLegMs), true);
  assert.equal(slowRun.tripCount, 2);
  assert.equal(slowRun.phase, 'outbound');
  assert.equal(
    slowRun.speedMultiplier,
    kinMod.getStageAnimationSpeedMultiplier(15_000_000),
    'slow flow Trip 2 re-locks to current 15 MB/s rate at Trip 2 departure',
  );
  assert.equal(slowRun.returnDurationMs, slowRun.outboundDurationMs);
  assert.ok(slowRun.speedMultiplier > fastRun.speedMultiplier * 3, 'Trip 2 speeds flip cleanly when departing under new rates');

  // Byte-delta fallback when throughputDownBps / throughputUpBps are completely absent:
  // Trip 1 stays locked at neutral 1.0x without mid-trip drift; Trip 2 locks from byte-delta estimated rates
  const deltaQueue = stageMod.createStageAnimationQueue();
  stageMod.detectNewConnectionFlows(deltaQueue, mixedChainFlows, { ready: true, visible: true });
  const noRateSlow = {
    flowId: 'delta-slow',
    host: 'baidu.com',
    protocol: 'TCP',
    processName: 'Chrome',
    matchedRule: 'direct',
    outboundNode: '直连',
    outboundGroup: '直连',
    isDirect: true,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 500,
    startedAtUnixMs: t12 + 6000,
  };
  const noRateFast = {
    flowId: 'delta-fast',
    host: 'youtube.com',
    protocol: 'TCP',
    processName: 'YouTube',
    matchedRule: '流媒体',
    outboundNode: '香港 01',
    outboundGroup: '流媒体',
    isDirect: false,
    durationSec: 1,
    downloadBytes: 0,
    uploadBytes: 500,
    startedAtUnixMs: t12 + 6010,
  };
  const deltaBatch0 = [...mixedChainFlows, noRateSlow, noRateFast];
  const deltaFresh = stageMod.detectNewConnectionFlows(deltaQueue, deltaBatch0, { ready: true, visible: true });
  const deltaModel = stageMod.buildConnectionsStageModel(deltaBatch0, {
    stageWidth: 374,
    activeRunFlowIds: ['delta-slow', 'delta-fast'],
  });
  stageMod.enqueueStageAnimationRuns(deltaQueue, deltaFresh, deltaModel.flowRoutes, 10_000);
  const deltaSlowRun = deltaQueue.runs.find((r) => r.flowId === 'delta-slow');
  const deltaFastRun = deltaQueue.runs.find((r) => r.flowId === 'delta-fast');
  assert.equal(deltaSlowRun.speedMultiplier, 1);
  assert.equal(deltaFastRun.speedMultiplier, 1);

  // After 1000ms: delta-slow grew +2 KB (up & down), delta-fast grew +8 MB (up & down) without throughput*Bps fields
  stageMod.reconcileStageAnimationRuns(
    deltaQueue,
    [
      ...mixedChainFlows,
      { ...noRateSlow, uploadBytes: 2_500, downloadBytes: 2_000 },
      { ...noRateFast, uploadBytes: 8_000_500, downloadBytes: 8_000_000 },
    ],
    11_000,
  );
  assert.equal(deltaSlowRun.estimatedUpBps, 2_000);
  assert.equal(deltaFastRun.estimatedUpBps, 8_000_000);
  assert.equal(deltaSlowRun.speedMultiplier, 1, 'Trip 1 stays locked at departure speed even after byte-delta estimation arrives');
  assert.equal(deltaFastRun.speedMultiplier, 1, 'Trip 1 stays locked at departure speed even after byte-delta estimation arrives');

  // Rapid duplicate poll 20ms later with unchanged bytes must NOT erase estimated rate
  stageMod.reconcileStageAnimationRuns(
    deltaQueue,
    [
      ...mixedChainFlows,
      { ...noRateSlow, uploadBytes: 2_500, downloadBytes: 2_000 },
      { ...noRateFast, uploadBytes: 8_000_500, downloadBytes: 8_000_000 },
    ],
    11_020,
  );
  assert.equal(deltaFastRun.estimatedUpBps, 8_000_000, 'sub-250ms duplicate poll must preserve estimated rate');

  // Complete Trip 1 outbound (12_400), keep bytes growing during return (13_400), complete Trip 1 return (14_800) -> Trip 2 locks byte-delta speeds!
  stageMod.advanceStageAnimationRuns(deltaQueue, 12_400);
  assert.equal(deltaSlowRun.phase, 'returning');
  assert.equal(deltaFastRun.phase, 'returning');
  assert.equal(deltaSlowRun.speedMultiplier, 1);
  assert.equal(deltaFastRun.speedMultiplier, 1);
  stageMod.reconcileStageAnimationRuns(
    deltaQueue,
    [
      ...mixedChainFlows,
      { ...noRateSlow, uploadBytes: 4_500, downloadBytes: 4_000 },
      { ...noRateFast, uploadBytes: 16_000_500, downloadBytes: 16_000_000 },
    ],
    13_400,
  );
  stageMod.advanceStageAnimationRuns(deltaQueue, 14_800);
  assert.equal(deltaSlowRun.tripCount, 2);
  assert.equal(deltaFastRun.tripCount, 2);
  assert.ok(
    deltaFastRun.speedMultiplier > deltaSlowRun.speedMultiplier * 3,
    'Trip 2 locks per-connection byte-delta rates when explicit throughput fields are absent',
  );

  // Reduced motion ignores extreme network speed and stays on fixed calm timing across trips
  const rmQueue = stageMod.createStageAnimationQueue();
  stageMod.detectNewConnectionFlows(rmQueue, mixedChainFlows, { ready: true, visible: true });
  const rmFastFlow = { ...fastConn, flowId: 'rm-fast-1', throughputUpBps: 50_000_000, throughputDownBps: 50_000_000 };
  const rmBatch = [...mixedChainFlows, rmFastFlow];
  const rmFresh = stageMod.detectNewConnectionFlows(rmQueue, rmBatch, { ready: true, visible: true });
  const rmModel = stageMod.buildConnectionsStageModel(rmBatch, { stageWidth: 374, activeRunFlowIds: ['rm-fast-1'] });
  stageMod.enqueueStageAnimationRuns(rmQueue, rmFresh, rmModel.flowRoutes, 20_000, { reducedMotion: true });
  const rmRun = rmQueue.runs[0];
  assert.equal(rmRun.reducedMotion, true);
  assert.equal(rmRun.outboundDurationMs, kinMod.REDUCED_MOTION_LEG_DURATION_MS);
  assert.equal(rmRun.returnDurationMs, kinMod.REDUCED_MOTION_LEG_DURATION_MS);
  assert.equal(rmRun.speedMultiplier, 1);
  assert.equal(rmRun.lockedSegmentDurationMs, kinMod.REDUCED_MOTION_LEG_DURATION_MS);
  const rmMotionHalf = stageMod.evaluateStageRunMotion(rmRun, 20_325, { reducedMotion: true });
  assert.equal(rmMotionHalf.progress, 0.5);
  assert.equal(rmMotionHalf.segmentDurationMs, kinMod.REDUCED_MOTION_LEG_DURATION_MS);
  assert.equal(stageMod.advanceStageAnimationRuns(rmQueue, 20_640, { reducedMotion: true }), false);
  assert.equal(stageMod.advanceStageAnimationRuns(rmQueue, 20_650, { reducedMotion: true }), true);
  assert.equal(rmQueue.runs[0].phase, 'returning');
  assert.equal(rmQueue.runs[0].returnDurationMs, kinMod.REDUCED_MOTION_LEG_DURATION_MS);

  // 5d. Adaptive topology height (<= 10 apps), 1:1 unique opaque rule/relay cards, edge-only colored routes, and stable ordering
  assert.doesNotMatch(dogStageSrc, /\bh-\[312px\]\b/, 'ConnectionDogStage must use adaptive height instead of fixed h-[312px]');
  assert.match(dogStageSrc, /style="height:\s*\{model\.height\}px;"/);
  assert.match(dogStageSrc, /buildActiveRunLayouts\(/);
  assert.doesNotMatch(
    dogStageSrc,
    /color-mix\([^)]*transparent|data-route-traversed|running-bridge|focused-bridge/,
    'rule and relay cards must remain opaque solid surfaces with zero through-card bridge wires',
  );

  const assertEdgeOnlyWires = (model, wires, label) => {
    const intermediateCards = [...model.rules, ...model.relays];
    const cardById = new Map(
      [...model.apps, ...model.rules, ...model.relays, ...model.nodes].map((c) => [c.id, c]),
    );
    for (const wire of wires) {
      const edge = wire.edgeKey ?? wire.id;
      assert.ok(!edge.startsWith('bridge:'), `${label}: must not emit through-card bridge wire (${edge})`);
      const [fromId, toId] = edge.split('->');
      const fromCard = cardById.get(fromId);
      const toCard = cardById.get(toId);
      assert.ok(fromCard && toCard, `${label}: wire ${edge} must connect two real stage cards`);
      const minX = Math.min(...wire.segment.map((p) => p.x));
      const maxX = Math.max(...wire.segment.map((p) => p.x));
      assert.ok(
        minX >= fromCard.x + fromCard.width - 2 && maxX <= toCard.x + 2,
        `${label}: wire ${edge} must stay strictly between card edges (got x=[${minX.toFixed(1)}, ${maxX.toFixed(1)}])`,
      );
      for (const card of intermediateCards) {
        const crossesInterior =
          minX < card.x + 4 && maxX > card.x + card.width - 4 &&
          Math.max(...wire.segment.map((p) => p.y)) > card.y + 2 &&
          Math.min(...wire.segment.map((p) => p.y)) < card.y + card.height - 2;
        assert.equal(crossesInterior, false, `${label}: wire ${edge} must never cross through card ${card.id}`);
      }
    }
  };

  const assertNoCardOverlaps = (model, label) => {
    for (const col of [model.apps, model.rules, model.relays, model.nodes]) {
      for (let i = 0; i < col.length; i += 1) {
        const c = col[i];
        assert.ok(c.y >= 32 && c.y + c.height <= model.height, `${label}: card ${c.id} must stay inside stage bounds`);
        if (i > 0) {
          assert.ok(c.y >= col[i - 1].y + col[i - 1].height + 4, `${label}: cards ${col[i - 1].id} and ${c.id} must never overlap`);
        }
      }
    }
  };

  // 1) 4 apps, 4 rules, 4 nodes (1 route each)
  const fourOneToOneFlows = [
    { flowId: 's4-1', host: 'youtube.com', protocol: 'TCP', processName: 'YouTube', matchedRule: '流媒体', outboundNode: '香港 01', outboundGroup: '流媒体', isDirect: false, durationSec: 12, downloadBytes: 10_000, uploadBytes: 1_000, startedAtUnixMs: t12 + 1 },
    { flowId: 's4-2', host: 'discord.com', protocol: 'TCP', processName: 'Discord', matchedRule: '社交', outboundNode: '日本 02', outboundGroup: '社交', isDirect: false, durationSec: 12, downloadBytes: 10_000, uploadBytes: 1_000, startedAtUnixMs: t12 + 2 },
    { flowId: 's4-3', host: 'telegram.org', protocol: 'TCP', processName: 'Telegram', matchedRule: 'AI 服务', outboundNode: '新加坡 03', outboundGroup: 'AI 服务', isDirect: false, durationSec: 12, downloadBytes: 10_000, uploadBytes: 1_000, startedAtUnixMs: t12 + 3 },
    { flowId: 's4-4', host: 'github.com', protocol: 'TCP', processName: 'Chrome', matchedRule: '开发', outboundNode: '美国 04', outboundGroup: '开发', isDirect: false, durationSec: 12, downloadBytes: 10_000, uploadBytes: 1_000, startedAtUnixMs: t12 + 4 },
  ];
  const fourOneToOneModel = stageMod.buildConnectionsStageModel(fourOneToOneFlows, { stageWidth: 366 });
  assert.equal(fourOneToOneModel.apps.length, 4);
  assert.equal(fourOneToOneModel.rules.length, 4);
  assert.equal(fourOneToOneModel.nodes.length, 4);
  assert.equal(fourOneToOneModel.isRuleBanded, false);
  assert.equal('activeBridges' in fourOneToOneModel, false, 'stage model must not emit through-card bridges');
  assertNoCardOverlaps(fourOneToOneModel, '4x4x4');
  assertEdgeOnlyWires(fourOneToOneModel, fourOneToOneModel.inactiveWires, '4x4x4');
  for (const flow of fourOneToOneFlows) {
    const route = fourOneToOneModel.flowRoutes[flow.flowId];
    assert.ok(route && route.wires.length === 2);
    assert.equal(route.wires[0].color, route.wires[1].color, 'left and right wires of each route must share the same color');
  }

  // 2) 4 apps, 2 rules, 2 nodes
  const fourTwoByTwoFlows = [
    { flowId: 's42-1', host: 'youtube.com', protocol: 'TCP', processName: 'YouTube', matchedRule: '流媒体', outboundNode: '日本 02', outboundGroup: '流媒体', isDirect: false, durationSec: 10, downloadBytes: 8_000, uploadBytes: 1_000, startedAtUnixMs: t12 + 1 },
    { flowId: 's42-2', host: 'telegram.org', protocol: 'TCP', processName: 'Telegram', matchedRule: '流媒体', outboundNode: '香港 01', outboundGroup: '流媒体', isDirect: false, durationSec: 10, downloadBytes: 8_000, uploadBytes: 1_000, startedAtUnixMs: t12 + 2 },
    { flowId: 's42-3', host: 'discord.com', protocol: 'TCP', processName: 'Discord', matchedRule: '社交', outboundNode: '日本 02', outboundGroup: '社交', isDirect: false, durationSec: 10, downloadBytes: 8_000, uploadBytes: 1_000, startedAtUnixMs: t12 + 3 },
    { flowId: 's42-4', host: 'github.com', protocol: 'TCP', processName: 'Chrome', matchedRule: '社交', outboundNode: '香港 01', outboundGroup: '社交', isDirect: false, durationSec: 10, downloadBytes: 8_000, uploadBytes: 1_000, startedAtUnixMs: t12 + 4 },
  ];
  const fourTwoByTwoModel = stageMod.buildConnectionsStageModel(fourTwoByTwoFlows, { stageWidth: 366 });
  assert.equal(fourTwoByTwoModel.apps.length, 4);
  assert.equal(fourTwoByTwoModel.rules.length, 2);
  assert.equal(fourTwoByTwoModel.nodes.length, 2);
  assertNoCardOverlaps(fourTwoByTwoModel, '4x2x2');
  assertEdgeOnlyWires(fourTwoByTwoModel, fourTwoByTwoModel.inactiveWires, '4x2x2');
  assert.equal(
    new Set(fourTwoByTwoFlows.map((f) => fourTwoByTwoModel.flowRoutes[f.flowId].color)).size,
    4,
    'each of the 4 routes in 4-app/2-rule/2-node stage must keep a distinct traceable color',
  );

  // 3) 10 apps, 1 connection each, 5 rules, 5 nodes
  const tenAppNames = ['Netflix', 'Instagram', 'Telegram', 'YouTube', 'Spotify', 'Discord', 'WhatsApp', 'GitHub', 'Chrome', 'Firefox'];
  const fiveRules = ['流媒体', '开发', 'AI 服务', '社交', '广告拦截'];
  const fiveNodes = ['香港 01', '新加坡 03', '美国 04', '日本 02', 'direct'];
  const tenSingleFlows = tenAppNames.map((name, i) => {
    const rIdx = Math.floor(i / 2);
    const rule = fiveRules[rIdx];
    const node = fiveNodes[rIdx];
    return {
      flowId: `ten-single-${i + 1}`,
      host: `${name.toLowerCase()}.example.net`,
      protocol: 'TCP',
      processName: name,
      matchedRule: rule,
      outboundNode: node,
      outboundGroup: rule,
      isDirect: node === 'direct',
      durationSec: 10,
      downloadBytes: 10_000,
      uploadBytes: 2_000,
      throughputDownBps: 0,
      throughputUpBps: 0,
      startedAtUnixMs: t12 + i * 10,
    };
  });
  const tenSingleModel = stageMod.buildConnectionsStageModel(tenSingleFlows, { stageWidth: 366 });
  assert.equal(tenSingleModel.isRuleBanded, false, 'stage must never clone nodes into duplicated rule bands');
  assert.equal(tenSingleModel.apps.length, 10, '10-app stage must display all 10 unique apps');
  assert.equal(tenSingleModel.rules.length, 5, '10-app stage must display all 5 unique rules');
  assert.equal(tenSingleModel.nodes.length, 5, '10-app stage must display each of the 5 exit nodes exactly once');
  assert.ok(tenSingleModel.height > 312, `10-app adaptive stage height (${tenSingleModel.height}) must grow beyond fixed 312px`);
  assert.equal(Object.keys(tenSingleModel.flowRoutes).length, 10, 'every staged flow must have a live route');
  assertNoCardOverlaps(tenSingleModel, '10-single');
  assertEdgeOnlyWires(tenSingleModel, tenSingleModel.inactiveWires, '10-single');
  assert.equal(Math.min(...tenSingleModel.apps.map((c) => c.height)), 34, 'app cards must never be squished');
  assert.ok(Math.min(...tenSingleModel.rules.map((c) => c.height)) >= 62, 'rule cards must never be squished');
  assert.equal(Math.min(...tenSingleModel.nodes.map((c) => c.height)), 54, 'node cards must never be squished');
  assert.ok(
    tenSingleModel.backgroundWires.every((w) => Boolean(w.color) && Boolean(w.bandRuleId)),
    'background wires must preserve route color and rule ownership',
  );
  for (const flow of tenSingleFlows) {
    const route = tenSingleModel.flowRoutes[flow.flowId];
    assert.ok(route && route.wires.length === 2);
    assert.equal(route.wires[0].color, route.wires[1].color, 'left and right route wires must match in 10-app stage');
  }

  // 4) 10 apps, 2 connections each (20 connections across 5 rules, 5 nodes)
  const tenDualFlows = tenAppNames.flatMap((name, i) => [0, 1].map((slot) => {
    const rIdx = (Math.floor(i / 2) + slot) % fiveRules.length;
    const nIdx = (rIdx + slot) % fiveNodes.length;
    const rule = fiveRules[rIdx];
    const node = fiveNodes[nIdx];
    return {
      flowId: `ten-dual-${i + 1}-${slot + 1}`,
      host: `${name.toLowerCase()}-${slot + 1}.example.net`,
      protocol: 'TCP',
      processName: name,
      matchedRule: rule,
      outboundNode: node,
      outboundGroup: rule,
      isDirect: node === 'direct',
      durationSec: 10,
      downloadBytes: 10_000,
      uploadBytes: 2_000,
      throughputDownBps: 0,
      throughputUpBps: 0,
      startedAtUnixMs: t12 + i * 20 + slot * 5,
    };
  }));
  const tenDualModel = stageMod.buildConnectionsStageModel(tenDualFlows, { stageWidth: 366 });
  assert.equal(tenDualModel.apps.length, 10);
  assert.equal(tenDualModel.rules.length, 5);
  assert.equal(tenDualModel.nodes.length, 5, '10-app dual-route stage must keep 1:1 unique node cards');
  assertNoCardOverlaps(tenDualModel, '10-dual');
  assertEdgeOnlyWires(tenDualModel, tenDualModel.inactiveWires, '10-dual');
  for (const flow of tenDualFlows) {
    const route = tenDualModel.flowRoutes[flow.flowId];
    assert.ok(route && route.wires.length === 2);
    assert.equal(route.wires[0].color, route.wires[1].color, 'dual-route left and right colors must match per route');
  }

  // Active runs sharing a Rule->Node edge get distinct end-to-end colors, staggered non-overlapping paths, and zero through-card bridges
  const sharedEdgeFlows = [
    { flowId: 'sh-1', host: 'youtube.com', protocol: 'TCP', processName: 'YouTube', matchedRule: '流媒体', outboundNode: '香港 01', outboundGroup: '流媒体', isDirect: false, durationSec: 1, downloadBytes: 0, uploadBytes: 1000, throughputUpBps: 100_000, startedAtUnixMs: t12 + 1 },
    { flowId: 'sh-2', host: 'google.com', protocol: 'TCP', processName: 'Chrome', matchedRule: '流媒体', outboundNode: '香港 01', outboundGroup: '流媒体', isDirect: false, durationSec: 1, downloadBytes: 0, uploadBytes: 1000, throughputUpBps: 100_000, startedAtUnixMs: t12 + 2 },
    { flowId: 'sh-3', host: 'youtube.com', protocol: 'TCP', processName: 'YouTube', matchedRule: '社交', outboundNode: '日本 02', outboundGroup: '社交', isDirect: false, durationSec: 1, downloadBytes: 0, uploadBytes: 1000, throughputUpBps: 100_000, startedAtUnixMs: t12 + 3 },
  ];
  const sharedModel = stageMod.buildConnectionsStageModel(sharedEdgeFlows, { stageWidth: 366 });
  const sharedQueue = stageMod.createStageAnimationQueue();
  stageMod.detectNewConnectionFlows(sharedQueue, [], { ready: true, visible: true });
  const freshShared = stageMod.detectNewConnectionFlows(sharedQueue, sharedEdgeFlows, { ready: true, visible: true });
  stageMod.enqueueStageAnimationRuns(sharedQueue, freshShared, sharedModel.flowRoutes, 1000);
  const activeLayouts = stageMod.buildActiveRunLayouts(sharedQueue.runs, sharedModel);
  assert.equal(activeLayouts.byRunId.size, 3);
  const r1Layout = activeLayouts.byRunId.get(sharedQueue.runs[0].runId);
  const r2Layout = activeLayouts.byRunId.get(sharedQueue.runs[1].runId);
  const r3Layout = activeLayouts.byRunId.get(sharedQueue.runs[2].runId);
  assert.ok(r1Layout && r2Layout && r3Layout);
  // End-to-end color continuity for every active route + distinct colors across all 3 active routes
  assert.equal(r1Layout.wires[0].color, r1Layout.wires[1].color, 'same route keeps one color from app through rule to node');
  assert.equal(r2Layout.wires[0].color, r2Layout.wires[1].color);
  assert.equal(r3Layout.wires[0].color, r3Layout.wires[1].color);
  assert.equal(new Set([r1Layout.color, r2Layout.color, r3Layout.color]).size, 3, 'concurrent active routes must use distinct colors');
  // Shared Rule->Node edge (流媒体 -> 香港 01) gets two staggered parallel paths instead of overlapping
  assert.notEqual(r1Layout.wires[1].d, r2Layout.wires[1].d, 'parallel routes sharing Rule->Node must be offset into distinct curves');
  // Active routes NEVER emit through-card bridges and every active wire terminates cleanly at card edges
  assert.equal('bridges' in activeLayouts, false, 'active run layout must not emit through-card bridges');
  assert.equal('traversedCardIds' in activeLayouts, false, 'active run layout must not mark cards translucent');
  assertEdgeOnlyWires(sharedModel, activeLayouts.wires.map((entry) => entry.wire), 'shared-active');

  // Chained route (App -> Rule -> Relay -> Node) also keeps edge-only wires with zero bridges across rule/relay cards
  const chainedActiveFlows = [
    { flowId: 'ch-act-1', host: 'chat.openai.com', protocol: 'TCP', processName: 'Discord', matchedRule: 'AI 服务', outboundNode: '新加坡 静态出口', outboundGroup: 'AI 服务', relayChain: ['香港 01', '新加坡 静态出口'], isDirect: false, durationSec: 1, downloadBytes: 0, uploadBytes: 1000, throughputUpBps: 100_000, startedAtUnixMs: t12 + 1 },
  ];
  const chainedActiveModel = stageMod.buildConnectionsStageModel(chainedActiveFlows, { stageWidth: 374, focus: { column: 'rule', id: 'rule:AI 服务' } });
  assertEdgeOnlyWires(chainedActiveModel, chainedActiveModel.activeWires, 'chained-focused');
  const chainedQueue = stageMod.createStageAnimationQueue();
  stageMod.detectNewConnectionFlows(chainedQueue, [], { ready: true, visible: true });
  const freshChained = stageMod.detectNewConnectionFlows(chainedQueue, chainedActiveFlows, { ready: true, visible: true });
  stageMod.enqueueStageAnimationRuns(chainedQueue, freshChained, chainedActiveModel.flowRoutes, 1000);
  const chainedLayouts = stageMod.buildActiveRunLayouts(chainedQueue.runs, chainedActiveModel);
  assert.equal(chainedLayouts.wires.length, 3);
  assert.equal(new Set(chainedLayouts.wires.map((w) => w.color)).size, 1, 'chained active route keeps one unified color across all 3 corridors');
  assertEdgeOnlyWires(chainedActiveModel, chainedLayouts.wires.map((entry) => entry.wire), 'chained-active');

  // Card ordering remains stable when live throughput changes mid-animation
  const boostedSharedModel = stageMod.buildConnectionsStageModel(
    sharedEdgeFlows.map((f, idx) => ({ ...f, throughputDownBps: idx === 2 ? 25_000_000 : 100 })),
    { stageWidth: 366 },
  );
  assert.deepEqual(
    boostedSharedModel.apps.map((c) => c.id),
    sharedModel.apps.map((c) => c.id),
    'app card ordering must not jump when throughput fluctuates',
  );
  assert.deepEqual(
    boostedSharedModel.nodes.map((c) => c.id),
    sharedModel.nodes.map((c) => c.id),
    'node card ordering must not jump when throughput fluctuates',
  );

  // 6. Unused connections-close-all sheet entry and component remain removed
  assert.equal(existsSync('src/lib/components/mobile-v2/connections/CloseAllConnectionsSheet.svelte'), false);
  assert.doesNotMatch(shellSrc, /CloseAllConnectionsSheet|connections-close-all/);
  assert.doesNotMatch(navSrc, /connections-close-all/);
  assert.doesNotMatch(historySyncSrc, /connections-close-all/);
});

test('Pre-push audit fixes #1-#4: Android TUN receipt confirmation, managed subscription guard, sync/save timestamps, and unknown usage traffic', () => {
  const guiStateSrc = readFileSync('src/lib/services/gui-state.svelte.ts', 'utf8');
  const helpersSrc = readFileSync('src/lib/features/mobile-v2/helpers.ts', 'utf8');

  // Audit #1: Android TUN command receipt confirms toggle result even when follow-up status query fails
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: true,
      receipt: { enabled: true },
      refreshedStatus: { enabled: false },
      refreshError: '状态查询失败',
    }),
    { confirmed: true, message: 'TUN 模式已开启', tone: 'info' },
  );
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: false,
      receipt: { enabled: false },
      refreshedStatus: { enabled: true },
      refreshError: '状态查询失败',
    }),
    { confirmed: true, message: 'TUN 模式已关闭', tone: 'off' },
  );
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: true,
      receipt: { enabled: false, lastError: 'VPN 权限未授予' },
      refreshedStatus: { enabled: false },
      refreshError: null,
    }),
    { confirmed: false, message: 'VPN 权限未授予', tone: 'error' },
  );
  // Missing receipt + missing refreshed snapshot must NOT fabricate a confirmed disable
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: false,
      receipt: null,
      refreshedStatus: null,
      refreshError: null,
    }),
    { confirmed: false, message: '未能确认 TUN 已关闭，请重试', tone: 'error' },
  );
  assert.match(stateSrc, /const receipt = enabled\s*\?\s*await enableAndroidTun\(\)\s*:\s*await disableAndroidTun\(\);/);
  assert.match(stateSrc, /guiState\.acceptTunStatusReceipt\(receipt\)/);
  assert.match(stateSrc, /resolveAndroidTunToggleOutcome\(/);
  assert.match(guiStateSrc, /acceptTunStatusReceipt\(status:\s*GuiTunStatus\)/);

  // Audit #2: Synced subscriptions carry no plugin-managed ownership branch
  assert.doesNotMatch(stateSrc, /managedSource|isManagedProfileSource|插件托管/);

  // Audit #3: Subscription sync time mapped from linkedSub.lastSyncAtUnixMs separately from config updatedAtUnixMs
  assert.match(stateSrc, /lastSyncAtMs:\s*linkedSub\?\.lastSyncAtUnixMs \?\? null/);
  // Audit #3b: The config creation time is mapped for the detail page import time
  assert.match(stateSrc, /createdAtMs:\s*p\.createdAtUnixMs/);

  // Audit #4: Quota-only traffic (unknown usage) must NOT render 0 B or 0%, while genuine 0 usage and missing traffic behave accurately
  const helpersJs = stripTypeScriptTypes(
    helpersSrc.replace(/^import\s+.*$/gm, '').replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, ''),
    { mode: 'strip' },
  );
  const { formatSubscriptionTraffic } = new Function(
    'parseNodeName',
    `${helpersJs}\nreturn { formatSubscriptionTraffic };`,
  )((name) => ({ cleanName: name, flagCode: null }));

  const quotaOnly = formatSubscriptionTraffic({
    kind: 'subscription',
    totalBytes: 107_374_182_400,
    expireAtUnixMs: Date.UTC(2026, 11, 31, 12, 0, 0),
  });
  assert.ok(quotaOnly, 'quota-only subscription should still display quota metadata');
  assert.equal(quotaOnly.usedBytes, null);
  assert.equal(quotaOnly.usedText, null);
  assert.equal(quotaOnly.percent, null);
  assert.equal(quotaOnly.clampedPercent, null);
  assert.equal(quotaOnly.usageLabel, '用量未知 / 107.37 GB');
  assert.doesNotMatch(quotaOnly.usageLabel, /^0 B\b/);
  assert.equal(quotaOnly.expireLabel, '2026/12/31');

  const genuineZero = formatSubscriptionTraffic({
    kind: 'subscription',
    uploadBytes: 0,
    downloadBytes: 0,
    totalBytes: 107_374_182_400,
  });
  assert.ok(genuineZero);
  assert.equal(genuineZero.usedBytes, 0);
  assert.equal(genuineZero.percent, 0);
  assert.equal(genuineZero.clampedPercent, 0);
  assert.equal(genuineZero.usageLabel, '0 B / 107.37 GB');

  assert.equal(formatSubscriptionTraffic({ kind: 'subscription' }), null);
  assert.equal(
    formatSubscriptionTraffic({ kind: 'subscription', expireAtUnixMs: Date.UTC(2026, 11, 31) }),
    null,
  );
});

test('Re-push audit fixes #1-#3 & #5: Android TUN follow-up override, partial traffic unknown usage, subscription list failure preservation, and disconnected last-latency marker', () => {
  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const helpersSrc = readFileSync('src/lib/features/mobile-v2/helpers.ts', 'utf8');
  const helpersJs = stripTypeScriptTypes(
    helpersSrc.replace(/^import\s+.*$/gm, '').replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, ''),
    { mode: 'strip' },
  );
  const { formatSubscriptionTraffic, canRefreshProfileSubscription } = new Function(
    'parseNodeName',
    `${helpersJs}\nreturn { formatSubscriptionTraffic, canRefreshProfileSubscription };`,
  )((name) => ({ cleanName: name, flagCode: null }));

  // Re-audit #1: When follow-up status query SUCCEEDS with opposite state, trust observed runtime state over earlier command receipt
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: true,
      receipt: { enabled: true },
      refreshedStatus: { enabled: false },
      refreshError: null,
    }),
    { confirmed: false, message: '未能确认 TUN 已开启，请重试', tone: 'error' },
  );
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: true,
      receipt: { enabled: true },
      refreshedStatus: { enabled: false, lastError: 'VPN 接管已被系统撤销' },
      refreshError: null,
    }),
    { confirmed: false, message: 'VPN 接管已被系统撤销', tone: 'error' },
  );
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: false,
      receipt: { enabled: false },
      refreshedStatus: { enabled: true },
      refreshError: null,
    }),
    { confirmed: false, message: '未能确认 TUN 已关闭，请重试', tone: 'error' },
  );
  // Follow-up query succeeds and matches desired state -> confirmed success
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: true,
      receipt: { enabled: true },
      refreshedStatus: { enabled: true },
      refreshError: null,
    }),
    { confirmed: true, message: 'TUN 模式已开启', tone: 'info' },
  );
  // Follow-up query fails -> retain confirmed command receipt
  assert.deepEqual(
    helpers.resolveAndroidTunToggleOutcome({
      desiredEnabled: true,
      receipt: { enabled: true },
      refreshedStatus: { enabled: false },
      refreshError: 'IPC timeout',
    }),
    { confirmed: true, message: 'TUN 模式已开启', tone: 'info' },
  );

  // Re-audit #2: Partial upload-only or download-only traffic must NOT be treated as total usage or quota percentage
  const uploadZeroOnly = formatSubscriptionTraffic({
    kind: 'subscription',
    uploadBytes: 0,
    totalBytes: 100_000_000_000,
  });
  assert.ok(uploadZeroOnly);
  assert.equal(uploadZeroOnly.usedBytes, null);
  assert.equal(uploadZeroOnly.usedText, null);
  assert.equal(uploadZeroOnly.percent, null);
  assert.equal(uploadZeroOnly.clampedPercent, null);
  assert.equal(uploadZeroOnly.usageLabel, '用量未知 / 100.00 GB');
  assert.equal(uploadZeroOnly.uploadText, '0 B');
  assert.equal(uploadZeroOnly.downloadText, null);

  const downloadOnlyWithQuota = formatSubscriptionTraffic({
    kind: 'subscription',
    downloadBytes: 20_000_000_000,
    totalBytes: 100_000_000_000,
  });
  assert.ok(downloadOnlyWithQuota);
  assert.equal(downloadOnlyWithQuota.usedBytes, null);
  assert.equal(downloadOnlyWithQuota.percent, null);
  assert.equal(downloadOnlyWithQuota.clampedPercent, null);
  assert.equal(downloadOnlyWithQuota.usageLabel, '用量未知 / 100.00 GB');
  assert.equal(downloadOnlyWithQuota.uploadText, null);
  assert.equal(downloadOnlyWithQuota.downloadText, '20.00 GB');

  const downloadOnlyNoQuota = formatSubscriptionTraffic({
    kind: 'subscription',
    downloadBytes: 20_000_000_000,
  });
  assert.ok(downloadOnlyNoQuota);
  assert.equal(downloadOnlyNoQuota.usedBytes, null);
  assert.equal(downloadOnlyNoQuota.percent, null);
  assert.equal(downloadOnlyNoQuota.clampedPercent, null);
  assert.equal(downloadOnlyNoQuota.usageLabel, '用量未知');
  assert.equal(downloadOnlyNoQuota.downloadText, '20.00 GB');

  // Genuine zero when both upload and download are explicitly 0 still shows 0 B and 0%
  const bothZero = formatSubscriptionTraffic({
    kind: 'subscription',
    uploadBytes: 0,
    downloadBytes: 0,
    totalBytes: 100_000_000_000,
  });
  assert.ok(bothZero);
  assert.equal(bothZero.usedBytes, 0);
  assert.equal(bothZero.percent, 0);
  assert.equal(bothZero.clampedPercent, 0);
  assert.equal(bothZero.usageLabel, '0 B / 100.00 GB');

  // Re-audit #3: Subscription sync succeeds, but subscription_list fails -> preserve remote identity, subscriptionId, sync time, refresh capability, and quota
  const existingRemote = {
    id: 'cfg-1',
    name: '主力订阅',
    kind: 'subscription',
    url: 'https://example.com/sub',
    nodeCount: 12,
    uploadBytes: 1_000_000_000,
    downloadBytes: 4_000_000_000,
    totalBytes: 100_000_000_000,
    expireAtUnixMs: Date.UTC(2026, 11, 31),
    updatedAtMs: 1_700_000_000_000,
    lastSyncAtMs: 1_700_000_010_000,
    active: true,
    subscriptionId: 'sub-1',
  };

  const withReceipt = helpers.applySubscriptionReceiptToProfile(existingRemote, {
    id: 'sub-1',
    name: '主力订阅',
    url: 'https://example.com/sub',
    enabled: true,
    kernel: 'zero',
    format: 'json',
    policySelections: {},
    nodeCount: 15,
    uploadBytes: 2_000_000_000,
    downloadBytes: 8_000_000_000,
    totalBytes: 100_000_000_000,
    expireAtUnixMs: Date.UTC(2026, 11, 31),
    updatedAtUnixMs: 1_700_000_050_000,
    lastSyncAtUnixMs: 1_700_000_090_000,
  });
  assert.equal(withReceipt.kind, 'subscription');
  assert.equal(withReceipt.subscriptionId, 'sub-1');
  assert.equal(withReceipt.lastSyncAtMs, 1_700_000_090_000);
  assert.equal(withReceipt.downloadBytes, 8_000_000_000);

  const afterListFailure = helpers.mergeProxyConfigsWithSubscriptions({
    configs: [
      {
        id: 'cfg-1',
        name: '主力订阅',
        kernel: 'zero',
        format: 'json',
        active: true,
        updatedAtUnixMs: 1_700_000_020_000,
        capabilities: { hasProxyNodes: true, hasProxyGroups: true, hasRouteRules: false, hasRuleSets: false, hasSelector: true, hasUrlTest: false, featureKeys: [] },
      },
    ],
    subscriptions: null,
    previousProfiles: [withReceipt],
    activeNodeCount: 15,
  });
  assert.equal(afterListFailure.length, 1);
  assert.equal(afterListFailure[0].kind, 'subscription');
  assert.equal(afterListFailure[0].subscriptionId, 'sub-1');
  assert.equal(afterListFailure[0].lastSyncAtMs, 1_700_000_090_000);
  assert.equal(afterListFailure[0].totalBytes, 100_000_000_000);
  assert.equal(afterListFailure[0].uploadBytes, 2_000_000_000);
  assert.equal(afterListFailure[0].downloadBytes, 8_000_000_000);
  assert.equal(canRefreshProfileSubscription(afterListFailure[0]), true);

  // Even without receipt payload, subscription_list failure must not downgrade known remote profile
  const afterListFailureNoReceipt = helpers.mergeProxyConfigsWithSubscriptions({
    configs: [
      {
        id: 'cfg-1',
        name: '主力订阅',
        kernel: 'zero',
        format: 'json',
        active: true,
        updatedAtUnixMs: 1_700_000_020_000,
        capabilities: { hasProxyNodes: true, hasProxyGroups: true, hasRouteRules: false, hasRuleSets: false, hasSelector: true, hasUrlTest: false, featureKeys: [] },
      },
    ],
    subscriptions: null,
    previousProfiles: [existingRemote],
    activeNodeCount: 12,
  });
  assert.equal(afterListFailureNoReceipt[0].kind, 'subscription');
  assert.equal(afterListFailureNoReceipt[0].subscriptionId, 'sub-1');
  assert.equal(afterListFailureNoReceipt[0].lastSyncAtMs, 1_700_000_010_000);
  assert.equal(afterListFailureNoReceipt[0].totalBytes, 100_000_000_000);

  // When subscription_list succeeds and returns empty, unlinked config is mapped as local
  const afterEmptyListSuccess = helpers.mergeProxyConfigsWithSubscriptions({
    configs: [
      {
        id: 'cfg-1',
        name: '本地配置',
        kernel: 'zero',
        format: 'json',
        active: true,
        updatedAtUnixMs: 1_700_000_020_000,
        capabilities: { hasProxyNodes: true, hasProxyGroups: true, hasRouteRules: false, hasRuleSets: false, hasSelector: true, hasUrlTest: false, featureKeys: [] },
      },
    ],
    subscriptions: [],
    previousProfiles: [existingRemote],
    activeNodeCount: 12,
  });
  assert.equal(afterEmptyListSuccess[0].kind, 'local');
  assert.equal(afterEmptyListSuccess[0].subscriptionId, undefined);

  assert.match(stateSrc, /const subs = subRes\.status === 'fulfilled' \? subRes\.value : null;/);
  assert.match(stateSrc, /mergeProxyConfigsWithSubscriptions\(/);
  assert.match(stateSrc, /applySubscriptionReceiptToProfile\(/);

  // Re-audit #5: HomeView compact node summary restores disconnected last-latency marker
  const nodeSummaryIdx = homeSrc.indexOf('data-home-node-summary');
  const profileCardIdx = homeSrc.indexOf('data-tour-target="profile"');
  assert.ok(nodeSummaryIdx > 0 && profileCardIdx > nodeSummaryIdx);
  const nodeSummarySection = homeSrc.slice(nodeSummaryIdx, profileCardIdx);
  assert.match(
    nodeSummarySection,
    /\{#if !mobileApp\.isConnected\}[\s\S]*?data-home-node-last-latency=""[\s\S]*?上次延迟[\s\S]*?\{\/if\}/,
  );
  assert.match(
    nodeSummarySection,
    /data-home-node-last-latency=""[\s\S]*?class="font-num tnum flex-none \{latencyColorClass\}"/,
  );
  assert.match(nodeSummarySection, /text-m-red-text">\s*\{formatLatencyText\(/);
});

test('Traffic Stats redesign: period dropdown, custom date inputs, node/app/rule distributions, honest empty periods, and drill-down isolation', async () => {
  const statsViewSrc = readFileSync('src/lib/components/mobile-v2/home/TrafficStatsView.svelte', 'utf8');
  const detailViewSrc = readFileSync('src/lib/components/mobile-v2/home/TrafficDetailView.svelte', 'utf8');
  const reqsViewSrc = readFileSync('src/lib/components/mobile-v2/home/TrafficRequestsView.svelte', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const historySyncSrc = readFileSync('src/lib/features/mobile-v2/history-sync.ts', 'utf8');

  // 1. Strict UI hygiene & architecture guards across all 3 traffic stats views
  for (const [name, src] of [
    ['TrafficStatsView', statsViewSrc],
    ['TrafficDetailView', detailViewSrc],
    ['TrafficRequestsView', reqsViewSrc],
  ]) {
    assert.doesNotMatch(src, /<style\b/, `${name} must not contain <style>`);
    assert.doesNotMatch(src, /backdrop-filter|backdrop-blur/, `${name} must not use backdrop-filter`);
    assert.doesNotMatch(src, /\bdemoMode\b/, `${name} must not branch on demoMode`);
    assert.doesNotMatch(src, /\bfont-bold\b/, `${name} must not use font-weight 700`);
    assert.doesNotMatch(src, /bg-black|bg-primary\b/, `${name} must not use black buttons`);
    assert.doesNotMatch(src, /node-detail|NodeDetailView/, `${name} must not reference node-detail`);
    assert.doesNotMatch(src, /示例数据|演示数据|待内核支持|AnyTLS|TUIC|Clash|Karing/, `${name} must not contain forbidden copy`);
  }

  // 2. Period dropdown (no 本次), custom date text inputs (no calendar/type="date"/in-app keyboard), and 3 distribution tabs
  assert.match(statsViewSrc, /data-traffic-period-trigger=""/);
  assert.match(statsViewSrc, /data-traffic-period-menu=""/);
  assert.doesNotMatch(statsViewSrc, /本次|value="session"/);
  assert.doesNotMatch(statsViewSrc, /统计范围/, 'TrafficStatsView must not add unapproved 统计范围 footer under app/rule lists');
  assert.match(statsViewSrc, /开始日期/);
  assert.match(statsViewSrc, /结束日期/);
  assert.match(statsViewSrc, /placeholder="年-月-日"/);
  assert.match(statsViewSrc, /type="text"/);
  assert.match(statsViewSrc, /inputmode="numeric"/);
  assert.doesNotMatch(statsViewSrc, /type="date"|type="datetime|Calendar|DatePicker/);
  assert.match(statsViewSrc, /value="node"[^>]*>按节点</);
  assert.match(statsViewSrc, /value="app"[^>]*>按应用</);
  assert.match(statsViewSrc, /value="rule"[^>]*>按规则</);
  assert.match(statsViewSrc, /<RegionBadge\b/);
  assert.match(statsViewSrc, /<AppServiceIcon\b/);
  assert.match(statsViewSrc, /<Progress[^>]*variant="mobile"/);

  // 2b. Single-selection segmented control hygiene (instant inactive reset; no 150ms dual-blue crossfade)
  const segItemSrc = readFileSync('src/lib/components/AppSegmentedControl/Item.svelte', 'utf8');
  assert.doesNotMatch(segItemSrc, /transition-\[background-color,color,box-shadow\] duration-150/);
  assert.match(segItemSrc, /data-\[state=off\]:bg-transparent data-\[state=off\]:text-m-body data-\[state=off\]:shadow-none/);
  assert.match(segItemSrc, /border-radius:\s*6px;\s*\}\s*<\/style>\s*$/);

  // 2c. Store real-data-only startup (no auto-demo fallback, no hardcoded demo traffic totals, live outbound traffic wired)
  assert.doesNotMatch(stateSrc, /else if \(!hasTauriBackend\(\)\) \{\s*this\.demoMode = true;/);
  assert.match(stateSrc, /demoTodayDownBytes = \$state\(0\);/);
  assert.match(stateSrc, /demoTodayUpBytes = \$state\(0\);/);
  assert.match(stateSrc, /refreshLiveOutboundTraffic\(\)/);
  assert.match(stateSrc, /trafficGateway\.page\(/);

  // 3. Detail & Requests routes wired cleanly without stripped 'source' param
  assert.match(detailViewSrc, /<MobileSubHeader title="流量详情" \/>/);
  assert.match(detailViewSrc, /flex flex-row items-center gap-3/);
  assert.match(detailViewSrc, /统计周期/);
  assert.match(detailViewSrc, /统计范围/);
  assert.match(detailViewSrc, /当前连接/);
  assert.match(detailViewSrc, /mobileNav\.open\('traffic-requests'/);
  assert.doesNotMatch(detailViewSrc, /source:/, 'must not pass stripped history param key "source"');
  assert.match(reqsViewSrc, /mobileNav\.open\('connection-detail', \{ flowId: conn\.flowId \}\)/);
  assert.match(shellSrc, /activeRoute\.page === 'traffic-detail'/);
  assert.match(shellSrc, /activeRoute\.page === 'traffic-requests'/);
  assert.match(navSrc, /'traffic-detail'/);
  assert.match(navSrc, /'traffic-requests'/);
  assert.match(historySyncSrc, /'traffic-detail'/);
  assert.match(historySyncSrc, /'traffic-requests'/);

  // 4. Pure traffic-stats.ts logic unit tests
  const trafficMod = await import('../src/lib/features/mobile-v2/traffic-stats.ts');

  // Period options: exact 4 items, no 本次
  assert.deepEqual(
    trafficMod.TRAFFIC_PERIOD_OPTIONS.map((o) => ({ id: o.id, label: o.label, subtitle: o.subtitle })),
    [
      { id: 'today', label: '今日', subtitle: '今日累计' },
      { id: 'month', label: '本月', subtitle: '本月累计' },
      { id: 'three_months', label: '近3个月', subtitle: '近3个月累计' },
      { id: 'custom', label: '自定义时间', subtitle: '自定义累计' },
    ],
  );

  // Honest period totals: only today uses today counters; month / 3-months / custom stay 0 (never impersonated)
  const todayTotals = trafficMod.resolvePeriodTrafficTotals('today', 12_400_000_000, 2_100_000_000);
  assert.equal(todayTotals.downloadBytes, 12_400_000_000);
  assert.equal(todayTotals.uploadBytes, 2_100_000_000);
  assert.equal(todayTotals.subtitle, '今日累计');
  for (const [period, expectedSub] of [
    ['month', '本月累计'],
    ['three_months', '近3个月累计'],
    ['custom', '自定义累计'],
  ]) {
    const emptyTotals = trafficMod.resolvePeriodTrafficTotals(period, 12_400_000_000, 2_100_000_000);
    assert.equal(emptyTotals.downloadBytes, 0, `${period} must not substitute today download bytes`);
    assert.equal(emptyTotals.uploadBytes, 0, `${period} must not substitute today upload bytes`);
    assert.equal(emptyTotals.hasPeriodData, false);
    assert.equal(emptyTotals.subtitle, expectedSub);
  }

  // Custom date normalization & validation
  assert.equal(trafficMod.normalizeCustomDateInput('2026'), '2026');
  assert.equal(trafficMod.normalizeCustomDateInput('2026-'), '2026-');
  assert.equal(trafficMod.normalizeCustomDateInput('20261209'), '2026-12-09');
  assert.equal(trafficMod.normalizeCustomDateInput('2026/12/09'), '2026-12-09');
  assert.equal(trafficMod.isValidCustomDate('2026-12-09'), true);
  assert.equal(trafficMod.isValidCustomDate('2026-02-30'), false);

  // Node traffic distribution: today computes 1-decimal share & descending order; other periods strictly empty
  const sampleNodes = [
    { id: 'hk1', tag: '🇭🇰 香港 01', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 80, alive: true, groups: ['自动选择'], sessionUploadBytes: 100, sessionDownloadBytes: 200, todayUploadBytes: 910_000_000, todayDownloadBytes: 5_800_000_000, latencyHistory: [] },
    { id: 'jp2', tag: '日本 02', protocol: 'Trojan', transport: 'TCP', security: 'TLS', delayMs: 104, alive: true, groups: ['流媒体'], sessionUploadBytes: 50, sessionDownloadBytes: 100, todayUploadBytes: 480_000_000, todayDownloadBytes: 2_920_000_000, latencyHistory: [] },
    { id: 'idle', tag: '美国 02', protocol: 'VLESS', transport: 'TCP', security: 'TLS', delayMs: 180, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [] },
  ];
  const nodeToday = trafficMod.buildNodeTrafficDistribution(sampleNodes, 'today', 'letter');
  assert.equal(nodeToday.length, 2);
  assert.equal(nodeToday[0].displayName, '香港 01');
  assert.equal(nodeToday[0].totalBytes, 6_710_000_000);
  assert.equal(nodeToday[0].shareLabel, '66.4%');
  assert.equal(nodeToday[1].displayName, '日本 02');
  assert.equal(nodeToday[1].shareLabel, '33.6%');
  assert.deepEqual(trafficMod.buildNodeTrafficDistribution(sampleNodes, 'month', 'letter'), []);
  assert.deepEqual(trafficMod.buildNodeTrafficDistribution(sampleNodes, 'three_months', 'letter'), []);
  assert.deepEqual(trafficMod.buildNodeTrafficDistribution(sampleNodes, 'custom', 'letter'), []);

  // Active connections fixture including relay-hop (香港 01 relays GPT -> 新加坡 静态出口 AND directly exits YouTube/Telegram)
  const ts1 = new Date(2026, 11, 9, 23, 24, 12).getTime();
  const ts2 = new Date(2026, 11, 9, 23, 24, 7).getTime();
  const sampleConns = [
    { flowId: 'c-yt-hk2', host: 'quic.googlevideo.com', port: 443, protocol: 'UDP', processName: 'YouTube', matchedRule: '后缀 youtube.com', outboundNode: '香港 02', outboundGroup: '流媒体', isDirect: false, durationSec: 65, downloadBytes: 12_400_000, uploadBytes: 410_000, startedAtUnixMs: ts2 },
    { flowId: 'c-yt-hk1', host: 'youtube.com', port: 443, protocol: 'TCP', processName: 'YouTube', matchedRule: '后缀 youtube.com', outboundNode: '香港 01', outboundGroup: '流媒体', isDirect: false, durationSec: 42, downloadBytes: 8_200_000, uploadBytes: 312_000, startedAtUnixMs: ts1 },
    { flowId: 'c-tg-hk1', host: 'web.telegram.org', port: 443, protocol: 'TCP', processName: 'Telegram', matchedRule: '后缀 telegram.org', outboundNode: '香港 01', outboundGroup: '自动选择', isDirect: false, durationSec: 120, downloadBytes: 6_100_000, uploadBytes: 420_000 },
    { flowId: 'c-gpt-relay', host: 'chat.openai.com', port: 443, protocol: 'TCP', processName: 'Chrome', matchedRule: 'AI 服务', outboundNode: '新加坡 静态出口', outboundGroup: '自动选择', isDirect: false, durationSec: 30, downloadBytes: 3_000_000, uploadBytes: 200_000, relayChain: ['香港 01', '新加坡 静态出口'], startedAtUnixMs: ts1 },
    { flowId: 'c-no-proc', host: 'cdn.jsdelivr.net', port: 443, protocol: 'TCP', matchedRule: '其余连接', outboundNode: '日本 02', outboundGroup: '自动选择', isDirect: false, durationSec: 27, downloadBytes: 2_100_000, uploadBytes: 64_000, startedAtUnixMs: ts2 },
    { flowId: 'c-direct', host: 'www.baidu.com', port: 443, protocol: 'TCP', matchedRule: '后缀 baidu.com', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 8, downloadBytes: 180_000, uploadBytes: 14_000 },
  ];

  // App distribution: real process names preserved, unrecognized processName falls back to real host without fabrication, empty for non-today periods
  const appToday = trafficMod.buildAppTrafficDistribution(sampleConns, 'today');
  assert.equal(appToday[0].label, 'YouTube');
  assert.equal(appToday[0].totalBytes, 21_322_000);
  const jsdelivr = appToday.find((a) => a.appKey === 'host:jsdelivr.net');
  assert.ok(jsdelivr);
  assert.equal(jsdelivr.label, 'cdn.jsdelivr.net', 'must not fabricate an app name when processName is absent');
  assert.equal(jsdelivr.iconId, null);
  assert.deepEqual(trafficMod.buildAppTrafficDistribution(sampleConns, 'month'), []);
  assert.deepEqual(trafficMod.buildAppTrafficDistribution(sampleConns, 'three_months'), []);
  assert.deepEqual(trafficMod.buildAppTrafficDistribution(sampleConns, 'custom'), []);

  // Rule distribution: grouped by outbound group (流媒体, 自动选择, 直连), empty for non-today periods
  const ruleToday = trafficMod.buildRuleTrafficDistribution(sampleConns, 'today');
  assert.deepEqual(ruleToday.map((r) => r.label), ['流媒体', '自动选择', '直连']);
  assert.equal(ruleToday[0].totalBytes, 21_322_000);
  assert.deepEqual(trafficMod.buildRuleTrafficDistribution(sampleConns, 'month'), []);
  assert.deepEqual(trafficMod.buildRuleTrafficDistribution(sampleConns, 'three_months'), []);
  assert.deepEqual(trafficMod.buildRuleTrafficDistribution(sampleConns, 'custom'), []);

  // Node detail breakdown (香港 01): includes direct-exit YouTube & Telegram AND relay-hop Chrome (GPT), excludes 香港 02 / 日本 02 / 直连
  const hk1Apps = trafficMod.buildNodeAppBreakdown(sampleConns, 'node:香港 01');
  assert.deepEqual(hk1Apps.map((a) => a.label), ['YouTube', 'Telegram', 'Chrome']);
  assert.equal(hk1Apps[0].count, 1, 'YouTube under 香港 01 must exclude its 香港 02 flow');
  assert.equal(hk1Apps[0].totalBytes, 8_512_000);
  assert.equal(hk1Apps[0].latestStartedAtUnixMs, ts1);
  assert.equal(hk1Apps[1].latestStartedAtUnixMs, null, 'missing activity time must remain null');
  assert.equal(hk1Apps[2].totalBytes, 3_200_000, 'relay-hop Chrome flow passing through 香港 01 must be counted');

  // Node -> App requests isolation: YouTube via 香港 01 returns strictly c-yt-hk1; Chrome via 香港 01 returns relay flow c-gpt-relay
  const ytViaHk1 = trafficMod.filterTrafficRequests(sampleConns, { mode: 'node-app', nodeKey: 'node:香港 01', appKey: 'proc:youtube' });
  assert.deepEqual(ytViaHk1.map((c) => c.flowId), ['c-yt-hk1']);
  const chromeViaHk1 = trafficMod.filterTrafficRequests(sampleConns, { mode: 'node-app', nodeKey: 'node:香港 01', appKey: 'proc:chrome' });
  assert.deepEqual(chromeViaHk1.map((c) => c.flowId), ['c-gpt-relay']);

  // App detail breakdown (YouTube): strictly YouTube's own requests grouped by node (香港 02 > 香港 01)
  const ytNodes = trafficMod.buildAppNodeBreakdown(sampleConns, 'proc:youtube', 'letter');
  assert.deepEqual(ytNodes.map((n) => n.displayName), ['香港 02', '香港 01']);
  assert.equal(ytNodes[0].shareLabel, '60.1%');
  assert.equal(ytNodes[1].shareLabel, '39.9%');
  const ytViaHk2 = trafficMod.filterTrafficRequests(sampleConns, { mode: 'app-node', appKey: 'proc:youtube', nodeKey: 'node:香港 02' });
  assert.deepEqual(ytViaHk2.map((c) => c.flowId), ['c-yt-hk2']);

  // Rule detail breakdown (流媒体): strictly 流媒体's requests grouped by node; drill-down into 香港 02 returns strictly c-yt-hk2
  const mediaNodes = trafficMod.buildRuleNodeBreakdown(sampleConns, 'rule-group:流媒体', 'letter');
  assert.deepEqual(mediaNodes.map((n) => n.displayName), ['香港 02', '香港 01']);
  const mediaViaHk2 = trafficMod.filterTrafficRequests(sampleConns, { mode: 'rule-node', ruleKey: 'rule-group:流媒体', nodeKey: 'node:香港 02' });
  assert.deepEqual(mediaViaHk2.map((c) => c.flowId), ['c-yt-hk2']);

  // Rule detail breakdown (自动选择) includes relay hop 香港 01 AND landing 新加坡 静态出口 without double-counting c-gpt-relay inside 香港 01
  const autoNodes = trafficMod.buildRuleNodeBreakdown(sampleConns, 'rule-group:自动选择', 'letter');
  const autoHk1 = autoNodes.find((n) => n.nodeKey === 'node:香港 01');
  assert.ok(autoHk1);
  assert.equal(autoHk1.count, 2, '自动选择 via 香港 01 includes c-tg-hk1 (exit) + c-gpt-relay (relay)');
  const autoViaHk1 = trafficMod.filterTrafficRequests(sampleConns, { mode: 'rule-node', ruleKey: 'rule-group:自动选择', nodeKey: 'node:香港 01' });
  assert.deepEqual(autoViaHk1.map((c) => c.flowId), ['c-tg-hk1', 'c-gpt-relay']);

  // Live outbound traffic extraction from gui_traffic_page (strictly single flow plane, ignores other scopes/planes/null counters)
  const extractedOutbounds = trafficMod.extractOutboundTrafficTotals([
    {
      scope: { kind: 'global' },
      core_instance_id: 'c1',
      config_revision: '1',
      generation: null,
      stats_epoch: 'e1',
      epoch_started_at_unix_ms: '1000',
      capture_started_at_unix_ms: '1000',
      sampled_at_monotonic_ns: '2000',
      sampled_at_unix_ms: '2000',
      planes: [{ plane: 'flow', accounting_basis: 'global', source_roles: [], available_metrics: ['bytes_down', 'bytes_up'], resettable_metrics: [], counters: { bytes_down: '9999', bytes_up: '1111' } }],
      activity: {},
      reset_policy: 'none',
    },
    {
      scope: { kind: 'outbound', tag: '香港 01' },
      core_instance_id: 'c1',
      config_revision: '1',
      generation: null,
      stats_epoch: 'e1',
      epoch_started_at_unix_ms: '1000',
      capture_started_at_unix_ms: '1000',
      sampled_at_monotonic_ns: '2000',
      sampled_at_unix_ms: '2000',
      planes: [
        { plane: 'flow', accounting_basis: 'outbound', source_roles: ['outbound'], available_metrics: ['rx_bytes', 'tx_bytes'], resettable_metrics: [], counters: { rx_bytes: '5800000000', tx_bytes: '910000000' } },
        { plane: 'outer', accounting_basis: 'carrier', source_roles: ['outbound'], available_metrics: ['rx_bytes', 'tx_bytes'], resettable_metrics: [], counters: { rx_bytes: '999999', tx_bytes: '888888' } },
      ],
      activity: {},
      reset_policy: 'none',
    },
    {
      scope: { kind: 'outbound', tag: '日本 02' },
      core_instance_id: 'c1',
      config_revision: '1',
      generation: null,
      stats_epoch: 'e1',
      epoch_started_at_unix_ms: '1000',
      capture_started_at_unix_ms: '1000',
      sampled_at_monotonic_ns: '2000',
      sampled_at_unix_ms: '2000',
      planes: [
        { plane: 'flow', accounting_basis: 'outbound', source_roles: ['outbound'], available_metrics: ['bytes_down', 'bytes_up'], resettable_metrics: [], counters: { bytes_down: '2920000000', bytes_up: null } },
      ],
      activity: {},
      reset_policy: 'none',
    },
    {
      scope: { kind: 'outbound', tag: '空闲节点' },
      core_instance_id: 'c1',
      config_revision: '1',
      generation: null,
      stats_epoch: 'e1',
      epoch_started_at_unix_ms: '1000',
      capture_started_at_unix_ms: '1000',
      sampled_at_monotonic_ns: '2000',
      sampled_at_unix_ms: '2000',
      planes: [
        { plane: 'flow', accounting_basis: 'outbound', source_roles: ['outbound'], available_metrics: ['rx_bytes', 'tx_bytes'], resettable_metrics: [], counters: { rx_bytes: '0', tx_bytes: '0' } },
      ],
      activity: {},
      reset_policy: 'none',
    },
  ]);
  assert.deepEqual(extractedOutbounds, {
    '香港 01': { downloadBytes: 5_800_000_000, uploadBytes: 910_000_000 },
    '日本 02': { downloadBytes: 2_920_000_000, uploadBytes: 0 },
  });
});

test('mobile-v2 node probe uses outbound kind, filters invalid tags, and reports terminal/failure states honestly', () => {
  const dnsConfigHelpers = loadPureDnsConfigHelpers();
  const coreErrorHelpers = loadPureCoreErrorHelpers();
  const helpers = loadPureHelpersFromState(dnsConfigHelpers, coreErrorHelpers);

  // 1. startNodeProbe must dispatch kind: 'outbound' (never 'manual_policy' for node lists)
  assert.match(stateSrc, /startProbeJob\(\{\s*kind:\s*'outbound',\s*targetTags:\s*members\s*\}\)/);
  assert.doesNotMatch(stateSrc, /startProbeJob\(\{\s*kind:\s*'manual_policy'/);

  // 2. Target resolution recursively expands nested sub-policy groups (cycle-safe), deduplicates, and filters built-in non-proxy tags
  const groups = [
    { name: 'Proxy', kind: 'SELECTOR', selected: 'HK-01', lastProbeAtMs: 0, members: ['Auto', 'direct', 'block', 'reject', 'HK-01', 'JP-01', 'HK-01', ''] },
    { name: 'Auto', kind: 'URLTEST', selected: 'HK-01', lastProbeAtMs: 0, members: ['HK-01', 'JP-01'] },
    { name: 'NestedOnly', kind: 'SELECTOR', selected: 'SubA', lastProbeAtMs: 0, members: ['SubA', 'SubB', 'direct'] },
    { name: 'SubA', kind: 'URLTEST', selected: 'HK-01', lastProbeAtMs: 0, members: ['HK-01', 'SubB'] },
    { name: 'SubB', kind: 'FALLBACK', selected: 'SG-01', lastProbeAtMs: 0, members: ['SG-01', 'SubA'] },
  ];
  const nodes = [
    { id: 'HK-01', tag: 'HK-01', protocol: 'vless', transport: 'TCP', security: 'TLS', delayMs: null, alive: true, groups: ['Proxy', 'Auto', 'SubA'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [] },
    { id: 'JP-01', tag: 'JP-01', protocol: 'trojan', transport: 'TCP', security: 'TLS', delayMs: null, alive: true, groups: ['Proxy', 'Auto'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [] },
    { id: 'SG-01', tag: 'SG-01', protocol: 'ss', transport: 'TCP', security: 'none', delayMs: null, alive: true, groups: ['SubB'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [] },
  ];
  assert.deepEqual(
    helpers.resolveNodeProbeTargets({ groupName: 'Proxy', groups, nodes }),
    ['HK-01', 'JP-01'],
  );
  assert.deepEqual(
    helpers.resolveNodeProbeTargets({ groupName: 'NestedOnly', groups, nodes }),
    ['HK-01', 'SG-01'],
    'nested subgroup-only policy group must recursively collect unique leaf outbounds without infinite loops',
  );
  assert.deepEqual(
    helpers.resolveNodeProbeTargets({ targetTags: ['block', 'HK-01', 'HK-01', 'direct'], groups, nodes }),
    ['HK-01'],
  );

  // 3. Banner state must NEVER claim "已中止测速" when all nodes finished with state === 'failed'
  assert.deepEqual(
    helpers.resolveNodeProbeBannerState({
      running: false,
      aborted: false,
      terminalState: 'failed',
      done: 5,
      total: 5,
    }),
    { isAborted: false, title: '测速完成 · 全部超时' },
  );
  assert.deepEqual(
    helpers.resolveNodeProbeBannerState({
      running: false,
      aborted: false,
      terminalState: 'timed_out',
      done: 2,
      total: 5,
    }),
    { isAborted: false, title: '测速超时' },
  );
  assert.deepEqual(
    helpers.resolveNodeProbeBannerState({
      running: false,
      aborted: true,
      terminalState: 'aborted',
      done: 2,
      total: 5,
    }),
    { isAborted: true, title: '已中止测速' },
  );
  assert.deepEqual(
    helpers.resolveNodeProbeBannerState(
      { running: false, aborted: false, terminalState: 'completed', done: 5, total: 5 },
      false,
    ),
    { isAborted: false, title: '测速完成' },
  );

  // 4. Failure reason classification & formatting distinguishes timeout vs unreachable vs failed
  const helpersSrc = readFileSync('src/lib/features/mobile-v2/helpers.ts', 'utf8');
  const clsStart = helpersSrc.indexOf('export type LatencyTone =');
  const clsEnd = helpersSrc.indexOf('export interface SplitRate {');
  const clsJs = stripTypeScriptTypes(
    helpersSrc.slice(clsStart, clsEnd).replace(/\bexport\s+(?=(?:type|function)\b)/g, ''),
    { mode: 'strip' },
  );
  const { classifyProbeFailure, formatLatencyText, latencyTone } = new Function(
    `${clsJs}\nreturn { classifyProbeFailure, formatLatencyText, latencyTone };`,
  )();
  assert.equal(classifyProbeFailure('节点延迟测速超时'), 'timeout');
  assert.equal(classifyProbeFailure('urltest probe timed out'), 'timeout');
  assert.equal(classifyProbeFailure('tls handshake failed'), 'unreachable');
  assert.equal(classifyProbeFailure('api_error:NotFound'), 'failed');
  // Runtime-stopped / disconnected errors must NEVER impersonate network unreachability ('unreachable')
  for (const stoppedMsg of [
    'mobile runtime is not running',
    'not_running',
    'core_not_running',
    'connection_closed',
    '内核未启动',
    '代理未运行',
    '请先开启代理连接后再测速',
  ]) {
    const kind = classifyProbeFailure(stoppedMsg);
    assert.notEqual(kind, 'unreachable', `expected ${stoppedMsg} not to classify as unreachable`);
    assert.equal(kind, 'failed');
  }
  assert.equal(formatLatencyText(-1, false, 'timeout'), '超时');
  assert.equal(formatLatencyText(-1, false, 'unreachable'), '超时');
  assert.equal(formatLatencyText(-1, false, 'failed'), '失败');
  assert.equal(formatLatencyText(88, true, null), '88ms');
  for (const [ms, tone] of [[1, 'ok'], [453, 'ok'], [499, 'ok'], [500, 'mid'], [1000, 'mid'], [1001, 'slow'], [-1, 'bad'], [NaN, 'bad']]) {
    assert.equal(latencyTone(ms, true), tone, `${ms} ms`);
  }
  assert.equal(latencyTone(453, false), 'bad');

  // 5. Offline direct node probing must NOT block, standalone NodeProbeView is removed, and in-place probe UX + 3-state button + Kubai progress toast are wired
  const startNodeProbeStart = stateSrc.indexOf('startNodeProbe(groupName?: string, targetTags?: string[])');
  const startNodeProbeEnd = stateSrc.indexOf('stopNodeProbe(notify = true, aborted?: boolean)', startNodeProbeStart);
  assert.ok(startNodeProbeStart > 0 && startNodeProbeEnd > startNodeProbeStart);
  const startNodeProbeBody = stateSrc.slice(startNodeProbeStart, startNodeProbeEnd);
  assert.doesNotMatch(startNodeProbeBody, /if\s*\(\s*!this\.demoMode\s*&&\s*!this\.isConnected\s*\)/);
  assert.doesNotMatch(startNodeProbeBody, /requiresConnection:\s*true/);
  assert.doesNotMatch(startNodeProbeBody, /请先开启代理连接后再测速/);
  assert.match(startNodeProbeBody, /beginProgressToast\(/);
  assert.match(stateSrc, /completeProgressToast\(/);
  assert.match(stateSrc, /isNodeProbing\(tag: string\)/);
  assert.match(stateSrc, /isGroupProbing\(groupName: string\)/);

  assert.equal(
    existsSync('src/lib/components/mobile-v2/nodes/NodeProbeView.svelte'),
    false,
    'standalone NodeProbeView.svelte must be deleted',
  );
  const navSrc = readFileSync('src/lib/features/mobile-v2/navigation.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const nodesViewSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  const groupDetailSrc = readFileSync('src/lib/components/mobile-v2/nodes/GroupDetailView.svelte', 'utf8');
  assert.doesNotMatch(navSrc, /'node-probe'/);
  assert.doesNotMatch(shellSrc, /NodeProbeView|'node-probe'/);
  assert.doesNotMatch(nodesViewSrc, /'node-probe'/);
  assert.doesNotMatch(groupDetailSrc, /'node-probe'/);

  // NodesView: group header right icon opens group-detail with ChevronRight (not Zap), top-right Zap probes in place
  assert.match(nodesViewSrc, /aria-label=\{`查看分组详情 \$\{group\.name\}`\}/);
  assert.match(nodesViewSrc, /mobileNav\.open\('group-detail', \{ group: group\.name \}\)/);
  assert.match(nodesViewSrc, /mobileApp\.isNodeProbing\(/);
  assert.match(nodesViewSrc, /mobileApp\.isGroupProbing\(/);

  // GroupDetailView: 3-state probe button (测速 -> 测速中 -> 重测), recursive selected node, subgroup probing & latency
  assert.match(groupDetailSrc, /data-group-probe-state=\{isProbingGroup \? 'probing' : hasProbeRecord \? 'reprobe' : 'idle'\}/);
  assert.match(groupDetailSrc, /<span>测速中<\/span>/);
  assert.match(groupDetailSrc, /<span>重测<\/span>/);
  assert.match(groupDetailSrc, /<span>测速<\/span>/);
  assert.match(groupDetailSrc, /resolveGroupSelectedNode\(/);
  assert.match(groupDetailSrc, /mobileApp\.isGroupProbing\(member\.subGroup\.name\)/);
  assert.match(groupDetailSrc, /formatLatencyText\(member\.node\.delayMs,\s*member\.node\.alive,\s*member\.node\.probeErrorKind\)/);

  // GroupDetailView: in-page member search (entry icon, query filter, clear/exit, empty state, total count kept)
  assert.match(groupDetailSrc, /aria-label="搜索成员"/);
  assert.match(groupDetailSrc, /aria-label="清空搜索"/);
  // Compact inline search lives in the member card header row: an icon when closed, a small pill when open.
  // No separate full-width search row and no 取消 button.
  assert.match(groupDetailSrc, /data-group-member-search="closed"/);
  assert.match(groupDetailSrc, /data-group-member-search="open"/);
  assert.match(groupDetailSrc, /rounded-full border-0 bg-m-fill/);
  assert.match(groupDetailSrc, /onblur=\{handleSearchBlur\}/);
  assert.doesNotMatch(groupDetailSrc, /取消/);
  assert.match(groupDetailSrc, /#each filteredMembers as member \(member\.tag\)/);
  assert.match(groupDetailSrc, /没有匹配的节点/);
  assert.match(groupDetailSrc, /const filteredMembers = \$derived\.by\(\(\): DetailMember\[\]/);
  // unit-agnostic: "个成员" (this branch) and "个节点" (feat/mobile-group-count) are both acceptable
  assert.match(groupDetailSrc, /\{memberItems\.length\} 个(成员|节点)/);
});

test('mobile-v2 Android 10+ system proxy capability and toggle outcome are authoritative', () => {
  const dnsConfigHelpers = loadPureDnsConfigHelpers();
  const coreErrorHelpers = loadPureCoreErrorHelpers();
  const helpers = loadPureHelpersFromState(dnsConfigHelpers, coreErrorHelpers);

  // Android 10+ (API 29+) reports systemProxySupported=true from native platform snapshot
  assert.equal(
    helpers.resolveMobileSystemProxySupported({ mobile: true, systemProxySupported: true }, false),
    true,
  );
  // Android < 10 (API < 29) reports systemProxySupported=false
  assert.equal(
    helpers.resolveMobileSystemProxySupported({ mobile: true, systemProxySupported: false }, false),
    false,
  );
  // Desktop reports systemProxySupported=true
  assert.equal(
    helpers.resolveMobileSystemProxySupported({ mobile: false, systemProxySupported: true }, false),
    true,
  );
  // Legacy fallback without explicit field
  assert.equal(
    helpers.resolveMobileSystemProxySupported({ mobile: true }, false),
    false,
  );

  // Confirmed Android enable/disable outcomes
  assert.deepEqual(
    helpers.resolveAndroidSystemProxyToggleOutcome({
      desiredEnabled: true,
      receipt: { enabled: true, host: '127.0.0.1', port: 7890 },
      refreshedEnabled: true,
      refreshError: null,
    }),
    { confirmed: true, message: '系统代理已开启', tone: 'info' },
  );
  assert.deepEqual(
    helpers.resolveAndroidSystemProxyToggleOutcome({
      desiredEnabled: false,
      receipt: { enabled: false, host: '', port: 0 },
      refreshedEnabled: false,
      refreshError: null,
    }),
    { confirmed: true, message: '系统代理已关闭', tone: 'off' },
  );
  // Fail-closed when refreshed state disagrees with desired state
  assert.equal(
    helpers.resolveAndroidSystemProxyToggleOutcome({
      desiredEnabled: true,
      receipt: { enabled: true, host: '127.0.0.1', port: 7890 },
      refreshedEnabled: false,
      refreshError: null,
    }).confirmed,
    false,
  );

  assert.doesNotMatch(stateSrc, /get systemProxySupported\(\): boolean \{\s*if \(this\.demoMode\) return true;\s*return !this\.platform\?\.mobile;/);
  assert.match(stateSrc, /resolveMobileSystemProxySupported\(this\.platform, this\.demoMode\)/);
  assert.match(stateSrc, /enableSystemProxyCommand\(\)/);
  assert.match(stateSrc, /disableSystemProxyCommand\(\)/);
});

test('Disconnect error mapping hides raw internal codes and never reconnects on retry', () => {
  const dnsConfigHelpers = loadPureDnsConfigHelpers();
  const coreErrorHelpers = loadPureCoreErrorHelpers();
  const helpers = loadPureHelpersFromState(dnsConfigHelpers, coreErrorHelpers);
  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');

  // 1. Raw snake_case internal codes must map to friendly Chinese copy
  const stopMsg = helpers.formatMobileErrorMessage('runtime_stop_failed', '断开 VPN 失败，请重试');
  assert.equal(stopMsg, '停止代理内核时出现异常，请确认当前连接状态');
  assert.doesNotMatch(stopMsg, /runtime_stop_failed/);

  const objStopMsg = helpers.formatMobileErrorMessage(
    { code: 'result_unknown', message: 'runtime_stop_failed' },
    '断开 VPN 失败，请重试',
  );
  assert.equal(objStopMsg, '停止代理内核时出现异常，请确认当前连接状态');

  const prefixedStopMsg = helpers.formatMobileErrorMessage(
    'Android VPN stop failed: runtime_tun_stop_failed',
    '断开 VPN 失败，请重试',
  );
  assert.equal(prefixedStopMsg, '关闭 TUN 通道时出现异常，请确认当前连接状态');

  const unknownCodeMsg = helpers.formatMobileErrorMessage(
    'unmapped_internal_fault_code',
    '断开 VPN 失败，请重试',
  );
  assert.equal(unknownCodeMsg, '断开 VPN 失败，请重试');

  // 1b. W2 jargon stripping also runs through unified formatMobileErrorMessage
  const subValidationMsg = helpers.formatMobileErrorMessage(
    '配置组合后的 Zero 内核原生校验未通过：字段无效，已保留旧确认材料',
    '导入订阅失败',
  );
  assert.equal(subValidationMsg, '配置内容校验未通过：字段无效，未应用新配置');
  assert.doesNotMatch(subValidationMsg, /旧确认材料|Zero 内核原生校验/);

  const subParseLegacyMsg = helpers.formatMobileErrorMessage(
    '订阅正文无法按所选格式解析或验证，已保留旧材料',
    '导入订阅失败',
  );
  assert.equal(subParseLegacyMsg, '订阅正文无法按所选格式解析或验证，未应用新配置');
  assert.doesNotMatch(subParseLegacyMsg, /旧材料/);

  // 1c. Bug A sheet flicker / jitter guards
  const appCssForSheet = readFileSync('src/app.css', 'utf8');
  const sheetContentForSheet = readFileSync('src/lib/components/ui/sheet/sheet-content.svelte', 'utf8');
  const addSheetForRaf = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  assert.match(
    appCssForSheet,
    /@media\s*\(prefers-reduced-motion:\s*reduce\)[\s\S]*?\[data-slot="sheet-content"\][\s\S]*?animation:\s*none\s*!important;/,
  );
  assert.match(sheetContentForSheet, /onOpenAutoFocus=\{handleOpenAutoFocus\}/);
  assert.match(sheetContentForSheet, /ref\?\.focus\(\{\s*preventScroll:\s*true\s*\}\)/);
  assert.match(sheetContentForSheet, /motion-safe:will-change-transform/);
  assert.match(addSheetForRaf, /requestAnimationFrame\(/);
  assert.match(addSheetForRaf, /cancelAnimationFrame\(/);
  assert.match(addSheetForRaf, /overflow > 2 && remaining > 2/);

  // 2. If authoritative refresh already confirms disconnected, do not show ErrorSheet
  assert.deepEqual(
    helpers.resolveDisconnectFailureDisposition({
      isConnected: false,
      isConnecting: false,
      errorMessage: stopMsg,
    }),
    {
      treatAsDisconnected: true,
      toastMessage: '代理连接已断开',
      openErrorSheet: false,
      message: '',
    },
  );

  // 3. If still connected or connecting, open ErrorSheet with friendly Chinese message
  assert.deepEqual(
    helpers.resolveDisconnectFailureDisposition({
      isConnected: true,
      isConnecting: false,
      errorMessage: stopMsg,
    }),
    {
      treatAsDisconnected: false,
      toastMessage: null,
      openErrorSheet: true,
      message: stopMsg,
    },
  );

  // 4. Disconnect ErrorSheet retry MUST invoke retryDisconnect(), NEVER togglePower()
  const disconnectSheetBlocks = stateSrc.match(/title:\s*'断开失败'[\s\S]{0,220}onRetry:[^\n]+/g) ?? [];
  assert.ok(disconnectSheetBlocks.length >= 2, 'disconnect error sheets must exist');
  for (const block of disconnectSheetBlocks) {
    assert.match(block, /onRetry:\s*\(\)\s*=>\s*this\.retryDisconnect\(\)/);
    assert.doesNotMatch(block, /this\.togglePower\(\)/);
  }
});

test('Remote subscription auto-activation, inactive profile self-healing, Kubai progress ring, and spin refresh buttons', () => {
  const dnsConfigHelpers = loadPureDnsConfigHelpers();
  const coreErrorHelpers = loadPureCoreErrorHelpers();
  const helpers = loadPureHelpersFromState(dnsConfigHelpers, coreErrorHelpers);
  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const appCss = readFileSync('src/app.css', 'utf8');
  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const nodesSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  const detailSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');
  const addSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const importLinkSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');

  // 1. Task 1: Auto-activate newly imported remote subscription
  assert.equal(
    helpers.shouldAutoActivateImportedSubscription({
      targetProxyConfigId: 'cfg-new',
      profiles: [],
      isConnected: false,
    }),
    true,
  );
  assert.equal(
    helpers.shouldAutoActivateImportedSubscription({
      targetProxyConfigId: 'cfg-new',
      profiles: [{ active: false }],
      isConnected: true,
    }),
    true,
    'must activate when no profile is active even if connected flag is true',
  );
  assert.equal(
    helpers.shouldAutoActivateImportedSubscription({
      targetProxyConfigId: 'cfg-new',
      profiles: [{ active: true }],
      isConnected: false,
    }),
    true,
    'must activate newly imported subscription when disconnected',
  );
  assert.equal(
    helpers.shouldAutoActivateImportedSubscription({
      targetProxyConfigId: 'cfg-new',
      profiles: [{ active: true }],
      isConnected: true,
    }),
    false,
    'must not preempt an already active connected profile',
  );
  assert.equal(
    helpers.shouldAutoActivateImportedSubscription({
      targetProxyConfigId: '   ',
      profiles: [],
      isConnected: false,
    }),
    false,
  );

  // 1b. Task 1: Self-healing fallback when saved profiles exist with active: false
  assert.equal(
    helpers.resolveFallbackActivatableProfileId([{ id: 'cfg-1', active: false }]),
    'cfg-1',
  );
  assert.equal(
    helpers.resolveFallbackActivatableProfileId([
      { id: 'cfg-1', active: false },
      { id: 'cfg-2', active: true },
    ]),
    null,
  );
  assert.equal(helpers.resolveFallbackActivatableProfileId([]), null);

  assert.match(stateSrc, /const synced = await syncSubscription\(sub\.id\);/);
  assert.match(stateSrc, /shouldAutoActivateImportedSubscription\(/);
  assert.match(stateSrc, /await setActiveProxyConfig\(targetId\);/);
  assert.match(stateSrc, /async setProxyMode\(mode: ProxyMode\)[\s\S]{0,600}await this\.ensureActiveProfile\(\)/);
  assert.match(stateSrc, /async setSystemProxyEnabled\(enabled: boolean\)[\s\S]{0,900}await this\.ensureActiveProfile\(\)/);
  assert.match(stateSrc, /async setTunEnabled\(enabled: boolean\)[\s\S]{0,800}await this\.ensureActiveProfile\(\)/);
  const togglePowerSlice = stateSrc.slice(
    stateSrc.indexOf('async togglePower(): Promise<boolean>'),
    stateSrc.indexOf('async setProxyMode(mode: ProxyMode)'),
  );
  assert.match(togglePowerSlice, /await this\.ensureActiveProfile\(\)/);

  // 2. Task 2: Real stage progress labels + Kubai circular ring -> checkmark in-place morph
  assert.equal(helpers.SUBSCRIPTION_SYNC_PROGRESS_EVENT, 'subscription:sync-progress');
  assert.equal(
    helpers.formatSubscriptionSyncStageLabel({ stage: 'fetching_config' }, 'import'),
    '正在加载配置文件…',
  );
  assert.equal(
    helpers.formatSubscriptionSyncStageLabel({ stage: 'parsing_config' }, 'import'),
    '正在解析配置文件…',
  );
  assert.equal(
    helpers.formatSubscriptionSyncStageLabel(
      { stage: 'loading_rules', completed: 12, total: 37 },
      'import',
    ),
    '正在加载规则 12/37',
  );
  assert.equal(
    helpers.formatSubscriptionSyncStageLabel({ stage: 'loading_rules' }, 'import'),
    '正在加载规则…',
  );
  assert.equal(
    helpers.formatSubscriptionSyncStageLabel({ stage: 'applying_config' }, 'import'),
    '正在校验并保存配置…',
  );
  assert.equal(
    helpers.formatSubscriptionSyncStageLabel({ stage: 'completed' }, 'import'),
    '配置添加成功',
  );
  assert.equal(
    helpers.formatSubscriptionSyncStageLabel({ stage: 'completed' }, 'update'),
    '订阅更新成功',
  );

  assert.match(shellSrc, /clearToast\(\{\s*preserveProgress:\s*true\s*\}\)/);
  assert.match(shellSrc, /z-\[1300\]/);
  assert.match(shellSrc, /data-kubai-progress-ring/);
  assert.match(shellSrc, /m-kubai-ring-arc/);
  assert.match(shellSrc, /m-kubai-check-badge/);
  assert.match(shellSrc, /m-kubai-check-draw/);
  assert.match(shellSrc, /m-kubai-sheen/);
  assert.match(addSheetSrc, /mobileApp\.activeImportStageLabel/);
  assert.match(importLinkSrc, /mobileApp\.activeImportStageLabel/);

  // 3. Task 3: .m-progress-spin preserved under reduced motion + active blue disabled refresh buttons
  assert.match(
    appCss,
    /@media\s*\(prefers-reduced-motion:\s*reduce\)[\s\S]*?\.m-progress-spin\s*\{[\s\S]*?animation-iteration-count:\s*infinite\s*!important;/,
  );
  assert.match(
    appCss,
    /@media\s*\(prefers-reduced-motion:\s*reduce\)[\s\S]*?\.m-kubai-check-draw\s*\{[\s\S]*?animation-duration:\s*380ms\s*!important;/,
  );
  assert.match(homeSrc, /data-home-profile-refresh=""/);
  assert.match(homeSrc, /isUpdatingActiveProfile[\s\S]*opacity-55/);
  assert.match(homeSrc, /disabled:bg-m-disabled-bg disabled:text-m-disabled-fg/);
  assert.match(nodesSrc, /m-progress-spin/);
  assert.match(nodesSrc, /disabled:bg-m-disabled-bg disabled:text-m-disabled-fg/);
  assert.match(detailSrc, /m-progress-spin/);
  assert.match(detailSrc, /disabled:bg-m-disabled-bg disabled:text-m-disabled-fg/);

  // 4. Progress toast zero-flicker: same-stage ticks keep messageSeq stable, monotonic %, reduced-motion text-swap disabled, stable pill width
  let seqId = 0;
  const nextId = () => ++seqId;
  let toast = helpers.resolveNextProgressToastState(
    null,
    nextId,
    'sub-sync',
    '正在加载配置文件…',
    null,
    'fetching_config',
  );
  assert.equal(toast.id, 1);
  assert.equal(toast.messageSeq, 1);
  assert.equal(toast.progressStage, 'fetching_config');
  assert.equal(toast.progressPercent, null);

  // Stage transition: fetching_config -> loading_rules increments messageSeq
  toast = helpers.resolveNextProgressToastState(
    toast,
    nextId,
    'sub-sync',
    '正在加载规则 1/43',
    22,
    'loading_rules',
  );
  assert.equal(toast.id, 1);
  assert.equal(toast.messageSeq, 2);
  assert.equal(toast.progressPercent, 22);

  // Counter ticks within the SAME stage MUST NOT bump messageSeq
  for (const [done, pct] of [
    [7, 35],
    [10, 42],
    [43, 88],
  ]) {
    toast = helpers.resolveNextProgressToastState(
      toast,
      nextId,
      'sub-sync',
      `正在加载规则 ${done}/43`,
      pct,
      'loading_rules',
    );
    assert.equal(toast.id, 1);
    assert.equal(toast.messageSeq, 2, `same-stage tick ${done}/43 must not remount text`);
    assert.equal(toast.progressPercent, pct);
  }

  // Monotonic progress guard: lower percent or null NEVER regresses determinate ring
  const regressed = helpers.resolveNextProgressToastState(
    toast,
    nextId,
    'sub-sync',
    '正在加载规则 43/43',
    40,
    'loading_rules',
  );
  assert.equal(regressed.progressPercent, 88);
  assert.equal(regressed.messageSeq, 2);
  const indeterminateRegression = helpers.resolveNextProgressToastState(
    toast,
    nextId,
    'sub-sync',
    '正在加载规则 43/43',
    null,
    'loading_rules',
  );
  assert.equal(indeterminateRegression.progressPercent, 88);
  assert.equal(indeterminateRegression.messageSeq, 2);

  // Next stage transition: loading_rules -> applying_config increments messageSeq
  const applying = helpers.resolveNextProgressToastState(
    toast,
    nextId,
    'sub-sync',
    '正在校验并保存配置…',
    95,
    'applying_config',
  );
  assert.equal(applying.messageSeq, 3);
  assert.equal(applying.progressPercent, 95);

  const finishedProbe = {
    ...applying, persistentKey: 'node-probe', tone: 'success',
    justCompleted: true, progressPercent: 100, progressStage: 'completed',
  };
  const nextProbe = helpers.resolveNextProgressToastState(
    finishedProbe, nextId, 'node-probe', '正在测速 0/116', 0, 'probing',
  );
  assert.notEqual(nextProbe.id, finishedProbe.id);
  assert.equal(nextProbe.justCompleted, false);
  assert.equal(nextProbe.progressPercent, 0);
  const tick = helpers.resolveNextProgressToastState(
    nextProbe, nextId, 'node-probe', '正在测速 90/116', 78, 'probing',
  );
  assert.equal(tick.id, nextProbe.id);
  assert.equal(tick.progressPercent, 78);

  assert.match(
    appCss,
    /@media\s*\(prefers-reduced-motion:\s*reduce\)[\s\S]*?\.m-kubai-text-swap\s*\{\s*animation:\s*none\s*!important;/,
  );
  assert.match(shellSrc, /min-w-\[216px\]\s+justify-start\s+rounded-full/);
  assert.doesNotMatch(shellSrc, /transition-\[width,max-width\]/);

  // 5. Node switching guards: automatic group classification + selectNodeInGroup error formatting & sync
  for (const autoKind of ['URLTEST', 'url_test', 'url-test', 'FALLBACK', 'fallback', 'LOADBALANCE', 'load_balance', 'load-balance']) {
    assert.equal(helpers.isAutomaticPolicyGroupKind(autoKind), true, `${autoKind} should be automatic`);
  }
  for (const manualKind of ['SELECTOR', 'selector', '', null, undefined]) {
    assert.equal(helpers.isAutomaticPolicyGroupKind(manualKind), false, `${String(manualKind)} should not be automatic`);
  }
  const selectNodeSlice = stateSrc.slice(
    stateSrc.indexOf('async selectNodeInGroup('),
    stateSrc.indexOf('async selectNodeInGroup(') + 1800,
  );
  assert.match(selectNodeSlice, /isAutomaticPolicyGroupKind\(group\.kind\)/);
  assert.match(selectNodeSlice, /自动策略组不支持手动切换节点/);
  assert.match(selectNodeSlice, /ensureActiveProfile\(\)/);
  assert.match(selectNodeSlice, /formatMobileErrorMessage\(err,\s*'切换节点失败，请检查内核状态'\)/);
  assert.match(selectNodeSlice, /Promise\.allSettled\(\[guiState\.refreshAll\(\),\s*this\.refreshAll\(\)\]\)/);
});

test('Real-device QA B-01/B-04/B-07: Clash YAML preview counts only top-level proxies (ignoring proxy-groups), clean subtitle, and zero unhandled promises', async () => {
  const qrScanner = await import('../src/lib/features/mobile-v2/qr-scanner.ts');

  // B-01: 6 proxies + 2 proxy-groups MUST report 6 个节点 (NOT 8 个节点!)
  const clashWithGroups = [
    'port: 7890',
    'proxies:',
    '  - name: HK-01',
    '    type: ss',
    '    server: 198.51.100.1',
    '    port: 443',
    '    alpn:',
    '      - h2',
    '      - http/1.1',
    '  - { name: JP-01, type: trojan, server: 198.51.100.2, port: 443 }',
    '  - type: vless',
    '    name: SG-01',
    '    server: 198.51.100.3',
    '    port: 443',
    '  - { name: US-01, type: vmess, server: 198.51.100.4, port: 443 }',
    '  - name: TW-01',
    '    type: hysteria2',
    '  - { name: UK-01, type: ss, server: 198.51.100.6, port: 443 }',
    'proxy-groups:',
    '  - name: Proxy',
    '    type: select',
    '    proxies:',
    '      - HK-01',
    '      - JP-01',
    '  - { name: Auto, type: url-test, proxies: [HK-01, JP-01] }',
    'rules:',
    '  - MATCH,Proxy',
  ].join('\n');
  const detectedStandard = qrScanner.detectMobileImportSourceFormat(clashWithGroups);
  assert.equal(detectedStandard?.valid, true);
  assert.equal(detectedStandard?.kind, 'yaml');
  assert.equal(detectedStandard?.label, 'Clash YAML · 6 个节点');

  // Flush-left sequence items under `proxies:` followed by `proxy-groups:`
  const clashFlushLeft = [
    'proxies:',
    '- name: Node-A',
    '  type: ss',
    '- { name: Node-B, type: trojan }',
    'proxy-groups:',
    '- name: SelectGroup',
    '  type: select',
  ].join('\n');
  assert.equal(
    qrScanner.detectMobileImportSourceFormat(clashFlushLeft)?.label,
    'Clash YAML · 2 个节点',
  );

  // Inline flow sequence on `proxies:` line + proxy-groups below
  const clashInlineFlow = [
    'proxies: [{ name: Flow-1, type: ss }, { name: Flow-2, type: vless }]',
    'proxy-groups:',
    '  - name: Group-1',
    '    type: select',
  ].join('\n');
  assert.equal(
    qrScanner.detectMobileImportSourceFormat(clashInlineFlow)?.label,
    'Clash YAML · 2 个节点',
  );

  // YAML with ONLY proxy-groups and no proxies must report 0 (generic Clash YAML 配置, never group count)
  const groupsOnly = [
    'proxy-groups:',
    '  - name: Proxy',
    '    type: select',
    '  - name: Auto',
    '    type: url-test',
  ].join('\n');
  assert.equal(
    qrScanner.detectMobileImportSourceFormat(groupsOnly)?.label,
    'Clash YAML 配置',
  );

  // B-04: shortened App Bypass subtitle avoids ellipsis at 480px
  const settingsView = readFileSync('src/lib/components/mobile-v2/settings/SettingsView.svelte', 'utf8');
  assert.match(settingsView, /设置全部、直连绕过或指定应用代理/);
  assert.doesNotMatch(settingsView, /设置全部、直连绕过或仅指定应用经过代理/);

  // B-07: QrScanSheet, ImportClipboardView, ImportQrView, ProfileAddSheet, and state.svelte.ts catch async rejections
  const qrSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/QrScanSheet.svelte', 'utf8');
  const clipViewSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportClipboardView.svelte', 'utf8');
  const qrViewSrc = readFileSync('src/lib/components/mobile-v2/profiles/ImportQrView.svelte', 'utf8');
  const addSheetSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  assert.match(qrSheetSrc, /\[qr-scan\] gallery decode error/);
  assert.match(qrSheetSrc, /\[qr-scan\] native bridge error/);
  assert.match(qrSheetSrc, /\[qr-scan\] permission recheck failed/);
  assert.match(clipViewSrc, /\[import-clipboard\] read failed/);
  assert.match(clipViewSrc, /\[import-clipboard\] import failed/);
  assert.match(qrViewSrc, /\[import-qr\] import failed/);
  assert.match(addSheetSrc, /\[profile-add\] clipboard read failed/);
  assert.doesNotMatch(stateSrc, /void guiState\.refreshAll\(\);/);
});

test('B-05 unexpected disconnect notice and B-03 disabled button WCAG AA contrast across all mobile themes', () => {
  const {
    UNEXPECTED_DISCONNECT_MESSAGE,
    evaluateUnexpectedDisconnectTransition,
  } = helpers;

  // B-05: 1. Normal connect transitions into confirmed connected state without warning
  const onConnect = evaluateUnexpectedDisconnectTransition({
    wasConfirmedConnected: false,
    isNowConnected: true,
    userInitiatedDisconnect: false,
    activeOpKind: null,
  });
  assert.equal(onConnect.unexpected, false);
  assert.equal(onConnect.nextConfirmedConnected, true);
  assert.equal(onConnect.nextUserInitiatedDisconnect, false);
  assert.equal(onConnect.message, null);

  // B-05: 2. Unexpected stop / OS process recycle while not user-initiated -> MUST alert loudly!
  const unexpectedDrop = evaluateUnexpectedDisconnectTransition({
    wasConfirmedConnected: true,
    isNowConnected: false,
    isNowConnecting: false,
    userInitiatedDisconnect: false,
    activeOpKind: null,
  });
  assert.equal(unexpectedDrop.unexpected, true);
  assert.equal(unexpectedDrop.nextConfirmedConnected, false);
  assert.equal(unexpectedDrop.message, UNEXPECTED_DISCONNECT_MESSAGE);
  assert.match(unexpectedDrop.message, /意外停止|系统后台回收/);

  // B-05: 3. Unexpected stop with backend error detail preserves detail
  const unexpectedWithDetail = evaluateUnexpectedDisconnectTransition({
    wasConfirmedConnected: true,
    isNowConnected: false,
    isNowConnecting: false,
    userInitiatedDisconnect: false,
    activeOpKind: null,
    backendError: 'core exited unexpectedly',
  });
  assert.equal(unexpectedWithDetail.unexpected, true);
  assert.match(unexpectedWithDetail.message, /core exited unexpectedly/);

  // B-05: 4. User-initiated disconnect (flag or activeOpKind === 'disconnect') MUST NOT emit unexpected alert
  const userStoppedByFlag = evaluateUnexpectedDisconnectTransition({
    wasConfirmedConnected: true,
    isNowConnected: false,
    userInitiatedDisconnect: true,
    activeOpKind: null,
  });
  assert.equal(userStoppedByFlag.unexpected, false);
  assert.equal(userStoppedByFlag.nextConfirmedConnected, false);
  assert.equal(userStoppedByFlag.nextUserInitiatedDisconnect, false);
  assert.equal(userStoppedByFlag.message, null);

  const userStoppedByOp = evaluateUnexpectedDisconnectTransition({
    wasConfirmedConnected: true,
    isNowConnected: false,
    userInitiatedDisconnect: false,
    activeOpKind: 'disconnect',
  });
  assert.equal(userStoppedByOp.unexpected, false);
  assert.equal(userStoppedByOp.message, null);

  // B-05: 5. Still connecting preserves prior confirmation flags without false alert
  const whileConnecting = evaluateUnexpectedDisconnectTransition({
    wasConfirmedConnected: false,
    isNowConnected: false,
    isNowConnecting: true,
    userInitiatedDisconnect: false,
    activeOpKind: 'connect',
  });
  assert.equal(whileConnecting.unexpected, false);
  assert.equal(whileConnecting.nextConfirmedConnected, false);

  for (const pending of [{ activeOpKind: 'connect' }, { captureChangePending: true }]) {
    const transient = evaluateUnexpectedDisconnectTransition({
      wasConfirmedConnected: false, isNowConnected: true, userInitiatedDisconnect: false, ...pending,
    });
    assert.equal(transient.nextConfirmedConnected, false, 'uncommitted startup must not arm the warning');
    const rolledBack = evaluateUnexpectedDisconnectTransition({
      wasConfirmedConnected: transient.nextConfirmedConnected, isNowConnected: false,
      userInitiatedDisconnect: false,
    });
    assert.equal(rolledBack.unexpected, false);
  }
  assert.equal(evaluateUnexpectedDisconnectTransition({
    wasConfirmedConnected: true, isNowConnected: false, userInitiatedDisconnect: false,
    captureChangePending: true,
  }).unexpected, false, 'intentional capture rollback must not look like background eviction');

  // B-05: 6. Source wiring checks: foreground resume calls refreshAuthoritativeVpnStatus,
  // refreshes core overview (local-proxy-only mode), persists connected marker, logs & surfaces error toast
  const stateSrc = readFileSync('src/lib/features/mobile-v2/state.svelte.ts', 'utf8');
  assert.match(stateSrc, /UNEXPECTED_DISCONNECT_STORAGE_KEY\s*=\s*'zero_mobile_v2_was_connected'/);
  assert.match(stateSrc, /onSystemResume[\s\S]*refreshAuthoritativeVpnStatus\(\)/);
  assert.match(stateSrc, /refreshAuthoritativeVpnStatus[\s\S]*guiState\.refreshCoreOverview\(\)/);
  assert.match(stateSrc, /recordUnexpectedDisconnectLog\(transition\.message\)/);
  assert.match(stateSrc, /this\.lastActionError = transition\.message/);
  assert.doesNotMatch(stateSrc, /unexpectedDisconnectNotice/);
  assert.match(stateSrc, /this\.inlineStatusHint = transition\.message/);
  assert.match(stateSrc, /this\.showToast\(transition\.message,\s*\{\s*tone:\s*'error'/);
  // Disconnect paths clear lastConfirmedConnected immediately and stale refreshAll epochs never reconcile
  assert.match(stateSrc, /if \(hasTauriBackend\(\) && epoch === this\.liveSessionEpoch\) \{\s*this\.reconcileConnectionState\(/);
  assert.match(stateSrc, /if \(opAction === 'disconnect'\) \{\s*this\.lastConfirmedConnected = false;/);

  // B-03: Every mobile-v2 theme disabled button foreground must meet WCAG AA >= 4.5:1
  // against --m-disabled-bg, --m-bg, and --m-card
  const appCss = readFileSync('src/app.css', 'utf8');
  const relativeLuminance = (hex) => {
    const n = parseInt(hex.slice(1), 16);
    const channels = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((v) => {
      const s = v / 255;
      return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
  };
  const contrastRatio = (a, b) => {
    const l1 = relativeLuminance(a);
    const l2 = relativeLuminance(b);
    return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
  };
  const themeBlocks = appCss
    .split(/(?=:root\[data-mobile-theme=|:root \{)/g)
    .filter((b) => b.includes('--m-disabled-fg:'));
  assert.ok(themeBlocks.length >= 7, `expected >= 7 mobile themes, got ${themeBlocks.length}`);
  for (const block of themeBlocks) {
    const label = block.split('\n')[0].trim();
    const bg = block.match(/--m-bg:\s*(#[0-9a-fA-F]{6})/)?.[1];
    const card = block.match(/--m-card:\s*(#[0-9a-fA-F]{6})/)?.[1];
    const disabledBg = block.match(/--m-disabled-bg:\s*(#[0-9a-fA-F]{6})/)?.[1];
    const disabledFg = block.match(/--m-disabled-fg:\s*(#[0-9a-fA-F]{6})/)?.[1];
    assert.ok(disabledBg && disabledFg && bg && card, `missing tokens in ${label}`);
    assert.ok(
      contrastRatio(disabledFg, disabledBg) >= 4.5,
      `${label}: disabledFg ${disabledFg} on disabledBg ${disabledBg} must be >= 4.5:1 (got ${contrastRatio(disabledFg, disabledBg).toFixed(2)})`,
    );
    assert.ok(
      contrastRatio(disabledFg, bg) >= 4.5,
      `${label}: disabledFg ${disabledFg} on bg ${bg} must be >= 4.5:1 (got ${contrastRatio(disabledFg, bg).toFixed(2)})`,
    );
    assert.ok(
      contrastRatio(disabledFg, card) >= 4.5,
      `${label}: disabledFg ${disabledFg} on card ${card} must be >= 4.5:1 (got ${contrastRatio(disabledFg, card).toFixed(2)})`,
    );
  }
});

test('Plan A Onboarding: 4-step Home preview (unimported) + 7-step cross-tab interactive follow-through (imported)', () => {
  const onboardingViewSrc = readFileSync(
    'src/lib/components/mobile-v2/onboarding/OnboardingView.svelte',
    'utf8',
  );
  const onboardingStoreSrc = readFileSync(
    'src/lib/features/mobile-v2/onboarding.svelte.ts',
    'utf8',
  );
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const nodesSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  const connSrc = readFileSync(
    'src/lib/components/mobile-v2/connections/ConnectionsView.svelte',
    'utf8',
  );

  // Extract pure module script from OnboardingView.svelte and verify step tables
  const modMatch = onboardingViewSrc.match(/<script lang="ts" module>([\s\S]*?)<\/script>/);
  assert.ok(modMatch, 'OnboardingView must export module-level step definitions');
  const modJs = stripTypeScriptTypes(
    modMatch[1]
      .replace(/import\s+type\s+[\s\S]*?;\n/g, '')
      .replace(/\bexport\s+(?=(?:type|interface|function|const)\b)/g, ''),
    { mode: 'strip' },
  );
  const { PREVIEW_TOUR_STEPS, INTERACTIVE_TOUR_STEPS, resolveTourSteps } = new Function(
    `${modJs}\nreturn { PREVIEW_TOUR_STEPS, INTERACTIVE_TOUR_STEPS, resolveTourSteps };`,
  )();

  // 1. Preview mode (hasProfiles === false): 4 Home-only steps; steps 3 & 4 strictly read-only
  assert.equal(resolveTourSteps(false), PREVIEW_TOUR_STEPS);
  assert.equal(PREVIEW_TOUR_STEPS.length, 4);
  assert.deepEqual(
    PREVIEW_TOUR_STEPS.map((s) => s.tab),
    ['home', 'home', 'home', 'home'],
  );
  assert.deepEqual(
    PREVIEW_TOUR_STEPS.map((s) => s.target),
    ['profile', 'mode', 'system-proxy', 'power'],
  );
  assert.deepEqual(
    PREVIEW_TOUR_STEPS.map((s) => s.interactive),
    ['import', 'mode', 'none', 'none'],
    'Preview steps 3 (system-proxy) and 4 (power) must be strictly read-only (interactive: none)',
  );

  // 2. Interactive mode (hasProfiles === true): 7 cross-tab steps with node-select passthrough + 0.44 height cap
  assert.equal(resolveTourSteps(true), INTERACTIVE_TOUR_STEPS);
  assert.equal(INTERACTIVE_TOUR_STEPS.length, 7);
  assert.deepEqual(
    INTERACTIVE_TOUR_STEPS.map((s) => s.tab),
    ['home', 'home', 'nodes', 'nodes', 'home', 'home', 'connections'],
  );
  assert.deepEqual(
    INTERACTIVE_TOUR_STEPS.map((s) => s.target),
    ['profile', 'mode', 'node-probe', 'node-select', 'system-proxy', 'power', 'connections'],
  );
  assert.deepEqual(
    INTERACTIVE_TOUR_STEPS.map((s) => s.interactive),
    ['import', 'mode', 'probe', 'passthrough', 'system-proxy', 'power', 'none'],
  );
  assert.equal(INTERACTIVE_TOUR_STEPS[3].maxHeightRatio, 0.44);
  assert.equal(INTERACTIVE_TOUR_STEPS[6].maxHeightRatio, 0.44);

  // 3. Template & wiring contracts
  assert.match(onboardingViewSrc, /data-tour-mode-hitgroup=""/);
  assert.match(onboardingViewSrc, /data-tour-blocker="top"/);
  assert.match(onboardingViewSrc, /data-tour-blocker="bottom"/);
  assert.match(onboardingViewSrc, /data-onboarding-preview-badge=""/);
  assert.match(onboardingViewSrc, /isPreviewMode \? '去导入配置' : '完成'/);

  // Import pause/resume linkage in store & MobileAppShell
  assert.match(onboardingStoreSrc, /pauseForImport\(/);
  assert.match(onboardingStoreSrc, /resumeAfterImportSheetClosed\(/);
  assert.match(onboardingStoreSrc, /if \(imported\) \{\s*this\.stepIndex = 1;/);
  assert.match(shellSrc, /mobileOnboarding\.pauseForImport\(mobileApp\.profiles\.length\)/);
  assert.match(shellSrc, /mobileOnboarding\.resumeAfterImportSheetClosed\(profileCount\)/);
  assert.match(shellSrc, /mobileApp\.setOnboardingPreviewMode\(mode\)/);
  assert.match(shellSrc, /z-\[1300\][\s\S]*z-50/, 'Kubai toast (z-1300) must float above onboarding overlay (z-50)');

  // State preview mode wiring (never triggers backend missing-profile error)
  assert.match(stateSrc, /setOnboardingPreviewMode\(mode: ProxyMode\)/);
  assert.match(stateSrc, /clearOnboardingPreviewMode\(\)/);

  // Tour targets on HomeView, NodesView (3-level + 2-level), and ConnectionsView
  assert.match(homeSrc, /data-tour-target="system-proxy"/);
  assert.match(nodesSrc, /data-tour-target="node-probe"/);
  assert.match(nodesSrc, /data-tour-target=\{index === 0 \? 'node-select' : undefined\}/);
  assert.match(nodesSrc, /<div class="px-2 py-2" data-tour-target="node-select">/);
  assert.match(nodesSrc, /mobileOnboarding\.activeTarget !== 'node-select'/);
  assert.match(connSrc, /<div data-tour-target="connections">/);
});

test('Anti-flash ProfileAddSheet + DeepSeek stale-error audit P0-1 through P2-10 regression contracts', () => {
  const addSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');
  const importLink = readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8');
  const detailView = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');
  const moreSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileMoreSheet.svelte', 'utf8');
  const deleteSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDeleteSheet.svelte', 'utf8');
  const removalSession = readFileSync('src/lib/features/profile-removal/session.ts', 'utf8');
  const dnsView = readFileSync('src/lib/components/mobile-v2/settings/DnsView.svelte', 'utf8');
  const logsView = readFileSync('src/lib/components/mobile-v2/settings/LogsView.svelte', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');

  // Anti-flash: ProfileAddSheet fixed height, 150ms Kubai progress grace timer, and sheet-before-pause handoff
  assert.match(addSheet, /h-\[88dvh\] max-h-none flex-col overflow-hidden/);
  assert.doesNotMatch(addSheet, /aria-label="使用代理拉取订阅"/);
  assert.match(stateSrc, /progressToastTimer = setTimeout\([\s\S]*?persistentKey !== progressKey[\s\S]*?\}, 150\)/);
  assert.match(stateSrc, /clearProgressToastTimer\(\)/);
  assert.match(
    shellSrc,
    /handleOnboardingStartImport[\s\S]{0,160}mobileNav\.openProfileAddSheet[\s\S]{0,120}mobileOnboarding\.pauseForImport/,
  );

  // P0-1 + P1-3 + P2-7: ProfileAddSheet clipboardError & paste/file async race guards
  assert.match(addSheet, /let pasteSeq = 0;/);
  assert.match(addSheet, /let fileSeq = 0;/);
  assert.match(addSheet, /function clearFeedback\(\)/);
  assert.match(addSheet, /oninput=\{\(\) => \{\s*clearFeedback\(\);[\s\S]{0,140}syncRemoteNameFromSource\(remoteSource\)/);
  assert.match(addSheet, /const seq = pasteSeq;[\s\S]{0,200}if \(seq !== pasteSeq\) return;/);
  assert.match(addSheet, /function clearPickedFile\(\) \{\s*pickedFile = null;/);
  assert.match(addSheet, /const seq = \+\+fileSeq;\s*clearFeedback\(\);\s*clearPickedFile\(\);/);

  // P1-2 + P1-3: ImportLinkView keeps its existing submit error sheet and discards stale clipboard feedback.
  assert.match(importLink, /let pasteSeq = 0;/);
  assert.match(importLink, /if \(seq !== pasteSeq\) return;/);
  assert.match(importLink, /onDestroy\(\(\) => \{\s*pasteSeq\+\+;\s*\}\)/);

  // P1-4 + P1-5: ProfileDetailView removes stale inline copyError and clears saveError on edits
  assert.doesNotMatch(detailView, /let copyError =/);
  assert.match(detailView, /saveError = null/);

  // P2-6: DnsView clears resetNotice at top of handleSave() before early error returns
  assert.match(dnsView, /async function handleSave\(\)\s*\{\s*if \(formDisabled\) return;\s*resetNotice = null;/);

  // P2-8: ProfileMoreSheet returnToMenu clears actionError & advances subViewSeq
  assert.match(moreSheet, /function returnToMenu\(\)[\s\S]{0,160}actionError = null;[\s\S]{0,60}subView = 'menu';/);

  // P2-9: RemovalSession.clearError() wired to ProfileDeleteSheet radio & select changes
  assert.match(removalSession, /clearError\(\)/);
  assert.match(deleteSheet, /mode = 'replace';\s*session\.clearError\(\);/);
  assert.match(deleteSheet, /replacementId = value;\s*session\.clearError\(\);/);
  assert.match(deleteSheet, /mode = 'stop';\s*session\.clearError\(\);/);

  // P2-10: LogsView removes persistent stale copyError banner in favor of transient error toast
  assert.doesNotMatch(logsView, /let copyError =/);
  assert.match(logsView, /showToast\('复制失败，请手动长按复制',\s*\{\s*tone:\s*'error'\s*\}\)/);
});

test('ProfileMoreSheet no longer offers the read-only config content viewer', () => {
  const moreSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileMoreSheet.svelte', 'utf8');

  // Removed: menu entry, content sub-view, its state, handler, and the now-unused Eye icon.
  assert.doesNotMatch(moreSheet, /查看配置内容/);
  assert.doesNotMatch(moreSheet, /配置内容（只读）/);
  assert.doesNotMatch(moreSheet, /暂无可展示的配置正文/);
  assert.doesNotMatch(moreSheet, /正在读取配置内容/);
  assert.doesNotMatch(moreSheet, /contentPreview/);
  assert.doesNotMatch(moreSheet, /handleOpenContentPreview/);
  assert.doesNotMatch(moreSheet, /loadingContent/);
  assert.doesNotMatch(moreSheet, /subView === 'content'/);
  assert.doesNotMatch(moreSheet, /\bEye\b/);
  assert.match(moreSheet, /type MoreSubView = 'menu' \| 'interval';/);

  // Kept: edit, auto-update interval, copy subscription link, export, and delete flows.
  assert.match(moreSheet, /编辑名称或链接/);
  assert.match(moreSheet, /自动更新间隔/);
  assert.match(moreSheet, /复制订阅链接/);
  assert.match(moreSheet, /'导出'/);
  assert.match(moreSheet, /删除/);
  assert.match(moreSheet, /async function handleExport\(\)/);
  assert.match(moreSheet, /readRealConfigContent/);
  assert.match(moreSheet, /import \{ getProxyConfig \} from '\$lib\/services\/config';/);
  assert.match(moreSheet, /function returnToMenu\(\)[\s\S]{0,160}actionError = null;[\s\S]{0,60}subView = 'menu';/);
});

test('Subscription auto-hide timed-out nodes: default off, per-profile pref, display-only filter, probes use full list', () => {
  const helpersSrc = readFileSync('src/lib/features/mobile-v2/helpers.ts', 'utf8');
  const helperStart = helpersSrc.indexOf('export interface NodeProbeVisibilityState');
  const helperEnd = helpersSrc.indexOf('export interface SplitRate {');
  assert.ok(helperStart >= 0 && helperEnd > helperStart, 'node visibility helpers must exist');
  const helperJs = stripTypeScriptTypes(
    helpersSrc.slice(helperStart, helperEnd).replace(/\bexport\s+(?=(?:interface|function)\b)/g, ''),
    { mode: 'strip' },
  );
  const { isNodeProbeTimedOut, filterVisibleNodes, filterGroupMemberTags } = new Function(
    `${helperJs}\nreturn { isNodeProbeTimedOut, filterVisibleNodes, filterGroupMemberTags };`,
  )();

  // 1. Only explicit probe failures count as timed out; never-probed nodes stay visible.
  assert.equal(isNodeProbeTimedOut({ delayMs: null, alive: true }), false);
  assert.equal(isNodeProbeTimedOut({ delayMs: 88, alive: true }), false);
  assert.equal(isNodeProbeTimedOut({ delayMs: -1, alive: false, probeErrorKind: 'timeout' }), true);
  assert.equal(isNodeProbeTimedOut({ delayMs: -1, alive: false, probeErrorKind: 'unreachable' }), true);
  assert.equal(isNodeProbeTimedOut({ delayMs: -1, alive: false, probeErrorKind: 'failed' }), true);

  const nodes = [
    { tag: 'HK-01', delayMs: 88, alive: true, probeErrorKind: null },
    { tag: 'JP-01', delayMs: null, alive: true, probeErrorKind: null },
    { tag: 'US-01', delayMs: -1, alive: false, probeErrorKind: 'timeout' },
  ];
  // 2. Switch off must be byte-for-byte behavior preserving (no filtering at all).
  assert.deepEqual(filterVisibleNodes(nodes, { autoHideTimeoutNodes: false }).map((n) => n.tag), ['HK-01', 'JP-01', 'US-01']);
  assert.deepEqual(filterVisibleNodes(nodes, { autoHideTimeoutNodes: true }).map((n) => n.tag), ['HK-01', 'JP-01']);
  // 3. The current/in-use node is always kept even when it timed out.
  assert.deepEqual(
    filterVisibleNodes(nodes, { autoHideTimeoutNodes: true, keepTags: new Set(['US-01']) }).map((n) => n.tag),
    ['HK-01', 'JP-01', 'US-01'],
  );
  // 4. Group member lists drop only hidden leaf nodes, keeping subgroups and built-ins.
  assert.deepEqual(filterGroupMemberTags(['HK-01', 'Auto', 'US-01', 'direct'], new Set(['US-01'])), ['HK-01', 'Auto', 'direct']);
  assert.deepEqual(filterGroupMemberTags(['HK-01', 'HK-01', ''], new Set()), ['HK-01', 'HK-01', '']);

  // 5. Per-profile preference: default off, persisted locally, hydrated on launch.
  assert.match(stateSrc, /const PREF_AUTO_HIDE_TIMEOUT_NODES_KEY = 'zero\.mobile\.autoHideTimeoutNodes';/);
  assert.match(stateSrc, /private autoHideTimeoutNodesByProfile = \$state<Record<string, boolean>>\(\{\}\);/);
  assert.match(stateSrc, /isAutoHideTimeoutNodesEnabled\(profileId\?: string \| null\): boolean \{\s*if \(!profileId\) return false;\s*return this\.autoHideTimeoutNodesByProfile\[profileId\] === true;/);
  assert.match(stateSrc, /setAutoHideTimeoutNodes\(profileId: string, enabled: boolean\): void/);
  assert.match(stateSrc, /if \(enabled\) next\[profileId\] = true;\s*else delete next\[profileId\];/);
  assert.match(stateSrc, /localStorage\.setItem\(PREF_AUTO_HIDE_TIMEOUT_NODES_KEY, JSON\.stringify\(next\)\)/);
  assert.match(stateSrc, /get autoHideTimeoutNodesActive\(\): boolean \{[\s\S]{0,180}profile\.kind !== 'subscription'\) return false;/);

  // 6. Probe paths must always resolve from the complete node/group state, never the visible subset.
  const startNodeProbeStart = stateSrc.indexOf('startNodeProbe(groupName?: string, targetTags?: string[])');
  const startNodeProbeEnd = stateSrc.indexOf('stopNodeProbe(notify = true, aborted?: boolean)', startNodeProbeStart);
  assert.ok(startNodeProbeStart > 0 && startNodeProbeEnd > startNodeProbeStart);
  const startNodeProbeBody = stateSrc.slice(startNodeProbeStart, startNodeProbeEnd);
  assert.match(startNodeProbeBody, /resolveNodeProbeTargets\(\{[\s\S]{0,160}nodes: this\.nodes/);
  assert.doesNotMatch(startNodeProbeBody, /visibleNodes|timeoutHiddenNodeTags/);
  const isGroupProbingBody = stateSrc.slice(
    stateSrc.indexOf('isGroupProbing(groupName: string): boolean'),
    stateSrc.indexOf('resolveGroupSelectedNode('),
  );
  assert.match(isGroupProbingBody, /nodes: this\.nodes/);
  assert.doesNotMatch(isGroupProbingBody, /visibleNodes|timeoutHiddenNodeTags/);

  // 7. Every node listing surface shares the same filtered source / member list.
  const nodesViewSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  const groupDetailSrc = readFileSync('src/lib/components/mobile-v2/nodes/GroupDetailView.svelte', 'utf8');
  const nodeSearchSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodeSearchView.svelte', 'utf8');
  assert.match(nodesViewSrc, /new Map\(mobileApp\.visibleNodes\.map/);
  assert.match(nodesViewSrc, /mobileApp\.visibleGroupMemberTags\(group\)/);
  assert.match(nodesViewSrc, /const fallbackNodes = \$derived\(sortNodes\(mobileApp\.visibleNodes/);
  assert.match(groupDetailSrc, /new Map\(mobileApp\.visibleNodes\.map/);
  assert.match(groupDetailSrc, /for \(const tag of mobileApp\.visibleGroupMemberTags\(group\)\)/);
  assert.match(nodeSearchSrc, /const visibleNodes = mobileApp\.visibleNodes;/);
  assert.match(nodeSearchSrc, /: visibleNodes;/);
  const homeViewSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  assert.match(homeViewSrc, /mobileApp\.autoHideTimeoutNodesActive[\s\S]{0,60}mobileApp\.visibleNodes\.length/);
  assert.match(homeViewSrc, /\{mobileApp\.visibleNodes\.length\}/);

  // 8. Switch row lives in the subscription advanced options, defaults to off, saved with the draft.
  const detailSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');
  assert.match(detailSrc, /let draftAutoHideTimeoutNodes = \$state\(false\);/);
  assert.match(detailSrc, /aria-label="自动隐藏超时节点"/);
  assert.match(detailSrc, />自动隐藏超时节点</);
  assert.match(detailSrc, /测速超时或失败后不在列表显示，下次测速仍会参与/);
  assert.match(detailSrc, /draftAutoHideTimeoutNodes = mobileApp\.isAutoHideTimeoutNodesEnabled\(profile\.id\);/);

  // 8b. Regression: the save flow must capture the local switch value into a local
  // constant BEFORE awaiting the backend save. The profile refresh inside
  // updateSubscriptionOptions re-runs the sync $effect and would otherwise reset the
  // draft to the stale stored value, persisting `false` again.
  const saveStart = detailSrc.indexOf('async function handleSaveEdits()');
  const saveEnd = detailSrc.indexOf('async function handleOpenWebsite(', saveStart);
  assert.ok(saveStart > 0 && saveEnd > saveStart, 'handleSaveEdits must exist');
  const saveBody = detailSrc.slice(saveStart, saveEnd);
  const capturedAt = saveBody.indexOf('const autoHideNext = draftAutoHideTimeoutNodes;');
  const firstAwaitAt = saveBody.indexOf('await mobileApp.updateSubscriptionOptions');
  assert.ok(capturedAt > 0, 'save flow must capture draftAutoHideTimeoutNodes into a local constant');
  assert.ok(
    capturedAt < firstAwaitAt,
    'auto-hide draft must be captured into a local constant BEFORE awaiting the backend save',
  );
  assert.match(
    saveBody.slice(capturedAt),
    /mobileApp\.setAutoHideTimeoutNodes\(profile\.id, autoHideNext\);/,
    'save flow must persist the pre-await local constant, never the possibly-reset draft',
  );
  assert.doesNotMatch(
    saveBody,
    /setAutoHideTimeoutNodes\(profile\.id, draftAutoHideTimeoutNodes\)/,
    'save flow must not read the draft after the backend await',
  );

  // 8c. Dirty tracking: the local switch counts as a draft change, but a switch-only
  // edit persists the preference immediately and never calls the backend.
  assert.match(detailSrc, /const hasServerDraftChanges = \$derived\.by\(\(\) => \{/);
  assert.match(detailSrc, /const hasAutoHideDraftChange = \$derived\(/);
  assert.match(detailSrc, /const hasDraftChanges = \$derived\(hasServerDraftChanges \|\| hasAutoHideDraftChange\);/);
  assert.match(detailSrc, /hasDraftChanges &&/);
  assert.match(
    saveBody,
    /if \(autoHideDirty && !hasServerDraftChanges\) \{[\s\S]{0,280}mobileApp\.setAutoHideTimeoutNodes\(profile\.id, autoHideNext\);[\s\S]{0,280}mobileApp\.showToast\('已保存配置修改', trimmedName\);[\s\S]{0,80}return;/,
    'a switch-only edit must persist locally and toast success without a backend call',
  );

  // 9. Demo data carries a few explicit timeout/failure nodes and simulated probes can recover them.
  const demoSrc = readFileSync('src/lib/features/mobile-v2/demo-data.ts', 'utf8');
  assert.match(demoSrc, /id: 'jp-04'[^\n]*delayMs: -1, alive: false, probeErrorKind: 'timeout'/);
  assert.match(demoSrc, /id: 'hk-05'[^\n]*delayMs: -1, alive: false, probeErrorKind: 'timeout'/);
  assert.match(demoSrc, /id: 'tw-01'[^\n]*delayMs: -1, alive: false, probeErrorKind: 'failed'/);
  assert.match(stateSrc, /Simulated probe: timed-out nodes recover/);
  assert.match(stateSrc, /if \(node\.probeErrorKind === 'unreachable' \|\| node\.probeErrorKind === 'failed'\) \{/);
});

test('P0-4: cold-restart probe history backfill restores node latencies and nested group lastProbeAtMs', async () => {
  const { extractLatestProbeObservations, computeGroupLastProbeAtMs } = await import(
    '../src/lib/features/mobile-v2/helpers.ts'
  );

  const jobs = [
    {
      id: 1,
      scope: { profileId: 'prof-1', configRevision: '1', coreInstanceId: 1 },
      kind: 'outbound',
      state: 'completed',
      targetTags: ['QA-GREEN-01', 'QA-AMBER-06'],
      results: [
        {
          targetTag: 'QA-GREEN-01',
          reachable: true,
          latencyMs: 220,
          source: 'manual_outbound',
          observedAtUnixMs: 1_700_000_001_000,
        },
        {
          targetTag: 'QA-AMBER-06',
          reachable: false,
          message: 'probe timed out',
          source: 'manual_outbound',
          observedAtUnixMs: 1_700_000_001_500,
        },
      ],
      completed: 2,
      succeeded: 1,
      failed: 1,
      startedAtUnixMs: 1_700_000_000_000,
      updatedAtUnixMs: 1_700_000_002_000,
      deadlineAtUnixMs: 1_700_000_030_000,
    },
    {
      id: 9,
      scope: { profileId: 'prof-1', configRevision: '1', coreInstanceId: 2 },
      kind: 'outbound',
      state: 'partially_failed',
      targetTags: ['QA-GREEN-01', 'QA-AMBER-06', 'QA-RED-01', 'QA-DEAD-01'],
      results: [
        {
          targetTag: 'QA-GREEN-01',
          reachable: true,
          latencyMs: 96.6,
          source: 'manual_outbound',
          observedAtUnixMs: 1_700_000_100_100,
        },
        {
          targetTag: 'QA-AMBER-06',
          reachable: true,
          latencyMs: 689,
          source: 'manual_outbound',
          observedAtUnixMs: 1_700_000_100_200,
        },
        {
          targetTag: 'QA-RED-01',
          reachable: true,
          latencyMs: 1230,
          source: 'manual_outbound',
          observedAtUnixMs: 1_700_000_100_300,
        },
        {
          targetTag: 'QA-DEAD-01',
          reachable: false,
          message: 'dial timed out',
          source: 'manual_outbound',
          observedAtUnixMs: 1_700_000_100_400,
        },
      ],
      completed: 4,
      succeeded: 3,
      failed: 1,
      startedAtUnixMs: 1_700_000_100_000,
      updatedAtUnixMs: 1_700_000_101_000,
      deadlineAtUnixMs: 1_700_000_130_000,
    },
    {
      id: 10,
      scope: { profileId: 'prof-other', configRevision: '9', coreInstanceId: 3 },
      kind: 'outbound',
      state: 'completed',
      targetTags: ['QA-GREEN-01'],
      results: [
        {
          targetTag: 'QA-GREEN-01',
          reachable: true,
          latencyMs: 12,
          source: 'manual_outbound',
          observedAtUnixMs: 1_700_000_999_999,
        },
      ],
      completed: 1,
      succeeded: 1,
      failed: 0,
      startedAtUnixMs: 1_700_000_999_000,
      updatedAtUnixMs: 1_700_000_999_999,
      deadlineAtUnixMs: 1_700_001_030_000,
    },
  ];

  const scope = { profileId: 'prof-1', configRevision: '1', coreInstanceId: 12 };
  const observations = jobs.flatMap(job => job.results.map(result => ({ ...result, scope: job.scope, jobKind: job.kind })));
  observations.push({ ...observations[0], scope: { ...scope, configRevision: '2' }, observedAtUnixMs: 1_900_000_000_000 });
  const obs = extractLatestProbeObservations(observations, scope);
  assert.equal(obs.size, 4, 'other profile results must not leak into active profile');
  assert.deepEqual(obs.get('QA-GREEN-01'), {
    delayMs: 97,
    alive: true,
    probeErrorKind: null,
    observedAtMs: 1_700_000_100_100,
  });
  assert.deepEqual(obs.get('QA-AMBER-06'), {
    delayMs: 689,
    alive: true,
    probeErrorKind: null,
    observedAtMs: 1_700_000_100_200,
  });
  assert.deepEqual(obs.get('QA-RED-01'), {
    delayMs: 1230,
    alive: true,
    probeErrorKind: null,
    observedAtMs: 1_700_000_100_300,
  });
  assert.deepEqual(obs.get('QA-DEAD-01'), {
    delayMs: -1,
    alive: false,
    probeErrorKind: 'timeout',
    observedAtMs: 1_700_000_100_400,
  });

  // Nested policy groups (with a cycle guard) restore latest descendant probe timestamp.
  const nestedGroups = [
    { name: 'QA-SELECT-L1', members: ['QA-AUTO-L2', 'QA-GREEN-01'] },
    { name: 'QA-AUTO-L2', members: ['QA-NEST-L3', 'QA-AMBER-06'] },
    { name: 'QA-NEST-L3', members: ['QA-RED-01', 'QA-SELECT-L1'] },
    { name: 'UNPROBED-GROUP', members: ['NEVER-PROBED'] },
  ];
  assert.equal(computeGroupLastProbeAtMs('QA-SELECT-L1', nestedGroups, obs), 1_700_000_100_300);
  assert.equal(computeGroupLastProbeAtMs('QA-AUTO-L2', nestedGroups, obs), 1_700_000_100_300);
  assert.equal(computeGroupLastProbeAtMs('QA-NEST-L3', nestedGroups, obs), 1_700_000_100_300);
  assert.equal(computeGroupLastProbeAtMs('UNPROBED-GROUP', nestedGroups, obs), 0);

  // The job journal is not a hydration authority. Keep a lossless revision boundary.
  assert.match(stateSrc, /await this\.ensureProbeHistoryHydrated\(this\.activeProfile\?\.id \?\? null\);\s*\/\/ Sync nodes & groups from guiState\s*this\.syncNodesFromGuiState\(\);/);
  assert.match(stateSrc, /const history = await getProbeHistory\(\);/);
  assert.match(stateSrc, /extractLatestProbeObservations\(history\.observations,\s*history\.scope\)/);
  assert.equal(extractLatestProbeObservations(observations, { ...scope, configRevision: '3' }).size, 0);
  assert.match(stateSrc, /computeGroupLastProbeAtMs\(/);
});

test('mobile manual probes announce progress after admission and use a completion cursor', () => {
  assert.match(stateSrc, /void startProbeJob\([^\n]+\)\s*\.then\(\(job\) => \{[\s\S]{0,250}begin\(\)/);
  assert.match(stateSrc, /since \+= snapshot\.results\.length/);
  assert.match(stateSrc, /getProbeJob\(job\.id, since\)/);
});

test('P1-1: ProfileAddSheet clears stale submitError immediately when remote or local inputs change', () => {
  const addSheet = readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8');

  // Reactive input-change effects clear BOTH submitError and clipboardError (never only clipboardError).
  assert.match(
    addSheet,
    /let lastTrackedRemoteInputKey: string \| null = null;\s*\$effect\(\(\) => \{[\s\S]*?clipboardError = null;\s*submitError = null;[\s\S]*?lastTrackedRemoteInputKey = nextKey;/,
  );
  assert.match(
    addSheet,
    /let lastTrackedLocalInputKey: string \| null = null;\s*\$effect\(\(\) => \{[\s\S]*?clipboardError = null;\s*submitError = null;[\s\S]*?lastTrackedLocalInputKey = nextKey;/,
  );
  // setRemoteSource, remote textarea onchange/oninput, and advanced text inputs clear stale errors too.
  assert.match(addSheet, /function setRemoteSource\(text: string\) \{\s*clearFeedback\(\);/);
  assert.match(addSheet, /id="profile-add-remote-source"[\s\S]{0,320}oninput=\{\(\) => \{\s*clearFeedback\(\);[\s\S]{0,160}onchange=\{\(\) => \{\s*clearFeedback\(\);/);
  assert.match(addSheet, /id="profile-add-node-filter"[\s\S]{0,180}oninput=\{\(\) => \{\s*submitError = null;/);
  assert.match(addSheet, /id="profile-add-decrypt-password"[\s\S]{0,180}oninput=\{\(\) => \{\s*submitError = null;/);
});

test('R3-T2-1: visibility-paused timers stop when hidden and recompute uptime accurately on resume', () => {
  const { createVisibilityPausedInterval, resolveMobileUptimeSeconds } = loadPureHelpersFromState(
    loadPureDnsConfigHelpers(),
    loadPureCoreErrorHelpers(),
  );

  // 1. Timer pauses completely (clearInterval) when visibilityState !== 'visible' and resumes when visible.
  let visible = true;
  let nextId = 1;
  const activeTimers = new Map();
  let ticks = 0;
  const ctrl = createVisibilityPausedInterval(() => { ticks += 1; }, 1000, {
    isVisible: () => visible,
    setInterval: (fn, ms) => {
      const id = nextId++;
      activeTimers.set(id, { fn, ms });
      return id;
    },
    clearInterval: (id) => {
      activeTimers.delete(id);
    },
  });

  assert.equal(ctrl.isRunning(), true);
  assert.equal(activeTimers.size, 1);
  for (const { fn } of activeTimers.values()) fn();
  assert.equal(ticks, 1);

  // Hide page -> interval is cleared immediately; zero timer wakes while hidden.
  visible = false;
  ctrl.sync();
  assert.equal(ctrl.isRunning(), false);
  assert.equal(activeTimers.size, 0);

  // Re-sync while still hidden -> stays stopped.
  ctrl.sync();
  assert.equal(activeTimers.size, 0);

  // Return visible -> interval restarts once; calling sync() again does not duplicate.
  visible = true;
  ctrl.sync();
  ctrl.sync();
  assert.equal(ctrl.isRunning(), true);
  assert.equal(activeTimers.size, 1);

  // Permanent stop -> even if visible, sync() never restarts.
  ctrl.stop();
  assert.equal(ctrl.isRunning(), false);
  assert.equal(activeTimers.size, 0);
  ctrl.sync();
  assert.equal(activeTimers.size, 0);

  // 2. Starting while already hidden never allocates an interval.
  visible = false;
  const hiddenCtrl = createVisibilityPausedInterval(() => {}, 500, {
    isVisible: () => visible,
    setInterval: (fn, ms) => {
      const id = nextId++;
      activeTimers.set(id, { fn, ms });
      return id;
    },
    clearInterval: (id) => {
      activeTimers.delete(id);
    },
  });
  assert.equal(hiddenCtrl.isRunning(), false);
  assert.equal(activeTimers.size, 0);
  hiddenCtrl.stop();

  // 3. Recomputing uptime on resume from startedAtUnixMs (or fallbackConnectedAtMs) is exact within <= 1s
  //    even after a 30-minute (1800s) background pause with zero interval ticks.
  const startedAt = 1_700_000_000_000;
  const after30Min = startedAt + 1800 * 1000 + 400;
  assert.equal(
    resolveMobileUptimeSeconds({
      demoMode: false,
      demoUptimeSec: 0,
      isConnected: true,
      startedAtUnixMs: startedAt,
      uptimeMs: 5_000,
      fallbackConnectedAtMs: null,
      fallbackTickSec: 5,
      nowMs: after30Min,
    }),
    1800,
  );
  // Fallback anchor when kernel startedAtUnixMs is absent still recovers exact elapsed duration.
  assert.equal(
    resolveMobileUptimeSeconds({
      demoMode: false,
      demoUptimeSec: 0,
      isConnected: true,
      startedAtUnixMs: null,
      uptimeMs: null,
      fallbackConnectedAtMs: startedAt,
      fallbackTickSec: 5,
      nowMs: after30Min,
    }),
    1800,
  );
  // Disconnected always reports 0.
  assert.equal(
    resolveMobileUptimeSeconds({
      demoMode: false,
      demoUptimeSec: 0,
      isConnected: false,
      startedAtUnixMs: startedAt,
      uptimeMs: 100_000,
      fallbackConnectedAtMs: startedAt,
      fallbackTickSec: 100,
      nowMs: after30Min,
    }),
    0,
  );

  // 4. Verify state.svelte.ts wires uptimeTimer & probeTimer through createVisibilityPausedInterval
  //    and TrafficSession clears its interval when invisible.
  assert.match(stateSrc, /this\.uptimeTimer = createVisibilityPausedInterval\(/);
  assert.match(stateSrc, /this\.probeTimer = createVisibilityPausedInterval\(pollOnce, 500\)/);
  assert.match(stateSrc, /this\.syncUptimeFromClock\(\)/);
  const trafficSessionSrc = readFileSync('src/lib/features/traffic/session.ts', 'utf8');
  assert.match(trafficSessionSrc, /private syncTimer\(\)/);
  assert.match(trafficSessionSrc, /clearInterval\(this\.timer\)/);
});

test('Mobile v2 in-flight async action disable & gray-out guards (probe, refresh, switch, toggles, node select) + zero residual manual useProxy UI', () => {
  // 1. Reactive busy states and re-entry guards in state.svelte.ts
  assert.match(stateSrc, /private probeAdmissionPending = \$state\(false\);/);
  assert.match(stateSrc, /get isProbeBusy\(\): boolean \{\s*return this\.probe\.running \|\| this\.probeAdmissionPending;\s*\}/);
  assert.match(stateSrc, /startNodeProbe\(groupName\?: string, targetTags\?: string\[\]\) \{\s*if \(this\.isProbeBusy\) return;/);
  assert.match(stateSrc, /isUpdatingProfile\(profileId\?: string \| null\): boolean/);
  assert.match(stateSrc, /get isSwitchingProfile\(\): boolean/);
  assert.match(stateSrc, /get isSwitchingProxyMode\(\): boolean/);
  assert.match(stateSrc, /get isSwitchingSystemProxy\(\): boolean/);
  assert.match(stateSrc, /get isSwitchingTun\(\): boolean/);
  assert.match(stateSrc, /get isSelectingNode\(\): boolean/);
  assert.match(stateSrc, /async updateProfileSubscription\(profileId: string\) \{\s*if \(this\.updatingProfileIds\[profileId\]\) return;/);
  assert.match(stateSrc, /async selectProfile\(profileId: string\) \{\s*if \(this\.switchingProfileId !== null\) return;/);
  assert.match(stateSrc, /async setProxyMode\(mode: ProxyMode\): Promise<boolean> \{\s*if \(this\.switchingProxyMode\) return false;/);
  assert.match(stateSrc, /async selectNodeInGroup\(groupName: string, nodeTag: string\): Promise<boolean> \{\s*if \(this\.selectingNodeKey !== null\) return false;/);

  // 2. NodesView & GroupDetailView & OnboardingView disable and gray out probe controls while busy
  const nodesSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  const groupDetailSrc = readFileSync('src/lib/components/mobile-v2/nodes/GroupDetailView.svelte', 'utf8');
  const nodeSearchSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodeSearchView.svelte', 'utf8');
  const shellSrc = readFileSync('src/lib/components/mobile-v2/MobileAppShell.svelte', 'utf8');
  const onboardingSrc = readFileSync('src/lib/components/mobile-v2/onboarding/OnboardingView.svelte', 'utf8');
  assert.match(nodesSrc, /disabled=\{mobileApp\.isProbeBusy\}/);
  assert.match(nodesSrc, /aria-busy=\{mobileApp\.isProbeBusy\}/);
  assert.match(nodesSrc, /disabled:text-m-disabled-fg/);
  assert.doesNotMatch(nodesSrc, /stopNodeProbe\(/);
  assert.match(nodesSrc, /disabled=\{mobileApp\.isSwitchingProfile\}/);
  assert.match(nodesSrc, /disabled=\{mobileApp\.isSelectingNode\}/);
  assert.match(nodesSrc, /mobileApp\.isUpdatingProfile\(activeProfile\.id\)/);
  assert.match(nodesSrc, /disabled:bg-m-disabled-bg disabled:text-m-disabled-fg/);

  assert.match(groupDetailSrc, /const isProbeDisabled = mobileApp\.isProbeBusy/);
  assert.match(groupDetailSrc, /disabled=\{isProbeDisabled\}/);
  assert.match(groupDetailSrc, /aria-busy=\{isProbeDisabled\}/);
  assert.match(groupDetailSrc, /disabled:text-m-disabled-fg/);
  assert.doesNotMatch(groupDetailSrc, /stopNodeProbe\(/);
  assert.match(groupDetailSrc, /disabled=\{mobileApp\.isSelectingNode\}/);

  assert.match(nodeSearchSrc, /disabled=\{mobileApp\.isSelectingNode\}/);
  assert.match(shellSrc, /if \(mobileApp\.profiles\.length === 0 \|\| mobileApp\.isProbeBusy\) return;/);
  assert.match(shellSrc, /probeRunning=\{mobileApp\.isProbeBusy\}/);
  assert.match(onboardingSrc, /data-tour-hotspot="probe"[\s\S]{0,120}disabled=\{probeRunning\}/);

  // 3. HomeView, ProfileDetailView, ProfileSwitchSheet, TunDetailView, ClientUpdateView in-flight disable & gray-out
  const homeSrc = readFileSync('src/lib/components/mobile-v2/home/HomeView.svelte', 'utf8');
  const detailSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileDetailView.svelte', 'utf8');
  const switchSheetSrc = readFileSync('src/lib/components/mobile-v2/home/ProfileSwitchSheet.svelte', 'utf8');
  const tunDetailSrc = readFileSync('src/lib/components/mobile-v2/home/TunDetailView.svelte', 'utf8');
  const updateSrc = readFileSync('src/lib/components/mobile-v2/settings/ClientUpdateView.svelte', 'utf8');

  assert.match(homeSrc, /mobileApp\.isUpdatingProfile\(activeProfile\.id\)/);
  assert.match(homeSrc, /disabled:bg-m-disabled-bg disabled:text-m-disabled-fg/);
  assert.match(homeSrc, /disabled=\{mobileApp\.isSwitchingProxyMode\}/);
  assert.match(homeSrc, /disabled=\{systemProxyUnsupported \|\| mobileApp\.isSwitchingSystemProxy\}/);
  assert.match(homeSrc, /disabled=\{vpnUnsupported \|\| mobileApp\.isSwitchingTun\}/);

  assert.match(detailSrc, /mobileApp\.isSwitchingProfile/);
  assert.match(detailSrc, /mobileApp\.isUpdatingProfile\(profile\.id\)/);
  assert.match(detailSrc, /disabled:bg-m-disabled-bg disabled:text-m-disabled-fg/);
  assert.doesNotMatch(detailSrc, /disabled:bg-m-blue-soft\/70 disabled:text-m-blue/);

  assert.match(switchSheetSrc, /disabled=\{mobileApp\.isSwitchingProfile\}/);
  assert.match(tunDetailSrc, /disabled=\{!mobileApp\.systemProxySupported \|\| mobileApp\.isSwitchingSystemProxy\}/);
  assert.match(tunDetailSrc, /disabled=\{mobileApp\.isSwitchingTun\}/);
  assert.match(tunDetailSrc, /disabled=\{mobileApp\.isSavingTunBypassLan\}/);
  assert.match(tunDetailSrc, /disabled=\{mobileApp\.isSavingIpv6\}/);
  assert.match(updateSrc, /let startingDownload = \$state\(false\);/);
  assert.match(updateSrc, /disabled=\{!androidReady \|\| startingDownload\}/);

  // 4. Zero residual manual "使用代理拉取订阅" toggle across mobile-v2 components
  assert.doesNotMatch(detailSrc, /使用代理拉取订阅/);
  assert.doesNotMatch(readFileSync('src/lib/components/mobile-v2/profiles/ProfileAddSheet.svelte', 'utf8'), /使用代理拉取订阅/);
  assert.doesNotMatch(readFileSync('src/lib/components/mobile-v2/profiles/ImportLinkView.svelte', 'utf8'), /使用代理拉取订阅/);
});

test('Mobile v2 RulesView dual-view refactor: pure rules-projection.ts, 2-col policy group cards, real active-profile route rules, and honest RuleDetailView', async () => {
  const rulesProj = await import('../src/lib/features/mobile-v2/rules-projection.ts');

  const builtinRuleSets = [
    {
      id: 'builtin-private-ip',
      name: '私有网络地址',
      enabled: true,
      builtIn: true,
      commonBinding: { enabled: true, action: 'direct', order: 10 },
      editableRuleCount: 0,
      sourceState: {},
      artifact: {
        path: '/tmp/builtin-private-ip.zrs',
        majorVersion: 1,
        minorVersion: 0,
        checksum: 1,
        fileSize: 100,
        entryCount: 18,
        builtAtUnixMs: 1,
      },
      updatedAtUnixMs: 1,
    },
    {
      id: 'builtin-cn-domain',
      name: '中国大陆域名',
      enabled: true,
      builtIn: true,
      commonBinding: { enabled: true, action: 'direct', order: 20 },
      editableRuleCount: 0,
      sourceState: {},
      artifact: {
        path: '/tmp/builtin-cn-domain.zrs',
        majorVersion: 1,
        minorVersion: 0,
        checksum: 2,
        fileSize: 200,
        entryCount: 111868,
        builtAtUnixMs: 1,
      },
      updatedAtUnixMs: 1,
    },
    {
      id: 'builtin-gfw-domain',
      name: 'GFW 域名',
      enabled: true,
      builtIn: true,
      commonBinding: { enabled: true, action: 'proxy', order: 40 },
      editableRuleCount: 0,
      sourceState: {},
      artifact: {
        path: '/tmp/builtin-gfw-domain.zrs',
        majorVersion: 1,
        minorVersion: 0,
        checksum: 3,
        fileSize: 300,
        entryCount: 4329,
        builtAtUnixMs: 1,
      },
      updatedAtUnixMs: 1,
    },
  ];

  // 1. Parse real Zero JSON route.rules across all condition & action variants + route.final
  const fullConfig = {
    id: 'cfg-sub-1',
    name: '主订阅配置',
    kernel: 'zero',
    format: 'json',
    active: true,
    preserveRules: true,
    createdAtUnixMs: 1,
    updatedAtUnixMs: 2,
    capabilities: {
      hasProxyNodes: true,
      hasProxyGroups: true,
      hasRouteRules: true,
      hasRuleSets: true,
      hasSelector: true,
      hasUrlTest: true,
      featureKeys: [],
    },
    content: {
      route: {
        rule_sets: [
          { tag: 'znet-builtin-cn-domain', path: '/tmp/builtin-cn-domain.zrs' },
          { tag: 'AI-Suite', path: '/tmp/ai-suite.zrs' },
        ],
        rules: [
          {
            condition: { type: 'domain', values: ['openai.com', 'chatgpt.com'] },
            action: { type: 'route', outbound: 'OpenAI' },
          },
          {
            condition: {
              type: 'domain_regex',
              values: ['(?i)^(?:api\\.github\\.com|raw\\.githubusercontent\\.com)$', '(?i)^gist\\.github\\.com$'],
            },
            action: { type: 'route', outbound: 'GitHub' },
          },
          {
            condition: { type: 'domain_regex', values: ['^api.example.org$'] },
            action: { type: 'route', outbound: 'YouTube' },
          },
          {
            condition: { type: 'domain_keyword', values: ['anthropic'] },
            action: { type: 'route', outbound: 'Claude & OpenAI' },
          },
          {
            condition: { type: 'ip', values: ['192.168.0.0/16', '10.0.0.0/8'] },
            action: { type: 'direct' },
          },
          {
            condition: { type: 'port', values: [443, { start: 8000, end: 8080 }] },
            action: { type: 'reject' },
          },
          {
            condition: { type: 'rule_set', values: ['znet-builtin-cn-domain', 'AI-Suite'] },
            action: { type: 'route', outbound: 'direct' },
          },
          {
            condition: { type: 'rule_set', tag: 'AI-Suite' },
            action: { type: 'route', outbound: 'AI 干净美区' },
          },
          {
            condition: { type: 'geoip', values: ['cn'] },
            action: { type: 'direct' },
          },
          {
            condition: {
              type: 'and',
              items: [
                { type: 'network', values: ['udp'] },
                {
                  type: 'or',
                  items: [
                    { type: 'domain', values: ['first.nested.test', 'second.nested.test'] },
                    {
                      type: 'not',
                      item: { type: 'port', values: [53] },
                    },
                  ],
                },
              ],
            },
            action: { type: 'reject' },
          },
          {
            condition: { type: 'domain', values: ['dns.google'] },
            action: { type: 'dns' },
          },
          {
            condition: { type: 'domain', values: ['sniff.example'] },
            action: { type: 'sniff' },
          },
          {
            condition: null,
            action: { type: 'route', outbound: 'Proxy' },
          },
          {
            condition: { type: 'any' },
            action: { type: 'route', outbound: 'Proxy' },
          },
          {
            enabled: false,
            condition: { type: 'domain', values: ['disabled.example'] },
            action: { type: 'direct' },
          },
        ],
        final: { type: 'route', outbound: 'Proxy' },
      },
    },
  };

  const projected = rulesProj.projectActiveProfileRules({
    configs: [fullConfig],
    activeProfile: { id: 'cfg-sub-1', name: '主订阅配置', preserveRules: true, active: true },
    ruleSets: builtinRuleSets,
  });

  assert.equal(projected.sourceKind, 'profile-rules');
  assert.equal(projected.profileName, '主订阅配置');
  assert.equal(projected.preserveRules, true);
  assert.equal(projected.explicitRuleCount, 14, 'disabled rule skipped, 14 active explicit rules projected');
  assert.equal(projected.explicitRules.length, 14);
  assert.ok(projected.finalRule, 'route.final projected separately');
  assert.equal(projected.rules.length, 15, '14 explicit rules + 1 final MATCH rule');
  assert.equal(projected.finalOutbound, 'Proxy');
  assert.equal(projected.finalRawOutbound, 'Proxy');

  assert.equal(projected.explicitRules[0].type, 'DOMAIN-SUFFIX');
  assert.equal(projected.explicitRules[0].primaryMatch, 'openai.com');
  assert.equal(projected.explicitRules[0].extraValueCount, 1);
  assert.deepEqual(projected.explicitRules[0].values, ['openai.com', 'chatgpt.com']);
  assert.equal(projected.explicitRules[0].outbound, 'OpenAI');
  assert.equal(projected.explicitRules[0].policy, 'auto');

  // Converter (?i) exact-domain regex chunks decoded & rawExpressions preserved
  assert.equal(projected.explicitRules[1].type, 'DOMAIN', '(?i) exact-domain regex chunks decoded back to DOMAIN');
  assert.deepEqual(projected.explicitRules[1].values, [
    'api.github.com',
    'raw.githubusercontent.com',
    'gist.github.com',
  ]);
  assert.equal(projected.explicitRules[1].rawExpressions?.length, 2);

  // Bare unescaped dot regex MUST NOT be misclassified as exact domain
  assert.equal(projected.explicitRules[2].type, 'DOMAIN-REGEX', 'bare dot ^api.example.org$ remains DOMAIN-REGEX');
  assert.deepEqual(projected.explicitRules[2].values, ['^api.example.org$']);

  assert.equal(projected.explicitRules[3].type, 'DOMAIN-KEYWORD');

  assert.equal(projected.explicitRules[4].type, 'IP-CIDR');
  assert.equal(projected.explicitRules[4].outbound, '直连');
  assert.equal(projected.explicitRules[4].policy, 'direct');

  assert.equal(projected.explicitRules[5].type, 'DST-PORT');
  assert.deepEqual(projected.explicitRules[5].values, ['443', '8000-8080']);
  assert.equal(projected.explicitRules[5].outbound, '拒绝');
  assert.equal(projected.explicitRules[5].policy, 'reject');

  // Multi-tag rule_set keeps per-tag metadata & all tags searchable
  assert.equal(projected.explicitRules[6].type, 'RULE-SET');
  assert.equal(projected.explicitRules[6].primaryMatch, '中国大陆域名');
  assert.equal(projected.explicitRules[6].extraValueCount, 1);
  assert.equal(projected.explicitRules[6].ruleSetRefs?.length, 2);
  assert.equal(projected.explicitRules[6].ruleSetRefs?.[0].entryCount, 111868);
  assert.equal(projected.explicitRules[6].ruleSetRefs?.[1].tag, 'AI-Suite');
  assert.equal(projected.explicitRules[6].ruleSetRefs?.[1].entryCount, undefined, 'unknown rule_set entryCount is undefined, never 0');
  assert.equal(projected.explicitRules[6].policy, 'direct');

  assert.equal(projected.explicitRules[7].type, 'RULE-SET');
  assert.equal(projected.explicitRules[7].primaryMatch, 'AI-Suite');
  assert.equal(projected.explicitRules[7].outbound, 'AI 干净美区');

  assert.equal(projected.explicitRules[8].type, 'GEOIP');
  assert.deepEqual(projected.explicitRules[8].values, ['CN']);

  // Deep AND/OR/NOT preserves complete leaf values for both detail tree and search
  assert.equal(projected.explicitRules[9].type, 'AND');
  assert.ok(projected.explicitRules[9].conditionTree.children?.length === 2);
  assert.ok(projected.explicitRules[9].searchableValues.includes('second.nested.test'), 'non-first nested leaf searchable');
  assert.ok(projected.explicitRules[9].searchableValues.includes('53'), 'deep NOT leaf searchable');

  // DNS and unknown actions never masquerade as direct or proxy
  assert.equal(projected.explicitRules[10].policy, 'dns', 'dns action stays policy=dns');
  assert.equal(projected.explicitRules[11].policy, 'other', 'unknown action stays policy=other');

  // Missing condition never masquerades as MATCH / final
  assert.equal(projected.explicitRules[12].type, 'UNKNOWN');
  assert.equal(projected.explicitRules[12].isFinal, false);
  assert.ok(projected.explicitRules[12].diagnostic);

  // Explicit `any` is catch-all but NOT route.final
  assert.equal(projected.explicitRules[13].type, 'MATCH');
  assert.equal(projected.explicitRules[13].isCatchAll, true);
  assert.equal(projected.explicitRules[13].isFinal, false);

  const finalRule = projected.finalRule;
  assert.equal(finalRule.type, 'MATCH');
  assert.equal(finalRule.isFinal, true);
  assert.equal(finalRule.order, 15);
  assert.equal(finalRule.outbound, 'Proxy');

  // 1b. Inactive profile MUST NEVER fall back to configs[0]
  const inactiveOnly = rulesProj.projectActiveProfileRules({
    configs: [{ ...fullConfig, active: false }],
    activeProfile: { id: 'cfg-sub-1', name: '主订阅配置', preserveRules: true, active: false },
    ruleSets: builtinRuleSets,
  });
  assert.equal(inactiveOnly.sourceKind, 'no-active-profile', 'inactive config must never masquerade as active');
  assert.equal(inactiveOnly.hasAnyProfile, true);
  assert.equal(inactiveOnly.rules.length, 0);

  // 1c. Active profile with missing/invalid content reports profile-unreadable, not 0 rules
  const unreadable = rulesProj.projectActiveProfileRules({
    configs: [{ ...fullConfig, content: null }],
    ruleSets: builtinRuleSets,
  });
  assert.equal(unreadable.sourceKind, 'profile-unreadable');

  // 1d. Pure final and all-disabled + final behave identically
  const pureFinal = rulesProj.projectActiveProfileRules({
    configs: [{ ...fullConfig, content: { route: { rules: [], final: { type: 'route', outbound: 'Proxy' } } } }],
    ruleSets: builtinRuleSets,
  });
  const allDisabledFinal = rulesProj.projectActiveProfileRules({
    configs: [
      {
        ...fullConfig,
        content: {
          route: {
            rules: [{ enabled: false, condition: { type: 'domain', values: ['a.com'] }, action: { type: 'direct' } }],
            final: { type: 'route', outbound: 'Proxy' },
          },
        },
      },
    ],
    ruleSets: builtinRuleSets,
  });
  assert.equal(pureFinal.sourceKind, 'profile-empty-rules');
  assert.equal(allDisabledFinal.sourceKind, 'profile-empty-rules');
  assert.equal(pureFinal.explicitRules.length, 0);
  assert.equal(allDisabledFinal.explicitRules.length, 0);
  assert.equal(pureFinal.finalRule?.outbound, 'Proxy');
  assert.equal(allDisabledFinal.finalRule?.outbound, 'Proxy');

  // 1e. Stable detail binding rejects stale snapshot or switched profile (never silently swaps to new #1)
  const firstRule = projected.explicitRules[0];
  assert.equal(
    rulesProj.resolveRuleDetailBinding(projected, {
      ruleKey: firstRule.ruleKey,
      profileId: projected.profileId,
      snapshotRevision: projected.snapshotRevision,
    }).status,
    'matched',
  );
  const reorderedProjection = rulesProj.projectActiveProfileRules({
    configs: [
      {
        ...fullConfig,
        content: {
          route: {
            ...fullConfig.content.route,
            rules: [
              { condition: { type: 'domain', values: ['inserted-first.example'] }, action: { type: 'direct' } },
              ...fullConfig.content.route.rules,
            ],
          },
        },
      },
    ],
    ruleSets: builtinRuleSets,
  });
  assert.equal(
    rulesProj.resolveRuleDetailBinding(reorderedProjection, {
      ruleKey: firstRule.ruleKey,
      profileId: projected.profileId,
      snapshotRevision: projected.snapshotRevision,
    }).status,
    'stale',
    'rule detail must report stale when snapshot revision changes instead of showing another rule',
  );

  // Target policy group matches strictly by rawOutbound (never localized label)
  assert.equal(
    rulesProj.resolveTargetPolicyGroup(projected.explicitRules[4], [{ name: '直连', kind: 'SELECTOR', selected: 'DIRECT', lastProbeAtMs: 0, members: ['DIRECT'] }]),
    null,
    'direct rule must never falsely bind to a group named 直连 by display label',
  );

  // 2. preserveRules === false must NEVER masquerade builtin rule sets as active subscription rules
  const strippedConfig = {
    ...fullConfig,
    id: 'cfg-no-rules',
    preserveRules: false,
    content: { route: { final: { type: 'route', outbound: '自动选择' } } },
  };
  const noPreserve = rulesProj.projectActiveProfileRules({
    configs: [strippedConfig],
    activeProfile: { id: 'cfg-no-rules', name: '无规则配置', preserveRules: false, active: true },
    ruleSets: builtinRuleSets,
  });
  assert.equal(noPreserve.sourceKind, 'preserve-rules-disabled');
  assert.equal(noPreserve.preserveRules, false);
  assert.equal(noPreserve.rules.length, 0, 'preserveRules=false must yield 0 subscription route rules');
  assert.equal(noPreserve.finalOutbound, '自动选择');
  assert.equal(noPreserve.clientDefaultRuleSets.length, 3);
  assert.equal(noPreserve.clientDefaultRuleSets[1].entryCount, 111868, 'clientDefaultRuleSets uses real artifact.entryCount');

  // 3. Large rule sets (>250 rules) must NEVER be silently truncated at 60
  const largeRules = Array.from({ length: 260 }, (_, idx) => ({
    condition: { type: 'domain', values: [`service-${idx}.example.com`] },
    action: { type: 'route', outbound: idx % 3 === 0 ? 'direct' : 'Proxy' },
  }));
  const largeProjected = rulesProj.projectActiveProfileRules({
    configs: [
      {
        ...fullConfig,
        id: 'cfg-large',
        content: {
          route: {
            rules: largeRules,
            final: { type: 'route', outbound: 'Proxy' },
          },
        },
      },
    ],
    activeProfile: { id: 'cfg-large', name: '大型订阅', preserveRules: true, active: true },
    ruleSets: builtinRuleSets,
  });
  assert.equal(largeProjected.explicitRuleCount, 260);
  assert.equal(largeProjected.rules.length, 261, 'all 260 rules + final MATCH preserved without 60-item silent truncation');
  assert.equal(largeProjected.explicitRules[259].order, 260);
  assert.equal(largeProjected.finalRule?.type, 'MATCH');

  // 4. Filter projected rules by policy & search query (including nested leaves & second rule_set tag)
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'direct', '').length, 3);
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'reject', '').length, 2);
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'dns', '').length, 1);
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'other', '').length, 1);
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'all', 'chatgpt.com').length, 1);
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'all', 'second.nested.test').length, 1);
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'all', 'AI-Suite').length, 2);
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'all', 'DOMAIN-SUFFIX').length >= 1, true);
  assert.equal(rulesProj.filterProjectedRules(projected.explicitRules, 'all', '规则集').length, 2);
  assert.equal(rulesProj.formatRuleTypeLabel('DOMAIN'), '精确域名');
  assert.equal(rulesProj.formatRuleTypeLabel('DOMAIN-SUFFIX'), '域名后缀');
  assert.equal(rulesProj.formatRuleTypeLabel('RULE-SET'), '规则集');

  // 4b. Effective policy resolution follows real policy group selections (fixing 直连 0 / 代理 52 distortion)
  const realSubConfig = {
    ...fullConfig,
    id: 'cfg-real-sub',
    content: {
      route: {
        rule_sets: [
          { tag: 'geosite_tencent', path: '/tmp/tencent.zrs' },
          { tag: 'awavenue_ads', path: '/tmp/ads.zrs' },
          { tag: 'geosite_google_gemini', path: '/tmp/gemini.zrs' },
        ],
        rules: [
          { condition: { type: 'rule_set', tag: 'geosite_tencent' }, action: { type: 'route', outbound: '🎯 全球直连' } },
          { condition: { type: 'domain', values: ['10086.cn', '10010.com'] }, action: { type: 'route', outbound: '🎯 全球直连' } },
          { condition: { type: 'rule_set', tag: 'awavenue_ads' }, action: { type: 'route', outbound: '🛡️ 广告拦截' } },
          { condition: { type: 'domain_exact', values: ['ton.local.twitter.com'] }, action: { type: 'reject' } },
          { condition: { type: 'domain', values: ['apple.com'] }, action: { type: 'route', outbound: '🍎 Apple 服务' } },
          { condition: { type: 'rule_set', tag: 'geosite_google_gemini' }, action: { type: 'route', outbound: '🧠 Antigravity / Google AI' } },
        ],
        final: { type: 'route', outbound: '🐟 漏网之鱼' },
      },
    },
  };
  const realSubProjected = rulesProj.projectActiveProfileRules({
    configs: [realSubConfig],
    activeProfile: { id: 'cfg-real-sub', name: '真实订阅', preserveRules: true, active: true },
  });
  const realSubGroups = [
    { name: '🎯 全球直连', kind: 'SELECTOR', selected: 'DIRECT', lastProbeAtMs: 0, members: ['DIRECT', '🚀 节点选择'] },
    { name: '🛡️ 广告拦截', kind: 'SELECTOR', selected: 'REJECT', lastProbeAtMs: 0, members: ['REJECT', 'DIRECT'] },
    { name: '🍎 Apple 服务', kind: 'SELECTOR', selected: 'DIRECT', lastProbeAtMs: 0, members: ['DIRECT', '🚀 节点选择'] },
    { name: '🧠 Antigravity / Google AI', kind: 'SELECTOR', selected: '🤖 AI 干净美区', lastProbeAtMs: 0, members: ['🤖 AI 干净美区'] },
    { name: '🤖 AI 干净美区', kind: 'SELECTOR', selected: '🇺🇸 硅谷洁净 02', lastProbeAtMs: 0, members: ['🇺🇸 硅谷洁净 02'] },
    { name: '🐟 漏网之鱼', kind: 'SELECTOR', selected: '🚀 节点选择', lastProbeAtMs: 0, members: ['🚀 节点选择'] },
  ];
  const realSubCounts = rulesProj.countProjectedRulesByPolicy(realSubProjected.explicitRules, realSubGroups);
  assert.deepEqual(realSubCounts, { total: 6, auto: 1, direct: 3, reject: 2, dns: 0, other: 0 });

  const tencentResolved = rulesProj.resolveRuleEffectivePolicy(realSubProjected.explicitRules[0], realSubGroups);
  assert.equal(tencentResolved.effectivePolicy, 'direct');
  assert.equal(tencentResolved.outboundDisplayName, '全球直连');
  assert.equal(tencentResolved.listOutboundLabel, '全球直连');
  assert.equal(tencentResolved.selectedOutboundLabel, '直连');

  const adsResolved = rulesProj.resolveRuleEffectivePolicy(realSubProjected.explicitRules[2], realSubGroups);
  assert.equal(adsResolved.effectivePolicy, 'reject');
  assert.equal(adsResolved.outboundDisplayName, '广告拦截');
  assert.equal(adsResolved.listOutboundLabel, '广告拦截');
  assert.equal(adsResolved.selectedOutboundLabel, '拒绝');

  const appleResolved = rulesProj.resolveRuleEffectivePolicy(realSubProjected.explicitRules[4], realSubGroups);
  assert.equal(appleResolved.effectivePolicy, 'direct');
  assert.equal(appleResolved.outboundDisplayName, 'Apple 服务');
  assert.equal(appleResolved.listOutboundLabel, 'Apple 服务 · 直连');

  const geminiResolved = rulesProj.resolveRuleEffectivePolicy(realSubProjected.explicitRules[5], realSubGroups);
  assert.equal(geminiResolved.effectivePolicy, 'auto');
  assert.equal(geminiResolved.outboundDisplayName, 'Antigravity / Google AI');
  assert.equal(geminiResolved.selectedOutboundLabel, 'AI 干净美区');
  assert.equal(geminiResolved.leafOutboundLabel, '硅谷洁净 02');

  // Reverse override: if user switches 🎯 全球直连 to a proxy node, it must honestly classify as proxy ('auto')
  const overriddenGroups = realSubGroups.map((g) =>
    g.name === '🎯 全球直连' ? { ...g, selected: '🇭🇰 香港 01' } : g,
  );
  const overriddenTencent = rulesProj.resolveRuleEffectivePolicy(realSubProjected.explicitRules[0], overriddenGroups);
  assert.equal(overriddenTencent.effectivePolicy, 'auto');
  assert.equal(overriddenTencent.selectedOutboundLabel, '香港 01');
  assert.equal(rulesProj.filterProjectedRules(realSubProjected.explicitRules, 'direct', '', realSubGroups).length, 3);
  assert.equal(rulesProj.filterProjectedRules(realSubProjected.explicitRules, 'reject', '', realSubGroups).length, 2);
  assert.equal(rulesProj.filterProjectedRules(realSubProjected.explicitRules, 'all', 'RULE-SET', realSubGroups).length, 3);
  assert.equal(rulesProj.filterProjectedRules(realSubProjected.explicitRules, 'all', '直连', realSubGroups).length, 3);

  // 5. Policy Group 2-column card projection + computeGroupImpactScope + primary exit pinning
  const sampleNodes = [
    { id: 'n1', tag: '🇭🇰 香港 01', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 72, alive: true, groups: ['Proxy'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [] },
    { id: 'n2', tag: '🇯🇵 日本 01', protocol: 'Trojan', transport: 'TCP', security: 'TLS', delayMs: 680, alive: true, groups: ['Proxy'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [] },
    { id: 'n3', tag: '🇺🇸 美国 01', protocol: 'SS', transport: 'TCP', security: '', delayMs: -1, alive: false, probeErrorKind: 'timeout', groups: ['Proxy'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [] },
    { id: 'n4', tag: '🇸🇬 新加坡 01', protocol: 'VLESS', transport: 'WS', security: 'TLS', delayMs: null, alive: true, groups: ['Unprobed'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [] },
  ];
  const sampleGroups = [
    { name: 'OpenAI', kind: 'SELECTOR', selected: 'Proxy', lastProbeAtMs: 1000, members: ['Proxy', '🇯🇵 日本 01', '🇺🇸 美国 01'] },
    { name: 'Apple', kind: 'SELECTOR', selected: 'DIRECT', lastProbeAtMs: 0, members: ['DIRECT', '🇸🇬 新加坡 01'] },
    { name: 'YouTube', kind: 'FALLBACK', selected: 'Proxy', lastProbeAtMs: 1000, members: ['Proxy', '🇯🇵 日本 01'] },
    { name: 'GitHub', kind: 'SELECTOR', selected: '🇺🇸 美国 01', lastProbeAtMs: 1000, members: ['🇺🇸 美国 01'] },
    { name: 'Unprobed', kind: 'SELECTOR', selected: '🇸🇬 新加坡 01', lastProbeAtMs: 0, members: ['🇸🇬 新加坡 01'] },
    { name: 'Proxy', kind: 'URLTEST', selected: '🇭🇰 香港 01', lastProbeAtMs: 1000, members: ['🇭🇰 香港 01', '🇯🇵 日本 01', '🇺🇸 美国 01'] },
  ];
  const groupCards = rulesProj.projectPolicyGroupCards({
    groups: sampleGroups,
    nodes: sampleNodes,
    rulesProjection: projected,
    isGroupProbing: (name) => name === 'YouTube',
  });
  // route.final group Proxy is pinned to index 0 with isPrimaryExit=true and impact summary
  assert.equal(groupCards[0].name, 'Proxy', 'route.final primary exit group pinned to top');
  assert.equal(groupCards[0].isPrimaryExit, true);
  assert.equal(groupCards[0].kindLabel, '自动测速');
  assert.equal(groupCards[0].memberSummary, '2/3');
  assert.equal(groupCards[0].latencyText, '72ms');
  assert.equal(groupCards[0].latencyTone, 'ok');
  assert.deepEqual(groupCards[0].impact.dependentGroups, ['OpenAI', 'YouTube']);
  assert.match(groupCards[0].impact.summaryText, /主出口：同步影响兜底流量.*2 个联动分组（OpenAI、YouTube）/);

  assert.equal(groupCards[1].name, 'OpenAI');
  assert.equal(groupCards[1].isPrimaryExit, false);
  assert.equal(groupCards[1].kindLabel, '手动选择');
  assert.equal(groupCards[1].memberSummary, '2/3', 'nested Proxy subgroup counts as available');
  assert.equal(groupCards[1].selectedLabel, 'Proxy');
  assert.equal(groupCards[1].latencyText, '72ms', 'resolves nested subgroup selected leaf latency');
  assert.deepEqual(groupCards[1].icon, { kind: 'app', appId: 'openai' });
  assert.match(groupCards[1].impact.summaryText, /仅影响命中 OpenAI 的 1 条规则（openai\.com、chatgpt\.com）/);

  assert.equal(groupCards[2].name, 'Apple');
  assert.equal(groupCards[2].memberSummary, '2 个节点', 'unprobed group shows N 个节点 honestly');
  assert.equal(groupCards[2].selectedLabel, '直连');
  assert.equal(groupCards[2].selectedKind, 'direct');
  assert.equal(groupCards[2].latencyText, '', 'built-in DIRECT hides meaningless dash');
  assert.equal(groupCards[2].latencyTone, 'none');
  assert.deepEqual(groupCards[2].icon, { kind: 'app', appId: 'apple' });

  assert.equal(groupCards[3].probing, true);
  assert.equal(groupCards[3].icon.kind, 'app');

  assert.equal(groupCards[4].latencyText, '超时');
  assert.equal(groupCards[4].latencyTone, 'bad');

  assert.equal(groupCards[5].name, 'Unprobed');
  assert.equal(groupCards[5].latencyText, '', 'unprobed group must omit meaningless dash pill');
  assert.equal(rulesProj.cleanPolicyGroupDisplayName('🍎 Apple 服务'), 'Apple 服务');
  assert.equal(rulesProj.cleanPolicyGroupDisplayName('🧠 Antigravity / Google AI'), 'Antigravity / Google AI');
  assert.equal(rulesProj.cleanPolicyGroupDisplayName('🐟 漏网之鱼'), '漏网之鱼');

  // Filter policy groups (including 主出口 keyword)
  assert.equal(rulesProj.filterPolicyGroupCards(groupCards, 'openai').length, 1);
  assert.equal(rulesProj.filterPolicyGroupCards(groupCards, '直连').length, 1);
  assert.equal(rulesProj.filterPolicyGroupCards(groupCards, '故障转移').length, 1);
  assert.equal(rulesProj.filterPolicyGroupCards(groupCards, '主出口').length, 1);

  // Semantic icon resolver coverage:
  // - Exact APP/brand hits reuse connections/AppServiceIcon
  // - Unmatched names deterministically pick scene-appropriate fallback icons (stable across calls, varied across names)
  assert.deepEqual(rulesProj.resolvePolicyGroupIcon('Claude & Anthropic'), { kind: 'app', appId: 'anthropic' });
  assert.deepEqual(rulesProj.resolvePolicyGroupIcon('OpenAI'), { kind: 'app', appId: 'openai' });
  assert.deepEqual(rulesProj.resolvePolicyGroupIcon('Google'), { kind: 'app', appId: 'google' });
  assert.deepEqual(rulesProj.resolvePolicyGroupIcon('Microsoft'), { kind: 'app', appId: 'microsoft' });
  assert.deepEqual(rulesProj.resolvePolicyGroupIcon('Telegram'), { kind: 'app', appId: 'telegram' });
  assert.deepEqual(rulesProj.resolvePolicyGroupIcon('香港专线').kind, 'region');

  const aiIcon = rulesProj.resolvePolicyGroupIcon('AI 干净美区');
  assert.equal(aiIcon.kind, 'scene');
  assert.equal(aiIcon.scene, 'ai');
  assert.deepEqual(aiIcon, rulesProj.resolvePolicyGroupIcon('AI 干净美区'), 'scene icon must be deterministic');

  const socialIcon = rulesProj.resolvePolicyGroupIcon('社交软件');
  assert.equal(socialIcon.kind, 'scene');
  assert.equal(socialIcon.scene, 'social');

  const devIcon = rulesProj.resolvePolicyGroupIcon('开发工具');
  assert.equal(devIcon.kind, 'scene');
  assert.equal(devIcon.scene, 'dev');

  const genericGlyphs = new Set(
    ['备用池 A', '实验线路 B', '工作专属 C', '神秘入口 D', '日常分流 E', '自定义通道 F'].map((label) => {
      const resolved = rulesProj.resolvePolicyGroupIcon(label);
      assert.equal(resolved.kind, 'scene');
      assert.equal(resolved.scene, 'generic');
      return `${resolved.glyph}:${resolved.toneIndex}`;
    }),
  );
  assert.ok(genericGlyphs.size >= 3, 'unmatched custom groups should receive varied deterministic scene icons');

  // Shared AppServiceIcon matcher coverage on Connections as well
  const stageModForIcons = await import('../src/lib/features/mobile-v2/connections-stage.ts');
  assert.equal(stageModForIcons.resolveConnectionAppIdentity({ host: 'chatgpt.com' }).cardIconId, 'openai');
  assert.equal(stageModForIcons.resolveConnectionAppIdentity({ host: 'claude.ai' }).cardIconId, 'anthropic');
  assert.equal(stageModForIcons.resolveConnectionAppIdentity({ host: 'x.com' }).cardIconId, 'x');
  assert.equal(
    stageModForIcons.resolveConnectionAppIdentity({ host: 'youtube.com', processName: 'com.google.android.youtube' }).stageIconId,
    'youtube',
  );

  // 6. Component & state source contracts (Groups 1, 2, 3)
  const rulesViewSrc = readFileSync('src/lib/components/mobile-v2/rules/RulesView.svelte', 'utf8');
  const ruleDetailSrc = readFileSync('src/lib/components/mobile-v2/rules/RuleDetailView.svelte', 'utf8');
  const groupIconSrc = readFileSync('src/lib/components/mobile-v2/rules/PolicyGroupIcon.svelte', 'utf8');
  const groupDetailSrc = readFileSync('src/lib/components/mobile-v2/nodes/GroupDetailView.svelte', 'utf8');
  const bottomNavSrc = readFileSync('src/lib/components/mobile-v2/shared/FloatingBottomNav.svelte', 'utf8');

  // Bottom nav keeps 4 tabs untouched
  assert.match(bottomNavSrc, /id:\s*'home'/);
  assert.match(bottomNavSrc, /id:\s*'nodes'/);
  assert.match(bottomNavSrc, /id:\s*'connections'/);
  assert.match(bottomNavSrc, /id:\s*'settings'/);

  // RulesView contracts: persisted view state, segmented tokens, WCAG AA counts, no double ring, no hardcoded latency hex
  assert.match(rulesViewSrc, /mobileApp\.getRulesViewState\(routeKey\)/);
  assert.match(rulesViewSrc, /mobileApp\.saveRulesViewState\(routeKey/);
  assert.match(rulesViewSrc, /shadow-\(--m-chip-shadow\)/);
  assert.match(rulesViewSrc, /w-full min-w-0 flex-col items-stretch justify-between gap-2\.5 overflow-hidden/);
  assert.match(rulesViewSrc, /flex w-full min-w-0 items-start justify-between gap-2/);
  assert.match(rulesViewSrc, /flex w-full min-w-0 items-center justify-between gap-1\.5/);
  assert.match(rulesViewSrc, /\{card\.displayName\}/);
  assert.doesNotMatch(rulesViewSrc, /opacity-85/, 'active tab count must pass WCAG AA without opacity-85');
  assert.doesNotMatch(rulesViewSrc, /m-dark:ring-1/, 'policy cards must not double-ring dark card shadow');
  assert.doesNotMatch(rulesViewSrc, /bg-\[#E7F8EE\]|bg-\[#FFF3E0\]/, 'latency badges must use semantic tokens, not hardcoded hex');
  assert.match(rulesViewSrc, /主出口/);
  assert.match(rulesViewSrc, /bg-m-bg transition-shadow/);
  assert.match(rulesViewSrc, /resolveRuleEffectivePolicy\(/);
  assert.match(rulesViewSrc, /formatRuleTypeLabel\(/);
  assert.match(rulesViewSrc, /data-rule-policy=\{resolved\.effectivePolicy\}/);
  assert.match(rulesViewSrc, /px-8/);
  assert.match(rulesViewSrc, /ruleKey:\s*rule\.ruleKey/);
  assert.match(rulesViewSrc, /snapshotRevision:\s*projection\.snapshotRevision/);
  assert.match(rulesViewSrc, /尚无启用配置/);
  assert.match(rulesViewSrc, /默认兜底/);
  assert.doesNotMatch(rulesViewSrc, /真实生效|规则随当前配置下发|投影自/);

  // PolicyGroupIcon & shared AppServiceIcon contracts:
  // All APP/brand icons live in connections/AppServiceIcon.svelte; PolicyGroupIcon delegates with zero duplicate <svg>
  const appServiceIconSrc = readFileSync('src/lib/components/mobile-v2/connections/AppServiceIcon.svelte', 'utf8');
  assert.match(groupIconSrc, /<AppServiceIcon id=\{resolved\.appId\} \{size\} tile \/>/);
  assert.match(groupIconSrc, /<RegionBadge \{name\}/, 'PolicyGroupIcon must reuse shared RegionBadge for region tiles');
  assert.doesNotMatch(groupIconSrc, /<svg\b/, 'PolicyGroupIcon must reuse AppServiceIcon instead of duplicating inline APP SVGs');
  assert.doesNotMatch(appServiceIconSrc, /#F4F4F5/, 'OpenAI dark icon must not render a harsh white tile');
  assert.doesNotMatch(appServiceIconSrc, /#2D5BE3/, 'Apple icon must not clash with primary interactive blue');
  assert.doesNotMatch(appServiceIconSrc, /(?:^|[\s"'`])dark:/m, 'AppServiceIcon must never use Tailwind dark:');
  assert.doesNotMatch(appServiceIconSrc, /<style\b/, 'AppServiceIcon must never contain <style>');

  // RuleDetailView contracts: stale guard, prominent target card, tap-to-copy, live effective outbound, no raw emoji duplication
  assert.match(ruleDetailSrc, /resolveRuleDetailBinding\(/);
  assert.match(ruleDetailSrc, /resolveRuleEffectivePolicy\(/);
  assert.match(ruleDetailSrc, /formatRuleTypeLabel\(/);
  assert.match(ruleDetailSrc, /当前出站：/);
  assert.match(ruleDetailSrc, /规则已变更，请返回列表查看/);
  assert.match(ruleDetailSrc, /data-rule-target-card=""/);
  assert.match(ruleDetailSrc, /copyConditionValue\(/);
  assert.match(ruleDetailSrc, /min-w-\[20px\]/);
  assert.doesNotMatch(ruleDetailSrc, /\{rule\.outbound\}/, 'RuleDetailView must display emoji-stripped resolvedPolicy.outboundDisplayName');
  assert.doesNotMatch(ruleDetailSrc, /保留订阅规则|\(route\)|投影自|hitCount|recentFlow|规则来自当前生效配置/);

  // GroupDetailView contracts: impact scope row inside top overview card
  assert.match(groupDetailSrc, /computeGroupImpactScope\(/);
  assert.match(groupDetailSrc, /data-group-impact-scope=""/);
  assert.match(groupDetailSrc, /影响范围/);

  // state.svelte.ts uses explicitActiveProfile + single-flight sequence guard for rules projection
  assert.match(stateSrc, /explicitActiveProfile/);
  assert.match(stateSrc, /rulesRefreshSeq/);
  assert.match(stateSrc, /projectActiveProfileRules\(/);
  assert.doesNotMatch(stateSrc, /ruleRes\.value\.slice\(0,\s*60\)/);
  assert.doesNotMatch(stateSrc, /type:\s*'RULE-SET'/);

  // Zero dark:, zero <style>, zero external URLs, zero competitor brand names across rules files
  for (const [name, src] of [
    ['RulesView.svelte', rulesViewSrc],
    ['RuleDetailView.svelte', ruleDetailSrc],
    ['PolicyGroupIcon.svelte', groupIconSrc],
    ['GroupDetailView.svelte', groupDetailSrc],
    ['rules-projection.ts', readFileSync('src/lib/features/mobile-v2/rules-projection.ts', 'utf8')],
  ]) {
    assert.doesNotMatch(src, /(?:^|[\s"'`])dark:/m, `${name} must never use Tailwind dark:`);
    assert.doesNotMatch(src, /<style\b/, `${name} must never contain <style>`);
    assert.doesNotMatch(src, /https?:\/\//i, `${name} must never embed external URLs`);
    assert.doesNotMatch(src, /\b(clash|karing|zashboard)\b/i, `${name} must not mention competitor brands`);
  }
});

test('Three-tier dynamic brand icons (A1 400-600 catalog, Android installedApps Tier 1, unified Tier 3 fallback alignment)', async () => {
  const brandMod = await import('../src/lib/features/mobile-v2/brand-icons.ts');
  const dataMod = await import('../src/lib/features/mobile-v2/brand-icons-data.ts');
  const stageMod = await import('../src/lib/features/mobile-v2/connections-stage.ts');
  const trafficMod = await import('../src/lib/features/mobile-v2/traffic-stats.ts');
  const rulesProj = await import('../src/lib/features/mobile-v2/rules-projection.ts');

  // 1. Offline A1 catalog size, trademark patches, and strict zero-URL hygiene
  const simpleIconCount = Object.keys(dataMod.BRAND_ICONS).length;
  assert.ok(
    simpleIconCount >= 400 && simpleIconCount <= 600,
    `A1 simple-icons index must hold 400-600 brands, got ${simpleIconCount}`,
  );
  assert.ok(
    brandMod.TOTAL_OFFLINE_BRAND_COUNT > simpleIconCount,
    'total offline brand count must include built-in trademark gap patches',
  );
  for (const patched of ['openai', 'microsoft', 'amazon', 'disney', 'linkedin', 'adobe', 'slack', 'crypto']) {
    const entry = brandMod.getBrandIconEntry(patched);
    assert.ok(entry && entry.path.length > 10, `trademark patch "${patched}" must resolve`);
  }

  // 2. Dynamic Tier-2 host & policy-group resolution across newly added global & domestic brands
  for (const [host, expected] of [
    ['api.bilibili.com', 'bilibili'],
    ['b23.tv', 'bilibili'],
    ['www.tiktok.com', 'tiktok'],
    ['v16.tiktokcdn.com', 'tiktok'],
    ['store.steampowered.com', 'steam'],
    ['chat.deepseek.com', 'deepseek'],
    ['www.reddit.com', 'reddit'],
    ['hub.docker.com', 'docker'],
    ['www.paypal.com', 'paypal'],
    ['open.spotify.com', 'spotify'],
    ['www.netflix.com', 'netflix'],
    ['gateway.discord.gg', 'discord'],
    ['mp.weixin.qq.com', 'wechat'],
    ['www.disneyplus.com', 'disney'],
    ['www.linkedin.com', 'linkedin'],
    ['creativecloud.adobe.com', 'adobe'],
    ['app.slack.com', 'slack'],
    ['www.binance.com', 'binance'],
    ['www.okx.com', 'okx'],
    ['www.coinbase.com', 'coinbase'],
  ]) {
    assert.equal(brandMod.resolveBrandIconFromHost(host), expected, `host ${host} -> ${expected}`);
  }
  assert.equal(brandMod.resolveBrandIconFromHost('cdn.example.net'), null);
  assert.equal(brandMod.resolveBrandIconFromHost('192.168.1.1'), null);

  for (const [groupName, expected] of [
    ['📺 Bilibili 港澳台', 'bilibili'],
    ['🎵 TikTok 国际', 'tiktok'],
    ['🎮 Steam 商店', 'steam'],
    ['DeepSeek API', 'deepseek'],
    ['Reddit 社区', 'reddit'],
    ['Docker 镜像', 'docker'],
    ['PayPal 支付', 'paypal'],
    ['Spotify 音乐', 'spotify'],
    ['Netflix 奈飞', 'netflix'],
    ['Discord 语音', 'discord'],
    ['WeChat 微信', 'wechat'],
    ['Disney+ 港澳', 'disney'],
    ['Binance 币安', 'binance'],
  ]) {
    assert.deepEqual(
      rulesProj.resolvePolicyGroupIcon(groupName),
      { kind: 'app', appId: expected },
      `policy group "${groupName}" -> ${expected}`,
    );
  }

  // 3. Auto WCAG luminance & contrast calculator (achromatic -> neutral; chromatic -> distinct light/dark tones)
  const neutralTone = brandMod.computeBrandToneStyle('000000');
  assert.equal(neutralTone.isNeutral, true, 'pure black brand must use neutral theme-adaptive surface');
  const darkBlueTone = brandMod.computeBrandToneStyle('00457C');
  assert.equal(darkBlueTone.isNeutral, false);
  assert.notEqual(darkBlueTone.lightFg, darkBlueTone.darkFg, 'deep blue brand must lighten for dark mode');
  assert.match(darkBlueTone.lightBg, /^color-mix\(/);
  assert.match(darkBlueTone.darkBg, /^color-mix\(/);

  // 4. Tier 1 Android native installedAppsByPackage takes precedence without hardcoding any package list
  const fakeNativeIcon = 'data:image/webp;base64,UklGRh4AAABXRUJQVlA4TBEAAAAvAAAAAAfQ//73v/+BiOh/AAA=';
  const installedMap = new Map([
    [
      'com.cmbchina.ccd.pluto.cmbActivity'.toLowerCase(),
      {
        packageName: 'com.cmbchina.ccd.pluto.cmbActivity',
        label: '掌上生活',
        isSystem: false,
        iconDataUrl: fakeNativeIcon,
      },
    ],
  ]);
  const bankConn = {
    flowId: 'f-native-1',
    host: 'api.cmbchina.com',
    port: 443,
    protocol: 'TCP',
    processName: 'com.cmbchina.ccd.pluto.cmbActivity',
    matchedRule: 'DIRECT',
    outboundGroup: 'DIRECT',
    outboundNode: 'DIRECT',
    isDirect: true,
    downloadBytes: 24_000,
    uploadBytes: 6_000,
    durationSec: 12,
  };
  const bankIdentity = stageMod.resolveConnectionAppIdentity(bankConn, installedMap);
  assert.equal(bankIdentity.processLabel, '掌上生活');
  assert.equal(bankIdentity.stageLabel, '掌上生活');
  assert.equal(bankIdentity.nativeIconUrl, fakeNativeIcon);
  const bankSummaries = stageMod.buildAppConnectionSummaries([bankConn], 'latest', 'desc', installedMap);
  assert.equal(bankSummaries[0].label, '掌上生活');
  assert.equal(bankSummaries[0].nativeIconUrl, fakeNativeIcon);
  const bankTraffic = trafficMod.buildAppTrafficDistribution([bankConn], 'today', installedMap);
  assert.equal(bankTraffic[0].label, '掌上生活');
  assert.equal(bankTraffic[0].nativeIconUrl, fakeNativeIcon);

  // 5. Tier 3 deterministic fallback visuals (IP -> server, unknown host -> deterministic initial, never fabricating processLabel)
  const ipFallback = brandMod.resolveConnectionFallbackVisual('1.1.1.1', 'host:1.1.1.1');
  assert.equal(ipFallback.kind, 'ip');
  const domainFallback = brandMod.resolveConnectionFallbackVisual('cdn.example.net', 'host:example.net');
  assert.equal(domainFallback.kind, 'initial');
  assert.equal(domainFallback.glyph, 'C');
  assert.deepEqual(
    domainFallback,
    brandMod.resolveConnectionFallbackVisual('cdn.example.net', 'host:example.net'),
    'fallback visual must be deterministic',
  );

  // 6. Store, view & data hygiene contracts
  assert.match(stateSrc, /installedAppsByPackage\s*=\s*\$derived\.by\(/);
  assert.match(stateSrc, /ensureInstalledAppsLoaded\(\)/);
  const connectionsViewSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionsView.svelte', 'utf8');
  const requestCardSrc = readFileSync('src/lib/components/mobile-v2/connections/ConnectionRequestCard.svelte', 'utf8');
  const appIconSrc = readFileSync('src/lib/components/mobile-v2/connections/AppServiceIcon.svelte', 'utf8');
  const brandIconsSrc = readFileSync('src/lib/features/mobile-v2/brand-icons.ts', 'utf8');
  const brandDataSrc = readFileSync('src/lib/features/mobile-v2/brand-icons-data.ts', 'utf8');

  assert.match(connectionsViewSrc, /mobileApp\.ensureInstalledAppsLoaded\(\)/);
  assert.match(connectionsViewSrc, /nativeIconUrl=\{group\.nativeIconUrl\}/);
  assert.match(requestCardSrc, /nativeIconUrl=\{identity\.nativeIconUrl\}/);
  assert.match(appIconSrc, /data-icon-tier="native"/);
  assert.match(appIconSrc, /data-icon-tier="brand"/);
  assert.match(appIconSrc, /data-icon-tier="fallback"/);

  for (const [name, src] of [
    ['brand-icons.ts', brandIconsSrc],
    ['brand-icons-data.ts', brandDataSrc],
    ['AppServiceIcon.svelte', appIconSrc],
  ]) {
    assert.doesNotMatch(src, /(?:^|[\s"'`])dark:/m, `${name} must never use Tailwind dark:`);
    assert.doesNotMatch(src, /<style\b/, `${name} must never contain <style>`);
    assert.doesNotMatch(src, /https?:\/\//i, `${name} must remain 100% offline with zero external URLs`);
    assert.doesNotMatch(src, /\b(clash|karing|zashboard)\b/i, `${name} must not mention competitor brands`);
  }

  // 7. Performance optimization contracts: W3C arc-safe path compaction, batch rule resolver parity, and inactive-tab gating
  const { compactSvgPath } = await import('./build-brand-icons.mjs');
  assert.equal(
    compactSvgPath('M0 0a1.500 1.500 0 011.500 1.500L3.456 -2.345z'),
    'M0 0a1.5 1.5 0 0 1 1.5 1.5L3.46-2.35z',
    'compactSvgPath must preserve compact arc binary flags (01 -> 0 1) while rounding coordinates safely',
  );
  const sampleGroups = [
    { name: '🚀 节点选择', kind: 'selector', selected: '🇭🇰 香港 01', members: ['🇭🇰 香港 01', 'DIRECT'] },
    { name: '🎯 全球直连', kind: 'selector', selected: 'DIRECT', members: ['DIRECT'] },
  ];
  const sampleRule = {
    ruleKey: 'perf-r1',
    index: 0,
    type: 'DOMAIN-SUFFIX',
    match: 'example.com',
    primaryMatch: 'example.com',
    extraCount: 0,
    values: ['example.com'],
    searchableValues: ['example.com'],
    outbound: '🎯 全球直连',
    rawOutbound: '🎯 全球直连',
    policy: 'auto',
    actionType: 'route',
    isFinal: false,
  };
  const batchResolver = rulesProj.createRulePolicyResolver(sampleGroups);
  assert.deepEqual(
    batchResolver(sampleRule),
    rulesProj.resolveRuleEffectivePolicy(sampleRule, sampleGroups),
    'createRulePolicyResolver must produce identical output to resolveRuleEffectivePolicy',
  );
  assert.match(connectionsViewSrc, /filterMode === 'app'\s*\?/);
  assert.match(connectionsViewSrc, /filterMode === 'rule'\s*\?/);
  assert.match(connectionsViewSrc, /filterMode === 'request'\s*\?/);
  const trafficStatsSrc = readFileSync('src/lib/components/mobile-v2/home/TrafficStatsView.svelte', 'utf8');
  assert.match(trafficStatsSrc, /dimension === 'node'\s*\?/);
  assert.match(trafficStatsSrc, /dimension === 'app'\s*\?/);
  assert.match(trafficStatsSrc, /dimension === 'rule'\s*\?/);
  const rulesViewPerfSrc = readFileSync('src/lib/components/mobile-v2/rules/RulesView.svelte', 'utf8');
  assert.match(rulesViewPerfSrc, /createRulePolicyResolver\(mobileApp\.groups\)/);
  const nodesViewPerfSrc = readFileSync('src/lib/components/mobile-v2/nodes/NodesView.svelte', 'utf8');
  assert.match(nodesViewPerfSrc, /ZH_CN_COLLATOR\.compare\(/);
});

test('Round 5: mobile list retains active rules and counts; inactive material is fetched by ID only on demand', async () => {
  const { projectActiveProfileRules } = await import('../src/lib/features/mobile-v2/rules-projection.ts');
  const { ProfileActivation } = await import('../src/lib/features/configuration/profile-activation.ts');
  const { default: ts } = await import('typescript');
  const calls = [];
  const full = ['active', 'archived'].map((id, index) => ({
    id, name: id, active: index === 0, kernel: 'zero', format: 'json',
    preserveRules: true, createdAtUnixMs: index + 1, updatedAtUnixMs: index + 10, capabilities: {},
    content: { route: { rules: [{
      condition: { type: 'domain', values: [`${id}.example.invalid`] },
      action: { type: 'direct' },
    }] } },
  }));
  const counts = { active: 2, archived: 1024 };
  const invoke = async (command, args) => {
    calls.push([command, args]);
    if (command === 'proxy_config_list') {
      return args?.activeContentOnly ? full.map(({ content, ...profile }) => ({
        ...profile, nodeCount: counts[profile.id], groupCount: 1,
        ...(profile.active ? { content } : {}),
      })) : structuredClone(full);
    }
    const target = full.find(({ id }) => id === args?.id);
    if (!target) throw new Error('profile not found');
    if (command === 'proxy_config_set_active') {
      for (const profile of full) profile.active = profile === target;
    } else {
      assert.equal(command, 'proxy_config_get');
    }
    return structuredClone(target);
  };
  const ports = {
    '@tauri-apps/api/core': { invoke },
    '$lib/features/configuration/profile-activation': { ProfileActivation },
    './core-events.svelte': { coreEvents: { start() {}, stop() {} } },
    './proxy-config-signal.svelte': { proxyConfigSignal: { revision: 0, markChanged() {} } },
    './rule-set-signal.svelte': { ruleSetSignal: { markChanged() {} } },
    './tun': { reconcileGuiTunRuntime: async () => {} },
  };
  const { outputText } = ts.transpileModule(readFileSync('src/lib/services/config.ts', 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  const api = {};
  new Function('require', 'exports', outputText)((specifier) => {
    assert.ok(Object.hasOwn(ports, specifier), `unexpected dependency ${specifier}`);
    return ports[specifier];
  }, api);

  const configs = await api.listProxyConfigsWithActiveContent();
  assert.deepEqual(calls, [['proxy_config_list', { activeContentOnly: true }]]);
  assert.equal(Object.hasOwn(configs[1], 'content'), false);
  const summary = helpers.mergeProxyConfigsWithSubscriptions({
    configs, subscriptions: [], previousProfiles: [], activeNodeCount: 99,
  });
  assert.deepEqual(summary.map(({ id, nodeCount, active }) => [id, nodeCount, active]),
    [['active', 2, true], ['archived', 1024, false]]);
  const fallback = helpers.mergeProxyConfigsWithSubscriptions({
    configs, subscriptions: null, previousProfiles: [{ ...summary[1], kind: 'subscription', nodeCount: 7 }],
    activeNodeCount: 99,
  });
  assert.equal(fallback[1].kind, 'subscription');
  assert.equal(fallback[1].nodeCount, 1024);
  const rules = projectActiveProfileRules({ configs });
  assert.equal(rules.profileId, 'active');
  assert.equal(rules.explicitRules[0].match, 'active.example.invalid');
  assert.equal(projectActiveProfileRules({ configs: [configs[1]] }).sourceKind, 'no-active-profile');

  assert.deepEqual(await api.listProxyConfigs(), full);
  assert.deepEqual(calls.at(-1), ['proxy_config_list', undefined]);
  assert.deepEqual(await api.getProxyConfig('archived'), full[1]);
  assert.deepEqual(calls.at(-1), ['proxy_config_get', { id: 'archived' }]);
  await assert.rejects(api.getProxyConfig('missing'), /profile not found/);
  assert.deepEqual(calls.at(-1), ['proxy_config_get', { id: 'missing' }]);
  await api.setActiveProxyConfig('archived');
  assert.deepEqual(calls.slice(-2), [
    ['proxy_config_get', { id: 'archived' }], ['proxy_config_set_active', { id: 'archived' }],
  ]);
  const switched = await api.listProxyConfigsWithActiveContent();
  assert.equal(Object.hasOwn(switched[0], 'content'), false);
  assert.equal(projectActiveProfileRules({ configs: switched }).explicitRules[0].match, 'archived.example.invalid');

  assert.equal((stateSrc.match(/listProxyConfigsWithActiveContent\(\)/g) ?? []).length, 2);
  assert.doesNotMatch(stateSrc, /listProxyConfigs\(\)/);
  assert.match(stateSrc, /getProxyConfig\(profile\.id\)/);
  const exportSrc = readFileSync('src/lib/components/mobile-v2/profiles/ProfileMoreSheet.svelte', 'utf8');
  assert.match(exportSrc, /const full = await getProxyConfig\(profileId\)/);
});
