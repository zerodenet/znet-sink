<script lang="ts">
  import { onMount } from 'svelte';
  import HomeView from '$lib/components/mobile-v2/home/HomeView.svelte';
  import ErrorSheet from '$lib/components/mobile-v2/home/ErrorSheet.svelte';
  import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
  import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';

  let ready = $state(false);

  onMount(() => {
    void Promise.allSettled([guiState.refreshAll(), mobileApp.refreshAll()]).finally(() => {
      ready = true;
    });
  });
</script>

<div
  class="flex h-screen flex-col bg-m-bg text-m-text"
  data-fixture-ready={ready ? 'true' : 'false'}
  data-connection-state={mobileApp.connectionState}
  data-last-action-error={mobileApp.lastActionError ?? ''}
>
  <HomeView />

  {#if mobileNav.sheet?.kind === 'error'}
    <ErrorSheet
      title={mobileNav.sheet.title}
      message={mobileNav.sheet.message}
      detail={mobileNav.sheet.detail}
      retryLabel={mobileNav.sheet.retryLabel}
      onRetry={mobileNav.sheet.onRetry ?? (() => mobileApp.retryLastErrorAction())}
    />
  {/if}
</div>
