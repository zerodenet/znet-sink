<script lang="ts">
  import { editorBodyKey, hasUnsafeInteger, parseEditorJson, unsafeIntegerMessage } from '$lib/features/configuration/editor-json';
  import { onMount } from 'svelte';
  import { Textarea } from '$lib/components/ui/textarea';
  import { Button } from '$lib/components/ui/button';
  import { AlertTriangle, Check, Loader2, RefreshCcw, RotateCcw, Send } from '@lucide/svelte';
  import MobileSettingsDraftGuard from '$lib/components/mobile/MobileSettingsDraftGuard.svelte';
  import KernelSettingsTransfer from '$lib/components/settings/KernelSettingsTransfer.svelte';
  import { getAppConfig, getAppErrorMessage, guiValidateConfig } from '$lib/services/core';
  import { getProxyConfig, updateProxyConfig } from '$lib/services/config';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { isUnknownConfigApply } from '$lib/services/apply-outcome';
  import type { ProxyConfig } from '$lib/types/domain';

  let textareaRef: HTMLTextAreaElement | null = $state(null);
  let activeConfig = $state<ProxyConfig | null>(null);
  let originalJson = $state('');
  let draftJson = $state('');
  let loading = $state(true);
  let validating = $state(false);
  let saving = $state(false);
  let statusMessage = $state('');
  let errorMessage = $state('');
  let uncertainEdit = $state('');
  let uncertainBody = '';
  let refreshedAfterUnknown = $state(false);
  let staleDraft = $state(false);
  let confirmRefresh = $state(false);

  const readOnlyReason = $derived(
    activeConfig?.managedSource?.sealed
      ? '当前活动配置为插件密封托管配置，不允许直接查看或编辑原始 JSON。'
      : hasUnsafeInteger(activeConfig?.content) ? unsafeIntegerMessage : null,
  );
  const dirty = $derived(!readOnlyReason && draftJson !== originalJson);
  const busy = $derived(loading || validating || saving);
  const writeBlocked = $derived(staleDraft || (!!uncertainEdit && (!refreshedAfterUnknown || !dirty)));
  const warning = $derived(errorMessage || uncertainEdit || (staleDraft ? '活动配置可能已变化，原草稿保留，请刷新配置。' : ''));

  async function loadActive(force = false) {
    if (dirty && !force) {
      confirmRefresh = true;
      return;
    }
    confirmRefresh = false;
    loading = true;
    errorMessage = '';
    statusMessage = '';
    try {
      const appConfig = await getAppConfig();
      if (!appConfig.activeProxyConfigId) {
        uncertainEdit = '';
        staleDraft = false;
        uncertainBody = '';
        activeConfig = null;
        originalJson = '';
        draftJson = '';
        return;
      }
      const config = await getProxyConfig(appConfig.activeProxyConfigId);
      // A read verifies storage, not the outcome of the previous runtime request.
      if (config.id !== activeConfig?.id || config.managedSource?.sealed) {
        uncertainEdit = '';
        uncertainBody = '';
      }
      refreshedAfterUnknown = !!uncertainEdit;
      staleDraft = false;
      activeConfig = config;
      const formatted = !readOnlyReason && config.content != null ? JSON.stringify(config.content, null, 2) : '';
      originalJson = formatted;
      draftJson = formatted;
    } catch (error) {
      errorMessage = getAppErrorMessage(error, '加载当前活动配置失败');
    } finally {
      loading = false;
    }
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (e.key === 'Tab') {
      e.preventDefault();
      const textarea = textareaRef;
      if (!textarea) return;
      const start = textarea.selectionStart;
      const end = textarea.selectionEnd;
      const spaces = '  ';
      const newValue = textarea.value.substring(0, start) + spaces + textarea.value.substring(end);
      draftJson = newValue;
      requestAnimationFrame(() => {
        textarea.selectionStart = textarea.selectionEnd = start + 2;
      });
    }
  }

  function formatJson() {
    errorMessage = '';
    try {
      const parsed = parseEditorJson(draftJson);
      draftJson = JSON.stringify(parsed, null, 2);
      statusMessage = '已格式化 JSON';
    } catch (error) {
      errorMessage = getAppErrorMessage(error, 'JSON 格式无效');
    }
  }

  async function handleValidate() {
    if (busy || !activeConfig || readOnlyReason) return;
    validating = true;
    errorMessage = '';
    statusMessage = '';
    try {
      const parsed = parseEditorJson(draftJson);
      await guiValidateConfig(parsed);
      statusMessage = '配置结构校验通过';
    } catch (error) {
      errorMessage = getAppErrorMessage(error, '配置校验失败');
    } finally {
      validating = false;
    }
  }

  async function handleSaveAndApply() {
    if (busy || !activeConfig || readOnlyReason || writeBlocked) return;
    saving = true;
    let candidate: unknown;
    errorMessage = '';
    statusMessage = '';
    try {
      const parsed = parseEditorJson(draftJson);
      candidate = parsed;
      if (uncertainEdit && editorBodyKey(parsed) === uncertainBody) {
        errorMessage = uncertainEdit + '，不会重复提交相同的配置。';
        return;
      }
      const [updated, outcome] = await updateProxyConfig({
        id: activeConfig.id,
        expectedRevision: activeConfig.revision,
        content: parsed,
      });
      activeConfig = updated;
      uncertainEdit = '';
      uncertainBody = '';
      const formatted = !readOnlyReason && updated.content != null ? JSON.stringify(updated.content, null, 2) : '';
      originalJson = formatted;
      draftJson = formatted;
      statusMessage =
        outcome?.status === 'succeeded'
          ? '已保存并应用到内核'
          : '配置已保存，尚未应用到内核';
    } catch (error) {
      errorMessage = getAppErrorMessage(error, '保存或应用配置失败');
      if (isUnknownConfigApply(error)) {
        uncertainEdit = errorMessage;
        uncertainBody = editorBodyKey(candidate);
        refreshedAfterUnknown = false;
      }
    } finally {
      saving = false;
    }
  }

  function jsonLineCount(): number {
    return Math.max(draftJson.split('\n').length, 1);
  }

  onMount(() => {
    void loadActive(true);
    return proxyConfigSignal.onActiveChanged(() => {
      if (saving) return;
      if (dirty || uncertainEdit) staleDraft = true;
      else void loadActive(true);
    });
  });
</script>

<MobileSettingsDraftGuard {dirty} {busy} label="配置编辑器" onDiscard={() => { draftJson = originalJson; }} />

<div class="panel">
  <div class="header">
    <div class="heading">
      <div class="title-row">
        <span class="title">当前代理配置 JSON 编辑</span>
        {#if activeConfig}
          <span class="profile-chip">{activeConfig.name} · rev {activeConfig.revision}</span>
        {/if}
      </div>
      <div class="desc">直接编辑当前活动代理配置的正文 JSON，保存后经统一运行时通道校验并应用到内核。</div>
    </div>
    <div class="actions">
      <Button variant="ghost" size="icon-sm" onclick={() => loadActive(false)} disabled={busy} aria-label="刷新配置" title="刷新配置">
        <RefreshCcw class="h-3.5 w-3.5" />
      </Button>
    </div>
  </div>

  {#if confirmRefresh}
    <div role="alertdialog" aria-label="刷新来源确认" class="notice-banner warning">
      <p>刷新会放弃当前未保存的修改，是否继续？</p>
      <div class="banner-actions">
        <Button size="sm" variant="destructive" onclick={() => loadActive(true)}>放弃修改并刷新</Button>
        <Button size="sm" variant="outline" onclick={() => (confirmRefresh = false)}>继续编辑</Button>
      </div>
    </div>
  {/if}

  <div class="status-bar">
    <div class="status-left">
      {#if dirty}
        <span class="dirty-badge">未保存</span>
      {:else if statusMessage}
        <span class="status-badge success">{statusMessage}</span>
      {/if}
    </div>
    <div class="actions-bar">
      <Button variant="ghost" size="sm" onclick={formatJson} disabled={!draftJson || busy || !!readOnlyReason}>格式化</Button>
      {#if dirty}
        <Button variant="ghost" size="sm" onclick={() => { draftJson = originalJson; errorMessage = ''; }} disabled={busy}>
          <RotateCcw class="h-3.5 w-3.5" />撤销
        </Button>
      {/if}
      <Button variant="ghost" size="sm" onclick={handleValidate} disabled={!activeConfig || busy || !!readOnlyReason}>
        {#if validating}<Loader2 class="h-3.5 w-3.5 animate-spin" />{:else}<Check class="h-3.5 w-3.5" />{/if}校验
      </Button>
      <Button size="sm" onclick={handleSaveAndApply} disabled={!activeConfig || busy || !!readOnlyReason || writeBlocked}>
        {#if saving}<Loader2 class="h-3.5 w-3.5 animate-spin" />{:else}<Send class="h-3.5 w-3.5" />{/if}保存并应用
      </Button>
    </div>
  </div>

  {#if warning}
    <div class="error-panel" role="alert">
      <div class="error-title"><AlertTriangle class="h-3.5 w-3.5" /><span>{warning}</span></div>
    </div>
  {/if}

  {#if loading}
    <div class="empty-editor"><span class="empty-text">正在加载当前配置…</span></div>
  {:else if !activeConfig}
    <div class="empty-editor"><span class="empty-text">当前未选中任何活动代理配置，请先在「配置」页选择或添加。</span></div>
  {:else if readOnlyReason}
    <div class="empty-editor"><span class="empty-text">{readOnlyReason}</span></div>
  {:else}
    <div class="editor-container">
      <div class="line-numbers">
        {#each Array(jsonLineCount()) as _, i (i)}
          <div class="line-number">{i + 1}</div>
        {/each}
      </div>
      <Textarea
        bind:ref={textareaRef}
        class="font-mono flex-1 resize-none whitespace-pre border-0 rounded-none bg-transparent py-2.5 px-3 text-[11px] leading-[1.55] [tab-size:2]"
        spellcheck="false"
        aria-label="当前配置 JSON"
        bind:value={draftJson}
        onkeydown={handleKeyDown}
        disabled={busy}
        placeholder={'{}'}
      ></Textarea>
    </div>
  {/if}

  <KernelSettingsTransfer />
</div>

<style>
  .panel { min-width: 0; display: flex; flex-direction: column; gap: 10px; }
  .header { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; }
  .heading { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .title-row { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
  .title { font-size: 13px; font-weight: 700; color: var(--foreground); }
  .profile-chip { padding: 1px 7px; border-radius: 999px; background: var(--muted); color: var(--foreground); font-size: 10.5px; font-weight: 500; }
  .desc { font-size: 11px; color: var(--muted-foreground); line-height: 1.5; }
  .actions { display: flex; align-items: center; gap: 6px; flex-shrink: 0; }
  .status-bar { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 8px 10px; border: 1px solid var(--border); border-radius: var(--radius-lg); background: var(--surface); flex-wrap: wrap; }
  .status-left, .actions-bar { display: flex; align-items: center; gap: 6px; }
  .dirty-badge { font-size: 10.5px; color: var(--warning, #b45309); }
  .status-badge.success { font-size: 10.5px; color: var(--success, #16a34a); }
  .notice-banner { display: flex; flex-direction: column; gap: 8px; padding: 10px 12px; border: 1px solid var(--border); border-radius: var(--radius-md); font-size: 11.5px; }
  .notice-banner.warning { border-color: color-mix(in srgb, var(--warning, #f59e0b) 35%, var(--border)); background: color-mix(in srgb, var(--warning, #f59e0b) 6%, transparent); }
  .banner-actions { display: flex; gap: 6px; }
  .error-panel { padding: 9px 11px; border: 1px solid color-mix(in srgb, var(--destructive) 25%, transparent); border-radius: var(--radius-md); background: color-mix(in srgb, var(--destructive) 5%, transparent); }
  .error-title { display: flex; align-items: center; gap: 5px; font-size: 11px; font-weight: 600; color: var(--destructive); }
  .editor-container { display: flex; border: 1px solid var(--border); border-radius: var(--radius-lg); background: var(--card); min-height: 360px; max-height: 540px; overflow: auto; }
  .line-numbers { padding: 10px 8px; border-right: 1px solid var(--border); background: var(--muted); color: var(--muted-foreground); font-family: var(--font-mono); font-size: 11px; line-height: 1.55; text-align: right; user-select: none; }
  .empty-editor { display: flex; align-items: center; justify-content: center; min-height: 200px; border: 1px dashed var(--border); border-radius: var(--radius-lg); padding: 20px; }
  .empty-text { font-size: 12px; color: var(--muted-foreground); text-align: center; }
</style>
