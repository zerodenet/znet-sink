<script lang="ts">
  import { Button } from '$lib/components/ui/button';
  import SystemProxyRecovery from './SystemProxyRecovery.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { store } from '$lib/services/store.svelte';
  import { getRuntimePerformanceSnapshot } from '$lib/services/runtime-performance';
  import type { RuntimePerformanceSnapshot } from '$lib/types/runtime-performance';
  let { busy = false, stateUnknown = false, onToggleSystemProxy = () => { void guiState.toggleSystemProxy(); } }: {
    busy?: boolean; stateUnknown?: boolean; onToggleSystemProxy?: () => void;
  } = $props();

  const RUNTIME_REFRESH_INTERVAL_MS = 2000;

  const c = $derived(guiState.connection);

  const isCoreAvailable = $derived(c?.coreAvailable === true || c?.processState === 'running');
  const isProcessRunning = $derived(c?.processState === 'running');
  const isProcessStarting = $derived(c?.processState === 'starting');
  const isProcessFailed = $derived(c?.processState === 'failed');
  const isCrashed = $derived(c?.processExitReason === 'crashed');
  const isStopped = $derived(c?.processExitReason === 'stopped');
  const tunCapturing = $derived(!guiState.connectionError && !guiState.tunStatusError && guiState.connection?.coreAvailable === true && guiState.tunStatus?.enabled === true && guiState.tunStatus.healthy && guiState.tunStatus.autoRoute && guiState.tunStatus.hostDns?.state !== 'error');
  const isSystemProxyEnabled = $derived(guiState.isSystemProxyEnabled);
  const unmanagedProxy = $derived(isSystemProxyEnabled && c?.systemProxyEnabled === false);
  const missingActiveConfig = $derived(
    guiState.selfTest !== null && !guiState.selfTest.activeProxyConfigId,
  );
  const localProxyEndpoint = $derived(
    c?.systemProxyHost && c?.systemProxyPort && isSystemProxyEnabled
      ? `${c.systemProxyHost}:${c.systemProxyPort}`
      : c?.localProxyHost && c?.localProxyPort
      ? `${c.localProxyHost}:${c.localProxyPort}`
      : '已设置'
  );

  let runtimeSnapshot = $state<RuntimePerformanceSnapshot | null>(null);
  let runtimePending = false;

  function formatCpu(value: number | null | undefined): string {
    if (value == null) return '—';
    if (value < 0.1) return '<0.1%';
    return `${value.toFixed(value >= 10 ? 1 : 2)}%`;
  }

  function formatMemory(bytes: number | null | undefined): string {
    if (bytes == null) return '—';
    const mib = bytes / 1024 / 1024;
    if (mib >= 1024) return `${(mib / 1024).toFixed(2)} GB`;
    return `${mib.toFixed(mib >= 100 ? 0 : 1)} MB`;
  }

  async function refreshRuntime(): Promise<void> {
    if (
      runtimePending
      || store.uiMode !== 'pro'
      || !isProcessRunning
      || document.visibilityState === 'hidden'
    ) return;

    runtimePending = true;
    try {
      runtimeSnapshot = await getRuntimePerformanceSnapshot();
    } catch {
      runtimeSnapshot = null;
    } finally {
      runtimePending = false;
    }
  }

  $effect(() => {
    // Professional overview only needs Zero process resource data while the
    // managed core is running. Do not keep a sampler alive in Lite mode,
    // while the app is hidden, or for an external/unmanaged Zero process.
    if (store.uiMode !== 'pro' || !isProcessRunning) {
      runtimeSnapshot = null;
      return;
    }

    let timer: number | null = null;

    const stop = () => {
      if (timer != null) {
        window.clearInterval(timer);
        timer = null;
      }
    };
    const start = () => {
      if (timer != null || document.visibilityState === 'hidden') return;
      void refreshRuntime();
      timer = window.setInterval(() => void refreshRuntime(), RUNTIME_REFRESH_INTERVAL_MS);
    };
    const handleVisibility = () => {
      if (document.visibilityState === 'hidden') stop();
      else start();
    };

    document.addEventListener('visibilitychange', handleVisibility);
    start();

    return () => {
      stop();
      document.removeEventListener('visibilitychange', handleVisibility);
    };
  });

  const coreRuntime = $derived(runtimeSnapshot?.core ?? null);

  const stateLabel = $derived(
    stateUnknown ? '状态待确认' : guiState.isInitializing
      ? '初始化中'
      : guiState.isConnecting
        ? '连接中'
        : guiState.isDisconnecting
          ? '断开中'
          : guiState.isStartingCore
            ? '启动中'
            : guiState.isStoppingCore
              ? '停止中'
              : isSystemProxyEnabled || tunCapturing
                ? c?.coreAvailable ? '服务中' : '未就绪'
                : isCoreAvailable
                  ? '监听中'
                  : isProcessStarting
                    ? '启动中'
                    : isProcessFailed
                      ? '启动失败'
                      : isCrashed
                        ? '异常退出'
                        : '已断开'
  );

  const dotColor = $derived(
    stateUnknown ? '#F59E0B' : (isSystemProxyEnabled || tunCapturing) && c?.coreAvailable
      ? '#22C55E'
      : isCoreAvailable
        ? '#F59E0B'
        : (guiState.isConnecting || guiState.isStartingCore || isProcessStarting)
          ? '#F59E0B'
          : (isProcessFailed || isCrashed)
            ? '#EF4444'
            : 'var(--muted-foreground)'
  );

  const coreActionLabel = $derived(
    guiState.isStartingCore
      ? '启动中'
      : guiState.isStoppingCore
        ? '停止中'
        : isProcessRunning
          ? '重启内核'
          : isCoreAvailable
            ? '外部内核'
            : '启动内核'
  );

  const proxyActionLabel = $derived(
    guiState.isSwitchingSystemProxy
      ? '切换中'
      : isSystemProxyEnabled
        ? '关闭系统代理'
        : '开启系统代理'
  );

  const liteActionLabel = $derived(
    guiState.isConnecting
      ? '连接中'
      : guiState.isDisconnecting
        ? '断开中'
        : guiState.isConnected
          ? '关闭服务'
          : guiState.canConnect
            ? '开启服务'
            : '配置不完整'
  );

  function openBlockingIssueTarget() {
    if (missingActiveConfig) {
      store.activeTab = 'profiles';
      return;
    }
    store.openSettings('core');
  }
</script>

<div class="core-card">
  <div class="core-header">
    <span class="core-label">内核状态</span>
    <div class="core-state">
      <span
        class="core-dot"
        class:pulse={guiState.isConnecting || guiState.isStartingCore || guiState.isStoppingCore || isProcessStarting}
        style="background: {dotColor};"
      ></span>
      <span class="core-state-text">{stateLabel}</span>
    </div>
  </div>

  {#if isCoreAvailable && c}
    <div class="core-meta">
      <div class="core-meta-row">
        <span class="meta-key">PID</span>
        <span class="meta-val">{isProcessRunning ? (c.processPid ?? '—') : '外部'}</span>
      </div>
      <div class="core-meta-row">
        <span class="meta-key">系统代理</span>
        <span class="meta-val" class:connected={isSystemProxyEnabled}>
          {isSystemProxyEnabled ? localProxyEndpoint : '未设置'}
        </span>
      </div>
      {#if store.uiMode === 'pro'}
        <div class="core-meta-row" title="Zero 进程 CPU 使用率，每 2 秒更新">
          <span class="meta-key">CPU</span>
          <span class="meta-val">{isProcessRunning ? formatCpu(coreRuntime?.cpuPercent) : '—'}</span>
        </div>
        <div class="core-meta-row" title="Zero 进程常驻内存，每 2 秒更新">
          <span class="meta-key">内存</span>
          <span class="meta-val">{isProcessRunning ? formatMemory(coreRuntime?.memoryBytes) : '—'}</span>
        </div>
      {/if}
    </div>
  {:else if c?.processExitReason && c?.processState === 'exited'}
    <div class="core-meta">
      <div class="core-meta-row">
        <span class="meta-key">退出码</span>
        <span class="meta-val">{c.processExitCode ?? '—'}</span>
      </div>
      <div class="core-meta-row">
        <span class="meta-key">原因</span>
        <span class="meta-val" class:danger={isCrashed}>
          {isStopped ? '手动停止' : isCrashed ? '崩溃' : '自行退出'}
        </span>
      </div>
      {#if isCrashed && c.message}
        <div class="core-error">{c.message}</div>
      {/if}
    </div>
  {:else if isProcessFailed && c?.message}
    <div class="core-error">{c.message}</div>
  {/if}

  {#if !guiState.isConnected && !isCoreAvailable && !isProcessStarting && guiState.blockingIssues.length > 0}
    <div class="core-warning" title={guiState.blockingIssues.join('; ')}>
      <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">
        <path d="M5 1.2L9 8.8H1Z"/>
        <line x1="5" y1="4" x2="5" y2="6"/>
        <circle cx="5" cy="7.5" r="0.4" fill="currentColor"/>
      </svg>
      <span class="truncate">{guiState.blockingIssues[0]}</span>
    </div>
    <Button variant="link" size="sm" class="self-start px-0" onclick={openBlockingIssueTarget}>
      {missingActiveConfig ? '前往代理配置' : '配置内核'}
    </Button>
  {/if}

  {#if store.uiMode === 'pro'}
    <div class="core-actions">
      <Button variant="outline" size="sm"
        onclick={() => isProcessRunning ? guiState.restartCore() : guiState.startCore()}
        disabled={busy || (isCoreAvailable ? !isProcessRunning || !guiState.canRestartCore : stateUnknown || !guiState.canStartCore)}

        class="min-w-0 overflow-hidden"

        title={isCoreAvailable && !isProcessRunning ? '检测到外部内核，无法由当前应用管理' : !isCoreAvailable && !guiState.canStartCore && guiState.blockingIssues.length ? guiState.blockingIssues.join('; ') : ''}
      >
        {coreActionLabel}
      </Button>
      {#if unmanagedProxy}
        <SystemProxyRecovery {busy} />
      {:else}
      <Button variant="outline" size="sm"
        onclick={onToggleSystemProxy}
        disabled={busy || (isSystemProxyEnabled ? !guiState.canDisableSystemProxy : stateUnknown || !guiState.canEnableSystemProxy)}

        aria-pressed={isSystemProxyEnabled}
        title={isSystemProxyEnabled
          ? '关闭系统代理只撤销系统流量入口，不会停止内核或终止已有连接'
          : !guiState.canEnableSystemProxy && guiState.blockingIssues.length
            ? guiState.blockingIssues.join('; ')
            : '开启由 ZNet Sink 管理的系统代理'}
      >
        {proxyActionLabel}
      </Button>
      {/if}
    </div>
  {:else}
    <Button variant={guiState.isConnected ? 'destructive' : 'default'} size="sm"
      onclick={() => guiState.isConnected ? guiState.disconnect() : guiState.connect()}
      disabled={guiState.isConnecting || guiState.isDisconnecting || (!guiState.isConnected && !guiState.canConnect)}
      class="mt-auto w-full"

      title={!guiState.canConnect && guiState.blockingIssues.length ? guiState.blockingIssues.join('; ') : ''}
    >
      {liteActionLabel}
    </Button>
  {/if}
</div>

<style>
  .core-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 96px;
    padding: 12px 14px;
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
    transition: border-color 0.15s ease;
  }

  .core-card:hover {
    border-color: color-mix(in srgb, var(--foreground) 14%, var(--border));
  }

  .core-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-shrink: 0;
  }

  .core-label { font-size: 12px; font-weight: 500; color: var(--muted-foreground); }
  .core-state { display: flex; align-items: center; gap: 5px; }

  .core-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex-shrink: 0;
  }

  .core-dot.pulse { animation: pulse-dot 1.4s ease-in-out infinite; }

  @keyframes pulse-dot {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.3; }
  }

  .core-state-text { font-size: 12.5px; font-weight: 600; color: var(--foreground); }

  .core-meta {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px 14px;
    flex-shrink: 0;
  }

  .core-meta-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    min-width: 0;
    overflow: hidden;
  }

  .core-meta-row:nth-child(3),
  .core-meta-row:nth-child(4) {
    justify-content: flex-start;
    gap: 8px;
  }

  .core-meta-row:nth-child(4) {
    padding-left: 12px;
    border-left: 1px solid var(--border);
  }

  .meta-key { font-size: 11.5px; color: var(--muted-foreground); flex-shrink: 0; }

  .meta-val {
    font-size: 11.5px;
    font-family: var(--font-mono, monospace);
    font-variant-numeric: tabular-nums;
    font-weight: 600;
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .meta-val.danger { color: var(--destructive); }
  .meta-val.connected { color: #16A34A; }
  :global(.dark) .meta-val.connected { color: #4ADE80; }

  .core-warning {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    color: var(--warning);
    overflow: hidden;
    flex-shrink: 0;
  }

  .core-error {
    font-size: 11px;
    color: var(--destructive);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex-shrink: 0;
  }

  .core-actions {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.35fr);
    gap: 6px;
    margin-top: auto;
    flex-shrink: 0;
  }

</style>
