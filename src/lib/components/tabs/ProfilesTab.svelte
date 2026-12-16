<script lang="ts">
  import { inspectSelectionFailure, recordSubscriptionError, selectionFailure, selectionUnconfirmed, subscriptionHistory, subscriptionUnconfirmed } from '$lib/services/subscription-outcome.svelte';
  import { selectionMessage } from '$lib/services/apply-outcome';
  import { onMount, untrack } from 'svelte';
  import ProfileMaterials from '$lib/components/configuration/ProfileMaterials.svelte';
  import {
    Search,
    RefreshCw,
    CloudSync,
    Plus,
    Ellipsis,
    Check,
    Pencil,
    FileJson,
    CloudDownload,
    Puzzle,
    CalendarDays,
    Clock3,
    Trash2,
  } from '@lucide/svelte';
  import { store } from '$lib/services/store.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { createLatestRequestGate } from '$lib/services/latest-request-gate.js';
  import { configurationKind, filterConfigurations, pluginLabel } from '$lib/features/configuration/catalog';
  import {
    detachSubscriptionConfig,
    listProxyConfigs,
    removeProxyConfig,
    setActiveProxyConfig,
    syncAllSubscriptionConfigs,
    syncSubscriptionConfig,
  } from '$lib/services/config';
  import { getAppConfig } from '$lib/services/core';
  import * as toast from '$lib/services/toast.svelte';
  import type { ProxyConfig } from '$lib/types/domain';
  import ConfigurationEditor from '$lib/components/configuration/ConfigurationEditor.svelte';
  import SubscriptionEditor from '$lib/components/configuration/SubscriptionEditor.svelte';
  import { subscriptionUsage } from '$lib/features/mobile/subscription-usage';
  import ConfigurationSource from '$lib/components/configuration/ConfigurationSource.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import * as Segmented from '$lib/components/AppSegmentedControl';
  import * as Dialog from '$lib/components/ui/dialog';

  let {
    mobile = false,
    locationTarget,
  }: {
    mobile?: boolean;
    locationTarget?: import('$lib/features/mobile/location').MobileLocationTarget;
  } = $props();

  let entries = $state<ProxyConfig[]>([]);
  let activeConfigId = $state<string | null>(null);
  let selectionGeneration = $state<number>();
  let deleteGeneration = $state<number>();
  let loading = $state(true);
  let loadError = $state('');
  let operationError = $state('');
  let busyId = $state<string | null>(null);
  let query = $state('');
  let kind = $state('all');
  let showCreate = $state(false);
  let showLocal = $state(false);
  let showSource = $state(false);
  let editingProfileId = $state<string | null>(null);
  let editingSubscriptionConfig = $state<ProxyConfig | null>(null);
  let detailId = $state<string | null>(null);

  let deleteTarget = $state<ProxyConfig | null>(null);
  let deletingActive = $state(false);
  let removalChoice = $state('');
  let deleteError = $state('');

  const detail = $derived(entries.find((entry) => entry.id === detailId) ?? null);
  const gate = createLatestRequestGate();
  const filtered = $derived(filterConfigurations(entries, kind, query));
  const busy = $derived(busyId !== null);
  const canOpenPlugin = $derived(store.isNavOperable('plugins'));
  const canEdit = $derived(store.isActionOperable('proxyConfig.upsert'));
  // The host's bulk command includes every unmanaged subscription, even manual ones.
  const subscriptions = $derived(entries.filter((entry) => entry.subscription && !entry.managedSource));
  let hostPending = $state(false);
  function unconfirmed(entry: ProxyConfig) {
    const sub = entry.subscription;
    return Boolean(hostPending || selectionUnconfirmed() || subscriptionUnconfirmed(entry.id) ||
      sub?.pendingApply || subscriptionHistory(sub)?.unknown);
  }
  const detailLocked = $derived(detail != null && unconfirmed(detail));
  const canUpdateAll = $derived(
    canEdit && subscriptions.some((entry) => entry.subscription?.enabled)
      && !subscriptions.some(unconfirmed),
  );
  const canRemove = $derived(store.isActionOperable('proxyConfig.remove'));
  let replacementOptions = $state<{ value: string; label: string; id: string; revision: number }[]>([]);
  const replacement = $derived(replacementOptions.find(option => option.value === removalChoice));
  const needsChoice = $derived(deletingActive && removalChoice !== 'stop' && !replacement);

  async function refresh(inspect = false) {
    const request = gate.begin();
    try {
      const [result, appConfig, inspection] = await Promise.all([
        listProxyConfigs(), getAppConfig(), inspect ? inspectSelectionFailure() : null,
      ]);
      if (gate.canApply(request)) {
        if (inspection) operationError = inspection;
        entries = result;
        activeConfigId = appConfig.activeProxyConfigId;
        selectionGeneration = appConfig.selectionGeneration;
        hostPending = Boolean(appConfig.pendingProxyConfigActivation);
        loadError = '';
      }
    } catch {
      if (gate.canApply(request)) loadError = '加载配置失败，请刷新列表核对。';
    } finally {
      if (gate.isLatest(request)) loading = false;
    }
  }

  $effect(() => {
    void proxyConfigSignal.revision;
    untrack(() => {
      void refresh();
    });
  });

  onMount(() => () => gate.reset());

  async function run(id: string, action: () => Promise<void>) {
    if (busy) return;
    busyId = id;
    operationError = '';
    try {
      await action();
    } catch (cause) {
      operationError = recordSubscriptionError(id, cause) ?? '配置操作未完成，请刷新列表核对。';
    } finally {
      await refresh();
      busyId = null;
    }
  }

  async function saved() {
    await refresh();
    try {
      await guiState.refreshNodeStateAfterConfigChange();
    } catch {
      toast.warning('配置已保存，但节点状态刷新失败，请稍后刷新查看');
    }
  }

  let editTrigger: HTMLElement | null = null;
  function closeEditor() {
    showLocal = false;
    showSource = false;
    const trigger = editTrigger;
    editTrigger = null;
    if (trigger) requestAnimationFrame(() => trigger.focus());
  }

  const shortDate = new Intl.DateTimeFormat('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit' });
  function bytes(value: number) {
    const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'];
    const index = Math.min(units.length - 1, Math.floor(Math.log2(Math.max(1, value)) / 10));
    return `${Number((value / 1024 ** index).toFixed(1))} ${units[index]}`;
  }

  function editLocal(entry?: ProxyConfig) {
    editingProfileId = entry?.id ?? null;
    showLocal = true;
  }

  function updateSubscription(entry: ProxyConfig) {
    if (!canEdit || !entry.subscription || unconfirmed(entry) || entry.managedSource) return;
    void run(entry.id, async () => {
      if (selectionGeneration == null) throw { code: 'conflict' };
      const outcome = await syncSubscriptionConfig(entry.id, undefined, {
        expectedRevision: entry.revision, expectedActiveId: activeConfigId,
        expectedSelectionGeneration: selectionGeneration, expectedUrl: entry.subscription?.url,
        recoverEmpty: entry.content == null,
      });
      if (outcome.applyOutcome) {
        await guiState.refreshNodeStateAfterConfigChange();
      }
      toast.success(outcome.contentUpdated ? '订阅配置已更新' : '订阅内容无变化，已检查规则集');
    });
  }

  function detachSubscription(entry: ProxyConfig) {
    if (!canEdit || !entry.subscription || unconfirmed(entry) || entry.managedSource) return;
    void run(entry.id, async () => {
      await detachSubscriptionConfig(entry.id);
      detailId = null;
      toast.success('已取消订阅，转为普通本地配置');
    });
  }

  function activate(entry: ProxyConfig) {
    if (entry.content == null || !canEdit || unconfirmed(entry)) return;
    void run(entry.id, async () => {
      const activation = await setActiveProxyConfig(entry.id).catch(cause => {
        operationError = selectionFailure(cause);
        return null;
      });
      if (!activation) return;
      await saved();
      toast.success(selectionMessage(activation));
    });
  }

  function requestDelete(entry: ProxyConfig) {
    detailId = null;
    deleteTarget = entry;
    deleteGeneration = selectionGeneration;
    deletingActive = entry.id === activeConfigId;
    // A background list refresh must not upgrade an open confirmation.
    replacementOptions = entries.filter(item => item.id !== entry.id && item.content != null &&
      Number.isSafeInteger(item.revision) && !unconfirmed(item))
      .map(item => ({ value: 'config:' + item.id, label: item.name, id: item.id, revision: item.revision }));
    removalChoice = '';
    deleteError = '';
  }

  async function confirmDelete() {
    if (!deleteTarget || busy || needsChoice) return;
    const target = deleteTarget;
    if (deleteGeneration == null || deleteGeneration !== selectionGeneration || unconfirmed(target) ||
        (replacement && !entries.some(item => item.id === replacement?.id &&
        item.revision === replacement.revision && !unconfirmed(item)))) {
      deleteError = '配置已变化，请重新确认删除范围。';
      return;
    }
    busyId = target.id;
    deleteError = '';
    try {
      const outcome = await removeProxyConfig({
        id: target.id,
        expectedRevision: target.revision,
        expectedSelectionGeneration: deleteGeneration,
        expectedActive: deletingActive,
        replacementId: deletingActive ? replacement?.id ?? null : null,
        ...(deletingActive && replacement && { expectedReplacementRevision: replacement.revision }),
      });
      deleteTarget = null;
      await refresh();
      if (outcome.wasActive) {
        await guiState.refreshNodeStateAfterConfigChange();
      }
      toast.success(outcome.wasActive && outcome.nextActiveId ? '已删除并切换配置'
        : outcome.stoppedRuntime ? '已删除配置并停止代理' : '已删除配置');
    } catch (cause) {
      deleteError = deletingActive ? selectionFailure(cause)
        : recordSubscriptionError(target.id, cause) ?? '配置已变化，请重新确认删除范围。';
    } finally {
      busyId = null;
    }
  }
</script>

{#if mobile}
  <ProfileMaterials mobile {locationTarget} />
{:else}
  <div class="profiles-root desk-card">
    <header class="toolbar" role="group" aria-label="配置管理">
      <Segmented.Root value={kind} onValueChange={(value) => (kind = value)} aria-label="配置来源类型">
        <Segmented.Item value="all">全部</Segmented.Item>
        <Segmented.Item value="local">本地</Segmented.Item>
        <Segmented.Item value="subscription">订阅</Segmented.Item>
        <Segmented.Item value="managed">插件托管</Segmented.Item>
      </Segmented.Root>
      <div class="toolbar-search">
        <span class="search-icon"><Search class="size-4" /></span>
        <Input
          bind:value={query}
          onkeydown={(event) => { if (event.key === 'Escape' && query) { event.stopPropagation(); query = ''; } }}
          class="pl-8 pr-7"
          aria-label="搜索配置"
          placeholder="搜索配置名称或订阅地址"
        />
        {#if query}
          <button
            data-slot="surface-button"
            type="button"
            class="search-clear"
            aria-label="清除搜索"
            title="清除搜索"
            onclick={() => (query = '')}
          >
            ×
          </button>
        {/if}
      </div>
      <div class="toolbar-actions">
        <Button
          size="icon"
          variant="ghost"
          aria-label="更新全部订阅"
          title="更新全部订阅"
          disabled={busy || !canUpdateAll}
          onclick={() =>
            run('all', async () => {
              const result = await syncAllSubscriptionConfigs();
              await guiState.refreshNodeStateAfterConfigChange();
              const failed = result.errors.filter(item => item.status === 'failed').length;
              const unknown = result.errors.filter(item => item.status === 'unknown').length;
              if (unknown) {
                toast.warning(`订阅更新：成功 ${result.succeeded}/${result.total}，失败 ${failed}，结果未知 ${unknown}。请刷新配置列表核对。`);
              } else if (failed) {
                toast.warning(`更新完成：成功 ${result.succeeded}/${result.total}，失败 ${failed}`);
              } else {
                toast.success(`已更新 ${result.succeeded} 份订阅配置`);
              }
            })}
        >
          <CloudSync class="size-4" />
        </Button>
        <Button size="icon" variant="ghost" disabled={busy} onclick={() => refresh(true)} aria-label="刷新配置列表" title="刷新配置列表">
          <RefreshCw class="size-4" />
        </Button>
        {#if canEdit}
          <Button size="icon" aria-label="添加配置" title="添加配置" disabled={busy} data-desktop-guide-target="add" onclick={() => (showCreate = true)}>
            <Plus class="size-4" />
          </Button>
        {/if}
      </div>
    </header>

    <div class="list-shell">
      {#if loadError}
        <div role="alert" class="error">
          {loadError}
          <Button variant="outline" size="sm" onclick={() => refresh()}>重试</Button>
        </div>
      {/if}
      {#if operationError}<p role="alert" class="error">{operationError}</p>{/if}
      {#if loading}
        <p class="empty">正在加载配置…</p>
      {:else if !filtered.length}
        <div class="empty">
          <p>{entries.length ? '没有匹配的配置' : '还没有配置，可添加本地文件、JSON 或订阅。'}</p>
          {#if entries.length && (query || kind !== 'all')}
            <Button variant="outline" size="sm" onclick={() => { query = ''; kind = 'all'; }}>清除筛选</Button>
          {:else if !entries.length && canEdit}
            <Button size="sm" onclick={() => (showCreate = true)}>
              <Plus class="size-3.5" />
              <span>立即添加配置</span>
            </Button>
          {/if}
        </div>
      {:else}
        <div class="config-list">
          {#each filtered as entry (entry.id)}
            {@const entryKind = configurationKind(entry)}
            {@const isActive = entry.id === activeConfigId}
            {@const sub = entry.subscription ?? null}
            {@const locked = unconfirmed(entry)}
            {@const updateDisabled = busy || !canEdit || locked}
            {@const usage = sub ? subscriptionUsage(sub) : null}
            {@const failure = subscriptionHistory(sub)}
            {@const isExpired = sub?.expireAtUnixMs != null && sub.expireAtUnixMs < Date.now()}
            {@const Icon = entryKind === 'local' ? FileJson : entryKind === 'managed' ? Puzzle : CloudDownload}
            <article class="config-card" class:active={isActive} class:has-error={Boolean(failure)} aria-label={`配置 ${entry.name}`}>
              <div class="identity">
                <span class="source-icon"><Icon class="size-5" /></span>
                <div class="heading">
                  <h3 title={entry.name}>{entry.name}</h3>
                  <div class="meta-row">
                    <p class="metadata">
                      {entryKind === 'local' ? '本地配置' : entryKind === 'managed' ? '插件托管' : 'URL 订阅'}
                    </p>
                    {#if locked}
                      <span class="status-chip warn">应用结果尚未确认</span>
                    {:else if entry.content == null}
                      <span class="status-chip pending">待更新</span>
                    {/if}
                    {#if isExpired}
                      <span class="status-chip warn">已到期</span>
                    {/if}
                    {#if failure}
                      <span class="status-chip danger">更新失败</span>
                    {/if}
                  </div>
                </div>
                {#if isActive}<span class="in-use"><Check class="size-3.5" />使用中</span>{/if}
              </div>

              {#if sub && usage && (usage.used !== null || usage.total !== null)}
                <div class="quota">
                  <div class="quota-values">
                    <span>{usage.used !== null ? '已用流量' : '总额度'}</span>
                    <strong>
                      {bytes(usage.used ?? usage.total!)}{#if usage.used !== null && usage.total !== null}<small>{' / '}{bytes(usage.total)}</small>{/if}
                    </strong>
                  </div>
                  {#if usage.percent !== null}
                    <progress aria-label="已用额度" value={usage.percent} max="100"></progress>
                  {/if}
                </div>
              {/if}

              {#if entryKind === 'local' && Number.isFinite(entry.updatedAtUnixMs) && entry.updatedAtUnixMs > 0}
                <div class="dates"><span><Clock3 class="size-3.5" />保存 {shortDate.format(entry.updatedAtUnixMs)}</span></div>
              {/if}

              {#if sub && (sub.lastUpdatedAtUnixMs != null || sub.expireAtUnixMs != null)}
                <div class="dates">
                  {#if sub.lastUpdatedAtUnixMs != null}
                    <span><Clock3 class="size-3.5" />更新 {shortDate.format(sub.lastUpdatedAtUnixMs)}</span>
                  {/if}
                  {#if sub.expireAtUnixMs != null}
                    <span class:expired-date={isExpired}>
                      <CalendarDays class="size-3.5" />{isExpired ? '已到期' : '到期'} {shortDate.format(sub.expireAtUnixMs)}
                    </span>
                  {/if}
                </div>
              {/if}

              {#if failure}
                <div class="error row-notice" role="alert">
                  <span>{failure.message}</span>
                </div>
              {/if}

              <div class="card-actions">
                <div class="tools">
                  {#if entryKind !== 'managed' && canEdit}
                    <Button
                      size="icon-sm"
                      variant="ghost"
                      disabled={busy || locked}
                      aria-label={entry.content != null ? '编辑配置' : '编辑订阅属性'}
                      title={entry.content != null ? '编辑配置' : '编辑订阅属性'}
                      onclick={(event) => {
                        editTrigger = event.currentTarget;
                        if (entry.content != null) editLocal(entry);
                        else {
                          editingSubscriptionConfig = entry;
                          showSource = true;
                        }
                      }}
                    >
                      <Pencil class="size-4" />
                    </Button>
                  {:else if entryKind === 'managed'}
                    <Button
                      size="icon-sm"
                      variant="ghost"
                      aria-label="前往来源插件"
                      title="前往来源插件"
                      disabled={!canOpenPlugin}
                      onclick={() => store.openTab('plugins')}
                    >
                      <Puzzle class="size-4" />
                    </Button>
                  {/if}

                  {#if sub && entryKind !== 'managed'}
                    <Button
                      size="icon-sm"
                      variant="ghost"
                      aria-label="更新订阅"
                      title="更新订阅"
                      disabled={updateDisabled}
                      onclick={() => updateSubscription(entry)}
                    >
                      <RefreshCw class="size-4" />
                    </Button>
                  {/if}

                  <Button size="icon-sm" variant="ghost" aria-label="更多配置操作" title="更多操作与详情" onclick={() => (detailId = entry.id)}>
                    <Ellipsis class="size-4" />
                  </Button>
                </div>

                {#if !isActive}
                  {#if entry.content != null}
                    <Button size="xs" variant="outline" disabled={updateDisabled} data-desktop-guide-target="activate" onclick={() => activate(entry)}>
                      启用配置
                    </Button>
                  {:else if sub && entryKind !== 'managed'}
                    <Button size="xs" variant="outline" disabled={updateDisabled} onclick={() => updateSubscription(entry)}>
                      更新配置
                    </Button>
                  {/if}
                {/if}
              </div>
            </article>
          {/each}
        </div>
      {/if}
    </div>

    <footer>共 {filtered.length} 份配置</footer>
  </div>

  <Dialog.Root open={!!detail} onOpenChange={(open) => { if (!open && !busy) detailId = null; }}>
    <Dialog.Content showCloseButton={!busy} escapeKeydownBehavior={busy ? 'ignore' : 'close'} interactOutsideBehavior={busy ? 'ignore' : 'close'}>
      {#if detail}
        <Dialog.Header>
          <Dialog.Title>{detail.name}</Dialog.Title>
          <Dialog.Description>配置详情 · {Number.isSafeInteger(detail.revision) ? '修订 #' + detail.revision : '修订无法确认'}</Dialog.Description>
        </Dialog.Header>
        <Dialog.Body class="grid gap-4">
          {#if detail.content != null && !detail.managedSource?.sealed}
            <Button variant="outline" disabled={busy || detailLocked} onclick={() => { editLocal(detail!); detailId = null; }}>查看 / 编辑 JSON</Button>
          {/if}
          {#if detail.managedSource}
            <Button variant="outline" disabled={!canOpenPlugin} onclick={() => { detailId = null; store.openTab('plugins'); }}>
              前往来源插件 · {pluginLabel(detail.managedSource.pluginId)}
            </Button>
          {:else if canRemove}
            <Button variant="ghost" disabled={busy || detailLocked} onclick={() => requestDelete(detail!)}><Trash2 class="size-4" />删除配置</Button>
          {/if}
          <ConfigurationSource
            config={detail}
            unconfirmed={detailLocked}
            {canEdit}
            {canOpenPlugin}
            {busy}
            onupdate={() => updateSubscription(detail!)}
            onedit={() => {
              const target = detail!;
              detailId = null;
              editingSubscriptionConfig = target;
              showSource = true;
            }}
            ondetach={() => detachSubscription(detail!)}
            onplugin={() => {
              detailId = null;
              store.openTab('plugins');
            }}
          />
          {#if operationError}<p role="alert" class="error">{operationError}</p>{/if}
        </Dialog.Body>
      {/if}
    </Dialog.Content>
  </Dialog.Root>

  {#if showLocal}
    <ConfigurationEditor profileId={editingProfileId} onsaved={saved} onclose={closeEditor} />
  {/if}
  {#if showSource}
    <SubscriptionEditor config={editingSubscriptionConfig} onsaved={saved} onclose={closeEditor} />
  {/if}

  <Dialog.Root bind:open={showCreate}>
    <Dialog.Content>
      <Dialog.Header>
        <Dialog.Title>添加配置</Dialog.Title>
        <Dialog.Description>选择配置来源，所有代理配置在同一列表中统一管理。</Dialog.Description>
      </Dialog.Header>
      <Dialog.Body class="grid gap-3">
        <Button variant="outline" onclick={() => { showCreate = false; editLocal(); }}>本地文件或 JSON</Button>
        <Button variant="outline" onclick={() => { showCreate = false; editingSubscriptionConfig = null; showSource = true; }}>URL 订阅</Button>
        <Button variant="outline" onclick={() => { showCreate = false; store.openTab('plugins'); }}>插件托管</Button>
      </Dialog.Body>
    </Dialog.Content>
  </Dialog.Root>

  <Dialog.Root open={deleteTarget !== null} onOpenChange={(open) => { if (!open && !busy) deleteTarget = null; }}>
    <Dialog.Content>
      {#if deleteTarget}
        <Dialog.Header>
          <Dialog.Title>删除配置「{deleteTarget.name}」</Dialog.Title>
          <Dialog.Description>
            {#if deletingActive}
              该配置当前正在使用。{deleteTarget.subscription ? '删除配置将同时删除其订阅属性。' : ''}可选择删除后切换到其他可用配置，或不切换直接停止使用。
            {:else}
              该配置未处于活动状态，将直接删除（含其订阅属性），不中断当前代理运行。
            {/if}
          </Dialog.Description>
        </Dialog.Header>
        <Dialog.Body class="grid gap-3">
          {#if deletingActive}
            <label class="grid gap-2">
              删除后的操作
              <FieldSelect
                bind:value={removalChoice}
                placeholder="请选择替代配置或停止使用（清空当前活动配置）"
                options={[{ value: 'stop', label: '停止使用（清空当前活动配置）' }, ...replacementOptions]}
                disabled={busy}
                aria-label="替代配置"
              />
            </label>
          {/if}
          {#if deleteError}<p role="alert" class="error">{deleteError}</p>{/if}
        </Dialog.Body>
        <Dialog.Footer>
          <Button variant="outline" disabled={busy} onclick={() => (deleteTarget = null)}>取消</Button>
          <Button variant="destructive" disabled={busy || needsChoice || unconfirmed(deleteTarget)} onclick={confirmDelete}>
            {busy ? '删除中…' : '确认删除'}
          </Button>
        </Dialog.Footer>
      {/if}
    </Dialog.Content>
  </Dialog.Root>
{/if}

<style>
  .profiles-root { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; overflow: hidden; container-type: inline-size; }
  .toolbar { display: flex; flex: none; align-items: center; flex-wrap: wrap; gap: 8px; padding: 8px 12px; border-bottom: 1px solid var(--border); }
  .toolbar-actions { display: flex; align-items: center; gap: 4px; }
  .toolbar-search { position: relative; max-width: 320px; flex: 1 1 130px; margin-left: auto; }
  .search-icon { position: absolute; left: 9px; top: 50%; transform: translateY(-50%); color: var(--muted-foreground); pointer-events: none; }
  .search-clear { position: absolute; right: 6px; top: 50%; transform: translateY(-50%); width: 18px; height: 18px; border-radius: 999px; display: inline-flex; align-items: center; justify-content: center; font-size: 13px; line-height: 1; color: var(--muted-foreground); cursor: pointer; }
  .search-clear:hover { background: var(--muted); color: var(--foreground); }
  .list-shell { flex: 1; min-height: 0; overflow: auto; padding: 14px 16px; }
  .empty { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px; padding: 36px 16px; color: var(--muted-foreground); font-size: 12.5px; text-align: center; }
  .config-list {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 276px), 336px));
    justify-content: start;
    gap: 12px;
    align-items: stretch;
  }
  .config-card {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: 8px;
    padding: 12px 14px 8px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--card);
    transition: border-color 140ms ease, background-color 140ms ease;
  }
  .config-card:hover { border-color: color-mix(in srgb, var(--foreground) 18%, var(--border)); }
  .config-card.active {
    border-color: var(--accent-foreground);
    box-shadow: inset 3px 0 0 var(--accent-foreground);
    background: color-mix(in srgb, var(--accent) 44%, var(--card));
  }
  .config-card.has-error { border-color: color-mix(in srgb, var(--destructive) 42%, var(--border)); }
  .identity, .tools, .dates, .dates span, .in-use, .meta-row { display: flex; align-items: center; }
  .identity { gap: 10px; align-items: flex-start; }
  .heading { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .heading h3 {
    font-size: 14px;
    line-height: 20px;
    font-weight: 600;
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow-wrap: anywhere;
  }
  .meta-row { gap: 6px; flex-wrap: wrap; }
  .status-chip {
    font-size: 10.5px;
    line-height: 16px;
    padding: 0 6px;
    border-radius: 999px;
    font-weight: 500;
  }
  .status-chip.pending { background: var(--muted); color: var(--muted-foreground); }
  .status-chip.warn { background: color-mix(in srgb, var(--warning) 16%, transparent); color: var(--warning); }
  .status-chip.danger { background: color-mix(in srgb, var(--destructive) 12%, transparent); color: var(--destructive); }
  .source-icon { flex: none; width: 32px; height: 32px; border-radius: 8px; display: grid; place-items: center; background: var(--muted); color: var(--muted-foreground); }
  .active .source-icon { background: var(--accent); color: var(--accent-foreground); }
  .in-use {
    flex: none;
    gap: 4px;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--accent);
    color: var(--accent-foreground);
    font-size: 11px;
    font-weight: 600;
    white-space: nowrap;
  }
  .metadata, footer, .dates, .quota-values span, .quota-values small { font-size: 12px; color: var(--muted-foreground); }
  .expired-date { color: var(--warning); font-weight: 500; }
  .quota { display: flex; flex-direction: column; gap: 4px; padding: 6px 8px; border-radius: 8px; background: var(--surface); }
  .quota-values, .card-actions { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
  .quota-values strong { font-variant-numeric: tabular-nums; font-size: 13px; }
  .quota-values small { font-weight: 400; }
  progress { width: 100%; height: 4px; display: block; margin-top: 2px; border: 0; border-radius: 8px; overflow: hidden; appearance: none; background: var(--muted); }
  progress::-webkit-progress-bar { background: var(--muted); }
  progress::-webkit-progress-value { background: var(--accent-foreground); border-radius: 8px; }
  .dates { gap: 4px 14px; flex-wrap: wrap; }
  .dates span { gap: 4px; }
  .card-actions { margin-top: auto; border-top: 1px solid var(--border); padding-top: 6px; flex-wrap: wrap; }
  .tools { gap: 2px; }
  .row-notice { display: flex; flex-direction: column; gap: 4px; padding: 6px 8px; border-radius: 6px; background: color-mix(in srgb, var(--destructive) 8%, transparent); }
  .error { color: var(--destructive); font-size: 11.5px; overflow-wrap: anywhere; }
  .empty { padding: 40px 10px; color: var(--muted-foreground); text-align: center; }
  footer { flex: none; text-align: center; padding: 6px 8px; border-top: 1px solid var(--border); }
  @container (max-width: 600px) {
    .config-list { grid-template-columns: minmax(0, 1fr); }
  }
  @container (max-width: 465px) {
    .toolbar-actions { margin-left: auto; }
    .toolbar-search { order: 1; max-width: none; flex-basis: 100%; }
  }
</style>
