<script lang="ts">
  import { onMount } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import DesktopFirstUseGuide from '$lib/components/WelcomeGuide/DesktopFirstUseGuide.svelte';
  import OverviewTab from '$lib/components/tabs/OverviewTab.svelte';
  import ProfilesTab from '$lib/components/tabs/ProfilesTab.svelte';
  import { guiState, store } from './tun-state.svelte';

  let ready = $state(false);
  let open = $state(false);
  let attempts = $state(0);
  onMount(() => {
    Object.assign(store, {
      uiMode:'lite', activeTab:'overview',
      openSettings(section:string) { store.settingsSection = section; store.openTab('settings'); },
      closeDesktopGuide() { localStorage.setItem('fixture-guide-closed','yes'); open = false; },
    });
    const connection = { state:'disconnected', processState:'stopped', coreAvailable:false, systemProxyEnabled:false };
    Object.assign(guiState, {
      connection, connectionUpdatedAt:Date.now(), tunStatusError:null, connectionError:null,
      coreOverview:{coreState:'running'}, configNodes:[], policyGroups:[], canConnect:true,
      isSystemProxyEnabled:false, isTunEnabled:false, isTunDesiredEnabled:false, isConnected:false,
      tunStatus:{enabled:false,supported:true,healthy:true,autoRoute:true},
      refreshAll:async () => {},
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
    open = localStorage.getItem('fixture-guide-closed') !== 'yes';
    ready = true;
  });
</script>

{#if ready}
  <div class="flex h-screen flex-col p-4">
    <div>
      <Button variant="outline" onclick={() => { store.openTab('overview'); open = true; }}>重新显示引导</Button>
      <output aria-label="连接尝试">{attempts}</output>
    </div>
    {#if store.activeTab === 'overview'}<OverviewTab />
    {:else if store.activeTab === 'profiles'}<ProfilesTab />
    {:else}
      <!-- Mock only the host installation outcome; this fixture never starts Zero. -->
      <Button data-desktop-guide-target="kernel" onclick={() => window.dispatchEvent(new Event('fixture-guide-kernel-ready'))}>版本管理</Button>
    {/if}
    {#if open}<DesktopFirstUseGuide />{/if}
  </div>
{/if}
