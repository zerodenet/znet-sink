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
    RefreshCw,
    Search,
  } from '@lucide/svelte';
  import DraggableModal from '$lib/components/DraggableModal.svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import {
    getProxyConfig,
    listBuiltinRuleSets,
    updateAllConfigRuleSets,
    updateConfigRuleSet,
  } from '$lib/services/config';
  import { getAppConfig, getAppErrorMessage } from '$lib/services/core';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { ruleSetSignal } from '$lib/services/rule-set-signal.svelte';
  import type { BuiltinRuleSet, ProxyConfig, ProxyRuleSet } from '$lib/types/domain';

  const VIEW_MODE_KEY = 'znet-rules-view-mode';
  type ViewMode = 'card' | 'list';
  type SourceFilter = 'all' | 'remote' | 'builtin' | 'local';
  type StatusFilter = 'all' | 'ready' | 'pending' | 'error';

  interface RuleSetDetailView {
    kind: 'config' | 'builtin';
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
  }

  const mobileRoute = optionalMobileRoute();
  let routeSection = $state(false);
  let routeMounted = $state(false);
  let routeWorkspace: { requestLeave(next: () => void): void } | undefined = $state();

  function selectSection(next: boolean) {
    if (next === routeSection) return;
    if (busy) {
      pageError = '请先等待当前规则集更新完成。';
      return;
    }
    const change = () => {
      routeSection = next;
      if (next) routeMounted = true;
    };
    if (routeSection) routeWorkspace?.requestLeave(change);
    else change();
  }

  let activeConfig = $state<ProxyConfig | null>(null);
  let builtinItems = $state<BuiltinRuleSet[]>([]);
  let loading = $state(true);
  let updatingTag = $state<string | null>(null);
  let updatingAll = $state(false);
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

  function countConditionTagRefs(node: unknown, tag: string): number {
    if (!node || typeof node !== 'object') return 0;
    if (Array.isArray(node)) {
      return node.reduce((sum, item) => sum + countConditionTagRefs(item, tag), 0);
    }
    const obj = node as Record<string, unknown>;
    let count = 0;
    if (obj.type === 'rule_set' && obj.tag === tag) count += 1;
    else if (typeof obj.rule_set === 'string' && obj.rule_set === tag) count += 1;
    for (const key of ['items', 'conditions', 'values', 'condition']) {
      if (obj[key] !== undefined) {
        count += countConditionTagRefs(obj[key], tag);
      }
    }
    return count;
  }

  function ruleSetReferences(content: unknown, tag: string) {
    if (!content || typeof content !== 'object' || Array.isArray(content)) {
      return { routeRefs: 0, dnsRefs: 0 };
    }
    const record = content as Record<string, unknown>;
    const route = record.route as { rules?: unknown[] } | undefined;
    const runtime = record.runtime as { dns?: { dispatch?: unknown[] } } | undefined;
    const routeRefs = Array.isArray(route?.rules)
      ? route.rules.reduce((sum: number, r) => sum + (countConditionTagRefs((r as Record<string, unknown>)?.condition, tag) > 0 ? 1 : 0), 0)
      : 0;
    const dnsRefs = Array.isArray(runtime?.dns?.dispatch)
      ? runtime.dns.dispatch.reduce((sum: number, r) => sum + (countConditionTagRefs((r as Record<string, unknown>)?.condition, tag) > 0 ? 1 : 0), 0)
      : 0;
    return { routeRefs, dnsRefs };
  }

  const configRuleSets = $derived<ProxyRuleSet[]>(activeConfig?.ruleSets ?? []);
  const remoteRuleSets = $derived(configRuleSets.filter((rs) => rs.source.kind === 'remote'));
  const busy = $derived(updatingTag !== null || updatingAll);

  const normalizedQuery = $derived(searchQuery.trim().toLowerCase());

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
      `${item.name} ${item.tag} ${item.provenance.repository}`.toLowerCase().includes(normalizedQuery),
    );
  });

  async function load(showLoading = true) {
    if (showLoading) loading = true;
    try {
      const [appConfig, builtins] = await Promise.all([getAppConfig(), listBuiltinRuleSets()]);
      builtinItems = builtins;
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
      const [updated] = await updateConfigRuleSet(activeConfig.id, tag);
      activeConfig = updated;
      pageNotice = `规则集 ${tag} 已检查并按 SHA-256 验证更新`;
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
      const [summary] = await updateAllConfigRuleSets(activeConfig.id);
      await load(false);
      if (summary.failed > 0) {
        pageError = `${summary.failed} 个远端规则集更新失败，已保留上一份已验证资源`;
      } else {
        pageNotice = `已检查 ${summary.total} 个远端规则集（更新 ${summary.updated}，SHA-256 复用缓存 ${summary.unchanged}）`;
      }
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '批量更新规则集失败');
    } finally {
      updatingAll = false;
    }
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
    const refs = ruleSetReferences(activeConfig?.content, item.tag);
    detailError = '';
    detailItem = {
      kind: 'builtin',
      tag: item.tag,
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
    if (!value) return '尚未同步';
    return new Intl.DateTimeFormat('zh-CN', {
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
    }).format(new Date(value));
  }

  function shortHash(value?: string | null) {
    if (!value) return '—';
    return value.slice(0, 12);
  }

  function sourceLabel(kind: 'remote' | 'builtin' | 'local') {
    if (kind === 'remote') return '远端只读';
    if (kind === 'builtin') return '内置只读';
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
          当前配置「{activeConfig.name}」：{configRuleSets.length} 个规则集 · 内置库 {builtinItems.length} 个
        {:else}
          未选中活动配置 · 内置只读规则库 {builtinItems.length} 个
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
          class="pl-8"
          aria-label="搜索规则集"
          placeholder="搜索名称、标签或来源"
        />
      </div>
      <SegmentedControl.Root
        value={sourceFilter}
        onValueChange={(value) => (sourceFilter = value as SourceFilter)}
        aria-label="按来源筛选规则集"
      >
        <SegmentedControl.Item value="all">全部来源</SegmentedControl.Item>
        <SegmentedControl.Item value="remote">远端</SegmentedControl.Item>
        <SegmentedControl.Item value="builtin">内置</SegmentedControl.Item>
        <SegmentedControl.Item value="local">本地</SegmentedControl.Item>
      </SegmentedControl.Root>
      <SegmentedControl.Root
        value={statusFilter}
        onValueChange={(value) => (statusFilter = value as StatusFilter)}
        aria-label="按状态筛选规则集"
      >
        <SegmentedControl.Item value="all">全部状态</SegmentedControl.Item>
        <SegmentedControl.Item value="ready">已缓存</SegmentedControl.Item>
        <SegmentedControl.Item value="pending">待下载</SegmentedControl.Item>
        <SegmentedControl.Item value="error">更新失败</SegmentedControl.Item>
      </SegmentedControl.Root>
    </div>

    {#if pageNotice}
      <div class="notice-banner" role="status"><span>{pageNotice}</span></div>
    {/if}
    {#if pageError}
      <div class="error-banner" role="alert">
        <AlertTriangle class="h-3.5 w-3.5" />
        <span>{pageError}</span>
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
              <article class="rule-item-card" class:compact={viewMode === 'list'} class:has-error={Boolean(rs.lastError)}>
                <button
                  data-slot="surface-button"
                  type="button"
                  class="row-main clickable"
                  onclick={() => openConfigRuleDetail(rs)}
                >
                  <div class="row-top">
                    <span class="row-name">{rs.name}</span>
                    <span class="mono tag-chip">{rs.tag}</span>
                    <Badge variant={rs.lastError ? 'destructive' : rs.artifactSha256 ? 'secondary' : 'outline'}>
                      {rs.lastError ? '更新失败（保留旧缓存）' : rs.artifactSha256 ? '已缓存' : '待下载'}
                    </Badge>
                    <Badge variant="outline">
                      {sourceLabel(rs.source.kind === 'remote' ? 'remote' : rs.source.kind === 'builtin' ? 'builtin' : 'local')}
                    </Badge>
                  </div>
                  <div class="row-meta">
                    {#if rs.entryCount != null}<span>{rs.entryCount} 条</span><span>·</span>{/if}
                    <span>路由引用 {refs.routeRefs}</span>
                    <span>·</span>
                    <span>DNS 引用 {refs.dnsRefs}</span>
                    <span>·</span>
                    <span class="mono">SHA-256 {shortHash(rs.artifactSha256)}</span>
                    <span>·</span>
                    <span>{formatDate(rs.lastUpdatedAtUnixMs ?? rs.lastCheckedAtUnixMs)}</span>
                  </div>
                  {#if rs.source.kind === 'remote'}
                    <div class="source-line" title={rs.source.url}>
                      <span class="source-url">{rs.source.url}</span>
                    </div>
                  {/if}
                  {#if rs.lastError}
                    <div class="row-error">更新失败（保留已验证缓存）：{rs.lastError}</div>
                  {/if}
                </button>
                <div class="row-actions">
                  {#if rs.source.kind === 'remote'}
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
                  {/if}
                </div>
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
              {@const refs = ruleSetReferences(activeConfig?.content, item.tag)}
              <article class="rule-item-card" class:compact={viewMode === 'list'}>
                <button
                  data-slot="surface-button"
                  type="button"
                  class="row-main clickable"
                  onclick={() => openBuiltinRuleDetail(item)}
                >
                  <div class="row-top">
                    <span class="row-name">{item.name}</span>
                    <span class="mono tag-chip">{item.tag}</span>
                    <Badge variant="secondary">内置只读</Badge>
                  </div>
                  <div class="row-meta">
                    <span>{item.entryCount} 条</span>
                    <span>·</span>
                    <span>路由引用 {refs.routeRefs}</span>
                    <span>·</span>
                    <span>DNS 引用 {refs.dnsRefs}</span>
                    <span>·</span>
                    <span class="mono">SHA-256 {shortHash(item.artifactSha256)}</span>
                    <span>·</span>
                    <span>{item.provenance.repository} ({item.provenance.license})</span>
                  </div>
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
        <Button variant="outline" size="sm" onclick={() => { closeDetails(); selectSection(true); }}>
          编辑路由引用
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
  .notice-banner { padding: 8px 14px; font-size: 12px; background: var(--muted); color: var(--foreground); border-bottom: 1px solid var(--border); }
  .error-banner { display: flex; align-items: center; gap: 6px; padding: 8px 14px; font-size: 12px; background: color-mix(in srgb, var(--destructive) 8%, transparent); color: var(--destructive); border-bottom: 1px solid var(--border); }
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
  .items-list { display: flex; flex-direction: column; gap: 6px; }
  .items-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 260px), 340px)); justify-content: start; gap: 10px; align-items: stretch; }
  .rule-item-card { display: flex; align-items: flex-start; justify-content: space-between; gap: 8px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 10px; background: var(--card); transition: border-color 140ms ease; }
  .rule-item-card:hover { border-color: color-mix(in srgb, var(--foreground) 18%, var(--border)); }
  .rule-item-card.compact { align-items: center; padding: 8px 12px; border-radius: 8px; }
  .rule-item-card.has-error { border-color: color-mix(in srgb, var(--destructive) 40%, var(--border)); }
  .row-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; text-align: left; }
  .row-main.clickable { all: unset; flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; cursor: pointer; }
  .row-top { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .row-name { font-size: 13px; font-weight: 600; color: var(--foreground); overflow-wrap: anywhere; }
  .tag-chip { font-size: 11px; padding: 1px 6px; border-radius: 4px; background: var(--muted); color: var(--muted-foreground); }
  .row-meta { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; font-size: 11.5px; color: var(--muted-foreground); font-variant-numeric: tabular-nums; }
  .source-line { font-size: 11px; color: var(--muted-foreground); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .row-error { font-size: 11.5px; color: var(--destructive); }
  .row-actions { flex-shrink: 0; display: flex; align-items: center; gap: 4px; }
  .mono { font-family: var(--font-mono); }
  .builtin-details { display: flex; flex-direction: column; gap: 12px; }
  .detail-grid { display: grid; grid-template-columns: 100px minmax(0, 1fr); gap: 6px 10px; font-size: 12px; }
  .detail-grid dt { color: var(--muted-foreground); }
  .detail-grid dd { word-break: break-all; }
  .detail-error-box { padding: 8px 10px; border-radius: 8px; border: 1px solid color-mix(in srgb, var(--destructive) 35%, transparent); background: color-mix(in srgb, var(--destructive) 8%, transparent); color: var(--destructive); font-size: 12px; display: flex; flex-direction: column; gap: 4px; }
  .detail-links { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
</style>
