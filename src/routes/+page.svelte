<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { store } from '$lib/services/store.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { coreEvents } from '$lib/services/core-events.svelte';
  import { updater } from '$lib/services/updater.svelte';
  import { recordTelemetry } from '$lib/services/telemetry';
  import LazyMobileView from '$lib/components/mobile-v2/shared/LazyMobileView.svelte';
  import MobileAppEntry from '$lib/components/mobile-v2/launch/MobileAppEntry.svelte';
  import { mobilePlatform, observeMobilePresentation } from '$lib/features/mobile/platform.svelte';
  import { provideTrafficWorkspace } from '$lib/features/traffic/context';
  import { markWebLaunchStage } from '$lib/features/mobile-v2/launch-trace';

  provideTrafficWorkspace();
  markWebLaunchStage('root_page_init');

  const EVENT_STREAM_RETRY_MIN_MS = 500;
  const EVENT_STREAM_RETRY_MAX_MS = 5_000;
  const hasTauriRuntime =
    typeof window !== 'undefined' &&
    Boolean((window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__);

  // Desktop chrome & tabs are dynamically imported so Android cold start never
  // parses or evaluates desktop-only components, tray handlers, or editors.
  const loadDesktopAppShell = () => import('$lib/components/DesktopAppShell.svelte');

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
    return () => {
      stopMobilePresentation();
    };
  });

  $effect(() => {
    const mobile = mobilePlatform.isMobileLayout;
    if (!mobile && typeof document !== 'undefined') {
      delete document.documentElement.dataset.mobileTheme;
      delete document.documentElement.dataset.mobileThemeSwitching;
    }
    if (mobile === untrack(() => store.mobilePresentation)) return;
    untrack(() => {
      store.mobilePresentation = mobile;
      if (store.isInitialized && !mobile) void store.refreshInteractionSurface();
    });
  });

  $effect(() => {
    const shouldInitialize = store.isInitialized;
    if (!shouldInitialize) {
      untrack(() => {
        guiState.destroy();
        updater.stopPeriodicChecks();
      });
      return;
    }

    const abortController = new AbortController();
    const isDesktopRuntime = mobilePlatform.runtimePlatform === 'desktop';
    untrack(() => {
      if (isDesktopRuntime) {
        void initializeRuntime(abortController.signal);
        updater.startPeriodicChecks();
      }
    });
    return () => {
      abortController.abort();
      untrack(() => {
        if (isDesktopRuntime) {
          guiState.destroy();
          void coreEvents.stop();
        }
        updater.stopPeriodicChecks();
      });
    };
  });
</script>

<main
  class="h-screen w-screen flex flex-col select-none overflow-hidden transition-colors duration-200"
  style="background: var(--app-ground, var(--background)); color: var(--foreground); font-family: var(--font-sans, system-ui);"
>
  {#if mobilePlatform.isMobileLayout}
    <MobileAppEntry
      coldLaunch={hasTauriRuntime && mobilePlatform.runtimePlatform !== 'desktop'}
      loading={store.appLoading}
      error={hasTauriRuntime ? store.loadError : null}
      onRetry={() => {
        store.loadError = null;
        store.appLoading = true;
        void store.loadFromBackend(mobilePlatform.runtimePlatform === 'desktop');
      }}
    />
  {:else}
    <LazyMobileView loader={loadDesktopAppShell} />
  {/if}
</main>
