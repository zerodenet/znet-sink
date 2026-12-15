<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import {
    Activity,
    AlertCircle,
    ChevronsUpDown,
    Clipboard,
    Cpu,
    Database,
    GitBranch,
    Pause,
    Play,
    Radio,
    RefreshCcw,
    Route,
    Search,
    Trash2,
  } from '@lucide/svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import * as Select from '$lib/components/ui/select';
  import * as Tabs from '$lib/components/AppTabs';
  import { getAppErrorMessage, getGuiDebugFrames, clearDebugFrames, setDebugCapture } from '$lib/services/core';
  import { copyTextToClipboard } from '$lib/services/clipboard';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { createLatestRequestGate } from '$lib/services/latest-request-gate.js';
  import {
    serializeDebugFrameForClipboard,
    serializeDebugFramesForClipboard,
  } from '$lib/services/diagnostic-copy';
  import ModuleDiagnosticsPanel from './ModuleDiagnosticsPanel.svelte';
  import { diagnosticCatalog } from 'virtual:znet-product-metadata';
  import DiagnosticsPanel from './DiagnosticsPanel.svelte';
  import CapabilitiesTab from './CapabilitiesTab.svelte';
  import VersionManagementPanel from './VersionManagementPanel.svelte';
  import type { DebugFrame, DebugFramePage, DebugFrameQuery } from '$lib/types/debug';

  type SubTab = 'diagnostics' | 'cache' | 'frames' | 'modules' | 'capabilities' | 'versions';

  const PAGE_SIZE = 400;
  const FRAME_TYPES = [
    'all',
    'ping',
    'query',
    'command',
    'subscribe',
    'subscribe-ack',
    'response',
    'event',
    'multiplex',
    'orphan-response',
    'error',
  ];

  const hasDiagnostics = diagnosticCatalog.length > 0;
  const hasDnsCache = diagnosticCatalog.some((tool) => tool.id === 'dns');

  let subTab = $state<SubTab>(hasDiagnostics ? 'diagnostics' : 'modules');
  let pendingTraceHost = $state('');
  let pendingCacheDomain = $state('');
  let handoffNonce = $state(0);

  let frames = $state<DebugFrame[]>([]);
  let detailedCapture = $state(false);
  let captureBusy = $state(false);
  let captureRevision = 0;

  let loading = $state(true);
  let refreshing = $state(false);
  let loadingMore = $state(false);
  let clearing = $state(false);
  let clearArmed = $state(false);
  let loadError = $state<string | null>(null);
  let feedback = $state<{ kind: 'success' | 'error' | 'info'; message: string } | null>(null);
  let autoRefresh = $state(true);
  let expandedIds = $state<Set<number>>(new Set());
  let expandAll = $state(false);
  let hasMore = $state(false);
  let filterType = $state<string>('all');
  let searchQuery = $state('');
  let errorsOnly = $state(false);
  let selectedFrameId = $state<number | null>(null);
  let _timer: ReturnType<typeof setInterval> | null = null;
  let _feedbackTimer: ReturnType<typeof setTimeout> | null = null;
  let _clearArmTimer: ReturnType<typeof setTimeout> | null = null;
  let queryGeneration = 0;
  let backgroundRefreshInFlight = false;
  const refreshGate = createLatestRequestGate();

  function isFrameError(frame: DebugFrame): boolean {
    if (frame.error || frame.frameType === 'error') return true;
    const payload = frame.payload as Record<string, unknown> | undefined;
    return payload?.['ok'] === false;
  }

  const orderedFrames = $derived([...frames].reverse());
  const txCount = $derived(frames.filter((f) => f.direction === 'tx').length);
  const rxCount = $derived(frames.filter((f) => f.direction === 'rx').length);
  const errorCount = $derived(frames.filter((f) => isFrameError(f)).length);

  const visibleFrames = $derived.by(() => {
    const needle = searchQuery.trim().toLowerCase();
    return orderedFrames.filter((frame) => {
      if (errorsOnly && !isFrameError(frame)) return false;
      if (!needle) return true;
      if (`#${frame.id}`.includes(needle)) return true;
      if (frame.frameType.toLowerCase().includes(needle)) return true;
      if (frameSummary(frame).toLowerCase().includes(needle)) return true;
      if (frame.error?.toLowerCase().includes(needle)) return true;
      try {
        const raw = typeof frame.payload === 'string' ? frame.payload : JSON.stringify(frame.payload);
        return Boolean(raw && raw.toLowerCase().includes(needle));
      } catch {
        return false;
      }
    });
  });

  const selectedFrame = $derived.by(() => {
    if (visibleFrames.length === 0) return null;
    if (selectedFrameId != null) {
      const matched = visibleFrames.find((frame) => frame.id === selectedFrameId);
      if (matched) return matched;
    }
    return visibleFrames[0];
  });

  const runtimeProfileLabel = $derived(
    guiState.tunStatus?.configSourceName
      || guiState.selfTest?.activeProxyConfigName
      || '—',
  );

  const runtimeModeLabel = $derived.by(() => {
    const mode = guiState.proxyMode?.currentMode;
    if (mode === 'rule') return '规则';
    if (mode === 'global') return '全局';
    if (mode === 'direct') return '直连';
    return '—';
  });

  const runtimeCoreLabel = $derived.by(() => {
    const state = guiState.connection?.state;
    if (state === 'connected') return '运行中';
    if (state === 'connecting') return '启动中';
    if (state === 'error') return '异常';
    if (state === 'disconnected') return '未连接';
    return guiState.isTunEnabled ? '已启用' : '待机';
  });

  const runtimeCoreTone = $derived.by(() => {
    const state = guiState.connection?.state;
    if (state === 'connected' || (!state && guiState.isTunEnabled)) return 'ok';
    if (state === 'error') return 'err';
    return 'idle';
  });

  function handleInspectCache(host: string) {
    if (!hasDnsCache) return;
    pendingCacheDomain = host;
    handoffNonce += 1;
    subTab = 'cache';
  }

  function handleTraceTarget(host: string) {
    if (!hasDiagnostics) return;
    pendingTraceHost = host;
    handoffNonce += 1;
    subTab = 'diagnostics';
  }

  async function toggleCapture() {
    if (captureBusy) return;
    captureBusy = true;
    captureRevision += 1;
    try {
      const status = await setDebugCapture(!detailedCapture);
      detailedCapture = status.detailed;
    } catch (error) {
      showFeedback('error', getAppErrorMessage(error, '调整 IPC 采集失败'));
    } finally {
      captureBusy = false;
    }
  }

  function buildQuery(beforeId?: number): DebugFrameQuery {
    return {
      frameType: filterType === 'all' ? undefined : filterType,
      limit: PAGE_SIZE,
      beforeId,
    };
  }

  function mergePage(current: DebugFrame[], page: DebugFramePage): DebugFrame[] {
    const merged = new Map<number, DebugFrame>();
    const oldestAvailableId = page.oldestAvailableId;

    for (const frame of current) {
      if (oldestAvailableId == null || frame.id >= oldestAvailableId) {
        merged.set(frame.id, frame);
      }
    }
    for (const frame of page.items) {
      merged.set(frame.id, frame);
    }

    return Array.from(merged.values()).sort((a, b) => a.id - b.id);
  }

  function syncHasMore(page: DebugFramePage, items: DebugFrame[]) {
    if (page.oldestAvailableId == null || items.length === 0) {
      hasMore = false;
      return;
    }
    hasMore = page.hasMore || items[0].id > page.oldestAvailableId;
  }

  function showFeedback(kind: 'success' | 'error' | 'info', message: string, timeoutMs = 3_000) {
    feedback = { kind, message };
    if (_feedbackTimer) clearTimeout(_feedbackTimer);
    _feedbackTimer = setTimeout(() => {
      feedback = null;
      _feedbackTimer = null;
    }, timeoutMs);
  }

  async function requestClearAll() {
    if (clearing) return;
    if (!clearArmed) {
      clearArmed = true;
      showFeedback('info', '再次点击“确认清空”将删除当前 IPC 调试记录', 4_000);
      if (_clearArmTimer) clearTimeout(_clearArmTimer);
      _clearArmTimer = setTimeout(() => {
        clearArmed = false;
        _clearArmTimer = null;
      }, 4_000);
      return;
    }

    clearArmed = false;
    if (_clearArmTimer) {
      clearTimeout(_clearArmTimer);
      _clearArmTimer = null;
    }
    clearing = true;
    const generation = refreshGate.reset();
    queryGeneration = generation;
    try {
      await clearDebugFrames();
      frames = [];
      hasMore = false;
      expandedIds = new Set();
      expandAll = false;
      selectedFrameId = null;
      loading = true;
      await refresh({ replace: true }, generation);
      showFeedback('success', '已清空 IPC 调试记录');
    } catch (error) {
      showFeedback('error', getAppErrorMessage(error, '清空 IPC 调试记录失败'), 6_000);
    } finally {
      clearing = false;
    }
  }

  async function refresh(options: { replace?: boolean } = {}, generation = queryGeneration) {
    if (subTab !== 'frames') return;
    const request = refreshGate.begin(generation);
    const requestedFilter = filterType;
    if (options.replace && frames.length > 0) refreshing = true;

    try {
      const captureRevisionAtStart = captureRevision;
      const [page, capture] = await Promise.all([getGuiDebugFrames(buildQuery()), setDebugCapture()]);
      if (captureRevisionAtStart === captureRevision) detailedCapture = capture.detailed;
      if (!refreshGate.isCurrentGeneration(generation) || subTab !== 'frames' || requestedFilter !== filterType) return;
      if (!refreshGate.canApply(request)) return;
      loadError = null;
      if (options.replace || (page.items.length === 0 && page.oldestAvailableId == null)) {
        frames = page.items;
      } else {
        frames = mergePage(frames, page);
      }
      syncHasMore(page, frames);

      if (expandAll) {
        expandedIds = new Set(visibleFrames.map((f) => f.id));
      } else {
        expandedIds = new Set([...expandedIds].filter((id) => frames.some((frame) => frame.id === id)));
      }
    } catch (error) {
      if (requestedFilter === filterType && refreshGate.canApply(request)) {
        loadError = getAppErrorMessage(error, '加载 IPC 调试数据失败');
      }
    } finally {
      if (refreshGate.isLatest(request)) {
        loading = false;
        refreshing = false;
      }
    }
  }

  async function refreshInBackground() {
    if (backgroundRefreshInFlight || loading || refreshing || loadingMore || clearing) return;
    backgroundRefreshInFlight = true;
    try {
      await refresh();
    } finally {
      backgroundRefreshInFlight = false;
    }
  }

  async function loadMore() {
    if (loadingMore || frames.length === 0) return;

    loadingMore = true;
    const generation = queryGeneration;
    const requestedFilter = filterType;
    const beforeId = frames[0].id;
    try {
      const page = await getGuiDebugFrames(buildQuery(beforeId));
      if (!refreshGate.isCurrentGeneration(generation) || requestedFilter !== filterType || subTab !== 'frames') return;
      loadError = null;
      frames = mergePage(frames, page);
      syncHasMore(page, frames);
      if (expandAll) {
        expandedIds = new Set(visibleFrames.map((f) => f.id));
      }
    } catch (error) {
      if (refreshGate.isCurrentGeneration(generation) && requestedFilter === filterType) {
        loadError = getAppErrorMessage(error, '加载更多 IPC 调试数据失败');
      }
    } finally {
      if (refreshGate.isCurrentGeneration(generation)) loadingMore = false;
    }
  }

  function selectFrame(id: number) {
    selectedFrameId = id;
  }

  function toggleExpandAll() {
    if (expandAll) {
      expandedIds = new Set();
      expandAll = false;
    } else {
      expandedIds = new Set(visibleFrames.map((f) => f.id));
      expandAll = true;
    }
  }

  $effect(() => {
    const tab = subTab;
    const type = filterType;
    void tab;
    void type;

    // `refresh()` synchronously reads `frames` before its first await. Keep
    // those implementation details out of this effect's dependency set so
    // resetting the page cannot schedule the same effect again forever.
    untrack(() => {
      const generation = refreshGate.reset();
      queryGeneration = generation;
      frames = [];
      hasMore = false;
      expandedIds = new Set();
      expandAll = false;
      selectedFrameId = null;
      loadingMore = false;
      refreshing = false;
      loading = subTab === 'frames';
      loadError = null;

      if (subTab === 'frames') {
        void refresh({ replace: true }, generation);
      }
    });
  });

  $effect(() => {
    if (_timer) {
      clearInterval(_timer);
      _timer = null;
    }

    if (subTab === 'frames' && autoRefresh) {
      _timer = setInterval(() => {
        void refreshInBackground();
      }, 3_000);
    }

    return () => {
      if (_timer) {
        clearInterval(_timer);
        _timer = null;
      }
    };
  });

  function dirColor(d: string) {
    return d === 'tx' ? '#3B82F6' : '#22C55E';
  }

  function dirLabel(d: string) {
    return d === 'tx' ? 'TX' : 'RX';
  }

  function frameSummary(frame: DebugFrame): string {
    const p = frame.payload as Record<string, unknown> | undefined;
    if (!p) return frame.frameType;

    if (frame.direction === 'tx') {
      const type = p['type'] as string | undefined;
      const method = p['method'] as string | undefined;
      const request = p['request'] as Record<string, unknown> | undefined;
      const events = p['events'] as string[] | undefined;

      if (type === 'query' && request) {
        const keys = Object.keys(request).filter((k) => k !== 'filter' && k !== 'limit');
        return `查询: ${keys.join(', ')}`;
      }
      if (type === 'command' && method) {
        const params = p['params'] as Record<string, unknown> | undefined;
        const paramKeys = params ? Object.keys(params).join(', ') : '';
        return `命令: ${method}${paramKeys ? ` (${paramKeys})` : ''}`;
      }
      if (type === 'subscribe') {
        return events?.length ? `订阅: ${events.join(', ')}` : '订阅: 全部事件';
      }
      if (type === 'ping') return 'Ping';
      return type ?? frame.frameType;
    }

    if (p['ok'] !== undefined) {
      if (p['ok']) {
        const result = p['result'] as Record<string, unknown> | undefined;
        if (result) {
          const keys = Object.keys(result);
          return `响应 OK (${keys.slice(0, 3).join(', ')}${keys.length > 3 ? '…' : ''})`;
        }
        return '响应 OK';
      }
      const err = p['error'] as Record<string, unknown> | undefined;
      const code = err?.['code'] || err?.['message'] || 'error';
      return `响应 ERR (${code})`;
    }
    if (p['schema_id'] || typeof p['event_type'] === 'string') {
      const eventType = (p['event_type'] as string) || '?';
      return `事件: ${eventType}`;
    }

    return frame.frameType;
  }

  function fmtTime(ms: number): string {
    const date = new Date(ms);
    return date.toLocaleTimeString('zh-CN', {
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hour12: false,
      fractionalSecondDigits: 3,
    });
  }

  function fmtFullTime(ms: number): string {
    const date = new Date(ms);
    return (
      date.toLocaleDateString('zh-CN', { month: '2-digit', day: '2-digit' })
      + ' '
      + fmtTime(ms)
    );
  }

  function fmtPayload(p: unknown): string {
    if (typeof p === 'string') return p;
    return JSON.stringify(p, null, 2) ?? '';
  }

  function copyErrorMessage(copyError: unknown): string {
    return copyError instanceof Error ? copyError.message : String(copyError);
  }

  async function copyWithFeedback(text: string, successMessage: string): Promise<void> {
    try {
      await copyTextToClipboard(text);
      showFeedback('success', successMessage);
    } catch (copyError) {
      showFeedback('error', `复制失败：${copyErrorMessage(copyError)}`, 6_000);
    }
  }

  async function copyFrame(frame: DebugFrame): Promise<void> {
    await copyWithFeedback(
      serializeDebugFrameForClipboard(frame),
      `已复制 IPC 帧 #${frame.id} 的脱敏元数据；payload与错误正文省略`,
    );
  }

  async function copyVisibleFrames(): Promise<void> {
    if (visibleFrames.length === 0) return;
    const content = serializeDebugFramesForClipboard(visibleFrames, {
      frameType: filterType,
      hasMore,
    });
    await copyWithFeedback(
      content,
      `已复制当前 ${visibleFrames.length} 条 IPC 帧的脱敏元数据；payload与错误正文省略`,
    );
  }

  onDestroy(() => {
    if (_timer) clearInterval(_timer);
    if (_feedbackTimer) clearTimeout(_feedbackTimer);
    if (_clearArmTimer) clearTimeout(_clearArmTimer);
  });
</script>

<Tabs.Root bind:value={subTab} orientation="vertical" class="debug-console desk-card">
  <aside class="console-sidebar">
    <Tabs.List surface="transparent" class="console-nav-list" aria-label="调试功能">
      {#if hasDiagnostics}
        <span class="nav-group-label" aria-hidden="true">网络排查</span>
        <Tabs.Trigger class="console-nav-item" value="diagnostics">
          <Route class="nav-icon" />
          <span class="nav-text">链路诊断</span>
        </Tabs.Trigger>
        {#if hasDnsCache}
          <Tabs.Trigger class="console-nav-item" value="cache">
            <Database class="nav-icon" />
            <span class="nav-text">缓存检查</span>
          </Tabs.Trigger>
        {/if}
      {/if}

      <span class="nav-group-label" aria-hidden="true">协议与运行时</span>
      <Tabs.Trigger class="console-nav-item" value="frames">
        <Activity class="nav-icon" />
        <span class="nav-text">IPC 监视器</span>
        {#if detailedCapture}
          <span class="nav-pill capture">采集</span>
        {:else if errorCount > 0}
          <span class="nav-pill err">{errorCount}</span>
        {/if}
      </Tabs.Trigger>
      <Tabs.Trigger class="console-nav-item" value="modules">
        <Cpu class="nav-icon" />
        <span class="nav-text">模块状态</span>
      </Tabs.Trigger>
      <Tabs.Trigger class="console-nav-item" value="capabilities">
        <Radio class="nav-icon" />
        <span class="nav-text">内核能力</span>
      </Tabs.Trigger>

      <span class="nav-group-label" aria-hidden="true">调试版本</span>
      <Tabs.Trigger class="console-nav-item" value="versions">
        <GitBranch class="nav-icon" />
        <span class="nav-text">版本管理</span>
      </Tabs.Trigger>
    </Tabs.List>

    <div class="sidebar-ctx" aria-label="当前运行时上下文">
      <div class="ctx-row">
        <span class="ctx-key">配置</span>
        <span class="ctx-val" title={runtimeProfileLabel}>{runtimeProfileLabel}</span>
      </div>
      <div class="ctx-row">
        <span class="ctx-key">模式</span>
        <span class="ctx-val">{runtimeModeLabel}</span>
      </div>
      <div class="ctx-row">
        <span class="ctx-key">内核</span>
        <span class="ctx-val" data-tone={runtimeCoreTone}>
          <i class="ctx-dot" aria-hidden="true"></i>{runtimeCoreLabel}
        </span>
      </div>
    </div>
  </aside>

  <div class="console-main">
    {#if subTab === 'diagnostics' && hasDiagnostics}
      <DiagnosticsPanel
        desktop
        mode="trace"
        initialHost={pendingTraceHost}
        pendingNonce={handoffNonce}
        onInspectCache={hasDnsCache ? handleInspectCache : undefined}
      />
    {:else if subTab === 'cache' && hasDnsCache}
      <DiagnosticsPanel
        desktop
        mode="cache"
        pendingDomain={pendingCacheDomain}
        pendingNonce={handoffNonce}
        onTraceTarget={hasDiagnostics ? handleTraceTarget : undefined}
      />
    {:else if subTab === 'modules'}
      <ModuleDiagnosticsPanel embedded />
    {:else if subTab === 'capabilities'}
      <div class="h-full overflow-y-auto p-3"><CapabilitiesTab /></div>
    {:else if subTab === 'versions'}
      <VersionManagementPanel embedded />
    {:else}
      <div class="ipc-console" role="region" aria-label="IPC 监视器">
        <header class="debug-toolbar" aria-label="IPC 帧操作">
          <div class="debug-toolbar-left">
            <span class="debug-toolbar-meta">
              {hasMore ? `${frames.length}+` : frames.length} 帧 · TX {txCount} / RX {rxCount}
            </span>
            {#if errorCount > 0}
              <Badge variant="destructive" class="err-count-badge">{errorCount} ERR</Badge>
            {/if}
          </div>

          <div class="debug-actions">
            <div class="ipc-search-wrap">
              <Search class="ipc-search-icon" aria-hidden="true" />
              <Input
                bind:value={searchQuery}
                type="search"
                placeholder="筛选方法/负载"
                aria-label="筛选 IPC 帧关键字"
                class="ipc-search-input"
              />
            </div>

            <Button
              variant={errorsOnly ? 'destructive' : 'outline'}
              size="sm"
              class="ipc-err-toggle"
              onclick={() => (errorsOnly = !errorsOnly)}
              aria-pressed={errorsOnly}
              aria-label="仅看错误帧"
              title="仅显示失败或含错误的 IPC 帧"
            >
              <AlertCircle />仅错误
            </Button>

            <Select.Root type="single" bind:value={filterType}>
              <Select.Trigger size="sm" class="debug-filter" aria-label="筛选 IPC 帧类型">
                {filterType === 'all' ? '全部类型' : filterType}
              </Select.Trigger>
              <Select.Content>
                {#each FRAME_TYPES as t}
                  <Select.Item value={t} label={t === 'all' ? '全部类型' : t} />
                {/each}
              </Select.Content>
            </Select.Root>

            <Button
              variant={detailedCapture ? 'default' : 'outline'}
              size="sm"
              class="ipc-capture-btn"
              disabled={captureBusy}
              onclick={toggleCapture}
              aria-pressed={detailedCapture}
              title="默认记录摘要；详细采集在 5 分钟或 10 MiB 后自动停止"
            >
              <Radio />{#if detailedCapture}停止采集{:else}详细采集{/if}
            </Button>

            <Button
              variant="ghost"
              size="icon-sm"
              onclick={toggleExpandAll}
              aria-pressed={expandAll}
              aria-label={expandAll ? '折叠全部 IPC 帧' : '展开全部 IPC 帧'}
              title={expandAll ? '折叠全部 IPC 帧' : '展开全部 IPC 帧'}
            >
              <ChevronsUpDown />
            </Button>
            <Button
              onclick={() => (autoRefresh = !autoRefresh)}
              variant="ghost"
              size="icon-sm"
              aria-label={autoRefresh ? '暂停自动刷新' : '继续自动刷新'}
              title={autoRefresh ? '暂停自动刷新' : '继续自动刷新'}
            >
              {#if autoRefresh}<Pause />{:else}<Play />{/if}
            </Button>
            <Button
              onclick={copyVisibleFrames}
              disabled={visibleFrames.length === 0}
              variant="ghost"
              size="icon-sm"
              aria-label="复制当前筛选的脱敏 IPC 帧"
              title="复制当前筛选的脱敏 IPC 帧，省略 payload 与错误正文"
            >
              <Clipboard />
            </Button>
            <Button
              onclick={() => refresh({ replace: true })}
              variant="ghost"
              size="icon-sm"
              disabled={refreshing || clearing}
              aria-label="刷新 IPC 帧"
              title="刷新 IPC 帧"
            >
              <RefreshCcw class={refreshing ? 'animate-spin' : undefined} />
            </Button>
            <Button
              onclick={requestClearAll}
              variant="destructive"
              size={clearArmed ? 'sm' : 'icon-sm'}
              disabled={clearing}
              aria-label={clearArmed ? '确认清空' : '清空 IPC 帧'}
              title={clearArmed ? '确认清空' : '清空 IPC 帧'}
            >
              <Trash2 />{#if clearArmed}确认清空{/if}
            </Button>
          </div>
        </header>

        {#if feedback}
          <div
            class="debug-feedback"
            class:error={feedback.kind === 'error'}
            class:info={feedback.kind === 'info'}
            role="status"
            aria-live="polite"
          >
            {feedback.message}
          </div>
        {/if}

        {#if loadError && visibleFrames.length > 0}
          <div class="debug-inline-error" role="alert">
            <span>刷新失败，当前仍显示上一批数据：{loadError}</span>
            <Button variant="outline" size="xs" onclick={() => refresh({ replace: true })} disabled={refreshing}>
              重试
            </Button>
          </div>
        {/if}

        <div class="ipc-split">
          <div class="debug-frame-list" role="region" aria-label="IPC 帧流">
            {#if loading && frames.length === 0}
              <div class="ipc-empty">加载中…</div>
            {:else if loadError && visibleFrames.length === 0}
              <div class="debug-load-error" role="alert">
                <span>IPC 调试数据加载失败：{loadError}</span>
                <Button variant="outline" size="xs" onclick={() => refresh({ replace: true })}>重试</Button>
              </div>
            {:else if visibleFrames.length === 0}
              <div class="ipc-empty">
                {searchQuery.trim() || errorsOnly ? '当前筛选条件下没有匹配帧' : '暂无捕获的 IPC 帧'}
              </div>
            {:else}
              {#each visibleFrames as frame (frame.id)}
                <div
                  class="debug-row"
                  class:selected={selectedFrame?.id === frame.id}
                  class:expanded={expandedIds.has(frame.id)}
                  class:has-error={isFrameError(frame)}
                >
                  <div class="debug-row-head">
                    <button
                      data-slot="surface-button"
                      class="debug-main"
                      onclick={() => selectFrame(frame.id)}
                    >
                      <span class="debug-dir" style="color: {dirColor(frame.direction)}">{dirLabel(frame.direction)}</span>
                      <span class="debug-summary">{frameSummary(frame)}</span>
                      {#if frame.elapsedMs != null}
                        <span
                          class="debug-ms"
                          class:slow={frame.elapsedMs > 200}
                          class:very-slow={frame.elapsedMs > 500}
                        >
                          {frame.elapsedMs}ms
                        </span>
                        <span
                          class="debug-bar"
                          style="width: {Math.min(Math.max(frame.elapsedMs / 10, 4), 48)}px; background: {frame.elapsedMs > 500 ? 'var(--destructive)' : frame.elapsedMs > 200 ? 'var(--warning)' : '#22C55E'};"
                        ></span>
                      {/if}
                      {#if isFrameError(frame)}
                        <span class="debug-err-mark" title={frame.error ?? 'error'}>ERR</span>
                      {/if}
                      <span class="debug-ts">{fmtTime(frame.atMs)}</span>
                      <span class="debug-id">#{frame.id}</span>
                    </button>
                    <Button
                      class="debug-frame-copy"
                      variant="ghost"
                      size="icon-xs"
                      title={`复制 IPC 帧 #${frame.id} 的脱敏元数据（省略payload与错误正文）`}
                      aria-label={`复制 IPC 帧 #${frame.id}`}
                      onclick={() => void copyFrame(frame)}
                    >
                      <Clipboard />
                    </Button>
                  </div>
                  {#if expandedIds.has(frame.id)}
                    <div class="debug-body">
                      {#if frame.error}
                        <div class="debug-err-body">{frame.error}</div>
                      {/if}
                      <pre class="debug-json">{fmtPayload(frame.payload)}</pre>
                    </div>
                  {/if}
                </div>
              {/each}

              {#if hasMore}
                <div class="debug-more">
                  <Button variant="outline" size="sm" class="debug-load-more" onclick={loadMore} disabled={loadingMore}>
                    {loadingMore ? '加载中…' : '加载更多'}
                  </Button>
                </div>
              {/if}
            {/if}
          </div>

          <aside class="ipc-inspector" aria-label="IPC 帧检查器">
            {#if selectedFrame}
              <header class="inspector-head">
                <div class="inspector-title">
                  <span class="inspector-dir" style="color: {dirColor(selectedFrame.direction)}">
                    {dirLabel(selectedFrame.direction)}
                  </span>
                  <strong class="mono">#{selectedFrame.id}</strong>
                  <Badge variant="secondary" class="inspector-type">{selectedFrame.frameType}</Badge>
                </div>
                <Button
                  variant="outline"
                  size="xs"
                  onclick={() => void copyFrame(selectedFrame)}
                  title="复制该帧的脱敏元数据（省略 payload 与错误正文）"
                >
                  <Clipboard />复制元数据
                </Button>
              </header>

              <div class="inspector-meta">
                <div class="meta-cell">
                  <span class="meta-k">摘要</span>
                  <span class="meta-v">{frameSummary(selectedFrame)}</span>
                </div>
                <div class="meta-pair">
                  <div class="meta-cell">
                    <span class="meta-k">时间戳</span>
                    <span class="meta-v mono">{fmtFullTime(selectedFrame.atMs)}</span>
                  </div>
                  <div class="meta-cell">
                    <span class="meta-k">耗时</span>
                    <span class="meta-v mono">
                      {selectedFrame.elapsedMs != null ? `${selectedFrame.elapsedMs}ms` : '—'}
                    </span>
                  </div>
                </div>
              </div>

              <div class="inspector-body">
                {#if selectedFrame.error}
                  <div class="debug-err-body">{selectedFrame.error}</div>
                {/if}
                <pre class="inspector-json">{fmtPayload(selectedFrame.payload)}</pre>
              </div>
            {:else}
              <div class="inspector-empty">选择左侧任意 IPC 帧查看结构化负载与耗时明细</div>
            {/if}
          </aside>
        </div>
      </div>
    {/if}
  </div>
</Tabs.Root>

<style>
  :global(.debug-console) {
    display: flex;
    flex: 1;
    width: 100%;
    min-height: 0;
    flex-direction: row;
    gap: 0;
    overflow: hidden;
  }

  .console-sidebar {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    width: 184px;
    flex-shrink: 0;
    border-right: 1px solid var(--border);
    background: var(--surface);
    overflow: hidden;
  }

  :global(.console-nav-list) {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    justify-content: flex-start;
    width: 100%;
    height: auto;
    padding: 12px 10px;
    gap: 3px;
    background: transparent;
    border-radius: 0;
  }

  .nav-group-label {
    padding: 14px 10px 5px;
    font-size: 10.5px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--muted-foreground);
    user-select: none;
  }

  .nav-group-label:first-child {
    padding-top: 2px;
  }

  :global(.console-nav-item) {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: flex-start;
    gap: 9px;
    width: 100%;
    height: 34px;
    padding: 0 10px;
    border-radius: 8px;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--muted-foreground);
    text-align: left;
  }

  :global(.console-nav-item:hover) {
    color: var(--foreground);
    background: var(--muted);
  }

  :global(.console-nav-item .nav-icon) {
    width: 15px;
    height: 15px;
    flex-shrink: 0;
    opacity: 0.9;
  }

  .nav-text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .nav-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 16px;
    padding: 0 5px;
    border-radius: 999px;
    font-family: var(--font-mono);
    font-size: 9.5px;
    font-weight: 600;
    flex-shrink: 0;
  }

  .nav-pill.capture {
    background: color-mix(in srgb, var(--primary) 16%, transparent);
    color: var(--primary);
  }

  .nav-pill.err {
    background: color-mix(in srgb, var(--destructive) 16%, transparent);
    color: var(--destructive);
  }

  .sidebar-ctx {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 10px 12px;
    border-top: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 22%, transparent);
    flex-shrink: 0;
  }

  .ctx-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 10.5px;
    min-width: 0;
  }

  .ctx-key {
    color: var(--muted-foreground);
    flex-shrink: 0;
  }

  .ctx-val {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--font-mono);
    font-size: 10.5px;
    color: var(--foreground);
  }

  .ctx-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--muted-foreground);
    flex-shrink: 0;
  }

  .ctx-val[data-tone='ok'] .ctx-dot {
    background: var(--success, #22c55e);
  }

  .ctx-val[data-tone='err'] .ctx-dot {
    background: var(--destructive);
  }

  .console-main {
    display: flex;
    flex: 1;
    min-width: 0;
    min-height: 0;
    flex-direction: column;
    overflow: hidden;
  }

  .ipc-console {
    display: flex;
    flex: 1;
    min-height: 0;
    flex-direction: column;
    overflow: hidden;
  }

  .debug-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 44px;
    padding: 0 12px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .debug-toolbar-left {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex-shrink: 0;
  }

  .debug-toolbar-meta {
    color: var(--muted-foreground);
    font-family: var(--font-mono);
    font-size: 10.5px;
    white-space: nowrap;
  }

  :global(.err-count-badge) {
    height: 17px;
    padding-inline: 5px;
    font-family: var(--font-mono);
    font-size: 9.5px;
  }

  .debug-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: auto;
    min-width: 0;
  }

  .ipc-search-wrap {
    position: relative;
    width: 100px;
    flex-shrink: 1;
  }

  @media (min-width: 1080px) {
    .ipc-search-wrap {
      width: 156px;
    }
  }

  :global(.ipc-search-icon) {
    position: absolute;
    top: 50%;
    left: 8px;
    z-index: 1;
    width: 12px;
    height: 12px;
    transform: translateY(-50%);
    color: var(--muted-foreground);
    pointer-events: none;
  }

  :global(.ipc-search-input) {
    height: 28px;
    padding-left: 25px;
    padding-right: 6px;
    font-family: var(--font-mono);
    font-size: 10.5px;
  }

  :global(.ipc-err-toggle),
  :global(.ipc-capture-btn) {
    height: 28px;
    padding-inline: 7px;
    font-size: 10.5px;
    white-space: nowrap;
  }

  :global(.debug-filter) {
    width: 96px;
    height: 28px;
    font-family: var(--font-mono);
    font-size: 10.5px;
    white-space: nowrap;
  }

  .ipc-split {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 300px;
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }

  @media (min-width: 1120px) {
    .ipc-split {
      grid-template-columns: minmax(0, 1fr) 360px;
    }
  }

  .debug-frame-list {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    font-size: 11px;
  }

  .ipc-empty {
    padding: 40px 16px;
    text-align: center;
    color: var(--muted-foreground);
    font-size: 12px;
  }

  .debug-row {
    flex-shrink: 0;
    border-bottom: 1px solid var(--border);
    border-left: 2px solid transparent;
    background: transparent;
    overflow: hidden;
    transition: background 0.08s ease;
  }

  .debug-row:hover {
    background: color-mix(in srgb, var(--muted) 55%, transparent);
  }

  .debug-row.selected {
    border-left-color: var(--primary);
    background: color-mix(in srgb, var(--primary) 8%, transparent);
  }

  .debug-row.has-error {
    background: color-mix(in srgb, var(--destructive) 5%, transparent);
  }

  .debug-row.has-error.selected {
    border-left-color: var(--destructive);
    background: color-mix(in srgb, var(--destructive) 10%, transparent);
  }

  .debug-row.expanded {
    background: color-mix(in srgb, var(--muted) 65%, transparent);
  }

  .debug-row-head {
    display: flex;
    align-items: stretch;
    min-width: 0;
  }

  .debug-main {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 5px 8px;
    border: none;
    background: transparent;
    color: inherit;
    cursor: pointer;
    font-size: inherit;
    text-align: left;
    flex: 1;
    min-width: 0;
  }

  :global(.debug-frame-copy) {
    align-self: center;
    flex-shrink: 0;
    margin-right: 4px;
    opacity: 0;
    transition: opacity 0.12s ease;
  }

  .debug-row:hover :global(.debug-frame-copy),
  .debug-row.selected :global(.debug-frame-copy),
  :global(.debug-frame-copy:focus-visible) {
    opacity: 1;
  }

  .debug-dir {
    font-family: var(--font-mono);
    font-weight: 700;
    font-size: 10px;
    min-width: 18px;
    flex-shrink: 0;
  }

  .debug-summary {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
    color: var(--foreground);
    min-width: 0;
  }

  .debug-ms {
    font-family: var(--font-mono);
    font-size: 9.5px;
    color: var(--muted-foreground);
    text-align: right;
    min-width: 28px;
    flex-shrink: 0;
  }

  .debug-ms.slow {
    color: var(--warning);
    font-weight: 600;
  }

  .debug-ms.very-slow {
    color: var(--destructive);
    font-weight: 700;
  }

  .debug-bar {
    height: 3px;
    border-radius: 1.5px;
    flex-shrink: 0;
    opacity: 0.65;
  }

  .debug-err-mark {
    color: var(--destructive);
    font-family: var(--font-mono);
    font-weight: 700;
    font-size: 9.5px;
    flex-shrink: 0;
  }

  .debug-ts {
    font-family: var(--font-mono);
    font-size: 9.5px;
    color: var(--muted-foreground);
    opacity: 0.72;
    flex-shrink: 0;
  }

  .debug-id {
    font-family: var(--font-mono);
    font-size: 9px;
    color: var(--muted-foreground);
    opacity: 0.45;
    flex-shrink: 0;
  }

  .debug-body {
    padding: 0 10px 8px;
    border-top: 1px solid var(--border);
  }

  .debug-err-body {
    padding: 6px 8px;
    margin-bottom: 8px;
    border-radius: 5px;
    border: 1px solid color-mix(in srgb, var(--destructive) 25%, var(--border));
    background: color-mix(in srgb, var(--destructive) 8%, var(--card));
    color: var(--destructive);
    font-size: 10.5px;
    font-family: var(--font-mono);
    user-select: text;
    -webkit-user-select: text;
    overflow-wrap: anywhere;
  }

  .debug-json {
    margin: 6px 0 0;
    padding: 6px 8px;
    border-radius: 5px;
    background: var(--muted);
    color: var(--foreground);
    font-size: 10px;
    font-family: var(--font-mono);
    line-height: 1.45;
    overflow: auto;
    white-space: pre;
    max-height: 220px;
    user-select: text;
    -webkit-user-select: text;
  }

  .ipc-inspector {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    border-left: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 18%, transparent);
    overflow: hidden;
  }

  .inspector-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 38px;
    padding: 0 12px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .inspector-title {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: 11.5px;
  }

  .inspector-dir {
    font-family: var(--font-mono);
    font-weight: 700;
    font-size: 10.5px;
  }

  :global(.inspector-type) {
    height: 18px;
    padding-inline: 6px;
    font-family: var(--font-mono);
    font-size: 10px;
  }

  .inspector-meta {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .meta-pair {
    display: grid;
    grid-template-columns: minmax(0, 1.4fr) minmax(0, 0.8fr);
    gap: 8px;
  }

  .meta-cell {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .meta-k {
    font-size: 9.5px;
    color: var(--muted-foreground);
  }

  .meta-v {
    font-size: 11px;
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .mono {
    font-family: var(--font-mono);
  }

  .inspector-body {
    flex: 1;
    min-height: 0;
    padding: 10px 12px;
    overflow: auto;
    overscroll-behavior: contain;
  }

  .inspector-json {
    margin: 0;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--card);
    color: var(--foreground);
    font-size: 10.5px;
    font-family: var(--font-mono);
    line-height: 1.5;
    overflow-x: auto;
    white-space: pre;
    user-select: text;
    -webkit-user-select: text;
  }

  .inspector-empty {
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: center;
    padding: 24px;
    text-align: center;
    color: var(--muted-foreground);
    font-size: 11.5px;
  }

  :global(.debug-load-more) {
    min-width: 112px;
  }

  .debug-more {
    display: flex;
    flex-shrink: 0;
    justify-content: center;
    padding: 10px 0 8px;
  }

  .debug-load-error {
    margin: 24px auto;
    max-width: 520px;
    padding: 10px 12px;
    border: 1px solid color-mix(in srgb, var(--destructive) 25%, var(--border));
    border-radius: 6px;
    background: color-mix(in srgb, var(--destructive) 6%, var(--card));
    color: var(--destructive);
    font-size: 11px;
    line-height: 1.5;
    overflow-wrap: anywhere;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }

  .debug-feedback {
    flex-shrink: 0;
    padding: 6px 12px;
    border-bottom: 1px solid color-mix(in srgb, var(--success, #22c55e) 24%, var(--border));
    background: color-mix(in srgb, var(--success, #22c55e) 8%, transparent);
    color: var(--success, #22c55e);
    font-size: 10.5px;
  }

  .debug-feedback.error {
    border-bottom-color: color-mix(in srgb, var(--destructive) 25%, var(--border));
    background: color-mix(in srgb, var(--destructive) 8%, transparent);
    color: var(--destructive);
  }

  .debug-feedback.info {
    border-bottom-color: color-mix(in srgb, var(--primary) 24%, var(--border));
    background: color-mix(in srgb, var(--primary) 7%, transparent);
    color: var(--foreground);
  }

  .debug-inline-error {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid color-mix(in srgb, var(--destructive) 25%, var(--border));
    background: color-mix(in srgb, var(--destructive) 6%, transparent);
    color: var(--destructive);
    font-size: 10.5px;
  }

  @media (max-width: 780px) {
    :global(.debug-console) {
      flex-direction: column;
    }

    .console-sidebar {
      width: 100%;
      flex-direction: row;
      align-items: center;
      border-right: none;
      border-bottom: 1px solid var(--border);
    }

    :global(.console-nav-list) {
      flex-direction: row;
      padding: 6px 8px;
      overflow-x: auto;
    }

    .nav-group-label,
    .sidebar-ctx {
      display: none;
    }

    :global(.console-nav-item) {
      width: auto;
      flex-shrink: 0;
    }

    .ipc-split {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 1fr) 220px;
    }

    .ipc-inspector {
      border-left: none;
      border-top: 1px solid var(--border);
    }
  }
</style>
