<script lang="ts">
  import { onMount } from 'svelte';

  let {
    running,
    stale,
    startedAtUnixMs,
    fallback = '—',
  }: {
    running: boolean;
    stale: boolean;
    startedAtUnixMs?: number | null;
    fallback?: string;
  } = $props();

  let now = $state(Date.now());
  let disposed = false;

  function formatUptime(ms: number): string {
    const totalSeconds = Math.max(0, Math.floor(ms / 1000));
    const days = Math.floor(totalSeconds / 86_400);
    const hours = Math.floor((totalSeconds % 86_400) / 3_600);
    const minutes = Math.floor((totalSeconds % 3_600) / 60);
    const seconds = totalSeconds % 60;
    if (days > 0) return `${days} 天 ${hours} 小时`;
    if (hours > 0) return `${hours} 小时 ${minutes} 分`;
    if (minutes > 0) return `${minutes} 分`;
    return `${seconds} 秒`;
  }

  const label = $derived(
    !stale && running && startedAtUnixMs != null
      ? formatUptime(now - startedAtUnixMs)
      : fallback,
  );

  onMount(() => {
    let timer: number | null = null;
    const schedule = () => {
      if (disposed || document.visibilityState === 'hidden') return;
      const elapsed = startedAtUnixMs != null ? Math.max(0, Date.now() - startedAtUnixMs) : 0;
      const interval = !stale && running && startedAtUnixMs != null
        ? elapsed < 60_000
          ? 1_000
          : Math.max(1_000, 60_000 - (elapsed % 60_000) + 50)
        : 15_000;
      timer = window.setTimeout(() => {
        timer = null;
        if (disposed || document.visibilityState === 'hidden') return;
        now = Date.now();
        schedule();
      }, interval);
    };
    const onVisibility = () => {
      if (timer !== null) {
        window.clearTimeout(timer);
        timer = null;
      }
      if (!disposed && document.visibilityState !== 'hidden') {
        now = Date.now();
        schedule();
      }
    };
    schedule();
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      disposed = true;
      document.removeEventListener('visibilitychange', onVisibility);
      if (timer !== null) window.clearTimeout(timer);
    };
  });
</script>

<span class="uptime" title="内核运行时长">运行 {label}</span>

<style>
  .uptime {
    font-size: 11.5px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  @media (max-width: 760px) {
    .uptime {
      display: none;
    }
  }
</style>
