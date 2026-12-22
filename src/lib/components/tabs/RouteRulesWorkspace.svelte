<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import {
    AlertTriangle,
    ArrowDown,
    ArrowRight,
    ArrowUp,
    CheckCircle2,
    ChevronDown,
    Info,
    Pencil,
    Plus,
    RefreshCw,
    RotateCcw,
    Route,
    Save,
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
  import type { RouteRow, RouteRuleLayer } from '$lib/features/route-editor/types';
  import {
    CONDITION_OPTIONS,
    MODE_OPTIONS,
    formatSimpleRuleJson,
    isBooleanConditionKind,
    summarizeRuleJson,
    validateSimpleRuleDraft,
    type RouteModeKind,
    type SimpleConditionKind,
    type SimpleRuleDraft,
  } from '$lib/features/route-editor/summary';
  import { getAppConfig } from '$lib/services/core';
  import { inspectEndpointPolicies } from '$lib/features/endpoints/client';
  import type { EndpointPoliciesInspection } from '$lib/features/endpoints/library';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { store } from '$lib/services/store.svelte';
  import type { UserRoutePlacement, UserRouteRuleStatus } from '$lib/types/domain';

  let { active = true, profileId }: { active?: boolean; profileId?: string } = $props();

  const navigation = untrack(() => optionalMobileNavigation());
  const route = untrack(() => optionalMobileRoute());
  const mobile = Boolean(navigation || route);

  interface LayeredRuleEntry {
    layer: RouteRuleLayer;
    row: RouteRow;
    index: number;
    tierTotal: number;
    summary: ReturnType<typeof summarizeRuleJson>;
    status?: UserRouteRuleStatus;
  }

  let view = $state(editor.view);
  let policyInspection = $state<EndpointPoliciesInspection | null>(null);
  let profileError = $state<string | null>(null);
  let leaveOpen = $state(false);
  let pendingLeave = $state<(() => void) | null>(null);
  let searchQuery = $state('');
  let selectedRowId = $state<string | null>(null);
  let detailMode = $state<'visual' | 'json'>('visual');
  let derivedRoutesExpanded = $state(false);

  // Dynamic narrow-window support (below ~760px container width, edit rule in Dialog)
  let workspaceEl = $state<HTMLElement | null>(null);
  let narrowDesktop = $state(false);
  let narrowEditOpen = $state(false);

  // Focused Add Rule dialog state
  let addDialogOpen = $state(false);
  let addLayer = $state<RouteRuleLayer>('profile');
  let addInsertPosition = $state<'top' | 'above' | 'bottom'>('top');
  let addDraft = $state<SimpleRuleDraft>({
    conditionKind: 'domain',
    valuesText: '',
    ruleSetTag: '',
    actionKind: 'direct',
    outbound: '',
    mode: 'auto',
  });
  let addError = $state<string | null>(null);

  let alive = true;
  let loadVersion = 0;

  const busy = $derived(view.phase === 'loading' || view.phase === 'saving');
  const hasConflict = $derived(view.conflict);
  const profileWritable = $derived(
    !!view.snapshot && !view.snapshot.readOnlyReason && !hasConflict && !busy,
  );
  const userWritable = $derived(
    !profileId && !!view.userSnapshot && !hasConflict && !busy,
  );
  const anyWritable = $derived(profileWritable || userWritable);
  const showUserLayers = $derived(!profileId && !!view.userSnapshot);

  const effectiveTargets = $derived(
    view.snapshot?.targets ?? view.userSnapshot?.targets ?? [],
  );
  const targetConflicts = $derived(
    view.snapshot?.targetConflicts ?? view.userSnapshot?.targetConflicts ?? [],
  );
  const availableRuleSets = $derived.by(() =>
    Array.from(
      new Set([
        ...(view.userSnapshot?.availableRuleSets ?? []),
        ...(view.snapshot?.availableRuleSets ?? []),
      ]),
    ),
  );

  const userBeforeEntries = $derived.by<LayeredRuleEntry[]>(() => {
    const items = view.userRows.filter((r) => r.placement === 'before_profile');
    return items.map((row, index) => ({
      layer: 'user_before' as const,
      row,
      index,
      tierTotal: items.length,
      summary: summarizeRuleJson(row.ruleJson),
      status: view.userSnapshot?.statuses?.[row.id],
    }));
  });

  const profileEntries = $derived.by<LayeredRuleEntry[]>(() => {
    if (!view.snapshot || view.snapshot.readOnlyReason) return [];
    return view.rows.map((row, index) => ({
      layer: 'profile' as const,
      row,
      index,
      tierTotal: view.rows.length,
      summary: summarizeRuleJson(row.ruleJson),
    }));
  });

  const userAfterEntries = $derived.by<LayeredRuleEntry[]>(() => {
    const items = view.userRows.filter((r) => r.placement === 'after_profile');
    return items.map((row, index) => ({
      layer: 'user_after' as const,
      row,
      index,
      tierTotal: items.length,
      summary: summarizeRuleJson(row.ruleJson),
      status: view.userSnapshot?.statuses?.[row.id],
    }));
  });

  const allEntries = $derived<LayeredRuleEntry[]>([
    ...(showUserLayers ? userBeforeEntries : []),
    ...profileEntries,
    ...(showUserLayers ? userAfterEntries : []),
  ]);

  function matchesSearch(entry: LayeredRuleEntry, query: string): boolean {
    if (!query) return true;
    return entry.summary.searchText.includes(query) || String(entry.index + 1) === query;
  }

  const normalizedQuery = $derived(searchQuery.trim().toLowerCase());
  const filteredUserBeforeEntries = $derived(
    userBeforeEntries.filter((entry) => matchesSearch(entry, normalizedQuery)),
  );
  const filteredProfileEntries = $derived(
    profileEntries.filter((entry) => matchesSearch(entry, normalizedQuery)),
  );
  const filteredUserAfterEntries = $derived(
    userAfterEntries.filter((entry) => matchesSearch(entry, normalizedQuery)),
  );
  const totalFilteredCount = $derived(
    (showUserLayers ? filteredUserBeforeEntries.length + filteredUserAfterEntries.length : 0) +
      filteredProfileEntries.length,
  );
  const totalRuleCount = $derived(
    (showUserLayers ? view.userRows.length : 0) +
      (view.snapshot && !view.snapshot.readOnlyReason ? view.rows.length : 0),
  );

  const selectedEntry = $derived.by<LayeredRuleEntry | null>(() => {
    if (allEntries.length === 0) return null;
    if (selectedRowId) {
      const exact = allEntries.find((entry) => entry.row.id === selectedRowId);
      if (exact) return exact;
    }
    return (
      filteredUserBeforeEntries[0] ??
      filteredProfileEntries[0] ??
      filteredUserAfterEntries[0] ??
      allEntries[0]
    );
  });

  const selectedWritable = $derived.by(() => {
    if (!selectedEntry) return false;
    return selectedEntry.layer === 'profile' ? profileWritable : userWritable;
  });

  const effectiveDetailMode = $derived<'visual' | 'json'>(
    selectedEntry?.summary.simple ? detailMode : 'json',
  );

  const targetsByTag = $derived.by(() => {
    const map = new Map<string, (typeof effectiveTargets)[number]>();
    for (const target of effectiveTargets) {
      if (target.kind === 'route' && target.tag) {
        map.set(target.tag, target);
      }
    }
    return map;
  });

  const selectableTargetOptions = $derived.by(() => {
    const seen = new Set<string>();
    const options: { value: string; label: string }[] = [];
    for (const target of effectiveTargets) {
      if (!target.outboundUsable) continue;
      const value = target.kind === 'route' ? `route:${target.tag ?? ''}` : target.kind;
      if (seen.has(value)) continue;
      seen.add(value);
      options.push({ value, label: target.label });
    }
    if (options.length === 0) {
      options.push(
        { value: 'direct', label: '直连 (direct)' },
        { value: 'reject', label: '拒绝 (reject)' },
      );
    }
    return options;
  });

  function targetOptionsFor(currentValue?: string): { value: string; label: string }[] {
    if (!currentValue || selectableTargetOptions.some((opt) => opt.value === currentValue)) {
      return selectableTargetOptions;
    }
    if (currentValue.startsWith('route:')) {
      const tag = currentValue.slice('route:'.length);
      const known = targetsByTag.get(tag);
      const label = known ? known.label : `${tag}（未在当前配置中找到）`;
      return [...selectableTargetOptions, { value: currentValue, label }];
    }
    return selectableTargetOptions;
  }

  function targetNoticeFor(outbound: string): string | null {
    const tag = outbound.trim();
    if (!tag) return null;
    const known = targetsByTag.get(tag);
    if (!known) return `目标「${tag}」未在当前配置的可用出口清单中找到；保存前请确认是否已改名或移除。`;
    return known.reason;
  }

  function finalActionValue(action: Record<string, unknown>): string {
    if (action.type === 'direct') return 'direct';
    if (action.type === 'reject') return 'reject';
    if (action.type === 'route' && typeof action.outbound === 'string' && action.outbound.trim()) {
      return `route:${action.outbound.trim()}`;
    }
    return 'direct';
  }

  function finalActionLabel(action: Record<string, unknown>): string {
    const val = finalActionValue(action);
    const opt = targetOptionsFor(val).find((item) => item.value === val);
    return opt?.label ?? val;
  }

  function setFinalActionValue(value: string) {
    if (value === 'direct') editor.setFinalAction({ type: 'direct' });
    else if (value === 'reject') editor.setFinalAction({ type: 'reject' });
    else if (value.startsWith('route:')) {
      const outbound = value.slice('route:'.length).trim();
      if (outbound) editor.setFinalAction({ type: 'route', outbound });
    }
  }

  const derivedEndpointRoutes = $derived.by(() => {
    const routes = policyInspection?.derivedRoutes ?? [];
    if (!normalizedQuery) return routes;
    return routes.filter(
      (item) =>
        item.endpointTag.toLowerCase().includes(normalizedQuery) ||
        item.cidrs.some((cidr) => cidr.toLowerCase().includes(normalizedQuery)) ||
        item.outbound.toLowerCase().includes(normalizedQuery),
    );
  });

  const routePolicyConflicts = $derived(
    (policyInspection?.conflicts ?? []).filter((c) => c.scope === 'route' || c.scope === 'policy'),
  );

  async function loadCurrent() {
    const version = ++loadVersion;
    profileError = null;
    try {
      const appConfig = await getAppConfig();
      if (!alive || version !== loadVersion) return;
      const id = profileId ?? appConfig.activeProxyConfigId;
      if (!id) {
        policyInspection = null;
        if (!profileId) {
          const ok = await editor.loadUserOnly();
          if (!ok && alive && version === loadVersion) {
            profileError = '当前没有选中的配置，请先添加或选择配置。';
          }
        } else {
          profileError = '当前没有选中的配置，请先添加或选择配置。';
        }
        return;
      }
      const [_, inspection] = await Promise.all([
        editor.load(id, !profileId),
        inspectEndpointPolicies(id).catch(() => null),
      ]);
      if (alive && version === loadVersion) {
        policyInspection = inspection;
      }
    } catch {
      if (alive && version === loadVersion) {
        profileError = '读取当前配置失败，请重试；已有草稿保留。';
      }
    }
  }

  $effect(() => {
    const el = workspaceEl;
    const isActive = active;
    if (!el || mobile || typeof ResizeObserver === 'undefined') {
      narrowDesktop = false;
      return;
    }
    const update = (width: number) => {
      if (width <= 0) return;
      const nextNarrow = width < 760;
      narrowDesktop = nextNarrow;
      if (!nextNarrow) narrowEditOpen = false;
    };
    if (isActive) {
      update(el.clientWidth);
    }
    const observer = new ResizeObserver((entries) => {
      const width = entries[0]?.contentRect.width ?? el.clientWidth;
      update(width);
    });
    observer.observe(el);
    return () => observer.disconnect();
  });

  onMount(() => {
    alive = true;
    const off = editor.subscribe((value) => {
      view = value;
    });
    void loadCurrent();
    const offSource = proxyConfigSignal.onActiveChanged(({ origin }) => {
      if (origin === editor) return;
      if (!view.dirty && !busy) {
        void loadCurrent();
      } else {
        editor.sourceChanged();
      }
    });
    return () => {
      alive = false;
      ++loadVersion;
      off();
      offSource();
    };
  });

  export function requestLeave(next: () => void) {
    if (busy || view.dirty) {
      pendingLeave = busy ? null : next;
      leaveOpen = true;
      return;
    }
    next();
  }

  export function openAddForLayer(layer: RouteRuleLayer, prefillRuleSetTag?: string) {
    openAddDialog(layer, prefillRuleSetTag);
  }

  function discardAndLeave() {
    if (busy) return;
    const next = pendingLeave;
    pendingLeave = null;
    leaveOpen = false;
    editor.resetDraft();
    next?.();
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

  let detailValuesRaw = $state('');
  let detailValuesSyncKey = '';
  $effect(() => {
    const syncKey = `${selectedEntry?.row.id ?? ''}:${selectedEntry?.summary.simple?.conditionKind ?? ''}`;
    if (syncKey !== detailValuesSyncKey) {
      detailValuesSyncKey = syncKey;
      detailValuesRaw = selectedEntry?.summary.simple?.valuesText ?? '';
    }
  });

  function openAddDialog(
    preferredLayer?: RouteRuleLayer,
    prefillRuleSetTag?: string,
    prefill?: { conditionKind: SimpleConditionKind; valuesText: string },
  ) {
    if (!anyWritable) return;
    const resolvedLayer: RouteRuleLayer =
      preferredLayer && (preferredLayer === 'profile' ? profileWritable : userWritable)
        ? preferredLayer
        : profileWritable
          ? 'profile'
          : 'user_before';

    const defaultRoute = effectiveTargets.find((t) => t.kind === 'route' && t.outboundUsable && t.tag);
    addLayer = resolvedLayer;
    addInsertPosition =
      resolvedLayer === 'profile'
        ? view.rows.length > 0
          ? 'top'
          : 'bottom'
        : 'top';
    addDraft = {
      conditionKind: prefill?.conditionKind ?? (prefillRuleSetTag ? 'rule_set' : 'domain'),
      valuesText: prefill?.valuesText ?? '',
      ruleSetTag: prefillRuleSetTag || (availableRuleSets[0] ?? ''),
      boolValue: true,
      actionKind: defaultRoute ? 'route' : 'direct',
      outbound: defaultRoute?.tag ?? '',
      mode: 'auto',
    };
    addError = null;
    addDialogOpen = true;
  }

  $effect(() => {
    const prefill = store.pendingRouteRulePrefill;
    if (!active || !prefill || !anyWritable) return;
    const validKind = CONDITION_OPTIONS.find((opt) => opt.value === prefill.conditionKind)?.value;
    if (!validKind) {
      store.pendingRouteRulePrefill = null;
      return;
    }
    store.pendingRouteRulePrefill = null;
    openAddDialog(undefined, undefined, {
      conditionKind: validKind,
      valuesText: prefill.valuesText,
    });
  });

  function updateAddDraft(patch: Partial<SimpleRuleDraft>) {
    const next = { ...addDraft, ...patch };
    if (next.conditionKind === 'rule_set' && !next.ruleSetTag && availableRuleSets.length > 0) {
      next.ruleSetTag = availableRuleSets[0];
    }
    if (next.actionKind === 'route' && !next.outbound) {
      const firstRoute = effectiveTargets.find((t) => t.kind === 'route' && t.outboundUsable && t.tag);
      next.outbound = firstRoute?.tag ?? 'direct';
    }
    addDraft = next;
    addError = null;
  }

  function setAddTargetValue(value: string) {
    if (value === 'direct') updateAddDraft({ actionKind: 'direct', outbound: '' });
    else if (value === 'reject') updateAddDraft({ actionKind: 'reject', outbound: '' });
    else if (value.startsWith('route:')) {
      updateAddDraft({ actionKind: 'route', outbound: value.slice('route:'.length) });
    }
  }

  async function confirmAddRule() {
    if (addLayer === 'profile' ? !profileWritable : !userWritable) return;
    const condError = validateSimpleRuleDraft(addDraft);
    if (condError) {
      addError = condError;
      return;
    }
    if (addDraft.actionKind === 'route' && !addDraft.outbound.trim()) {
      addError = '请选择路由目标。';
      return;
    }

    const ruleJson = formatSimpleRuleJson(addDraft);
    let id: string | null = null;
    if (addLayer === 'profile') {
      let insertAt: number | undefined;
      if (addInsertPosition === 'top') insertAt = 0;
      else if (addInsertPosition === 'above' && selectedEntry?.layer === 'profile') {
        insertAt = selectedEntry.index;
      }
      id = editor.add(ruleJson, insertAt);
    } else {
      const placement: UserRoutePlacement =
        addLayer === 'user_after' ? 'after_profile' : 'before_profile';
      const pos = addInsertPosition === 'bottom' ? 'bottom' : 'top';
      id = editor.addUserRule(ruleJson, placement, pos);
    }
    if (!id) return;

    addDialogOpen = false;
    searchQuery = '';
    selectedRowId = id;
    detailMode = 'visual';
    await tick();
    const rowEl = workspaceEl?.querySelector(`[data-rule-row-id="${id}"]`);
    rowEl?.scrollIntoView({ block: 'nearest' });
  }

  function toggleEntry(entry: LayeredRuleEntry) {
    if (entry.layer === 'profile') editor.toggle(entry.row.id);
    else editor.toggleUserRule(entry.row.id);
  }

  function updateEntryJson(entry: LayeredRuleEntry, ruleJson: string) {
    if (entry.layer === 'profile') editor.update(entry.row.id, ruleJson);
    else editor.updateUserRule(entry.row.id, ruleJson);
  }

  function moveEntry(entry: LayeredRuleEntry, offset: -1 | 1) {
    if (entry.layer === 'profile') editor.move(entry.row.id, offset);
    else editor.moveUserRule(entry.row.id, offset);
  }

  function handleRemoveEntry(entry: LayeredRuleEntry) {
    const idx = allEntries.findIndex((item) => item.row.id === entry.row.id);
    if (entry.layer === 'profile') editor.remove(entry.row.id);
    else editor.removeUserRule(entry.row.id);
    if (selectedRowId === entry.row.id) {
      const remaining = allEntries.filter((item) => item.row.id !== entry.row.id);
      const next = remaining[Math.min(idx, remaining.length - 1)];
      selectedRowId = next?.row.id ?? null;
      if (!next) narrowEditOpen = false;
    }
  }

  function selectRow(id: string, openEditorOnNarrow = true) {
    selectedRowId = id;
    const entry = allEntries.find((item) => item.row.id === id);
    if (entry && !entry.summary.simple) {
      detailMode = 'json';
    }
    if (narrowDesktop && openEditorOnNarrow) {
      narrowEditOpen = true;
    }
  }

  function applySimplePatch(patch: Partial<SimpleRuleDraft>) {
    const current = selectedEntry;
    if (!current || !current.summary.simple || !selectedWritable) return;
    const next: SimpleRuleDraft = { ...current.summary.simple, ...patch };
    if (next.conditionKind === 'rule_set' && !next.ruleSetTag && availableRuleSets.length > 0) {
      next.ruleSetTag = availableRuleSets[0];
    }
    if (next.actionKind === 'route' && !next.outbound) {
      const firstRoute = effectiveTargets.find((t) => t.kind === 'route' && t.outboundUsable && t.tag);
      next.outbound = firstRoute?.tag ?? 'direct';
    }
    updateEntryJson(current, formatSimpleRuleJson(next));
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

  function layerBadgeLabel(layer: RouteRuleLayer): string {
    if (layer === 'user_before') return '客户端优先';
    if (layer === 'user_after') return '客户端兜底';
    return '配置规则';
  }

  function rowOrderText(entry: LayeredRuleEntry): string {
    if (entry.layer === 'user_before') return `优#${entry.index + 1}`;
    if (entry.layer === 'user_after') return `底#${entry.index + 1}`;
    return `#${entry.index + 1}`;
  }
</script>

<MobileSettingsDraftGuard
  dirty={active && view.dirty}
  busy={active && busy}
  label="路由规则"
  onDiscard={() => editor.resetDraft()}
/>

{#snippet ruleRowItem(entry: LayeredRuleEntry)}
  {@const selected = selectedEntry?.row.id === entry.row.id}
  {@const rowWritable = entry.layer === 'profile' ? profileWritable : userWritable}
  {@const skippedInProfile = Boolean(entry.layer !== 'profile' && entry.row.enabled && entry.status && !entry.status.active)}
  <div
    class="rule-item"
    class:selected
    class:client-item={entry.layer !== 'profile'}
    class:disabled-item={!entry.row.enabled}
    data-rule-row-id={entry.row.id}
    data-rule-layer={entry.layer}
    role="listitem"
  >
    <button
      type="button"
      data-slot="surface-button"
      class="rule-item-main"
      aria-current={selected ? 'true' : undefined}
      onclick={() => selectRow(entry.row.id)}
    >
      <span class="rule-order" class:client-order={entry.layer !== 'profile'}>
        {rowOrderText(entry)}
      </span>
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
      {#if skippedInProfile}
        <Badge variant="outline" class="badge-warn" title={entry.status?.inactiveReason ?? undefined}>
          已跳过
        </Badge>
      {/if}
      {#if entry.summary.mode}
        <Badge variant="outline" class="mode-pill">{entry.summary.mode}</Badge>
      {/if}
    </button>
    <div class="rule-item-actions">
      <Switch
        size="sm"
        checked={entry.row.enabled}
        onCheckedChange={() => toggleEntry(entry)}
        disabled={!rowWritable}
        aria-label={`${entry.row.enabled ? '停用' : '启用'}规则 ${entry.index + 1}`}
      />
      {#if narrowDesktop}
        <Button
          variant="ghost"
          size="icon-xs"
          onclick={() => selectRow(entry.row.id, true)}
          aria-label={`编辑规则 ${entry.index + 1}`}
          title="编辑规则"
        >
          <Pencil />
        </Button>
      {/if}
    </div>
  </div>
{/snippet}

{#snippet ruleEditorForm()}
  {#if selectedEntry}
    <div class="detail-header">
      <div class="detail-title-row">
        <div class="detail-title">
          <Badge
            variant={selectedEntry.layer === 'profile' ? 'outline' : 'secondary'}
            class={selectedEntry.layer !== 'profile' ? 'layer-chip-client' : ''}
          >
            {layerBadgeLabel(selectedEntry.layer)}
          </Badge>
          <strong>规则 #{selectedEntry.index + 1}</strong>
        </div>
        <Switch
          size="sm"
          checked={selectedEntry.row.enabled}
          onCheckedChange={() => toggleEntry(selectedEntry)}
          disabled={!selectedWritable}
          aria-label={`${selectedEntry.row.enabled ? '停用' : '启用'}当前规则`}
        />
      </div>
      <SegmentedControl.Root
        value={effectiveDetailMode}
        onValueChange={(value) => {
          detailMode = value as 'visual' | 'json';
        }}
        class="detail-mode-segment"
        aria-label="规则编辑方式"
      >
        <SegmentedControl.Item value="visual" disabled={!selectedEntry.summary.simple}>
          可视化
        </SegmentedControl.Item>
        <SegmentedControl.Item value="json">原生 JSON</SegmentedControl.Item>
      </SegmentedControl.Root>
    </div>

    <div class="detail-body">
      {#if selectedEntry.layer !== 'profile'}
        <div class="field-group">
          <span class="field-label">生效层级（客户端规则 · 跨配置保留）</span>
          <SegmentedControl.Root
            value={selectedEntry.layer === 'user_after' ? 'after_profile' : 'before_profile'}
            onValueChange={(value) => {
              editor.setUserRulePlacement(
                selectedEntry.row.id,
                value as UserRoutePlacement,
              );
            }}
            class="placement-segment"
            aria-label="客户端规则生效层级"
          >
            <SegmentedControl.Item value="before_profile" disabled={!selectedWritable}>
              客户端优先（高于配置）
            </SegmentedControl.Item>
            <SegmentedControl.Item value="after_profile" disabled={!selectedWritable}>
              客户端兜底（配置之后）
            </SegmentedControl.Item>
          </SegmentedControl.Root>
        </div>
      {/if}

      {#if effectiveDetailMode === 'visual' && selectedEntry.summary.simple}
        {@const draft = selectedEntry.summary.simple}
        <div class="detail-form">
          <div class="field-group">
            <label class="field-label" for="route-detail-cond">匹配条件</label>
            <FieldSelect
              id="route-detail-cond"
              value={draft.conditionKind}
              onValueChange={(value) =>
                applySimplePatch({ conditionKind: value as SimpleConditionKind })}
              disabled={!selectedWritable}
              aria-label="匹配条件类型"
              options={CONDITION_OPTIONS.map((item) => ({
                value: item.value,
                label: item.label,
              }))}
            />
          </div>

          {#if draft.conditionKind === 'rule_set'}
            <div class="field-group">
              <label class="field-label" for="route-detail-ruleset">规则集标签</label>
              {#if availableRuleSets.length > 0 && availableRuleSets.includes(draft.ruleSetTag)}
                <FieldSelect
                  id="route-detail-ruleset"
                  value={draft.ruleSetTag}
                  onValueChange={(value) => applySimplePatch({ ruleSetTag: value })}
                  disabled={!selectedWritable}
                  aria-label="规则集标签"
                  options={availableRuleSets.map((tag) => ({ value: tag, label: tag }))}
                />
              {:else}
                <Input
                  id="route-detail-ruleset"
                  value={draft.ruleSetTag}
                  oninput={(event) =>
                    applySimplePatch({ ruleSetTag: event.currentTarget.value })}
                  placeholder="输入规则集标签"
                  disabled={!selectedWritable}
                  aria-label="规则集标签"
                />
              {/if}
            </div>
          {:else if isBooleanConditionKind(draft.conditionKind)}
            <div class="field-group flex flex-row items-center justify-between">
              <span class="field-label">匹配私有地址</span>
              <Switch
                checked={draft.boolValue !== false}
                onCheckedChange={(checked) => applySimplePatch({ boolValue: checked })}
                disabled={!selectedWritable}
                aria-label="匹配私有地址"
              />
            </div>
          {:else}
            <div class="field-group">
              <label class="field-label" for="route-detail-values">匹配值</label>
              <Input
                id="route-detail-values"
                value={detailValuesRaw}
                oninput={(event) => {
                  detailValuesRaw = event.currentTarget.value;
                  applySimplePatch({ valuesText: detailValuesRaw });
                }}
                placeholder={conditionPlaceholder(draft.conditionKind)}
                disabled={!selectedWritable}
                aria-label="匹配值"
              />
              <span class="field-hint">多个值用英文逗号分隔。</span>
            </div>
          {/if}

          <div class="field-group">
            <label class="field-label" for="route-detail-target">路由目标（策略组 / 端点 / 动作）</label>
            <FieldSelect
              id="route-detail-target"
              value={selectedTargetValue(draft)}
              onValueChange={setTargetFromValue}
              disabled={!selectedWritable}
              aria-label="路由目标"
              options={targetOptionsFor(selectedTargetValue(draft))}
            />
            {#if draft.actionKind === 'route'}
              {@const notice = targetNoticeFor(draft.outbound)}
              {#if notice}
                <span class="field-hint target-warning" role="status">{notice}</span>
              {/if}
            {/if}
            {#if selectedEntry.layer !== 'profile' && selectedEntry.row.enabled && selectedEntry.status && !selectedEntry.status.active && selectedEntry.status.inactiveReason}
              <span class="field-hint target-warning" role="status">
                {selectedEntry.status.inactiveReason}
              </span>
            {/if}
          </div>

          <div class="field-group">
            <label class="field-label" for="route-detail-mode">转发模式</label>
            <FieldSelect
              id="route-detail-mode"
              value={draft.mode}
              onValueChange={(value) => applySimplePatch({ mode: value as RouteModeKind })}
              disabled={!selectedWritable}
              aria-label="转发模式"
              options={MODE_OPTIONS}
            />
          </div>
        </div>
      {:else}
        <div class="json-block">
          {#if !selectedEntry.summary.simple}
            <span class="field-hint">
              复合条件或高级字段规则请直接编辑原生 JSON，保存时保留未触碰字段。
            </span>
          {/if}
          <Textarea
            class="json-textarea font-mono"
            aria-label={`规则 ${selectedEntry.index + 1} 原生 JSON`}
            value={selectedEntry.row.ruleJson}
            disabled={!selectedWritable}
            oninput={(event) => updateEntryJson(selectedEntry, event.currentTarget.value)}
          />
        </div>
      {/if}

      <div class="detail-row-ops">
        <div class="detail-order-actions">
          <Button
            variant="outline"
            size="xs"
            disabled={!selectedWritable || selectedEntry.index === 0}
            onclick={() => moveEntry(selectedEntry, -1)}
            aria-label={`上移规则 ${selectedEntry.index + 1}`}
            title="上移（提高同层级内匹配优先级）"
          >
            <ArrowUp />上移
          </Button>
          <Button
            variant="outline"
            size="xs"
            disabled={!selectedWritable || selectedEntry.index === selectedEntry.tierTotal - 1}
            onclick={() => moveEntry(selectedEntry, 1)}
            aria-label={`下移规则 ${selectedEntry.index + 1}`}
            title="下移"
          >
            <ArrowDown />下移
          </Button>
        </div>
        <Button
          variant="ghost"
          size="xs"
          class="delete-button"
          disabled={!selectedWritable}
          onclick={() => handleRemoveEntry(selectedEntry)}
          aria-label={`删除规则 ${selectedEntry.index + 1}`}
        >
          <Trash2 />删除
        </Button>
      </div>
    </div>
  {/if}
{/snippet}

{#if mobile}
  <section class="route-workspace mobile" aria-label="原生路由规则编辑器">
    <header>
      <div>
        <h2>路由规则</h2>
        <p>当前选中配置的路由规则，按列表顺序匹配。保存将直接写入代理配置。</p>
      </div>
      <Button variant="outline" disabled={busy} onclick={refresh}>
        刷新规则
      </Button>
    </header>
    {#if profileError}
      <p role="alert">{profileError}</p>
      <Button variant="outline" disabled={busy} onclick={() => void loadCurrent()}>重试读取</Button>
    {/if}
    {#if view.phase === 'loading'}
      <p role="status">正在读取路由规则…</p>
    {/if}
    {#if view.snapshot}
      <p>配置：{view.snapshot.configName} · 修订 #{view.snapshot.revision}</p>
      {#if view.snapshot.readOnlyReason}
        <p role="status">{view.snapshot.readOnlyReason}</p>
      {/if}
      {#if hasConflict}
        <p role="alert">配置已变化，请刷新载入最新路由规则。</p>
      {/if}
      {#if view.message && !hasConflict}
        <p role="status">{view.message}</p>
      {/if}
      <div class="route-actions">
        <Button disabled={!profileWritable || view.rows.length >= 1000} onclick={() => editor.add()}>
          添加路由规则
        </Button>
        <Button variant="outline" disabled={!profileWritable || !view.dirty} onclick={() => void editor.save()}>
          保存规则
        </Button>
      </div>
      <details>
        <summary>当前配置允许的目标</summary>
        <ul>
          {#each view.snapshot.targets as target}
            <li>{target.kind === 'route' ? target.tag : target.kind} · {target.label}</li>
          {/each}
        </ul>
      </details>
      {#if !view.snapshot.readOnlyReason && view.rows.length === 0}
        <p role="status">当前规则列表为空。</p>
      {/if}
      <ol class="route-list">
        {#each view.rows as row, index (row.id)}
          <li>
            <div class="row-header">
              <strong>规则 {index + 1}</strong>
              <span>{row.enabled ? '启用' : '停用'}</span>
              <div class="row-actions">
                <Button variant="outline" aria-label={`上移规则 ${index + 1}`} disabled={!profileWritable || index === 0} onclick={() => editor.move(row.id, -1)}>上移</Button>
                <Button variant="outline" aria-label={`下移规则 ${index + 1}`} disabled={!profileWritable || index === view.rows.length - 1} onclick={() => editor.move(row.id, 1)}>下移</Button>
                <Button variant="outline" aria-label={`${row.enabled ? '停用' : '启用'}规则 ${index + 1}`} disabled={!profileWritable} onclick={() => editor.toggle(row.id)}>{row.enabled ? '停用' : '启用'}</Button>
                <Button variant="destructive" aria-label={`删除规则 ${index + 1}`} disabled={!profileWritable} onclick={() => editor.remove(row.id)}>删除</Button>
              </div>
            </div>
            <Textarea aria-label={`规则 ${index + 1} 原生 JSON`} value={row.ruleJson} disabled={!profileWritable} oninput={(event) => editor.update(row.id, event.currentTarget.value)} />
          </li>
        {/each}
      </ol>
    {/if}
  </section>
{:else}
  <section
    bind:this={workspaceEl}
    class="route-workspace desk-card desktop animate-fade-in"
    aria-label="原生路由规则编辑器"
  >
    <div class="panel-header">
      <div class="header-meta">
        <span class="profile-name" title={view.snapshot?.configName ?? '客户端路由规则'}>
          {view.snapshot?.configName ?? '客户端路由规则'}
        </span>
        {#if view.snapshot || view.userSnapshot}
          <span
            class="summary-counts"
            title={view.snapshot ? `配置修订 #${view.snapshot.revision}` : '客户端自定义路由'}
          >
            {#if showUserLayers && view.userRows.length > 0 && view.snapshot && !view.snapshot.readOnlyReason}
              共 {totalRuleCount} 条（客户端 {view.userRows.length} · 配置 {view.rows.length}）
            {:else}
              {totalRuleCount} 条
            {/if}
          </span>
          {#if view.snapshot?.readOnlyReason}
            <Badge variant="outline">配置只读</Badge>
          {:else if hasConflict}
            <Badge variant="outline" class="badge-warn">配置已更新</Badge>
          {:else if view.dirty}
            <Badge variant="secondary">未保存</Badge>
          {/if}
        {/if}
      </div>

      {#if totalRuleCount > 0}
        <div class="toolbar-search">
          <span class="search-icon" aria-hidden="true"><Search class="size-3.5" /></span>
          <Input
            bind:value={searchQuery}
            onkeydown={(event) => { if (event.key === 'Escape' && searchQuery) { event.stopPropagation(); searchQuery = ''; } }}
            class="pl-8 pr-7"
            aria-label="搜索路由规则"
            placeholder="搜索条件、目标或序号"
          />
          {#if searchQuery}
            <button
              data-slot="surface-button"
              type="button"
              class="absolute right-1.5 top-1/2 -translate-y-1/2 inline-flex size-4.5 items-center justify-center rounded-full text-muted-foreground hover:bg-muted hover:text-foreground text-xs leading-none cursor-pointer"
              aria-label="清除搜索"
              title="清除搜索"
              onclick={() => (searchQuery = '')}
            >
              ×
            </button>
          {/if}
        </div>
      {/if}

      <div class="header-actions">
        {#if view.snapshot && !view.snapshot.readOnlyReason}
          <div class="final-action-picker">
            <span class="final-label">默认出口</span>
            <FieldSelect
              value={finalActionValue(view.finalAction)}
              onValueChange={setFinalActionValue}
              disabled={!profileWritable}
              size="sm"
              aria-label="默认出口 (route.final)"
              options={targetOptionsFor(finalActionValue(view.finalAction))}
            />
          </div>
        {/if}
        {#if profileWritable}
          <Button
            variant={view.dirty ? 'outline' : 'default'}
            size="sm"
            disabled={!anyWritable || totalRuleCount >= 2000}
            onclick={() => openAddDialog()}
          >
            <Plus class="h-3.5 w-3.5" />
            <span>添加规则</span>
          </Button>
        {/if}
        <Button variant="ghost" size="icon-sm" disabled={busy} onclick={refresh} aria-label="刷新路由规则" title="刷新路由规则">
          <RefreshCw class={`h-3.5 w-3.5 ${view.phase === 'loading' ? 'spin' : ''}`} />
        </Button>
      </div>
    </div>

    {#if targetConflicts.length > 0}
      <div class="notice-bar warning" role="alert">
        <div class="notice-copy">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          <span>目标名称冲突：{targetConflicts.map((c) => c.message).join('；')}</span>
        </div>
      </div>
    {/if}

    {#if routePolicyConflicts.length > 0}
      <div class="notice-bar warning" role="status">
        <div class="notice-copy">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          <span>{routePolicyConflicts.map((c) => c.message).join('；')}</span>
        </div>
      </div>
    {/if}

    {#if derivedEndpointRoutes.length > 0}
      <section class="endpoint-derived-strip" aria-label="端点派生路由规则" data-testid="endpoint-derived-routes">
        <button
          data-slot="surface-button"
          type="button"
          class="derived-summary-toggle"
          aria-expanded={derivedRoutesExpanded}
          onclick={() => { derivedRoutesExpanded = !derivedRoutesExpanded; }}
        >
          <span class="derived-summary-main">
            <strong>端点派生路由</strong>
            <span class="derived-count">{derivedEndpointRoutes.length} 条 · 最高优先</span>
            <span class="derived-preview">
              {derivedEndpointRoutes.map((item) => item.endpointTag).join('、')}
            </span>
          </span>
          <ChevronDown class={derivedRoutesExpanded ? 'h-3.5 w-3.5 rotate-180 transition-transform' : 'h-3.5 w-3.5 transition-transform'} />
        </button>
        {#if derivedRoutesExpanded}
          <div class="derived-list">
            {#each derivedEndpointRoutes as item (item.id)}
              <div class="derived-row" class:inactive={!item.active}>
                <div class="derived-main">
                  <span class="derived-source">端点 · {item.endpointTag}</span>
                  <code class="derived-cidrs">{item.cidrs.join(', ')}</code>
                  <span class="derived-arrow">→</span>
                  <strong class="derived-outbound">{item.outbound}</strong>
                  <span class="derived-mode">{item.routeMode === 'packet' ? '保留源地址' : '转换源地址'}</span>
                  <span class="derived-state" class:active={item.active}>
                    {item.active ? '已生效' : (item.inactiveReason ?? '未生效')}
                  </span>
                </div>
                <Button
                  variant="ghost"
                  size="xs"
                  onclick={() => store.openEndpointPolicyEditor(item.endpointTag)}
                >
                  去端点
                </Button>
              </div>
            {/each}
          </div>
        {/if}
      </section>
    {/if}

    {#if profileError}
      <div class="notice-bar error" role="alert">
        <div class="notice-copy">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          <span>{profileError}</span>
        </div>
        <Button variant="outline" size="xs" disabled={busy} onclick={() => void loadCurrent()}>重试读取</Button>
      </div>
    {/if}

    {#if (view.snapshot || view.userSnapshot) && hasConflict}
      <div class="notice-bar warning" role="alert">
        <div class="notice-copy">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          <span>活动代理配置已变化，刷新可载入最新路由规则。</span>
        </div>
        <Button size="xs" disabled={busy} onclick={() => void loadCurrent()}>
          <RotateCcw class="h-3 w-3" />载入最新规则
        </Button>
      </div>
    {:else if view.message}
      <div class={`notice-bar ${view.phase === 'error' ? 'error' : 'info'}`} role={view.phase === 'error' ? 'alert' : 'status'}>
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

    {#if view.phase === 'loading' && !view.snapshot && !view.userSnapshot}
      <div class="panel-empty" role="status">
        <Spinner size="sm" color="default" />
        <span>正在读取路由规则…</span>
      </div>
    {:else if !view.snapshot && !view.userSnapshot}
      <div class="panel-empty">
        <div class="empty-stack">
          <Route class="empty-icon h-8 w-8" />
          <span class="empty-title">暂无可展示的路由规则</span>
          <span class="empty-hint">{profileError ?? '请先在配置页面选择一份代理配置后再管理路由规则。'}</span>
          <Button variant="outline" size="sm" disabled={busy} onclick={() => void loadCurrent()}>重新读取</Button>
        </div>
      </div>
    {:else if view.snapshot?.readOnlyReason && view.userRows.length === 0}
      <div class="panel-empty" role="status">
        <div class="empty-stack readonly-stack">
          <ShieldAlert class="empty-icon h-8 w-8" />
          <span class="empty-title">当前配置暂不支持在此编辑路由规则</span>
          <span class="empty-hint">{view.snapshot.readOnlyReason}</span>
          <div class="empty-actions">
            <Button variant="outline" size="sm" disabled={busy} onclick={refresh}>刷新</Button>
            <Button variant="outline" size="sm" disabled={busy} onclick={openWorkspace}>打开 JSON 编辑器</Button>
            {#if userWritable}
              <Button variant="secondary" size="sm" onclick={() => openAddDialog('user_before')}>
                <Plus class="h-3.5 w-3.5" />
                <span>新建客户端优先规则</span>
              </Button>
            {/if}
          </div>
        </div>
      </div>
    {:else if totalRuleCount === 0}
      <div class="panel-empty">
        <div class="empty-stack">
          <Route class="empty-icon h-8 w-8" />
          <span class="empty-title">当前没有路由规则</span>
          <span class="empty-hint">
            规则按真实执行顺序自上而下匹配：客户端优先规则 → 当前配置规则 → 客户端兜底规则 → 默认出口。
          </span>
          <div class="empty-actions">
            {#if profileWritable}
              <Button size="sm" onclick={() => openAddDialog('profile')}>
                <Plus class="h-3.5 w-3.5" />
                <span>添加规则</span>
              </Button>
            {/if}
            {#if userWritable}
              <Button variant={profileWritable ? 'outline' : 'default'} size="sm" onclick={() => openAddDialog('user_before')}>
                <Plus class="h-3.5 w-3.5" />
                <span>新建客户端优先规则</span>
              </Button>
            {/if}
          </div>
        </div>
      </div>
    {:else}
      <div class="split-body" class:narrow={narrowDesktop}>
        <div class="rule-list-pane" role="list" aria-label="路由规则列表">
          {#if normalizedQuery && totalFilteredCount === 0}
            <div class="list-empty">
              <span>没有匹配“{searchQuery}”的规则</span>
              <Button variant="ghost" size="xs" onclick={() => (searchQuery = '')}>清除搜索</Button>
            </div>
          {:else}
            {#if showUserLayers}
              <div class="tier-band client-tier" data-tier="user_before">
                <div class="tier-band-title">
                  <span class="tier-step">1</span>
                  <strong>客户端优先规则</strong>
                  <span class="tier-meta">{userBeforeEntries.length} 条 · 高于配置规则 · 跨配置保留</span>
                </div>
                <Button
                  variant="ghost"
                  size="xs"
                  disabled={!userWritable}
                  onclick={() => openAddDialog('user_before')}
                  aria-label="新建客户端优先规则"
                >
                  <Plus class="h-3 w-3" />
                  <span>新建优先</span>
                </Button>
              </div>
              {#each filteredUserBeforeEntries as entry (entry.row.id)}
                {@render ruleRowItem(entry)}
              {/each}
            {/if}

            {#if view.snapshot}
              <div class="tier-band profile-tier" data-tier="profile">
                <div class="tier-band-title">
                  <span class="tier-step">{showUserLayers ? '2' : '1'}</span>
                  <strong>当前配置规则 · {view.snapshot.configName}</strong>
                  <span class="tier-meta">
                    {view.snapshot.readOnlyReason
                      ? '只读（禁止直接修改）'
                      : `${view.rows.length} 条 · 归属该配置（订阅更新时覆盖）`}
                  </span>
                </div>
              </div>
              {#if view.snapshot.readOnlyReason}
                <div class="tier-readonly-note" role="status">
                  <ShieldAlert class="h-3.5 w-3.5 shrink-0" />
                  <span>当前配置暂不支持在此编辑路由规则：{view.snapshot.readOnlyReason}</span>
                </div>
              {:else}
                {#each filteredProfileEntries as entry (entry.row.id)}
                  {@render ruleRowItem(entry)}
                {/each}
              {/if}
            {/if}

            {#if showUserLayers}
              <div class="tier-band client-tier" data-tier="user_after">
                <div class="tier-band-title">
                  <span class="tier-step">{view.snapshot ? '3' : '2'}</span>
                  <strong>客户端兜底规则</strong>
                  <span class="tier-meta">{userAfterEntries.length} 条 · 配置之后、默认出口之前 · 跨配置保留</span>
                </div>
                <Button
                  variant="ghost"
                  size="xs"
                  disabled={!userWritable}
                  onclick={() => openAddDialog('user_after')}
                  aria-label="新建客户端兜底规则"
                >
                  <Plus class="h-3 w-3" />
                  <span>新建兜底</span>
                </Button>
              </div>
              {#each filteredUserAfterEntries as entry (entry.row.id)}
                {@render ruleRowItem(entry)}
              {/each}
            {/if}

            {#if view.snapshot && !view.snapshot.readOnlyReason && !normalizedQuery}
              <div class="tier-final" data-tier="final">
                <span class="tier-step">{showUserLayers ? '4' : '2'}</span>
                <span class="final-row-label">默认出口（未命中上述规则）</span>
                <ArrowRight class="rule-arrow h-3 w-3 shrink-0" aria-hidden="true" />
                <span class="final-row-target">{finalActionLabel(view.finalAction)}</span>
              </div>
            {/if}
          {/if}
        </div>

        {#if !narrowDesktop && selectedEntry}
          <aside class="rule-detail-pane" aria-label="规则详情编辑">
            {@render ruleEditorForm()}
          </aside>
        {/if}
      </div>
    {/if}

    {#if (view.snapshot && !view.snapshot.readOnlyReason) || view.dirty || (showUserLayers && view.userRows.length > 0)}
      <footer class="workspace-footer" aria-label="路由规则保存栏">
        <div class="footer-status">
          {#if hasConflict}
            <AlertTriangle class="h-3.5 w-3.5 shrink-0 text-warning" />
            <span>活动配置已变化，请刷新后再编辑与保存。</span>
          {:else if view.dirty}
            <Badge variant="secondary">未保存</Badge>
            <span>
              {#if view.userDirty && view.profileDirty}
                已修改客户端规则与配置规则；保存后将分别写入对应归属并应用到内核。
              {:else if view.userDirty}
                已修改客户端规则；保存后写入客户端配置（跨配置保留），若内核运行中将立即应用。
              {:else}
                有未保存修改；保存后直接写入该代理配置，若内核运行中将立即应用。
              {/if}
            </span>
          {:else if view.phase === 'saved'}
            <CheckCircle2 class="h-3.5 w-3.5 shrink-0 footer-ok-icon" />
            <span>{view.message ?? '路由规则已保存。'}</span>
          {:else}
            <span>匹配顺序：端点派生 → 客户端优先 → 当前配置 → 客户端兜底 → 默认出口</span>
          {/if}
        </div>

        <div class="footer-actions">
          {#if hasConflict}
            <Button size="sm" disabled={busy} onclick={() => void loadCurrent()}>
              <RotateCcw class="h-3.5 w-3.5" />重新载入规则
            </Button>
          {:else if view.dirty}
            <Button variant="outline" size="sm" disabled={busy} onclick={() => editor.resetDraft()}>
              放弃修改
            </Button>
            <Button size="sm" disabled={busy || hasConflict} onclick={() => void editor.save()}>
              <Save class="h-3.5 w-3.5" />{view.phase === 'saving' ? '保存中…' : '保存并应用'}
            </Button>
          {/if}
        </div>
      </footer>
    {/if}
  </section>
{/if}

<Dialog.Root bind:open={addDialogOpen}>
  <Dialog.Content class="add-rule-dialog">
    <Dialog.Header>
      <Dialog.Title>添加路由规则</Dialog.Title>
      <Dialog.Description>
        选择规则归属与生效优先级，添加后点击底部「保存并应用」生效。
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      <div class="detail-form">
        {#if showUserLayers}
          <div class="field-group">
            <span class="field-label">归属层级与优先级</span>
            <SegmentedControl.Root
              value={addLayer}
              onValueChange={(value) => {
                addLayer = value as RouteRuleLayer;
                addError = null;
              }}
              aria-label="新建规则归属层级"
            >
              <SegmentedControl.Item value="user_before" disabled={!userWritable}>
                客户端优先
              </SegmentedControl.Item>
              <SegmentedControl.Item value="profile" disabled={!profileWritable}>
                当前配置
              </SegmentedControl.Item>
              <SegmentedControl.Item value="user_after" disabled={!userWritable}>
                客户端兜底
              </SegmentedControl.Item>
            </SegmentedControl.Root>
            <span class="field-hint">
              {#if addLayer === 'user_before'}
                高于当前配置规则优先匹配，切换配置或更新订阅不丢失。
              {:else if addLayer === 'user_after'}
                在当前配置规则未命中后、默认出口之前匹配，切换配置或更新订阅不丢失。
              {:else}
                直接写入当前代理配置，订阅更新时会被远端规则覆盖。
              {/if}
            </span>
          </div>
        {/if}

        {#if (addLayer === 'profile' && view.rows.length > 0) || (addLayer !== 'profile' && view.userRows.length > 0)}
          <div class="field-group">
            <span class="field-label">插入位置</span>
            <SegmentedControl.Root
              value={addInsertPosition}
              onValueChange={(value) => {
                addInsertPosition = value as 'top' | 'above' | 'bottom';
              }}
              aria-label="新规则插入位置"
            >
              <SegmentedControl.Item value="top">该层顶部（优先）</SegmentedControl.Item>
              {#if addLayer === 'profile' && selectedEntry?.layer === 'profile'}
                <SegmentedControl.Item value="above">规则 #{selectedEntry.index + 1} 上方</SegmentedControl.Item>
              {/if}
              <SegmentedControl.Item value="bottom">该层末尾</SegmentedControl.Item>
            </SegmentedControl.Root>
          </div>
        {/if}

        <div class="field-group">
          <label class="field-label" for="add-rule-cond">匹配条件</label>
          <FieldSelect
            id="add-rule-cond"
            value={addDraft.conditionKind}
            onValueChange={(value) => updateAddDraft({ conditionKind: value as SimpleConditionKind })}
            aria-label="新建规则匹配条件类型"
            options={CONDITION_OPTIONS.map((item) => ({ value: item.value, label: item.label }))}
          />
        </div>

        {#if addDraft.conditionKind === 'rule_set'}
          <div class="field-group">
            <label class="field-label" for="add-rule-ruleset">规则集标签</label>
            {#if availableRuleSets.length > 0}
              <FieldSelect
                id="add-rule-ruleset"
                value={addDraft.ruleSetTag}
                onValueChange={(value) => updateAddDraft({ ruleSetTag: value })}
                aria-label="新建规则规则集标签"
                options={availableRuleSets.map((tag) => ({ value: tag, label: tag }))}
              />
            {:else}
              <Input
                id="add-rule-ruleset"
                value={addDraft.ruleSetTag}
                oninput={(event) => updateAddDraft({ ruleSetTag: event.currentTarget.value })}
                placeholder="输入规则集标签"
                aria-label="新建规则规则集标签"
                aria-invalid={Boolean(addError)}
              />
            {/if}
          </div>
        {:else if isBooleanConditionKind(addDraft.conditionKind)}
          <div class="field-group flex flex-row items-center justify-between">
            <span class="field-label">匹配私有地址</span>
            <Switch
              checked={addDraft.boolValue !== false}
              onCheckedChange={(checked) => updateAddDraft({ boolValue: checked })}
              aria-label="新建规则匹配私有地址"
            />
          </div>
        {:else}
          <div class="field-group">
            <label class="field-label" for="add-rule-values">匹配值</label>
            <Input
              id="add-rule-values"
              value={addDraft.valuesText}
              oninput={(event) => updateAddDraft({ valuesText: event.currentTarget.value })}
              placeholder={conditionPlaceholder(addDraft.conditionKind)}
              aria-label="新建规则匹配值"
              aria-invalid={Boolean(addError)}
              onkeydown={(event) => {
                if (event.key === 'Enter') {
                  event.preventDefault();
                  void confirmAddRule();
                }
              }}
            />
            <span class="field-hint">多个值使用英文逗号分隔。</span>
          </div>
        {/if}

        <div class="field-row">
          <div class="field-group">
            <label class="field-label" for="add-rule-target">路由目标（策略组 / 端点 / 动作）</label>
            <FieldSelect
              id="add-rule-target"
              value={selectedTargetValue(addDraft)}
              onValueChange={setAddTargetValue}
              aria-label="新建规则路由目标"
              options={targetOptionsFor(selectedTargetValue(addDraft))}
            />
          </div>
          <div class="field-group">
            <label class="field-label" for="add-rule-mode">转发模式</label>
            <FieldSelect
              id="add-rule-mode"
              value={addDraft.mode}
              onValueChange={(value) => updateAddDraft({ mode: value as RouteModeKind })}
              aria-label="新建规则转发模式"
              options={MODE_OPTIONS}
            />
          </div>
        </div>

        {#if addError}
          <p class="add-error" role="alert">{addError}</p>
        {/if}
      </div>
    </Dialog.Body>
    <Dialog.Footer>
      <Button variant="outline" onclick={() => (addDialogOpen = false)}>取消</Button>
      <Button onclick={() => void confirmAddRule()}>添加到列表</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={narrowEditOpen}>
  <Dialog.Content class="narrow-editor-dialog">
    <Dialog.Header>
      <Dialog.Title>编辑规则 #{selectedEntry ? selectedEntry.index + 1 : ''}</Dialog.Title>
    </Dialog.Header>
    <Dialog.Body class="narrow-editor-body">
      {@render ruleEditorForm()}
    </Dialog.Body>
    <Dialog.Footer>
      <Button onclick={() => (narrowEditOpen = false)}>完成</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={leaveOpen}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>
        {busy ? '路由规则正在保存' : '放弃未保存的路由规则？'}
      </Dialog.Title>
      <Dialog.Description>
        {busy ? '请等待当前保存完成。' : '继续编辑将保留草稿；放弃仅丢弃未保存的编辑。'}
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Footer>
      <Button variant="outline" onclick={() => { leaveOpen = false; pendingLeave = null; }}>
        继续编辑
      </Button>
      {#if !busy}
        <Button variant="destructive" onclick={discardAndLeave}>放弃修改并离开</Button>
      {/if}
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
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
    gap: 8px 10px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .header-meta {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex-shrink: 0;
  }

  .profile-name {
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
    max-width: 180px;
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
    min-width: 140px;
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
    gap: 6px;
    margin-left: auto;
    flex-shrink: 0;
  }

  .notice-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 12px;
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
    max-width: 460px;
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
    grid-template-columns: minmax(0, 1fr) minmax(308px, 344px);
  }

  @media (min-width: 1100px) {
    .split-body {
      grid-template-columns: minmax(0, 1fr) 376px;
    }
  }

  .split-body.narrow {
    grid-template-columns: minmax(0, 1fr);
  }

  .rule-list-pane {
    min-height: 0;
    min-width: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    display: flex;
    flex-direction: column;
  }

  .tier-band {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    font-size: 11.5px;
    flex-shrink: 0;
  }

  .tier-band.client-tier {
    background: color-mix(in srgb, var(--accent) 45%, var(--surface));
  }

  .tier-band-title {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex-wrap: wrap;
  }

  .tier-band-title strong {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--foreground);
    white-space: nowrap;
  }

  .tier-step {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    border-radius: 999px;
    font-size: 10px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    background: var(--muted);
    color: var(--muted-foreground);
    flex-shrink: 0;
  }

  .client-tier .tier-step {
    background: var(--accent);
    color: var(--accent-foreground);
  }

  .tier-meta {
    font-size: 11px;
    color: var(--muted-foreground);
  }

  .tier-readonly-note {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 12px;
    font-size: 12px;
    color: var(--muted-foreground);
    border-bottom: 1px solid var(--border);
  }

  .tier-final {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 8px 12px;
    font-size: 12px;
    color: var(--muted-foreground);
    background: color-mix(in srgb, var(--surface) 60%, var(--card));
  }

  .final-row-label {
    white-space: nowrap;
  }

  .final-row-target {
    font-weight: 500;
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

  .rule-item.client-item {
    background: color-mix(in srgb, var(--accent) 18%, var(--card));
  }

  .rule-item:hover {
    background: color-mix(in srgb, var(--foreground) 3%, var(--card));
  }

  .rule-item.selected {
    background: var(--accent);
    box-shadow: inset 2px 0 0 var(--ring);
  }

  .rule-item.disabled-item .rule-item-main {
    opacity: 0.55;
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
    width: 30px;
    flex-shrink: 0;
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    color: var(--muted-foreground);
  }

  .rule-order.client-order {
    color: var(--accent-foreground);
    font-weight: 600;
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
    max-width: 132px;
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

  :global(.mode-pill) {
    flex-shrink: 0;
  }

  :global(.layer-chip-client) {
    background: var(--accent);
    color: var(--accent-foreground);
  }

  :global(.badge-warn) {
    color: var(--warning);
    border-color: color-mix(in srgb, var(--warning) 35%, transparent);
  }

  .rule-item-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  :global(.delete-button:hover) {
    color: var(--destructive);
    background: color-mix(in srgb, var(--destructive) 10%, transparent);
  }

  .rule-detail-pane {
    min-height: 0;
    min-width: 0;
    overflow-x: hidden;
    border-left: 1px solid var(--border);
    background: var(--surface);
    display: flex;
    flex-direction: column;
  }

  .detail-header {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
    background: var(--card);
    flex-shrink: 0;
  }

  .detail-title-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-width: 0;
  }

  .detail-title {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: 12.5px;
    color: var(--foreground);
    white-space: nowrap;
  }

  :global(.detail-mode-segment),
  :global(.placement-segment) {
    width: 100%;
    max-width: 100%;
  }

  :global(.detail-mode-segment > *),
  :global(.placement-segment > *) {
    flex: 1;
    min-width: 0;
  }

  :global(.placement-segment [role="radio"]) {
    font-size: 11px;
    padding-inline: 6px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .derived-summary-toggle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    padding: 6px 10px;
    border: 0;
    background: transparent;
    color: var(--foreground);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
    text-align: left;
  }

  .derived-summary-main {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex-wrap: wrap;
  }

  .derived-count {
    font-size: 11px;
    color: var(--primary);
    background: color-mix(in srgb, var(--primary) 10%, var(--background));
    padding: 1px 6px;
    border-radius: 999px;
  }

  .derived-preview {
    font-size: 11.5px;
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .detail-row-ops {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding-top: 10px;
    border-top: 1px solid var(--border);
  }

  .detail-order-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .detail-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 12px;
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

  .field-label {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--foreground);
  }

  .field-hint {
    font-size: 11px;
    line-height: 1.45;
    color: var(--muted-foreground);
  }

  .target-warning {
    color: var(--warning);
  }

  .final-action-picker {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 240px;
  }

  .final-label {
    font-size: 11px;
    color: var(--muted-foreground);
    white-space: nowrap;
  }

  .add-error {
    margin: 0;
    font-size: 12px;
    color: var(--destructive);
  }

  :global(.json-textarea) {
    min-height: 180px;
    font-size: 12px;
    line-height: 1.5;
    resize: vertical;
  }

  .workspace-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    min-height: 44px;
    padding: 7px 12px;
    border-top: 1px solid var(--border);
    background: var(--card);
    flex-shrink: 0;
  }

  .footer-status {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    font-size: 11.5px;
    color: var(--muted-foreground);
  }

  .footer-status span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  :global(.footer-ok-icon) {
    color: var(--success);
  }

  .footer-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  :global(.narrow-editor-body) {
    padding: 0 !important;
  }

  :global(.spin) {
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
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

  .route-workspace.mobile :global(button:not([role="switch"]):not([data-slot="switch"])) {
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

  .endpoint-derived-strip {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    font-size: 12px;
  }

  .derived-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 0 10px 8px;
  }

  .derived-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 6px 8px;
    border-radius: 8px;
    background: var(--card);
    border: 1px solid var(--border);
  }

  .derived-row.inactive {
    opacity: 0.72;
  }

  .derived-main {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 8px;
    min-width: 0;
  }

  .derived-source {
    font-weight: 600;
    color: var(--foreground);
  }

  .derived-cidrs {
    font-family: var(--font-mono);
    font-size: 11.5px;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--muted);
    color: var(--foreground);
  }

  .derived-arrow {
    color: var(--muted-foreground);
  }

  .derived-outbound {
    color: var(--foreground);
    font-weight: 600;
  }

  .derived-mode {
    font-size: 11px;
    color: var(--muted-foreground);
  }

  .derived-state {
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--muted);
    color: var(--muted-foreground);
  }

  .derived-state.active {
    color: var(--success);
    background: color-mix(in srgb, var(--success) 12%, transparent);
  }
</style>
