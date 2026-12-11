<script lang="ts">
  import { ArrowDown, ArrowUp, RotateCcw } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Switch } from '$lib/components/ui/switch';
  import * as Dialog from '$lib/components/ui/dialog';
  import {
    DEFAULT_OVERVIEW_WIDGETS,
    OVERVIEW_WIDGET_REGISTRY,
    getWidgetMeta,
    isSameWidgetOrder,
    type OverviewWidgetId,
    type OverviewWidgetMeta,
  } from '$lib/features/overview-widgets/registry';

  let {
    open = $bindable(false),
    widgets,
    pluginWidgets = [],
    saving = false,
    error = null,
    onSave,
  }: {
    open?: boolean;
    widgets: readonly OverviewWidgetId[];
    pluginWidgets?: readonly OverviewWidgetMeta[];
    saving?: boolean;
    error?: string | null;
    onSave: (next: OverviewWidgetId[]) => Promise<void> | void;
  } = $props();

  let draft = $state<OverviewWidgetId[]>([]);

  $effect(() => {
    if (open) {
      draft = [...widgets];
    }
  });

  const enabledSet = $derived(new Set(draft));
  const disabledBuiltinWidgets = $derived(
    OVERVIEW_WIDGET_REGISTRY.filter((meta) => !enabledSet.has(meta.id)),
  );
  const disabledPluginWidgets = $derived(
    pluginWidgets.filter((meta) => !enabledSet.has(meta.id)),
  );
  const dirty = $derived(!isSameWidgetOrder(draft, widgets));
  const isDefault = $derived(isSameWidgetOrder(draft, DEFAULT_OVERVIEW_WIDGETS));

  function toggleWidget(id: OverviewWidgetId, enabled: boolean) {
    if (enabled) {
      if (!draft.includes(id)) draft = [...draft, id];
    } else {
      draft = draft.filter((item) => item !== id);
    }
  }

  function moveWidget(index: number, delta: -1 | 1) {
    const target = index + delta;
    if (target < 0 || target >= draft.length) return;
    const next = [...draft];
    const [moved] = next.splice(index, 1);
    next.splice(target, 0, moved);
    draft = next;
  }

  function restoreDefaults() {
    draft = [...DEFAULT_OVERVIEW_WIDGETS];
  }

  async function handleSave() {
    await onSave([...draft]);
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Content class="max-w-[540px]">
    <Dialog.Header>
      <Dialog.Title>编辑概览仪表盘</Dialog.Title>
      <Dialog.Description>
        按需增减并排序观测组件，仅影响本地界面展示，不会修改代理配置或重连内核。
      </Dialog.Description>
    </Dialog.Header>

    <Dialog.Body>
      <div class="editor-section">
        <div class="section-head">
          <span>已启用组件（{draft.length}）</span>
          <span class="section-hint">使用上下按钮调整显示顺序</span>
        </div>

        {#if draft.length === 0}
          <p class="empty-hint">已关闭全部可选观测组件，概览将仅保留核心控制与告警栏。</p>
        {:else}
          <ul class="widget-list">
            {#each draft as id, idx (id)}
              {@const meta = getWidgetMeta(id, pluginWidgets)}
              <li class="widget-row">
                <div class="widget-info">
                  <div class="widget-title-row">
                    <strong>{meta.title}</strong>
                    <span class="tier-badge">
                      {meta.tier === 'plugin'
                        ? `插件 · ${meta.pluginWidget?.plugin_name ?? ''}`
                        : meta.tier === 'high'
                          ? '高频'
                          : '可选'}
                    </span>
                  </div>
                  <span>{meta.description}</span>
                </div>
                <div class="widget-controls">
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    disabled={saving || idx === 0}
                    onclick={() => moveWidget(idx, -1)}
                    aria-label={`上移 ${meta.title}`}
                  >
                    <ArrowUp size={13} />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    disabled={saving || idx === draft.length - 1}
                    onclick={() => moveWidget(idx, 1)}
                    aria-label={`下移 ${meta.title}`}
                  >
                    <ArrowDown size={13} />
                  </Button>
                  <Switch
                    checked={true}
                    disabled={saving}
                    onCheckedChange={(checked) => toggleWidget(id, checked)}
                    aria-label={`显示 ${meta.title}`}
                  />
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      </div>

      {#if disabledBuiltinWidgets.length > 0}
        <div class="editor-section">
          <div class="section-head">
            <span>可添加组件（{disabledBuiltinWidgets.length}）</span>
          </div>
          <ul class="widget-list">
            {#each disabledBuiltinWidgets as meta (meta.id)}
              <li class="widget-row muted-row">
                <div class="widget-info">
                  <div class="widget-title-row">
                    <strong>{meta.title}</strong>
                    <span class="tier-badge">{meta.tier === 'high' ? '高频' : '按需'}</span>
                  </div>
                  <span>{meta.description}</span>
                </div>
                <div class="widget-controls">
                  <Switch
                    checked={false}
                    disabled={saving}
                    onCheckedChange={(checked) => toggleWidget(meta.id, checked)}
                    aria-label={`显示 ${meta.title}`}
                  />
                </div>
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      {#if disabledPluginWidgets.length > 0}
        <div class="editor-section">
          <div class="section-head">
            <span>插件小组件（{disabledPluginWidgets.length}）</span>
            <span class="section-hint">由已启用插件提供，宿主原生渲染</span>
          </div>
          <ul class="widget-list">
            {#each disabledPluginWidgets as meta (meta.id)}
              <li class="widget-row muted-row">
                <div class="widget-info">
                  <div class="widget-title-row">
                    <strong>{meta.title}</strong>
                    <span class="tier-badge">插件 · {meta.pluginWidget?.plugin_name ?? ''}</span>
                  </div>
                  <span>{meta.description}</span>
                </div>
                <div class="widget-controls">
                  <Switch
                    checked={false}
                    disabled={saving}
                    onCheckedChange={(checked) => toggleWidget(meta.id, checked)}
                    aria-label={`显示 ${meta.title}`}
                  />
                </div>
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      {#if error}
        <p class="save-error" role="alert">{error}</p>
      {/if}
    </Dialog.Body>

    <Dialog.Footer class="editor-footer">
      <Button variant="ghost" size="sm" disabled={saving || isDefault} onclick={restoreDefaults}>
        <RotateCcw size={13} />恢复默认
      </Button>
      <div class="footer-right">
        <Button variant="outline" disabled={saving} onclick={() => open = false}>取消</Button>
        <Button disabled={saving || !dirty} onclick={handleSave}>
          {saving ? '保存中…' : '保存布局'}
        </Button>
      </div>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  .editor-section + .editor-section {
    margin-top: 16px;
  }
  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--foreground);
    margin-bottom: 8px;
  }
  .section-hint {
    font-size: 11px;
    font-weight: 400;
    color: var(--muted-foreground);
  }
  .empty-hint {
    margin: 0;
    padding: 12px;
    border-radius: 8px;
    border: 1px dashed var(--border);
    font-size: 11.5px;
    color: var(--muted-foreground);
    text-align: center;
  }
  .widget-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .widget-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--card);
  }
  .muted-row {
    background: color-mix(in srgb, var(--muted) 35%, var(--card));
  }
  .widget-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }
  .widget-title-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .widget-info strong {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
  }
  .widget-info > span {
    font-size: 11px;
    color: var(--muted-foreground);
  }
  .tier-badge {
    font-size: 10px;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--muted);
    color: var(--muted-foreground);
  }
  .widget-controls {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }
  .save-error {
    margin: 10px 0 0;
    font-size: 11.5px;
    color: var(--destructive);
  }
  :global(.editor-footer) {
    justify-content: space-between !important;
  }
  .footer-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
