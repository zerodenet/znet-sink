<script lang="ts">
  import { hasUnsafeInteger, parseEditorJson, unsafeIntegerMessage } from '$lib/features/configuration/editor-json';
  import { onMount, untrack } from 'svelte';
  import { mobilePlatform } from '$lib/features/mobile/platform.svelte';
  import { getNativeDocumentCapabilities, pickNativeDocument } from '$lib/services/native-documents';
  import NativeProfileExport from '$lib/components/mobile/NativeProfileExport.svelte';
  import { optionalMobileRoute, useMobileNavigation } from '$lib/features/mobile/context';
  import { getMobileLocationSnapshot } from '$lib/features/mobile/location-client';
  import { locationSnapshotMatches, sameLocationRead, type MobileLocationTarget } from '$lib/features/mobile/location';
  import { Textarea } from '$lib/components/ui/textarea';
  import { open as openFile } from '@tauri-apps/plugin-dialog';
  import { store } from '$lib/services/store.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { isUnknownConfigApply } from '$lib/services/apply-outcome';
  import { getAppConfig, getAppErrorMessage, guiValidateConfig } from '$lib/services/core';
  import { selectionFailure } from '$lib/services/subscription-outcome.svelte';
  import {
    createProxyConfig,
    getProxyConfig,
    importProxyConfig,
    listProxyConfigs,
    removeProxyConfig,
    setActiveProxyConfig,
    updateProxyConfig,
  } from '$lib/services/config';
  import type { ProxyConfig } from '$lib/types/domain';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import { AlertTriangle, FolderOpen, Plus, Search, Trash2 } from '@lucide/svelte';
  import DraggableModal from '$lib/components/DraggableModal.svelte';
  import * as Dialog from '$lib/components/ui/dialog';
  import * as toast from '$lib/services/toast.svelte';

  let {
    mobile = false,
    locationTarget,
    editorOnly = false,
    initialProfileId = null,
    onsaved,
    onclosed,
  }: {
    mobile?: boolean;
    locationTarget?: MobileLocationTarget;
    editorOnly?: boolean;
    initialProfileId?: string | null;
    onsaved?: () => Promise<void>;
    onclosed?: () => void;
  } = $props();

  const mobileNavigation = untrack(() => (mobile ? useMobileNavigation() : null));
  const routeOwner = untrack(() => optionalMobileRoute());

  let configs = $state<ProxyConfig[]>([]);
  let activeConfigId = $state<string | null>(null);
  let selectionGeneration = $state<number>();
  let deleteGeneration = $state<number>();
  let deletingActive = $state(false);
  let loading = $state(true);
  let loadError = $state<string | null>(null);
  let activatingId = $state<string | null>(null);
  let query = $state('');

  let showEditor = $state(false);
  let editingConfig = $state<ProxyConfig | null>(null);
  let editorTitle = $state('新建代理配置');
  let draftName = $state('');
  let draftJson = $state('');
  let originalName = $state('');
  let originalJson = $state('');
  let editorLoading = $state(false);
  let editorValidating = $state(false);
  let editorSaving = $state(false);
  let editorMessage = $state('');
  let editorError = $state('');
  let uncertainEdit = $state('');
  let discardEditor = $state(false);

  let deleteTarget = $state<ProxyConfig | null>(null);
  let replacementId = $state('');
  let deleting = $state(false);
  let deleteError = $state('');

  let nativeFilesAvailable = $state(false);
  let nativeFilesReason = $state('正在读取系统文件能力…');
  let locationConfirmed = $state(false);
  let locationError = $state<string | null>(null);
  let alive = true;
  let editorSequence = 0;
  let draftRevision = 0;

  function beginEditorRequest() {
    editorValidating = false;
    const sequence = ++editorSequence;
    return () => alive && showEditor && sequence === editorSequence;
  }

  let readSequence = 0;

  const nativeHost = $derived(mobilePlatform.runtimePlatform !== 'desktop');
  const readOnlyReason = $derived(
    editingConfig?.managedSource?.sealed
      ? '该配置为插件密封托管配置，不允许直接查看或编辑原始正文。'
      : null,
  );
  const unsafeContent = $derived(!readOnlyReason && hasUnsafeInteger(editingConfig?.content));
  const renameOnly = $derived(!!editingConfig && draftName !== originalName && draftJson === originalJson);
  const canSubmitBody = $derived(unsafeContent ? renameOnly : !!draftJson.trim());
  const dirty = $derived(draftName !== originalName || draftJson !== originalJson);
  const canEdit = $derived(store.isActionOperable('proxyConfig.upsert'));
  const canRemove = $derived(store.isActionOperable('proxyConfig.remove'));
  const busy = $derived(editorSaving || activatingId !== null || deleting);
  const filteredConfigs = $derived(
    configs.filter((item) =>
      [item.name, item.id, item.subscription?.url ?? ''].join(' ').toLowerCase().includes(query.trim().toLowerCase()),
    ),
  );
  const activeProfile = $derived(configs.find((item) => item.id === activeConfigId) ?? null);
  let replacementOptions = $state<{ value: string; label: string; revision: number }[]>([]);

  onMount(() => {
    if (editorOnly) {
      void openEditorFor(initialProfileId);
    }
    if (mobilePlatform.runtimePlatform !== 'desktop') {
      void getNativeDocumentCapabilities()
        .then((value) => {
          if (alive) {
            nativeFilesAvailable = value.available;
            nativeFilesReason = value.reason ?? '取消文件选择会保留草稿。';
          }
        })
        .catch(() => {
          if (alive) nativeFilesReason = '系统文件适配不可用，仍可粘贴 JSON。';
        });
    }
    return () => {
      alive = false;
      readSequence++;
    };
  });

  async function refresh() {
    const sequence = ++readSequence;
    loading = true;
    loadError = null;
    try {
      const target = locationTarget?.kind === 'profile' ? locationTarget : null;
      const before = target ? await getMobileLocationSnapshot().catch(() => null) : null;
      const [next, appConfig] = await Promise.all([listProxyConfigs(), getAppConfig()]);
      const after = target ? await getMobileLocationSnapshot().catch(() => null) : null;
      if (!alive || sequence !== readSequence) return;
      configs = next;
      activeConfigId = appConfig.activeProxyConfigId;
      selectionGeneration = appConfig.selectionGeneration;
      locationConfirmed =
        !target ||
        (!!before &&
          !!after &&
          sameLocationRead(before, after) &&
          locationSnapshotMatches(target, before) &&
          locationSnapshotMatches(target, after) &&
          (target.profileId === null || appConfig.activeProxyConfigId === target.profileId));
      locationError = target && !locationConfirmed ? '定位身份已变化；请浏览最新配置列表。' : null;
    } catch (error) {
      if (alive && sequence === readSequence) {
        loadError = getAppErrorMessage(error, '加载代理配置失败');
      }
    } finally {
      if (alive && sequence === readSequence) loading = false;
    }
  }

  async function openEditorFor(id: string | null) {
    const current = beginEditorRequest();
    showEditor = true;
    editorLoading = true;
    editorMessage = '';
    editorError = '';
    discardEditor = false;
    try {
      if (id) {
        const detail = await getProxyConfig(id);
        if (!current()) return;
        editingConfig = detail;
        uncertainEdit = '';
        editorTitle = detail.managedSource?.sealed ? '插件托管配置（只读）' : '编辑代理配置';
        draftName = detail.name;
        draftJson = !readOnlyReason && !unsafeContent && detail.content != null ? JSON.stringify(detail.content, null, 2) : '';
      } else {
        editingConfig = null;
        uncertainEdit = '';
        editorTitle = '新建代理配置';
        draftName = '';
        draftJson = '';
      }
      originalName = draftName;
      originalJson = draftJson;
    } catch (error) {
      if (current()) editorError = getAppErrorMessage(error, '读取配置内容失败');
    } finally {
      if (current()) editorLoading = false;
    }
  }

  function closeEditor() {
    if (editorSaving) return;
    if (dirty && !readOnlyReason) {
      discardEditor = true;
      return;
    }
    showEditor = false;
    onclosed?.();
  }

  function discardEditorDraft() {
    discardEditor = false;
    showEditor = false;
    onclosed?.();
  }

  async function chooseSourceFile() {
    const current = beginEditorRequest();
    const revision = draftRevision;
    function canImport() {
      if (!current()) return false;
      if (revision === draftRevision) return true;
      editorError = '草稿已变化，文件结果未写入；请保留修改后重新选择文件。';
      return false;
    }
    editorError = '';
    editorMessage = '';
    try {
      if (nativeHost) {
        const receipt = await pickNativeDocument('configuration');
        if (!current() || receipt.status === 'cancelled') return;
        if (receipt.status !== 'read' || receipt.content === null) {
          editorError = '读取系统文件失败';
          return;
        }
        if (!canImport()) return;
        draftJson = receipt.content;
        editorMessage = '已读取文件内容，保存后生效';
        return;
      }
      const selected = await openFile({ title: '选择代理配置文件', multiple: false, directory: false });
      if (typeof selected !== 'string' || !canImport()) return;
      if (!editingConfig) {
        const name = draftName.trim() || selected.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, '') || '导入配置';
        editorSaving = true;
        try {
          await importProxyConfig({ name, path: selected });
          await refresh();
          await onsaved?.();
          toast.success('已导入配置');
          showEditor = false;
          onclosed?.();
        } finally {
          editorSaving = false;
        }
      } else {
        editorMessage = '编辑已有配置时请直接粘贴 JSON 内容。';
      }
    } catch (error) {
      if (current()) editorError = getAppErrorMessage(error, '读取配置文件失败');
    }
  }

  async function validateDraft(format = false) {
    if (editorValidating || readOnlyReason || unsafeContent) return;
    const current = beginEditorRequest();
    const revision = draftRevision;
    editorValidating = true;
    editorError = '';
    editorMessage = '';
    try {
      const parsed = parseEditorJson(draftJson);
      await guiValidateConfig(parsed);
      if (!current() || revision !== draftRevision) return;
      if (format) {
        draftJson = JSON.stringify(parsed, null, 2);
      }
      editorMessage = format ? '校验通过并已格式化。' : '配置校验通过。';
    } catch (error) {
      if (!current() || revision !== draftRevision) return;
      editorError = getAppErrorMessage(error, '配置 JSON 格式或字段校验失败');
    } finally {
      if (current()) editorValidating = false;
    }
  }

  async function handleSave() {
    if (editorSaving || readOnlyReason || uncertainEdit) return;
    if (!draftName.trim()) {
      editorError = '请输入配置名称';
      return;
    }
    if (!canSubmitBody) {
      editorError = unsafeContent ? unsafeIntegerMessage : '请输入或导入 JSON 配置内容';
      return;
    }
    beginEditorRequest();
    editorSaving = true;
    editorError = '';
    editorMessage = '';
    try {
      if (editingConfig) {
        // Sending content counts as an edit on the host, even for a rename.
        await updateProxyConfig({
          id: editingConfig.id,
          expectedRevision: editingConfig.revision,
          name: draftName.trim(),
          ...(renameOnly ? {} : { content: parseEditorJson(draftJson) }),
        });
      } else {
        await createProxyConfig({
          name: draftName.trim(),
          content: parseEditorJson(draftJson),
        });
      }
      originalName = draftName;
      originalJson = draftJson;
      await refresh();
      await onsaved?.();
      toast.success(editingConfig ? '代理配置已更新' : '代理配置已创建');
      showEditor = false;
      onclosed?.();
    } catch (error) {
      editorError = getAppErrorMessage(error, '保存代理配置失败');
      if (isUnknownConfigApply(error)) uncertainEdit = editorError;
    } finally {
      editorSaving = false;
    }
  }

  async function handleSetActive(id: string) {
    if (!canEdit || busy) return;
    activatingId = id;
    try {
      await setActiveProxyConfig(id).catch(error => { throw new Error(selectionFailure(error)); });
      await refresh();
      await guiState.refreshNodeStateAfterConfigChange();
    } catch (error) {
      toast.error('配置或运行状态未确认，请刷新核对，不要重复提交。');
    } finally {
      activatingId = null;
    }
  }

  function requestRemove(profile: ProxyConfig) {
    if (!canRemove || busy) return;
    deleteTarget = profile;
    deletingActive = profile.id === activeConfigId;
    deleteGeneration = selectionGeneration;
    replacementOptions = configs.filter(item => item.id !== profile.id && item.content != null)
      .map(item => ({ value: item.id, label: item.name, revision: item.revision }));
    replacementId = '';
    deleteError = '';
  }

  async function confirmRemove() {
    if (!deleteTarget || deleting) return;
    deleting = true;
    deleteError = '';
    try {
      const target = deleteTarget;
      const isTargetActive = deletingActive;
      if (deleteGeneration == null || deleteGeneration !== selectionGeneration) throw { code: 'conflict' };
      await removeProxyConfig({
        id: target.id,
        expectedRevision: target.revision, expectedActive: isTargetActive,
        expectedSelectionGeneration: deleteGeneration,
        expectedReplacementRevision: replacementOptions.find(item => item.value === replacementId)?.revision,
        replacementId: isTargetActive && replacementId ? replacementId : null,
      });
      deleteTarget = null;
      await refresh();
      if (isTargetActive) {
        await guiState.refreshNodeStateAfterConfigChange();
      }
      toast.success('已删除配置');
    } catch (error) {
      deleteError = getAppErrorMessage(error, '删除配置失败');
    } finally {
      deleting = false;
    }
  }

  function formatDate(value: number) {
    return new Intl.DateTimeFormat('zh-CN', { dateStyle: 'medium', timeStyle: 'short' }).format(value);
  }

  function getSourceLabel(profile: ProxyConfig) {
    if (profile.managedSource) return '插件托管';
    if (profile.subscription) return '订阅配置';
    return '本地配置';
  }

  $effect(() => {
    void proxyConfigSignal.revision;
    if (!editorOnly) untrack(() => { void refresh(); });
  });
</script>

{#if !editorOnly}
  <div class="profiles-root animate-fade-in">
    {#if locationError}<p class="local-material-note" role="status">{locationError}</p>{/if}
    <div class="toolbar">
      <div class="toolbar-top">
        <div class="title-block">
          <div class="title">代理配置</div>
          <div class="subtitle">导入文件、粘贴 JSON 或同步订阅，统一管理每份独立配置。</div>
        </div>
        <div class="toolbar-meta">
          <span class="current-label">当前选择</span>
          <span class="current-name">{activeProfile?.name ?? '未设置'}</span>
          {#if canEdit}
            <Button size="sm" onclick={() => void openEditorFor(null)} disabled={loading || busy}>
              <Plus class="h-3.5 w-3.5" />
              <span>新建</span>
            </Button>
          {/if}
        </div>
      </div>
      <div class="toolbar-search">
        <span class="search-icon"><Search class="h-3.5 w-3.5" /></span>
        <Input bind:value={query} class="w-[260px] max-w-full pl-8" aria-label="搜索配置" placeholder="搜索名称、ID 或订阅地址" />
      </div>
    </div>

    <div class="list-shell">
      {#if loading}
        <div class="empty-state">加载中...</div>
      {:else if loadError}
        <div class="empty-state error-state" role="alert">
          <AlertTriangle class="h-5 w-5" />
          <div class="empty-title">代理配置加载失败</div>
          <div class="empty-desc">{loadError}</div>
          <Button variant="outline" onclick={refresh}>重试</Button>
        </div>
      {:else if filteredConfigs.length === 0}
        <div class="empty-state">
          <div class="empty-title">{query.trim() ? '没有匹配的代理配置' : '还没有代理配置'}</div>
          <div class="empty-desc">{query.trim() ? '请调整搜索关键词后重试。' : '新建后导入文件，或者直接粘贴 JSON。'}</div>
          {#if canEdit && !query.trim()}
            <Button onclick={() => void openEditorFor(null)} disabled={busy}>
              <Plus class="h-3.5 w-3.5" />
              <span>新建配置</span>
            </Button>
          {/if}
        </div>
      {:else}
        <div class="config-list">
          {#each filteredConfigs as config (config.id)}
            {@const isActive = config.id === activeConfigId}
            <div class="config-row" data-profile-id={config.id} class:location-target={locationConfirmed && locationTarget?.kind === 'profile' && locationTarget.profileId === config.id}>
              <button
                data-slot="surface-button"
                type="button"
                class="row-open"
                onclick={() => void openEditorFor(config.id)}
                disabled={busy}
                aria-label={config.managedSource?.sealed ? `插件托管配置 ${config.name}` : `编辑代理配置 ${config.name}`}
              >
                <div class="row-main">
                  <div class="row-top">
                    <div class="row-title">{config.name}</div>
                    {#if isActive}
                      <Badge variant="secondary">当前使用</Badge>
                    {:else}
                      <Badge variant="outline">未启用</Badge>
                    {/if}
                    <Badge variant="outline">{getSourceLabel(config)}</Badge>
                  </div>
                  <div class="row-meta">
                    <span class="mono">{config.id}</span>
                    <span>·</span>
                    <span>{formatDate(config.updatedAtUnixMs)}</span>
                    {#if config.content == null}
                      <span>·</span>
                      <span>待更新</span>
                    {/if}
                  </div>
                </div>
              </button>

              <div class="row-actions">
                {#if nativeFilesAvailable && !config.managedSource}
                  <NativeProfileExport profile={config} disabled={busy} />
                {/if}
                {#if canEdit && !isActive && config.content != null}
                  <Button variant="outline" size="sm" onclick={() => handleSetActive(config.id)} disabled={busy}>
                    {activatingId === config.id ? '切换中...' : '设为当前'}
                  </Button>
                {/if}
                {#if canRemove && !config.managedSource}
                  <Button variant="ghost" size="icon-sm" onclick={() => requestRemove(config)} disabled={busy} title="删除" aria-label="删除">
                    <Trash2 class="h-3.5 w-3.5" />
                  </Button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
{/if}

<DraggableModal
  title={editorTitle}
  description="直接编辑并校验代理配置 JSON；若为当前活动配置且内核运行中，保存后将通过统一流程应用。"
  open={showEditor}
  onClose={closeEditor}
  closeDisabled={editorSaving}
  width="min(680px, 94vw)"
>
  <div class="profile-editor-form">
    {#if editorLoading}
      <p role="status">正在读取配置内容…</p>
    {:else}
      {#if readOnlyReason}<p role="status" class="validation-row">{readOnlyReason}</p>{/if}
      <div class="form-item">
        <label class="form-label" for="profile-editor-name">名称 <span class="required">*</span></label>
        <div class="form-input-wrap">
          <Input id="profile-editor-name" aria-label="配置名称" bind:value={draftName} oninput={() => draftRevision++} placeholder="例如：香港节点、办公配置" disabled={editorSaving || !!readOnlyReason} />
        </div>
      </div>
      {#if !readOnlyReason && !editingConfig}
        <div class="form-item">
          <span class="form-label">导入文件</span>
          <div class="form-input-wrap">
            <Button variant="outline" onclick={chooseSourceFile} disabled={editorSaving || (nativeHost && !nativeFilesAvailable)}>
              <FolderOpen class="h-3.5 w-3.5" />
              <span>选择配置文件导入</span>
            </Button>
            <p class="form-hint">{nativeHost ? nativeFilesReason : '支持 Zero JSON 或 Clash YAML 配置文件。'}</p>
          </div>
        </div>
      {/if}
      {#if unsafeContent}
        <p role="status" class="validation-row">{unsafeIntegerMessage}仅可修改名称。</p>
      {:else if !readOnlyReason}
        <div class="form-item">
          <label class="form-label" for="profile-editor-json">JSON 内容</label>
          <div class="form-input-wrap">
            <Textarea
              id="profile-editor-json"
              aria-label="配置 JSON 原文"
              bind:value={draftJson}
              oninput={() => draftRevision++}
              class="font-mono min-h-80"
              placeholder="粘贴代理配置 JSON..."
              rows={16}
              disabled={editorSaving}
            />
          </div>
        </div>
      {/if}
      {#if editorMessage}<p role="status" class="form-hint">{editorMessage}</p>{/if}
      {#if editorError || uncertainEdit}<p role="alert" class="validation-row">{editorError || uncertainEdit}</p>{/if}
    {/if}
  </div>
  {#snippet footer()}
    <div class="profile-editor-footer">
      {#if editingConfig?.subscription?.enabled}
        <p class="overwrite-note">已开启订阅自动更新，下次拉取到新内容时会直接替换该配置正文。</p>
      {/if}
      <Button variant="outline" onclick={closeEditor} disabled={editorSaving}>关闭</Button>
      {#if !readOnlyReason && !editorLoading}
        <Button variant="outline" disabled={editorValidating || editorSaving || !draftJson.trim()} onclick={() => validateDraft(false)}>校验</Button>
        <Button variant="outline" disabled={editorValidating || editorSaving || !draftJson.trim()} onclick={() => validateDraft(true)}>校验并格式化</Button>
        <Button onclick={handleSave} disabled={editorSaving || !!uncertainEdit || !draftName.trim() || !canSubmitBody}>
          {editorSaving ? '保存中…' : '保存配置'}
        </Button>
      {/if}
    </div>
  {/snippet}
</DraggableModal>

<Dialog.Root open={deleteTarget !== null} onOpenChange={(open) => { if (!open && !deleting) deleteTarget = null; }}>
  <Dialog.Content>
    {#if deleteTarget}
      {@const isTargetActive = deletingActive}
      <Dialog.Header>
        <Dialog.Title>删除配置「{deleteTarget.name}」</Dialog.Title>
        <Dialog.Description>
          {#if isTargetActive}
            该配置当前正在使用。可以选择切换到其他可用配置，或不切换直接停止使用。
          {:else}
            该配置未处于活动状态，将直接删除（包括其订阅属性），不会影响当前运行中的配置。
          {/if}
        </Dialog.Description>
      </Dialog.Header>
      <Dialog.Body class="grid gap-3">
        {#if isTargetActive && replacementOptions.length > 0}
          <label class="grid gap-2">
            删除后切换到的配置（可选）
            <FieldSelect
              bind:value={replacementId}
              options={[{ value: '', label: '停止使用（不切换到其他配置）' }, ...replacementOptions]}
              disabled={deleting}
              aria-label="替代配置"
            />
          </label>
        {/if}
        {#if deleteError}<p role="alert" class="text-destructive text-xs">{deleteError}</p>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button variant="outline" disabled={deleting} onclick={() => (deleteTarget = null)}>取消</Button>
        <Button variant="destructive" disabled={deleting} onclick={confirmRemove}>
          {deleting ? '删除中…' : '确认删除'}
        </Button>
      </Dialog.Footer>
    {/if}
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={discardEditor}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>放弃未保存的修改？</Dialog.Title>
      <Dialog.Description>配置正文与名称尚未保存。放弃将关闭编辑器。</Dialog.Description>
    </Dialog.Header>
    <Dialog.Footer>
      <Button variant="outline" onclick={() => (discardEditor = false)}>继续编辑</Button>
      <Button variant="destructive" onclick={discardEditorDraft}>放弃修改</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  .profiles-root { height: 100%; min-height: 0; display: flex; flex-direction: column; gap: 12px; }
  .toolbar, .list-shell { border: 1px solid var(--border); border-radius: 10px; background: var(--card); }
  .toolbar { padding: 14px; display: flex; flex-direction: column; gap: 12px; }
  .toolbar-top { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; }
  .title-block { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .title { font-size: 13px; font-weight: 700; color: var(--foreground); }
  .subtitle, .form-hint { font-size: 11.5px; color: var(--muted-foreground); line-height: 1.5; }
  .toolbar-meta { display: flex; align-items: center; gap: 10px; }
  .current-label { font-size: 11px; color: var(--muted-foreground); }
  .current-name { font-size: 12.5px; font-weight: 700; color: var(--foreground); }
  .toolbar-search { position: relative; }
  .search-icon { position: absolute; left: 10px; top: 50%; transform: translateY(-50%); color: var(--muted-foreground); pointer-events: none; }
  .list-shell { flex: 1; min-height: 0; overflow: hidden; }
  .config-list { height: 100%; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; }
  .config-row { display: flex; align-items: stretch; gap: 12px; padding: 12px 14px; border-bottom: 1px solid var(--border); }
  .config-row.location-target { outline: 2px solid var(--ring); outline-offset: -2px; }
  .config-row:hover { background: var(--muted); }
  .config-row:last-child { border-bottom: 0; }
  .row-open { all: unset; flex: 1; min-width: 0; display: flex; cursor: pointer; border-radius: 6px; }
  .row-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 6px; }
  .row-top { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .row-title { font-size: 12.5px; font-weight: 700; color: var(--foreground); }
  .row-meta { display: flex; flex-wrap: wrap; gap: 8px; font-size: 11px; color: var(--muted-foreground); }
  .mono { font-family: var(--font-mono); }
  .row-actions { display: flex; align-items: center; gap: 8px; flex-shrink: 0; align-self: center; }
  .empty-state { min-height: 240px; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px; padding: 20px; text-align: center; color: var(--muted-foreground); }
  .empty-title { font-size: 13px; font-weight: 700; color: var(--foreground); }
  .empty-desc { font-size: 11.5px; line-height: 1.5; }
  .error-state { color: var(--destructive); }
  .local-material-note { margin: 8px 0; color: var(--muted-foreground); font-size: 0.85rem; }
  .profile-editor-form { display: grid; gap: 16px; min-width: 0; }
  .profile-editor-footer { display: flex; gap: 8px; flex-wrap: wrap; justify-content: flex-end; min-width: 0; }
  .overwrite-note { flex-basis: 100%; color: var(--muted-foreground); font-size: 12px; }
  .form-item { display: flex; align-items: flex-start; gap: 12px; }
  .form-label { flex-shrink: 0; width: 72px; padding-top: 7px; font-size: 12px; font-weight: 500; color: var(--foreground); text-align: right; }
  .form-input-wrap { flex: 1; min-width: 0; }
  .required { color: var(--destructive); }
  .validation-row { padding: 10px 12px; border-radius: 8px; background: rgba(245, 158, 11, 0.08); border: 1px solid rgba(245, 158, 11, 0.2); color: var(--destructive); font-size: 11.5px; }
</style>
