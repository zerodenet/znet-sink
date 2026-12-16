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

  const failure = $derived(coldLaunch ? mobileApp.bootstrapError : error);

  function retry() {
    if (!coldLaunch) return onRetry();
    if (mobileApp.bootstrapError) void mobileApp.bootstrapFirstScreen();
  }
</script>

{#if failure}
  <div class="flex flex-1 flex-col items-center justify-center gap-3 px-6 text-center">
    <div role="alert" class="flex max-w-xs flex-col gap-3">
      <span class="text-sm font-semibold text-m-red-text">启动失败</span>
      <span class="text-[13px] text-m-sub">{failure}</span>
    </div>
    <Button size="sm" disabled={coldLaunch && mobileApp.bootstrapping} onclick={retry}>重试</Button>
  </div>
{/if}

<!-- Keep the native shell and its startup listeners mounted across retries. -->
{#if coldLaunch || !error}
  <MobileAppShell hasLaunchPanel={coldLaunch} />
{/if}

{#if coldLaunch}
  <!-- The shell starts normally underneath; initialized is first-pass settlement,
       not a successful connection. Slow optional data cannot block the shell. -->
  <MobileLaunch pending={loading || !mobileApp.initialized} failed={failure !== null} />
{/if}
