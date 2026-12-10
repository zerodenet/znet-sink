<script lang="ts">
  import { selectionMessage } from '$lib/services/apply-outcome';
  import { onMount } from 'svelte';
  import { store } from '$lib/services/store.svelte';
  import { overviewData } from '$lib/services/overview-data.svelte';
  import { overviewTrafficTotals, formatOverviewBytes as formatBytes, formatOverviewSpeed as formatSpeed } from '$lib/services/overview-traffic';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { runtimeSignals } from '$lib/features/observations/runtime-signals.svelte';
  import { getAppConfig, getAppErrorMessage } from '$lib/services/core';
  import { listProxyConfigs, setActiveProxyConfig } from '$lib/services/config';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import type { ProxyConfig } from '$lib/types/domain';
  import { configurationOptions } from '$lib/features/configuration/catalog';
  import { parseNodeName } from '$lib/services/node-utils';
  import { resolveEffectiveNodeSelection } from '$lib/components/tabs/nodes-view-model';
  import * as toast from '$lib/services/toast.svelte';
  import OverviewController from '$lib/components/overview/OverviewController.svelte';
  import SystemProxyRecovery from '$lib/components/core/SystemProxyRecovery.svelte';
  import { buildOverview, capturePresentation, trafficUnavailableReason } from '$lib/components/overview/model';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import * as Select from '$lib/components/ui/select';
  import { Button } from '$lib/components/ui/button';
  import { Check, CircleAlert, LoaderCircle, Power, RefreshCw } from '@lucide/svelte';

  let now = $state(Date.now());
  const model = $derived(buildOverview({ now, connection: guiState.connection, connectionAt: guiState.connectionUpdatedAt,
    connectionError: guiState.connectionError, core: guiState.coreOverview, tun: guiState.tunStatus,
    tunError: guiState.tunStatusError, selfTest: guiState.selfTest, selfTestAt: guiState.selfTestUpdatedAt,
    mode: guiState.proxyMode, groups: guiState.policyGroups, groupsAt: guiState.policyGroupsUpdatedAt, groupsError: guiState.policyGroupsError,
    deviceLoad: runtimeSignals.deviceLoad, deviceLoadAt: runtimeSignals.deviceLoadUpdatedAt, passiveRelayAlerts: runtimeSignals.passiveRelayHealth }));
  const trafficUnavailable = $derived(trafficUnavailableReason(model, guiState.supportsTrafficStats, overviewData.lastSampleAtUnixMs, overviewData.isLive, now));
  onMount(() => {
    let clockTimer: number | null = null;
    let resumeTimer: number | null = null;
    // Coarse 15s freshness/expiry clock only; live uptime is managed in its own
    // isolated <UptimeClock> component so ticking seconds never rebuilds OverviewModel.
    const scheduleClock = () => {
      if (disposed || document.visibilityState === 'hidden') return;
      clockTimer = window.setTimeout(() => {
        clockTimer = null;
        if (disposed) return;
        if (document.visibilityState !== 'hidden') {
          now = Date.now();
          scheduleClock();
        }
      }, 15_000);
    };
    const clearResumeTimer = () => {
      if (resumeTimer !== null) {
        window.clearTimeout(resumeTimer);
        resumeTimer = null;
      }
    };
    const onVisibility = () => {
      if (clockTimer !== null) {
        window.clearTimeout(clockTimer);
        clockTimer = null;
      }
      clearResumeTimer();
      if (!disposed && document.visibilityState !== 'hidden') {
        const current = Date.now();
        // When returning from a hidden window, let the resume status readback
        // settle (up to 1.5s) before advancing `now` past the 15s stale boundary
        // so healthy foreground switches never flash a transient yellow warning.
        if (
          guiState.connectionUpdatedAt > 0
          && !guiState.connectionError
          && current - guiState.connectionUpdatedAt > 12_000
        ) {
          let settled = false;
          const finishResume = () => {
            if (settled || disposed || document.visibilityState === 'hidden') return;
            settled = true;
            clearResumeTimer();
            now = Date.now();
            scheduleClock();
          };
          resumeTimer = window.setTimeout(finishResume, 1_500);
          void guiState.refreshConnectionStatus().finally(finishResume);
          return;
        }
        now = current;
        scheduleClock();
      }
    };
    scheduleClock();
    document.addEventListener('visibilitychange', onVisibility);
    const unsubscribeConfig = proxyConfigSignal.onActiveChanged(() => {
      if (store.uiMode === 'lite') void refreshLiteSource();
    });
    return () => {
      disposed = true;
      sourceRequest++;
      unsubscribeConfig();
      document.removeEventListener('visibilitychange', onVisibility);
      if (clockTimer !== null) window.clearTimeout(clockTimer);
      clearResumeTimer();
      if (recoveryFeedbackTimer) clearTimeout(recoveryFeedbackTimer);
    };
  });

  function trafficShare(part: number, total: number): number {
    // Empty counters still need a complete, stable ring. Start from an
    // intentional 50/50 composition and let real cumulative bytes move the
    // boundary once traffic exists.
    if (!Number.isFinite(part) || !Number.isFinite(total) || total <= 0) return 50;
    return Math.max(0, Math.min(100, (part / total) * 100));
  }

  function formatRelativeTime(timestamp?: number): string {
    if (!timestamp) return '未同步';
    const diffMs = Math.max(0, Date.now() - timestamp);
    const minutes = Math.floor(diffMs / 60_000);
    if (minutes < 1) return '刚刚同步';
    if (minutes < 60) return `${minutes} 分钟前同步`;
    const hours = Math.floor(minutes / 60);
    if (hours < 24) return `${hours} 小时前同步`;
    const days = Math.floor(hours / 24);
    return `${days} 天前同步`;
  }

  function formatSubscriptionFormat(format: string): string {
    if (!format || format === 'auto') return '自动检测';
    if (format === 'zero') return 'Zero';
    if (format === 'clash') return 'Clash';
    if (format === 'json') return 'JSON';
    return format;
  }

  function routeFinalOutbound(content?: unknown): string | null {
    if (!content || typeof content !== 'object' || Array.isArray(content)) return null;
    const route = (content as Record<string, unknown>).route;
    if (!route || typeof route !== 'object' || Array.isArray(route)) return null;
    const finalRoute = (route as Record<string, unknown>).final;
    if (!finalRoute || typeof finalRoute !== 'object' || Array.isArray(finalRoute)) return null;
    const outbound = (finalRoute as Record<string, unknown>).outbound;
    return typeof outbound === 'string' && outbound.trim() ? outbound : null;
  }

  let configurations = $state<ProxyConfig[]>([]);
  let activeConfigId = $state<string | null>(null);
  let sourceLoading = $state(true);
  let sourceError = $state<string | null>(null);
  let modeError = $state<string | null>(null);
  let activatingSourceId = $state<string | null>(null);
  let recovering = $state(false);
  let recoveryFeedback = $state<{ ok: boolean; message: string } | null>(null);
  let recoveryFeedbackTimer: ReturnType<typeof setTimeout> | undefined;
  let sourceRequest = 0;
  let disposed = false;

  async function recoverNetwork() {
    if (recovering || isPowerBusy || !guiState.isTunEnabled) return;
    recovering = true;
    recoveryFeedback = null;
    if (recoveryFeedbackTimer) clearTimeout(recoveryFeedbackTimer);
    try {
      const result = await guiState.recoverTun({ notify: false });
      if (disposed) return;
      recoveryFeedback = { ok: result.ok, message: result.ok ? 'TUN 路由检查通过' : result.message || '网络恢复未完成，请重试' };
      if (result.ok) recoveryFeedbackTimer = setTimeout(() => recoveryFeedback = null, 4000);
    } catch (error) {
      if (disposed) return;
      recoveryFeedback = { ok: false, message: getAppErrorMessage(error, '网络恢复失败，请重试') };
    } finally {
      recovering = false;
    }
  }

  const PROXY_MODES = [
    { value: 'global', label: '全局' },
    { value: 'rule',   label: '规则' },
    { value: 'direct', label: '直连' },
  ] as const;

  async function refreshLiteSource() {
    const request = ++sourceRequest;
    sourceLoading = true;
    try {
      const [result, appConfig] = await Promise.all([listProxyConfigs(), getAppConfig()]);
      if (request !== sourceRequest) return;
      configurations = result;
      activeConfigId = appConfig.activeProxyConfigId;
      sourceError = null;
    } catch (cause) {
      if (request !== sourceRequest) return;
      sourceError = getAppErrorMessage(cause, '读取配置来源失败');
    }
    sourceLoading = false;
  }

  $effect(() => {
    if (store.uiMode === 'lite') void refreshLiteSource();
  });

  // Speed derived from history
  const currentDown = $derived(
    !trafficUnavailable && overviewData.speedHistory.length > 0
      ? overviewData.speedHistory[overviewData.speedHistory.length - 1].down
      : 0,
  );
  const currentUp = $derived(
    !trafficUnavailable && overviewData.speedHistory.length > 0
      ? overviewData.speedHistory[overviewData.speedHistory.length - 1].up
      : 0,
  );
  const trafficTotals = $derived(overviewTrafficTotals(overviewData.totalUpBytes, overviewData.totalDownBytes, !!trafficUnavailable));
  const trafficTotalLabel = $derived(formatBytes(trafficTotals.total));
  const trafficDownLabel = $derived(formatBytes(trafficTotals.down));
  const trafficUpLabel = $derived(formatBytes(trafficTotals.up));
  const trafficUpShare = $derived(trafficShare(trafficTotals.up ?? 0, trafficTotals.total ?? 0));
  const trafficDownShare = $derived(100 - trafficUpShare);
  const trafficRingStyle = $derived(
    `--traffic-up-share: ${trafficUpShare.toFixed(3)}%; --traffic-down-share: ${trafficDownShare.toFixed(3)}%;`,
  );

  const systemProxyEnabled = $derived(guiState.isSystemProxyEnabled);
  const captureEnabled = $derived(guiState.isCaptureEnabled);
  const isPowerBusy = $derived(recovering || guiState.isInitializing || guiState.isCoreBusy || guiState.isConnecting || guiState.isDisconnecting || guiState.isSwitchingTun || guiState.isSwitchingSystemProxy || guiState.isSwitchingMode || guiState.isSelectingPolicy);
  const capture = $derived(capturePresentation(model, systemProxyEnabled, guiState.isTunEnabled, guiState.isTunDesiredEnabled, isPowerBusy));
  const liteConnected = $derived(capture.healthy);
  const powerOn = $derived(capture.powerOn && !guiState.hasUnmanagedSystemProxy);
  const hasConfig = $derived(guiState.configNodes.length > 0 || guiState.proxyMode != null);
  const hasNodes = $derived(guiState.policyGroups.length > 0 || guiState.configNodes.length > 0);
  const activeEntry = $derived(configurations.find(entry => entry.id === activeConfigId) ?? null);
  const activeProxyConfig = $derived(activeEntry);
  const activeSubscription = $derived(activeEntry?.subscription ?? null);
  const sourceOptions = $derived(configurationOptions(configurations));
  const activeSourceValue = $derived(activeEntry?.id ?? '');

  async function activateSource(id: string) {
    if (!id || activatingSourceId !== null || activeSourceValue === id) return;
    const option = sourceOptions.find((item) => item.value === id);
    if (!option || option.disabled) return;

    activatingSourceId = id;
    try {
      const entry = configurations.find(item => item.id === id);
      if (!entry) throw new Error('配置列表已变化，请刷新后重试');
      const activation = await setActiveProxyConfig(id);
      activeConfigId = id;
      await Promise.allSettled([
        refreshLiteSource(),
        guiState.refreshNodeStateAfterConfigChange(),
        guiState.refreshAll(),
      ]);
      toast.success(selectionMessage(activation, entry.name));
    } catch (error) {
      toast.error(getAppErrorMessage(error, '切换配置失败'));
    } finally {
      activatingSourceId = null;
    }
  }

  // Compact mode names the effective leaf outbound, not the policy group that
  // happens to own it. Runtime `selected` values are authoritative for nested
  // selectors and URLTest groups, so follow them recursively and never infer a
  // winner from latency. This stays aligned with the Nodes page's runtime model.
  const activeNodeSummary = $derived.by(() => {
    if (!model.groupsReady) return { name: '节点状态待确认', meta: '等待内核确认当前选择', flagCode: undefined, emoji: undefined };
    if (model.mode === 'direct') return { name: '直连', meta: '直接连接目标服务器', flagCode: undefined, emoji: undefined };
    const groups = guiState.policyGroups;
    const finalOutbound = routeFinalOutbound(activeProxyConfig?.content);
    const rootTag = model.mode === 'global' ? guiState.proxyMode?.globalOutbound ?? null
      : finalOutbound ?? groups.find((group) => group.name.toLowerCase() === 'proxy')?.name
        ?? groups.find((group) => group.selected)?.name ?? null;
    const resolved = resolveEffectiveNodeSelection(groups, rootTag);

    if (resolved.leafTag) {
      const parsed = parseNodeName(resolved.leafTag);
      const parentKind = resolved.leafParentKind?.toLowerCase().replaceAll('-', '_');
      const urlTestSelected = parentKind === 'url_test' || parentKind === 'urltest';
      return {
        name: parsed.cleanName || resolved.leafTag,
        flagCode: parsed.flagCode,
        emoji: parsed.flagCode ? undefined : parsed.emoji,
        meta: resolved.groupPath.length > 0
          ? `归属：${resolved.groupPath.join(' → ')}${urlTestSelected ? ' · URLTest 实时选择' : ''}`
          : '当前配置直接出站',
      };
    }

    if (resolved.unresolvedGroupTag) {
      return {
        name: resolved.cycleDetected ? '策略链异常' : '等待内核选择',
        flagCode: undefined,
        emoji: undefined,
        meta: resolved.cycleDetected
          ? `循环策略链：${resolved.groupPath.join(' → ')}`
          : `策略组：${resolved.groupPath.join(' → ') || resolved.unresolvedGroupTag} · 暂无实时选中节点`,
      };
    }

    const fallback = guiState.configNodes.find((node) => !node.isSelector) ?? guiState.configNodes[0];
    const parsed = fallback ? parseNodeName(fallback.tag) : null;
    return {
      name: parsed?.cleanName || fallback?.tag || null,
      flagCode: parsed?.flagCode,
      emoji: parsed?.flagCode ? undefined : parsed?.emoji,
      meta: fallback ? '当前配置直接出站' : '暂无可用节点',
    };
  });
  const activeNodeName = $derived(activeNodeSummary.name);
  const activeNodeFlagCode = $derived(activeNodeSummary.flagCode);
  const activeNodeEmoji = $derived(activeNodeSummary.emoji);
  const activeNodeMeta = $derived(activeNodeSummary.meta);
  const activeNodeDelay = $derived(
    !model.ready || model.mode === 'direct'
      ? null
      : model.mode === 'global'
        ? (model.globalDelay !== '—' ? model.globalDelay : null)
        : (model.groups[0]?.delay && model.groups[0].delay !== '—' ? model.groups[0].delay : null),
  );
  const liteBlockingReason = $derived(
    !powerOn && !isPowerBusy && !guiState.canConnect && !model.stale
      ? (guiState.blockingIssues[0] ?? null)
      : null,
  );
  const liteNeedsProfile = $derived(
    !sourceLoading && !sourceError && !activeProxyConfig,
  );

  const sourceName = $derived.by(() => {
    if (sourceLoading) return '正在加载…';
    if (sourceError) return '配置来源待确认';
    if (activeProxyConfig) return activeProxyConfig.name;
    return configurations.length > 0 ? '选择配置' : '添加配置';
  });
  const sourceMeta = $derived.by(() => {
    if (sourceLoading) return '正在读取当前配置来源';
    if (sourceError) return sourceError;
    if (activeProxyConfig && activeSubscription) {
      const nodeCount = activeSubscription.nodeCount != null ? `${activeSubscription.nodeCount} 个节点` : '节点数未知';
      return `${formatSubscriptionFormat(activeSubscription.format)} · ${nodeCount} · ${formatRelativeTime(activeSubscription.lastUpdatedAtUnixMs ?? undefined)}`;
    }
    if (activeProxyConfig) {
      const origin = activeProxyConfig.managedSource?.sourceName
        ?? (activeProxyConfig.managedSource ? '插件订阅' : '本地配置');
      return origin;
    }
    if (configurations.length > 0) return `${configurations.length} 份配置 · 请选择当前使用配置`;
    return '暂无配置';
  });


</script>

{#if store.uiMode === 'pro'}
  <OverviewController {model} {trafficUnavailable} />

{:else}
  <!-- ============ LITE MODE ============ -->
  <div class="lite-root animate-fade-in">
    <div class="lite-main">
      <div
        class="lite-power-orbit"
        class:on={liteConnected}
        class:idle={!liteConnected}
        class:partial={capture.warning && capture.powerOn}
        class:unsupported={!!trafficUnavailable}
      >
        <div
          class="lite-total-traffic lite-metric-help lite-metric-help-below"
          data-tooltip={trafficUnavailable ?? `内核累计总流量 ${trafficTotalLabel}`}
        >
          <span class="sr-only">内核累计总流量：</span>
          <strong>{trafficTotalLabel}</strong>
        </div>

        <div
          class="lite-traffic-ring"
          class:flowing={currentUp > 0.001 || currentDown > 0.001}
          style={trafficRingStyle}
          aria-hidden="true"
        ></div>

        <div class="lite-traffic-totals">
          <span
            class="lite-total-up lite-metric-help"
            data-tooltip={trafficUnavailable ?? `内核累计上行 ${trafficUpLabel}`}
          >
            <span class="sr-only">内核累计上行：</span>
            <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="2 7 6 3 10 7"/></svg>
            <span>{trafficUpLabel}</span>
          </span>
          <span
            class="lite-total-down lite-metric-help"
            data-tooltip={trafficUnavailable ?? `内核累计下行 ${trafficDownLabel}`}
          >
            <span class="sr-only">内核累计下行：</span>
            <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="2 5 6 9 10 5"/></svg>
            <span>{trafficDownLabel}</span>
          </span>
        </div>

        <button data-slot="surface-button"
          class="lite-power"
          data-desktop-guide-target="connect"
          class:on={liteConnected}
          class:partial={capture.warning && capture.powerOn}
          class:failed={capture.failed}
          class:connecting={isPowerBusy}
          onclick={() => powerOn ? guiState.disconnect() : guiState.connect()}
          disabled={isPowerBusy || (powerOn ? !guiState.canDisconnect : (model.stale || !guiState.canConnect))}
          aria-label={powerOn ? '关闭代理' : (guiState.hasUnmanagedSystemProxy ? '接管系统代理' : '开启代理')}
          title={powerOn ? '关闭系统代理与 TUN，并取消自动恢复' : (guiState.hasUnmanagedSystemProxy ? '接管外部系统代理并开启 TUN' : (guiState.blockingIssues[0] ?? '开启系统代理与 TUN'))}
        >
          {#if isPowerBusy}
            <LoaderCircle size={28} class="lite-recovery-spin" aria-hidden="true" />
          {:else}
            <svg width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M18.36 6.64a9 9 0 1 1-12.73 0"/>
              <line x1="12" y1="2" x2="12" y2="12"/>
            </svg>
          {/if}
        </button>

        <div class="lite-live-rates">
          <span
            class="lite-live-up lite-metric-help"
            data-tooltip={trafficUnavailable ?? `实时上传速率 ${formatSpeed(currentUp)}`}
          >
            <span class="sr-only">实时上传速率：</span>
            <svg width="10" height="10" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="2 7 6 3 10 7"/></svg>
            <span>{!trafficUnavailable ? formatSpeed(currentUp) : '—'}</span>
          </span>
          <span
            class="lite-live-down lite-metric-help"
            data-tooltip={trafficUnavailable ?? `实时下载速率 ${formatSpeed(currentDown)}`}
          >
            <span class="sr-only">实时下载速率：</span>
            <svg width="10" height="10" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="2 5 6 9 10 5"/></svg>
            <span>{!trafficUnavailable ? formatSpeed(currentDown) : '—'}</span>
          </span>
        </div>
      </div>
    </div>

    <div class="lite-capture-state" role="status" aria-label="代理运行状态">
      <div class="lite-capture-toolbar">
        <span class="lite-capture-badge" class:healthy={capture.healthy && !isPowerBusy} class:warning={capture.warning} class:failed={capture.failed && !isPowerBusy}>
          {#if isPowerBusy}<LoaderCircle class="h-3.5 w-3.5 lite-recovery-spin" />
          {:else if capture.warning}<CircleAlert class="h-3.5 w-3.5" />
          {:else if capture.healthy}<Check class="h-3.5 w-3.5" />
          {:else}<Power class="h-3.5 w-3.5" />{/if}
          <span>{capture.label}</span>
        </span>
        {#if guiState.isTunEnabled}
          <Button variant="outline" size="sm" class="lite-recovery-button" onclick={recoverNetwork}
            disabled={isPowerBusy} aria-busy={recovering || guiState.isSwitchingTun}
            aria-label="立即重试 TUN 网络恢复" title="重新检查并恢复 TUN 路由">
            {#if recovering || guiState.isSwitchingTun}<LoaderCircle class="h-3.5 w-3.5 lite-recovery-spin" />
            {:else}<RefreshCw class="h-3.5 w-3.5" />{/if}
            <span>{recovering || guiState.isSwitchingTun ? '恢复中…' : '重试恢复'}</span>
          </Button>
        {/if}
        <SystemProxyRecovery label="重置代理" class="lite-recovery-button" busy={isPowerBusy} />
      </div>
      {#if recoveryFeedback}
        <small class="lite-recovery-feedback" class:success={recoveryFeedback.ok} class:error={!recoveryFeedback.ok} role={recoveryFeedback.ok ? 'status' : 'alert'}>
          {#if recoveryFeedback.ok}<Check class="h-3 w-3" />{:else}<CircleAlert class="h-3 w-3" />{/if}
          <span>{recoveryFeedback.message}</span>
        </small>
      {:else if guiState.liteConnectError && !isPowerBusy && !capture.healthy}
        <small class="lite-recovery-feedback error" role="alert">{guiState.liteConnectError}</small>
      {:else if capture.warning}<small class="lite-capture-detail">{guiState.connectionError || guiState.tunStatusError || guiState.tunStatus?.lastError || model.egress.issue?.detail || `系统代理：${model.proxy} · TUN：${model.tunLabel}`}</small>
      {:else if liteBlockingReason}
        <small class="lite-blocking-hint">
          <span>{liteBlockingReason}</span>
          <button
            data-slot="surface-button"
            type="button"
            class="lite-inline-action"
            onclick={() => liteNeedsProfile ? store.openTab('profiles') : store.openSettings('core')}
          >
            {liteNeedsProfile ? '前往配置管理' : '检查内核设置'}
          </button>
        </small>
      {/if}
    </div>

    <div class="lite-mode-block">
      <span class="lite-section-label">代理模式</span>
      <SegmentedControl.Root
        bind:value={() => guiState.proxyMode?.currentMode ?? '', (value) => {
          if (value === 'global' || value === 'rule' || value === 'direct') {
            modeError = null;
            void guiState.setProxyMode(value).then(result => { if (!result.ok) modeError = result.message; });
          }
        }}
        disabled={isPowerBusy || guiState.isSwitchingMode || guiState.isSelectingPolicy || !model.ready || !guiState.proxyMode}
        class="lite-proxy-segment"
        aria-label="选择代理模式"
      >
        {#each PROXY_MODES as mode}
          <SegmentedControl.Item value={mode.value} disabled={!model.availableModes.includes(mode.value)} style="flex: 1;">
            {mode.label}
          </SegmentedControl.Item>
        {/each}
      </SegmentedControl.Root>
      {#if modeError}<p class="lite-mode-error" role="alert">{modeError}</p>{/if}
    </div>

    <div class="lite-entry-list">
      <div class="lite-entry lite-source-entry">
        <span class="lite-entry-icon" aria-hidden="true">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 11a9 9 0 0 1 9 9"/><path d="M4 4a16 16 0 0 1 16 16"/><circle cx="5" cy="19" r="1"/>
          </svg>
        </span>
        <span class="lite-entry-summary">
          <span class="lite-entry-label">配置来源</span>
          <span class="lite-entry-current">{sourceName}</span>
          <span class="lite-entry-meta">{sourceMeta}</span>
        </span>
        <span class="lite-source-controls">
          {#if sourceOptions.length > 0}
            <Select.Root
              type="single"
              items={sourceOptions}
              disabled={isPowerBusy || sourceLoading || !!sourceError || activatingSourceId !== null}
              bind:value={() => activeSourceValue, (value) => {
                if (typeof value === 'string' && value) void activateSource(value);
              }}
            >
              <Select.Trigger class="lite-source-select" aria-label="切换配置来源">
                <Select.Value placeholder="选择配置" />
              </Select.Trigger>
              <Select.Content>
                {#each sourceOptions as option (option.value)}
                  <Select.Item
                    value={option.value}
                    label={option.label}
                    disabled={option.disabled}
                  >
                    {option.label}{option.value === activeSourceValue ? ' · 当前' : ''}
                  </Select.Item>
                {/each}
              </Select.Content>
            </Select.Root>
          {/if}
          {#if sourceError}
            <button data-slot="surface-button"
              type="button"
              class="lite-manage-source"
              onclick={() => void refreshLiteSource()}
            >
              重试
            </button>
          {/if}
          <button data-slot="surface-button"
            type="button"
            class="lite-manage-source"
            data-desktop-guide-target="source"
            onclick={() => store.openTab('profiles')}
          >
            {sourceOptions.length > 0 ? '管理' : '添加'}
          </button>
        </span>
      </div>

      {#if hasConfig || hasNodes}
        <button data-slot="surface-button"
          type="button"
          class="lite-entry"
          onclick={() => store.openTab('nodes')}
          aria-label="打开节点页面"
        >
          <span class="lite-entry-icon" aria-hidden="true">
            <svg width="13" height="13" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">
              <circle cx="5" cy="5" r="3"/><line x1="5" y1="0" x2="5" y2="1.2"/><line x1="5" y1="8.8" x2="5" y2="10"/><line x1="0" y1="5" x2="1.2" y2="5"/><line x1="8.8" y1="5" x2="10" y2="5"/>
            </svg>
          </span>
          <span class="lite-entry-summary">
            <span class="lite-entry-label">当前节点</span>
            <span class="lite-entry-current lite-node-current">
              {#if activeNodeFlagCode}
                <span
                  class="lite-node-country-flag fi fi-{activeNodeFlagCode.toLowerCase()}"
                  role="img"
                  title="国旗 {activeNodeFlagCode}"
                  aria-label="国旗 {activeNodeFlagCode}"
                ></span>
              {:else if activeNodeEmoji}
                <span class="lite-node-emoji">{activeNodeEmoji}</span>
              {/if}
              <span class="lite-node-name-text">{activeNodeName ?? '暂无节点'}</span>
            </span>
            <span class="lite-entry-meta">{activeNodeMeta}</span>
          </span>
          {#if activeNodeDelay}
            <span class="lite-node-delay">{activeNodeDelay}</span>
          {/if}
          <span class="lite-entry-action">节点</span>
          <svg class="lite-entry-chevron" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><polyline points="4.5 3 7.5 6 4.5 9"/></svg>
        </button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .lite-capture-state { display:flex; align-items:center; flex-direction:column; gap:7px; padding:2px 8px 4px; text-align:center; font-size:11px; color:var(--muted-foreground); }
  .lite-capture-toolbar { display:flex; align-items:center; justify-content:center; flex-wrap:wrap; gap:8px; }
  .lite-capture-badge { display:inline-flex; align-items:center; gap:5px; min-height:26px; padding:3px 10px; border:1px solid transparent; border-radius:999px; background:var(--muted); font-weight:500; }
  .lite-capture-badge.healthy { color:var(--success); background:color-mix(in srgb,var(--success) 10%,transparent); border-color:transparent; }
  .lite-capture-badge.warning { color:#b45309; background:color-mix(in srgb,var(--warning) 10%,transparent); border-color:transparent; }
  .lite-capture-badge.failed { color:#b91c1c; background:color-mix(in srgb,var(--destructive) 9%,transparent); border-color:transparent; }
  :global(.lite-recovery-button) { min-width:92px; transition:border-color .15s ease, background .15s ease, color .15s ease; }
  :global(.lite-recovery-button:hover:not(:disabled)) { border-color:color-mix(in srgb,var(--foreground) 22%,var(--border)); background:var(--muted); }
  :global(.lite-recovery-button:active:not(:disabled)) { transform:scale(.98); }
  :global(.lite-recovery-button:disabled) { cursor:not-allowed; }
  :global(.lite-recovery-button[aria-busy='true']) { cursor:wait; }
  :global(.lite-recovery-spin) { animation:spin .8s linear infinite; }
  .lite-capture-state small { font-size:11px; line-height:1.5; overflow-wrap:anywhere; max-width:min(100%,440px); }
  .lite-blocking-hint { display:inline-flex; align-items:center; flex-wrap:wrap; justify-content:center; gap:6px; color:var(--muted-foreground); }
  .lite-inline-action { color:var(--accent-foreground); font-weight:600; text-decoration:underline; text-underline-offset:2px; cursor:pointer; }
  .lite-inline-action:hover { opacity:0.85; }
  .lite-node-delay { flex-shrink:0; padding:2px 7px; border-radius:999px; background:color-mix(in srgb,var(--success) 12%,transparent); color:var(--success); font-family:var(--font-mono,monospace); font-size:11px; font-weight:600; font-variant-numeric:tabular-nums; }
  .lite-capture-detail { color:var(--warning); }
  .lite-recovery-feedback { display:flex; align-items:flex-start; justify-content:center; gap:5px; }
  .lite-recovery-feedback :global(svg) { flex-shrink:0; margin-top:1px; }
  .lite-recovery-feedback.success { color:var(--success); }
  .lite-recovery-feedback.error { color:var(--destructive); }
  .lite-mode-error { margin:0; font-size:11px; color:var(--destructive); }
  @property --traffic-up-share {
    syntax: '<percentage>';
    inherits: false;
    initial-value: 50%;
  }

  .lite-root {
    width: 100%;
    max-width: 720px;
    margin: 0 auto;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 12px;
    overflow-y: auto;
    overflow-x: hidden;
    min-height: 0;
    padding: 2px 0 8px;
  }

  .lite-main {
    min-height: 210px;
    display: flex;
    align-items: flex-start;
    justify-content: center;
    flex-shrink: 0;
    padding-top: 2px;
  }

  .lite-power-orbit {
    position: relative;
    width: 240px;
    height: 184px;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    overflow: visible;
  }

  .lite-total-traffic {
    position: absolute;
    top: 0;
    left: 50%;
    z-index: 4;
    min-width: 88px;
    height: 18px;
    padding: 0 7px;
    display: flex;
    align-items: center;
    justify-content: center;
    transform: translateX(-50%);
    border-radius: 9px;
    background: var(--background);
    color: var(--foreground);
    font-family: var(--font-mono, monospace);
    font-size: 12px;
    line-height: 1;
    font-variant-numeric: tabular-nums;
    letter-spacing: -0.01em;
    white-space: nowrap;
    transition: opacity 0.2s ease, color 0.2s ease;
  }

  .lite-total-traffic strong {
    font-weight: 700;
  }

  .lite-power-orbit.idle .lite-total-traffic {
    color: var(--muted-foreground);
  }

  .lite-power-orbit.unsupported .lite-total-traffic {
    opacity: 0.65;
  }

  .lite-traffic-ring {
    --traffic-up-share: 50%;
    position: absolute;
    top: 20px;
    left: 50%;
    z-index: 1;
    width: 164px;
    height: 164px;
    transform: translateX(-50%);
    border-radius: 50%;
    background: conic-gradient(
      from 180deg,
      var(--traffic-up) 0 var(--traffic-up-share),
      var(--traffic-down) var(--traffic-up-share) 100%
    );
    pointer-events: none;
    opacity: 0.88;
    transition: --traffic-up-share 0.38s ease, opacity 0.2s ease;
  }

  .lite-traffic-ring::after {
    content: '';
    position: absolute;
    inset: 4.5px;
    border-radius: 50%;
    background: var(--background);
  }

  .lite-power-orbit.idle .lite-traffic-ring {
    opacity: 0.32;
  }

  .lite-power-orbit.on .lite-traffic-ring {
    opacity: 0.9;
  }

  .lite-power-orbit.unsupported .lite-traffic-ring {
    background: var(--border);
    opacity: 0.42;
  }

  .lite-traffic-ring.flowing {
    opacity: 0.94;
  }

  .lite-power {
    position: relative;
    z-index: 3;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 96px;
    height: 96px;
    margin-top: 18px;
    border-radius: 50%;
    border: 1.5px solid var(--border);
    background: var(--card);
    color: var(--muted-foreground);
    cursor: pointer;
    box-shadow: 0 3px 10px rgba(15, 23, 42, 0.06);
    transition: transform 0.16s ease, border-color 0.18s ease, background 0.18s ease, color 0.18s ease, box-shadow 0.18s ease;
    flex-shrink: 0;
  }

  .lite-power:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--success) 55%, var(--border));
    color: var(--success);
    box-shadow: 0 5px 14px rgba(15, 23, 42, 0.09);
  }

  .lite-power:active:not(:disabled) { transform: scale(0.96); }
  .lite-power:disabled { opacity: 0.48; cursor: not-allowed; }

  .lite-power.on {
    border-color: color-mix(in srgb, var(--success) 48%, var(--border));
    background: color-mix(in srgb, var(--success) 7%, var(--card));
    color: var(--success);
    box-shadow: 0 4px 14px rgba(22, 163, 74, 0.10);
  }

  .lite-power.on:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--destructive) 50%, var(--border));
    background: color-mix(in srgb, var(--destructive) 6%, var(--card));
    color: var(--destructive);
    box-shadow: 0 4px 14px rgba(220, 38, 38, 0.09);
  }

  .lite-power.partial { color:var(--warning, #d97706); border-color:var(--warning, #d97706); background:color-mix(in srgb,var(--warning, #d97706) 8%,var(--card)); }
  .lite-power.failed { color:var(--destructive); border-color:var(--destructive); background:color-mix(in srgb,var(--destructive) 8%,var(--card)); }
  .lite-power-orbit.partial .lite-traffic-ring { opacity:0.65; }

  :global(.dark) .lite-power {
    box-shadow: 0 6px 22px rgba(0, 0, 0, 0.24), inset 0 0 0 1px rgba(255, 255, 255, 0.025);
  }
  :global(.dark) .lite-power.on { color: #4ADE80; border-color: rgba(74,222,128,0.38); }
  :global(.dark) .lite-power.on:hover:not(:disabled) { color: #F87171; border-color: rgba(248,113,113,0.42); }

  .lite-power.connecting {
    border-color: rgba(245, 158, 11, 0.48);
    color: #F59E0B;
  }

  .lite-power-spin { font-size: 23px; animation: spin 0.8s linear infinite; }

  .lite-traffic-totals {
    position: absolute;
    inset: 0;
    z-index: 2;
    pointer-events: none;
  }

  .lite-total-up,
  .lite-total-down {
    position: absolute;
    top: 82px;
    width: 76px;
    min-width: 0;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 10.5px;
    font-weight: 600;
    font-family: var(--font-mono, monospace);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    opacity: 0.9;
    transition: opacity 0.2s ease, color 0.2s ease;
  }

  .lite-total-up {
    left: 0;
    justify-content: flex-end;
    color: var(--traffic-up);
    text-align: right;
  }

  .lite-total-down {
    right: 0;
    justify-content: flex-start;
    color: var(--traffic-down);
    text-align: left;
  }

  .lite-power-orbit.idle .lite-total-up,
  .lite-power-orbit.idle .lite-total-down {
    color: var(--muted-foreground);
    opacity: 0.82;
  }

  .lite-power-orbit.unsupported .lite-total-up,
  .lite-power-orbit.unsupported .lite-total-down {
    opacity: 0.55;
  }

  .lite-live-rates {
    position: absolute;
    top: 188px;
    left: 50%;
    width: 196px;
    transform: translateX(-50%);
    z-index: 4;
    display: grid;
    grid-template-columns: 1fr 1fr;
    align-items: center;
    column-gap: 14px;
    pointer-events: none;
    font-family: var(--font-mono, monospace);
    font-variant-numeric: tabular-nums;
    font-size: 11px;
    font-weight: 600;
    color: var(--muted-foreground);
  }

  .lite-live-up,
  .lite-live-down {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
    opacity: 0.85;
  }

  .lite-live-up { justify-content: flex-end; }
  .lite-live-down { justify-content: flex-start; }

  .lite-power-orbit.on .lite-live-up {
    color: var(--traffic-up);
    opacity: 1;
  }

  .lite-power-orbit.on .lite-live-down {
    color: var(--traffic-down);
    opacity: 1;
  }

  .lite-power-orbit.unsupported .lite-live-up,
  .lite-power-orbit.unsupported .lite-live-down {
    opacity: 0.55;
  }

  .lite-metric-help {
    pointer-events: auto;
  }

  .lite-metric-help::after {
    content: attr(data-tooltip);
    position: absolute;
    left: 50%;
    bottom: calc(100% + 7px);
    z-index: 20;
    max-width: 190px;
    padding: 5px 7px;
    transform: translate(-50%, 2px);
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--popover);
    color: var(--popover-foreground);
    box-shadow: 0 5px 16px rgba(0, 0, 0, 0.12);
    font-family: var(--font-sans);
    font-size: 10.5px;
    font-weight: 500;
    line-height: 1.25;
    letter-spacing: 0;
    white-space: nowrap;
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
    transition: opacity 0.12s ease, transform 0.12s ease, visibility 0.12s ease;
  }

  .lite-metric-help-below::after {
    top: calc(100% + 7px);
    bottom: auto;
    transform: translate(-50%, -2px);
  }

  .lite-metric-help:hover::after {
    opacity: 1;
    visibility: visible;
    transform: translate(-50%, 0);
  }

  .lite-mode-block {
    display: flex;
    flex-direction: column;
    gap: 5px;
    flex-shrink: 0;
  }
  .lite-section-label {
    padding: 0 4px;
    font-size: 11px;
    font-weight: 600;
    color: var(--muted-foreground);
  }
  :global(.lite-proxy-segment) { width: 100%; }

  .lite-entry-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    flex-shrink: 0;
  }
  .lite-entry {
    width: 100%;
    min-height: 58px;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 13px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--foreground);
    text-align: left;
    transition: border-color 0.13s ease, box-shadow 0.13s ease, background 0.13s ease;
  }
  button.lite-entry { cursor: pointer; }
  button.lite-entry:hover {
    border-color: color-mix(in srgb, var(--ring) 42%, var(--border));
    background: color-mix(in srgb, var(--card) 94%, var(--muted));
  }
  button.lite-entry:focus-visible {
    outline: none;
    border-color: var(--ring);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--ring) 16%, transparent);
  }
  .lite-entry-icon {
    width: 30px;
    height: 30px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: 7px;
    background: var(--muted);
    color: var(--muted-foreground);
    flex-shrink: 0;
  }
  .lite-entry-summary {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .lite-entry-label {
    font-size: 10.5px;
    color: var(--muted-foreground);
  }
  .lite-entry-current {
    font-size: 13px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lite-node-current {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
  }
  .lite-node-country-flag {
    display: inline-block;
    width: 16px;
    height: 12px;
    border-radius: 2px;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--border) 82%, transparent);
    overflow: hidden;
    flex-shrink: 0;
  }
  .lite-node-emoji {
    flex-shrink: 0;
    font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  }
  .lite-node-name-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lite-entry-meta {
    font-size: 10.5px;
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lite-entry-action {
    font-size: 11px;
    color: var(--muted-foreground);
    white-space: nowrap;
  }
  .lite-entry-chevron {
    color: var(--muted-foreground);
    opacity: 0.55;
    flex-shrink: 0;
  }
  .lite-source-controls {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }
  :global(.lite-source-select) {
    width: 138px;
    height: 28px;
    font-size: 11px;
  }
  .lite-manage-source {
    height: 28px;
    padding: 0 10px;
    border-radius: 6px;
    border: 1px solid var(--input);
    background: var(--card);
    color: var(--foreground);
    font-size: 11px;
    font-weight: 500;
    cursor: pointer;
    transition: background 0.12s ease, border-color 0.12s ease;
  }
  .lite-manage-source:hover {
    background: var(--muted);
    border-color: color-mix(in srgb, var(--foreground) 20%, var(--border));
  }

  @media (max-width: 620px) {
    .lite-source-entry {
      align-items: flex-start;
      flex-wrap: wrap;
    }
    .lite-source-controls {
      width: 100%;
      padding-left: 39px;
    }
    :global(.lite-source-select) {
      flex: 1;
      width: auto;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .lite-traffic-ring.flowing,
    .lite-power-spin {
      animation: none;
    }
    :global(.lite-recovery-spin) { animation:none; }
    :global(.lite-recovery-button) { transition:none; }
  }

  @keyframes spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }
</style>
