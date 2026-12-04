<script lang="ts">
  import { getProfileSettings } from '$lib/services/core';
  import {saveProfileSettings, restoreProfileSettings, isLocallyEdited, type ProfileSettings} from '$lib/services/profile-settings';
  let profileSnapshot = $state<ProfileSettings | null>(null);
  async function restoreRuleSource() {
    if (!profileSnapshot || commonSaving) return;
    commonSaving = true;
    try {profileSnapshot = await restoreProfileSettings(profileSnapshot, 'routing.injectCommonRules'); commonStatus = await getCommonRuleInjectionStatus();}
    catch (cause) {pageError = getAppErrorMessage(cause, '恢复规则设置失败');}
    finally {commonSaving = false;}
  }

  import EndpointRouteList from './EndpointRouteList.svelte';
  let {initialSection}: {initialSection?:'routes'|'sets'}=$props();
  let section=$state<'routes'|'sets'>(untrack(()=>initialSection??store.rulesSection));
  import EndpointRouteEditor from './EndpointRouteEditor.svelte';
  let routeEditor = $state<EndpointRouteEditor>();
  let routeBusy = $state(false);
  let routeListRevision = $state(0);
  import { loadUserEndpoints } from '$lib/features/endpoints/library';
  let endpointTags = $state<string[]>([]);
  import { Choice } from '$lib/components/ui/choice';
  import { store } from '$lib/services/store.svelte';
  import { onMount, untrack } from 'svelte';
  import { openExternalUrl as openLink } from '$lib/services/platform';
  import { AlertTriangle, Database, ExternalLink, LayoutGrid, List, Plus, RefreshCw, Trash2 } from '@lucide/svelte';
  import DraggableModal from '$lib/components/DraggableModal.svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import {
    getCommonRuleInjectionStatus,
    getRuleSet,
    listRuleSets,
    removeRuleSet,
    setCommonRuleBinding,
    updateAllRuleSets,
    updateBuiltinRuleSets,
    updateRuleSet,
    upsertRuleSet,
  } from '$lib/services/config';
  import { getAppErrorMessage } from '$lib/services/core';
  import type { CommonRuleAction, CommonRuleInjectionStatus, RuleSetProfile, RuleSetSummary, ZeroRule, ZeroRuleType } from '$lib/types/domain';

  import {RULE_MATCH_TYPES as RULE_TYPES} from '$lib/constants/rule-match-types';
  const VIEW_MODE_KEY = 'znet-rules-view-mode';
  const MAX_VISUAL_EDIT_RULES = 1000;
  type ViewMode = 'card' | 'list';

  let items = $state<RuleSetSummary[]>([]);
  const assetItems=$derived(items.filter(item=>item.builtIn || item.source || typeof item.commonBinding?.action!=='object'));

  let loading = $state(true);
  let saving = $state(false);
  let updatingId = $state<string | null>(null);
  let updatingAll = $state(false);
  let updatingBuiltins = $state(false);
  let deletingId = $state<string | null>(null);
  let pendingDelete = $state<RuleSetSummary | null>(null);
  let loadError = $state('');
  let pageError = $state('');
  let editorError = $state('');
  let deleteError = $state('');
  let showEditor = $state(false);
  let editingId = $state<string | undefined>();
  let name = $state('');
  let mode = $state<'visual' | 'subscription'>('visual');
  let rules = $state<ZeroRule[]>([{ type: 'domain_suffix', value: '' }]);
  let sourceUrl = $state('');
  let sourceFormat = $state<'auto' | 'zero-rule-ir-v1' | 'clash-classical-yaml'>('auto');
  let updateIntervalSecs = $state(0);
  let userAgent = $state('');
  let retainSource = $state(false);
  let viewMode = $state<ViewMode>('list');
  let commonStatus = $state<CommonRuleInjectionStatus | null>(null);
  let commonSaving = $state(false);
  let bindingId = $state<string | null>(null);
  let loadingDetailId = $state<string | null>(null);
  let builtinDetails = $state<RuleSetSummary | null>(null);
  let builtinDetailsError = $state('');

  const sourceCount = $derived(assetItems.filter((item) => item.source).length);
  const readyCount = $derived(assetItems.filter((item) => item.artifact).length);
  const busy = $derived(routeBusy || saving || updatingId !== null || updatingAll || updatingBuiltins || deletingId !== null || commonSaving || bindingId !== null || loadingDetailId !== null);
  const canSave = $derived(
    !busy
      && name.trim().length > 0
      && (mode !== 'subscription' || !!editingId || sourceUrl.trim().length > 0),
  );

  onMount(() => {
    viewMode = loadViewMode();
    void load();
  });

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

  async function load(showLoading = true) {
    if (showLoading) loading = true;
    try {
      const [nextItems, nextStatus, profile] = await Promise.all([
        listRuleSets(),
        getCommonRuleInjectionStatus(),
        getProfileSettings().catch(() => null),
      ]);
      endpointTags = (await loadUserEndpoints().catch(() => ({endpoints:[]}))).endpoints.filter(e => e.directions?.outbound !== false).map(e => e.tag);
      items = nextItems;
      commonStatus = nextStatus;
      profileSnapshot = profile;
      loadError = '';
    } catch (cause) {
      loadError = getAppErrorMessage(cause, '加载规则集失败');
    } finally {
      if (showLoading) loading = false;
    }
  }

  function commonStatusCopy() {
    if (!commonStatus?.enabled) return '未启用公共规则';
    if (commonStatus.effective) return `已注入 ${commonStatus.injectedCount} 个公共规则集`;
    return commonStatus.reason ?? '当前未生效';
  }

  async function toggleCommonInjection() {
    if (commonSaving) return;
    commonSaving = true;
    pageError = '';
    try {
      if (!profileSnapshot) throw new Error('请先选择当前配置');
      profileSnapshot = await saveProfileSettings(profileSnapshot, {routing: {injectCommonRules: !commonStatus?.enabled}});
      commonStatus = await getCommonRuleInjectionStatus();
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '切换公共规则注入失败，已保留原运行配置');
    } finally {
      commonSaving = false;
    }
  }

  async function updateCommonBinding(
    item: RuleSetSummary,
    patch: Partial<{ enabled: boolean; action: CommonRuleAction; order: number }>,
  ) {
    if (bindingId) return;
    bindingId = item.id;
    pageError = '';
    const current = item.commonBinding ?? { enabled: false, action: 'final' as const, order: items.indexOf(item) * 10 };
    const requestedOrder = patch.order ?? current.order;
    try {
      const updated = await setCommonRuleBinding({
        ruleSetId: item.id,
        profileId: item.commonBinding?.profileId,
        enabled: patch.enabled ?? current.enabled,
        action: patch.action ?? current.action,
        order: Number.isFinite(requestedOrder) ? Math.max(0, Math.trunc(requestedOrder)) : current.order,
      });
      items = items.map((candidate) => candidate.id === updated.id
        ? { ...candidate, enabled: updated.enabled, commonBinding: updated.commonBinding, artifact: updated.artifact }
        : candidate);
      commonStatus = await getCommonRuleInjectionStatus();
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '更新公共规则绑定失败，已保留原运行配置');
      routeListRevision++;
    } finally {
      bindingId = null;
    }
  }

  function openNew() {
    if (busy) return;
    editingId = undefined;
    name = '';
    mode = 'visual';
    rules = [{ type: 'domain_suffix', value: '' }];
    sourceUrl = '';
    sourceFormat = 'auto';
    updateIntervalSecs = 0;
    userAgent = '';
    retainSource = false;
    editorError = '';
    showEditor = true;
  }

  function openSourceEdit(item: RuleSetSummary) {
    editingId = item.id;
    name = item.name;
    mode = 'subscription';
    rules = [];
    sourceUrl = item.source?.url ?? '';
    sourceFormat = item.source?.format ?? 'auto';
    updateIntervalSecs = item.source?.updateIntervalSecs ?? 0;
    userAgent = item.source?.userAgent ?? '';
    retainSource = true;
    editorError = '';
    showEditor = true;
  }

  async function openRuleSet(item: RuleSetSummary) {
    if (busy) return;
    if (item.builtIn) {
      builtinDetails = item;
      builtinDetailsError = '';
      return;
    }
    if (item.source) {
      openSourceEdit(item);
      return;
    }
    if (item.editableRuleCount > MAX_VISUAL_EDIT_RULES) {
      pageError = `“${item.name}”包含 ${item.editableRuleCount} 条规则，不能载入可视化编辑器；请拆分为小型覆盖规则集。`;
      return;
    }
    if (!item.source && typeof item.commonBinding?.action === 'object') {
      if (await routeEditor?.edit(item)) return;
    }
    loadingDetailId = item.id;
    pageError = '';
    try {
      const profile: RuleSetProfile = await getRuleSet(item.id);
      editingId = profile.id;
      name = profile.name;
      mode = 'visual';
      rules = profile.semanticIr.rules.map((rule) => ({ ...rule }));
      sourceUrl = '';
      sourceFormat = 'auto';
      updateIntervalSecs = 0;
      userAgent = '';
      retainSource = false;
      editorError = '';
      showEditor = true;
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '读取规则集失败');
    } finally {
      loadingDetailId = null;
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

  function closeEditor() {
    if (saving) return;
    showEditor = false;
    editorError = '';
  }

  function addRule() {
    rules = [...rules, { type: 'domain_suffix', value: '' }];
  }

  function removeRule(index: number) {
    rules = rules.filter((_, current) => current !== index);
  }

  function setRuleType(index: number, type: ZeroRuleType) {
    rules[index].type = type;
    rules = [...rules];
  }

  function setRuleValue(index: number, value: string) {
    rules[index].value = value;
    rules = [...rules];
  }

  function placeholder(type: ZeroRuleType) {
    return RULE_TYPES.find((item) => item.value === type)?.placeholder ?? '';
  }

  async function save() {
    if (!canSave) return;
    saving = true;
    editorError = '';
    try {
      if (mode === 'subscription') {
        await upsertRuleSet({
          id: editingId,
          name: name.trim(),
          enabled: true,
          source: {
            url: sourceUrl.trim(),
            format: sourceFormat,
            updateIntervalSecs: updateIntervalSecs || undefined,
            userAgent: userAgent.trim() || undefined,
          },
        });
      } else {
        const cleanRules = rules
          .map((rule) => ({ ...rule, value: rule.value.trim() }))
          .filter((rule) => rule.value);
        await upsertRuleSet({
          id: editingId,
          name: name.trim(),
          enabled: true,
          semanticIr: { version: 1, name: name.trim(), rules: cleanRules },
          source: retainSource && sourceUrl
            ? {
                url: sourceUrl,
                format: sourceFormat,
                updateIntervalSecs: updateIntervalSecs || undefined,
                userAgent: userAgent.trim() || undefined,
              }
            : undefined,
        });
      }
      showEditor = false;
      await load(false);
    } catch (cause) {
      editorError = getAppErrorMessage(cause, '保存规则集失败');
    } finally {
      saving = false;
    }
  }

  async function update(id: string) {
    if (busy) return;
    updatingId = id;
    pageError = '';
    try {
      await updateRuleSet(id);
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '更新规则集失败');
    } finally {
      updatingId = null;
      await load(false);
    }
  }

  function requestRemove(item: RuleSetSummary) {
    if (busy) return;
    deleteError = '';
    pendingDelete = item;
  }

  function cancelRemove() {
    if (deletingId) return;
    pendingDelete = null;
    deleteError = '';
  }

  async function confirmRemove() {
    if (!pendingDelete || busy) return;
    const id = pendingDelete.id;
    deletingId = id;
    try {
      await removeRuleSet(id);
      pendingDelete = null;
      await load(false);
    } catch (cause) {
      deleteError = getAppErrorMessage(cause, '删除规则集失败');
    } finally {
      deletingId = null;
    }
  }

  async function updateAll() {
    if (busy) return;
    updatingAll = true;
    pageError = '';
    try {
      const outcome = await updateAllRuleSets();
      await load(false);
      pageError = outcome.failed ? `${outcome.failed} 个来源更新失败，旧产物已保留` : '';
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '批量更新规则集失败');
    } finally {
      updatingAll = false;
    }
  }

  async function updateBuiltins() {
    if (busy) return;
    updatingBuiltins = true;
    pageError = '';
    try {
      const outcome = await updateBuiltinRuleSets();
      await load(false);
      if (outcome.updated === 0) pageError = '内置规则已是最新版本';
    } catch (cause) {
      pageError = getAppErrorMessage(cause, '更新内置规则失败，已继续使用当前版本');
    } finally {
      updatingBuiltins = false;
    }
  }

  function formatBytes(value?: number) {
    if (!value) return '—';
    if (value < 1024) return `${value} B`;
    if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KiB`;
    return `${(value / 1024 / 1024).toFixed(1)} MiB`;
  }

  function formatDate(value?: number) {
    if (!value) return '尚未同步';
    return new Intl.DateTimeFormat('zh-CN', {
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
    }).format(new Date(value));
  }
</script>

<div class="desk-card rules-root animate-fade-in">
  <div class="panel-header">
    <div class="panel-title-group">
      <SegmentedControl.Root value={section} onValueChange={value=>{section=value as 'routes'|'sets';store.rulesSection=section;}} disabled={busy} aria-label="规则视图"><SegmentedControl.Item value="sets">规则集</SegmentedControl.Item><SegmentedControl.Item value="routes">路由规则</SegmentedControl.Item></SegmentedControl.Root>
    </div>

    <div class="header-actions">
      {#if section==='sets'}<Button variant="outline" size="sm" onclick={() => store.openSettings('dns')}>DNS 分流</Button>
      <SegmentedControl.Root
        value={viewMode}
        onValueChange={(value) => setViewMode(value as ViewMode)}
        aria-label="规则集显示方式"
      >
        <SegmentedControl.Item
          value="card"
          size="icon"
          title="卡片视图"
          aria-label="卡片视图"
        >
          <LayoutGrid class="h-3.5 w-3.5" />
        </SegmentedControl.Item>
        <SegmentedControl.Item
          value="list"
          size="icon"
          title="列表视图"
          aria-label="列表视图"
        >
          <List class="h-3.5 w-3.5" />
        </SegmentedControl.Item>
      </SegmentedControl.Root>
      {#if sourceCount > 0}
        <Button variant="outline" size="sm" onclick={updateAll} disabled={busy}>
          <RefreshCw class={`h-3.5 w-3.5 ${updatingAll ? 'spin' : ''}`} />
          <span>{updatingAll ? '更新中...' : '更新全部'}</span>
        </Button>
      {/if}
      {#if items.some((item) => item.builtIn)}
        <Button variant="outline" size="sm" onclick={updateBuiltins} disabled={busy}>
          <RefreshCw class={`h-3.5 w-3.5 ${updatingBuiltins ? 'spin' : ''}`} />
          <span>{updatingBuiltins ? '更新中...' : '更新内置'}</span>
        </Button>
      {/if}
      {/if}<EndpointRouteEditor showTrigger={section==='routes'} bind:this={routeEditor} bind:busy={routeBusy} disabled={busy} onChanged={() => load(false)} />
      {#if section==='sets'}
      <Button size="sm" onclick={openNew} disabled={busy}>
        <Plus class="h-3.5 w-3.5" />
        <span>新建</span>
      </Button>{/if}
    </div>
  </div>

  {#if section==='routes'}
    {#if loading}<div class="panel-empty">加载中…</div>{:else if loadError}<div class="error-banner" role="alert">{loadError}</div>{:else}
      {#if pageError}<div class="error-banner" role="alert">{pageError}</div>{/if}
      {#key routeListRevision}<EndpointRouteList {items} {busy} onEdit={item=>void routeEditor?.edit(item)} onToggle={item=>void updateCommonBinding(item,{enabled:!item.commonBinding?.enabled})} onRemove={requestRemove}/>{/key}
    {/if}
  {:else}
  <div class="common-injection-row">
    <div class="common-injection-copy">
      <span class="common-injection-title">公共规则</span>
      <span class="common-injection-hint">{assetItems.length} 个规则集 · {readyCount} 个可用 · {commonStatusCopy()}</span>
    </div>
    <Button variant="outline" size="sm" onclick={restoreRuleSource} disabled={commonSaving || !isLocallyEdited(profileSnapshot, 'routing.injectCommonRules')}>恢复配置值</Button>
    <Switch
      checked={commonStatus?.enabled ?? false}
      onCheckedChange={toggleCommonInjection}
      disabled={loading || commonSaving}
      aria-label="在规则模式下注入公共规则"
    />
  </div>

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
        <Button variant="outline" size="sm" onclick={() => load()}>重试</Button>
      </div>
    </div>
  {:else if assetItems.length === 0}
    <div class="panel-empty">
      <div class="empty-stack">
        <Database class="empty-icon h-9 w-9" />
        <span class="empty-title">还没有规则集</span>
        <span class="empty-hint">手动创建语义规则，或从独立规则源导入</span>
        <Button size="sm" onclick={openNew} disabled={busy}>
          <Plus class="h-3.5 w-3.5" />
          <span>新建规则集</span>
        </Button>
      </div>
    </div>
  {:else}
    <div class="list-scroll" class:card-view={viewMode === 'card'}>
      {#each assetItems as item (item.id)}
        <div class="list-row">
          <button data-slot="surface-button"
            type="button"
            class="row-main"
            onclick={() => openRuleSet(item)}
            disabled={busy}
            title={item.builtIn ? '查看内置规则详情' : '编辑规则'}
          >
            <div class="row-top">
              <span class="row-name">{item.name}</span>
              <Badge variant={item.artifact ? 'secondary' : 'outline'} class={item.artifact ? 'rule-status-ready' : ''}>
                {item.artifact ? '可用' : '待构建'}
              </Badge>
              <Badge variant="outline">{item.builtIn ? '内置' : item.source ? '外部来源' : '本地'}</Badge>
              {#if item.commonBinding?.enabled}
                <Badge variant="secondary">{typeof item.commonBinding.action === 'object' ? '端点路由' : '公共规则'}</Badge>
              {/if}
            </div>

            <div class="row-meta">
              {#if typeof item.commonBinding?.action === 'object'}<span>{item.commonBinding.profileId ? '指定配置' : '全局'}</span><span>·</span>{/if}
              {#if item.builtIn}
                <span>{item.artifact?.entryCount ?? 0} 条内置规则</span>
              {:else if item.source}
                <span>{item.artifact?.entryCount ?? 0} 条外部规则</span>
              {:else}
                <span>{item.editableRuleCount} 条本地规则</span>
                <span>→</span>
                <span>{item.artifact?.entryCount ?? 0} 个索引项</span>
              {/if}
              <span>·</span>
              <span>{formatBytes(item.artifact?.fileSize)}</span>
            </div>

            {#if item.source}
              <div class="source-line" title={item.source.url}>
                <span class="source-url">{item.source.url}</span>
                <span>·</span>
                <span>{formatDate(item.lastSyncAtUnixMs ?? item.sourceState.lastCheckedAtUnixMs)}</span>
                {#if item.sourceState.contentBytes}
                  <span>·</span>
                  <span>来源 {formatBytes(item.sourceState.contentBytes)}</span>
                {/if}
              </div>
            {/if}

            {#if item.lastError}
              <div class="row-error">同步失败，继续使用上一版 ZRS：{item.lastError}</div>
            {/if}
          </button>

          <div class="row-actions">
            <div class="common-binding" title={typeof item.commonBinding?.action === 'object' ? '规则模式下生效，不受公共规则注入开关控制' : '仅在公共规则总开关开启且处于规则模式时生效'}>
                <Switch
                  size="sm"
                  checked={item.commonBinding?.enabled ?? false}
                  onCheckedChange={() => updateCommonBinding(item, { enabled: !(item.commonBinding?.enabled ?? false) })}
                  disabled={busy || !item.artifact}
                  aria-label={typeof item.commonBinding?.action === 'object' ? `启用 ${item.name}` : `将 ${item.name} 用作公共规则`}
                />
                <FieldSelect
                  class="w-[116px]"
                  value={typeof item.commonBinding?.action === 'object' ? `endpoint:${item.commonBinding.action.endpoint}` : item.commonBinding?.action ?? 'final'}
                  onValueChange={(value) => updateCommonBinding(item, { action: value.startsWith('endpoint:') ? {endpoint: value.slice(9)} : value as CommonRuleAction })}
                  disabled={busy || !item.commonBinding?.enabled}
                  aria-label="匹配动作"
                  options={[
                    { value: 'final', label: '沿用最终路由' },
                    { value: 'proxy', label: '代理' },
                    { value: 'direct', label: '直连' },
                    { value: 'reject', label: '拒绝' },
                    ...endpointTags.map(tag => ({value: `endpoint:${tag}`, label: `端点 · ${tag}`})),
                  ]}
                />
                <Input
                  class="w-14 font-mono"
                  type="number"
                  min="0"
                  value={item.commonBinding?.order ?? items.indexOf(item) * 10}
                  onchange={(event) => updateCommonBinding(item, { order: Number(event.currentTarget.value) })}
                  disabled={busy || !item.commonBinding?.enabled}
                  aria-label={typeof item.commonBinding?.action === 'object' ? '路由规则顺序' : '公共规则顺序'}
                  title="数值越小越优先"
                />
            </div>
            {#if item.source}
              <Button
                variant="ghost"
                size="icon-sm"
                onclick={(event) => {
                  event.stopPropagation();
                  update(item.id);
                }}
                disabled={busy}
                title="下载并重建"
                aria-label="下载并重建"
              >
                <RefreshCw class={`h-3.5 w-3.5 ${updatingId === item.id ? 'spin' : ''}`} />
              </Button>
            {/if}
            {#if !item.builtIn}
              <Button
                variant="ghost"
                size="icon-sm"
                class="delete-button"
                onclick={(event) => {
                  event.stopPropagation();
                  requestRemove(item);
                }}
                disabled={busy}
                title="删除"
                aria-label="删除"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </Button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}
  {/if}
</div>

<DraggableModal
  title={editingId ? '编辑规则集' : '新建规则集'}
  description="规则会保存为 Zero Rule IR，并在保存或同步后构建、校验 ZRS 产物。"
  open={showEditor}
  onClose={closeEditor}
  closeDisabled={saving}
  width="min(720px, 92vw)"
>
  <div class="form-item">
    <span class="form-label">名称 <span class="required">*</span></span>
    <div class="form-input-wrap">
      <Input bind:value={name} placeholder="例如：AI 服务、局域网直连" disabled={saving} />
    </div>
  </div>

  {#if !editingId}
    <div class="form-item">
      <span class="form-label">创建方式</span>
      <div class="form-input-wrap">
        <SegmentedControl.Root
          value={mode}
          onValueChange={(value) => mode = value as 'visual' | 'subscription'}
          disabled={saving}
          aria-label="创建方式"
        >
          <SegmentedControl.Item value="visual">
            手动创建
          </SegmentedControl.Item>
          <SegmentedControl.Item value="subscription">
            外部导入
          </SegmentedControl.Item>
        </SegmentedControl.Root>
      </div>
    </div>
  {/if}

  {#if mode === 'subscription'}
    <div class="form-item">
      <span class="form-label">规则源地址 <span class="required">*</span></span>
      <div class="form-input-wrap">
        <Input bind:value={sourceUrl} placeholder="https://example.com/rules.yaml" disabled={saving} />
      </div>
    </div>

    <div class="form-row">
      <div class="form-item">
        <span class="form-label">来源格式</span>
        <div class="form-input-wrap">
          <FieldSelect value={sourceFormat} onValueChange={(value) => sourceFormat = value as typeof sourceFormat} disabled={saving} aria-label="来源格式"
            options={[
              { value: 'auto', label: '自动识别' },
              { value: 'zero-rule-ir-v1', label: 'Zero Rule IR v1' },
              { value: 'clash-classical-yaml', label: 'Clash Classical YAML' },
            ]}
          />
        </div>
      </div>
      <div class="form-item">
        <span class="form-label">自动更新</span>
        <div class="form-input-wrap">
          <FieldSelect value={String(updateIntervalSecs)} onValueChange={(value) => updateIntervalSecs = Number(value)} disabled={saving} aria-label="自动更新"
            options={[
              { value: '0', label: '手动' },
              { value: '3600', label: '每小时' },
              { value: '21600', label: '每 6 小时' },
              { value: '86400', label: '每天' },
            ]}
          />
        </div>
      </div>
    </div>

    <div class="form-item">
      <span class="form-label">User-Agent</span>
      <div class="form-input-wrap">
        <Input bind:value={userAgent} placeholder="留空使用客户端默认值" disabled={saving} />
        <div class="form-hint">来源格式仅用于下载转换，导入后统一呈现为五种内核语义。</div>
      </div>
    </div>
  {:else}
    <div class="rules-section">
      <div class="rules-section-header">
        <div>
          <div class="section-title">语义规则</div>
          <div class="form-hint">空值不会保存；域名和 CIDR 会在构建时进行严格校验。</div>
        </div>
        <Button variant="outline" size="sm" onclick={addRule} disabled={saving}>
          <Plus class="h-3.5 w-3.5" />
          <span>添加规则</span>
        </Button>
      </div>

      <div class="rule-list">
        {#each rules as rule, index (index)}
          <div class="rule-row">
            <FieldSelect
              value={rule.type}
              onValueChange={(value) => setRuleType(index, value as ZeroRuleType)}
              disabled={saving}
              aria-label="规则类型"
              options={RULE_TYPES}
            />
            <Input
              value={rule.value}
              oninput={(event) => setRuleValue(index, event.currentTarget.value)}
              placeholder={placeholder(rule.type)}
              disabled={saving}
              aria-label="规则值"
            />
            <Button
              variant="ghost"
              size="icon-sm"
              class="delete-button"
              onclick={() => removeRule(index)}
              disabled={saving}
              aria-label="删除规则"
              title="删除规则"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </Button>
          </div>
        {/each}
      </div>
    </div>

    {#if sourceUrl}
      <label class="retain-source">
        <Choice class="mt-0.5" type="checkbox" bind:checked={retainSource} disabled={saving} />
        <span>保留外部来源；下次同步会用远程内容覆盖当前规则</span>
      </label>
    {/if}
  {/if}

  {#if editorError}
    <div class="error-banner modal-error" role="alert">
      <AlertTriangle class="h-3.5 w-3.5" />
      <span>{editorError}</span>
    </div>
  {/if}

  {#snippet footer()}
    <Button variant="outline" onclick={closeEditor} disabled={saving}>取消</Button>
    <Button onclick={save} disabled={!canSave}>
      {saving ? '构建并保存中...' : mode === 'subscription' ? (editingId ? '更新来源并重建' : '导入并构建') : '保存并构建'}
    </Button>
  {/snippet}
</DraggableModal>

<DraggableModal
  title={builtinDetails?.name ?? '内置规则集'}
  description="内置规则以只读 ZRS 产物随应用提供；可查看版本与来源，但不能直接编辑或删除。"
  open={builtinDetails !== null}
  onClose={closeBuiltinDetails}
  width="min(680px, 92vw)"
>
  {#if builtinDetails}
    <div class="builtin-details">
      <div class="builtin-stat-grid">
        <div class="builtin-stat">
          <span class="builtin-stat-label">规则条目</span>
          <span class="builtin-stat-value">{builtinDetails.artifact?.entryCount ?? 0}</span>
        </div>
        <div class="builtin-stat">
          <span class="builtin-stat-label">产物大小</span>
          <span class="builtin-stat-value">{formatBytes(builtinDetails.artifact?.fileSize)}</span>
        </div>
        <div class="builtin-stat">
          <span class="builtin-stat-label">ZRS 版本</span>
          <span class="builtin-stat-value">
            {builtinDetails.artifact
              ? `${builtinDetails.artifact.majorVersion}.${builtinDetails.artifact.minorVersion}`
              : '—'}
          </span>
        </div>
        <div class="builtin-stat">
          <span class="builtin-stat-label">CRC32</span>
          <span class="builtin-stat-value mono">
            {builtinDetails.artifact
              ? builtinDetails.artifact.checksum.toString(16).padStart(8, '0')
              : '—'}
          </span>
        </div>
      </div>

      {#if builtinDetails.provenance}
        <dl class="builtin-provenance">
          <div>
            <dt>来源仓库</dt>
            <dd class="mono">{builtinDetails.provenance.repository}</dd>
          </div>
          <div>
            <dt>固定提交</dt>
            <dd class="mono">{builtinDetails.provenance.revision}</dd>
          </div>
          <div>
            <dt>许可证</dt>
            <dd>{builtinDetails.provenance.license}</dd>
          </div>
          <div>
            <dt>源文件 SHA-256</dt>
            <dd class="mono">{builtinDetails.provenance.sourceSha256}</dd>
          </div>
          <div>
            <dt>语义规则 SHA-256</dt>
            <dd class="mono">{builtinDetails.provenance.irSha256}</dd>
          </div>
        </dl>

        <div class="builtin-source-note">
          完整规则内容保存在固定提交对应的上游源文件中。打开后可直接搜索域名或 CIDR。
        </div>
      {/if}

      {#if builtinDetailsError}
        <div class="error-banner modal-error" role="alert">
          <AlertTriangle class="h-3.5 w-3.5" />
          <span>{builtinDetailsError}</span>
        </div>
      {/if}
    </div>
  {/if}

  {#snippet footer()}
    <Button variant="outline" onclick={closeBuiltinDetails}>关闭</Button>
    <Button
      onclick={openBuiltinSource}
      disabled={!builtinDetails?.provenance?.sourceUrl}
    >
      <ExternalLink class="h-3.5 w-3.5" />
      <span>查看原始规则内容</span>
    </Button>
  {/snippet}
</DraggableModal>

<DraggableModal
  title={typeof pendingDelete?.commonBinding?.action==='object'?'删除路由规则':'删除规则集'}
  description={typeof pendingDelete?.commonBinding?.action==='object'?'删除后将停止使用此分流规则。':'删除此规则集及其订阅关联。'}
  open={pendingDelete !== null}
  onClose={cancelRemove}
  closeDisabled={deletingId !== null}
  width="min(440px, 90vw)"
>
  <div class="delete-confirmation">
    <div class="delete-confirmation-icon">
      <AlertTriangle class="h-5 w-5" />
    </div>
    <div class="delete-confirmation-copy">
      <span class="delete-confirmation-title">确定删除“{pendingDelete?.name}”吗？</span>
      <span>{typeof pendingDelete?.commonBinding?.action==='object'?'仅删除此路由规则，端点配置将保留。':'删除后，引用该规则集的配置可能无法继续正常工作。'}</span>
    </div>
  </div>

  {#if deleteError}
    <div class="error-banner modal-error" role="alert">
      <AlertTriangle class="h-3.5 w-3.5" />
      <span>{deleteError}</span>
    </div>
  {/if}

  {#snippet footer()}
    <Button variant="outline" onclick={cancelRemove} disabled={deletingId !== null}>取消</Button>
    <Button variant="destructive" onclick={confirmRemove} disabled={deletingId !== null}>
      {deletingId ? '删除中...' : '确认删除'}
    </Button>
  {/snippet}
</DraggableModal>

<style>
  .rules-root {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .panel-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 11px 14px 10px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
    min-height: 54px;
  }

  .panel-title-group {
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 2px;
  }


  .header-actions,
  .row-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .common-injection-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    background: color-mix(in srgb, var(--card) 94%, var(--accent));
    flex-shrink: 0;
  }

  .common-injection-copy {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .common-injection-title {
    color: var(--foreground);
    font-size: 12px;
    font-weight: 600;
  }

  .common-injection-hint {
    color: var(--muted-foreground);
    font-size: 10.5px;
  }

  .error-banner {
    display: flex;
    align-items: flex-start;
    gap: 7px;
    padding: 8px 14px;
    border-bottom: 1px solid color-mix(in srgb, var(--destructive) 18%, var(--border));
    background: color-mix(in srgb, var(--destructive) 8%, transparent);
    color: var(--destructive);
    font-size: 11px;
    flex-shrink: 0;
  }

  .modal-error {
    border: 1px solid color-mix(in srgb, var(--destructive) 22%, var(--border));
    border-radius: 7px;
  }

  .builtin-details {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .builtin-stat-grid {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 8px;
  }

  .builtin-stat {
    min-width: 0;
    padding: 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: color-mix(in srgb, var(--muted) 55%, transparent);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .builtin-stat-label,
  .builtin-provenance dt {
    color: var(--muted-foreground);
    font-size: 10.5px;
  }

  .builtin-stat-value {
    color: var(--foreground);
    font-size: 12px;
    font-weight: 600;
  }

  .builtin-provenance {
    margin: 0;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
  }

  .builtin-provenance > div {
    min-width: 0;
    padding: 8px 10px;
    display: grid;
    grid-template-columns: 120px minmax(0, 1fr);
    gap: 12px;
    align-items: start;
  }

  .builtin-provenance > div + div {
    border-top: 1px solid var(--border);
  }

  .builtin-provenance dt,
  .builtin-provenance dd {
    margin: 0;
  }

  .builtin-provenance dd {
    min-width: 0;
    color: var(--foreground);
    font-size: 10.5px;
    overflow-wrap: anywhere;
  }

  .builtin-source-note {
    color: var(--muted-foreground);
    font-size: 10.5px;
    line-height: 1.6;
  }

  @media (max-width: 620px) {
    .builtin-stat-grid {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }

    .builtin-provenance > div {
      grid-template-columns: 1fr;
      gap: 3px;
    }
  }

  .panel-empty {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--muted-foreground);
    font-size: 12px;
  }

  .empty-stack {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    text-align: center;
  }

  :global(.empty-icon) { opacity: 0.28; }

  .empty-title {
    color: var(--foreground);
    font-size: 13px;
    font-weight: 600;
  }

  .empty-hint {
    margin-top: -3px;
    font-size: 11px;
    opacity: 0.75;
  }

  .error-empty {
    max-width: 440px;
    color: var(--destructive);
  }

  .list-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0;
  }

  .list-scroll.card-view {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(290px, 1fr));
    align-content: start;
    gap: 10px;
    padding: 10px;
  }

  .list-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 11px 14px;
    border-bottom: 1px solid var(--border);
    transition: background 0.12s ease, border-color 0.12s ease;
  }

  .list-row:hover,
  .list-row:focus-within {
    background: color-mix(in srgb, var(--foreground) 3%, var(--card));
  }

  :global(.rule-status-ready) {
    background: color-mix(in srgb, var(--success) 12%, var(--card));
    color: var(--success);
    border-color: color-mix(in srgb, var(--success) 24%, transparent);
  }

  .card-view .list-row {
    align-items: flex-start;
    min-height: 158px;
    padding: 13px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: color-mix(in srgb, var(--card) 94%, var(--muted));
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.04);
  }

  .card-view .list-row:hover,
  .card-view .list-row:focus-within {
    background: var(--card);
    border-color: color-mix(in srgb, var(--primary) 26%, var(--border));
    box-shadow: 0 5px 16px rgba(0, 0, 0, 0.07);
  }

  .card-view .row-main {
    align-self: stretch;
    min-height: 130px;
  }

  .card-view .row-top {
    padding-bottom: 3px;
  }

  .card-view .row-name {
    font-size: 13.5px;
  }

  .card-view .row-meta {
    padding: 7px 8px;
    border-radius: 6px;
    background: var(--muted);
  }

  .card-view .source-line {
    margin-top: auto;
    padding-top: 5px;
    flex-wrap: wrap;
  }

  .card-view .source-url {
    max-width: 100%;
    flex-basis: 100%;
  }

  .card-view .row-actions {
    margin: -4px -4px 0 0;
  }

  .common-binding {
    display: flex;
    align-items: center;
    gap: 6px;
    padding-right: 8px;
    border-right: 1px solid var(--border);
  }

  .common-binding:last-child {
    padding-right: 0;
    border-right: 0;
  }

  .card-view .common-binding {
    position: absolute;
    right: 10px;
    bottom: 10px;
    padding: 0;
    border: 0;
  }

  .card-view .list-row { position: relative; padding-bottom: 48px; }

  .row-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 0;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
    outline: none;
  }

  .row-main:disabled {
    cursor: wait;
    opacity: 0.65;
  }

  .row-top,
  .row-meta,
  .source-line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }

  .row-name {
    color: var(--foreground);
    font-size: 12.5px;
    font-weight: 600;
  }

  .row-meta,
  .source-line {
    color: var(--muted-foreground);
    font-size: 10.5px;
  }

  .mono { font-family: var(--font-mono); }

  .source-line { flex-wrap: nowrap; }

  .source-url {
    max-width: min(46vw, 430px);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .row-error {
    color: var(--destructive);
    font-size: 10.5px;
    line-height: 1.4;
  }

  :global(.delete-button:hover) {
    color: var(--destructive);
    background: color-mix(in srgb, var(--destructive) 10%, transparent);
  }

  .form-item {
    display: flex;
    align-items: flex-start;
    gap: 12px;
  }

  .delete-confirmation {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 4px 0;
  }

  .delete-confirmation-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 36px;
    height: 36px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--destructive) 10%, transparent);
    color: var(--destructive);
    flex-shrink: 0;
  }

  .delete-confirmation-copy {
    display: flex;
    flex-direction: column;
    gap: 4px;
    color: var(--muted-foreground);
    font-size: 11.5px;
    line-height: 1.5;
  }

  .delete-confirmation-title {
    color: var(--foreground);
    font-size: 12.5px;
    font-weight: 600;
  }

  .form-row {
    display: flex;
    gap: 12px;
  }

  .form-row .form-item { flex: 1; }

  .form-label {
    flex-shrink: 0;
    width: 76px;
    padding-top: 7px;
    color: var(--foreground);
    font-size: 12px;
    font-weight: 500;
    text-align: right;
  }

  .form-input-wrap {
    flex: 1;
    min-width: 0;
  }

  .required { color: var(--destructive); }

  .form-hint {
    margin-top: 4px;
    color: var(--muted-foreground);
    font-size: 10.5px;
    line-height: 1.45;
  }

  .rules-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    border: 1px solid var(--border);
    border-radius: 9px;
    background: var(--surface);
  }

  .rules-section-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }

  .section-title {
    color: var(--foreground);
    font-size: 12px;
    font-weight: 600;
  }

  .rule-list {
    max-height: 310px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-right: 2px;
  }

  .rule-row {
    display: grid;
    grid-template-columns: 150px minmax(0, 1fr) 32px;
    align-items: center;
    gap: 7px;
  }

  .retain-source {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-left: 88px;
    color: var(--muted-foreground);
    font-size: 11px;
    cursor: pointer;
  }

  :global(.spin) { animation: spin 0.8s linear infinite; }

  @keyframes spin {
    to { transform: rotate(360deg); }
  }

  @media (max-width: 700px) {
    .panel-header {
      align-items: flex-start;
      flex-direction: column;
      min-height: 100px;
    }

    .header-actions {
      width: 100%;
      flex-wrap: wrap;
    }

    .list-scroll.card-view {
      grid-template-columns: 1fr;
    }

    .form-row { flex-direction: column; }

    .rule-row { grid-template-columns: 120px minmax(0, 1fr) 32px; }

    .retain-source { padding-left: 0; }
  }
</style>
