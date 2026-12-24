<script lang="ts">
  import ProfessionalOverview from '$lib/components/overview/ProfessionalOverview.svelte';
  import TrafficChart from '$lib/components/TrafficChart.svelte';
  import { buildOverview, type OverviewInput } from '$lib/components/overview/model';
  import TunControl from '$lib/components/overview/TunControl.svelte';
  import { OverviewOperations } from '$lib/components/overview/operations.svelte';
  import type { OverviewActions } from '$lib/components/overview/types';
  import SystemProxyRecoveryDialog from '$lib/components/core/SystemProxyRecoveryDialog.svelte';
  import CoreStatusCard from '$lib/components/core/CoreStatusCard.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { store } from '$lib/services/store.svelte';
  import { onDestroy } from 'svelte';
  import { overviewData } from '$lib/services/overview-data.svelte';
  import { DEFAULT_OVERVIEW_WIDGETS, type OverviewWidgetId } from '$lib/features/overview-widgets/registry';
  const scenario = new URLSearchParams(window.location.search).get('mode');
  const now = Date.now();
  let input = $state<OverviewInput>({
    now, connectionAt: scenario === 'stale' ? now - 20000 : now, connectionError: null,
    connection: { state: 'connected', processState: scenario === 'stopped' || scenario === 'external' ? 'stopped' : 'running', coreAvailable: scenario !== 'stopped', healthy: scenario !== 'stopped', healthStatus: scenario === 'stopped' ? 'unknown' : 'healthy', forwardingReady: scenario === 'stopped' ? undefined : true, processPid: 321, startedAtUnixMs: now - 3800000, systemProxyEnabled: true, localProxyHost: '127.0.0.1', localProxyPort: 7890 },
    core: { coreState: 'running', version: '0.0.16-rc.202609051609', healthy: scenario !== 'stopped', healthStatus: scenario === 'stopped' ? 'unknown' : 'healthy', forwardingReady: scenario === 'stopped' ? undefined : true },
    tun: { key: 'tun', supported: true, enabled: true, state: 'running', healthy: scenario !== 'failure', desiredEnabled: true, name: 'tun0', mtu: 1500, addresses: ['10.66.0.1/24'], autoRoute: true, dualStack: true, strictRoute: false, dnsHijack: false, fakeIpEnabled: false, dnsHijackedQueries: 0, ipv4Egress: { availability: 'available', interface: 'eth0' }, ipv6Egress: { availability: 'available', interface: 'eth0' }, addressFamilyPolicy: 'prefer_ipv4', networkGeneration: 4, ipv6ToIpv4Fallbacks: 0, managedByConfig: false, lastError: scenario === 'failure' ? '默认路由已变化，出口恢复失败' : undefined },
    tunError: null, mode: { currentMode: 'rule', availableModes: ['rule', 'global', 'direct'] },
    selfTestAt: now, selfTest: { ready: true, blockingIssues: [], warningCount: 0, activeProxyConfigId: 'main', activeProxyConfigName: '日常网络配置', suggestedFlow: 'ready', checks: [{ key: 'control', status: 'pass', message: '控制接口已响应' }] },
    groups: [{ name: '自动选择', kind: 'urltest', selected: '新加坡 01', outbounds: [{ tag: '新加坡 01', type: 'vless', alive: true, delayMs: 38, lastCheckedUnixMs: now }] }, { name: '工作网络', kind: 'selector', selected: '日本 02', outbounds: [{ tag: '日本 02', type: 'trojan', alive: scenario !== 'failure', delayMs: 72, lastCheckedUnixMs: now }, { tag: '备用节点', type: 'trojan', alive: true, delayMs: 52, lastCheckedUnixMs: now }] }],
    groupsAt: scenario === 'policy-stale' ? now - 20000 : now,
  });
  if (scenario === 'global-target') input.mode = {currentMode:'global',globalOutbound:'独立 WireGuard',availableModes:['rule','global','direct']};
  if (scenario?.startsWith('unmanaged')) {
    Object.assign(input.connection!, {systemProxyEnabled:false,systemProxyActualEnabled:true,systemProxyHost:'127.0.0.1',systemProxyPort:7891});
    if (scenario === 'unmanaged-stopped') { input.connection!.coreAvailable=false; input.connection!.processState='stopped'; input.selfTest=null; }
  }
  if (scenario === 'tun-only-flags') {
    input.connection!.systemProxyEnabled = false;
    input.groups[0].selected = input.groups[0].outbounds[0].tag = '🇯🇵 日本 01';
    input.groups[1].selected = input.groups[1].outbounds[0].tag = '🇺🇸 美国 02';
    input.selfTest!.checks = [{key:'systemProxy',status:'warn',message:'system proxy is disabled; call gui_connect during self-test'}];
  }
  if (scenario === 'nested-policy') input.groups.unshift({ name: '节点选择', kind: 'selector', selected: '自动选择', outbounds: [{tag:'自动选择',type:'urltest'}] });
  if (scenario === 'empty') { input.groups = []; input.selfTest = null; }
  if (scenario === 'ipv4-only-network' || scenario === 'ipv6-required') { input.tun!.ipv6Egress = { availability:'unavailable' }; input.tun!.addressFamilyPolicy = scenario === 'ipv6-required' ? 'ipv6_only' : 'prefer_ipv4'; }
  if (scenario === 'outbound-health') {
    input.core = {
      ...input.core!,
      coreInstanceId: 'inst-wg-1',
      outboundDevices: [
        // Deliberately out-of-order peerIndex to verify zero-based sorting & matching.
        { tag: 'MacHome', peerIndex: 2, state: 'awaiting_handshake', endpointResolutionFailed: false },
        { tag: 'OfficeWG', peerIndex: 0, state: 'awaiting_handshake', endpointResolutionFailed: false },
        {
          tag: 'MacHome',
          peerIndex: 0,
          state: 'reachable',
          lastHandshakeAgeMs: 60_000,
          lastAuthenticatedPacketAgeMs: 5_000,
          endpointResolutionFailed: false,
        },
        {
          tag: 'MacHome',
          peerIndex: 1,
          state: 'degraded',
          lastHandshakeAgeMs: 120_000,
          lastAuthenticatedPacketAgeMs: 64 * 60_000,
          endpointResolutionFailed: true,
        },
      ],
    };
    input.outboundEndpointMetadata = {
      MacHome: {
        tag: 'MacHome',
        protocol: 'wireguard',
        coreInstanceId: 'inst-wg-1',
        generation: 3,
        peers: [
          { peerIndex: 0, peerId: 'Home-MBP', allowedIps: ['10.0.0.1/32'] },
          { peerIndex: 1, peerId: 'wireguard:' + btoa('x'.repeat(32)), allowedIps: ['10.0.0.4/32', '192.168.50.0/24', 'fd00:1::/64'] },
          { peerIndex: 2, peerId: null, allowedIps: ['10.0.0.2/32'] },
        ],
      },
    };
  }
  if (scenario === 'v2-widgets') {
    input.deviceLoad = {
      coreInstanceId: 'inst-demo',
      sampledAtUnixMs: now,
      windowMs: 2000,
      cpuPercent: 4.2,
      cpuAccountingBasis: 'windows_system_times',
      memory: { usedBytes: 9.6 * 1024 ** 3, totalBytes: 32 * 1024 ** 3, availableBytes: 22.4 * 1024 ** 3, accountingBasis: 'mem' },
      process: { rssBytes: 47 * 1024 * 1024, accountingBasis: 'working_set' },
    };
    input.deviceLoadAt = now;
    input.tun!.lifecyclePhase = 'running';
    input.tun!.reconciledNetworkGeneration = 4;
    input.groups = [
      { name: '节点选择', kind: 'selector', selected: '自动选择', outbounds: [{ tag: '自动选择', type: 'urltest' }] },
      { name: '自动选择', kind: 'urltest', selected: '🇯🇵 日本 01 IX', outbounds: [
        { tag: '🇯🇵 日本 01 IX', type: 'vless', alive: true, delayMs: 32, lastCheckedUnixMs: now },
        { tag: '🇭🇰 香港 02 BGP', type: 'trojan', alive: true, delayMs: 52, lastCheckedUnixMs: now },
        { tag: '🇸🇬 新加坡 01', type: 'vless', alive: true, delayMs: 68, lastCheckedUnixMs: now },
        { tag: '🇺🇸 美国 02', type: 'vless', alive: true, delayMs: 146, lastCheckedUnixMs: now },
        { tag: '🇬🇧 英国 01', type: 'vless', alive: false, lastCheckedUnixMs: now },
      ] },
      { name: '工作内网', kind: 'selector', selected: 'Starters', outbounds: [
        { tag: 'Starters', type: 'wireguard', alive: true, delayMs: 18, lastCheckedUnixMs: now },
      ] },
    ];
  }
  const model = $derived(buildOverview(input));
  const history = Array.from({ length: 120 }, (_, i) => ({ down: .5 + Math.sin(i / 8) * .3, up: .08 + Math.cos(i / 10) * .05 }));
  const connHistory = Array.from({ length: 40 }, (_, i) => 22 + Math.round(Math.sin(i / 5) * 6));
  const loadHistory = Array.from({ length: 40 }, (_, i) => ({
    at: now - (40 - i) * 2000,
    cpuPercent: 3.5 + Math.sin(i / 4) * 1.4,
    rssBytes: (44 + Math.sin(i / 6) * 4) * 1024 * 1024,
    memoryUsedBytes: 9.6 * 1024 ** 3,
    memoryTotalBytes: 32 * 1024 ** 3,
    cgroupBytes: null,
    cgroupLimitBytes: null,
  }));
  const demoConns = [
    ...Array.from({ length: 16 }, (_, i) => ({ flowId: `p-${i}`, network: 'tcp', destination: 'cdn.jsdelivr.net:443', targetHost: 'cdn.jsdelivr.net', processName: 'msedge.exe', outboundTag: '🇯🇵 日本 01 IX', bytesUp: 240_000, bytesDown: 4_800_000, selectionChain: [], relayChain: [] })),
    ...Array.from({ length: 7 }, (_, i) => ({ flowId: `d-${i}`, network: 'tcp', destination: 'api.github.com:443', targetHost: 'api.github.com', processName: 'code.exe', outboundTag: 'direct', bytesUp: 120_000, bytesDown: 1_900_000, selectionChain: [], relayChain: [] })),
    ...Array.from({ length: 3 }, (_, i) => ({ flowId: `s-${i}`, network: 'tcp', destination: 'vending.test.starmerx.com:5432', targetHost: 'vending.test.starmerx.com', processName: 'psql.exe', outboundTag: 'Starters', bytesUp: 80_000, bytesDown: 420_000, selectionChain: [], relayChain: [] })),
  ];
  const demoDns = [
    ...Array.from({ length: 64 }, (_, i) => ({ queryId: i + 1, occurredAtUnixMs: now - i * 1000, origin: 'wire', qname: 'cdn.jsdelivr.net', qtype: 'A', serverTag: 'alidns', outcome: 'cache_hit', answers: ['104.16.85.20'], latencyMs: 1 })),
    ...Array.from({ length: 42 }, (_, i) => ({ queryId: 100 + i, occurredAtUnixMs: now - i * 1500, origin: 'wire', qname: 'vending.test.starmerx.com', qtype: 'A', serverTag: 'Starters-DNS', outcome: 'upstream_answer', answers: ['192.168.1.119'], latencyMs: 14 })),
    ...Array.from({ length: 12 }, (_, i) => ({ queryId: 200 + i, occurredAtUnixMs: now - i * 2000, origin: 'wire', qname: 'openai.com', qtype: 'A', serverTag: 'fakeip', outcome: 'fake_ip', answers: ['198.18.0.12'], latencyMs: 0 })),
    ...Array.from({ length: 2 }, (_, i) => ({ queryId: 300 + i, occurredAtUnixMs: now - i * 3000, origin: 'wire', qname: 'broken.invalid', qtype: 'A', serverTag: 'alidns', outcome: 'error', answers: [], latencyMs: 95, error: 'timeout' })),
  ];
  let widgets = $state<OverviewWidgetId[]>([...DEFAULT_OVERVIEW_WIDGETS]);
  const widgetData = $derived({
    speedHistory: history,
    connectionHistory: connHistory,
    activeConnections: scenario === 'v2-widgets' ? demoConns.length : 26,
    trafficUnavailable: scenario === 'stale' ? '流量采样已过期，等待恢复' : scenario === 'stopped' ? '内核未就绪，暂停展示实时速率' : null,
    activeConnectionItems: scenario === 'v2-widgets' ? demoConns : [],
    sessionConnectionItems: scenario === 'v2-widgets' ? demoConns : [],
    recentDnsQueries: scenario === 'v2-widgets' ? demoDns : [],
    supportsRecentDnsQueries: scenario === 'v2-widgets',
    supportsDeviceLoad: scenario === 'v2-widgets',
    deviceLoadHistory: scenario === 'v2-widgets' ? loadHistory : [],
    rawPolicyGroups: input.groups,
  });
  overviewData.applyTrafficRateSample({ sampledAtUnixMs: now, stable: true, uploadBytesPerSec: 80000, downloadBytesPerSec: 500000, totalUploadBytes: 12000000, totalDownloadBytes: 320000000, connectionCount: 26 });
  let action = $state('');
  let selected = $state('main');
  let view = $state<{ showTunDetails: () => void }>();
  const operations = new OverviewOperations();
  const busy = $derived(!!operations.feedback.pending || scenario === 'busy');
  // Mount the production card. Only its state/command boundary is simulated.
  $effect(() => {
    Object.assign(guiState, { connection:input.connection, selfTest:input.selfTest,
      isSystemProxyEnabled:(input.connection?.systemProxyActualEnabled ?? input.connection?.systemProxyEnabled) === true,
      isInitializing:false,isStartingCore:false,isStoppingCore:false,isConnecting:false,isDisconnecting:false,isSwitchingSystemProxy:operations.feedback.pending === 'system-proxy',
      canRestartCore:true,canStartCore:true,canDisableSystemProxy:true,canEnableSystemProxy:scenario !== 'unmanaged-stopped',canResetSystemProxy:true,
      enableSystemProxy:async()=>{
        await change(()=>{input.connection!.systemProxyEnabled=true;action='proxy-takeover';});return {ok:true};
      },
      resetSystemProxy:async()=>{
        if(scenario === 'unmanaged-failure') { await change(()=>{});return {ok:false,message:'系统拒绝修改代理设置'}; }
        await change(()=>{input.connection!.systemProxyEnabled=false;input.connection!.systemProxyActualEnabled=false;action='proxy-reset';});return {ok:true};
      },
      restartCore:async()=>{action='restart';},startCore:async()=>{action='start';},
    });
    store.uiMode='pro';
  });
  const profiles = $derived({ selected: scenario === 'empty' ? '' : selected, loading: false, error: null, options: scenario === 'empty' ? [] : [{value:'main',label:'日常网络配置'},{value:'work',label:'工作配置'}] });
  const network = { ip:'192.0.2.18', description:'美国 · California · Los Angeles', countryCode:'us', location:'美国 · California · Los Angeles', loading:false, error:null };
  async function change(effect: () => void) {
    await new Promise(resolve => setTimeout(resolve, 500));
    if (scenario === 'action-failure') throw new Error('内核拒绝切换，原设置保持不变');
    effect(); return '设置已生效';
  }
  const actions: OverviewActions = {
    navigate: target => { action = target; },
    refresh: () => { void operations.run('checks', () => change(() => { input.connectionAt = Date.now(); action = 'refresh'; })); },
    chooseProfile: id => { if (id !== selected) void operations.run('profile', () => change(() => { selected = id; })); },
    choosePolicy: (name, target) => { void operations.run(`policy:${name}`, () => change(() => { input.groups.find(group => group.name === name)!.selected = target; })); },
    setMode: mode => { if (input.mode!.currentMode !== mode) void operations.run('mode', () => change(() => { input.mode!.currentMode = mode; })); },
    recoverTun: () => { void operations.run('tun', () => change(() => { input.tun!.healthy = true; input.tun!.lastError = undefined; action = 'tun-recover'; })); },
    setTun: (enabled) => { void operations.run('tun', () => change(() => { input.tun!.enabled = input.tun!.desiredEnabled = input.tun!.healthy = enabled; })); },
  };
  onDestroy(() => operations.destroy());
  $effect(() => {
    if (scenario !== 'outbound-health') return;
    const onRefresh = () => {
      const nextNow = Date.now();
      input = {
        ...input,
        now: nextNow,
        connectionAt: nextNow,
        core: {
          ...input.core!,
          outboundDevices: [
            {
              tag: 'MacHome',
              peerIndex: 2,
              state: 'recently_handshaken',
              lastHandshakeAgeMs: 12_000,
              lastAuthenticatedPacketAgeMs: 18_000,
              endpointResolutionFailed: false,
            },
            { tag: 'OfficeWG', peerIndex: 0, state: 'awaiting_handshake', endpointResolutionFailed: false },
            {
              tag: 'MacHome',
              peerIndex: 0,
              state: 'reachable',
              lastHandshakeAgeMs: 8_000,
              lastAuthenticatedPacketAgeMs: 2_000,
              endpointResolutionFailed: false,
            },
            {
              tag: 'MacHome',
              peerIndex: 1,
              state: 'degraded',
              lastHandshakeAgeMs: 180_000,
              lastAuthenticatedPacketAgeMs: 65 * 60_000,
              endpointResolutionFailed: true,
            },
          ],
        },
      };
    };
    window.addEventListener('fixture-outbound-refresh', onRefresh);
    return () => window.removeEventListener('fixture-outbound-refresh', onRefresh);
  });
</script>
<ProfessionalOverview bind:this={view} {model} {profiles} {network} feedback={operations.feedback} {actions} {busy} refreshing={operations.feedback.pending === 'checks'} canDisableTun={input.tun?.enabled || input.tun?.desiredEnabled} {widgets} {widgetData} onSaveWidgets={scenario === 'v2-widgets' ? async (next) => { widgets = next; action = `widgets:${next.join(',')}`; } : undefined}>
  {#snippet core()}<CoreStatusCard {busy} stateUnknown={model.stale} onToggleSystemProxy={()=>{void operations.run('system-proxy', () => change(() => { input.connection!.systemProxyEnabled = !input.connection!.systemProxyEnabled; action='system-proxy'; }));}} />{/snippet}
  {#snippet tun()}<TunControl {model} onInspect={() => view?.showTunDetails()} onToggle={actions.setTun} onRecover={actions.recoverTun} canToggle={!busy} switching={operations.feedback.pending === 'tun'} stackLabel={model.ready ? 'Zero Stack' : '待确认'} stackReady={model.ready} />{/snippet}
  {#snippet traffic()}<TrafficChart {history} compactHeader={widgets.includes('kpi_strip')} unavailableReason={scenario === 'stale' ? '流量采样已过期，等待恢复' : scenario === 'stopped' ? '内核未就绪，暂停展示实时速率' : null} />{/snippet}
</ProfessionalOverview>
<output aria-label="概览操作" style="height:24px;flex-shrink:0">{action}</output>

<SystemProxyRecoveryDialog />
