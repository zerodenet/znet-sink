<script lang="ts" module>
  import type { Component } from 'svelte';
  const loadedTabs = new Map<string, Component>();
</script>

<script lang="ts">
  import { recordTelemetry } from '$lib/services/telemetry';
  import { store } from '$lib/services/store.svelte';
  import RuntimePerformance from '$lib/components/RuntimePerformance.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Spinner } from '$lib/components/ui/Spinner';
  import UiErrorBoundary from './UiErrorBoundary.svelte';

  let { tab }: { tab: string } = $props();

  type ComponentModule = { default: Component };
  type Loader = () => Promise<ComponentModule>;

  const loaders: Record<string, Loader> = {
    overview: () => import('./tabs/OverviewTab.svelte'),
    nodes: () => import('./tabs/NodesTab.svelte'),
    endpoints: () => import('./tabs/EndpointsTab.svelte'),
    profiles: () => import('./tabs/ProfilesTab.svelte'),
    subscriptions: () => import('./tabs/ProfilesTab.svelte'),
    rules: () => import('./tabs/RulesTab.svelte'),
    connections: () => import('./tabs/ConnectionsTab.svelte'),
    logs: () => import('./tabs/LogsTab.svelte'),
    plugins: () => import('./tabs/PluginsTab.svelte'),
    settings: () => import('./SettingsPanel.svelte'),
    capabilities: () => import('./tabs/CapabilitiesTab.svelte'),
    debug: () => import('./tabs/DebugTab.svelte'),
  };

  let ActiveComponent = $state<Component | null>(null);
  let activeProps = $state<Record<string, unknown>>({});
  let loadError = $state<string | null>(null);
  let requestId = 0;

  function reloadApplication() {
    window.location.reload();
  }

  $effect(() => {
    const currentRequest = ++requestId;
    const cacheKey = loaders[tab] ? (tab === 'subscriptions' ? 'profiles' : tab) : '__placeholder__';
    loadError = null;
    const cached = loadedTabs.get(cacheKey);
    if (cached) {
      ActiveComponent = cached;
      activeProps = loaders[tab] ? {} : { label: tab };
      return;
    }

    ActiveComponent = null;
    activeProps = {};
    const startedAt = performance.now();
    const loader = loaders[tab] ?? (() => import('./tabs/PlaceholderTab.svelte'));

    void loader()
      .then((module) => {
        loadedTabs.set(cacheKey, module.default);
        if (currentRequest !== requestId) return;
        ActiveComponent = module.default;
        activeProps = loaders[tab] ? {} : { label: tab };
        void recordTelemetry({
          level: 'debug',
          area: 'ui',
          operation: 'tab.load',
          message: `tab ${tab} loaded`,
          durationMs: Math.round(performance.now() - startedAt),
          context: { tab },
        });
      })
      .catch((error) => {
        if (currentRequest !== requestId) return;
        loadError = error instanceof Error ? error.message : String(error);
        void recordTelemetry({
          level: 'error',
          area: 'ui',
          operation: 'tab.load',
          message: loadError,
          durationMs: Math.round(performance.now() - startedAt),
          context: { tab },
        });
      });
  });
</script>

{#if loadError}
  <div class="tab-load-state error">
    <strong>页面加载失败</strong>
    <span>{loadError}</span>
    <Button variant="outline" size="sm" onclick={reloadApplication}>重新加载</Button>
  </div>
{:else if ActiveComponent}
  <UiErrorBoundary context={{ tab, uiMode: store.uiMode }}>
  {#if tab === 'overview' && store.uiMode === 'lite'}
    <div class="overview-runtime-shell">
      <RuntimePerformance mode="lite" />
      <div class="overview-runtime-content">
        <ActiveComponent {...activeProps} />
      </div>
    </div>
  {:else}
    <ActiveComponent {...activeProps} />
  {/if}
  </UiErrorBoundary>
{:else}
  <div class="tab-load-state">
    <Spinner size="sm" color="default" />
    <span>正在加载页面…</span>
  </div>
{/if}

<style>
  .tab-load-state {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--muted-foreground);
    font-size: 12px;
  }

  .tab-load-state.error {
    flex-direction: column;
    color: var(--destructive);
    text-align: center;
    overflow-wrap: anywhere;
  }

  .overview-runtime-shell {
    flex: 1;
    min-width: 0;
    min-height: 0;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 0;
  }

  .overview-runtime-content {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
  }
</style>
