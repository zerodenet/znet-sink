<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import {
    AlertTriangle,
    ArrowDown,
    ArrowRight,
    ArrowUp,
    CheckCircle2,
    Info,
    Plus,
    RefreshCw,
    RotateCcw,
    Route,
    Search,
    ShieldAlert,
    Trash2,
  } from '@lucide/svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import { Textarea } from '$lib/components/ui/textarea';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Spinner } from '$lib/components/ui/Spinner';
  import MobileSettingsDraftGuard from '$lib/components/mobile/MobileSettingsDraftGuard.svelte';
  import { optionalMobileNavigation, optionalMobileRoute } from '$lib/features/mobile/context';
  import { routeEditor as editor } from '$lib/features/route-editor/session';
  import {
    CONDITION_OPTIONS,
    MODE_OPTIONS,
    formatSimpleRuleJson,
    summarizeRuleJson,
    type RouteModeKind,
    type SimpleConditionKind,
    type SimpleRuleDraft,
  } from '$lib/features/route-editor/summary';
  import { listProxyConfigs } from '$lib/services/config';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { store } from '$lib/services/store.svelte';

  let { active = true, profileId }: { active?: boolean; profileId?: string } = $props();

  const navigation = untrack(() => optionalMobileNavigation());
  const route = untrack(() => optionalMobileRoute());
  const mobile = Boolean(navigation || route);

  let view = $state(editor.view);
  let profileError = $state<string | null>(null);
  let leaveOpen = $state(false);
  let pendingLeave = $state<(() => void) | null>(null);
  let sourceConfirm = $state(false);
  let permitUnknown = $state(false);
  let checkingCurrent = $state(false);
  let searchQuery = $state('');
  let selectedRowId = $state<string | null>(null);
  let detailMode = $state<'visual' | 'json'>('visual');

  let alive = true;
  let loadVersion = 0;

  const busy = $derived(
    ['loading', 'previewing', 'saving'].includes(view.phase) || view.checking || checkingCurrent,
  );
  const writable = $derived(
    !!view.snapshot?.binding &&
      !view.snapshot.readOnlyReason &&
      !view.snapshot.staleReason &&
      !view.conflict &&
      !busy &&
      view.phase !== 'unknown',
  );
  const availableRuleSets = $derived(view.snapshot?.availableRuleSets ?? []);
  const rowEntries = $derived(
    view.rows.map((row, index) => ({
      row,
      index,
      summary: summarizeRuleJson(row.ruleJson),
    })),
  );
  const filteredEntries = $derived.by(() => {
    const query = searchQuery.trim().toLowerCase();
    if (!query) return rowEntries;
    return rowEntries.filter(
      (entry) =>
        entry.summary.searchText.includes(query) || String(entry.index + 1) === query,
    );
  });
  const selectedEntry = $derived.by(() => {
    if (rowEntries.length === 0) return null;
    if (selectedRowId) {
      const exact = rowEntries.find((entry) => entry.row.id === selectedRowId);
      if (exact) return exact;
    }
    return filteredEntries[0] ?? rowEntries[0];
  });
  const effectiveDetailMode = $derived<'visual' | 'json'>(
    selectedEntry?.summary.simple ? detailMode : 'json',
  );
  const targetOptions = $derived.by(() => {
    const targets = view.snapshot?.targets ?? [];
    const seen = new Set<string>();
    const options: { value: string; label: string }[] = [];
    for (const target of targets) {
      const value = target.kind === 'route' ? `route:${target.tag ?? ''}` : target.kind;
      if (seen.has(value)) continue;
      seen.add(value);
      options.push({
        value,
        label: target.kind === 'route' ? `路由 → ${target.label}` : target.label,
      });
    }
    if (options.length === 0) {
      options.push({ value: 'direct', label: '直连' }, { value: 'reject', label: '拒绝' });
    }
    return options;
  });
  const showPendingApply = $derived(
    !view.snapshot?.readOnlyReason && (view.phase === 'saved' || !!view.snapshot?.pendingApply),
  );
  const routeActive = () =>
    active &&
    (!navigation ||
      !route ||
      (navigation.activeTab === route.tab && navigation.current?.key === route.key));

  async function loadCurrent(fromSource = false) {
    const version = ++loadVersion;
    profileError = null;
    try {
      const id = profileId ?? (await listProxyConfigs()).find((item) => item.active)?.id;
      if (!alive || version !== loadVersion) return;
      if (!id) {
        profileError = '当前没有选中的配置，请先添加或选择配置。';
        return;
      }
      await editor.load(id, fromSource);
    } catch {
      if (alive && version === loadVersion) {
        profileError = '读取当前配置失败，请重试；已有草稿保留。';
      }
    }
  }

  onMount(() => {
    alive = true;
    const off = editor.subscribe((value) => {
      view = value;
    });
    if (view.phase === 'idle') void loadCurrent();
    else void reconcileCurrent();
    const offSource = proxyConfigSignal.onActiveChanged(() => editor.sourceChanged());
    const offNav = navigation?.guardBeforeLeave((next) => {
      if (!routeActive() || view.phase !== 'unknown' || permitUnknown) return true;
      pendingLeave = next;
      leaveOpen = true;
      return false;
    });
    return () => {
      alive = false;
      ++loadVersion;
      off();
      offSource();
      offNav?.();
    };
  });

  export function requestLeave(next: () => void) {
    if (busy || view.dirty || view.phase === 'unknown') {
      pendingLeave = busy ? null : next;
      leaveOpen = true;
      return;
    }
    next();
  }

  function discardAndLeave() {
    if (busy) return;
    const next = pendingLeave;
    pendingLeave = null;
    leaveOpen = false;
    if (view.phase === 'unknown') permitUnknown = true;
    else editor.resetDraft();
    next?.();
    permitUnknown = false;
  }

  async function reconcileCurrent() {
    try {
      const id = profileId ?? (await listProxyConfigs()).find((item) => item.active)?.id;
      if (!alive) return;
      if (id) await editor.reconcile(id);
      else editor.sourceChanged();
    } catch {
      if (alive) editor.sourceChanged();
    }
  }

  async function checkOriginal() {
    if (busy) return;
    checkingCurrent = true;
    try {
      const id = profileId ?? (await listProxyConfigs()).find((item) => item.active)?.id;
      if (alive) await editor.check(id ?? null);
    } catch {
      if (alive) {
        editor.sourceChanged();
        profileError = '当前配置无法读取；原操作仅供历史核对。';
      }
    } finally {
      checkingCurrent = false;
    }
  }

  function refresh() {
    requestLeave(() => void loadCurrent());
  }

  function openWorkspace() {
    requestLeave(() => {
      if (navigation) {
        navigation.open('workspace');
      } else {
        store.settingsSection = 'config';
        store.activeTab = 'settings';
      }
    });
  }

  function handleAddRule() {
    const id = editor.add();
    if (id) {
      selectedRowId = id;
      searchQuery = '';
      detailMode = 'visual';
    }
  }

  function handleRemoveRow(id: string) {
    const index = view.rows.findIndex((row) => row.id === id);
    editor.remove(id);
    if (selectedRowId === id) {
      const next = view.rows[Math.min(index, view.rows.length - 1)];
      selectedRowId = next?.id ?? null;
    }
  }

  function selectRow(id: string) {
    selectedRowId = id;
    const entry = rowEntries.find((item) => item.row.id === id);
    if (entry && !entry.summary.simple) {
      detailMode = 'json';
    }
  }

  function applySimplePatch(patch: Partial<SimpleRuleDraft>) {
    const current = selectedEntry;
    if (!current || !current.summary.simple || !writable) return;
    const next: SimpleRuleDraft = { ...current.summary.simple, ...patch };
    if (next.conditionKind === 'rule_set' && !next.ruleSetTag && availableRuleSets.length > 0) {
      next.ruleSetTag = availableRuleSets[0];
    }
    if (next.actionKind === 'route' && !next.outbound) {
      const firstRoute = view.snapshot?.targets.find((t) => t.kind === 'route' && t.tag);
      next.outbound = firstRoute?.tag ?? 'direct';
    }
    editor.update(current.row.id, formatSimpleRuleJson(next));
  }

  function selectedTargetValue(draft: SimpleRuleDraft): string {
    return draft.actionKind === 'route' ? `route:${draft.outbound}` : draft.actionKind;
  }

  function setTargetFromValue(value: string) {
    if (value === 'direct') applySimplePatch({ actionKind: 'direct', outbound: '' });
    else if (value === 'reject') applySimplePatch({ actionKind: 'reject', outbound: '' });
    else if (value.startsWith('route:')) {
      applySimplePatch({ actionKind: 'route', outbound: value.slice('route:'.length) });
    }
  }

  function conditionPlaceholder(kind: SimpleConditionKind): string {
    return CONDITION_OPTIONS.find((item) => item.value === kind)?.placeholder ?? '';
  }

  function localTime(value: string) {
    const number = Number(value);
    return Number.isSafeInteger(number) && number > 0 && number <= 8640000000000000
      ? new Date(number).toLocaleString('zh-CN', {
          month: '2-digit',
          day: '2-digit',
          hour: '2-digit',
          minute: '2-digit',
        })
      : '未提供';
  }
</script>

<MobileSettingsDraftGuard
  dirty={active && view.dirty && view.phase !== 'unknown'}
  busy={active && busy}
  label="路由规则"
  onDiscard={() => editor.resetDraft()}
/>

{#if mobile}
  <section class="route-workspace mobile" aria-label="原生路由规则编辑器">
    <header>
      <div>
        <h2>路由规则</h2>
        <p>当前选中配置的原生规则，按列表顺序匹配。保存仅修改客户端覆盖。</p>
      </div>
      <Button variant="outline" disabled={busy || view.phase === 'unknown'} onclick={refresh}>
        刷新规则来源
      </Button>
    </header>
    {#if profileError}
      <p role="alert">{profileError}</p>
      <Button variant="outline" disabled={busy} onclick={() => void loadCurrent()}>重试读取</Button>
    {/if}
    {#if view.phase === 'loading'}
      <p role="status">正在读取规则来源…</p>
    {/if}
    {#if view.snapshot}
      <p>配置：{view.snapshot.profileName} · 来源版本时间：{localTime(view.snapshot.sourceUpdatedAtUnixMs)}</p>
      {#if view.snapshot.readOnlyReason}
        <p role="status">{view.snapshot.readOnlyReason}；本入口未提供可编辑正文。</p>
      {/if}
      {#if view.snapshot.staleReason || view.conflict}
        <p role="alert">
          {view.snapshot.staleReason ?? '来源或当前配置已变化，旧草稿仅供核对。'} 旧规则不会自动套用到新来源。
        </p>
      {/if}
      {#if view.message}
        <p role="status">{view.message}</p>
      {/if}
      {#if view.phase === 'unknown'}
        <section aria-label="原规则保存操作">
          <p>原操作：{view.plan?.planId ?? '未提供'}。核对不会重新保存，也不确认运行生效。</p>
          <Button variant="outline" disabled={busy} onclick={() => void checkOriginal()}>
            核对原保存操作
          </Button>
        </section>
      {:else}
        <div class="route-actions">
          <Button disabled={!writable || view.rows.length >= 1000} onclick={() => editor.add()}>
            添加路由规则
          </Button>
          <Button variant="outline" disabled={!writable} onclick={() => void editor.preview()}>
            预览全部规则
          </Button>
          {#if !view.snapshot.readOnlyReason}
            <Button variant="outline" disabled={busy} onclick={() => (sourceConfirm = true)}>
              使用当前来源重建草稿
            </Button>
          {/if}
          {#if view.snapshot.hasLocalOverlay}
            <Button
              variant="outline"
              disabled={!writable}
              onclick={() => void editor.preview('restore_source')}
            >
              预览恢复来源规则
            </Button>
          {/if}
        </div>
      {/if}
      <details>
        <summary>当前配置允许的目标</summary>
        <ul>
          {#each view.snapshot.targets as target}
            <li>{target.kind === 'route' ? target.tag : target.kind} · {target.label}</li>
          {/each}
        </ul>
      </details>
      {#if !view.snapshot.readOnlyReason && view.rows.length === 0}
        <p role="status">当前规则列表为空；保存空列表与恢复来源是不同操作。</p>
      {/if}
      <ol class="route-list">
        {#each view.rows as row, index (row.id)}
          <li>
            <div class="row-header">
              <strong>规则 {index + 1}</strong>
              <span>{row.enabled ? '启用' : '停用'}</span>
              <div class="row-actions">
                <Button
                  variant="outline"
                  aria-label={`上移规则 ${index + 1}`}
                  disabled={!writable || index === 0}
                  onclick={() => editor.move(row.id, -1)}
                >
                  上移
                </Button>
                <Button
                  variant="outline"
                  aria-label={`下移规则 ${index + 1}`}
                  disabled={!writable || index === view.rows.length - 1}
                  onclick={() => editor.move(row.id, 1)}
                >
                  下移
                </Button>
                <Button
                  variant="outline"
                  aria-label={`${row.enabled ? '停用' : '启用'}规则 ${index + 1}`}
                  disabled={!writable}
                  onclick={() => editor.toggle(row.id)}
                >
                  {row.enabled ? '停用' : '启用'}
                </Button>
                <Button
                  variant="destructive"
                  aria-label={`删除规则 ${index + 1}`}
                  disabled={!writable}
                  onclick={() => editor.remove(row.id)}
                >
                  删除
                </Button>
              </div>
            </div>
            <Textarea
              aria-label={`规则 ${index + 1} 原生 JSON`}
              value={row.ruleJson}
              disabled={!writable}
              oninput={(event) => editor.update(row.id, event.currentTarget.value)}
            />
          </li>
        {/each}
      </ol>
      {#if showPendingApply}
        <p role="status">本地材料待应用；运行是否生效须由工作区核对。</p>
        <Button
          variant="outline"
          disabled={busy || view.phase === 'unknown' || view.conflict}
          onclick={openWorkspace}
        >
          前往工作区预检/应用
        </Button>
      {/if}
    {/if}
  </section>
{:else}
  <section class="route-workspace desk-card desktop animate-fade-in" aria-label="原生路由规则编辑器">
    <div class="panel-header">
      <div class="header-meta">
        <span class="profile-name">
          {view.snapshot?.profileName ?? '路由规则'}
        </span>
        {#if view.snapshot}
          <span
            class="summary-counts"
            title={`来源更新时间：${localTime(view.snapshot.sourceUpdatedAtUnixMs)}`}
          >
            {view.rows.length} 条规则
          </span>
          {#if view.snapshot.readOnlyReason}
            <Badge variant="outline">只读</Badge>
          {:else if view.phase === 'unknown'}
            <Badge variant="outline" class="badge-warn">结果待核对</Badge>
          {:else if view.snapshot.staleReason || view.conflict}
            <Badge variant="outline" class="badge-warn">来源已更新</Badge>
          {:else if view.dirty}
            <Badge variant="secondary">未保存</Badge>
          {:else if view.snapshot.hasLocalOverlay}
            <Badge variant="secondary">本地覆盖</Badge>
          {/if}
        {/if}
      </div>

      {#if view.snapshot && !view.snapshot.readOnlyReason && view.rows.length > 0}
        <div class="toolbar-search">
          <span class="search-icon" aria-hidden="true"><Search class="size-3.5" /></span>
          <Input
            bind:value={searchQuery}
            class="pl-8"
            aria-label="搜索路由规则"
            placeholder="搜索条件、目标或模式"
          />
        </div>
      {/if}

      <div class="header-actions">
        {#if view.phase === 'unknown'}
          <Button variant="outline" size="sm" disabled={busy} onclick={() => void checkOriginal()}>
            核对原保存操作
          </Button>
        {:else if view.snapshot && !view.snapshot.readOnlyReason}
          {#if view.snapshot.staleReason || view.conflict}
            <Button size="sm" disabled={busy} onclick={() => (sourceConfirm = true)}>
              <RotateCcw class="h-3.5 w-3.5" />
              <span>使用当前来源重建草稿</span>
            </Button>
          {:else}
            {#if view.snapshot.hasLocalOverlay}
              <Button
                variant="outline"
                size="sm"
                disabled={!writable}
                onclick={() => void editor.preview('restore_source')}
                title="移除本地规则覆盖并恢复来源规则"
              >
                <RotateCcw class="h-3.5 w-3.5" />
                <span>恢复来源</span>
              </Button>
            {/if}
            <Button
              variant="outline"
              size="sm"
              disabled={!writable || view.rows.length >= 1000}
              onclick={handleAddRule}
            >
              <Plus class="h-3.5 w-3.5" />
              <span>添加路由规则</span>
            </Button>
            <Button size="sm" disabled={!writable} onclick={() => void editor.preview()}>
              预览全部规则
            </Button>
          {/if}
        {/if}
        <Button
          variant="ghost"
          size="icon-sm"
          disabled={busy || view.phase === 'unknown'}
          onclick={refresh}
          aria-label="刷新规则来源"
          title="刷新规则来源"
        >
          <RefreshCw class={`h-3.5 w-3.5 ${view.phase === 'loading' ? 'spin' : ''}`} />
        </Button>
      </div>
    </div>

    {#if profileError}
      <div class="notice-bar error" role="alert">
        <div class="notice-copy">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          <span>{profileError}</span>
        </div>
        <Button variant="outline" size="xs" disabled={busy} onclick={() => void loadCurrent()}>
          重试读取
        </Button>
      </div>
    {/if}

    {#if view.snapshot && (view.snapshot.staleReason || view.conflict)}
      <div class="notice-bar warning" role="alert">
        <div class="notice-copy">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          <span>{view.snapshot.staleReason ?? '配置或来源已变化，旧草稿仅供核对，不会自动套用。'}</span>
        </div>
        {#if !view.snapshot.readOnlyReason && view.phase !== 'unknown'}
          <Button variant="outline" size="xs" disabled={busy} onclick={() => (sourceConfirm = true)}>
            重建草稿
          </Button>
        {/if}
      </div>
    {/if}

    {#if view.phase === 'unknown'}
      <div class="notice-bar warning" role="status">
        <div class="notice-copy">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          <span>
            原保存操作（{view.plan?.planId ?? '未提供'}）结果尚未确认，不会自动重复提交。
          </span>
        </div>
        <Button variant="outline" size="xs" disabled={busy} onclick={() => void checkOriginal()}>
          核对原保存操作
        </Button>
      </div>
    {:else if view.message && view.phase !== 'saved'}
      <div
        class={`notice-bar ${view.phase === 'error' ? 'error' : 'info'}`}
        role={view.phase === 'error' ? 'alert' : 'status'}
      >
        <div class="notice-copy">
          {#if view.phase === 'error'}
            <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          {:else}
            <Info class="h-3.5 w-3.5 shrink-0" />
          {/if}
          <span>{view.message}</span>
        </div>
      </div>
    {/if}

    {#if showPendingApply}
      <div class="notice-bar success" role="status">
        <div class="notice-copy">
          <CheckCircle2 class="h-3.5 w-3.5 shrink-0" />
          <span>
            {view.phase === 'saved'
              ? '已保存本地规则覆盖，运行生效需在配置工作区预检并应用。'
              : '当前存在本地规则覆盖，运行状态请以配置工作区核对为准。'}
          </span>
        </div>
        <Button
          variant="outline"
          size="xs"
          disabled={busy || view.phase === 'unknown' || view.conflict}
          onclick={openWorkspace}
        >
          前往工作区预检/应用
        </Button>
      </div>
    {/if}

    {#if view.phase === 'loading' && !view.snapshot}
      <div class="panel-empty" role="status">
        <Spinner size="sm" color="default" />
        <span>正在读取规则来源…</span>
      </div>
    {:else if !view.snapshot}
      <div class="panel-empty">
        <div class="empty-stack">
          <Route class="empty-icon h-8 w-8" />
          <span class="empty-title">暂无可展示的路由规则</span>
          <span class="empty-hint">
            {profileError ?? '请先在配置页面选择一份 Zero 配置后再管理路由规则。'}
          </span>
          <Button variant="outline" size="sm" disabled={busy} onclick={() => void loadCurrent()}>
            重新读取
          </Button>
        </div>
      </div>
    {:else if view.snapshot.readOnlyReason}
      <div class="panel-empty" role="status">
        <div class="empty-stack readonly-stack">
          <ShieldAlert class="empty-icon h-8 w-8" />
          <span class="empty-title">当前配置暂不支持在此编辑路由规则</span>
          <span class="empty-hint">{view.snapshot.readOnlyReason}</span>
          <div class="empty-actions">
            <Button variant="outline" size="sm" disabled={busy} onclick={refresh}>
              刷新来源
            </Button>
            <Button variant="outline" size="sm" disabled={busy} onclick={openWorkspace}>
              前往配置工作区
            </Button>
          </div>
        </div>
      </div>
    {:else if view.rows.length === 0}
      <div class="panel-empty">
        <div class="empty-stack">
          <Route class="empty-icon h-8 w-8" />
          <span class="empty-title">当前没有路由规则</span>
          <span class="empty-hint">
            {view.snapshot.hasLocalOverlay
              ? '当前为空规则覆盖；保存空列表与恢复来源规则为不同操作。'
              : '添加规则后将按列表顺序自上而下匹配，保存仅写入当前配置的客户端覆盖。'}
          </span>
          <div class="empty-actions">
            <Button size="sm" disabled={!writable} onclick={handleAddRule}>
              <Plus class="h-3.5 w-3.5" />
              <span>添加路由规则</span>
            </Button>
            {#if view.snapshot.hasLocalOverlay}
              <Button
                variant="outline"
                size="sm"
                disabled={!writable}
                onclick={() => void editor.preview('restore_source')}
              >
                预览恢复来源规则
              </Button>
            {/if}
          </div>
        </div>
      </div>
    {:else}
      <div class="split-body">
        <div class="rule-list-pane" role="list" aria-label="路由规则列表">
          {#if filteredEntries.length === 0}
            <div class="list-empty">
              <span>没有匹配“{searchQuery}”的规则</span>
              <Button variant="ghost" size="xs" onclick={() => (searchQuery = '')}>清除搜索</Button>
            </div>
          {:else}
            {#each filteredEntries as entry (entry.row.id)}
              {@const selected = selectedEntry?.row.id === entry.row.id}
              <div
                class="rule-item"
                class:selected
                class:disabled-item={!entry.row.enabled}
                role="listitem"
              >
                <button
                  type="button"
                  data-slot="surface-button"
                  class="rule-item-main"
                  aria-current={selected ? 'true' : undefined}
                  onclick={() => selectRow(entry.row.id)}
                >
                  <span class="rule-order">#{entry.index + 1}</span>
                  <Badge
                    variant="outline"
                    class={`cond-pill ${!entry.summary.valid ? 'pill-error' : ''}`}
                  >
                    {entry.summary.conditionLabel}
                  </Badge>
                  <span class="rule-preview" title={entry.summary.conditionPreview}>
                    {entry.summary.conditionPreview}
                  </span>
                  <ArrowRight class="rule-arrow h-3 w-3 shrink-0" aria-hidden="true" />
                  <Badge
                    variant="secondary"
                    class={`action-pill action-${entry.summary.actionKind}`}
                  >
                    {entry.summary.actionLabel}
                  </Badge>
                  {#if entry.summary.mode}
                    <Badge variant="outline" class="mode-pill">{entry.summary.mode}</Badge>
                  {/if}
                  {#if !entry.row.enabled}
                    <Badge variant="outline" class="off-pill">停用</Badge>
                  {/if}
                </button>
                <div class="rule-item-actions">
                  <Switch
                    size="sm"
                    checked={entry.row.enabled}
                    onCheckedChange={() => editor.toggle(entry.row.id)}
                    disabled={!writable}
                    aria-label={`${entry.row.enabled ? '停用' : '启用'}规则 ${entry.index + 1}`}
                  />
                  <Button
                    variant="ghost"
                    size="icon-xs"
                    disabled={!writable || !!searchQuery.trim() || entry.index === 0}
                    onclick={() => editor.move(entry.row.id, -1)}
                    aria-label={`上移规则 ${entry.index + 1}`}
                    title={searchQuery.trim() ? '清除搜索后可调整顺序' : '上移'}
                  >
                    <ArrowUp />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon-xs"
                    disabled={!writable || !!searchQuery.trim() || entry.index === view.rows.length - 1}
                    onclick={() => editor.move(entry.row.id, 1)}
                    aria-label={`下移规则 ${entry.index + 1}`}
                    title={searchQuery.trim() ? '清除搜索后可调整顺序' : '下移'}
                  >
                    <ArrowDown />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon-xs"
                    class="delete-button"
                    disabled={!writable}
                    onclick={() => handleRemoveRow(entry.row.id)}
                    aria-label={`删除规则 ${entry.index + 1}`}
                    title="删除"
                  >
                    <Trash2 />
                  </Button>
                </div>
              </div>
            {/each}
          {/if}
        </div>

        {#if selectedEntry}
          <aside class="rule-detail-pane" aria-label="规则详情编辑">
            <div class="detail-header">
              <div class="detail-title">
                <strong>规则 #{selectedEntry.index + 1}</strong>
                <Badge variant={selectedEntry.row.enabled ? 'secondary' : 'outline'}>
                  {selectedEntry.row.enabled ? '启用' : '停用'}
                </Badge>
              </div>
              <SegmentedControl.Root
                value={effectiveDetailMode}
                onValueChange={(value) => {
                  detailMode = value as 'visual' | 'json';
                }}
                aria-label="规则编辑方式"
              >
                <SegmentedControl.Item value="visual" disabled={!selectedEntry.summary.simple}>
                  可视化
                </SegmentedControl.Item>
                <SegmentedControl.Item value="json">原生 JSON</SegmentedControl.Item>
              </SegmentedControl.Root>
            </div>

            <div class="detail-body">
              {#if effectiveDetailMode === 'visual' && selectedEntry.summary.simple}
                {@const draft = selectedEntry.summary.simple}
                <div class="detail-form">
                  <div class="field-group">
                    <span class="field-label">匹配条件</span>
                    <FieldSelect
                      value={draft.conditionKind}
                      onValueChange={(value) =>
                        applySimplePatch({ conditionKind: value as SimpleConditionKind })}
                      disabled={!writable}
                      aria-label="匹配条件类型"
                      options={CONDITION_OPTIONS.map((item) => ({
                        value: item.value,
                        label: item.label,
                      }))}
                    />
                  </div>

                  {#if draft.conditionKind === 'rule_set'}
                    <div class="field-group">
                      <span class="field-label">规则集标签</span>
                      {#if availableRuleSets.length > 0 && availableRuleSets.includes(draft.ruleSetTag)}
                        <FieldSelect
                          value={draft.ruleSetTag}
                          onValueChange={(value) => applySimplePatch({ ruleSetTag: value })}
                          disabled={!writable}
                          aria-label="规则集标签"
                          options={availableRuleSets.map((tag) => ({ value: tag, label: tag }))}
                        />
                      {:else}
                        <Input
                          value={draft.ruleSetTag}
                          oninput={(event) =>
                            applySimplePatch({ ruleSetTag: event.currentTarget.value })}
                          placeholder="输入规则集标签"
                          disabled={!writable}
                          aria-label="规则集标签"
                        />
                      {/if}
                    </div>
                  {:else}
                    <div class="field-group">
                      <span class="field-label">匹配值</span>
                      <Input
                        value={draft.valuesText}
                        oninput={(event) =>
                          applySimplePatch({ valuesText: event.currentTarget.value })}
                        placeholder={conditionPlaceholder(draft.conditionKind)}
                        disabled={!writable}
                        aria-label="匹配值"
                      />
                      <span class="field-hint">多个值使用英文逗号分隔。</span>
                    </div>
                  {/if}

                  <div class="field-row">
                    <div class="field-group">
                      <span class="field-label">路由目标</span>
                      <FieldSelect
                        value={selectedTargetValue(draft)}
                        onValueChange={setTargetFromValue}
                        disabled={!writable}
                        aria-label="路由目标"
                        options={targetOptions}
                      />
                    </div>
                    <div class="field-group mode-group">
                      <span class="field-label">转发模式</span>
                      <FieldSelect
                        value={draft.mode}
                        onValueChange={(value) =>
                          applySimplePatch({ mode: value as RouteModeKind })}
                        disabled={!writable}
                        aria-label="转发模式"
                        options={MODE_OPTIONS}
                      />
                    </div>
                  </div>
                </div>
              {:else}
                <div class="json-block">
                  {#if !selectedEntry.summary.simple}
                    <span class="field-hint">
                      复合条件或包含高级字段的规则请直接编辑原生 JSON，保存时不会改写未触碰字段。
                    </span>
                  {/if}
                  <Textarea
                    class="json-textarea font-mono"
                    aria-label={`规则 ${selectedEntry.index + 1} 原生 JSON`}
                    value={selectedEntry.row.ruleJson}
                    disabled={!writable}
                    oninput={(event) =>
                      editor.update(selectedEntry.row.id, event.currentTarget.value)}
                  />
                </div>
              {/if}

              {#if view.snapshot.targets.length > 0}
                <div class="reference-block">
                  <span class="reference-label">当前配置可用目标</span>
                  <div class="chip-list">
                    {#each view.snapshot.targets as target}
                      {@const value =
                        target.kind === 'route' ? `route:${target.tag ?? ''}` : target.kind}
                      <Button
                        variant="outline"
                        size="xs"
                        disabled={!writable || !selectedEntry.summary.simple}
                        title={
                          selectedEntry.summary.simple
                            ? `将当前规则目标设为 ${target.label}`
                            : target.label
                        }
                        onclick={() => setTargetFromValue(value)}
                      >
                        {target.label}
                      </Button>
                    {/each}
                  </div>
                </div>
              {/if}

              {#if availableRuleSets.length > 0}
                <div class="reference-block">
                  <span class="reference-label">来源已声明规则集</span>
                  <div class="chip-list">
                    {#each availableRuleSets as tag}
                      <Button
                        variant="outline"
                        size="xs"
                        disabled={!writable || !selectedEntry.summary.simple}
                        title={
                          selectedEntry.summary.simple
                            ? `将当前规则切换为匹配规则集 ${tag}`
                            : tag
                        }
                        onclick={() =>
                          applySimplePatch({ conditionKind: 'rule_set', ruleSetTag: tag })}
                      >
                        {tag}
                      </Button>
                    {/each}
                  </div>
                </div>
              {/if}
            </div>
          </aside>
        {/if}
      </div>
    {/if}
  </section>
{/if}

<Dialog.Root
  open={view.phase === 'confirming'}
  onOpenChange={(open) => {
    if (!open) editor.cancelPreview();
  }}
>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>
        {view.plan?.mode === 'restore_source'
          ? '恢复来源规则覆盖？'
          : '保存本次完整路由规则覆盖？'}
      </Dialog.Title>
      <Dialog.Description>
        {view.plan?.mode === 'restore_source'
          ? '仅删除此配置的路由规则客户端覆盖，不删除来源；不会操作运行内核。'
          : `固定 ${view.plan?.rows.length ?? 0} 条规则及其顺序与启停状态；仅保存本地，仍需工作区预检和应用。`}
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      <p class="preview-expiry">
        预览有效至 {view.plan ? localTime(view.plan.expiresAtUnixMs) : '—'}
      </p>
      <ol class="preview-list">
        {#each view.plan?.rows ?? [] as row, index}
          <li class="preview-row">
            <div class="preview-row-head">
              <strong>规则 {index + 1}</strong>
              <Badge variant={row.enabled ? 'secondary' : 'outline'}>
                {row.enabled ? '启用' : '停用'}
              </Badge>
            </div>
            <pre>{row.ruleJson}</pre>
          </li>
        {/each}
      </ol>
    </Dialog.Body>
    <Dialog.Footer>
      <Button variant="outline" onclick={() => editor.cancelPreview()}>继续编辑</Button>
      <Button onclick={() => void editor.save()}>确认仅保存本地</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={sourceConfirm}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>从当前来源重建规则草稿？</Dialog.Title>
      <Dialog.Description>
        明确放弃当前未保存草稿，并读取当前来源规则。已有客户端覆盖不会立即改变；须重新预览和保存。旧操作结果未确认时不能重建。
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Footer>
      <Button variant="outline" onclick={() => (sourceConfirm = false)}>继续编辑</Button>
      <Button
        disabled={busy || view.phase === 'unknown'}
        onclick={() => {
          sourceConfirm = false;
          void loadCurrent(true);
        }}
      >
        确认重建草稿
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={leaveOpen}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>
        {busy
          ? '路由规则操作正在处理'
          : view.phase === 'unknown'
            ? '离开结果未确认的规则编辑器？'
            : '放弃未保存的路由规则？'}
      </Dialog.Title>
      <Dialog.Description>
        {busy
          ? '原操作尚在等待结果；不会取消、重放或在结果返回后自动离开。'
          : view.phase === 'unknown'
            ? '原保存结果仍未确认；原操作与草稿将保留，离开不会撤回或重放。'
            : '继续编辑保留草稿；放弃仅丢弃未保存的本地编辑。'}
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Footer>
      <Button
        variant="outline"
        onclick={() => {
          leaveOpen = false;
          pendingLeave = null;
        }}
      >
        继续编辑
      </Button>
      {#if !busy}
        <Button variant="destructive" onclick={discardAndLeave}>
          {view.phase === 'unknown' ? '保留原操作并离开' : '放弃修改并离开'}
        </Button>
      {/if}
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  /* Desktop layout aligned with RulesTab / ProfilesTab / ConnectionsTab */
  .route-workspace.desktop {
    flex: 1;
    min-height: 0;
    min-width: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .panel-header {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 12px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .header-meta {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .profile-name {
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .summary-counts {
    font-size: 12px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .toolbar-search {
    position: relative;
    flex: 1;
    min-width: 160px;
    max-width: 280px;
  }

  .search-icon {
    position: absolute;
    left: 10px;
    top: 50%;
    transform: translateY(-50%);
    color: var(--muted-foreground);
    pointer-events: none;
    display: inline-flex;
  }

  .header-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    margin-left: auto;
  }

  .notice-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 14px;
    border-bottom: 1px solid var(--border);
    font-size: 12px;
    line-height: 1.45;
    flex-shrink: 0;
  }

  .notice-copy {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }

  .notice-bar.error {
    background: color-mix(in srgb, var(--destructive) 8%, transparent);
    border-bottom-color: color-mix(in srgb, var(--destructive) 18%, var(--border));
    color: var(--destructive);
  }

  .notice-bar.warning {
    background: color-mix(in srgb, var(--warning) 10%, transparent);
    border-bottom-color: color-mix(in srgb, var(--warning) 22%, var(--border));
    color: var(--warning);
  }

  .notice-bar.info {
    background: var(--accent);
    color: var(--accent-foreground);
  }

  .notice-bar.success {
    background: color-mix(in srgb, var(--success) 10%, transparent);
    border-bottom-color: color-mix(in srgb, var(--success) 22%, var(--border));
    color: var(--success);
  }

  .panel-empty {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 24px;
    color: var(--muted-foreground);
    font-size: 12px;
  }

  .empty-stack {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    text-align: center;
    max-width: 440px;
  }

  :global(.empty-icon) {
    opacity: 0.32;
  }

  .empty-title {
    color: var(--foreground);
    font-size: 14px;
    font-weight: 600;
  }

  .empty-hint {
    font-size: 12px;
    line-height: 1.5;
    color: var(--muted-foreground);
  }

  .empty-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
    margin-top: 4px;
  }

  .split-body {
    flex: 1;
    min-height: 0;
    min-width: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(300px, 390px);
  }

  .rule-list-pane {
    min-height: 0;
    min-width: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
  }

  .list-empty {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 32px 16px;
    color: var(--muted-foreground);
    font-size: 12px;
  }

  .rule-item {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 12px;
    border-bottom: 1px solid var(--border);
    transition: background 120ms ease;
  }

  .rule-item:hover {
    background: color-mix(in srgb, var(--foreground) 3%, var(--card));
  }

  .rule-item.selected {
    background: var(--accent);
    box-shadow: inset 2px 0 0 var(--ring);
  }

  .rule-item.disabled-item .rule-item-main {
    opacity: 0.58;
  }

  .rule-item-main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 2px 0;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
    border-radius: 5px;
  }

  .rule-order {
    width: 28px;
    flex-shrink: 0;
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    color: var(--muted-foreground);
  }

  .rule-preview {
    flex: 1;
    min-width: 0;
    font-size: 12.5px;
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  :global(.rule-arrow) {
    color: var(--muted-foreground);
  }

  :global(.cond-pill) {
    flex-shrink: 0;
  }

  :global(.pill-error) {
    color: var(--destructive);
    border-color: color-mix(in srgb, var(--destructive) 30%, transparent);
  }

  :global(.action-pill) {
    flex-shrink: 0;
    max-width: 140px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  :global(.action-direct) {
    background: color-mix(in srgb, var(--success) 12%, var(--card));
    color: var(--success);
  }

  :global(.action-reject) {
    background: color-mix(in srgb, var(--destructive) 12%, var(--card));
    color: var(--destructive);
  }

  :global(.action-route) {
    background: var(--accent);
    color: var(--accent-foreground);
  }

  :global(.mode-pill),
  :global(.off-pill) {
    flex-shrink: 0;
  }

  :global(.badge-warn) {
    color: var(--warning);
    border-color: color-mix(in srgb, var(--warning) 35%, transparent);
  }

  .rule-item-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }

  :global(.delete-button:hover) {
    color: var(--destructive);
    background: color-mix(in srgb, var(--destructive) 10%, transparent);
  }

  .rule-detail-pane {
    min-height: 0;
    min-width: 0;
    border-left: 1px solid var(--border);
    background: var(--surface);
    display: flex;
    flex-direction: column;
  }

  .detail-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    background: var(--card);
    flex-shrink: 0;
  }

  .detail-title {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--foreground);
  }

  .detail-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .detail-form,
  .json-block {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .field-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 110px;
    gap: 8px;
  }

  .field-group {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .field-label,
  .reference-label {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--foreground);
  }

  .field-hint {
    font-size: 11px;
    line-height: 1.45;
    color: var(--muted-foreground);
  }

  :global(.json-textarea) {
    min-height: 180px;
    font-size: 12px;
    line-height: 1.5;
    resize: vertical;
  }

  .reference-block {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-top: 10px;
    border-top: 1px solid var(--border);
  }

  .chip-list {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }

  .preview-expiry {
    font-size: 12px;
    color: var(--muted-foreground);
    margin-bottom: 8px;
  }

  .preview-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .preview-row {
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
  }

  .preview-row-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    margin-bottom: 6px;
  }

  pre {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-family: var(--font-mono);
    font-size: 11.5px;
    line-height: 1.45;
    max-height: 180px;
    overflow: auto;
  }

  :global(.spin) {
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  @media (max-width: 820px) {
    .split-body {
      grid-template-columns: 1fr;
      grid-template-rows: minmax(180px, 1fr) minmax(220px, auto);
    }

    .rule-detail-pane {
      border-left: 0;
      border-top: 1px solid var(--border);
    }
  }

  /* Mobile layout: preserves 44px touch targets and 320px compact contract */
  .route-workspace.mobile {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    padding: 12px;
    overflow: auto;
    height: 100%;
  }

  .route-workspace.mobile header,
  .route-workspace.mobile .route-actions,
  .route-workspace.mobile .row-header,
  .route-workspace.mobile .row-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    align-items: center;
  }

  .route-workspace.mobile header {
    justify-content: space-between;
  }

  .route-workspace.mobile h2 {
    font-size: 18px;
    font-weight: 600;
  }

  .route-workspace.mobile p {
    font-size: 13px;
    line-height: 1.6;
    overflow-wrap: anywhere;
  }

  .route-workspace.mobile .route-list {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }

  .route-workspace.mobile .route-list > li {
    padding: 12px;
    border: 1px solid var(--border);
    border-radius: 12px;
    min-width: 0;
  }

  .route-workspace.mobile .row-header {
    margin-bottom: 8px;
  }

  .route-workspace.mobile .row-actions {
    width: 100%;
  }

  .route-workspace.mobile :global(button) {
    min-height: 44px;
  }

  .route-workspace.mobile :global(textarea) {
    min-height: 156px;
    font-size: 16px;
  }

  .route-workspace.mobile details {
    font-size: 13px;
  }

  .route-workspace.mobile summary {
    padding: 12px 0;
    min-height: 44px;
    cursor: pointer;
  }
</style>
