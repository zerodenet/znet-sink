<script lang="ts">
  import { onMount } from 'svelte';
  import { AlertTriangle, CheckCircle2, Info, Package, ShieldAlert } from '@lucide/svelte';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Button } from '$lib/components/ui/button';
  import { Choice } from '$lib/components/ui/choice';
  import { optionalMobileNavigation, optionalMobileRoute } from '$lib/features/mobile/context';
  import { store } from '$lib/services/store.svelte';
  import { pluginUninstallSession as session } from '$lib/features/plugin-uninstall/session';
  import { itemStateLabel, resourceKindLabel, uninstallTime } from '$lib/features/plugin-uninstall/state';
  import type { PluginUninstallView } from '$lib/features/plugin-uninstall/types';

  let { open, pluginId, onClose, onChanged }: {
    open: boolean;
    pluginId: string | null;
    onClose: () => void;
    onChanged: () => Promise<void>;
  } = $props();

  const navigation = optionalMobileNavigation();
  const route = optionalMobileRoute();
  let view = $state<PluginUninstallView>(session.view);
  let closeReview = $state<'draft' | 'unknown' | null>(null);
  let closeNotice = $state<string | null>(null);
  let pendingNavigation: (() => void) | null = null;
  let wasOpen = false;
  let closing = false;

  const busy = $derived(['loading', 'submitting', 'checking'].includes(view.phase));
  const ownershipLabels: Record<string, string> = {
    'verified-package': '插件安装包',
    'exact-managed-source': '由此插件创建的订阅或配置',
    'verified-component': '插件运行组件',
    'publisher-namespace': '插件专属本地数据',
  };
  const current = $derived(view.status);
  const canSubmit = $derived(view.phase === 'review' && view.acknowledged && session.canExecute);
  const receiptComplete = $derived(
    current?.state === 'completed'
    && current.items.length > 0
    && current.items.every((item) => item.state === 'completed'),
  );

  function active() {
    return !navigation || !route || (navigation.activeTab === route.tab && navigation.current?.key === route.key);
  }

  $effect(() => {
    if (open && !wasOpen) {
      wasOpen = true;
      closing = false;
      closeNotice = null;
      if (pluginId) void session.open(pluginId);
      else void session.recent();
    }
    if (!open) wasOpen = false;
  });

  function closeNow() {
    closing = true;
    if (!view.operationId) session.cancelUnsubmitted();
    closeReview = null;
    closeNotice = null;
    onClose();
    const next = pendingNavigation;
    pendingNavigation = null;
    next?.();
  }

  function requestClose(next?: () => void) {
    if (closing) return;
    if (busy) {
      closeNotice = '卸载正在处理中，请稍候；不会中断当前操作。';
      pendingNavigation = null;
      return;
    }
    pendingNavigation = next ?? null;
    if (view.operationId && current?.state !== 'completed') {
      closeReview = 'unknown';
      return;
    }
    if (view.phase === 'review' && view.acknowledged) {
      closeReview = 'draft';
      return;
    }
    closeNow();
  }

  function cancelClose() {
    closeReview = null;
    pendingNavigation = null;
  }

  function escape(event: KeyboardEvent) {
    event.preventDefault();
    requestClose();
  }

  async function execute() {
    await session.execute();
    await onChanged();
  }

  async function check() {
    await session.check();
    await onChanged();
  }

  function goProfiles() {
    if (busy || view.operationId) return;
    session.cancelUnsubmitted();
    closing = true;
    onClose();
    if (navigation) navigation.open('profiles');
    else store.activeTab = 'profiles';
  }

  function recordStatusLabel(state: string): string {
    switch (state) {
      case 'completed': return '已完成';
      case 'residual': return '仍有剩余';
      case 'manual': return '需手动处理';
      default: return '待确认';
    }
  }

  onMount(() => {
    const stop = session.subscribe((value) => { view = value; });
    const removeGuard = navigation?.guardBeforeLeave((next) => {
      if (!open || closing || !active()) return true;
      requestClose(next);
      return false;
    });
    const visibility = () => { if (open) session.invalidateReview(); };
    document.addEventListener('visibilitychange', visibility);
    return () => {
      stop();
      removeGuard?.();
      document.removeEventListener('visibilitychange', visibility);
    };
  });
</script>

<Dialog.Root {open} onOpenChange={(value) => { if (!value) requestClose(); }}>
  <Dialog.Content
    class="plugin-uninstall-dialog"
    showCloseButton={false}
    onEscapeKeydown={escape}
    onInteractOutside={(event) => { event.preventDefault(); requestClose(); }}
  >
    <Dialog.Header>
      <Dialog.Title>{view.phase === 'records' ? '卸载记录' : '卸载插件'}</Dialog.Title>
      <Dialog.Description>
        {#if view.phase === 'records'}
          查看历史卸载操作的结果，如需核对可只读刷新状态。
        {:else if view.phase === 'result'}
          查看本次卸载的清理结果与保留范围。
        {:else}
          确认将清理的插件内容；你自行添加的配置和规则会被保留。
        {/if}
      </Dialog.Description>
    </Dialog.Header>

    <Dialog.Body>
      <div class="uninstall-body">
        {#if closeNotice}
          <div class="callout info" role="status"><Info size={15} /><span>{closeNotice}</span></div>
        {/if}

        {#if view.message}
          <div class="callout" class:warn={view.phase === 'error'} role="status">
            <span>{view.message}</span>
          </div>
        {/if}

        {#if view.phase === 'loading'}
          <p class="loading-text" role="status">正在读取卸载预览…</p>
        {/if}

        {#if view.phase === 'error'}
          <div class="callout danger" role="alert">
            <ShieldAlert size={15} />
            <div class="callout-copy">
              <strong>当前预览无法继续卸载</strong>
              <span>插件与现有数据未做改动，请重新加载预览后再确认。</span>
            </div>
          </div>
          {#if pluginId}
            <div class="inline-action">
              <Button variant="outline" size="sm" onclick={() => session.open(pluginId)}>重新加载卸载预览</Button>
            </div>
          {/if}
        {/if}

        {#if view.preview && !view.operationId && view.phase === 'review'}
          {@const preview = view.preview}
          <section class="plugin-banner" aria-label="卸载插件信息">
            <span class="plugin-badge-icon"><Package size={18} /></span>
            <div class="plugin-banner-copy">
              <div class="plugin-banner-title">
                <strong>{preview.pluginName}</strong>
                <span class="version-pill">{preview.version}</span>
              </div>
              <span class="muted-line">发布者：{preview.publisherId}</span>
            </div>
          </section>

          {#if preview.requiresManualSwitch || preview.activeProfile}
            <section class="callout warn" aria-label="当前配置与手动处理">
              <AlertTriangle size={16} />
              <div class="callout-copy">
                <strong>请先切换当前正在使用的配置</strong>
                {#if preview.activeProfile}
                  <p>当前活动配置「{preview.activeProfile.name}」由此插件托管。卸载不会自动切换配置或断开网络，请先手动切换后再卸载。</p>
                {/if}
                {#if preview.replacementCandidates.length}
                  <p class="sub-hint">可切换至以下已有配置：</p>
                  <ul class="compact-list">
                    {#each preview.replacementCandidates as candidate (candidate.id)}
                      <li>{candidate.name}</li>
                    {/each}
                  </ul>
                {:else}
                  <p class="sub-hint">暂无其他可用配置，请先在配置管理中添加并启用新配置。</p>
                {/if}
                <div class="inline-action">
                  <Button variant="outline" size="sm" onclick={goProfiles}>前往配置管理</Button>
                </div>
              </div>
            </section>
          {:else}
            <div class="callout safe">
              <CheckCircle2 size={15} />
              <span>不影响你当前正在使用的代理配置与网络连接。</span>
            </div>
          {/if}

          {#if preview.blockedReasons.length}
            <section class="callout danger" aria-label="暂无法卸载">
              <ShieldAlert size={16} />
              <div class="callout-copy">
                <strong>暂无法卸载</strong>
                <ul class="compact-list">
                  {#each preview.blockedReasons as reason}
                    <li>{reason}</li>
                  {/each}
                </ul>
              </div>
            </section>
          {/if}

          <section class="group-section" aria-label="将一起清理">
            <h3>将一起清理 · {preview.resources.length} 项</h3>
            <ul class="resource-list">
              {#each preview.resources as resource (resource.resourceId)}
                <li class="resource-item">
                  <div class="resource-head">
                    <strong>{resource.name}</strong>
                    <span class="kind-pill">{resourceKindLabel(resource.kind)}</span>
                  </div>
                  <span class="resource-sub">{ownershipLabels[resource.ownership] ?? '插件关联项'}</span>
                  {#if resource.dependencies.length}
                    <ul class="dep-list">
                      {#each resource.dependencies as dependency}
                        <li>{dependency}</li>
                      {/each}
                    </ul>
                  {/if}
                  {#if resource.protectedReason}
                    <p class="protected-alert" role="alert">受保护，无法清理：{resource.protectedReason}</p>
                  {/if}
                </li>
              {/each}
            </ul>
          </section>

          <section class="group-section preserved-box" aria-label="将保留的内容">
            <h3>以下内容会保留</h3>
            <ul class="compact-list">
              <li>你手动添加的本地配置、URL 订阅和路由规则（即使同名也会保留）</li>
              <li>已缓存的规则集文件及其他已安装插件</li>
            </ul>
          </section>

          <details class="tech-details">
            <summary>技术详情</summary>
            <dl class="tech-grid">
              <div><dt>插件 ID</dt><dd class="mono">{preview.pluginId}</dd></div>
              <div><dt>发布者指纹</dt><dd class="mono">{preview.publisherFingerprint}</dd></div>
              <div><dt>安装包摘要</dt><dd class="mono">{preview.packageDigest}</dd></div>
              <div><dt>预览有效期</dt><dd>{uninstallTime(preview.expiresAtUnixMs)}</dd></div>
              {#each preview.resources as resource (resource.resourceId)}
                <div><dt>{resource.kind}</dt><dd class="mono">{resource.resourceId}</dd></div>
              {/each}
            </dl>
            {#if preview.notice}<p class="tech-note">{preview.notice}</p>{/if}
          </details>

          <label class="uninstall-ack">
            <Choice
              type="checkbox"
              checked={view.acknowledged}
              disabled={!preview.canExecute || preview.requiresManualSwitch || preview.blockedReasons.length > 0 || preview.resources.some((r) => r.protectedReason !== null)}
              onchange={(event) => session.acknowledge(event.currentTarget.checked)}
              aria-label="确认卸载插件并清理以上内容"
            />
            <span>我已了解以上清理范围，确认卸载此插件</span>
          </label>
        {/if}

        {#if current && view.phase !== 'records' && view.operationId}
          <section class="result-summary" aria-label="卸载结果">
            <div class="plugin-banner">
              <span class="plugin-badge-icon"><Package size={18} /></span>
              <div class="plugin-banner-copy">
                <div class="plugin-banner-title">
                  <strong>{current.pluginName}</strong>
                  <span class="version-pill">{current.version}</span>
                </div>
                <span class="muted-line">开始：{uninstallTime(current.startedAtUnixMs)}{current.finishedAtUnixMs ? ` · 完成：${uninstallTime(current.finishedAtUnixMs)}` : ''}</span>
              </div>
            </div>

            {#if receiptComplete}
              <div class="callout safe" role="status">
                <CheckCircle2 size={16} />
                <div class="callout-copy">
                  <strong>插件已卸载</strong>
                  <span>以上关联内容已清理完毕，你手动添加的配置和规则已保留。</span>
                </div>
              </div>
            {:else}
              <div class="callout warn" role="status">
                <AlertTriangle size={16} />
                <div class="callout-copy">
                  <strong>
                    {current.state === 'executing'
                      ? '正在卸载中'
                      : current.state === 'residual'
                        ? '部分内容已清理，仍有剩余项'
                        : current.state === 'manual'
                          ? '部分项目需要手动处理'
                          : '卸载结果尚未确认'}
                  </strong>
                  <span>{current.reason || '不会自动重复卸载，请点击下方按钮重新核对状态。'}</span>
                </div>
              </div>
            {/if}
          </section>

          <section class="group-section" aria-label="清理明细">
            <h3>清理明细 · {current.items.length} 项</h3>
            <ul class="resource-list">
              {#each current.items as item (item.resourceId)}
                <li class="resource-item">
                  <div class="resource-head">
                    <strong>{item.name}</strong>
                    <span
                      class="state-pill"
                      class:done={item.state === 'completed'}
                      class:warn={item.state === 'residual' || item.state === 'manual' || item.state === 'unknown'}
                    >
                      {itemStateLabel[item.state]}
                    </span>
                  </div>
                  <span class="resource-sub">{resourceKindLabel(item.kind)}</span>
                  {#if item.reason}<p class="item-reason">{item.reason}</p>{/if}
                </li>
              {/each}
            </ul>
          </section>

          {#if !receiptComplete}
            <div class="inline-action">
              <Button variant="outline" size="sm" disabled={busy} onclick={check}>检查卸载结果</Button>
            </div>
          {/if}

          <details class="tech-details">
            <summary>技术详情与操作编号</summary>
            <dl class="tech-grid">
              <div><dt>操作编号</dt><dd class="mono">{current.operationId}</dd></div>
              <div><dt>插件 ID</dt><dd class="mono">{current.pluginId}</dd></div>
              <div><dt>安装包摘要</dt><dd class="mono">{current.packageDigest}</dd></div>
              {#each current.items as item (item.resourceId)}
                <div><dt>{item.kind}</dt><dd class="mono">{item.resourceId}</dd></div>
              {/each}
            </dl>
            {#if current.notice}<p class="tech-note">{current.notice}</p>{/if}
          </details>
        {/if}

        {#if view.phase === 'submitting' || view.phase === 'checking'}
          <p class="loading-text" role="status">
            {view.phase === 'submitting' ? '正在执行卸载，请稍候…' : '正在检查卸载结果…'}
          </p>
        {/if}

        {#if view.phase === 'records'}
          {#if view.recordsError}
            <div class="callout danger" role="alert"><ShieldAlert size={15} /><span>{view.recordsError}</span></div>
          {/if}
          {#if !view.records.length && !view.recordsError}
            <p class="empty-records">暂无历史卸载记录。</p>
          {/if}
          {#if view.records.length}
            <section class="records-section" aria-label="历史卸载记录">
              {#each view.records as record (record.operationId)}
                <button
                  data-slot="surface-button"
                  type="button"
                  class="record-item-btn"
                  onclick={() => session.showRecord(record.operationId)}
                >
                  <div class="record-head">
                    <strong>{record.pluginName} · {record.version}</strong>
                    <span class="state-pill" class:done={record.state === 'completed'} class:warn={record.state !== 'completed'}>
                      {recordStatusLabel(record.state)}
                    </span>
                  </div>
                  <span class="record-meta mono">{record.operationId}</span>
                </button>
              {/each}
            </section>
          {/if}
        {/if}
      </div>
    </Dialog.Body>

    <Dialog.Footer class="uninstall-footer">
      <Button variant="outline" disabled={busy} onclick={() => requestClose()}>关闭</Button>
      {#if view.phase !== 'records'}
        <Button variant="ghost" disabled={busy} onclick={() => session.recent()}>卸载记录</Button>
      {/if}
      {#if view.phase === 'review'}
        <Button variant="destructive" disabled={!canSubmit || busy} onclick={execute}>确认卸载</Button>
      {/if}
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={closeReview !== null} onOpenChange={(value) => { if (!value) cancelClose(); }}>
  <Dialog.Content class="plugin-uninstall-close" showCloseButton={false}>
    <Dialog.Header>
      <Dialog.Title>{closeReview === 'unknown' ? '暂时关闭窗口？' : '取消卸载？'}</Dialog.Title>
      <Dialog.Description>
        {#if closeReview === 'unknown'}
          卸载结果尚未确认，关闭仅会隐藏此窗口，不会中断或重试操作。之后可在“卸载记录”中继续核对。
        {:else}
          尚未执行卸载，关闭后插件和所有数据保持原状。
        {/if}
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Footer>
      <Button variant="outline" onclick={cancelClose}>继续查看</Button>
      <Button variant="outline" onclick={closeNow}>确认关闭</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  :global(.plugin-uninstall-dialog) {
    width: calc(100vw - 24px);
    max-width: 560px;
    max-height: calc(100dvh - env(safe-area-inset-top, 0px) - env(safe-area-inset-bottom, 0px) - 24px);
  }
  .uninstall-body {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    padding-bottom: 4px;
    overflow-wrap: anywhere;
  }
  .plugin-banner {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--card);
  }
  .plugin-badge-icon {
    flex: none;
    width: 34px;
    height: 34px;
    border-radius: 8px;
    display: grid;
    place-items: center;
    background: var(--muted);
    color: var(--muted-foreground);
  }
  .plugin-banner-copy {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .plugin-banner-title {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    font-size: 13.5px;
  }
  .version-pill, .kind-pill, .state-pill {
    display: inline-flex;
    align-items: center;
    padding: 1px 7px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 500;
    background: var(--muted);
    color: var(--muted-foreground);
    white-space: nowrap;
  }
  .state-pill.done {
    background: color-mix(in srgb, var(--success) 14%, transparent);
    color: var(--success);
  }
  .state-pill.warn {
    background: color-mix(in srgb, var(--warning) 16%, transparent);
    color: var(--warning);
  }
  .muted-line {
    font-size: 11.5px;
    color: var(--muted-foreground);
  }
  .callout {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 10px 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--muted);
    font-size: 12px;
    line-height: 1.5;
    color: var(--foreground);
  }
  .callout > :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .callout.safe {
    border-color: color-mix(in srgb, var(--success) 26%, var(--border));
    background: color-mix(in srgb, var(--success) 6%, var(--card));
  }
  .callout.safe > :global(svg) { color: var(--success); }
  .callout.warn {
    border-color: color-mix(in srgb, var(--warning) 35%, var(--border));
    background: color-mix(in srgb, var(--warning) 7%, var(--card));
  }
  .callout.warn > :global(svg) { color: var(--warning); }
  .callout.danger {
    border-color: color-mix(in srgb, var(--destructive) 30%, var(--border));
    background: color-mix(in srgb, var(--destructive) 7%, var(--card));
  }
  .callout.danger > :global(svg) { color: var(--destructive); }
  .callout-copy {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    flex: 1;
  }
  .callout-copy p { margin: 0; }
  .sub-hint { color: var(--muted-foreground); font-size: 11.5px; }
  .group-section {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .group-section h3 {
    margin: 0;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
  }
  .resource-list {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 9px;
    overflow: hidden;
    background: var(--card);
  }
  .resource-item {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 9px 11px;
    border-bottom: 1px solid var(--border);
  }
  .resource-item:last-child { border-bottom: none; }
  .resource-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 12.5px;
  }
  .resource-sub {
    font-size: 11.5px;
    color: var(--muted-foreground);
  }
  .dep-list, .compact-list {
    margin: 2px 0 0;
    padding-left: 16px;
    font-size: 11.5px;
    line-height: 1.5;
    color: var(--muted-foreground);
  }
  .preserved-box {
    padding: 9px 11px;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 45%, var(--card));
  }
  .protected-alert {
    margin: 4px 0 0;
    font-size: 11.5px;
    color: var(--destructive);
  }
  .item-reason {
    margin: 2px 0 0;
    font-size: 11.5px;
    color: var(--muted-foreground);
  }
  .tech-details {
    font-size: 11.5px;
    color: var(--muted-foreground);
  }
  .tech-details summary {
    cursor: pointer;
    user-select: none;
    padding: 4px 0;
    color: var(--muted-foreground);
  }
  .tech-grid {
    margin: 6px 0 0;
    padding: 8px 10px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--muted);
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .tech-grid div {
    display: grid;
    grid-template-columns: 7rem minmax(0, 1fr);
    gap: 8px;
    font-size: 11px;
  }
  .tech-grid dt { color: var(--muted-foreground); }
  .tech-grid dd { margin: 0; color: var(--foreground); overflow-wrap: anywhere; }
  .tech-note { margin: 6px 0 0; font-size: 11px; color: var(--muted-foreground); }
  .mono { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }
  .uninstall-ack {
    display: flex;
    gap: 9px;
    align-items: flex-start;
    padding: 8px 10px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--card);
    font-size: 12.5px;
    line-height: 1.45;
    cursor: pointer;
  }
  .uninstall-ack :global([data-slot='choice']) {
    margin-top: 2px;
  }
  .inline-action {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 4px;
  }
  .result-summary {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .records-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .record-item-btn {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px 12px;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--foreground);
    text-align: left;
    cursor: pointer;
    transition: border-color 0.14s ease, background-color 0.14s ease;
  }
  .record-item-btn:hover {
    border-color: color-mix(in srgb, var(--foreground) 20%, var(--border));
    background: var(--muted);
  }
  .record-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 12.5px;
  }
  .record-meta {
    font-size: 11px;
    color: var(--muted-foreground);
    overflow-wrap: anywhere;
  }
  .loading-text, .empty-records {
    margin: 8px 0;
    font-size: 12.5px;
    color: var(--muted-foreground);
  }
  :global(.uninstall-footer) {
    flex-wrap: wrap;
    gap: 8px;
  }
  :global(.plugin-uninstall-close) {
    max-width: calc(100vw - 24px);
    max-height: calc(100dvh - 24px);
    overflow: auto;
  }
  @media (max-width: 640px) {
    :global(.plugin-uninstall-dialog button:not([role="switch"]):not([data-slot="switch"])),
    :global(.plugin-uninstall-close button:not([role="switch"]):not([data-slot="switch"])) {
      min-height: 44px;
      white-space: normal;
    }
    .uninstall-ack {
      min-height: 44px;
      align-items: flex-start;
      padding: 10px;
    }
    .tech-details summary {
      min-height: 44px;
      display: flex;
      align-items: center;
    }
    .tech-grid div {
      grid-template-columns: minmax(0, 1fr);
      gap: 2px;
    }
  }
</style>
