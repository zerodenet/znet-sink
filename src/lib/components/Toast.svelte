<script lang="ts">
  import { CircleAlert, CircleCheck, Info, TriangleAlert, X } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { store } from '$lib/services/store.svelte';
  import { getToasts, dismissToast, type ToastType } from '$lib/services/toast.svelte';
  import { MAX_ACTIVE_TOASTS } from '$lib/services/toast-policy';

  const toasts = getToasts();
  const visibleToasts = $derived(Array.from(toasts.values()).slice(-MAX_ACTIVE_TOASTS));

  function getAccentColor(type: ToastType): string {
    switch (type) {
      case 'success': return 'var(--success)';
      case 'error': return 'var(--destructive)';
      case 'warning': return 'var(--warning)';
      case 'info': return 'var(--accent-foreground)';
    }
  }

  function getIconBg(type: ToastType): string {
    switch (type) {
      case 'success': return 'color-mix(in srgb, var(--success) 13%, transparent)';
      case 'error': return 'color-mix(in srgb, var(--destructive) 13%, transparent)';
      case 'warning': return 'color-mix(in srgb, var(--warning) 14%, transparent)';
      case 'info': return 'var(--accent)';
    }
  }

  function getLabel(type: ToastType): string {
    switch (type) {
      case 'success': return '成功';
      case 'error': return '错误';
      case 'warning': return '警告';
      case 'info': return '提示';
    }
  }

  function needsLogShortcut(type: ToastType): boolean {
    return type === 'error' || type === 'warning';
  }

  function openLogs(id: number) {
    dismissToast(id);
    store.isInitialized = true;
    store.activeTab = 'logs';
  }

  function runAction(toast: { id: number; action?: { run: () => void } }) {
    if (!toast.action) return openLogs(toast.id);
    dismissToast(toast.id);
    toast.action.run();
  }
</script>

{#if visibleToasts.length > 0}
  <div class="toast-container" aria-live="polite" aria-label="应用提示">
    {#each visibleToasts as toast (toast.id)}
      {@const showAction = Boolean(toast.action) || needsLogShortcut(toast.type)}
      <div
        class="toast-item"
        class:error={toast.type === 'error'}
        class:compact={!showAction}
        style="--toast-tone: {getAccentColor(toast.type)};"
        role={toast.type === 'error' ? 'alert' : 'status'}
      >
        <div
          class="toast-icon"
          style="background: {getIconBg(toast.type)}; color: var(--toast-tone);"
          aria-hidden="true"
        >
          {#if toast.type === 'warning'}
            <TriangleAlert size={14} strokeWidth={2} />
          {:else if toast.type === 'info'}
            <Info size={14} strokeWidth={2} />
          {:else if toast.type === 'error'}
            <CircleAlert size={14} strokeWidth={2} />
          {:else}
            <CircleCheck size={14} strokeWidth={2} />
          {/if}
        </div>

        <div class="toast-text">
          {#if needsLogShortcut(toast.type)}
            <div class="toast-heading">
              <span class="toast-label" style="color: var(--toast-tone);">{getLabel(toast.type)}</span>
              <span class="toast-recorded">已记录到日志</span>
            </div>
          {/if}
          <span class="toast-msg">{toast.message}</span>
        </div>

        <div class="toast-controls">
          {#if showAction}
            <Button
              variant="ghost"
              size="sm"
              class="toast-action-btn"
              type="button"
              onclick={() => runAction(toast)}
            >
              {toast.action?.label ?? '查看日志'}
            </Button>
          {/if}
          <Button
            variant="ghost"
            size="icon-xs"
            class="toast-close-btn"
            onclick={() => dismissToast(toast.id)}
            type="button"
            aria-label="关闭提示"
          >
            <X size={13} />
          </Button>
        </div>
      </div>
    {/each}
  </div>
{/if}

<style>
  .toast-container {
    position: absolute;
    top: calc(100% + 8px);
    left: 50%;
    z-index: 9999;
    width: fit-content;
    max-width: min(520px, calc(100vw - 32px));
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    pointer-events: none;
  }

  .toast-item {
    pointer-events: auto;
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    width: fit-content;
    min-width: min(300px, calc(100vw - 32px));
    max-width: 100%;
    min-height: 44px;
    padding: 9px 10px 9px 12px;
    background: color-mix(in srgb, var(--popover) 95%, transparent);
    border: 1px solid color-mix(in srgb, var(--toast-tone) 22%, var(--border));
    border-radius: 12px;
    box-shadow:
      0 12px 28px rgba(15, 23, 42, 0.12),
      0 2px 6px rgba(15, 23, 42, 0.06);
    animation: toast-in 0.24s cubic-bezier(0.16, 1, 0.3, 1);
    backdrop-filter: blur(12px);
    -webkit-backdrop-filter: blur(12px);
    transition: border-color 0.15s ease, box-shadow 0.15s ease;
  }

  .toast-item.compact {
    min-width: min(180px, calc(100vw - 32px));
    min-height: 38px;
    padding: 7px 9px 7px 11px;
  }

  .toast-item.error {
    border-color: color-mix(in srgb, var(--destructive) 32%, var(--border));
    box-shadow:
      0 12px 30px rgba(127, 29, 29, 0.14),
      0 2px 6px rgba(15, 23, 42, 0.08);
  }

  :global(.dark) .toast-item {
    background: color-mix(in srgb, var(--popover) 94%, transparent);
    box-shadow:
      0 14px 36px rgba(0, 0, 0, 0.48),
      0 0 0 0.5px rgba(255, 255, 255, 0.06);
  }

  .toast-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    border-radius: 999px;
    flex-shrink: 0;
  }

  .toast-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .toast-heading {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .toast-label {
    font-size: 11.5px;
    font-weight: 600;
    line-height: 1.2;
  }

  .toast-recorded {
    color: var(--muted-foreground);
    font-size: 10.5px;
    line-height: 1.2;
  }

  .toast-msg {
    max-height: 4.4em;
    overflow: auto;
    color: var(--foreground);
    font-size: 12.5px;
    font-weight: 500;
    line-height: 1.45;
    overflow-wrap: anywhere;
    user-select: text;
    white-space: normal;
  }

  .toast-controls {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
    margin-left: 2px;
  }

  :global(.toast-action-btn) {
    height: 26px;
    padding: 0 8px;
    border-radius: 7px;
    font-size: 11.5px;
    font-weight: 500;
    color: var(--accent-foreground);
    background: color-mix(in srgb, var(--accent) 65%, transparent);
  }

  :global(.toast-action-btn:hover:not(:disabled)) {
    background: var(--accent);
  }

  :global(.toast-close-btn) {
    color: var(--muted-foreground);
    border-radius: 7px;
  }

  :global(.toast-close-btn:hover:not(:disabled)) {
    color: var(--foreground);
  }

  @keyframes toast-in {
    from {
      opacity: 0;
      transform: translateY(-6px) scale(0.97);
    }
    to {
      opacity: 1;
      transform: translateY(0) scale(1);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .toast-item {
      animation: none;
    }
  }

  @media (max-width: 640px) {
    .toast-container {
      width: calc(100vw - 20px);
      max-width: calc(100vw - 20px);
    }

    .toast-item {
      width: 100%;
    }

    .toast-recorded {
      display: none;
    }
  }
</style>
