<script lang="ts">
  import { Button } from '$lib/components/ui/button';
  import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
  import MobileAppShell from '../MobileAppShell.svelte';
  import MobileLaunch from './MobileLaunch.svelte';

  let { coldLaunch, loading, error, onRetry }: {
    coldLaunch: boolean;
    loading: boolean;
    error: string | null;
    onRetry: () => void;
  } = $props();
</script>

{#if error}
  <div class="flex flex-1 flex-col items-center justify-center gap-3 px-6 text-center">
    <div role="alert" class="flex max-w-xs flex-col gap-3">
      <span class="text-sm font-semibold text-m-red-text">启动失败</span>
      <span class="text-[13px] text-m-sub">{error}</span>
    </div>
    <Button size="sm" onclick={onRetry}>重试</Button>
  </div>
{:else}
  <MobileAppShell />
{/if}

{#if coldLaunch}
  <!-- The shell starts normally underneath; initialized is first-pass settlement,
       not a successful connection. Slow optional data cannot block the shell. -->
  <MobileLaunch pending={loading || !mobileApp.initialized} failed={error !== null} />
{/if}
