<script lang="ts">
  import { selectionMessage } from '$lib/services/apply-outcome';
  import { onMount, untrack } from 'svelte';
  import type { GuiConnectionItem } from '$lib/types/gui-api';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { store } from '$lib/services/store.svelte';
  import { coreEvents } from '$lib/services/core-events.svelte';
  import { overviewData } from '$lib/services/overview-data.svelte';
  import { runtimeSignals } from '$lib/features/observations/runtime-signals.svelte';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { listProxyConfigs, setActiveProxyConfig } from '$lib/services/config';
  import { configurationOptions } from '$lib/features/configuration/catalog';
  import { getAppConfig, getAppErrorMessage, updateAppConfig } from '$lib/services/core';
  import type { AppUiPageConfig } from '$lib/types/app-config';
  import {
    buildOverviewPagesPatch,
    resolveOverviewWidgets,
    type OverviewWidgetId,
  } from '$lib/features/overview-widgets/registry';
  import type { ProxyConfig } from '$lib/types/domain';
  import { requireCommandSuccess } from '$lib/services/command-result';
  import CoreStatusCard from '$lib/components/core/CoreStatusCard.svelte';
  import TrafficChart from '$lib/components/TrafficChart.svelte';
  import ProfessionalOverview from './ProfessionalOverview.svelte';
  import TunControl from './TunControl.svelte';
  import type { OverviewModel, Destination } from './model';
  import { networkLocation } from '$lib/services/network-location';
  import { OverviewOperations } from './operations.svelte';
  import type { OverviewActions } from './types';

  const operations = new OverviewOperations();
  let { model, trafficUnavailable }: { model: OverviewModel; trafficUnavailable: string | null } = $props();
  let profiles = $state<ProxyConfig[]>([]);
  let activeConfigId = $state<string | null>(null);
  let uiPages = $state<Record<string, AppUiPageConfig> | undefined>(undefined);
  let profilesLoading = $state(true);
  let profilesError = $state<string | null>(null);
  let view = $state<{ showTunDetails: () => void }>();
  let profileRequest = 0;
  let disposed = false;
  const ready = $derived(model.ready);
  const externalBusy = $derived(guiState.isCoreBusy || guiState.isSwitchingTun || guiState.isSwitchingSystemProxy || guiState.isSwitchingMode || guiState.isSelectingPolicy || guiState.isConnecting || guiState.isDisconnecting || guiState.isInitializing);
  const busy = $derived(!!operations.feedback.pending || externalBusy);
  const selectedProfile = $derived(activeConfigId ?? '');
  const profileView = $derived({ selected: selectedProfile, loading: profilesLoading, error: profilesError, options: configurationOptions(profiles) });
  const network = $derived({ ...networkLocation(guiState.networkProbe), ip: guiState.networkProbe?.ip ?? '', description: [guiState.networkProbe?.country, guiState.networkProbe?.region, guiState.networkProbe?.city, guiState.networkProbe?.isp ?? guiState.networkProbe?.org].filter(Boolean).join(' · '), loading: guiState.networkProbeLoading, error: guiState.networkProbeError });
  const canDisableTun = $derived(guiState.isTunSwitchOn && guiState.canDisableTun);
  const stackReady = $derived(model.ready && (coreEvents.stackState === 'started' || guiState.supportsSystemStack === true));
  const stackLabel = $derived(
    !model.ready || guiState.supportsSystemStack === null
      ? '待确认'
      : !guiState.supportsSystemStack
        ? '不支持'
        : coreEvents.stackState === 'degraded'
          ? '已降级'
          : coreEvents.stackMode ?? (coreEvents.stackState === 'started' ? '已启动' : '可用'),
  );
  const visibleWidgets = $derived(resolveOverviewWidgets(uiPages));
  const needsActiveConnections = $derived(visibleWidgets.includes('outbound_connections'));
  const needsSessionConnections = $derived(visibleWidgets.includes('top_traffic_hosts'));

  // Coalesce high-frequency connection deltas to at most 1 Hz for Overview widgets
  // so busy browsing bursts (50–200 flow events/sec) never trigger per-event SVG redraws.
  let throttledActiveConnections = $state.raw<GuiConnectionItem[]>([]);
  let throttledSessionConnections = $state.raw<GuiConnectionItem[]>([]);
  let connFlushTimer: number | null = null;
  let lastConnFlushAt = 0;

  function syncConnectionSnapshots() {
    if (connFlushTimer !== null) {
      window.clearTimeout(connFlushTimer);
      connFlushTimer = null;
    }
    const active = needsActiveConnections || needsSessionConnections ? coreEvents.activeConnections : [];
    throttledActiveConnections = needsActiveConnections ? active : [];
    throttledSessionConnections = needsSessionConnections
      ? [...active, ...coreEvents.connectionHistory]
      : [];
    lastConnFlushAt = Date.now();
  }

  $effect(() => {
    const trackActive = needsActiveConnections;
    const trackSession = needsSessionConnections;
    if (!trackActive && !trackSession) {
      throttledActiveConnections = [];
      throttledSessionConnections = [];
      return;
    }
    // Subscribe to connection array reference updates only when needed.
    void coreEvents.activeConnections;
    if (trackSession) void coreEvents.connectionHistory;
    untrack(() => {
      const hidden = typeof document !== 'undefined' && document.visibilityState === 'hidden';
      const elapsed = Date.now() - lastConnFlushAt;
      if (!hidden && elapsed >= 900) {
        syncConnectionSnapshots();
        return;
      }
      if (connFlushTimer === null) {
        connFlushTimer = window.setTimeout(() => {
          connFlushTimer = null;
          if (!disposed) syncConnectionSnapshots();
        }, hidden ? 2500 : Math.max(200, 900 - elapsed));
      }
    });
  });

  const widgetData = $derived({
    speedHistory: overviewData.speedHistory,
    connectionHistory: overviewData.connectionHistory,
    activeConnections: overviewData.activeConnections,
    trafficUnavailable,
    activeConnectionItems: throttledActiveConnections,
    sessionConnectionItems: throttledSessionConnections,
    recentDnsQueries: runtimeSignals.recentDnsQueries,
    supportsRecentDnsQueries: guiState.supportsRecentDnsQueries,
    supportsDeviceLoad: guiState.supportsDeviceLoad,
    deviceLoadHistory: runtimeSignals.deviceLoadHistory,
    rawPolicyGroups: guiState.policyGroups,
  });

  async function saveOverviewWidgets(next: OverviewWidgetId[]) {
    const pages = buildOverviewPagesPatch(uiPages, next);
    const updated = await updateAppConfig({ ui: { pages } });
    if (!disposed) uiPages = updated.ui?.pages;
  }

  async function loadProfiles() {
    const request = ++profileRequest;
    profilesLoading = true;
    try {
      const [result, appConfig] = await Promise.all([listProxyConfigs(), getAppConfig()]);
      if (request === profileRequest && !disposed) {
        profiles = result;
        activeConfigId = appConfig.activeProxyConfigId;
        uiPages = appConfig.ui?.pages;
        profilesError = null;
      }
      return true;
    } catch (error) {
      if (request === profileRequest && !disposed) profilesError = getAppErrorMessage(error, '读取配置列表失败');
      return false;
    } finally { if (request === profileRequest && !disposed) profilesLoading = false; }
  }
  let wasReady = false;
  $effect(() => {
    const isReady = model.ready;
    if (isReady && !wasReady) {
      // Clear any pre-startup "core is not running yet" self-test result as soon
      // as the kernel finishes starting and becomes ready.
      void guiState.refreshSelfTest();
      void guiState.refreshDeviceLoad();
    }
    wasReady = isReady;
  });

  onMount(() => {
    void loadProfiles();
    void guiState.refreshSelfTest();
    const unsubscribe = proxyConfigSignal.onActiveChanged(() => { void loadProfiles(); });
    const checks = window.setInterval(() => { if (document.visibilityState !== 'hidden') void guiState.refreshSelfTest(); }, 50_000);
    return () => {
      disposed = true;
      profileRequest++;
      if (connFlushTimer !== null) window.clearTimeout(connFlushTimer);
      operations.destroy();
      unsubscribe();
      window.clearInterval(checks);
    };
  });

  function navigate(target: Destination) {
    if (target === 'nodes' || target === 'profiles' || target === 'connections' || target === 'endpoints') store.activeTab = target;
    else store.openSettings(target);
  }
  function run(target: string, action: () => Promise<string>) { if (!busy) void operations.run(target, action); }
  const actions: OverviewActions = {
    navigate,
    refresh: () => run('checks', async () => {
      await Promise.all([
        guiState.refreshAll(),
        guiState.probeNetwork(),
        guiState.refreshDeviceLoad(),
        guiState.refreshRecentDnsQueries(),
        loadProfiles(),
      ]);
      const errors = [guiState.connectionError, guiState.tunStatusError, guiState.policyGroupsError, guiState.networkProbeError, profilesError, !guiState.selfTest ? '未取得就绪检查结果' : null].filter(Boolean);
      if (errors.length) throw new Error(errors.join('；'));
      return '检查已完成，请以最新状态与异常提示为准';
    }),
    chooseProfile: (id) => {
      if (!id || id === selectedProfile || !profiles.some((profile) => profile.id === id)) return;
      run('profile', async () => {
        let committed = false;
        try {
          const target = profiles.find((item) => item.id === id);
          if (!target) throw new Error('配置列表已变化，请刷新后重试');
          const activation = await setActiveProxyConfig(id);
          committed = true;
          if (!disposed) activeConfigId = id;
          const [listed] = await Promise.all([loadProfiles(), guiState.refreshNodeStateAfterConfigChange(), guiState.refreshAll()]);
          if (!listed) throw new Error('配置已切换，但列表刷新失败，请重新检查');
          return selectionMessage(activation, target.name);
        } catch (error) {
          if (!committed) await Promise.all([loadProfiles(), guiState.refreshAll()]);
          throw new Error(getAppErrorMessage(error, '切换配置失败'));
        }
      });
    },
    choosePolicy: (group, target) => {
      if (!model.groupsReady || guiState.policyGroups.find((item) => item.name === group)?.selected === target) return;
      run(`policy:${group}`, async () => { requireCommandSuccess(await guiState.selectPolicy(group, target)); return `已切换到 ${target}`; });
    },
    setMode: (mode) => {
      if (!model.ready || model.mode === mode) return;
      run('mode', async () => { requireCommandSuccess(await guiState.setProxyMode(mode, { notify: false })); return '代理模式已生效'; });
    },
    recoverTun: () => run('tun', async () => { requireCommandSuccess(await guiState.recoverTun({ notify: false })); return 'TUN 路由检查通过'; }),
    toggleTun: () => run('tun', async () => { requireCommandSuccess(await guiState.toggleTun({ notify: false })); return guiState.isTunSwitchOn ? 'TUN 已开启，请查看接管健康状态' : 'TUN 与自动恢复已关闭'; }),
  };
  function toggleSystemProxy() { run('system-proxy', async () => { requireCommandSuccess(await guiState.toggleSystemProxy({ notify: false })); return guiState.isSystemProxyEnabled ? '系统代理已开启' : '系统代理已关闭'; }); }
</script>

<ProfessionalOverview bind:this={view} {model} profiles={profileView} {network} feedback={operations.feedback} {actions} {busy} refreshing={operations.feedback.pending === 'checks'} {canDisableTun} widgets={visibleWidgets} {widgetData} onSaveWidgets={saveOverviewWidgets}>
  {#snippet core()}<CoreStatusCard {busy} stateUnknown={model.stale} onToggleSystemProxy={toggleSystemProxy} />{/snippet}
  {#snippet tun()}<TunControl {model} onInspect={() => view?.showTunDetails()} onToggle={actions.toggleTun} onRecover={actions.recoverTun} switchOn={guiState.isTunSwitchOn} canToggle={!busy && (guiState.isTunSwitchOn ? guiState.canDisableTun : model.tunConfirmed && guiState.canEnableTun)} switching={guiState.isSwitchingTun} {stackLabel} {stackReady} />{/snippet}
  {#snippet traffic()}<TrafficChart history={overviewData.speedHistory} unsupported={!guiState.supportsTrafficStats} unavailableReason={trafficUnavailable} compactHeader={visibleWidgets.includes('kpi_strip')} onOpenConnections={store.isNavVisible('connections') && store.isNavOperable('connections') ? () => store.openTab('connections') : undefined} />{/snippet}
</ProfessionalOverview>
