<script lang="ts">
  import PluginIcon from './PluginIcon.svelte';
  import { onMount } from 'svelte';
  import { openExternalUrl as openUrl } from '$lib/services/platform';
  import { ArrowLeft, Check, Download, ExternalLink, LayoutGrid, List, Puzzle, RefreshCw, Search, Upload } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { onPluginDownloadProgress, pluginApi, type PluginComponent, type PluginDownloadProgress, type PluginInstallReview, type PluginListing, type PluginRelease, type PluginSnapshot } from '$lib/services/plugins';
  import { permissionLabel } from '$lib/services/plugin-permissions';
  import { compareAppVersions } from '$lib/services/app-update-policy';
  import { releasesInChannel, pluginChannelLabel, type PluginChannel } from '$lib/services/plugin-update-policy';
  import { getAppErrorInfo } from '$lib/services/core';

  const VIEW_MODE_KEY = 'znet-plugin-market-view-mode';
  type ViewMode = 'card' | 'list';

  let { oninstalled, onmanage, onlocalinstall, onbusy, onrefresh, onchannelchange, requestedUpdate = null, channel = 'stable', installed = [], disabled = false }: {
    oninstalled: (snapshot: PluginSnapshot, review: PluginInstallReview) => void;
    onmanage: (id: string) => void;
    onbusy?: (busy: boolean) => void;
    onlocalinstall: () => void | Promise<void>;
    onrefresh?: (catalog: PluginListing[]) => void | Promise<void>;
    onchannelchange?: (value: string) => void;
    requestedUpdate?: { pluginId: string; tag: string } | null;
    channel?: PluginChannel;
    installed?: PluginComponent[];
    disabled?: boolean;
  } = $props();
  let catalog = $state<PluginListing[]>([]);
  let loading = $state(true);
  let error = $state('');
  let refreshMessage = $state('');
  let query = $state('');
  let viewMode = $state<ViewMode>('list');
  let selected = $state<PluginListing | null>(null);
  let releases = $state<PluginRelease[]>([]);
  const channelReleases = $derived(releasesInChannel(releases, channel));
  let versionsLoading = $state(false);
  let versionError = $state('');
  let tag = $state('');
  let versionQuery = $state('');
  let installing = $state(false);
  let progress = $state<PluginDownloadProgress | null>(null);
  let permissionReview = $state<PluginInstallReview | null>(null);
  let permissionReviewKey = $state('');
  let generation = 0;
  let alive = true;
  const installedById = $derived(new Map(installed.map(component => [component.plugin_id, component])));
  const filtered = $derived(catalog.filter(plugin => `${plugin.name} ${plugin.id} ${plugin.product_id ?? ''} ${plugin.description}`.toLowerCase().includes(query.trim().toLowerCase())));
  const release = $derived(releases.find(candidate => candidate.tag_name === tag));
  const installedVersion = $derived(selected ? installedById.get(selected.id)?.version ?? null : null);
  const releaseRelation = $derived.by(() => {
    if (!installedVersion || !release) return 'install' as const;
    const comparison = compareAppVersions(release.tag_name, installedVersion);
    return comparison > 0 ? 'upgrade' as const : comparison < 0 ? 'older' as const : 'current' as const;
  });
  $effect(() => {
    if (selected && !channelReleases.some(candidate => candidate.tag_name === tag)) {
      tag = channelReleases[0]?.tag_name ?? '';
      permissionReview = null;
      permissionReviewKey = '';
    }
  });

  function loadViewMode(): ViewMode {
    try { return localStorage.getItem(VIEW_MODE_KEY) === 'card' ? 'card' : 'list'; }
    catch { return 'list'; }
  }
  function setViewMode(mode: ViewMode) {
    viewMode = mode;
    try { localStorage.setItem(VIEW_MODE_KEY, mode); }
    catch { /* View preference persistence is best effort. */ }
  }
  async function load(notify = false) {
    loading = true; error = ''; refreshMessage = '';
    try {
      const value = await pluginApi.catalog();
      if (alive) {
        catalog = Array.from(new Map(value.map(plugin => [plugin.id, plugin])).values());
        if (notify) await onrefresh?.(catalog);
        if (notify) refreshMessage = `市场已刷新，发现 ${catalog.length} 个已登记插件；已安装插件的更新结果可在管理页查看。`;
      }
    } catch (reason) {
      if (alive) error = getAppErrorInfo(reason, '无法加载插件目录').message;
    } finally {
      if (alive) loading = false;
    }
  }
  onMount(() => {
    alive = true;
    viewMode = loadViewMode();
    void load().then(() => {
      if (requestedUpdate) {
        const plugin = catalog.find(value => value.id === requestedUpdate.pluginId);
        if (plugin) void choose(plugin, requestedUpdate.tag);
      }
    });
    return () => { alive = false; generation++; };
  });
  async function choose(plugin: PluginListing, preferredTag?: string) {
    selected = plugin;
    releases = [];
    tag = '';
    versionError = '';
    permissionReview = null;
    permissionReviewKey = '';
    versionsLoading = true;
    const current = ++generation;
    try {
      const value = await pluginApi.releases(plugin.id);
      if (alive && current === generation) {
        releases = value;
        const matching = releasesInChannel(value, channel);
        tag = matching.find(candidate => candidate.tag_name === preferredTag)?.tag_name ?? matching[0]?.tag_name ?? '';
      }
    } catch (reason) {
      if (alive && current === generation) versionError = getAppErrorInfo(reason, '无法读取发布版本').message;
    } finally {
      if (alive && current === generation) versionsLoading = false;
    }
  }
  function closeDetail() {
    if (installing) return;
    selected = null;
    releases = [];
    tag = '';
    versionQuery = '';
    versionError = '';
    permissionReview = null;
    permissionReviewKey = '';
    progress = null;
  }
  async function install() {
    if (!selected || !tag || installing || releaseRelation === 'older' || releaseRelation === 'current') return;
    onbusy?.(true);
    installing = true; versionError = ''; progress = null;
    let unlisten: (() => void) | null = null;
    try {
      try {
        unlisten = await onPluginDownloadProgress(value => {
          if (value.pluginId === selected?.id && value.tag === tag) progress = value;
        });
      } catch {
        // Progress events are advisory; the installation transaction remains authoritative.
      }
      const key = `${selected.id}@${tag}`;
      const review = permissionReviewKey === key && permissionReview
        ? permissionReview
        : await pluginApi.previewRelease(selected.id, tag);
      if ((review.added_permissions.length || review.removed_permissions.length || review.requires_approval)
        && permissionReviewKey !== key) {
        permissionReview = review;
        permissionReviewKey = key;
        progress = null;
        return;
      }
      const snapshot = await pluginApi.installRelease(
        selected.id,
        tag,
        review.requires_approval || review.host_generation ? review.candidate_digest : undefined,
        review.host_generation,
      );
      if (alive) oninstalled(snapshot, review);
    } catch (reason) {
      if (alive) versionError = getAppErrorInfo(reason, '在线安装失败').message;
    } finally {
      unlisten?.();
      onbusy?.(false);
      if (alive) installing = false;
    }
  }
  function formatBytes(value?: number) {
    if (value == null) return '—';
    if (value < 1024) return `${value} B`;
    return `${(value / 1024).toFixed(value < 10240 ? 1 : 0)} KiB`;
  }
  function surfaceLabel(surface: string): string | null {
    switch (surface) {
      case 'znet-sink.ui.management.v1': return '独立管理页';
      case 'znet-sink.ui.widget.v1': return '概览小组件';
      case 'settings': return '设置集成';
      default: return null;
    }
  }
  function formatReleaseDate(value?: string | null): string {
    if (!value) return '';
    const date = new Date(value);
    if (!Number.isFinite(date.getTime())) return '';
    return date.toISOString().slice(0, 10);
  }
  const selectedSurfaceLabels = $derived(
    (selected?.surfaces ?? []).map(surfaceLabel).filter((item): item is string => item !== null),
  );
  const selectedCapabilities = $derived(
    [...new Set(selected?.capabilities ?? [])].map(cap => permissionLabel(cap)),
  );
  const channelCounts = $derived({
    stable: releasesInChannel(releases, 'stable').length,
    rc: releasesInChannel(releases, 'rc').length,
    dev: releasesInChannel(releases, 'dev').length,
  });
  const filteredChannelReleases = $derived.by(() => {
    const keyword = versionQuery.trim().toLowerCase();
    if (!keyword) return channelReleases;
    return channelReleases.filter(version =>
      `${version.tag_name} ${version.name ?? ''} ${formatReleaseDate(version.published_at)}`.toLowerCase().includes(keyword),
    );
  });
  const latestChannelTag = $derived(channelReleases[0]?.tag_name ?? '');
  function selectVersion(nextTag: string) {
    if (installing || tag === nextTag) return;
    tag = nextTag;
    permissionReview = null;
    permissionReviewKey = '';
  }
  function isInstalledRelease(version: PluginRelease): boolean {
    return !!installedVersion && compareAppVersions(version.tag_name, installedVersion) === 0;
  }
</script>

<div class="plugin-catalog" class:is-market-list={!selected}>
  {#if selected}
    <div class="plugin-release-workspace">
      <div class="plugin-release-nav">
        <Button variant="ghost" size="sm" disabled={installing} onclick={closeDetail}><ArrowLeft size={14} />返回插件市场</Button>
      </div>
      <div class="plugin-release-scroll">
        <section class="plugin-release-hero">
          <PluginIcon png={installedById.get(selected.id)?.icon_png} size={42} />
          <div class="release-hero-copy">
            <div class="release-hero-title">
              <strong>{selected.name}</strong>
              {#if installedVersion}
                <span class="release-badge release-badge-muted">已安装 {installedVersion}</span>
              {/if}
            </div>
            <div class="release-hero-links">
              <span>发布者 {selected.publisher.id}</span>
              <span class="release-dot" aria-hidden="true">·</span>
              <button
                type="button"
                data-slot="surface-button"
                class="release-inline-link"
                onclick={async () => {
                  try { await openUrl(selected!.repository); }
                  catch (reason) { versionError = getAppErrorInfo(reason, '无法打开插件仓库').message; }
                }}
              >
                <span>{selected.repository.replace('https://github.com/', '')}</span>
                <ExternalLink size={11} />
              </button>
              {#if release?.html_url?.startsWith('https://')}
                <span class="release-dot" aria-hidden="true">·</span>
                <button
                  type="button"
                  data-slot="surface-button"
                  class="release-inline-link release-notes-link"
                  onclick={async () => {
                    try { await openUrl(release!.html_url!); }
                    catch (reason) { versionError = getAppErrorInfo(reason, '无法打开发行说明').message; }
                  }}
                >
                  <span>查看发行说明</span>
                  <ExternalLink size={11} />
                </button>
              {/if}
            </div>
            <p class="release-hero-desc">{selected.description}</p>
            {#if selectedSurfaceLabels.length || selectedCapabilities.length}
              <div class="release-traits">
                {#each selectedSurfaceLabels as label (label)}
                  <span class="release-trait release-trait-surface">{label}</span>
                {/each}
                {#each selectedCapabilities as capability (capability)}
                  <span class="release-trait">{capability}</span>
                {/each}
              </div>
            {/if}
          </div>
        </section>

        <section class="release-versions-section">
          <div class="release-versions-header">
            <span class="release-versions-heading">选择版本</span>
            <div class="release-versions-controls">
              {#if !versionsLoading && channelReleases.length >= 6}
                <div class="release-version-search">
                  <Search size={13} aria-hidden="true" />
                  <Input
                    class="pl-7"
                    aria-label="筛选版本"
                    placeholder="筛选版本号…"
                    disabled={installing}
                    bind:value={versionQuery}
                  />
                </div>
              {/if}
              <SegmentedControl.Root
                value={channel}
                onValueChange={(value) => { if (!installing) { versionQuery = ''; onchannelchange?.(value); } }}
                aria-label="插件发行通道"
              >
                {#each (['stable', 'rc', 'dev'] as const) as ch (ch)}
                  <SegmentedControl.Item value={ch} disabled={installing}>
                    <span>{pluginChannelLabel[ch]}</span>
                    {#if !versionsLoading}
                      <span class="channel-count" class:empty={channelCounts[ch] === 0}>{channelCounts[ch]}</span>
                    {/if}
                  </SegmentedControl.Item>
                {/each}
              </SegmentedControl.Root>
            </div>
          </div>

          {#if versionsLoading}
            <div class="release-versions-state" role="status">
              <RefreshCw size={13} class="animate-spin" />
              <span>正在读取最新兼容版本…</span>
            </div>
          {:else if channelReleases.length}
            {#if filteredChannelReleases.length}
              <ul class="release-version-list" aria-label="可选版本">
                {#each filteredChannelReleases as version (version.tag_name)}
                  {@const isSelected = tag === version.tag_name}
                  {@const isCurrent = isInstalledRelease(version)}
                  {@const publishedDate = formatReleaseDate(version.published_at)}
                  <li class="release-version-item">
                    <button
                      type="button"
                      data-slot="surface-button"
                      class="release-version-row"
                      class:selected={isSelected}
                      aria-pressed={isSelected}
                      disabled={installing}
                      onclick={() => selectVersion(version.tag_name)}
                    >
                      <span class="version-check" class:selected={isSelected} aria-hidden="true">
                        {#if isSelected}<Check size={10} strokeWidth={3} />{/if}
                      </span>
                      <strong class="release-meta-mono">{version.tag_name}</strong>
                      <div class="version-badges">
                        {#if version.tag_name === latestChannelTag}<span class="release-badge release-badge-success">最新兼容版本</span>{/if}
                        {#if isCurrent}<span class="release-badge release-badge-muted">当前版本</span>{/if}
                        {#if version.prerelease}<span class="release-badge release-badge-warn">预发布</span>{/if}
                      </div>
                      {#if publishedDate}<span class="release-date">{publishedDate}</span>{/if}
                    </button>
                  </li>
                {/each}
              </ul>
            {:else}
              <div class="release-versions-state">
                <span>没有匹配「{versionQuery.trim()}」的版本</span>
                <Button variant="ghost" size="xs" onclick={() => { versionQuery = ''; }}>清除筛选</Button>
              </div>
            {/if}
          {:else if !versionError}
            <div class="release-versions-state">
              <span>暂无适用的{pluginChannelLabel[channel]}发行包</span>
            </div>
          {/if}
        </section>

        {#if releaseRelation === 'older'}
          <p class="version-notice" role="status">当前已安装 {installedVersion}，所选远端版本 {release?.tag_name.replace(/^v/, '')} 更旧。如需回退，请先卸载当前插件；卸载会同时清除其配置。</p>
        {:else if releaseRelation === 'current'}
          <p class="version-notice" role="status">当前已经安装这个版本，无需重复下载。</p>
        {/if}

        {#if permissionReview && permissionReviewKey === `${selected.id}@${tag}` && (permissionReview.added_permissions.length || permissionReview.removed_permissions.length || permissionReview.requires_approval)}
          <div class="permission-change-review" role="alert">
            <strong>{permissionReview.added_permissions.length ? installedVersion ? '此更新申请新增或扩大权限' : '安装包申请以下宿主权限' : '此更新移除了权限声明'}</strong>
            <p>{permissionReview.added_permissions.length ? '确认安装包后，还需在插件权限页批准运行权限；确认更新并不会直接授权。' : '移除的权限会被撤销；若其余权限不变，原有启用状态会尽量保留。'}</p>
            <ul>
              {#each permissionReview.added_permissions as change}
                <li><span>{change.component_id}</span><b>{permissionLabel(change.request.capability)}</b><code title={change.request.scope}>{change.request.scope}</code>{change.required ? '（必需）' : '（可选）'}</li>
              {/each}
              {#each permissionReview.removed_permissions as change}
                <li><span>{change.component_id}</span><b>移除 {permissionLabel(change.request.capability)}</b><code title={change.request.scope}>{change.request.scope}</code></li>
              {/each}
            </ul>
          </div>
        {/if}

        {#if !versionsLoading && channelReleases.length && release?.body}
          <section class="release-notes-section">
            <div class="release-notes-header">
              <span class="release-notes-heading">更新说明</span>
            </div>
            <pre class="release-notes">{release.body}</pre>
          </section>
        {/if}

        {#if versionError}
          <div class="release-error-row" role="alert">
            <p class="error">{versionError}</p>
            {#if !releases.length}<Button variant="outline" size="sm" disabled={installing} onclick={() => { if (selected) void choose(selected); }}>重试</Button>{/if}
          </div>
        {/if}
      </div>
      <div class="plugin-release-footer">
        <div class="plugin-release-footer-status">
          {#if installing}
            <div class="footer-progress" role="status" aria-live="polite">
              <div class="footer-progress-head">
                <span class="footer-progress-title">
                  <RefreshCw size={12} class="animate-spin" />
                  <span>{progress?.state === 'verifying' ? '正在校验插件' : progress?.state === 'retrying' ? `连接中断，正在第 ${(progress?.attempt ?? 1) + 1} 次重试` : '正在从 GitHub Release 下载'}</span>
                </span>
                <span class="footer-progress-metric" class:verifying={progress?.state === 'verifying'}>{progress?.percent != null ? `${progress.percent.toFixed(0)}%` : formatBytes(progress?.bytesDownloaded)}</span>
              </div>
              <div
                class="progress-track"
                role="progressbar"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={progress?.percent != null ? Math.round(progress.percent) : undefined}
              >
                <div
                  class="progress-fill"
                  class:verifying={progress?.state === 'verifying'}
                  class:indeterminate={progress?.percent == null}
                  style={progress?.percent != null ? `width: ${Math.max(0, Math.min(100, progress.percent))}%` : undefined}
                ></div>
              </div>
            </div>
          {/if}
        </div>
        <Button size="sm" disabled={!tag || versionsLoading || installing || disabled || releaseRelation === 'older' || releaseRelation === 'current'} onclick={install}>
          {installing ? '正在校验并安装…' : releaseRelation === 'older' ? '不能安装旧版本' : releaseRelation === 'current' ? '当前版本已安装' : permissionReview && permissionReviewKey === `${selected.id}@${tag}` && (permissionReview.added_permissions.length || permissionReview.removed_permissions.length || permissionReview.requires_approval) ? installedVersion ? '确认变更并更新安装包' : '确认安装包' : installedVersion ? '下载并更新' : `安装 ${release?.tag_name ?? ''}`}
        </Button>
      </div>
    </div>
  {:else}
    <div class="plugin-catalog-toolbar">
      <div><strong>线上插件市场</strong></div>
      <div class="plugins-toolbar-actions">
        {#if catalog.length}
          <SegmentedControl.Root value={viewMode} onValueChange={(value) => setViewMode(value as ViewMode)} aria-label="插件市场显示方式">
            <SegmentedControl.Item value="card" size="icon" title="卡片视图" aria-label="卡片视图"><LayoutGrid class="h-3.5 w-3.5" /></SegmentedControl.Item>
            <SegmentedControl.Item value="list" size="icon" title="列表视图" aria-label="列表视图"><List class="h-3.5 w-3.5" /></SegmentedControl.Item>
          </SegmentedControl.Root>
        {/if}
        <div class="plugins-search"><Search size={14} aria-hidden="true" /><Input class="pl-8" aria-label="搜索插件" placeholder="搜索插件名称或简介…" bind:value={query} /></div>
        <Button variant="outline" size="sm" disabled={loading || installing} onclick={() => load(true)}><RefreshCw size={14} class={loading ? 'animate-spin' : ''} />刷新市场</Button>
        <Button variant="outline" size="sm" disabled={disabled || loading || installing} onclick={() => { void onlocalinstall(); }}><Upload size={14} />从本地安装</Button>
      </div>
    </div>
    <div class="plugin-catalog-scroll">
      {#if refreshMessage}<p class="version-notice" role="status">{refreshMessage}</p>{/if}
      {#if loading}<div class="plugins-empty" role="status"><RefreshCw size={24} class="animate-spin" />正在加载插件目录…</div>
      {:else if error}<div class="plugins-empty" role="alert"><Puzzle size={28} /><p class="plugins-error">{error}</p><Button variant="outline" size="sm" onclick={() => load()}>重试</Button></div>
      {:else if !catalog.length}<div class="plugins-empty"><Puzzle size={28} /><strong>暂时没有已登记的插件</strong><p>插件中心登记后，可在这里安装最新兼容版本。</p></div>
      {:else if !filtered.length}<div class="plugins-empty"><Search size={28} /><p>没有找到匹配的插件。</p><Button variant="ghost" size="sm" onclick={() => { query = ''; }}>清除搜索</Button></div>
      {:else}
        <div class="plugins-collection" class:card-view={viewMode === 'card'} class:list-view={viewMode === 'list'}>
          {#each filtered as plugin (plugin.id)}
            <article class="plugin-card">
              <div class="plugin-card-heading"><PluginIcon png={installedById.get(plugin.id)?.icon_png} /><div class="plugin-identity"><strong title={plugin.name}>{plugin.name}</strong><span class="plugin-meta" title={`发布者 ${plugin.publisher.id}`}>发布者 {plugin.publisher.id}</span></div>{#if installedById.has(plugin.id)}<span class="plugin-status authorized" title={`已安装 ${installedById.get(plugin.id)?.version}`}>已安装 {installedById.get(plugin.id)?.version}</span>{/if}</div>
              <p class="plugin-description" title={plugin.description}>{plugin.description}</p>
              <div class="plugin-card-actions">
                <Button size="sm" variant="ghost" class="mr-auto" onclick={async () => {
                  try { await openUrl(plugin.repository); }
                  catch (reason) { error = getAppErrorInfo(reason, '无法打开插件仓库').message; }
                }}><ExternalLink size={13} />仓库</Button>
                {#if installedById.has(plugin.id)}<Button size="sm" variant="outline" disabled={disabled || installing} onclick={() => onmanage(plugin.id)}>管理插件</Button>{/if}
                <Button size="sm" variant={installedById.has(plugin.id) ? 'outline' : 'default'} disabled={disabled || installing} onclick={() => choose(plugin)}><Download size={14} />{installedById.has(plugin.id) ? '版本管理' : '查看版本'}</Button>
              </div>
            </article>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  p { margin: 0; font-size: 12px; color: var(--muted-foreground); overflow-wrap: anywhere; }
  .error { color: var(--destructive); }
  .plugin-catalog { display: flex; flex: 1; flex-direction: column; min-height: 0; overflow: hidden; }
  .plugin-catalog.is-market-list { height: min(540px, calc(100dvh - 170px)); }
  .plugin-catalog-toolbar { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 12px; flex-shrink: 0; padding: 0 0 12px; border-bottom: 1px solid var(--border); }
  .plugin-catalog-toolbar > div:first-child { display: grid; gap: 2px; min-width: 0; }
  .plugin-catalog-toolbar strong { font-size: 16px; font-weight: 600; color: var(--foreground); }
  .plugin-catalog-scroll { flex: 1; min-height: 0; overflow: auto; overscroll-behavior: contain; scrollbar-width: none; -ms-overflow-style: none; padding: 12px 2px 2px; }
  .plugin-catalog-scroll::-webkit-scrollbar { display: none; width: 0; height: 0; }
  .plugin-release-workspace { display: grid; grid-template-rows: auto minmax(0, 1fr) auto; flex: 1; min-height: 0; overflow: hidden; }
  .plugin-release-nav { display: flex; align-items: center; gap: 6px; padding-bottom: 10px; border-bottom: 1px solid var(--border); }
  .plugin-release-scroll { display: flex; flex-direction: column; gap: 16px; min-height: 0; overflow: auto; overscroll-behavior: contain; scrollbar-width: none; -ms-overflow-style: none; padding: 16px 2px 14px; }
  .plugin-release-scroll::-webkit-scrollbar { display: none; width: 0; height: 0; }
  .plugin-release-hero { display: flex; align-items: flex-start; gap: 14px; }
  .release-hero-copy { display: flex; flex-direction: column; gap: 6px; min-width: 0; flex: 1; }
  .release-hero-title { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; min-width: 0; }
  .release-hero-title strong { font-size: 16px; font-weight: 600; color: var(--foreground); line-height: 1.25; }
  .release-hero-links { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; font-size: 11.5px; color: var(--muted-foreground); }
  .release-dot { opacity: 0.45; }
  .release-inline-link { display: inline-flex; align-items: center; gap: 3px; padding: 0; border: 0; background: transparent; color: var(--muted-foreground); font: inherit; cursor: pointer; transition: color 120ms ease; }
  .release-inline-link:hover { color: var(--accent-foreground); text-decoration: underline; text-underline-offset: 2px; }
  .release-inline-link:focus-visible { outline: 2px solid var(--ring); outline-offset: 2px; border-radius: 4px; }
  .release-hero-desc { font-size: 12.5px; line-height: 1.6; color: var(--muted-foreground); }
  .release-traits { display: flex; flex-wrap: wrap; gap: 6px; padding-top: 2px; }
  .release-trait { display: inline-flex; align-items: center; height: 22px; padding: 0 8px; border-radius: 6px; background: var(--muted); color: var(--muted-foreground); font-size: 11px; font-weight: 500; }
  .release-trait-surface { background: color-mix(in srgb, var(--accent) 70%, transparent); color: var(--accent-foreground); }
  .release-versions-section { display: flex; flex: 1; flex-direction: column; gap: 8px; min-height: 0; }
  .release-versions-header { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 8px 12px; flex-shrink: 0; }
  .release-versions-controls { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; min-width: 0; }
  .release-version-search { position: relative; width: 170px; min-width: 0; }
  .release-version-search > :global(svg) { position: absolute; left: 9px; top: 50%; transform: translateY(-50%); color: var(--muted-foreground); pointer-events: none; }
  .release-versions-heading { font-size: 11.5px; font-weight: 600; color: var(--foreground); }
  .channel-count { display: inline-flex; align-items: center; justify-content: center; min-width: 16px; height: 16px; padding: 0 4px; border-radius: 999px; background: color-mix(in srgb, var(--foreground) 8%, transparent); font-family: var(--font-mono, monospace); font-size: 10px; font-weight: 600; font-variant-numeric: tabular-nums; }
  .channel-count.empty { opacity: 0.45; }
  .release-versions-state { display: flex; align-items: center; gap: 7px; padding: 12px 14px; border: 1px solid var(--border); border-radius: 10px; background: var(--surface); color: var(--muted-foreground); font-size: 12px; }
  .release-version-list { display: flex; flex-direction: column; max-height: min(320px, 44dvh); margin: 0; padding: 0; list-style: none; overflow-y: auto; overflow-x: hidden; overscroll-behavior: contain; -webkit-overflow-scrolling: touch; scrollbar-width: none; -ms-overflow-style: none; border: 1px solid var(--border); border-radius: 10px; background: var(--surface); }
  .release-version-list::-webkit-scrollbar { display: none; width: 0; height: 0; }
  :global(.dm-fullscreen) .release-version-list { flex: 1; max-height: none; min-height: 200px; }
  .release-version-item { border-bottom: 1px solid color-mix(in srgb, var(--border) 68%, transparent); }
  .release-version-item:last-child { border-bottom: 0; }
  .release-version-row { display: flex; align-items: center; gap: 10px; width: 100%; min-height: 38px; padding: 7px 12px; border: 0; background: transparent; text-align: left; cursor: pointer; transition: background 120ms ease; }
  .release-version-row:hover:not(:disabled) { background: color-mix(in srgb, var(--muted) 65%, transparent); }
  .release-version-row.selected { background: color-mix(in srgb, var(--accent) 55%, var(--card)); }
  .release-version-row:focus-visible { outline: 2px solid var(--ring); outline-offset: -2px; }
  .release-version-row:disabled { cursor: default; opacity: 0.7; }
  .version-check { display: inline-flex; align-items: center; justify-content: center; width: 15px; height: 15px; border-radius: 50%; border: 1.5px solid color-mix(in srgb, var(--muted-foreground) 42%, transparent); flex-shrink: 0; transition: background 120ms ease, border-color 120ms ease; }
  .version-check.selected { border-color: var(--ring); background: var(--ring); color: #ffffff; }
  .version-badges { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; min-width: 0; }
  .release-meta-mono { font-family: var(--font-mono, monospace); font-size: 12px; font-weight: 500; color: var(--foreground); white-space: nowrap; }
  .release-date { margin-left: auto; font-family: var(--font-mono, monospace); font-size: 11px; color: var(--muted-foreground); font-variant-numeric: tabular-nums; white-space: nowrap; flex-shrink: 0; }
  .release-badge { display: inline-flex; align-items: center; height: 20px; padding: 0 7px; border-radius: 999px; font-size: 10.5px; font-weight: 600; white-space: nowrap; }
  .release-badge-success { background: color-mix(in srgb, var(--success) 12%, transparent); color: var(--success); }
  .release-badge-warn { background: color-mix(in srgb, var(--warning) 14%, transparent); color: var(--warning); }
  .release-badge-muted { background: var(--muted); color: var(--muted-foreground); font-weight: 500; }
  .release-notes-section { display: flex; flex-direction: column; gap: 7px; }
  .release-notes-header { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .release-notes-heading { font-size: 11.5px; font-weight: 600; color: var(--foreground); }
  .release-notes { white-space: pre-wrap; overflow-wrap: anywhere; font: inherit; font-size: 12px; line-height: 1.6; max-height: 180px; overflow: auto; overscroll-behavior: contain; scrollbar-width: none; -ms-overflow-style: none; margin: 0; padding: 12px 14px; border-radius: 9px; border: 1px solid var(--border); background: var(--surface); color: var(--foreground); }
  .release-notes::-webkit-scrollbar { display: none; width: 0; height: 0; }
  .version-notice { padding: 10px 12px; border-radius: 8px; border: 1px solid color-mix(in srgb, var(--warning) 24%, var(--border)); background: color-mix(in srgb, var(--warning) 7%, var(--card)); color: var(--foreground); line-height: 1.55; }
  .release-error-row { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 10px 12px; border-radius: 8px; border: 1px solid color-mix(in srgb, var(--destructive) 30%, var(--border)); background: color-mix(in srgb, var(--destructive) 7%, var(--card)); }
  .permission-change-review { display: grid; gap: 8px; padding: 12px 14px; border: 1px solid color-mix(in srgb, var(--destructive) 30%, var(--border)); border-radius: 10px; background: color-mix(in srgb, var(--destructive) 6%, var(--card)); }
  .permission-change-review strong { font-size: 12.5px; font-weight: 600; color: var(--foreground); }
  .permission-change-review ul { display: grid; gap: 6px; margin: 0; padding-left: 18px; font-size: 11.5px; }
  .permission-change-review li span, .permission-change-review li b, .permission-change-review li code { margin-right: 6px; }
  .permission-change-review code { overflow-wrap: anywhere; }
  .plugin-release-footer { display: flex; align-items: center; justify-content: space-between; gap: 16px; padding-top: 12px; border-top: 1px solid var(--border); }
  .plugin-release-footer-status { flex: 1; min-width: 0; }
  .footer-progress { display: flex; flex-direction: column; gap: 6px; max-width: 420px; }
  .footer-progress-head { display: flex; align-items: center; justify-content: space-between; gap: 10px; font-size: 11.5px; }
  .footer-progress-title { display: inline-flex; align-items: center; gap: 6px; font-weight: 500; color: var(--foreground); min-width: 0; }
  .footer-progress-metric { font-family: var(--font-mono, monospace); font-size: 11px; font-weight: 600; font-variant-numeric: tabular-nums; color: var(--accent-foreground); flex-shrink: 0; }
  .footer-progress-metric.verifying { color: var(--success); }
  .progress-track { position: relative; width: 100%; height: 5px; border-radius: 999px; background: color-mix(in srgb, var(--foreground) 9%, transparent); overflow: hidden; }
  .progress-fill { height: 100%; border-radius: 999px; background: var(--ring); transition: width 180ms ease; }
  .progress-fill.verifying { background: var(--success); }
  .progress-fill.indeterminate { width: 38%; animation: plugin-progress-slide 1.2s ease-in-out infinite; }
  @keyframes plugin-progress-slide {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(300%); }
  }
  @media (max-width: 760px) {
    .plugin-catalog-toolbar { align-items: stretch; flex-direction: column; }
    .plugin-catalog-toolbar :global(.plugins-toolbar-actions) { width: 100%; flex-wrap: wrap; }
    .plugin-catalog-toolbar :global(.plugins-search) { flex: 1; width: auto; min-width: 150px; }
  }
  @media (max-width: 560px) {
    .plugin-release-footer { flex-direction: column; align-items: stretch; gap: 10px; }
    .footer-progress { max-width: none; }
  }
</style>
