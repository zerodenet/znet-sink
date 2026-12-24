<script lang="ts">
  import SystemProxyRecoveryDialog from '$lib/components/core/SystemProxyRecoveryDialog.svelte';
  import OverviewTab from '$lib/components/tabs/OverviewTab.svelte';
  import { guiState, store } from './tun-state.svelte';
  import { overviewData } from '$lib/services/overview-data.svelte';
  import { onMount } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import type { ProxyMode, ConnectionStatus, PolicyGroup } from '$lib/types/gui-api';
  import type { GuiManagedTunStatus } from '$lib/types/tun';

  const scenario = new URLSearchParams(location.search).get('mode') ?? '';
  let peerSnapshot = $state({ generation: 1, age: 60000 });
  let ready = $state(false);
  let action = $state('');
  let mode = $state<ProxyMode>('rule');
  let updatedAt = $state(Date.now());
  let connectionError = $state<string | null>(scenario === 'proxy-unknown' ? '状态查询失败' : null);
  let connection = $state<ConnectionStatus>({
    state: scenario === 'kernel-degraded' || scenario === 'health-unknown' ? 'disconnected' : 'connected',
    processState:'running',
    coreAvailable:true,
    healthy: scenario === 'kernel-degraded' || scenario === 'health-unknown' ? false : true,
    healthStatus: scenario === 'kernel-degraded' ? 'degraded' : scenario === 'health-unknown' ? 'unknown' : 'healthy',
    forwardingReady: scenario === 'kernel-degraded' ? false : scenario === 'health-unknown' ? undefined : true,
    systemProxyEnabled:scenario !== 'partial',
    processPid:321,
    localProxyHost:'127.0.0.1',
    localProxyPort:7890,
  });
  let tun = $state<GuiManagedTunStatus>({ key:'tun', supported:true, enabled:scenario !== 'desired', desiredEnabled:true, healthy:!['desired','failure','recovery-rejected','recovery-error'].includes(scenario), state:scenario === 'desired' ? 'stopped' : 'running', addresses:[], lastError:['failure','recovery-rejected','recovery-error'].includes(scenario) ? '出口恢复失败' : undefined,
    autoRoute:true,dualStack:true,strictRoute:true,dnsHijack:false,fakeIpEnabled:false,dnsHijackedQueries:0,networkGeneration:1,ipv6ToIpv4Fallbacks:0,managedByConfig:false,ipv4Egress:{availability:'available'},addressFamilyPolicy:scenario === 'ipv6-required' ? 'ipv6_only' : 'prefer_ipv4',ipv6Egress:{availability:scenario === 'ipv4-only-network' || scenario === 'ipv6-required' ? 'unavailable' : 'available'},
  });
  const selfTest = { ready:true, activeProxyConfigId:'main', activeProxyConfigName:'日常网络配置', checks:[], blockingIssues:[], warningCount:0, suggestedFlow:'ready' };
  let groups = $state<PolicyGroup[]>(scenario === 'shared-probe' ? [
    {name:'YouTube',kind:'selector',selected:'节点选择',outbounds:[{tag:'节点选择',type:'selector'}]},
    {name:'节点选择',kind:'selector',selected:'自动选择',outbounds:[{tag:'自动选择',type:'urltest'}]},
    {name:'AI Suite',kind:'selector',selected:'US',outbounds:[{tag:'US',type:'unknown'}]},
    {name:'自动选择',kind:'urltest',selected:'US',outbounds:[{tag:'US',type:'unknown',alive:true,delayMs:356,lastCheckedUnixMs:Date.now()},{tag:'JP',type:'unknown',alive:true,delayMs:20,lastCheckedUnixMs:Date.now()}]},
  ] : [{ name:'proxy', kind:'selector', selected:'测试节点', outbounds:[{ tag:'测试节点', type:'unknown', alive:true, delayMs:25, lastCheckedUnixMs:Date.now() }] }]);
  async function disconnect() { action='disconnect'; connection.systemProxyEnabled=false; tun.enabled=false; tun.desiredEnabled=false; tun.lastError=undefined; updatedAt=Date.now(); }
  async function connect() { action='connect'; connection.systemProxyEnabled=true; tun.enabled=true; tun.desiredEnabled=true; updatedAt=Date.now(); }
  async function setProxyMode(next: ProxyMode) {
    if (scenario === 'mode-failure') return {ok:false as const,message:'模式请求已提交，但尚未确认生效，请重新检查'};
    mode=next; action=`mode:${next}`; return { ok:true as const };
  }
  let resetting = $state(false);
  if (scenario.startsWith('proxy-')) {
    connection.systemProxyEnabled=false;
    connection.systemProxyActualEnabled=true;
    connection.systemProxyHost='127.0.0.1';connection.systemProxyPort=7891;
    tun.enabled=tun.desiredEnabled=false;
    if (scenario === 'proxy-stopped') { connection.processState='stopped';connection.coreAvailable=false; }
  }
  async function resetSystemProxy() {
    resetting=true;action='proxy-reset';
    try {
      await new Promise<void>(resolve => window.addEventListener('fixture-finish-reset', () => resolve(), {once:true}));
      if (scenario === 'proxy-reset-failure') return {ok:false,message:'系统拒绝修改代理设置'};
      connection.systemProxyEnabled=false;connection.systemProxyActualEnabled=false;connectionError=null;updatedAt=Date.now();
      return {ok:true};
    } finally { resetting=false; }
  }
  let recoveryRequests = 0;
  async function recoverTun(options?: { notify?: boolean }) {
    action = 'tun-recover';
    guiState.isSwitchingTun = true;
    window.dispatchEvent(new CustomEvent('fixture-recovery-request', {detail:{count:++recoveryRequests,options}}));
    try {
      if (new URLSearchParams(location.search).has('recovery-pending')) {
        await new Promise<void>(resolve => window.addEventListener('fixture-finish-recovery', () => resolve(), {once:true}));
      }
      if (scenario === 'recovery-rejected') return {ok:false,message:'出口恢复失败，请检查本地网络'};
      if (scenario === 'recovery-error') throw new Error('控制接口暂时不可用');
      tun.healthy=true; tun.lastError=undefined; updatedAt=Date.now();
      return {ok:true,message:'TUN 路由检查通过'};
    } finally { guiState.isSwitchingTun = false; }
  }
  function sample(at = Date.now()) {
    overviewData.applyTrafficRateSample({ sampledAtUnixMs:at, stable:true, uploadBytesPerSec:80000, downloadBytesPerSec:500000, totalUploadBytes:12000000, totalDownloadBytes:320000000, connectionCount:4 });
  }
  $effect(() => {
    Object.assign(guiState, { connection, connectionUpdatedAt:updatedAt, connectionError, coreOverview: scenario === 'peer-refresh'
      ? {
          coreState: 'running', coreInstanceId: 'core-1', configGeneration: peerSnapshot.generation,
          outboundDevices: [{ tag: 'wg-a', peerIndex: 0, state: 'degraded',
            endpointResolutionFailed: true, lastHandshakeAgeMs: peerSnapshot.age }],
        }
      : scenario === 'kernel-degraded'
      ? {
          coreState: 'running',
          processAlive: true,
          healthy: false,
          healthStatus: 'degraded',
          forwardingReady: false,
          degradedReasons: ['last_config_apply_failed:prepare'],
          isolatedComponents: 1,
          isolatedInbounds: 2,
          pendingCleanup: true,
          lastConfigApply: {
            succeeded: false,
            stage: 'prepare',
            retryable: true,
            rollbackStatus: 'not_needed',
            error: 'bind conflict on 127.0.0.1:7890',
            recordedAtUnixMs: updatedAt,
          },
        }
      : scenario === 'health-unknown'
        ? {
            coreState: 'running',
            processAlive: true,
            healthy: false,
            healthStatus: 'unknown',
            probeSource: 'ping_fallback',
          }
      : {coreState:'running'},
      selfTest, selfTestUpdatedAt:updatedAt, tunStatus:tun, tunStatusError:null,
      proxyMode:{currentMode:mode,availableModes:scenario === 'limited' ? ['rule','direct'] : ['rule','global','direct']},
      policyGroups:groups, policyGroupsUpdatedAt:updatedAt, policyGroupsError:null, configNodes:[],
      isTunEnabled:tun.enabled,isTunDesiredEnabled:tun.desiredEnabled,isTunSwitchOn:tun.enabled || tun.desiredEnabled,
      isSystemProxyEnabled:connection.systemProxyActualEnabled ?? connection.systemProxyEnabled,isCaptureEnabled:(connection.systemProxyActualEnabled ?? connection.systemProxyEnabled) || tun.enabled,isConnected:connection.systemProxyEnabled && tun.enabled,
      isInitializing:false,isCoreBusy:false,isStartingCore:false,isStoppingCore:false,isConnecting:false,isDisconnecting:false,isSwitchingTun:false,isSwitchingSystemProxy:resetting,isSwitchingMode:scenario === 'busy',isSelectingPolicy:false,
      supportsTrafficStats:true,supportsTunManagement:true,canConnect:true,canDisconnect:true,canRestartCore:true,canStartCore:true,canDisableSystemProxy:connection.systemProxyEnabled,canEnableSystemProxy:connection.systemProxyEnabled !== true && connection.coreAvailable && !resetting,canResetSystemProxy:!resetting,hasUnmanagedSystemProxy:connection.systemProxyActualEnabled === true && !connection.systemProxyEnabled,canDisableTun:true,canEnableTun:true,canRecoverTun:tun.enabled,
      connect,disconnect,setProxyMode,resetSystemProxy,
      enableSystemProxy:async()=>{connection.systemProxyEnabled=true;connection.systemProxyActualEnabled=true;updatedAt=Date.now();return {ok:true};},
      refreshSelfTest:async()=>{},refreshNodeStateAfterConfigChange:async()=>{},refreshAll:async()=>{},
      restartCore:async()=>{action='restart';},startCore:async()=>{action='start';},
      toggleSystemProxy:async()=>{connection.systemProxyEnabled=!connection.systemProxyEnabled;return {ok:true};},
      recoverTun,
      enableTun:async()=>{tun.enabled=tun.desiredEnabled=tun.healthy=true;action='tun-enable';return {ok:true};},
      disableTun:async()=>{tun.enabled=tun.desiredEnabled=false;action='tun-disable';return {ok:true};},
    });
    ready=true;
  });
  onMount(() => {
    const updatePeer = (event: Event) => {
      peerSnapshot = (event as CustomEvent<typeof peerSnapshot>).detail;
    };
    window.addEventListener('fixture-peer-snapshot', updatePeer);
    const applyPolicies = (event: Event) => {
      groups = (event as CustomEvent<PolicyGroup[]>).detail;
      updatedAt=Date.now();
    };
    const applySample = (event: Event) => {
      const {up,down,upRate,downRate} = (event as CustomEvent<{up:number;down:number;upRate:number;downRate:number}>).detail;
      updatedAt=Date.now();
      overviewData.applyTrafficRateSample({sampledAtUnixMs:updatedAt,stable:true,uploadBytesPerSec:upRate,downloadBytesPerSec:downRate,totalUploadBytes:up,totalDownloadBytes:down,connectionCount:4});
    };
    window.addEventListener('fixture-traffic-sample',applySample);
    window.addEventListener('fixture-policies',applyPolicies);
    store.uiMode='lite';sample();
    overviewData.beginCaptureSession();
    overviewData.applyTrafficRateSample({sampledAtUnixMs:Date.now(),stable:true,uploadBytesPerSec:80000,downloadBytesPerSec:500000,totalUploadBytes:13000000,totalDownloadBytes:322000000,connectionCount:4});
    return () => {
      window.removeEventListener('fixture-peer-snapshot', updatePeer);
      window.removeEventListener('fixture-traffic-sample',applySample);
      window.removeEventListener('fixture-policies',applyPolicies);
    };
  });
</script>
<div class="flex gap-2">
  <Button onclick={()=>{store.uiMode='lite';}}>简约视图</Button>
  <Button onclick={()=>{store.uiMode='pro';}}>专业视图</Button>
  <Button onclick={()=>{updatedAt=Date.now()-20000;}}>状态过期</Button>
  <Button onclick={()=>{sample(Date.now()-11000);}}>采样过期</Button>
</div>
{#if ready}<OverviewTab />{/if}
<output aria-label="模式操作">{action}</output>
<output aria-label="当前页面">{store.activeTab}</output>
<output aria-label="会话累计">{overviewData.captureSessionTotalBytes}</output>

<SystemProxyRecoveryDialog />
