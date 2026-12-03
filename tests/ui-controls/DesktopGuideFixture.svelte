<script lang="ts">
  import { isOnboardingRequired, completeOnboarding, shouldStartDesktopGuide } from '$lib/services/onboarding';
  import { listConfigurations } from '$lib/services/configuration-catalog';
  import { onMount } from 'svelte';
  import AppConfigPanel from '$lib/components/settings/AppConfigPanel.svelte';
  import DesktopFirstUseGuide from '$lib/components/WelcomeGuide/DesktopFirstUseGuide.svelte';
  import TitleBar from '$lib/components/TitleBar.svelte';
  import AppHeader from '$lib/components/AppHeader.svelte';
  import CoreConfigPanel from '$lib/components/settings/CoreConfigPanel.svelte';
  import OverviewTab from '$lib/components/tabs/OverviewTab.svelte';
  import ProfilesTab from '$lib/components/tabs/ProfilesTab.svelte';
  import { guiState, store } from './tun-state.svelte';

  let ready = $state(false);
  let open = $state(false);
  let attempts = $state(0);
  onMount(async () => {
    Object.assign(store, {
      uiMode:'lite', activeTab:'overview', settingsSection:'general',
      resetOnboarding() { store.openTab('overview'); open = true; },
      openSettings(section:string) { store.settingsSection = section; store.openTab('settings'); },
      closeDesktopGuide() { completeOnboarding(localStorage); open = false; },
    });
    const connection = { state:'disconnected', processState:'stopped', coreAvailable:false, systemProxyEnabled:false };
    Object.assign(guiState, {
      connection, connectionUpdatedAt:Date.now(), tunStatusError:null, connectionError:null,
      coreOverview:{coreState:'running'}, configNodes:[], policyGroups:[], canConnect:true,
      isSystemProxyEnabled:false, isTunEnabled:false, isTunDesiredEnabled:false, isConnected:false,
      tunStatus:{enabled:false,supported:true,healthy:true,autoRoute:true},
      refreshAll:async () => { Object.assign(guiState, {connectionUpdatedAt:Date.now()}); },
      connect:async () => {
        attempts++;
        guiState.isSwitchingTun = true;
        Object.assign(guiState, {isConnecting:true});
        await new Promise(resolve => setTimeout(resolve, 125));
        guiState.isSwitchingTun = false;
        if (attempts > 1) {
          guiState.isTunEnabled = true;
          Object.assign(guiState, {connection:{...connection,processState:'running',coreAvailable:true,systemProxyEnabled:true},connectionUpdatedAt:Date.now(),
            tunStatus:{enabled:true,supported:true,healthy:true,autoRoute:true},isSystemProxyEnabled:true,isConnected:true});
        }
        Object.assign(guiState, {isConnecting:false,liteConnectError:attempts === 1 ? 'TUN 未能开启，请重试' : null});
      },
    });
    const count = await listConfigurations().then(entries => entries.length, () => null);
    open = shouldStartDesktopGuide(isOnboardingRequired(localStorage), store.uiMode, count);
    ready = true;
  });
</script>

{#if ready}
  <div class="flex h-screen flex-col bg-background">
    <TitleBar />
    <div class="px-5 pt-2.5"><AppHeader /></div>
    <div class="mx-5 h-px shrink-0 bg-border"></div>
    <div class="min-h-0 flex-1 overflow-auto px-5 py-3">
    <output class="sr-only" aria-label="连接尝试">{attempts}</output>
    {#if store.activeTab === 'overview'}<OverviewTab />
    {:else if store.activeTab === 'profiles'}<ProfilesTab />
    {:else if store.settingsSection === 'core'}
      <CoreConfigPanel />
    {:else}
      <AppConfigPanel />
    {/if}
    </div>
    {#if open}<DesktopFirstUseGuide />{/if}
  </div>
{/if}
