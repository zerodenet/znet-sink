<script lang="ts">
  import { onMount } from 'svelte';
  import ProfileAddSheet from '$lib/components/mobile-v2/profiles/ProfileAddSheet.svelte';
  import ImportLinkView from '$lib/components/mobile-v2/profiles/ImportLinkView.svelte';
  import NodesView from '$lib/components/mobile-v2/nodes/NodesView.svelte';
  import ConnectionsView from '$lib/components/mobile-v2/connections/ConnectionsView.svelte';
  import StaticExitProxyView from '$lib/components/mobile-v2/settings/StaticExitProxyView.svelte';
  import SettingsView from '$lib/components/mobile-v2/settings/SettingsView.svelte';
  import MixedPortView from '$lib/components/mobile-v2/settings/MixedPortView.svelte';
  import DnsView from '$lib/components/mobile-v2/settings/DnsView.svelte';
  import TunDetailView from '$lib/components/mobile-v2/home/TunDetailView.svelte';
  import AdvancedSettingsView from '$lib/components/mobile-v2/settings/AdvancedSettingsView.svelte';
  import ClientUpdateView from '$lib/components/mobile-v2/settings/ClientUpdateView.svelte';
  import ConnectionAnimationSettingsView from '$lib/components/mobile-v2/settings/ConnectionAnimationSettingsView.svelte';
  import FloatingBottomNav from '$lib/components/mobile-v2/shared/FloatingBottomNav.svelte';
  import AppBypassView from '$lib/components/mobile-v2/settings/AppBypassView.svelte';
  import MobileAppShell from '$lib/components/mobile-v2/MobileAppShell.svelte';
  import { mobileApp, type ConnectionDogStyle } from '$lib/features/mobile-v2/state.svelte';
  import {
    mobileNav,
    type MobileV2Page,
    type MobileV2Sheet,
  } from '$lib/features/mobile-v2/navigation.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';

  const params = new URLSearchParams(window.location.search);
  const view = params.get('view') ?? 'add-sheet';
  const coldStart = view === 'shell-toast' && params.has('cold-start');

  let ready = $state(false);

  onMount(() => {
    if (view === 'add-sheet') mobileNav.openProfileAddSheet('remote');
    document.documentElement.dataset.znetPresentation = 'mobile';
    document.documentElement.dataset.znetPlatform = 'android';
    const fixtureWindow = window as unknown as {
      __mobileUiPolishFixture?: {
        openPage: (page: MobileV2Page, params?: Record<string, string>) => void;
        openSheet: (sheet: MobileV2Sheet) => void;
        refreshLiveConnections: () => Promise<void>;
        setConnectionDogStyle: (style: ConnectionDogStyle) => void;
      };
      __mobileToastHarness?: {
        begin: (key: string, message: string, percent?: number | null, stage?: string) => void;
        update: (key: string, message: string, percent?: number | null, stage?: string) => void;
        complete: (key: string, message: string, highlight?: string) => void;
        clear: () => void;
        getToast: () => typeof mobileApp.toast;
      };
      __probePerfFixture?: { app: typeof mobileApp };
    };
    fixtureWindow.__mobileUiPolishFixture = {
      openPage: (page, params) => mobileNav.open(page, params),
      openSheet: (sheet) => mobileNav.openSheet(sheet),
      refreshLiveConnections: () => mobileApp.refreshLiveConnections(),
      setConnectionDogStyle: (style: ConnectionDogStyle) => mobileApp.setConnectionDogStyle(style),
    };
    fixtureWindow.__mobileToastHarness = {
      begin: (key, message, percent = null, stage) =>
        mobileApp.beginProgressToast(key, message, percent, stage),
      update: (key, message, percent, stage) =>
        mobileApp.updateProgressToast(key, message, percent, stage),
      complete: (key, message, highlight) =>
        mobileApp.completeProgressToast(key, message, highlight),
      clear: () => mobileApp.clearToast(),
      getToast: () => mobileApp.toast,
    };
    fixtureWindow.__probePerfFixture = { app: mobileApp };
    if (coldStart) return; // Only the shell's real bootstrap may populate the initial profiles.
    void Promise.allSettled([guiState.refreshAll(), mobileApp.refreshAll()]).finally(() => {
      ready = true;
    });
  });
</script>

<div
  class="flex h-screen flex-col overflow-y-auto bg-m-bg text-m-text"
  data-fixture-ready={(coldStart ? mobileApp.initialized : ready) ? 'true' : 'false'}
  data-active-route={mobileNav.currentRoute?.page ?? 'root'}
>
  {#if view === 'add-sheet'}
    {#if mobileNav.sheet?.kind === 'profile-add'}
      <ProfileAddSheet open={true} onOpenChange={(open) => { if (!open) mobileNav.closeSheet(); }} />
    {/if}
  {:else if view === 'import-link'}
    <ImportLinkView />
  {:else if view === 'nodes'}
    <NodesView />
  {:else if view === 'connections'}
    <ConnectionsView />
  {:else if view === 'settings'}
    {#if mobileNav.currentRoute?.page === 'settings-advanced'}
      <AdvancedSettingsView />
    {:else if mobileNav.currentRoute?.page === 'mixed-port'}
      <MixedPortView />
    {:else if mobileNav.currentRoute?.page === 'tun-detail'}
      <TunDetailView />
    {:else if mobileNav.currentRoute?.page === 'dns'}
      <DnsView />
    {:else if mobileNav.currentRoute?.page === 'connection-animation-settings'}
      <ConnectionAnimationSettingsView />
    {:else if mobileNav.currentRoute?.page === 'static-exit-proxy'}
      <StaticExitProxyView />
    {:else if mobileNav.currentRoute?.page === 'app-bypass'}
      <AppBypassView />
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
  {:else if view === 'app-bypass'}
    <AppBypassView />
  {:else if view === 'shell-toast'}
    <MobileAppShell />
  {/if}
</div>
