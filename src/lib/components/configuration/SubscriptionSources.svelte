<script lang="ts">
  import { store } from '$lib/services/store.svelte';
  import { Choice } from '$lib/components/ui/choice';
  import { onMount, untrack } from 'svelte';
  import { useMobileNavigation } from '$lib/features/mobile/context';
  import { getMobilePlatformSnapshot, getMobileSubscriptionScheduleSnapshot } from '$lib/features/mobile/runtime';
  import { subscriptionScheduling, type SchedulePlatform } from '$lib/features/mobile/subscription-scheduling';
  import { subscriptionUsage, subscriptionFailureSummary } from '$lib/features/mobile/subscription-usage';
  import SubscriptionReconciliationDialog from '$lib/components/mobile/SubscriptionReconciliationDialog.svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { createLatestRequestGate } from '$lib/services/latest-request-gate.js';
  import { LayoutGrid, List } from '@lucide/svelte';
  import { getAppErrorMessage, handleAppError } from '$lib/services/core';
  import {
    listSubscriptions,
    syncSubscription,
    removeSubscription,
    getSubscriptionRemovalPreview,
    upsertSubscription,
    listProxyConfigs,
    syncAllSubscriptions,
    resetSubscriptionConditionalCache,
  } from '$lib/services/config';
  import { guiState } from '$lib/services/gui-state.svelte';
  import * as toast from '$lib/services/toast.svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import * as Dialog from '$lib/components/ui/dialog';
  import * as Select from '$lib/components/ui/select';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import type {
    SubscriptionProfile,
    SubscriptionUpsert,
    ProxyConfigProfile,
    SubscriptionRemovalPreview,
  } from '$lib/types/domain';

  let { mobile = false, sourceId }: { mobile?: boolean; sourceId?: string } = $props();
  let schedulePlatform = $state<SchedulePlatform>(untrack(() => mobile ? 'unknown' : 'desktop'));
  const mobileNavigation=untrack(()=>mobile ? useMobileNavigation() : null);
  let pendingNavigation: (() => void) | null = $state(null);
  let formOriginal = $state('');
  let discardForm = $state(false);
  let cacheResetTarget=$state.raw<SubscriptionProfile|null>(null),cacheResetBusy=$state(false),cacheResetSubmitted=$state(false),cacheResetMessage=$state<string|null>(null);
  const cacheResetAvailable=(sub:SubscriptionProfile)=>!sub.managedSource&&/条件请求记录|本地存储/.test(sub.lastError??'');
  function previewCacheReset(sub:SubscriptionProfile){cacheResetTarget=structuredClone($state.snapshot(sub));cacheResetSubmitted=false;cacheResetMessage=null;}
  let reconciliationTarget=$state.raw<SubscriptionProfile|null>(null);
  async function resetConditionalCache(){
    const target=cacheResetTarget;if(!target||cacheResetBusy||cacheResetSubmitted)return;cacheResetBusy=true;cacheResetSubmitted=true;
    try{const result=await resetSubscriptionConditionalCache(target.id,target.updatedAtUnixMs);cacheResetMessage=result.cleared?'该订阅条件记录已清理，配置材料保留。':'该订阅没有条件记录，配置材料保留。';}
    catch(error){cacheResetMessage=getAppErrorMessage(error,'清理结果未确认，请先核对；不会自动重试。');}
    finally{cacheResetBusy=false;}
  }

  const FORMAT_OPTIONS = [
    { value: 'auto', label: '自动检测' },
    { value: 'zero', label: 'Zero' },
    { value: 'clash', label: 'Clash' },
    { value: 'uri', label: '节点链接 (URI)' },
  ];

  const INTERVAL_OPTIONS = [
    { value: '0', label: '手动' },
    { value: '1800', label: '30 分钟' },
    { value: '3600', label: '1 小时' },
    { value: '21600', label: '6 小时' },
    { value: '43200', label: '12 小时' },
    { value: '86400', label: '24 小时' },
  ];

  const AUTO_CONFIG_VALUE = '__auto__';
  const VIEW_MODE_KEY = 'znet-subscriptions-view-mode';
  type ViewMode = 'card' | 'list';

  type FormState = {
    name: string;
    url: string;
    format: string;
    kernel: string;
    updateIntervalSecs: string;
    userAgent: string;
    targetProxyConfigId: string;
    enabled: boolean;
  };

  let subscriptions = $state<SubscriptionProfile[]>([]);
  let proxyConfigs = $state<ProxyConfigProfile[]>([]);
  let loading = $state(true);
  let loadError = $state<string | null>(null);
  let proxyConfigsError = $state<string | null>(null);
  let syncingId = $state<string | null>(null);
  let syncingAll = $state<{ done: number; total: number } | null>(null);
  let togglingId = $state<string | null>(null);
  let showForm = $state(false);
  let saving = $state(false);
  let formError = $state<string | null>(null);
  let removingId = $state<string | null>(null);
  let deleteTarget = $state<SubscriptionProfile | null>(null);
  let deletePreview = $state<SubscriptionRemovalPreview | null>(null);
  let deletePreviewLoading = $state(false);
  let removeAssociatedConfig = $state(false);
  let editingId = $state<string | null>(null);
  let searchQuery = $state('');
  let viewMode = $state<ViewMode>('list');

  let form = $state<FormState>(emptyForm());
  const busy = $derived(
    syncingId !== null || syncingAll !== null || togglingId !== null || saving || removingId !== null
  );
  const proxyConfigOptions = $derived([
    { value: AUTO_CONFIG_VALUE, label: '自动创建' },
    ...proxyConfigs.map(config => ({ value: config.id, label: `${config.name} (${config.id})` })),
  ]);

  const scopedSources = $derived(sourceId ? subscriptions.filter(source => source.id === sourceId) : subscriptions);
  const filtered = $derived(
    searchQuery.trim()
      ? scopedSources.filter(s =>
          s.name.toLowerCase().includes(searchQuery.trim().toLowerCase()) ||
          s.url.toLowerCase().includes(searchQuery.trim().toLowerCase())
        )
      : scopedSources
  );

  function loadViewMode(): ViewMode {
    try {
      return localStorage.getItem(VIEW_MODE_KEY) === 'card' ? 'card' : 'list';
    } catch {
      return 'list';
    }
  }

  function setViewMode(mode: ViewMode) {
    viewMode = mode;
    try {
      localStorage.setItem(VIEW_MODE_KEY, mode);
    } catch {
      // View preference persistence is best effort.
    }
  }

  function managedPluginLabel(pluginId: string): string {
    const segments = pluginId.split('.').filter(Boolean);
    const hostSuffix = segments.at(-1)?.toLowerCase();
    const candidate = hostSuffix === 'znet-sink' && segments.length > 1
      ? segments.at(-2)!
      : segments.at(-1) ?? pluginId;
    return candidate
      .split(/[-_]/)
      .filter(Boolean)
      .map(part => part.charAt(0).toUpperCase() + part.slice(1))
      .join(' ');
  }

  function emptyForm(): FormState {
    return {
      name: '',
      url: '',
      format: 'auto',
      kernel: 'zero',
      updateIntervalSecs: '0',
      userAgent: '',
      targetProxyConfigId: AUTO_CONFIG_VALUE,
      enabled: true,
    };
  }

  const refreshGate = createLatestRequestGate();

  async function refresh(showLoading = true) {
    const request = refreshGate.begin();
    if (showLoading) loading = true;
    loadError = null;
    proxyConfigsError = null;
    const [subscriptionsResult, configsResult] = await Promise.allSettled([
      listSubscriptions(),
      listProxyConfigs(),
    ]);
    if (!refreshGate.canApply(request)) return;

    if (subscriptionsResult.status === 'fulfilled') {
      subscriptions = subscriptionsResult.value;
    } else {
      loadError = getAppErrorMessage(subscriptionsResult.reason, '加载订阅列表失败');
      handleAppError(subscriptionsResult.reason, '加载订阅列表失败');
    }
    if (configsResult.status === 'fulfilled') {
      proxyConfigs = configsResult.value;
    } else {
      proxyConfigs = [];
      proxyConfigsError = getAppErrorMessage(configsResult.reason, '加载关联配置失败');
    }
    if (refreshGate.isLatest(request)) loading = false;
  }

  async function handleSync(id: string) {
    if (busy) return;
    syncingId = id;
    try {
      await syncSubscription(id);
      await refresh(false);
      toast.success(mobile && !guiState.connection?.coreAvailable ? '订阅材料已同步，运行态待应用' : '订阅同步完成');
    } catch (e) {
      handleAppError(e, '同步订阅失败');
    } finally {
      syncingId = null;
    }
  }

  async function handleSyncAll() {
    const list = subscriptions;
    if (list.length === 0 || busy) return;
    const eligible = list.filter(s => s.enabled && !s.managedSource);
    if (eligible.length === 0) {
      toast.warning('没有已启用的订阅可同步');
      return;
    }
    syncingAll = { done: 0, total: eligible.length };
    try {
      const outcome = await syncAllSubscriptions();
      syncingAll = { done: outcome.total, total: outcome.total };
      await refresh(false);
      if (outcome.failed === 0) {
        toast.success(`全部同步完成 (${outcome.succeeded}/${outcome.total})`);
      } else {
        toast.warning(`同步完成：成功 ${outcome.succeeded}/${outcome.total}，失败 ${outcome.failed}`);
      }
    } catch (e) {
      handleAppError(e, '批量同步订阅失败');
    } finally {
      syncingAll = null;
    }
  }

  async function handleToggleEnabled(sub: SubscriptionProfile) {
    if (busy || sub.managedSource) return;
    togglingId = sub.id;
    try {
      await upsertSubscription({
        id: sub.id,
        name: sub.name,
        url: sub.url,
        enabled: !sub.enabled,
        format: canonicalFormat(sub.format),
        kernel: sub.kernel || 'zero',
        updateIntervalSecs: sub.updateIntervalSecs,
        userAgent: sub.userAgent,
        useProxy: sub.useProxy,
        nodeFilter: sub.nodeFilter,
        websiteUrl: sub.websiteUrl,
        reloadAfterUpdate: sub.reloadAfterUpdate,
        probeAfterUpdate: sub.probeAfterUpdate,
        removeFailedNodesAfterProbe: sub.removeFailedNodesAfterProbe,
        sendDeviceId: sub.sendDeviceId,
        preserveRules: sub.preserveRules,
        preferProfileDns: sub.preferProfileDns,
        fetchSiteIcon: sub.fetchSiteIcon,
        targetProxyConfigId: sub.targetProxyConfigId,
      });
      await refresh(false);
    } catch (e) {
      handleAppError(e, '切换启用状态失败');
    } finally {
      togglingId = null;
    }
  }

  async function requestRemove(sub: SubscriptionProfile) {
    if (busy) return;
    deleteTarget = sub;
    deletePreview = null;
    removeAssociatedConfig = false;
    deletePreviewLoading = true;
    try {
      deletePreview = await getSubscriptionRemovalPreview(sub.id);
    } catch (cause) {
      handleAppError(cause, '读取订阅关联项失败');
    } finally {
      deletePreviewLoading = false;
    }
  }

  function closeDelete() {
    if (removingId !== null) return;
    deleteTarget = null;
    deletePreview = null;
    removeAssociatedConfig = false;
  }

  async function handleRemove() {
    if (!deleteTarget || busy) return;
    const target = deleteTarget;
    removingId = target.id;
    try {
      const outcome = await removeSubscription(target.id, removeAssociatedConfig);
      deleteTarget = null;
      deletePreview = null;
      await refresh(false);
      toast.success(outcome.removedProxyConfig ? '订阅及关联配置已删除' : '订阅已删除');
    } catch (e) {
      handleAppError(e, '删除订阅失败');
    } finally {
      removingId = null;
    }
  }

  function openCreate() {
    if (busy) return;
    editingId = null;
    form = emptyForm();
    formError = null;
    formOriginal = JSON.stringify(form);
    discardForm=false;
    showForm = true;
  }

  function openEdit(sub: SubscriptionProfile) {
    if (busy || sub.managedSource) return;
    editingId = sub.id;
    form = {
      name: sub.name,
      url: sub.url,
      format: canonicalFormat(sub.format),
      kernel: sub.kernel || 'zero',
      updateIntervalSecs: String(sub.updateIntervalSecs ?? 0),
      userAgent: sub.userAgent ?? '',
      targetProxyConfigId: sub.targetProxyConfigId ?? AUTO_CONFIG_VALUE,
      enabled: sub.enabled,
    };
    formError = null;
    formOriginal = JSON.stringify(form);
    discardForm=false;
    showForm = true;
  }

  $effect(() => {
    if (!mobileNavigation || !showForm) return;
    return mobileNavigation.guardBeforeLeave(continueNavigation => {
      if (!showForm) return true;
      if (saving) return false;
      if (JSON.stringify(form)!==formOriginal) { pendingNavigation=continueNavigation; discardForm=true; return false; }
      showForm=false; return true;
    });
  });
  function discardFormDraft() {
    discardForm=false; showForm=false; formError=null;
    const resume=pendingNavigation; pendingNavigation=null; resume?.();
  }
  function closeForm() {
    if (saving) return;
    if (mobile && JSON.stringify(form) !== formOriginal) { discardForm=true; return; }
    showForm = false;
    formError = null;
  }

  async function handleSave() {
    if (!form.name.trim() || !form.url.trim() || busy) return;
    saving = true;
    formError = null;
    try {
      const existing = editingId ? subscriptions.find((item) => item.id === editingId) : undefined;
      const interval = Number(form.updateIntervalSecs);
      const input: SubscriptionUpsert = {
        id: editingId ?? undefined,
        name: form.name.trim(),
        url: form.url.trim(),
        format: canonicalFormat(form.format),
        kernel: form.kernel || undefined,
        updateIntervalSecs: interval > 0 ? interval : undefined,
        userAgent: form.userAgent.trim() || undefined,
        useProxy: existing?.useProxy,
        nodeFilter: existing?.nodeFilter,
        websiteUrl: existing?.websiteUrl,
        reloadAfterUpdate: existing?.reloadAfterUpdate,
        probeAfterUpdate: existing?.probeAfterUpdate,
        removeFailedNodesAfterProbe: existing?.removeFailedNodesAfterProbe,
        sendDeviceId: existing?.sendDeviceId,
        preserveRules: existing?.preserveRules,
        preferProfileDns: existing?.preferProfileDns,
        fetchSiteIcon: existing?.fetchSiteIcon,
        targetProxyConfigId:
          form.targetProxyConfigId === AUTO_CONFIG_VALUE ? undefined : form.targetProxyConfigId,
        enabled: form.enabled,
      };

      await upsertSubscription(input);
      showForm = false;
      await refresh(false);
      toast.success(editingId ? '订阅已更新' : '订阅已创建');
    } catch (e) {
      formError = getAppErrorMessage(e, '保存订阅失败');
      handleAppError(e, '保存订阅失败');
    } finally {
      saving = false;
    }
  }

  function formatTime(ms?: number): string {
    if (ms == null) return '从未同步';
    if (!Number.isSafeInteger(ms) || ms < 0 || Number.isNaN(new Date(ms).getTime())) return '未确认';
    return new Date(ms).toLocaleString('zh-CN', {
      month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit',
    });
  }

  function formatExpiry(ms?: number): string {
    if (ms == null) return '未提供';
    if (!Number.isSafeInteger(ms) || ms < 0 || Number.isNaN(new Date(ms).getTime())) return '未确认';
    const date = new Date(ms);
    return date.toLocaleDateString('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit' });
  }

  function daysUntil(ms?: number): number | null {
    if (ms == null || !Number.isSafeInteger(ms) || ms < 0 || Number.isNaN(new Date(ms).getTime())) return null;
    const diff = ms - Date.now();
    return Math.ceil(diff / 86_400_000);
  }

  function formatBytes(bytes?: number | null): string {
    if (bytes === undefined || bytes === null) return '—';
    if (bytes < 1024) return `${bytes} B`;
    const units = ['KB', 'MB', 'GB', 'TB'];
    let value = bytes / 1024;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit++;
    }
    return `${value.toFixed(1)} ${units[unit]}`;
  }

  function canonicalFormat(value: string): string {
    const normalized = (value || 'auto').trim().toLowerCase();
    if (normalized === 'auto') return 'auto';
    if (
      normalized === 'zero' ||
      normalized === 'zero-json' ||
      normalized === 'zero-base64-json' ||
      normalized === 'base64-json' ||
      normalized === 'znet-sink' ||
      normalized === 'znet-sink-base64'
    ) return 'zero';
    if (normalized.includes('clash') || normalized === 'yaml' || normalized === 'base64-yaml') {
      return 'clash';
    }
    if (
      normalized === 'uri' ||
      normalized === 'uri-list' ||
      normalized === 'base64-uri' ||
      normalized === 'nodes'
    ) {
      return 'uri';
    }
    return normalized;
  }

  function formatLabel(value: string): string {
    const canonical = canonicalFormat(value);
    return FORMAT_OPTIONS.find(option => option.value === canonical)?.label ?? canonical;
  }

  function proxyConfigName(id?: string): string {
    if (!id) return '自动创建';
    return proxyConfigs.find(c => c.id === id)?.name ?? '自动创建';
  }

  onMount(() => {
    viewMode = loadViewMode();
    let disposed = false;
    let unlistenSchedule: UnlistenFn | undefined;
    let scheduleRequest = 0;
    async function readSchedule() {
      const request = ++scheduleRequest;
      try {
        const platform = await getMobilePlatformSnapshot();
        if (!platform.mobile) {
          if (!disposed && request === scheduleRequest) schedulePlatform = 'desktop';
          return;
        }
        const snapshot = await getMobileSubscriptionScheduleSnapshot();
        if (!disposed && request === scheduleRequest) schedulePlatform = snapshot.storageError ? 'unknown' : 'mobile-foreground';
      } catch {
        if (!disposed && request === scheduleRequest) schedulePlatform = 'unknown';
      }
    }
    const resumeSchedule = () => { if (!document.hidden && mobile) void readSchedule(); };
    if (mobile) {
      document.addEventListener('visibilitychange', resumeSchedule);
      void listen('subscriptions:schedule-updated', () => void readSchedule()).then(stop => {
        if (disposed) stop(); else unlistenSchedule = stop;
      }).catch(() => {});
      void readSchedule();
    }
    let unlisten: UnlistenFn | undefined;
    // Attach before loading so a background completion cannot be missed.
    void listen('subscriptions:updated', () => { void refresh(false); })
      .then(stop => {
        if (disposed) { stop(); return; }
        unlisten = stop;
        void refresh();
      })
      .catch(() => { if (!disposed) void refresh(); });
    return () => {
      disposed = true; scheduleRequest++; refreshGate.reset(); unlisten?.(); unlistenSchedule?.();
      document.removeEventListener('visibilitychange', resumeSchedule);
    };
  });
</script>

<div class="desk-card flex-1 overflow-hidden flex flex-col animate-fade-in">
  <div class="panel-header">
    <div class="panel-title-group">
      <span class="panel-title">订阅管理</span>
      <span class="panel-subtitle">管理订阅、同步与关联配置</span>
    </div>
    <div class="header-actions">
      {#if !sourceId}
      {#if subscriptions.length > 0}
        <SegmentedControl.Root
          value={viewMode}
          onValueChange={(value) => setViewMode(value as ViewMode)}
          aria-label="订阅显示方式"
        >
          <SegmentedControl.Item value="card" size="icon" title="卡片视图" aria-label="卡片视图">
            <LayoutGrid class="h-3.5 w-3.5" />
          </SegmentedControl.Item>
          <SegmentedControl.Item value="list" size="icon" title="列表视图" aria-label="列表视图">
            <List class="h-3.5 w-3.5" />
          </SegmentedControl.Item>
        </SegmentedControl.Root>
      {/if}
      {#if subscriptions.length > 0}
        <Input bind:value={searchQuery} placeholder="搜索…" class="w-[180px] max-w-full" />
      {/if}
      {#if subscriptions.length > 0}
        <Button variant="outline" size="sm"  onclick={handleSyncAll} disabled={busy}>
          {#if syncingAll}
            <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" class="spin">
              <path d="M10 6A4 4 0 1 1 6 2M6 2L9 2L9 5"/>
            </svg>
            {syncingAll.done}/{syncingAll.total}
          {:else}
            <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
              <path d="M10 6A4 4 0 1 1 6 2M6 2L9 2L9 5"/>
            </svg>
            同步全部
          {/if}
        </Button>
      {/if}
      <Button variant="default" size="sm"  onclick={openCreate} disabled={loading || busy}>
        <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
          <line x1="6" y1="1" x2="6" y2="11"/><line x1="1" y1="6" x2="11" y2="6"/>
        </svg>
        新增
      </Button>
      {/if}
    </div>
  </div>

  {#if loading}
    <div class="panel-empty">加载中...</div>
  {:else if loadError}
    <div class="panel-empty" role="alert">
      <div class="empty-stack error-stack">
        <span>订阅列表加载失败</span>
        <span class="empty-hint">{loadError}</span>
        <Button variant="outline" size="sm"  onclick={() => refresh()}>重试</Button>
      </div>
    </div>
  {:else if subscriptions.length === 0 && !showForm}
    <div class="panel-empty">
      <div class="empty-stack">
        <svg width="36" height="36" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" class="empty-icon">
          <path d="M21 12a9 9 0 1 1-6.219-8.56"/>
          <path d="M12 7v5l3 3"/>
        </svg>
        <span>暂无订阅</span>
        <span class="empty-hint">添加订阅链接以自动获取节点配置</span>
      </div>
    </div>
  {:else}
    <div class="list-scroll" class:card-view={viewMode === 'card'}>
      {#if sourceId && !filtered.length}<p role="status">原来源已移除或暂不可读取；不会改为管理其它来源。</p>{/if}
      {#if filtered.length === 0 && searchQuery}
        <div class="panel-empty">无匹配结果</div>
      {/if}
      {#each filtered as sub (sub.id)}
        {@const usage=subscriptionUsage(sub)}
        {@const failure=subscriptionFailureSummary(sub.lastError)}
        <div class="list-row" class:disabled={!sub.enabled}>
          <div class="row-main">
            <div class="row-top">
              <Switch
                size="sm"
                checked={sub.enabled}
                onCheckedChange={() => handleToggleEnabled(sub)}
                title={sub.managedSource ? '启用状态由来源插件管理' : sub.enabled ? '参与自动同步；手动同步独立可用' : '自动同步已暂停；缓存保留，仍可手动同步'}
                disabled={busy}
                aria-label={sub.managedSource ? '插件托管订阅' : sub.enabled ? '暂停自动同步' : '参与自动同步'}
              />

              <span class="row-name">{sub.name}</span>

              {#if sub.managedSource}
                <span class="row-tag info-tag">由 {managedPluginLabel(sub.managedSource.pluginId)} 托管</span>
              {/if}

              {#if sub.lastError}
                <span class="row-tag error-tag">{failure?.unknown ? '结果待核对' : '同步失败'}</span>
              {:else if sub.lastSyncAtUnixMs}
                <span class="row-tag ok-tag">上次已同步</span>
              {:else}
                <span class="row-tag muted-tag">未同步</span>
              {/if}
              {#if !sub.enabled}<span class="row-tag muted-tag">{sub.managedSource ? '来源已停用' : '自动同步已暂停'}</span>{/if}

              {#if sub.nodeCount !== undefined}
                <span class="row-tag info-tag">{sub.nodeCount} 节点</span>
              {/if}
              <span class="row-tag outline-tag">{formatLabel(sub.format)}</span>
              {#if sub.updateIntervalSecs}
                <span class="row-tag outline-tag" title="已保存的自动同步周期意图">⏱ {schedulePlatform === 'desktop' ? '自动' : '周期意图'}</span>
              {/if}
            </div>

            <div class="row-meta">
              <span class="font-mono row-url" title={sub.url}>{sub.url}</span>
            </div>

            {#if sub.managedSource}
              <div class="row-meta-line">
                <span>来源: {sub.managedSource.sourceName ?? sub.managedSource.providerId}</span>
                <span class="row-sep">·</span>
                <span class="font-mono">{sub.managedSource.remoteSubscriptionId}</span>
              </div>
            {/if}

            <div class="row-meta-line">
              <span>最近成功检查: {formatTime(sub.lastSyncAtUnixMs)}</span>
              <span class="row-sep">·</span>
              <span>配置: {proxyConfigName(sub.targetProxyConfigId)}</span>
              {#if sub.expireAtUnixMs != null}
                <span class="row-sep">·</span>
                <span class:expire-warn={daysUntil(sub.expireAtUnixMs) !== null && daysUntil(sub.expireAtUnixMs)! < 7}>
                  到期: {formatExpiry(sub.expireAtUnixMs)}
                  {#if daysUntil(sub.expireAtUnixMs) !== null}
                    <span class="expire-days">{sub.expireAtUnixMs < Date.now() ? `(已过期 ${Math.abs(daysUntil(sub.expireAtUnixMs)!)} 天)` : `(剩 ${daysUntil(sub.expireAtUnixMs)} 天)`}</span>
                  {/if}
                </span>
              {:else}
                <span>有效期：未提供</span>
              {/if}
            </div>

            {#if mobile && subscriptionScheduling(sub, schedulePlatform)}
              <p class="row-meta-line" aria-label="订阅调度状态">{subscriptionScheduling(sub, schedulePlatform)}</p>
            {/if}

              <div class="traffic-bar-wrap" aria-label="来源提供的用量与额度">
                {#if usage.percent!==null}
                <div class="traffic-bar-track">
                  <div
                    class="traffic-bar-fill"
                    class:warn={usage.percent >= 90}
                    style="width: {usage.percent}%"
                  ></div>
                </div>
                {/if}
                <span class="traffic-label">
                  来源已用 {formatBytes(usage.used)} / 总量 {formatBytes(usage.total)}
                  {#if !usage.aggregate}(↑{formatBytes(usage.upload)} ↓{formatBytes(usage.download)}){/if}
                  {#if usage.percent!==null}<span class="traffic-percent">{usage.percent.toFixed(1)}%</span>{/if}
                  {#if usage.overQuota}<span class="expire-warn">已超过来源总量</span>{/if}
                </span>
              </div>
              {#if usage.invalid}<p class="row-meta-line">来源数值无法确认，未用超出安全范围或格式错误的数据计算额度。</p>{/if}
              <p class="row-meta-line">来源最近提供的用量缓存；额度采样时间未提供，检查时间不等于额度采样时间。</p>

            {#if failure}
              <span class="row-error" role="status">{failure.message}</span>
            {/if}
            {#if !sub.managedSource && subscriptionFailureSummary(sub.lastError)?.unknown}<Button variant="outline" onclick={()=>reconciliationTarget=structuredClone($state.snapshot(sub))}>核对未知结果</Button>{/if}
            {#if cacheResetAvailable(sub)}<Button variant="outline" disabled={busy||cacheResetBusy} onclick={()=>previewCacheReset(sub)}>重置条件请求记录</Button>{/if}
          </div>

          <div class="row-actions">
            <Button variant="ghost" size="icon-sm"

              onclick={(e: MouseEvent) => { e.stopPropagation(); if(sub.managedSource)store.openTab('plugins');else handleSync(sub.id); }}
              disabled={busy || (!!sourceId && (sub.managedSource ? !store.isNavOperable('plugins') : !store.isActionOperable('proxyConfig.upsert') || !!failure?.unknown))}
              title={sub.managedSource ? '前往来源插件' : '同步订阅'}
              aria-label={sub.managedSource ? '前往来源插件' : '同步订阅'}
            >
              <svg
                width="14" height="14" viewBox="0 0 12 12" fill="none" stroke="currentColor"
                stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"
                class="{syncingId === sub.id ? 'spin' : ''}"
              >
                <path d="M10 6A4 4 0 1 1 6 2M6 2L9 2L9 5"/>
              </svg>
            </Button>
            {#if !sub.managedSource && !sourceId}
              <Button variant="ghost" size="icon-sm"
                onclick={(e: MouseEvent) => { e.stopPropagation(); openEdit(sub); }}
                disabled={busy}
                title="编辑订阅"
                aria-label="编辑订阅"
              >
                <svg width="14" height="14" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M8.5 1.5l2 2L4 10H2V8z"/>
                </svg>
              </Button>
            {/if}
            {#if !sub.managedSource}
              <Button variant="destructive" size="icon-sm"
                onclick={(e: MouseEvent) => { e.stopPropagation(); requestRemove(sub); }}
                disabled={busy}
                title="删除订阅"
                aria-label="删除订阅"
              >
                <svg width="14" height="14" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round">
                  <path d="M2 3h8M4.5 3V2h3v1M3 3l.5 7h5L9 3"/>
                </svg>
              </Button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>

<Dialog.Root bind:open={showForm}>
  <Dialog.Content class="sm:max-w-[560px]" showCloseButton={false} onEscapeKeydown={event => { event.preventDefault(); closeForm(); }} onInteractOutside={event => { event.preventDefault(); closeForm(); }}>
    <Button variant="ghost" size="sm" class="absolute top-3 right-3 z-10" disabled={saving} aria-label="关闭订阅编辑器" onclick={closeForm}>关闭</Button>
    <form
      class="subscription-form"
      onsubmit={(event) => {
        event.preventDefault();
        void handleSave();
      }}
    >
      <Dialog.Header>
        <Dialog.Title>{editingId ? '编辑订阅' : '新增订阅'}</Dialog.Title>
      </Dialog.Header>

      <Dialog.Body class="grid gap-[15px]">
        <label class="form-field">
          <span class="form-label">订阅标题 <span class="required">*</span></span>
          <Input bind:value={form.name} placeholder="例如：官方订阅" disabled={saving} />
        </label>

        <label class="form-field">
          <span class="form-label">订阅 URL <span class="required">*</span></span>
          <Input
            bind:value={form.url}
            placeholder="https://example.com/subscription"
            class="font-mono"
            disabled={saving}
          />
        </label>

        <div class="form-grid">
          <label class="form-field">
            <span class="form-label">源格式</span>
            <Select.Root type="single" bind:value={form.format} items={FORMAT_OPTIONS} disabled={saving}>
              <Select.Trigger class="w-full">
                <Select.Value />
              </Select.Trigger>
              <Select.Content>
                {#each FORMAT_OPTIONS as option}
                  <Select.Item value={option.value} label={option.label}>{option.label}</Select.Item>
                {/each}
              </Select.Content>
            </Select.Root>
          </label>

          <label class="form-field">
            <span class="form-label">目标内核</span>
            <Input value="Zero" disabled />
          </label>
        </div>

        <div class="form-grid">
          <label class="form-field">
            <span class="form-label">自动同步</span>
            <Select.Root
              type="single"
              bind:value={form.updateIntervalSecs}
              items={INTERVAL_OPTIONS}
              disabled={saving}
            >
              <Select.Trigger class="w-full">
                <Select.Value />
              </Select.Trigger>
              <Select.Content>
                {#each INTERVAL_OPTIONS as option}
                  <Select.Item value={option.value} label={option.label}>{option.label}</Select.Item>
                {/each}
              </Select.Content>
            </Select.Root>
          </label>

          <div class="form-field">
            <span class="form-label">自动同步参与</span>
            <div class="switch-row">
              <span>{form.enabled ? '参与自动同步' : '暂停自动同步，缓存保留'}</span>
              <Switch bind:checked={form.enabled} disabled={saving} aria-label="参与自动同步" />
            </div>
          </div>
        </div>

        <label class="form-field">
          <span class="form-label">关联配置</span>
          <Select.Root
            type="single"
            bind:value={form.targetProxyConfigId}
            items={proxyConfigOptions}
            disabled={saving || proxyConfigsError !== null}
          >
            <Select.Trigger class="w-full">
              <Select.Value />
            </Select.Trigger>
            <Select.Content>
              {#each proxyConfigOptions as option}
                <Select.Item value={option.value} label={option.label}>{option.label}</Select.Item>
              {/each}
            </Select.Content>
          </Select.Root>
          <span class="form-hint">同步时写入关联配置；选择自动创建时会新建一份。</span>
          {#if proxyConfigsError}
            <span class="form-error">关联配置加载失败：{proxyConfigsError}</span>
          {/if}
        </label>

        <label class="form-field">
          <span class="form-label">User-Agent</span>
          <Input
            bind:value={form.userAgent}
            placeholder="自定义 User-Agent（可选）"
            class="font-mono"
            disabled={saving}
          />
          <span class="form-hint">
            留空时使用 ZNet-Sink/&lt;版本&gt;；填写后完全覆盖默认 User-Agent。
          </span>
        </label>

        {#if formError}
          <div class="form-error-box" role="alert">{formError}</div>
        {/if}
      </Dialog.Body>

      <Dialog.Footer>
        <Button type="button" variant="outline" onclick={closeForm} disabled={saving}>取消</Button>
        <Button type="submit" disabled={saving || !form.name.trim() || !form.url.trim()}>
          {saving ? '保存中…' : '保存'}
        </Button>
      </Dialog.Footer>
    </form>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={deleteTarget !== null}>
  <Dialog.Content class="sm:max-w-[440px]" showCloseButton={removingId === null}>
    <Dialog.Header>
      <Dialog.Title>删除订阅</Dialog.Title>
      <Dialog.Description>选择是否保留该订阅当前关联的代理配置。</Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      {#if deleteTarget}
        <div class="form-error-box" role="alert">
          确认删除“{deleteTarget.name}”吗？此操作无法从应用内撤销。
        </div>
        {#if deletePreviewLoading}
          <div class="delete-option-loading">正在读取关联项…</div>
        {:else if deletePreview?.targetProxyConfig}
          {@const target = deletePreview.targetProxyConfig}
          <div class="delete-options">
            <label class="delete-option">
              <Choice class="mt-0.5"
                type="radio"
                name="subscription-delete-mode"
                checked={!removeAssociatedConfig}
                onchange={() => (removeAssociatedConfig = false)}
              />
              <span>
                <strong>仅删除订阅</strong>
                <small>保留代理配置“{target.name}”及其规则制品</small>
              </span>
            </label>
            <label class="delete-option" class:disabled={target.active || target.sharedBySubscriptionCount > 0}>
              <Choice class="mt-0.5"
                type="radio"
                name="subscription-delete-mode"
                checked={removeAssociatedConfig}
                disabled={target.active || target.sharedBySubscriptionCount > 0}
                onchange={() => (removeAssociatedConfig = true)}
              />
              <span>
                <strong>同时删除关联配置</strong>
                <small>
                  {#if target.sharedBySubscriptionCount > 0}
                    仍被 {target.sharedBySubscriptionCount} 个其他订阅使用，不能删除
                  {:else if target.active}
                    当前正在使用；请先通过配置固定预览明确替代或停止，此处保留配置
                  {:else}
                    同时清理 {deletePreview.managedRuleSetCount} 个订阅规则记录
                  {/if}
                </small>
              </span>
            </label>
          </div>
        {/if}
      {/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button variant="outline" onclick={closeDelete} disabled={removingId !== null}>取消</Button>
      <Button variant="destructive" onclick={handleRemove} disabled={removingId !== null || deletePreviewLoading}>
        {removingId !== null ? '删除中…' : '确认删除'}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={discardForm}><Dialog.Content><Dialog.Header><Dialog.Title>放弃未保存的修改？</Dialog.Title><Dialog.Description>订阅来源与同步设置尚未保存。继续编辑可保留当前草稿。</Dialog.Description></Dialog.Header><Dialog.Footer><Button variant="outline" onclick={() => { discardForm=false; pendingNavigation=null; }}>继续编辑</Button><Button variant="destructive" onclick={discardFormDraft}>放弃修改</Button></Dialog.Footer></Dialog.Content></Dialog.Root>
<Dialog.Root open={cacheResetTarget!==null} onOpenChange={open=>{if(!open&&!cacheResetBusy)cacheResetTarget=null;}}><Dialog.Content><Dialog.Header><Dialog.Title>重置原订阅的条件请求记录？</Dialog.Title><Dialog.Description>仅清理 {cacheResetTarget?.name} 的 HTTP 条件记录，保留配置、覆盖、同步错误和未知结果。此操作不下载、不提交运行配置；手动同步是独立动作。</Dialog.Description></Dialog.Header>{#if cacheResetMessage}<p role="status">{cacheResetMessage}</p>{/if}<Dialog.Footer><Button variant="outline" disabled={cacheResetBusy} onclick={()=>cacheResetTarget=null}>返回</Button><Button disabled={cacheResetBusy||cacheResetSubmitted} onclick={resetConditionalCache}>清理原订阅条件记录</Button></Dialog.Footer></Dialog.Content></Dialog.Root>

{#if reconciliationTarget}<SubscriptionReconciliationDialog target={reconciliationTarget} onClose={()=>reconciliationTarget=null} onRecovered={()=>refresh(false)} />{/if}

<style>
  .panel-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 11px 14px 10px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
    gap: 12px;
  }
  .panel-title-group { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .panel-title { font-size: 13px; font-weight: 600; color: var(--foreground); letter-spacing: -0.01em; }
  .panel-subtitle { font-size: 10.5px; color: var(--muted-foreground); opacity: 0.8; }
  .header-actions { display: flex; align-items: center; gap: 8px; flex-shrink: 0; }

  .panel-empty { flex: 1; display: flex; align-items: center; justify-content: center; font-size: 12px; color: var(--muted-foreground); }
  .empty-stack { display: flex; flex-direction: column; align-items: center; gap: 6px; }
  .empty-icon { opacity: 0.3; }
  .empty-hint { font-size: 11px; opacity: 0.7; }
  .error-stack { color: var(--destructive); max-width: 440px; text-align: center; }

  .list-scroll { flex: 1; overflow-y: auto; padding: 5px; display: flex; flex-direction: column; gap: 1px; min-height: 0; }
  .list-scroll.card-view { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); align-content: start; gap: 10px; padding: 10px; }
  .list-row { display: flex; align-items: flex-start; gap: 8px; padding: 10px 11px; border-radius: 8px; border: 1px solid transparent; transition: background 0.12s ease, border-color 0.12s ease; }
  .list-row:hover { background: var(--muted); border-color: var(--border); }
  .card-view .list-row { min-height: 210px; padding: 13px; flex-direction: column; align-items: stretch; border-color: var(--border); background: color-mix(in srgb, var(--card) 94%, var(--muted)); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.04); }
  .card-view .list-row:hover, .card-view .list-row:focus-within { background: var(--card); border-color: color-mix(in srgb, var(--primary) 26%, var(--border)); box-shadow: 0 5px 16px rgba(0, 0, 0, 0.07); }
  .card-view .row-main { width: 100%; }
  .card-view .row-name { font-size: 13.5px; }
  .card-view .row-url { max-width: 100%; }
  .card-view .traffic-bar-wrap { align-items: flex-start; flex-direction: column; gap: 5px; }
  .card-view .traffic-bar-track { width: 100%; max-width: none; }
  .card-view .traffic-label { white-space: normal; }
  .card-view .row-actions { width: 100%; margin-top: auto; padding-top: 8px; justify-content: flex-end; border-top: 1px solid var(--border); opacity: 1; }
  .list-row.disabled .row-name { opacity: 0.55; }
  .row-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
  .row-top { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .row-name { font-size: 12.5px; font-weight: 600; color: var(--foreground); }
  .row-tag { font-size: 10px; font-weight: 600; padding: 2px 6px; border-radius: 4px; background: var(--muted); color: var(--muted-foreground); white-space: nowrap; }
  .row-tag.ok-tag { background: rgba(34, 197, 94, 0.12); color: var(--success); }
  .row-tag.error-tag { background: rgba(239, 68, 68, 0.12); color: var(--destructive); }
  .row-tag.muted-tag { background: var(--muted); color: var(--muted-foreground); opacity: 0.7; }
  .row-tag.info-tag { background: rgba(99, 102, 241, 0.12); color: var(--primary); }
  .row-tag.outline-tag { background: transparent; border: 1px solid var(--border); color: var(--muted-foreground); }
  .row-meta, .row-meta-line { display: flex; align-items: center; gap: 5px; font-size: 10.5px; color: var(--muted-foreground); flex-wrap: wrap; }
  .row-meta { opacity: 0.65; }
  .row-meta-line { align-items: baseline; opacity: 0.85; }
  .row-url { font-family: var(--font-mono); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: min(420px, 100%); }
  .row-sep { opacity: 0.4; }
  .expire-warn { color: var(--destructive); }
  .expire-days { opacity: 0.7; margin-left: 2px; }
  .traffic-bar-wrap { display: flex; align-items: center; gap: 8px; margin-top: 2px; }
  .traffic-bar-track { flex: 1; height: 5px; min-width: 60px; max-width: 220px; border-radius: 3px; background: var(--muted); overflow: hidden; }
  .traffic-bar-fill { height: 100%; background: var(--success); border-radius: 3px; transition: width 0.3s ease, background 0.2s ease; min-width: 2px; }
  .traffic-bar-fill.warn { background: var(--destructive); }
  .traffic-label { font-size: 10px; color: var(--muted-foreground); font-family: var(--font-mono); white-space: nowrap; }
  .traffic-percent { margin-left: 6px; }
  .row-error { font-size: 10.5px; color: var(--destructive); opacity: 0.85; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .row-actions { display: flex; align-items: center; gap: 2px; flex-shrink: 0; opacity: 0.35; transition: opacity 0.12s ease; }
  .list-row:hover .row-actions, .list-row:focus-within .row-actions { opacity: 1; }

  .spin { animation: spin 0.8s linear infinite; }

  .subscription-form { display: grid; min-height: 0; max-height: calc(100dvh - 2rem); grid-template-rows: auto minmax(0, 1fr) auto; }
  .form-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 14px; }
  .form-field { display: grid; gap: 6px; min-width: 0; }
  .form-label { color: var(--foreground); font-size: 12px; font-weight: 600; }
  .required { color: var(--destructive); }
  .form-hint { color: var(--muted-foreground); font-size: 10.5px; line-height: 1.5; }
  .form-error { color: var(--destructive); font-size: 10.5px; }
  .switch-row { display: flex; min-height: 32px; align-items: center; justify-content: space-between; gap: 12px; padding: 0 9px; border: 1px solid var(--input); border-radius: var(--control-radius); background: var(--background); color: var(--muted-foreground); font-size: 11.5px; }
  .form-error-box { padding: 9px 11px; border: 1px solid rgba(239, 68, 68, 0.24); border-radius: 7px; background: rgba(239, 68, 68, 0.08); color: var(--destructive); font-size: 11.5px; line-height: 1.5; }
  .delete-option-loading { padding: 12px 2px 2px; color: var(--muted-foreground); font-size: 11.5px; }
  .delete-options { display: grid; gap: 8px; margin-top: 12px; }
  .delete-option { display: flex; align-items: flex-start; gap: 9px; padding: 10px 11px; border: 1px solid var(--border); border-radius: 8px; background: var(--background); cursor: pointer; }
  .delete-option:has(:global([data-slot='choice']:checked)) { border-color: color-mix(in srgb, var(--primary) 55%, var(--border)); background: color-mix(in srgb, var(--primary) 6%, var(--background)); }
  .delete-option.disabled { cursor: not-allowed; opacity: 0.55; }

  .delete-option span { display: grid; gap: 3px; min-width: 0; }
  .delete-option strong { font-size: 12px; font-weight: 600; }
  .delete-option small { color: var(--muted-foreground); font-size: 10.5px; line-height: 1.45; }

  @keyframes spin { from { transform: rotate(0deg); } to { transform: rotate(360deg); } }

  @media (max-width: 700px) {
    .panel-header { align-items: flex-start; flex-direction: column; }
    .header-actions { width: 100%; flex-wrap: wrap; }

    .list-scroll.card-view { grid-template-columns: 1fr; }
    .form-grid { grid-template-columns: 1fr; }
  }
</style>
