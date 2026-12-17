<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { optionalMobileRoute } from '$lib/features/mobile/context';
  import RouteRulesWorkspace from './RouteRulesWorkspace.svelte';
  import { store } from '$lib/services/store.svelte';
  import { openExternalUrl as openLink } from '$lib/services/platform';
  import {
    AlertTriangle,
    Database,
    ExternalLink,
    LayoutGrid,
    List,
    Pencil,
    Plus,
    RefreshCw,
    Search,
    Trash2,
  } from '@lucide/svelte';
  import DraggableModal from '$lib/components/DraggableModal.svelte';
  import * as Dialog from '$lib/components/ui/dialog';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import UserRuleSetDialog from './UserRuleSetDialog.svelte';
  import {
    deleteUserRuleSet,
    getProxyConfig,
    listBuiltinRuleSets,
    listUserRuleSets,
    saveUserRuleSet,
    updateAllConfigRuleSets,
    updateConfigRuleSet,
    updateUserRuleSet,
  } from '$lib/services/config';
  import { getAppConfig, getAppErrorMessage } from '$lib/services/core';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { ruleSetSignal } from '$lib/services/rule-set-signal.svelte';
  import type {
    BuiltinRuleSet,
    ProxyConfig,
    ProxyRuleSet,
    RouteRuleRow,
    SaveUserRuleSetInput,
    UserRuleSet,
  } from '$lib/types/domain';
  import type { DnsConfig } from '$lib/types/dns';

  const VIEW_MODE_KEY = 'znet-rules-view-mode';
  type ViewMode = 'card' | 'list';
  type SourceFilter = 'all' | 'remote' | 'builtin' | 'local';
  type StatusFilter = 'all' | 'ready' | 'pending' | 'error';

  interface RuleSetDetailView {
    kind: 'user' | 'config' | 'builtin';
    tag: string;
    name: string;
    ownerLabel: string;
    sourceKind: 'remote' | 'builtin' | 'local';
    sourceUrl?: string;
    entryCount?: number | null;
    artifactSha256?: string | null;
    updatedAt?: number | null;
    lastError?: string | null;
    routeRefs: number;
    dnsRefs: number;
    readOnly: boolean;
    provenance?: BuiltinRuleSet['provenance'];
    userRuleSet?: UserRuleSet;
  }

  const mobileRoute = optionalMobileRoute();
  let routeSection = $state(false);
  let routeMounted = $state(false);
  let routeWorkspace:
    | {
        requestLeave(next: () => void): void;
        openAddForLayer?(layer: 'user_before' | 'profile' | 'user_after', prefillRuleSetTag?: string): void;
      }
    | undefined = $state();

  function selectSection(next: boolean, prefillClientRuleSetTag?: string) {
    if (next === routeSection) {
      if (next && prefillClientRuleSetTag) {
        routeWorkspace?.openAddForLayer?.('user_before', prefillClientRuleSetTag);
      }
      return;
    }
    if (busy) {
      pageError = '请先等待当前规则集更新完成。';
      return;
    }
    const change = () => {
      routeSection = next;
      if (next) {
        routeMounted = true;
        if (prefillClientRuleSetTag) {
          queueMicrotask(() => routeWorkspace?.openAddForLayer?.('user_before', prefillClientRuleSetTag));
        }
      }
    };
    if (routeSection) routeWorkspace?.requestLeave(change);
    else change();
  }

  let activeConfig = $state<ProxyConfig | null>(null);
  let userRuleSets = $state<UserRuleSet[]>([]);
  let userRuleSetsRevision = $state<string>('');
  let userRouteRules = $state<RouteRuleRow[]>([]);
  let clientDns = $state<DnsConfig | null>(null);
  let builtinItems = $state<BuiltinRuleSet[]>([]);
  let loading = $state(true);
  let updatingTag = $state<string | null>(null);
  let updatingAll = $state(false);
  let savingUserRuleSet = $state(false);
  let userDialogOpen = $state(false);
  let editingUserRuleSet = $state<UserRuleSet | null>(null);
  let userDialogError = $state('');
  let deletingRuleSet = $state<UserRuleSet | null>(null);
  let deletingBusy = $state(false);
  let loadError = $state('');
  let pageError = $state('');
  let pageNotice = $state('');
  let detailItem = $state<RuleSetDetailView | null>(null);
  let detailError = $state('');

  let viewMode = $state<ViewMode>('list');
  let searchQuery = $state('');
  let sourceFilter = $state<SourceFilter>('all');
  let statusFilter = $state<StatusFilter>('all');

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
      // Best-effort preference persistence.
    }
  }

  function countConditionTagRefs(node: unknown, tags: ReadonlySet<string>): number {
    if (!node || typeof node !== 'object') return 0;
    if (Array.isArray(node)) {
      return node.reduce((sum, item) => sum + countConditionTagRefs(item, tags), 0);
    }
    const obj = node as Record<string, unknown>;
    let count = 0;
    if (obj.type === 'rule_set' && typeof obj.tag === 'string' && tags.has(obj.tag)) count += 1;
    else if (typeof obj.rule_set === 'string' && tags.has(obj.rule_set)) count += 1;
    for (const key of ['items', 'conditions', 'values', 'condition']) {
      if (obj[key] !== undefined) {
        count += countConditionTagRefs(obj[key], tags);
      }
    }
    return count;
  }

  function ruleSetReferences(content: unknown, tag: string | ReadonlySet<string>) {
    const tags = typeof tag === 'string' ? new Set([tag]) : tag;
    let routeRefs = 0;
    let dnsRefs = 0;
    if (content && typeof content === 'object' && !Array.isArray(content)) {
      const record = content as Record<string, unknown>;
      const route = record.route as { rules?: unknown[] } | undefined;
      const runtime = record.runtime as { dns?: { dispatch?: unknown[] } } | undefined;
      routeRefs += Array.isArray(route?.rules)
        ? route.rules.reduce(
            (sum: number, r) =>
              sum + (countConditionTagRefs((r as Record<string, unknown>)?.condition, tags) > 0 ? 1 : 0),
            0,
          )
        : 0;
      dnsRefs += Array.isArray(runtime?.dns?.dispatch)
        ? runtime.dns.dispatch.reduce(
            (sum: number, r) =>
              sum + (countConditionTagRefs((r as Record<string, unknown>)?.condition, tags) > 0 ? 1 : 0),
            0,
          )
        : 0;
    }
    for (const row of userRouteRules) {
      if (countConditionTagRefs((row.rule as Record<string, unknown>)?.condition, tags) > 0) {
        routeRefs += 1;
      }
    }
    for (const dispatch of clientDns?.dispatch ?? []) {
      if (countConditionTagRefs((dispatch as unknown as Record<string, unknown>)?.condition, tags) > 0) {
        dnsRefs += 1;
      }
    }
    return { routeRefs, dnsRefs };
  }

  function builtinRuleSetReferences(id: string) {
    // Configuration references use their declared tags, which can alias a catalog ID.
    const tags = new Set([id, ...configRuleSets
      .filter((rs) => rs.source.kind === 'builtin' && rs.source.id === id)
      .map((rs) => rs.tag)]);
    return ruleSetReferences(activeConfig?.content, tags);
  }

  const configRuleSets = $derived<ProxyRuleSet[]>(activeConfig?.ruleSets ?? []);
  const remoteRuleSets = $derived(configRuleSets.filter((rs) => rs.source.kind === 'remote'));
  const busy = $derived(updatingTag !== null || updatingAll || savingUserRuleSet || deletingBusy);

  const normalizedQuery = $derived(searchQuery.trim().toLowerCase());

  const filteredUserRuleSets = $derived.by(() => {
    return userRuleSets.filter((rs) => {
      const srcKind = rs.source.kind === 'remote' ? 'remote' : 'local';
      if (sourceFilter !== 'all' && srcKind !== sourceFilter) return false;
      if (statusFilter === 'ready' && (!rs.artifactSha256 || Boolean(rs.lastError))) return false;
      if (statusFilter === 'pending' && Boolean(rs.artifactSha256)) return false;
      if (statusFilter === 'error' && !rs.lastError) return false;
      if (!normalizedQuery) return true;
      const url = rs.source.kind === 'remote' ? rs.source.url : '';
      return `${rs.name} ${rs.tag} ${url}`.toLowerCase().includes(normalizedQuery);
    });
  });

  const filteredConfigRuleSets = $derived.by(() => {
    return configRuleSets.filter((rs) => {
      if (sourceFilter !== 'all' && rs.source.kind !== sourceFilter) return false;
      if (statusFilter === 'ready' && (!rs.artifactSha256 || Boolean(rs.lastError))) return false;
      if (statusFilter === 'pending' && Boolean(rs.artifactSha256)) return false;
      if (statusFilter === 'error' && !rs.lastError) return false;
      if (!normalizedQuery) return true;
      const url = rs.source.kind === 'remote' ? rs.source.url : '';
      return `${rs.name} ${rs.tag} ${url}`.toLowerCase().includes(normalizedQuery);
    });
  });

  const filteredBuiltinItems = $derived.by(() => {
    if (sourceFilter !== 'all' && sourceFilter !== 'builtin') return [];
    if (statusFilter === 'pending' || statusFilter === 'error') return [];
    if (!normalizedQuery) return builtinItems;
    return builtinItems.filter((item) =>
      `${item.name} ${item.id} ${item.provenance.repository}`.toLowerCase().includes(normalizedQuery),
    );
  });

  async function load(showLoading = true) {
    if (showLoading) loading = true;
    try {
      const [appConfig, builtins, userLib] = await Promise.all([
        getAppConfig(),
        listBuiltinRuleSets(),
        listUserRuleSets().catch(() => ({ revision: '', ruleSets: [] })),
      ]);
      builtinItems = builtins;
      userRuleSets = userLib.ruleSets ?? [];
      userRuleSetsRevision = userLib.revision ?? '';
      userRouteRules = Array.isArray(appConfig.userRouteRules) ? appConfig.userRouteRules : [];
      clientDns = appConfig.dns ?? null;
      activeConfig = appConfig.activeProxyConfigId
        ? await getProxyConfig(appConfig.activeProxyConfigId).catch(() => null)
        : null;
      loadError = '';
    } catch (cause) {
      loadError = getAppErrorMessage(cause, '加载规则集失败');
    } finally {
      if (showLoading) loading = false;
    }
  }

  $effect(() => {
    void proxyConfigSignal.revision;
    void ruleSetSignal.revision;
    untrack(() => {
      void load(false);
    });
  });

  onMount(() => {
    viewMode = loadViewMode();
    void load(true);
  });

  async function updateOne(tag: string) {
    if (busy || !activeConfig) return;
    updatingTag = tag;
    pageError = '';
    pageNotice = '';
    try {
      const [updated, outcome] = await updateConfigRuleSet(activeConfig.id, tag);
      activeConfig = updated;
      if (outcome?.status === 'failed') {
        pageError = outcome.message ?? `规则集 ${tag} 已更新，但应用到运行中内核失败`;
      } else if (outcome?.status === 'unknown') {
        pageError = outcome.message ?? `规则集 ${tag} 已更新，但内核应用状态待确认`;
      } else {
        pageNotice = `规则集 ${tag} 已检查并按 SHA-256 验证更新`;
      }
    } catch (cause) {
      pageError = getAppErrorMessage(cause, `更新规则集 ${tag} 失败，已保留上一份已验证缓存`);
    } finally {
      updatingTag = null;
    }
  }

  async function updateAll() {
    if (busy || !activeConfig) return;
    updatingAll = true;
    pageError = '';
    pageNotice = '';
    try {
      const [summary, outcome] = await updateAllConfigRuleSets(activeConfig.id);
      await load(false);
      if (summary.failed > 0) {
        pageError = `${summary.failed} 个远端规则集更新失败，已保留上一份已验证资源`;
      } else if (outcome?.status === 'failed') {
        pageError = outcome.message ?? '规则集已更新，但应用到运行中内核失败';
      } else if (outcome?.status === 'unknown') {
        pageError = outcome.message ?? '规则集已更新，但内核应用状态待确认';
      } else {
        pageNotice = `已检查 ${summary.total} 个远端规则集（更新 ${summary.updated}，SHA-256 复用缓存 ${summary.unchanged}）`;
      }
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '批量更新规则集失败');
    } finally {
      updatingAll = false;
    }
  }

  function openCreateUserRuleSet() {
    editingUserRuleSet = null;
    userDialogError = '';
    userDialogOpen = true;
  }

  function openEditUserRuleSet(rs: UserRuleSet) {
    editingUserRuleSet = rs;
    userDialogError = '';
    userDialogOpen = true;
  }

  async function handleSaveUserRuleSet(input: SaveUserRuleSetInput) {
    if (savingUserRuleSet) return;
    savingUserRuleSet = true;
    userDialogError = '';
    pageError = '';
    pageNotice = '';
    try {
      const library = await saveUserRuleSet(input);
      userRuleSets = library.ruleSets;
      userRuleSetsRevision = library.revision;
      userDialogOpen = false;
      const saved = library.ruleSets.find((r) => r.tag === input.tag);
      if (saved?.lastError) {
        pageError = `已保存规则集「${saved.tag}」，但首次下载失败：${saved.lastError}`;
      } else {
        pageNotice = editingUserRuleSet
          ? `客户端规则集「${input.tag}」已更新并验证缓存`
          : `客户端规则集「${input.tag}」已创建并编译为 ZRS 缓存`;
      }
    } catch (cause) {
      userDialogError = getAppErrorMessage(cause, '保存客户端规则集失败');
    } finally {
      savingUserRuleSet = false;
    }
  }

  async function updateOneUserRuleSet(tag: string) {
    if (busy) return;
    updatingTag = `user:${tag}`;
    pageError = '';
    pageNotice = '';
    try {
      const library = await updateUserRuleSet(tag);
      userRuleSets = library.ruleSets;
      userRuleSetsRevision = library.revision;
      pageNotice = `客户端规则集「${tag}」已检查并按 SHA-256 验证更新`;
    } catch (cause) {
      pageError = getAppErrorMessage(cause, `更新客户端规则集「${tag}」失败，已保留上一份已验证缓存`);
      await load(false);
    } finally {
      updatingTag = null;
    }
  }

  async function confirmDeleteUserRuleSet() {
    if (!deletingRuleSet || deletingBusy) return;
    const target = deletingRuleSet;
    deletingBusy = true;
    pageError = '';
    pageNotice = '';
    try {
      const library = await deleteUserRuleSet(target.tag, userRuleSetsRevision || undefined);
      userRuleSets = library.ruleSets;
      userRuleSetsRevision = library.revision;
      deletingRuleSet = null;
      if (detailItem?.kind === 'user' && detailItem.tag === target.tag) {
        detailItem = null;
      }
      pageNotice = `已删除客户端规则集「${target.tag}」`;
    } catch (cause) {
      deletingRuleSet = null;
      pageError = getAppErrorMessage(cause, `删除客户端规则集「${target.tag}」失败`);
    } finally {
      deletingBusy = false;
    }
  }

  function openUserRuleDetail(rs: UserRuleSet) {
    const refs = ruleSetReferences(activeConfig?.content, rs.tag);
    detailError = '';
    detailItem = {
      kind: 'user',
      tag: rs.tag,
      name: rs.name,
      ownerLabel: '客户端维护（跨配置保留）',
      sourceKind: rs.source.kind === 'remote' ? 'remote' : 'local',
      sourceUrl: rs.source.kind === 'remote' ? rs.source.url : undefined,
      entryCount: rs.entryCount,
      artifactSha256: rs.artifactSha256,
      updatedAt: rs.lastUpdatedAtUnixMs ?? rs.lastCheckedAtUnixMs,
      lastError: rs.lastError,
      routeRefs: refs.routeRefs,
      dnsRefs: refs.dnsRefs,
      readOnly: rs.source.kind === 'remote',
      userRuleSet: rs,
    };
  }

  function openConfigRuleDetail(rs: ProxyRuleSet) {
    const refs = ruleSetReferences(activeConfig?.content, rs.tag);
    detailError = '';
    detailItem = {
      kind: 'config',
      tag: rs.tag,
      name: rs.name,
      ownerLabel: activeConfig ? `当前配置「${activeConfig.name}」` : '当前配置',
      sourceKind: rs.source.kind === 'remote' ? 'remote' : rs.source.kind === 'builtin' ? 'builtin' : 'local',
      sourceUrl: rs.source.kind === 'remote' ? rs.source.url : undefined,
      entryCount: rs.entryCount,
      artifactSha256: rs.artifactSha256,
      updatedAt: rs.lastUpdatedAtUnixMs ?? rs.lastCheckedAtUnixMs,
      lastError: rs.lastError,
      routeRefs: refs.routeRefs,
      dnsRefs: refs.dnsRefs,
      readOnly: rs.readOnly || rs.source.kind !== 'local',
    };
  }

  function openBuiltinRuleDetail(item: BuiltinRuleSet) {
    const refs = builtinRuleSetReferences(item.id);
    detailError = '';
    detailItem = {
      kind: 'builtin',
      tag: item.id,
      name: item.name,
      ownerLabel: '内置只读规则库',
      sourceKind: 'builtin',
      sourceUrl: item.provenance.sourceUrl || undefined,
      entryCount: item.entryCount,
      artifactSha256: item.artifactSha256,
      routeRefs: refs.routeRefs,
      dnsRefs: refs.dnsRefs,
      readOnly: true,
      provenance: item.provenance,
    };
  }

  function closeDetails() {
    detailItem = null;
    detailError = '';
  }

  async function openDetailSource() {
    const url = detailItem?.sourceUrl;
    if (!url) return;
    detailError = '';
    try {
      await openLink(url);
    } catch (cause) {
      detailError = getAppErrorMessage(cause, '打开规则源失败');
    }
  }

  function formatDate(value?: number | null) {
    if (!value) return '未同步';
    return new Intl.DateTimeFormat('zh-CN', {
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
    }).format(new Date(value));
  }

  function formatCount(value?: number | null) {
    if (value == null) return '—';
    return value.toLocaleString('zh-CN');
  }

  function shortHost(url?: string | null) {
    if (!url) return '';
    try {
      return new URL(url).host;
    } catch {
      return url;
    }
  }

  function sourceLabel(kind: 'remote' | 'builtin' | 'local') {
    if (kind === 'remote') return '远端只读';
    if (kind === 'builtin') return '内置只读';
    return '本地';
  }

  function compactSourceLabel(kind: 'remote' | 'builtin' | 'local') {
    if (kind === 'remote') return '远端';
    if (kind === 'builtin') return '内置';
    return '本地';
  }
</script>

{#snippet sections()}
  <div class="rules-top-toolbar">
    <div class="rule-sections" role="group" aria-label="路由与规则集页面">
      <Button
        variant={routeSection ? 'ghost' : 'secondary'}
        size="xs"
        aria-pressed={!routeSection}
        onclick={() => selectSection(false)}
      >
        规则集
      </Button>
      <Button
        variant={routeSection ? 'secondary' : 'ghost'}
        size="xs"
        aria-pressed={routeSection}
        onclick={() => selectSection(true)}
      >
        路由规则
      </Button>
    </div>
  </div>
{/snippet}

<div class="rules-tab-shell" class:mobile={Boolean(mobileRoute)}>
  {@render sections()}

  {#if routeMounted}
    <div
      class="route-section workspace-pane"
      data-rules-pane="routes"
      hidden={!routeSection}
      inert={!routeSection}
    >
      <RouteRulesWorkspace bind:this={routeWorkspace} active={routeSection} />
    </div>
  {/if}

  <div
    class="desk-card rules-root workspace-pane animate-fade-in"
    data-rules-pane="rule-sets"
    hidden={routeSection}
    inert={routeSection}
  >
    <div class="panel-header">
      <span class="summary-counts">
        {#if activeConfig}
          当前配置「{activeConfig.name}」：{configRuleSets.length} 个规则集 · 客户端 {userRuleSets.length} 个 · 内置库 {builtinItems.length} 个
        {:else}
          客户端 {userRuleSets.length} 个 · 未选中活动配置 · 内置库 {builtinItems.length} 个
        {/if}
      </span>
      <div class="header-actions">
        <SegmentedControl.Root
          value={viewMode}
          onValueChange={(value) => setViewMode(value as ViewMode)}
          aria-label="规则集显示方式"
        >
          <SegmentedControl.Item value="card" size="icon" title="卡片视图" aria-label="卡片视图">
            <LayoutGrid class="h-3.5 w-3.5" />
          </SegmentedControl.Item>
          <SegmentedControl.Item value="list" size="icon" title="列表视图" aria-label="列表视图">
            <List class="h-3.5 w-3.5" />
          </SegmentedControl.Item>
        </SegmentedControl.Root>
        <Button variant="default" size="sm" onclick={openCreateUserRuleSet} disabled={busy}>
          <Plus class="h-3.5 w-3.5" />
          <span>新建规则集</span>
        </Button>
        <Button variant="outline" size="sm" onclick={() => store.openSettings('dns', { dnsScope: 'proxy' })}>
          DNS 分流
        </Button>
        {#if activeConfig && remoteRuleSets.length > 0}
          <Button variant="outline" size="sm" onclick={updateAll} disabled={busy}>
            <RefreshCw class={`h-3.5 w-3.5 ${updatingAll ? 'spin' : ''}`} />
            <span>{updatingAll ? '更新中...' : '更新全部远端规则集'}</span>
          </Button>
        {/if}
        <Button variant="ghost" size="icon-sm" onclick={() => load(true)} disabled={busy} aria-label="刷新规则集" title="刷新规则集">
          <RefreshCw class="h-3.5 w-3.5" />
        </Button>
      </div>
    </div>

    <div class="filter-bar" role="group" aria-label="规则集筛选">
      <div class="filter-search">
        <span class="search-icon" aria-hidden="true"><Search class="h-3.5 w-3.5" /></span>
        <Input
          bind:value={searchQuery}
          oninput={() => { pageError = ''; pageNotice = ''; }}
          onkeydown={(event) => { if (event.key === 'Escape' && searchQuery) { event.stopPropagation(); searchQuery = ''; pageError = ''; pageNotice = ''; } }}
          class="pl-8 pr-7"
          aria-label="搜索规则集"
          placeholder="搜索名称、标签或来源"
        />
        {#if searchQuery}
          <button
            data-slot="surface-button"
            type="button"
            class="search-clear"
            aria-label="清除搜索"
            title="清除搜索"
            onclick={() => { searchQuery = ''; pageError = ''; pageNotice = ''; }}
          >
            ×
          </button>
        {/if}
      </div>
      <SegmentedControl.Root
        value={sourceFilter}
        onValueChange={(value) => { sourceFilter = value as SourceFilter; pageError = ''; pageNotice = ''; }}
        aria-label="按来源筛选规则集"
      >
        <SegmentedControl.Item value="all">全部来源</SegmentedControl.Item>
        <SegmentedControl.Item value="remote">远端</SegmentedControl.Item>
        <SegmentedControl.Item value="builtin">内置</SegmentedControl.Item>
        <SegmentedControl.Item value="local">本地</SegmentedControl.Item>
      </SegmentedControl.Root>
      <SegmentedControl.Root
        value={statusFilter}
        onValueChange={(value) => { statusFilter = value as StatusFilter; pageError = ''; pageNotice = ''; }}
        aria-label="按状态筛选规则集"
      >
        <SegmentedControl.Item value="all">全部状态</SegmentedControl.Item>
        <SegmentedControl.Item value="ready">已缓存</SegmentedControl.Item>
        <SegmentedControl.Item value="pending">待下载</SegmentedControl.Item>
        <SegmentedControl.Item value="error">更新失败</SegmentedControl.Item>
      </SegmentedControl.Root>
    </div>

    {#if pageNotice}
      <div class="notice-banner" role="status">
        <span>{pageNotice}</span>
        <button data-slot="surface-button" type="button" class="banner-dismiss" aria-label="关闭提示" onclick={() => (pageNotice = '')}>×</button>
      </div>
    {/if}
    {#if pageError}
      <div class="error-banner" role="alert">
        <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
        <span class="flex-1 min-w-0">{pageError}</span>
        <button data-slot="surface-button" type="button" class="banner-dismiss" aria-label="关闭错误提示" onclick={() => (pageError = '')}>×</button>
      </div>
    {/if}

    {#if loading}
      <div class="panel-empty">加载中...</div>
    {:else if loadError}
      <div class="panel-empty" role="alert">
        <div class="empty-stack error-empty">
          <AlertTriangle class="h-6 w-6" />
          <span class="empty-title">规则集加载失败</span>
          <span class="empty-hint">{loadError}</span>
          <Button variant="outline" size="sm" onclick={() => load(true)}>重试</Button>
        </div>
      </div>
    {:else}
      <div class="list-scroll">
        <div class="section-heading">
          <strong>客户端维护规则集（跨配置保留）</strong>
          <span class="section-hint">归属客户端应用配置，切换代理配置或刷新订阅不会丢失；支持本地编写编译为 ZRS 或引入自定义远端 URL。</span>
        </div>

        {#if userRuleSets.length === 0}
          <div class="section-empty user-rs-empty">
            <span>尚未创建客户端规则集。可点击右上角「新建规则集」维护跨配置复用的内网/自定义规则集合。</span>
            <Button variant="outline" size="xs" onclick={openCreateUserRuleSet} disabled={busy}>
              <Plus class="h-3.5 w-3.5" />
              <span>新建规则集</span>
            </Button>
          </div>
        {:else if filteredUserRuleSets.length === 0}
          <div class="section-empty">客户端规则集中没有符合筛选条件的条目。</div>
        {:else}
          <div class:items-grid={viewMode === 'card'} class:items-list={viewMode === 'list'}>
            {#each filteredUserRuleSets as rs (rs.tag)}
              {@const refs = ruleSetReferences(activeConfig?.content, rs.tag)}
              {@const srcKind = rs.source.kind === 'remote' ? 'remote' : 'local'}
              {@const statusKind = rs.lastError ? 'error' : rs.artifactSha256 ? 'ready' : 'pending'}
              {@const showTag = rs.tag.trim() !== rs.name.trim()}
              {@const host = rs.source.kind === 'remote' ? shortHost(rs.source.url) : ''}
              <article class="rule-item-card" class:compact={viewMode === 'list'} class:has-error={Boolean(rs.lastError)}>
                <button
                  data-slot="surface-button"
                  type="button"
                  class="row-main clickable"
                  onclick={() => openUserRuleDetail(rs)}
                >
                  {#if viewMode === 'card'}
                    <div class="card-body">
                      <div class="card-head">
                        <div class="card-title-wrap">
                          <span class="status-dot" class:ready={statusKind === 'ready'} class:pending={statusKind === 'pending'} class:error={statusKind === 'error'} aria-hidden="true"></span>
                          <span class="row-name" title={rs.name}>{rs.name}</span>
                        </div>
                        <span class="status-label" class:ready={statusKind === 'ready'} class:pending={statusKind === 'pending'} class:error={statusKind === 'error'}>
                          {rs.lastError ? '更新失败' : rs.artifactSha256 ? '已编译缓存' : '待下载'}
                        </span>
                      </div>
                      {#if showTag}
                        <div class="card-subtitle mono" title={rs.tag}>{rs.tag}</div>
                      {/if}
                      <div class="card-metrics">
                        <span class="metric-primary">{rs.entryCount != null ? `${formatCount(rs.entryCount)} 条` : '暂无条目'}</span>
                        <span class="ref-pill" class:active={refs.routeRefs > 0}>路由引用 {refs.routeRefs}</span>
                        <span class="ref-pill" class:active={refs.dnsRefs > 0}>DNS 引用 {refs.dnsRefs}</span>
                      </div>
                      {#if rs.lastError}
                        <div class="row-error" title={rs.lastError}>保留旧缓存：{rs.lastError}</div>
                      {/if}
                    </div>
                    <div class="card-footer">
                      <span class="footer-source" title={rs.source.kind === 'remote' ? rs.source.url : '客户端本地可编辑'}>
                        客户端 · {compactSourceLabel(srcKind)}{host ? ` · ${host}` : ''}
                      </span>
                      <span class="footer-time">{formatDate(rs.lastUpdatedAtUnixMs ?? rs.lastCheckedAtUnixMs)}</span>
                    </div>
                  {:else}
                    <div class="list-row-inner">
                      <div class="list-identity">
                        <span class="status-dot" class:ready={statusKind === 'ready'} class:pending={statusKind === 'pending'} class:error={statusKind === 'error'} aria-hidden="true"></span>
                        <span class="row-name" title={rs.name}>{rs.name}</span>
                        {#if showTag}
                          <span class="mono tag-chip">{rs.tag}</span>
                        {/if}
                        <span class="source-pill">客户端·{compactSourceLabel(srcKind)}</span>
                        {#if rs.lastError}
                          <span class="status-label error">更新失败</span>
                        {:else if !rs.artifactSha256}
                          <span class="status-label pending">待下载</span>
                        {/if}
                      </div>
                      <div class="list-metrics">
                        <span class="metric-primary">{rs.entryCount != null ? `${formatCount(rs.entryCount)} 条` : '暂无条目'}</span>
                        <span class="ref-pill" class:active={refs.routeRefs > 0}>路由引用 {refs.routeRefs}</span>
                        <span class="ref-pill" class:active={refs.dnsRefs > 0}>DNS 引用 {refs.dnsRefs}</span>
                        <span class="footer-time">{formatDate(rs.lastUpdatedAtUnixMs ?? rs.lastCheckedAtUnixMs)}</span>
                      </div>
                    </div>
                    {#if rs.lastError}
                      <div class="row-error list-error">保留旧缓存：{rs.lastError}</div>
                    {/if}
                  {/if}
                </button>
                <div class="row-actions">
                  {#if rs.source.kind === 'remote'}
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      onclick={() => updateOneUserRuleSet(rs.tag)}
                      disabled={busy}
                      title="检查并更新此远端规则集"
                      aria-label={`更新客户端规则集 ${rs.tag}`}
                    >
                      <RefreshCw class={`h-3.5 w-3.5 ${updatingTag === `user:${rs.tag}` ? 'spin' : ''}`} />
                    </Button>
                  {/if}
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    onclick={() => openEditUserRuleSet(rs)}
                    disabled={busy}
                    title="编辑规则集"
                    aria-label={`编辑客户端规则集 ${rs.tag}`}
                  >
                    <Pencil class="h-3.5 w-3.5" />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    onclick={() => (deletingRuleSet = rs)}
                    disabled={busy}
                    title="删除规则集"
                    aria-label={`删除客户端规则集 ${rs.tag}`}
                  >
                    <Trash2 class="h-3.5 w-3.5" />
                  </Button>
                </div>
              </article>
            {/each}
          </div>
        {/if}

        <div class="section-heading builtin-heading">
          <strong>当前配置引用与声明{activeConfig ? ` · ${activeConfig.name}` : ''}</strong>
          <span class="section-hint">规则集归属各自代理配置；远端资源只读并按 SHA-256 跨配置验证复用，更新失败保留已验证缓存。</span>
        </div>

        {#if !activeConfig}
          <div class="section-empty">请先在「配置」页面启用一份代理配置以查看其规则集。</div>
        {:else if configRuleSets.length === 0}
          <div class="section-empty">当前配置未声明规则集。可在「路由规则」或「DNS 分流」中直接引用内置规则库。</div>
        {:else if filteredConfigRuleSets.length === 0}
          <div class="section-empty">当前配置中没有符合筛选条件的规则集。</div>
        {:else}
          <div class:items-grid={viewMode === 'card'} class:items-list={viewMode === 'list'}>
            {#each filteredConfigRuleSets as rs (rs.tag)}
              {@const refs = ruleSetReferences(activeConfig.content, rs.tag)}
              {@const srcKind = rs.source.kind === 'remote' ? 'remote' : rs.source.kind === 'builtin' ? 'builtin' : 'local'}
              {@const statusKind = rs.lastError ? 'error' : rs.artifactSha256 ? 'ready' : 'pending'}
              {@const showTag = rs.tag.trim() !== rs.name.trim()}
              {@const host = rs.source.kind === 'remote' ? shortHost(rs.source.url) : ''}
              <article class="rule-item-card" class:compact={viewMode === 'list'} class:has-error={Boolean(rs.lastError)}>
                <button
                  data-slot="surface-button"
                  type="button"
                  class="row-main clickable"
                  onclick={() => openConfigRuleDetail(rs)}
                >
                  {#if viewMode === 'card'}
                    <div class="card-body">
                      <div class="card-head">
                        <div class="card-title-wrap">
                          <span class="status-dot" class:ready={statusKind === 'ready'} class:pending={statusKind === 'pending'} class:error={statusKind === 'error'} aria-hidden="true"></span>
                          <span class="row-name" title={rs.name}>{rs.name}</span>
                        </div>
                        <span class="status-label" class:ready={statusKind === 'ready'} class:pending={statusKind === 'pending'} class:error={statusKind === 'error'}>
                          {rs.lastError ? '更新失败' : rs.artifactSha256 ? '已缓存' : '待下载'}
                        </span>
                      </div>
                      {#if showTag}
                        <div class="card-subtitle mono" title={rs.tag}>{rs.tag}</div>
                      {/if}
                      <div class="card-metrics">
                        <span class="metric-primary">{rs.entryCount != null ? `${formatCount(rs.entryCount)} 条` : '暂无条目'}</span>
                        <span class="ref-pill" class:active={refs.routeRefs > 0}>路由引用 {refs.routeRefs}</span>
                        <span class="ref-pill" class:active={refs.dnsRefs > 0}>DNS 引用 {refs.dnsRefs}</span>
                      </div>
                      {#if rs.lastError}
                        <div class="row-error" title={rs.lastError}>保留旧缓存：{rs.lastError}</div>
                      {/if}
                    </div>
                    <div class="card-footer">
                      <span class="footer-source" title={rs.source.kind === 'remote' ? rs.source.url : sourceLabel(srcKind)}>
                        {compactSourceLabel(srcKind)}{host ? ` · ${host}` : ''}
                      </span>
                      <span class="footer-time">{formatDate(rs.lastUpdatedAtUnixMs ?? rs.lastCheckedAtUnixMs)}</span>
                    </div>
                  {:else}
                    <div class="list-row-inner">
                      <div class="list-identity">
                        <span class="status-dot" class:ready={statusKind === 'ready'} class:pending={statusKind === 'pending'} class:error={statusKind === 'error'} aria-hidden="true"></span>
                        <span class="row-name" title={rs.name}>{rs.name}</span>
                        {#if showTag}
                          <span class="mono tag-chip">{rs.tag}</span>
                        {/if}
                        <span class="source-pill">{compactSourceLabel(srcKind)}</span>
                        {#if rs.lastError}
                          <span class="status-label error">更新失败</span>
                        {:else if !rs.artifactSha256}
                          <span class="status-label pending">待下载</span>
                        {/if}
                      </div>
                      <div class="list-metrics">
                        <span class="metric-primary">{rs.entryCount != null ? `${formatCount(rs.entryCount)} 条` : '暂无条目'}</span>
                        <span class="ref-pill" class:active={refs.routeRefs > 0}>路由引用 {refs.routeRefs}</span>
                        <span class="ref-pill" class:active={refs.dnsRefs > 0}>DNS 引用 {refs.dnsRefs}</span>
                        <span class="footer-time">{formatDate(rs.lastUpdatedAtUnixMs ?? rs.lastCheckedAtUnixMs)}</span>
                      </div>
                    </div>
                    {#if rs.lastError}
                      <div class="row-error list-error">保留旧缓存：{rs.lastError}</div>
                    {/if}
                  {/if}
                </button>
                {#if rs.source.kind === 'remote'}
                  <div class="row-actions">
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      onclick={() => updateOne(rs.tag)}
                      disabled={busy}
                      title="检查并更新此远端规则集"
                      aria-label={`更新 ${rs.tag}`}
                    >
                      <RefreshCw class={`h-3.5 w-3.5 ${updatingTag === rs.tag ? 'spin' : ''}`} />
                    </Button>
                  </div>
                {/if}
              </article>
            {/each}
          </div>
        {/if}

        <div class="section-heading builtin-heading">
          <strong>内置只读规则库</strong>
          <span class="section-hint">随客户端发布的只读 ZRS 资源，任意代理配置可在路由规则或 DNS 分流中按需引用。</span>
        </div>

        {#if builtinItems.length === 0}
          <div class="section-empty">
            <Database class="h-4 w-4 inline mr-1" />暂无内置规则集资源。
          </div>
        {:else if filteredBuiltinItems.length === 0}
          <div class="section-empty">内置规则库中没有符合当前筛选条件的条目。</div>
        {:else}
          <div class:items-grid={viewMode === 'card'} class:items-list={viewMode === 'list'}>
            {#each filteredBuiltinItems as item (item.id)}
              {@const refs = builtinRuleSetReferences(item.id)}
              {@const showTag = item.id.trim() !== item.name.trim()}
              <article class="rule-item-card" class:compact={viewMode === 'list'}>
                <button
                  data-slot="surface-button"
                  type="button"
                  class="row-main clickable"
                  onclick={() => openBuiltinRuleDetail(item)}
                >
                  {#if viewMode === 'card'}
                    <div class="card-body">
                      <div class="card-head">
                        <div class="card-title-wrap">
                          <span class="status-dot ready" aria-hidden="true"></span>
                          <span class="row-name" title={item.name}>{item.name}</span>
                        </div>
                        <span class="source-pill">内置</span>
                      </div>
                      {#if showTag}
                        <div class="card-subtitle mono" title={item.id}>{item.id}</div>
                      {/if}
                      <div class="card-metrics">
                        <span class="metric-primary">{formatCount(item.entryCount)} 条</span>
                        <span class="ref-pill" class:active={refs.routeRefs > 0}>路由引用 {refs.routeRefs}</span>
                        <span class="ref-pill" class:active={refs.dnsRefs > 0}>DNS 引用 {refs.dnsRefs}</span>
                      </div>
                    </div>
                    <div class="card-footer">
                      <span class="footer-source" title={`${item.provenance.repository} (${item.provenance.license})`}>
                        {item.provenance.repository}
                      </span>
                      <span class="footer-time">{item.provenance.license}</span>
                    </div>
                  {:else}
                    <div class="list-row-inner">
                      <div class="list-identity">
                        <span class="status-dot ready" aria-hidden="true"></span>
                        <span class="row-name" title={item.name}>{item.name}</span>
                        {#if showTag}
                          <span class="mono tag-chip">{item.id}</span>
                        {/if}
                        <span class="source-pill">内置只读</span>
                      </div>
                      <div class="list-metrics">
                        <span class="metric-primary">{formatCount(item.entryCount)} 条</span>
                        <span class="ref-pill" class:active={refs.routeRefs > 0}>路由引用 {refs.routeRefs}</span>
                        <span class="ref-pill" class:active={refs.dnsRefs > 0}>DNS 引用 {refs.dnsRefs}</span>
                        <span class="footer-time">{item.provenance.repository}</span>
                      </div>
                    </div>
                  {/if}
                </button>
              </article>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  </div>
</div>

<DraggableModal
  title={detailItem?.name ?? '规则集详情'}
  description={detailItem?.readOnly
    ? '该规则集为只读资源（远端或内置 ZRS 产物）；可核对摘要、错误和引用关系，路由与 DNS 引用可在对应工作区编辑。'
    : '当前代理配置声明的规则集摘要与引用统计。'}
  open={detailItem !== null}
  onClose={closeDetails}
  width="min(640px, 92vw)"
>
  {#if detailItem}
    <div class="builtin-details">
      <dl class="detail-grid">
        <dt>所属配置</dt><dd>{detailItem.ownerLabel}</dd>
        <dt>规则集标签</dt><dd class="mono">{detailItem.tag}</dd>
        <dt>来源类型</dt><dd>{sourceLabel(detailItem.sourceKind)}</dd>
        <dt>规则条目</dt><dd>{detailItem.entryCount ?? '—'}</dd>
        <dt>引用统计</dt><dd>路由规则 {detailItem.routeRefs} 条 · DNS 分流 {detailItem.dnsRefs} 条</dd>
        <dt>产物 SHA-256</dt><dd class="mono">{detailItem.artifactSha256 ?? '尚未缓存'}</dd>
        {#if detailItem.updatedAt}
          <dt>最近同步</dt><dd>{formatDate(detailItem.updatedAt)}</dd>
        {/if}
        {#if detailItem.sourceUrl}
          <dt>远端地址</dt><dd class="mono">{detailItem.sourceUrl}</dd>
        {/if}
        {#if detailItem.provenance}
          <dt>上游仓库</dt><dd>{detailItem.provenance.repository}</dd>
          <dt>版本修订</dt><dd class="mono">{detailItem.provenance.revision}</dd>
          <dt>许可证</dt><dd>{detailItem.provenance.license}</dd>
        {/if}
      </dl>
      {#if detailItem.lastError}
        <div class="detail-error-box" role="alert">
          <strong>最近一次更新失败（已保留上一份已验证缓存）：</strong>
          <div>{detailItem.lastError}</div>
        </div>
      {/if}
      <div class="detail-links">
        {#if detailItem.kind === 'user' && detailItem.userRuleSet}
          <Button
            variant="outline"
            size="sm"
            onclick={() => {
              const target = detailItem?.userRuleSet;
              closeDetails();
              if (target) openEditUserRuleSet(target);
            }}
          >
            <Pencil class="h-3.5 w-3.5" />
            <span>编辑规则集</span>
          </Button>
        {/if}
        <Button
          variant="outline"
          size="sm"
          onclick={() => {
            const tag = detailItem?.kind === 'user' ? detailItem.tag : undefined;
            closeDetails();
            selectSection(true, tag);
          }}
        >
          {detailItem.kind === 'user' ? '新建客户端优先路由' : '编辑路由引用'}
        </Button>
        <Button variant="outline" size="sm" onclick={() => { closeDetails(); store.openSettings('dns', { dnsScope: 'proxy' }); }}>
          编辑 DNS 分流引用
        </Button>
        {#if detailItem.sourceUrl}
          <Button variant="outline" size="sm" onclick={openDetailSource}>
            <ExternalLink class="h-3.5 w-3.5" />
            <span>打开来源地址</span>
          </Button>
        {/if}
      </div>
      {#if detailError}
        <p role="alert" class="row-error">{detailError}</p>
      {/if}
    </div>
  {/if}
  {#snippet footer()}
    <Button variant="outline" onclick={closeDetails}>关闭</Button>
  {/snippet}
</DraggableModal>

<UserRuleSetDialog
  bind:open={userDialogOpen}
  editing={editingUserRuleSet}
  expectedRevision={userRuleSetsRevision || null}
  saving={savingUserRuleSet}
  error={userDialogError}
  onSubmit={handleSaveUserRuleSet}
/>

<Dialog.Root open={deletingRuleSet !== null} onOpenChange={(next) => { if (!next && !deletingBusy) deletingRuleSet = null; }}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>删除客户端规则集</Dialog.Title>
      <Dialog.Description>
        确定删除客户端规则集「{deletingRuleSet?.name}」（<code>{deletingRuleSet?.tag}</code>）吗？若仍有客户端路由、配置路由或 DNS 分流引用它，将阻止删除并列出引用位置。
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Footer>
      <Button variant="outline" disabled={deletingBusy} onclick={() => (deletingRuleSet = null)}>取消</Button>
      <Button variant="destructive" disabled={deletingBusy} onclick={confirmDeleteUserRuleSet}>
        {deletingBusy ? '删除中…' : '确认删除'}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  .rules-tab-shell { flex: 1; min-height: 0; min-width: 0; display: flex; flex-direction: column; gap: 8px; overflow: hidden; }
  .rules-top-toolbar { flex-shrink: 0; display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .rule-sections { display: inline-flex; align-items: center; gap: 4px; padding: 3px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); }
  .route-section { flex: 1; min-height: 0; min-width: 0; display: flex; flex-direction: column; overflow: hidden; }
  .rules-root { flex: 1; min-height: 0; min-width: 0; display: flex; flex-direction: column; overflow: hidden; }
  .workspace-pane[hidden] { display: none !important; }
  .panel-header { display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap; padding: 10px 14px; border-bottom: 1px solid var(--border); }
  .summary-counts { font-size: 12px; color: var(--muted-foreground); }
  .header-actions { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .filter-bar { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 8px 14px; border-bottom: 1px solid var(--border); background: var(--surface); }
  .filter-search { position: relative; flex: 1 1 180px; max-width: 300px; min-width: 140px; }
  .search-icon { position: absolute; left: 9px; top: 50%; transform: translateY(-50%); color: var(--muted-foreground); pointer-events: none; display: inline-flex; }
  .search-clear { position: absolute; right: 6px; top: 50%; transform: translateY(-50%); width: 18px; height: 18px; border-radius: 999px; display: inline-flex; align-items: center; justify-content: center; font-size: 13px; line-height: 1; color: var(--muted-foreground); cursor: pointer; }
  .search-clear:hover { background: var(--muted); color: var(--foreground); }
  .notice-banner { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 8px 14px; font-size: 12px; background: var(--muted); color: var(--foreground); border-bottom: 1px solid var(--border); }
  .error-banner { display: flex; align-items: center; gap: 6px; padding: 8px 14px; font-size: 12px; background: color-mix(in srgb, var(--destructive) 8%, transparent); color: var(--destructive); border-bottom: 1px solid var(--border); }
  .banner-dismiss { flex-shrink: 0; width: 20px; height: 20px; border-radius: 5px; display: inline-flex; align-items: center; justify-content: center; font-size: 14px; line-height: 1; color: currentColor; opacity: 0.7; cursor: pointer; }
  .banner-dismiss:hover { opacity: 1; background: color-mix(in srgb, currentColor 12%, transparent); }
  .panel-empty { flex: 1; display: flex; align-items: center; justify-content: center; padding: 32px; color: var(--muted-foreground); }
  .empty-stack { display: flex; flex-direction: column; align-items: center; gap: 8px; text-align: center; }
  .empty-title { font-weight: 600; color: var(--foreground); }
  .empty-hint { font-size: 12px; }
  .list-scroll { flex: 1; min-height: 0; overflow: auto; padding: 12px 14px; display: flex; flex-direction: column; gap: 8px; }
  .section-heading { display: flex; flex-direction: column; gap: 2px; padding: 4px 0; }
  .builtin-heading { margin-top: 12px; padding-top: 12px; border-top: 1px solid var(--border); }
  .section-heading strong { font-size: 12.5px; color: var(--foreground); }
  .section-hint { font-size: 11px; color: var(--muted-foreground); }
  .section-empty { padding: 14px; font-size: 12px; color: var(--muted-foreground); border: 1px dashed var(--border); border-radius: 8px; }
  .user-rs-empty { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .items-list { display: flex; flex-direction: column; gap: 6px; }
  .items-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 248px), 1fr)); gap: 10px; align-items: stretch; }
  .rule-item-card { position: relative; display: flex; align-items: stretch; justify-content: space-between; gap: 6px; padding: 12px 12px 11px 14px; border: 1px solid var(--border); border-radius: 10px; background: var(--card); transition: border-color 140ms ease, background-color 140ms ease; min-width: 0; }
  .rule-item-card:hover { border-color: color-mix(in srgb, var(--foreground) 22%, var(--border)); background: color-mix(in srgb, var(--muted) 22%, var(--card)); }
  .rule-item-card.compact { align-items: center; padding: 8px 12px; border-radius: 8px; }
  .rule-item-card.has-error { border-color: color-mix(in srgb, var(--destructive) 42%, var(--border)); }
  .row-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 8px; text-align: left; }
  .row-main.clickable { all: unset; flex: 1; min-width: 0; display: flex; flex-direction: column; justify-content: space-between; gap: 10px; cursor: pointer; }
  .card-body { display: flex; flex-direction: column; gap: 7px; min-width: 0; }
  .rule-item-card.compact .row-main.clickable { gap: 4px; }
  .card-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-width: 0; }
  .card-title-wrap { display: flex; align-items: center; gap: 7px; min-width: 0; flex: 1; }
  .row-name { font-size: 13.5px; font-weight: 600; color: var(--foreground); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .card-subtitle { font-size: 11px; color: var(--muted-foreground); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; margin-top: -4px; padding-left: 14px; }
  .status-dot { width: 7px; height: 7px; border-radius: 50%; flex-shrink: 0; background: var(--muted-foreground); }
  .status-dot.ready { background: var(--success); }
  .status-dot.pending { background: var(--warning); }
  .status-dot.error { background: var(--destructive); }
  .status-label { font-size: 11px; font-weight: 500; white-space: nowrap; flex-shrink: 0; padding: 1px 6px; border-radius: 999px; }
  .status-label.ready { color: var(--success); background: color-mix(in srgb, var(--success) 12%, transparent); }
  .status-label.pending { color: var(--warning); background: color-mix(in srgb, var(--warning) 14%, transparent); }
  .status-label.error { color: var(--destructive); background: color-mix(in srgb, var(--destructive) 12%, transparent); }
  .source-pill { font-size: 11px; color: var(--muted-foreground); background: var(--muted); border-radius: 999px; padding: 1px 7px; white-space: nowrap; flex-shrink: 0; }
  .card-metrics { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; font-variant-numeric: tabular-nums; }
  .metric-primary { font-size: 12px; font-weight: 500; color: var(--foreground); margin-right: 2px; white-space: nowrap; }
  .ref-pill { font-size: 11px; color: var(--muted-foreground); background: var(--muted); padding: 1px 7px; border-radius: 5px; white-space: nowrap; }
  .ref-pill.active { color: var(--accent-foreground); background: var(--accent); font-weight: 500; }
  .card-footer { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding-top: 7px; border-top: 1px solid color-mix(in srgb, var(--border) 70%, transparent); font-size: 11px; color: var(--muted-foreground); font-variant-numeric: tabular-nums; }
  .footer-source { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .footer-time { flex-shrink: 0; white-space: nowrap; }
  .list-row-inner { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; min-width: 0; }
  .list-identity { display: flex; align-items: center; gap: 7px; min-width: 0; flex: 1 1 220px; }
  .list-metrics { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-variant-numeric: tabular-nums; }
  .tag-chip { font-size: 11px; padding: 1px 6px; border-radius: 4px; background: var(--muted); color: var(--muted-foreground); white-space: nowrap; }
  .row-error { font-size: 11px; color: var(--destructive); background: color-mix(in srgb, var(--destructive) 8%, transparent); padding: 4px 7px; border-radius: 6px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .list-error { margin-top: 2px; }
  .row-actions { flex-shrink: 0; display: flex; align-items: flex-start; margin: -2px -4px 0 0; }
  .rule-item-card.compact .row-actions { align-items: center; margin: 0; }
  .mono { font-family: var(--font-mono); }
  .builtin-details { display: flex; flex-direction: column; gap: 12px; }
  .detail-grid { display: grid; grid-template-columns: 100px minmax(0, 1fr); gap: 6px 10px; font-size: 12px; }
  .detail-grid dt { color: var(--muted-foreground); }
  .detail-grid dd { word-break: break-all; user-select: text; }
  .detail-error-box { padding: 8px 10px; border-radius: 8px; border: 1px solid color-mix(in srgb, var(--destructive) 35%, transparent); background: color-mix(in srgb, var(--destructive) 8%, transparent); color: var(--destructive); font-size: 12px; display: flex; flex-direction: column; gap: 4px; }
  .detail-links { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
</style>
