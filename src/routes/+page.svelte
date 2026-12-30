<script lang="ts">
  import { listenConfigurationSources } from '$lib/services/configuration-catalog-events';
  import { onMount, untrack } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { store, type SettingsSection } from '$lib/services/store.svelte';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { coreEvents } from '$lib/services/core-events.svelte';
  import { overviewData } from '$lib/services/overview-data.svelte';
  import { overviewDigest } from '$lib/features/observations/overview-digest.svelte';
  import { foregroundObservationRecovery } from '$lib/features/observations/foreground-resume.svelte';
  import { initTheme, applyTheme } from '$lib/services/theme.svelte';
  import { updater } from '$lib/services/updater.svelte';
  import { fade } from 'svelte/transition';
  import TitleBar from '$lib/components/TitleBar.svelte';
  import AppHeader from '$lib/components/AppHeader.svelte';
  import AppLogo from '$lib/components/AppLogo.svelte';
  import UpdateBanner from '$lib/components/UpdateBanner.svelte';
  import { Spinner } from '$lib/components/ui/Spinner';
  import { Button } from '$lib/components/ui/button';
  import SystemProxyRecoveryDialog from '$lib/components/core/SystemProxyRecoveryDialog.svelte';
  import { handleTrayAction } from '$lib/services/tray-actions';
  import TabContent from '$lib/components/TabContent.svelte';
  import DesktopFirstUseGuide from '$lib/components/WelcomeGuide/DesktopFirstUseGuide.svelte';
  import { WelcomeGuide } from '$lib/components/WelcomeGuide';
  import { installGlobalErrorTelemetry, recordTelemetry } from '$lib/services/telemetry';
  import { installDesktopWebviewGuards } from '$lib/services/desktop-webview';
  import MobileShell from '$lib/components/mobile/MobileShell.svelte';
  import MobileOverview from '$lib/components/mobile/MobileOverview.svelte';
  import MobileConfiguration from '$lib/components/mobile/MobileConfiguration.svelte';
  import NodesTab from '$lib/components/tabs/NodesTab.svelte';
  import { mobilePlatform, observeMobilePresentation } from '$lib/features/mobile/platform.svelte';
  import { provideTrafficWorkspace } from '$lib/features/traffic/context';

  provideTrafficWorkspace();

  const EVENT_STREAM_RETRY_MIN_MS = 500;
  const EVENT_STREAM_RETRY_MAX_MS = 5_000;
  const SETTINGS_SECTIONS = new Set<SettingsSection>([
    'general', 'network', 'core', 'tun', 'dns', 'config', 'logs', 'about',
  ]);
  let renderedTab = $state(store.activeTab);

  function waitForRetry(delayMs: number, signal: AbortSignal): Promise<boolean> {
    if (signal.aborted) return Promise.resolve(false);

    return new Promise((resolve) => {
      const finish = (shouldRetry: boolean) => {
        window.clearTimeout(timer);
        signal.removeEventListener('abort', handleAbort);
        resolve(shouldRetry);
      };
      const handleAbort = () => finish(false);
      const timer = window.setTimeout(() => finish(true), delayMs);
      signal.addEventListener('abort', handleAbort, { once: true });
    });
  }

  async function initializeRuntime(signal: AbortSignal) {
    await guiState.initialize({ deferAutoConnect: store.deferDesktopAutoConnect });
    if (signal.aborted) return;

    let retryDelayMs = EVENT_STREAM_RETRY_MIN_MS;
    let lastReportedError: string | null = null;

    while (!signal.aborted) {
      await coreEvents.start();
      if (signal.aborted || coreEvents.status !== 'error') return;

      const message = coreEvents.lastError ?? 'event stream startup failed';
      if (message !== lastReportedError) {
        lastReportedError = message;
        console.warn('[ZNet] event stream start failed; retrying', message);
        void recordTelemetry({
          level: 'warn',
          area: 'ipc',
          operation: 'event-stream.start',
          code: 'event_stream_start_failed',
          message,
          context: { retryDelayMs },
        });
      }

      const shouldRetry = await waitForRetry(retryDelayMs, signal);
      if (!shouldRetry || coreEvents.status !== 'error') return;
      retryDelayMs = Math.min(retryDelayMs * 2, EVENT_STREAM_RETRY_MAX_MS);
    }
  }

  onMount(() => {
    const stopMobilePresentation = observeMobilePresentation();
    store.mobilePresentation = mobilePlatform.isMobileLayout;
    let unlistenNavigate: UnlistenFn | null = null;
    let sourceDisposed = false;
    let unlistenSources: (() => void) | null = null;
    void listenConfigurationSources().then(stop => {
      if (sourceDisposed) stop(); else unlistenSources = stop;
    }).catch(console.warn);
    let unlistenTrayAction: UnlistenFn | null = null;
    function nodeErrorContext() {
      if (renderedTab !== 'nodes') return {};
      // WebKit may omit the stack. Only include fixed UI states, never node names.
      const data = document.querySelector<HTMLElement>('[data-nodes-view]')?.dataset;
      return data ? { nodesView: data.nodesView, nodesHistory: data.nodesHistory, nodesProbing: data.nodesProbing } : {};
    }
    const uninstallGlobalErrorTelemetry = installGlobalErrorTelemetry(() => ({
      tab: store.activeTab,
      renderedTab,
      settingsSection: store.activeTab === 'settings' ? store.settingsSection : undefined,
      uiMode: store.uiMode,
      visibility: document.visibilityState,
      ...nodeErrorContext(),
    }));
    const uninstallDesktopWebviewGuards = mobilePlatform.runtimePlatform === 'desktop'
      ? installDesktopWebviewGuards() : () => {};
    initTheme();
    void store.loadFromBackend(mobilePlatform.runtimePlatform === 'desktop');
    const unsubscribeConfigNavigation = proxyConfigSignal.onActiveChanged(() => {
      void store.refreshInteractionSurface();
    });
    void listen<{ tab?: string; section?: string }>('app:navigate', (event) => {
      const { tab, section } = event.payload;
      if (tab === 'settings') {
        const settingsSection = section && SETTINGS_SECTIONS.has(section as SettingsSection)
          ? section as SettingsSection
          : 'general';
        store.openSettings(settingsSection);
      } else if (tab) {
        store.isInitialized = true;
        store.openTab(tab);
      }
    }).then((unlisten) => {
      unlistenNavigate = unlisten;
    }).catch(console.warn);
    void listen<{ action?: string }>('app:tray-action', (event) => {
      void handleTrayAction(guiState, store.uiMode, event.payload.action).then(async () => {
        if (!guiState.systemProxyRecoveryOpen) return;
        // Recovery can be discovered by a fresher query than the native menu.
        const window = getCurrentWindow();
        await window.show();
        await window.setFocus();
      }).catch(console.warn);
    }).then((unlisten) => {
      unlistenTrayAction = unlisten;
    }).catch(console.warn);
    const syncOverviewVisibility = () => {
      const visible = document.visibilityState !== 'hidden';
      overviewData.setVisible(visible);
      overviewDigest.setVisible(visible);
    };
    syncOverviewVisibility();
    document.addEventListener('visibilitychange', syncOverviewVisibility);
    const mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
    const onSystemThemeChange = () => {
      if (store.selectedTheme === 'system') applyTheme('system');
    };
    if (mediaQuery.addEventListener) mediaQuery.addEventListener('change', onSystemThemeChange);
    else mediaQuery.addListener(onSystemThemeChange);
    return () => {
      sourceDisposed = true;
      unlistenSources?.();
      stopMobilePresentation();
      document.removeEventListener('visibilitychange', syncOverviewVisibility);
      overviewData.setVisible(true);
      overviewDigest.setVisible(true);
      if (mediaQuery.removeEventListener) mediaQuery.removeEventListener('change', onSystemThemeChange);
      else mediaQuery.removeListener(onSystemThemeChange);
      unsubscribeConfigNavigation();
      unlistenNavigate?.();
      unlistenTrayAction?.();
      uninstallGlobalErrorTelemetry();
      uninstallDesktopWebviewGuards();
    };
  });

  $effect(() => {
    const mobile = mobilePlatform.isMobileLayout;
    if (mobile === untrack(() => store.mobilePresentation)) return;
    untrack(() => {
      store.mobilePresentation = mobile;
      if (store.isInitialized) void store.refreshInteractionSurface();
    });
  });

  $effect(() => {
    const nextTab = store.activeTab;
    const previousTab = untrack(() => renderedTab);
    if (nextTab === previousTab) return;

    renderedTab = nextTab;
  });

  $effect(() => {
    // This is the only reactive dependency of the app lifecycle. The methods
    // below synchronously read and write their own rune state before their
    // first await; without untrack those fields become accidental effect
    // dependencies and every loading/status update restarts the whole app.
    const shouldInitialize = store.isInitialized;
    if (!shouldInitialize) {
      untrack(() => {
        foregroundObservationRecovery.stop();
        guiState.destroy();
        updater.stopPeriodicChecks();
      });
      return;
    }

    const abortController = new AbortController();
    untrack(() => {
      // Runtime state initialization can reconcile or reconnect the existing
      // kernel. Start the event stream only after that first snapshot settles,
      // otherwise a transient startup race becomes a terminal error state.
      foregroundObservationRecovery.start();
      void initializeRuntime(abortController.signal);
      if (mobilePlatform.runtimePlatform === 'desktop') updater.startPeriodicChecks();
    });
    return () => {
      abortController.abort();
      untrack(() => {
        foregroundObservationRecovery.stop();
        guiState.destroy();
        void coreEvents.stop();
        updater.stopPeriodicChecks();
      });
    };
  });

  // One capture session spans both UI modes and either capture path. Enabling
  // the second path, disabling only one path, or switching Lite/Pro must not
  // reset totals while system proxy or TUN remains active.
  $effect(() => {
    const captureEnabled = guiState.isCaptureEnabled;
    untrack(() => {
      if (captureEnabled) {
        overviewData.beginCaptureSession();
      } else if (overviewData.captureSessionActive) {
        overviewData.endCaptureSession();
      }
    });
  });

  // Refresh runtime state when the core event stream signals a status change.
  // guiState.refreshOnTick dedups internally, so no local tick mirror is needed.
  $effect(() => {
    const tick = coreEvents.statusTick;
    if (tick > 0) {
      guiState.refreshOnTick(tick);
    }
  });
</script>

<main
  class="h-screen w-screen flex flex-col select-none overflow-hidden transition-colors duration-200"
  style="background: var(--background); color: var(--foreground); font-family: var(--font-sans, system-ui);"
>
  {#if mobilePlatform.isMobileLayout}
    {#if store.appLoading}
      <div class="mobile-startup" role="status"><Spinner size="sm" color="default" /><span>正在加载配置…</span></div>
    {:else if store.loadError}
      <div class="mobile-startup" role="alert"><span>启动失败</span><p>{store.loadError}</p><Button onclick={() => { store.loadError = null; store.appLoading = true; void store.loadFromBackend(mobilePlatform.runtimePlatform === 'desktop'); }}>重试</Button></div>
    {:else if !store.isInitialized}
      <div class="mobile-onboarding"><WelcomeGuide /></div>
    {:else}
      <MobileShell>
        {#snippet overview()}<MobileOverview />{/snippet}
        {#snippet nodes()}<NodesTab mobile />{/snippet}
        {#snippet configuration()}<MobileConfiguration />{/snippet}
      </MobileShell>
    {/if}
  {:else}
  <!-- Title bar: 44px, drag region -->
  <TitleBar />

  <!-- Nav header: 38px -->
  <div class="flex-shrink-0 px-5 pt-2 pb-1">
    <AppHeader />
  </div>

  <!-- Main content area -->
  <div class="flex-1 min-h-0 px-3 sm:px-5 py-2.5 sm:py-3.5 flex flex-col overflow-hidden">
    {#if store.appLoading}
      <!-- Loading screen -->
      <div
        class="flex-1 flex flex-col items-center justify-center gap-4"
        transition:fade={{ duration: 180 }}
      >
        <div class="loading-emblem">
          <AppLogo size={34} class="loading-logo" />
        </div>
        <div class="flex flex-col items-center gap-1.5">
          <span class="loading-title">ZNet Sink</span>
          <div class="flex items-center gap-2">
            <Spinner size="sm" color="default" />
            <span class="loading-hint">{'正在加载配置…'}</span>
          </div>
        </div>
      </div>
    {:else if store.loadError}
      <div
        class="flex-1 flex flex-col items-center justify-center gap-3"
        transition:fade={{ duration: 200 }}
      >
        <span style="font-size: 14px; color: var(--destructive); font-weight: 600;"
          >{'启动失败'}</span
        >
        <span
          style="font-size: 12px; color: var(--muted-foreground); max-width: 360px; text-align: center;"
          >{store.loadError}</span
        >
        <Button
          size="sm"
          onclick={() => {
            store.loadError = null;
            store.appLoading = true;
            store.loadFromBackend(mobilePlatform.runtimePlatform === 'desktop');
          }}>{'重试'}</Button>
      </div>
    {:else}
      <div class="tab-transition-viewport">
        {#key renderedTab}
          <div class="tab-transition-page">
            <TabContent tab={renderedTab} />
          </div>
        {/key}
      </div>
    {/if}
  </div>

  {#if !mobilePlatform.isMobileLayout && store.desktopGuideOpen && store.uiMode === 'lite'}
    <DesktopFirstUseGuide />
  {/if}

  {#if updater.prominentUpdateAvailable && store.isInitialized}
    <div class="global-update-shell">
      <UpdateBanner />
    </div>
  {/if}

  {/if}
</main>
{#if !mobilePlatform.isMobileLayout}<SystemProxyRecoveryDialog />{/if}

<style>
  .mobile-startup { flex:1; display:flex; flex-direction:column; align-items:center; justify-content:center; gap:12px; padding:24px; overflow-wrap:anywhere; }
  .mobile-startup :global(button) { min-height:44px; }
  .mobile-onboarding { flex:1; min-height:0; overflow:auto; padding:env(safe-area-inset-top,0px) 14px env(safe-area-inset-bottom,0px); }
  .loading-emblem {
    width: 60px;
    height: 60px;
    border-radius: 14px;
    background: var(--card);
    border: 1px solid var(--border);
    display: flex;
    align-items: center;
    justify-content: center;
    --logo-radius: 8px;
  }

  .loading-title {
    font-size: 14.5px;
    font-weight: 600;
    color: var(--foreground);
    letter-spacing: -0.01em;
  }

  .loading-hint {
    font-size: 12px;
    color: var(--muted-foreground);
    font-weight: 450;
  }

  .global-update-shell {
    flex-shrink: 0;
    padding: 0 20px 14px;
  }

  .tab-transition-viewport {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }

  .tab-transition-page {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    min-height: 0;
    will-change: transform;
  }

  .tab-transition-page :global(.animate-fade-in) {
    animation: none;
  }

  @media (max-width: 640px) {
    .global-update-shell {
      padding: 0 12px 12px;
    }
  }
</style>
