<script lang="ts">
  import { onMount } from 'svelte';
  import ProfileAddSheet from '$lib/components/mobile-v2/profiles/ProfileAddSheet.svelte';
  import NodesView from '$lib/components/mobile-v2/nodes/NodesView.svelte';
  import ConnectionsView from '$lib/components/mobile-v2/connections/ConnectionsView.svelte';
  import SettingsView from '$lib/components/mobile-v2/settings/SettingsView.svelte';
  import TunDetailView from '$lib/components/mobile-v2/home/TunDetailView.svelte';
  import AdvancedSettingsView from '$lib/components/mobile-v2/settings/AdvancedSettingsView.svelte';
  import ClientUpdateView from '$lib/components/mobile-v2/settings/ClientUpdateView.svelte';
  import ConnectionAnimationSettingsView from '$lib/components/mobile-v2/settings/ConnectionAnimationSettingsView.svelte';
  import FloatingBottomNav from '$lib/components/mobile-v2/shared/FloatingBottomNav.svelte';
  import { mobileApp, type ConnectionDogStyle } from '$lib/features/mobile-v2/state.svelte';
  import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';

  const params = new URLSearchParams(window.location.search);
  const view = params.get('view') ?? 'add-sheet';

  let ready = $state(false);
  let sheetOpen = $state(true);

  onMount(() => {
    document.documentElement.dataset.znetPresentation = 'mobile';
    document.documentElement.dataset.znetPlatform = 'android';
    (
      window as unknown as {
        __mobileUiPolishFixture?: {
          refreshLiveConnections: () => Promise<void>;
          setConnectionDogStyle: (style: ConnectionDogStyle) => void;
        };
      }
    ).__mobileUiPolishFixture = {
      refreshLiveConnections: () => mobileApp.refreshLiveConnections(),
      setConnectionDogStyle: (style: ConnectionDogStyle) => mobileApp.setConnectionDogStyle(style),
    };
    void Promise.allSettled([guiState.refreshAll(), mobileApp.refreshAll()]).finally(() => {
      ready = true;
    });
  });
</script>

<div
  class="flex h-screen flex-col overflow-y-auto bg-m-bg text-m-text"
  data-fixture-ready={ready ? 'true' : 'false'}
  data-active-route={mobileNav.currentRoute?.page ?? 'root'}
>
  {#if view === 'add-sheet'}
    <ProfileAddSheet bind:open={sheetOpen} />
  {:else if view === 'nodes'}
    <NodesView />
  {:else if view === 'connections'}
    <ConnectionsView />
  {:else if view === 'settings'}
    {#if mobileNav.currentRoute?.page === 'settings-advanced'}
      <AdvancedSettingsView />
    {:else if mobileNav.currentRoute?.page === 'tun-detail'}
      <TunDetailView />
    {:else if mobileNav.currentRoute?.page === 'connection-animation-settings'}
      <ConnectionAnimationSettingsView />
    {:else}
      <SettingsView />
    {/if}
  {:else if view === 'connection-animation-settings'}
    <ConnectionAnimationSettingsView />
  {:else if view === 'tun'}
    <TunDetailView />
  {:else if view === 'advanced'}
    <AdvancedSettingsView />
  {:else if view === 'client-update'}
    <ClientUpdateView />
  {:else if view === 'bottom-nav'}
    <div class="flex-1"></div>
    <FloatingBottomNav
      activeTab={mobileNav.activeTab}
      onSelect={(tab) => mobileNav.selectTab(tab)}
    />
  {/if}
</div>
