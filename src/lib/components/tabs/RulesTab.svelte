<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { optionalMobileRoute } from '$lib/features/mobile/context';
  import RouteRulesWorkspace from './RouteRulesWorkspace.svelte';
  import { store } from '$lib/services/store.svelte';
  import { openExternalUrl as openLink } from '$lib/services/platform';
  import { AlertTriangle, Database, ExternalLink, RefreshCw } from '@lucide/svelte';
  import DraggableModal from '$lib/components/DraggableModal.svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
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
  let builtinDetails = $state<BuiltinRuleSet | null>(null);
  let builtinDetailsError = $state('');

  const configRuleSets = $derived<ProxyRuleSet[]>(activeConfig?.ruleSets ?? []);
  const remoteRuleSets = $derived(configRuleSets.filter((rs) => rs.source.kind === 'remote'));
  const busy = $derived(updatingTag !== null || updatingAll);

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
      pageNotice = `规则集 ${tag} 已检查并更新`;
    } catch (cause) {
      pageError = getAppErrorMessage(cause, `更新规则集 ${tag} 失败，已保留上一份有效缓存`);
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
        pageError = `${summary.failed} 个远端规则集更新失败，已保留上一份有效资源`;
      } else {
        pageNotice = `已检查 ${summary.total} 个远端规则集（更新 ${summary.updated}，复用缓存 ${summary.unchanged}）`;
      }
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '批量更新规则集失败');
    } finally {
      updatingAll = false;
    }
  }

  function closeBuiltinDetails() {
    builtinDetails = null;
    builtinDetailsError = '';
  }

  async function openBuiltinSource() {
    const url = builtinDetails?.provenance?.sourceUrl;
    if (!url) return;
    builtinDetailsError = '';
    try {
      await openLink(url);
    } catch (cause) {
      builtinDetailsError = getAppErrorMessage(cause, '打开内置规则源失败');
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
      <Button variant="outline" size="sm" onclick={() => store.openSettings('dns', { dnsScope: 'proxy' })}>DNS 分流</Button>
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
        <strong>当前配置规则集（只读远端 / 引用）</strong>
        <span class="section-hint">规则集归属各代理配置独立声明，缓存按 SHA-256 跨配置只读复用。</span>
      </div>

      {#if !activeConfig}
        <div class="section-empty">请先在「配置」页面启用一份代理配置以查看其规则集。</div>
      {:else if configRuleSets.length === 0}
        <div class="section-empty">当前配置未声明规则集。可在「路由规则」中直接引用内置规则集。</div>
      {:else}
        {#each configRuleSets as rs (rs.tag)}
          <div class="list-row">
            <div class="row-main">
              <div class="row-top">
                <span class="row-name">{rs.name}</span>
                <span class="mono tag-chip">{rs.tag}</span>
                <Badge variant={rs.artifactSha256 ? 'secondary' : 'outline'}>
                  {rs.artifactSha256 ? '已缓存' : '待下载'}
                </Badge>
                <Badge variant="outline">
                  {rs.source.kind === 'remote' ? '远端只读' : rs.source.kind === 'builtin' ? '内置引用' : '本地'}
                </Badge>
              </div>
              <div class="row-meta">
                {#if rs.entryCount != null}<span>{rs.entryCount} 条规则</span><span>·</span>{/if}
                <span class="mono">SHA-256 {shortHash(rs.artifactSha256)}</span>
                <span>·</span>
                <span>更新：{formatDate(rs.lastUpdatedAtUnixMs ?? rs.lastCheckedAtUnixMs)}</span>
              </div>
              {#if rs.source.kind === 'remote'}
                <div class="source-line" title={rs.source.url}>
                  <span class="source-url">{rs.source.url}</span>
                </div>
              {/if}
              {#if rs.lastError}
                <div class="row-error">更新失败（保留上一份有效资源）：{rs.lastError}</div>
              {/if}
            </div>
            <div class="row-actions">
              {#if rs.source.kind === 'remote'}
                <Button variant="ghost" size="icon-sm" onclick={() => updateOne(rs.tag)} disabled={busy} title="检查并更新此远端规则集" aria-label={`更新 ${rs.tag}`}>
                  <RefreshCw class={`h-3.5 w-3.5 ${updatingTag === rs.tag ? 'spin' : ''}`} />
                </Button>
              {/if}
            </div>
          </div>
        {/each}
      {/if}

      <div class="section-heading builtin-heading">
        <strong>内置只读规则库</strong>
        <span class="section-hint">随客户端发布的只读 ZRS 资源，任意代理配置可在路由规则中按需引用。</span>
      </div>

      {#if builtinItems.length === 0}
        <div class="section-empty">
          <Database class="h-4 w-4 inline mr-1" />暂无内置规则集资源。
        </div>
      {:else}
        {#each builtinItems as item (item.id)}
          <div class="list-row">
            <button data-slot="surface-button" type="button" class="row-main clickable" onclick={() => { builtinDetails = item; builtinDetailsError = ''; }}>
              <div class="row-top">
                <span class="row-name">{item.name}</span>
                <span class="mono tag-chip">{item.tag}</span>
                <Badge variant="secondary">内置只读</Badge>
              </div>
              <div class="row-meta">
                <span>{item.entryCount} 条规则</span>
                <span>·</span>
                <span class="mono">SHA-256 {shortHash(item.artifactSha256)}</span>
                <span>·</span>
                <span>{item.provenance.repository} ({item.provenance.license})</span>
              </div>
            </button>
          </div>
        {/each}
      {/if}
    </div>
  {/if}
  </div>
</div>

<DraggableModal
  title={builtinDetails?.name ?? '内置规则集'}
  description="内置规则以只读 ZRS 产物随应用提供；可查看版本与来源，不可直接修改或删除。"
  open={builtinDetails !== null}
  onClose={closeBuiltinDetails}
  width="min(640px, 92vw)"
>
  {#if builtinDetails}
    <div class="builtin-details">
      <dl class="detail-grid">
        <dt>规则集标签</dt><dd class="mono">{builtinDetails.tag}</dd>
        <dt>规则条目</dt><dd>{builtinDetails.entryCount}</dd>
        <dt>产物 SHA-256</dt><dd class="mono">{builtinDetails.artifactSha256}</dd>
        <dt>上游仓库</dt><dd>{builtinDetails.provenance.repository}</dd>
        <dt>版本修订</dt><dd class="mono">{builtinDetails.provenance.revision}</dd>
        <dt>许可证</dt><dd>{builtinDetails.provenance.license}</dd>
      </dl>
      {#if builtinDetails.provenance.sourceUrl}
        <Button variant="outline" size="sm" onclick={openBuiltinSource}>
          <ExternalLink class="h-3.5 w-3.5" />
          <span>打开上游规则来源</span>
        </Button>
      {/if}
      {#if builtinDetailsError}
        <p role="alert" class="row-error">{builtinDetailsError}</p>
      {/if}
    </div>
  {/if}
  {#snippet footer()}
    <Button variant="outline" onclick={closeBuiltinDetails}>关闭</Button>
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
  .header-actions { display: flex; align-items: center; gap: 6px; }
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
  .list-row { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 8px; background: var(--card); }
  .row-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; text-align: left; }
  .row-main.clickable { all: unset; flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; cursor: pointer; }
  .row-top { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .row-name { font-size: 13px; font-weight: 600; color: var(--foreground); }
  .tag-chip { font-size: 11px; padding: 1px 6px; border-radius: 4px; background: var(--muted); color: var(--muted-foreground); }
  .row-meta { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; font-size: 11.5px; color: var(--muted-foreground); }
  .source-line { font-size: 11px; color: var(--muted-foreground); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .row-error { font-size: 11.5px; color: var(--destructive); }
  .row-actions { flex-shrink: 0; display: flex; align-items: center; gap: 4px; }
  .mono { font-family: var(--font-mono); }
  .builtin-details { display: flex; flex-direction: column; gap: 12px; }
  .detail-grid { display: grid; grid-template-columns: 100px minmax(0, 1fr); gap: 6px 10px; font-size: 12px; }
  .detail-grid dt { color: var(--muted-foreground); }
  .detail-grid dd { word-break: break-all; }
</style>
