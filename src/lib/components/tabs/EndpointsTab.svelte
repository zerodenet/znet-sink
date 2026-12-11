<script lang="ts">
  import { ArrowLeft } from '@lucide/svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { optionalMobileNavigation, optionalMobileRoute } from '$lib/features/mobile/context';
  import type { EndpointTrafficVisit } from '$lib/features/endpoints/traffic-navigation';
  import { Button } from '$lib/components/ui/button';
  import { onMount } from 'svelte';
  import NetworkEndpointsPanel from './NetworkEndpointsPanel.svelte';
  import TrafficStatisticsPanel from './TrafficStatisticsPanel.svelte';
  import { useTrafficWorkspace } from '$lib/features/traffic/context';
  const sourceRoute = optionalMobileRoute();
  const navigation = optionalMobileNavigation();
  let endpointVisit = $state.raw<EndpointTrafficVisit | undefined>();
  function showTraffic(visit: EndpointTrafficVisit) {
    if (navigation) navigation.open('traffic', visit);
    else { endpointVisit = visit; tab = 'traffic'; workspace.tab = tab; }
  }
  function returnToEndpoint() {
    const returning = endpointVisit; endpointVisit = undefined; tab = 'endpoints'; workspace.tab = tab; returning?.restore();
  }
  const workspace = useTrafficWorkspace();
  const session = workspace.session;
  // Use shallow reactive state so 1Hz traffic updates never deep-proxy 100+ scopes.
  let view = $state.raw(session.view);
  let tab = $state(workspace.tab);
  onMount(()=> workspace.connect(next => { view = next; }));
</script>
{#snippet sections()}
  <nav aria-label="端点工作区">
    <SegmentedControl.Root value={tab} onValueChange={value=>{if(value==='endpoints' && endpointVisit) returnToEndpoint(); else {tab=value as typeof tab;workspace.tab=tab;}}} aria-label="端点工作区视图">
      <SegmentedControl.Item value="endpoints">端点</SegmentedControl.Item>
      <SegmentedControl.Item value="traffic">流量统计</SegmentedControl.Item>
    </SegmentedControl.Root>
    {#if tab === 'traffic' && endpointVisit}
      <Button variant="ghost" size="sm" class="return-btn" onclick={returnToEndpoint}>
        <ArrowLeft size={14} />返回原端点详情
      </Button>
    {/if}
  </nav>
{/snippet}

<div class="endpoints-workspace animate-fade-in" class:mobile={!!navigation}>
  {@render sections()}
  <div class="workspace-pane" hidden={tab !== 'endpoints'} inert={tab !== 'endpoints'}>
    <NetworkEndpointsPanel trafficView={view} trafficSession={session} onTraffic={showTraffic} sourceIsVisible={() => tab === 'endpoints' && (!navigation || (navigation.activeTab === sourceRoute?.tab && navigation.current?.key === sourceRoute?.key))} />
  </div>
  {#if tab === 'traffic'}
    <div class="traffic-pane desk-card">
      <TrafficStatisticsPanel {session} {view} {endpointVisit} />
    </div>
  {/if}
</div>

<style>
  .endpoints-workspace, .traffic-pane {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }
  .workspace-pane { display: flex; flex: 1; min-height: 0; min-width: 0; }
  .workspace-pane[hidden] { display: none; }
  nav {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 10px;
    flex: none;
    padding-bottom: 10px;
  }
  .mobile nav { padding: 8px 12px; }
</style>
