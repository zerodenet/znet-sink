<script lang="ts">
  import { Download, X } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { updater, formatBytes } from '$lib/services/updater.svelte';
  import { warning } from '$lib/services/toast.svelte';

  // Per-session dismissal — banner returns on next app start so users who
  // postpone still get reminded once per session without being nagged.
  let dismissed = $state(false);

  const visible = $derived((updater.updateAvailable || updater.downloading) && (!dismissed || updater.downloading));

  async function handleUpdate() {
    const ok = await updater.downloadAndInstall();
    if (!ok && updater.lastError) {
      warning(`更新失败: ${updater.lastError}`);
    }
  }
</script>

{#if visible}
  <div class="update-banner" role="status" aria-live="polite">
    <span class="update-icon" aria-hidden="true">
      <Download size={14} strokeWidth={2} />
    </span>
    <div class="update-content">
      {#if updater.downloading}
        <span class="update-label">下载更新中</span>
        <span class="update-progress-text">
          {updater.downloadLabel} · {updater.progressPct != null ? `${updater.progressPct}%` : '计算大小中'}
          <span class="update-bytes">
            · {formatBytes(updater.downloaded)}{updater.total != null ? ` / ${formatBytes(updater.total)}` : ''}
          </span>
        </span>
      {:else}
        <span class="update-label">发现新版本</span>
        <span class="update-version">v{updater.latestVersion}</span>
        <span class="update-current">（当前 v{updater.currentVersion}）</span>
      {/if}
    </div>
    <Button variant="default" size="sm"  onclick={handleUpdate} disabled={updater.busy || updater.restartRequired}>
      {updater.downloading ? '下载中…' : '立即更新'}
    </Button>
    {#if !updater.downloading}
      <Button variant="ghost" size="icon-sm"
        onclick={() => (dismissed = true)}
        title="本次启动不再提示"
        aria-label="关闭更新提示"
      >
        <X size={13} />
      </Button>
    {/if}
    {#if updater.downloading}
      <div class="update-progress-track" aria-hidden="true">
        <div
          class="update-progress-fill"
          class:indeterminate={updater.progressPct == null}
          style={updater.progressPct != null ? `width: ${updater.progressPct}%` : ''}
        ></div>
      </div>
    {/if}
  </div>
{/if}

<style>
  .update-banner {
    position: relative;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    padding: 9px 12px;
    border-radius: 10px;
    border: 1px solid color-mix(in srgb, var(--ring) 26%, var(--border));
    background: color-mix(in srgb, var(--accent) 55%, var(--card));
    flex-shrink: 0;
    overflow: hidden;
    width: 100%;
  }

  .update-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--ring) 14%, transparent);
    color: var(--accent-foreground);
    flex-shrink: 0;
  }

  .update-content {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 5px;
    flex: 1;
    min-width: 0;
    font-size: 12.5px;
  }

  .update-label {
    color: var(--foreground);
    font-weight: 600;
  }

  .update-version {
    font-family: var(--font-mono);
    font-weight: 600;
    color: var(--accent-foreground);
    font-variant-numeric: tabular-nums;
  }

  .update-current {
    font-size: 11px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }

  .update-progress-text {
    font-size: 12px;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    color: var(--foreground);
  }

  .update-bytes {
    color: var(--muted-foreground);
    font-size: 11px;
  }

  .update-progress-track {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 2px;
    background: color-mix(in srgb, var(--ring) 18%, transparent);
    overflow: hidden;
  }

  .update-progress-fill {
    height: 100%;
    background: var(--ring);
    transition: width 0.2s ease;
  }

  .update-progress-fill.indeterminate {
    width: 30%;
    animation: update-indeterminate 1.2s ease-in-out infinite;
  }

  @keyframes update-indeterminate {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(400%); }
  }

  @media (max-width: 640px) {
    .update-banner {
      gap: 8px;
      padding-right: 10px;
    }

    .update-content {
      width: 100%;
      order: 1;
    }

  }
</style>
