<script lang="ts">
  import { onMount, tick as flushDom } from 'svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { getAllWindows, getCurrentWindow } from '@tauri-apps/api/window';
  import {
    getGuiProxyModeStatus,
    getGuiTrafficStats,
    getGuiTunStatus,
  } from '$lib/services/core';
  import {
    hideTrafficBall,
    restoreMainWindow,
    snapTrafficBallToEdge,
    clampTrafficBallSize,
    stepTrafficBallSize,
    TRAFFIC_BALL_MAX_SIZE_LOGICAL,
    TRAFFIC_BALL_MIN_SIZE_LOGICAL,
    TRAFFIC_BALL_HIDDEN_EVENT,
    TRAFFIC_BALL_RUNTIME_CHANGED_EVENT,
    TRAFFIC_BALL_SHOWN_EVENT,
  } from '$lib/services/traffic-ball';
  import {
    ORB_THEMES,
    renderTrafficBallCanvas,
    resolveOrbTheme,
    type OrbThemeId,
  } from '$lib/services/traffic-ball-visual';
  import type { CoreEventStatus } from '$lib/types/core';
  import type { ProxyMode, TrafficRateSample } from '$lib/types/gui-api';

  const STALE_AFTER_MS = 2_500;
  const EDGE_SNAP_DEBOUNCE_MS = 180;
  const MODE_SYNC_INTERVAL_MS = 5_000;
  const RESIZE_DBLCLICK_GUARD_MS = 450;
  const THEME_STORAGE_KEY = 'znet-theme';

  type FormattedRate = { value: string; unit: string; compactUnit: string };

  let uploadBytesPerSecond = $state(0);
  let downloadBytesPerSecond = $state(0);
  let live = $state(false);
  let isDark = $state(false);
  let proxyMode = $state<ProxyMode>('rule');
  let tunEnabled = $state(false);
  let logicalSize = $state(54);
  let changingSize = $state(false);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let surfaceEl = $state<HTMLDivElement | null>(null);

  let surfaceVisible = false;
  let lastTrafficAt = 0;
  let lastResizeAt = 0;
  let modeSyncSeq = 0;
  let seedSnapshotInFlight: Promise<void> | null = null;

  const isMini = $derived(logicalSize <= 72);
  const isCompact = $derived(logicalSize <= 96);
  const useCompactUnit = $derived(logicalSize <= 96);
  const totalBytesPerSecond = $derived(
    Math.max(0, uploadBytesPerSecond) + Math.max(0, downloadBytesPerSecond),
  );
  const hasTraffic = $derived(live && totalBytesPerSecond > 0);
  const downRate = $derived(splitRate(downloadBytesPerSecond));
  const upRate = $derived(splitRate(uploadBytesPerSecond));

  const themeId = $derived<OrbThemeId>(resolveOrbTheme(proxyMode, tunEnabled));
  const themeSpec = $derived(ORB_THEMES[themeId]);
  const palette = $derived(isDark ? themeSpec.dark : themeSpec.light);

  function rateActivity(bytesPerSecond: number): number {
    if (!Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) return 0;
    // Logarithmic curve: 1 KB/s -> ~0.07, 100 KB/s -> ~0.44, 10 MB/s -> ~0.81, 100 MB/s -> 1.0
    return Math.max(0.06, Math.min(1, (Math.log10(bytesPerSecond) - 2.6) / 5.4));
  }

  const targetEnergy = $derived(live ? rateActivity(totalBytesPerSecond) : 0);
  const targetUploadActivity = $derived(live ? rateActivity(uploadBytesPerSecond) : 0);
  const targetFillFrac = $derived(
    !live
      ? 0.12
      : totalBytesPerSecond > 0
        ? 0.175 + 0.08 * targetEnergy
        : 0.16,
  );

  const orbCssVars = $derived(
    [
      `--orb-text-main:${palette.textMain}`,
      `--orb-text-sub:${palette.textSub}`,
      `--orb-unit:${palette.unit}`,
      `--orb-divider:${palette.divider}`,
      `--orb-text-shadow:${palette.textShadow}`,
      `--orb-down:${palette.downArrow}`,
      `--orb-up:${palette.upArrow}`,
      `--orb-pill-bg:${palette.pillBg}`,
      `--orb-pill-border:${palette.pillBorder}`,
      `--orb-pill-shadow:${palette.pillShadow}`,
      `--orb-btn-bg:${palette.btnBg}`,
      `--orb-btn-border:${palette.btnBorder}`,
      `--orb-btn-fg:${palette.btnFg}`,
      `--orb-btn-hover-bg:${palette.btnHoverBg}`,
      `--orb-btn-hover-border:${palette.btnHoverBorder}`,
      `--orb-btn-hover-fg:${palette.btnHoverFg}`,
      `--orb-btn-disabled-bg:${palette.btnDisabledBg}`,
      `--orb-btn-disabled-border:${palette.btnDisabledBorder}`,
      `--orb-btn-disabled-fg:${palette.btnDisabledFg}`,
      `--orb-focus-ring:${palette.focusRing}`,
    ].join(';'),
  );

  function resolveDarkTheme(): boolean {
    if (typeof window === 'undefined') return false;
    let saved: string | null = null;
    try {
      saved = localStorage.getItem(THEME_STORAGE_KEY);
    } catch {
      saved = null;
    }
    if (saved === 'dark') return true;
    if (saved === 'light') return false;
    return window.matchMedia('(prefers-color-scheme: dark)').matches;
  }

  function syncTheme() {
    const dark = resolveDarkTheme();
    isDark = dark;
    document.documentElement.classList.toggle('dark', dark);
  }

  function resetTraffic() {
    uploadBytesPerSecond = 0;
    downloadBytesPerSecond = 0;
    live = false;
    lastTrafficAt = 0;
  }

  function invalidateModeSync() {
    modeSyncSeq += 1;
  }

  function seedTrafficSnapshot(): Promise<void> {
    if (seedSnapshotInFlight) return seedSnapshotInFlight;
    const startedTrafficAt = lastTrafficAt;
    const task = (async () => {
      try {
        const stats = await getGuiTrafficStats();
        if (!surfaceVisible) return;
        // Discard stale snapshot if a fresher real-time sample already arrived.
        if (lastTrafficAt !== startedTrafficAt) return;
        const up = Math.max(0, stats.uploadBytesPerSec);
        const down = Math.max(0, stats.downloadBytesPerSec);
        const hasExistingRate = live && (uploadBytesPerSecond > 0 || downloadBytesPerSecond > 0);
        if (stats.stable === false && hasExistingRate && up === 0 && down === 0) {
          lastTrafficAt = Date.now();
          return;
        }
        uploadBytesPerSecond = up;
        downloadBytesPerSecond = down;
        lastTrafficAt = Date.now();
        live = true;
      } catch {
        if (surfaceVisible && lastTrafficAt === startedTrafficAt) resetTraffic();
      }
    })().finally(() => {
      if (seedSnapshotInFlight === task) seedSnapshotInFlight = null;
    });
    seedSnapshotInFlight = task;
    return task;
  }

  async function syncRuntimeMode() {
    if (!surfaceVisible) return;
    const seq = ++modeSyncSeq;
    const [modeRes, tunRes] = await Promise.allSettled([
      getGuiProxyModeStatus(),
      getGuiTunStatus(),
    ]);
    if (!surfaceVisible || seq !== modeSyncSeq) return;
    if (modeRes.status === 'fulfilled' && modeRes.value?.currentMode) {
      const m = modeRes.value.currentMode;
      if (m === 'rule' || m === 'global' || m === 'direct') {
        proxyMode = m;
      }
    }
    if (tunRes.status === 'fulfilled' && tunRes.value) {
      const state = String(tunRes.value.state ?? '').toLowerCase();
      tunEnabled = Boolean(tunRes.value.enabled) || state === 'running' || state === 'started' || state === 'active';
    } else if (!live) {
      tunEnabled = false;
    }
  }

  function applyTraffic(sample: TrafficRateSample) {
    if (!surfaceVisible) return;
    uploadBytesPerSecond = Math.max(0, sample.uploadBytesPerSec);
    downloadBytesPerSecond = Math.max(0, sample.downloadBytesPerSec);
    lastTrafficAt = Date.now();
    live = sample.stable;
  }

  function splitRate(bytesPerSecond: number): FormattedRate {
    if (!Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) {
      return { value: '0', unit: 'KB/s', compactUnit: 'K' };
    }
    if (bytesPerSecond >= 999_500_000) {
      const n = bytesPerSecond / 1_000_000_000;
      return { value: n >= 99.95 ? String(Math.round(n)) : n.toFixed(1), unit: 'GB/s', compactUnit: 'G' };
    }
    if (bytesPerSecond >= 999_500) {
      const n = bytesPerSecond / 1_000_000;
      return { value: n >= 99.95 ? String(Math.round(n)) : n.toFixed(1), unit: 'MB/s', compactUnit: 'M' };
    }
    if (bytesPerSecond >= 999.5) {
      return { value: String(Math.max(1, Math.round(bytesPerSecond / 1_000))), unit: 'KB/s', compactUnit: 'K' };
    }
    return { value: String(Math.max(1, Math.round(bytesPerSecond))), unit: 'B/s', compactUnit: 'B' };
  }

  function formatFullRate(bytesPerSecond: number): string {
    if (!Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) return '0 KB/s';
    if (bytesPerSecond >= 1_000_000_000) return `${(bytesPerSecond / 1_000_000_000).toFixed(2)} GB/s`;
    if (bytesPerSecond >= 1_000_000) return `${(bytesPerSecond / 1_000_000).toFixed(2)} MB/s`;
    if (bytesPerSecond >= 1_000) return `${(bytesPerSecond / 1_000).toFixed(1)} KB/s`;
    return `${Math.round(bytesPerSecond)} B/s`;
  }

  function handleMouseDown(event: MouseEvent) {
    if (event.button !== 0 || event.detail !== 1) return;
    if ((event.target as Element).closest('.traffic-controls-dock')) return;
    void getCurrentWindow().startDragging().catch(() => {});
  }

  async function resize(direction: -1 | 1) {
    if (changingSize) return;
    const activeEl = typeof document !== 'undefined' ? document.activeElement : null;
    const focusedDir = activeEl instanceof HTMLButtonElement ? activeEl.dataset.resizeDir ?? null : null;
    lastResizeAt = Date.now();
    changingSize = true;
    try {
      logicalSize = await stepTrafficBallSize(direction, getCurrentWindow());
    } finally {
      changingSize = false;
      lastResizeAt = Date.now();
      if (focusedDir) {
        await flushDom();
        const sameBtn = surfaceEl?.querySelector<HTMLButtonElement>(
          `button.traffic-size-button[data-resize-dir="${focusedDir}"]`,
        );
        if (sameBtn && !sameBtn.disabled) {
          if (document.activeElement !== sameBtn) {
            sameBtn.focus({ preventScroll: true });
          }
        } else {
          const otherDir = focusedDir === '1' ? '-1' : '1';
          const otherBtn = surfaceEl?.querySelector<HTMLButtonElement>(
            `button.traffic-size-button[data-resize-dir="${otherDir}"]`,
          );
          if (otherBtn && !otherBtn.disabled) {
            otherBtn.focus({ preventScroll: true });
          } else {
            surfaceEl?.focus({ preventScroll: true });
          }
        }
      }
    }
  }

  function handleDoubleClick(event: MouseEvent) {
    if ((event.target as Element).closest('.traffic-controls-dock')) return;
    if (changingSize || Date.now() - lastResizeAt < RESIZE_DBLCLICK_GUARD_MS) return;
    restore();
  }

  function restore() {
    void restoreMainWindow();
  }

  function handleContextMenu(event: MouseEvent) {
    event.preventDefault();
    restore();
  }

  function handleKeyDown(event: KeyboardEvent) {
    if (event.key === 'Enter' || event.key === ' ') {
      if ((event.target as Element).closest('.traffic-controls-dock')) return;
      event.preventDefault();
      restore();
    } else if (event.key === '+' || event.key === '=') {
      event.preventDefault();
      void resize(1);
    } else if (event.key === '-' || event.key === '_') {
      event.preventDefault();
      void resize(-1);
    }
  }

  // Trigger a clean single-frame canvas redraw whenever theme/mode/size/live changes
  let scheduleDraw: (() => void) | null = null;
  $effect(() => {
    // Subscribe to reactive visual inputs
    void palette;
    void isDark;
    void live;
    void targetFillFrac;
    void targetEnergy;
    void targetUploadActivity;
    void logicalSize;
    void canvasEl;
    scheduleDraw?.();
  });

  onMount(() => {
    let mounted = true;
    let unlistenShown: UnlistenFn | null = null;
    let unlistenHidden: UnlistenFn | null = null;
    let unlistenTraffic: UnlistenFn | null = null;
    let unlistenRuntimeChanged: UnlistenFn | null = null;
    let unlistenStatus: UnlistenFn | null = null;
    let unlistenExit: UnlistenFn | null = null;
    let unlistenMainFocus: UnlistenFn | null = null;
    let unlistenMoved: UnlistenFn | null = null;
    let unlistenScaleChanged: UnlistenFn | null = null;
    let snapTimer: number | null = null;
    let rafId: number | null = null;
    let frameTimer: number | null = null;
    let staleTimer: number | null = null;
    let modeSyncTimer: number | null = null;
    let lastFrameMs = 0;

    // Smooth visual spring state (starts at a balanced composed phase for crisp initial frame)
    let animFill = targetFillFrac;
    let animEnergy = targetEnergy;
    let animUp = targetUploadActivity;
    let wavePhase = 1.65;
    let flowAngle = -0.85;
    let sparkleTime = 2.15;

    const ballWindow = getCurrentWindow();
    const darkMedia = window.matchMedia('(prefers-color-scheme: dark)');
    const motionMedia = window.matchMedia('(prefers-reduced-motion: reduce)');

    function syncCanvasBackingStore() {
      const canvas = canvasEl;
      if (!canvas) return null;
      const dpr = Math.min(3, Math.max(1, window.devicePixelRatio || 1));
      const cssW = Math.max(1, Math.round(canvas.clientWidth || logicalSize));
      const cssH = Math.max(1, Math.round(canvas.clientHeight || logicalSize));
      const targetW = Math.round(cssW * dpr);
      const targetH = Math.round(cssH * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
      return canvas.getContext('2d');
    }

    function paintCanvasFrame() {
      const ctx = syncCanvasBackingStore();
      if (!ctx || !canvasEl) return;
      renderTrafficBallCanvas(ctx, canvasEl.width, canvasEl.height, {
        palette,
        isDark,
        live,
        fillFrac: animFill,
        energy: animEnergy,
        uploadActivity: animUp,
        wavePhase,
        flowAngle,
        sparkleTime,
        logicalSize,
      });
    }

    function stopAnimationLoop() {
      if (frameTimer != null) {
        window.clearTimeout(frameTimer);
        frameTimer = null;
      }
      if (rafId != null) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
    }

    function drawable() {
      return mounted && surfaceVisible && !document.hidden;
    }

    function tick(now: number) {
      rafId = null;
      if (!drawable()) return;
      if (!live || motionMedia.matches) {
        animFill = targetFillFrac;
        animEnergy = targetEnergy;
        animUp = targetUploadActivity;
        paintCanvasFrame();
        return;
      }

      const frameBudgetMs = hasTraffic ? 33 : 66; // 30fps active, 15fps idle connected
      if (lastFrameMs > 0 && now - lastFrameMs < frameBudgetMs) {
        rafId = window.requestAnimationFrame(tick);
        return;
      }

      const dt = lastFrameMs > 0 ? Math.min(0.12, (now - lastFrameMs) / 1000) : 0.033;
      lastFrameMs = now;

      // Critically-damped spring interpolation so 1Hz samples flow smoothly
      const blend = 1 - Math.exp(-dt / 0.42);
      animFill += (targetFillFrac - animFill) * blend;
      animEnergy += (targetEnergy - animEnergy) * blend;
      animUp += (targetUploadActivity - animUp) * blend;

      wavePhase += dt * (0.95 + animEnergy * 2.15);
      flowAngle += dt * (0.58 + animEnergy * 1.15);
      sparkleTime += dt;

      paintCanvasFrame();
      // Sleep through frames we would discard, then align to the next repaint.
      frameTimer = window.setTimeout(() => {
        frameTimer = null;
        if (drawable()) rafId = window.requestAnimationFrame(tick);
      }, Math.max(0, frameBudgetMs - 16 - (performance.now() - now)));
    }

    function kickVisualLoop() {
      if (!drawable()) {
        stopAnimationLoop();
        return;
      }
      if (!live || motionMedia.matches) {
        stopAnimationLoop();
        lastFrameMs = 0;
      }
      // Coalesce event + reactive invalidations without resetting the frame budget.
      if (rafId == null && frameTimer == null) rafId = window.requestAnimationFrame(tick);
    }

    scheduleDraw = kickVisualLoop;

    async function syncLogicalSize() {
      try {
        const [size, scale] = await Promise.all([ballWindow.innerSize(), ballWindow.scaleFactor()]);
        if (!mounted) return;
        logicalSize = clampTrafficBallSize(Math.min(size.width, size.height) / scale);
      } catch {
        if (mounted && typeof window !== 'undefined') {
          logicalSize = clampTrafficBallSize(Math.min(window.innerWidth, window.innerHeight));
        }
      }
      kickVisualLoop();
    }

    syncTheme();
    void syncLogicalSize();

    const handleStorage = (event: StorageEvent) => {
      if (event.key === THEME_STORAGE_KEY || event.key === null) syncTheme();
    };
    const handleWindowResize = () => {
      void syncLogicalSize();
    };
    function stopTimers() {
      if (staleTimer != null) window.clearInterval(staleTimer);
      if (modeSyncTimer != null) window.clearInterval(modeSyncTimer);
      staleTimer = modeSyncTimer = null;
    }

    function expireTraffic() {
      if (lastTrafficAt > 0 && Date.now() - lastTrafficAt > STALE_AFTER_MS) resetTraffic();
    }

    function handleVisibilityChange() {
      stopTimers();
      if (drawable()) {
        expireTraffic();
        staleTimer = window.setInterval(expireTraffic, 1_000);
        modeSyncTimer = window.setInterval(() => void syncRuntimeMode(), MODE_SYNC_INTERVAL_MS);
      } else {
        lastFrameMs = 0;
      }
      kickVisualLoop();
    }

    darkMedia.addEventListener('change', syncTheme);
    motionMedia.addEventListener('change', kickVisualLoop);
    window.addEventListener('storage', handleStorage);
    window.addEventListener('resize', handleWindowResize);
    document.addEventListener('visibilitychange', handleVisibilityChange);

    // The WebView is created only for this surface. Treat it as active before
    // listeners settle so an early `shown` event cannot permanently gate off
    // all following traffic samples.
    surfaceVisible = true;
    void seedTrafficSnapshot();
    void syncRuntimeMode();
    handleVisibilityChange();

    void listen(TRAFFIC_BALL_SHOWN_EVENT, () => {
      resetTraffic();
      syncTheme();
      surfaceVisible = true;
      void syncLogicalSize();
      void seedTrafficSnapshot();
      void syncRuntimeMode();
      handleVisibilityChange();
    }).then((unlisten) => {
      if (mounted) unlistenShown = unlisten;
      else unlisten();
    });

    void listen(TRAFFIC_BALL_HIDDEN_EVENT, () => {
      surfaceVisible = false;
      invalidateModeSync();
      resetTraffic();
      handleVisibilityChange();
    }).then((unlisten) => {
      if (mounted) unlistenHidden = unlisten;
      else unlisten();
    });

    void ballWindow.isVisible().then((visible) => {
      if (!mounted || !visible || !surfaceVisible) return;
      void syncLogicalSize();
      if (!live && lastTrafficAt === 0) {
        void seedTrafficSnapshot();
      }
      kickVisualLoop();
    }).catch(() => {});

    void listen<TrafficRateSample>('traffic:rate-sampled', (event) => {
      applyTraffic(event.payload);
    }).then((unlisten) => {
      if (mounted) unlistenTraffic = unlisten;
      else unlisten();
    });

    void listen(TRAFFIC_BALL_RUNTIME_CHANGED_EVENT, () => {
      if (surfaceVisible) {
        void syncRuntimeMode();
      }
    }).then((unlisten) => {
      if (mounted) unlistenRuntimeChanged = unlisten;
      else unlisten();
    });

    void listen<CoreEventStatus>('gui:event-status', (event) => {
      if (['offline', 'disconnected', 'error', 'stopped'].includes(event.payload.status)) {
        invalidateModeSync();
        resetTraffic();
        tunEnabled = false;
        kickVisualLoop();
      }
    }).then((unlisten) => {
      if (mounted) unlistenStatus = unlisten;
      else unlisten();
    });

    void listen('core:process-exited', () => {
      invalidateModeSync();
      resetTraffic();
      tunEnabled = false;
      kickVisualLoop();
    }).then((unlisten) => {
      if (mounted) unlistenExit = unlisten;
      else unlisten();
    });

    // The main window remains the tray/menu authority. If it is restored by
    // any native path, simply hide this already-created transparent surface.
    void getAllWindows().then(async (windows) => {
      const main = windows.find((window) => window.label === 'main');
      if (!main) return;
      const unlisten = await main.onFocusChanged(({ payload: focused }) => {
        if (focused && surfaceVisible) void hideTrafficBall();
      });
      if (mounted) unlistenMainFocus = unlisten;
      else unlisten();
    }).catch(() => {});

    void ballWindow.onMoved(({ payload: position }) => {
      if (!surfaceVisible) return;
      if (snapTimer != null) window.clearTimeout(snapTimer);
      snapTimer = window.setTimeout(() => {
        snapTimer = null;
        void snapTrafficBallToEdge(ballWindow, position);
      }, EDGE_SNAP_DEBOUNCE_MS);
    }).then((unlisten) => {
      if (mounted) unlistenMoved = unlisten;
      else unlisten();
    }).catch(() => {});

    void ballWindow.onScaleChanged(() => {
      void syncLogicalSize();
    }).then((unlisten) => {
      if (mounted) unlistenScaleChanged = unlisten;
      else unlisten();
    }).catch(() => {});

    return () => {
      mounted = false;
      scheduleDraw = null;
      stopAnimationLoop();
      darkMedia.removeEventListener('change', syncTheme);
      motionMedia.removeEventListener('change', kickVisualLoop);
      window.removeEventListener('storage', handleStorage);
      window.removeEventListener('resize', handleWindowResize);
      document.removeEventListener('visibilitychange', handleVisibilityChange);
      stopTimers();
      if (snapTimer != null) window.clearTimeout(snapTimer);
      unlistenShown?.();
      unlistenHidden?.();
      unlistenTraffic?.();
      unlistenRuntimeChanged?.();
      unlistenStatus?.();
      unlistenExit?.();
      unlistenMainFocus?.();
      unlistenMoved?.();
      unlistenScaleChanged?.();
    };
  });
</script>

<svelte:head>
  <title>ZNet Sink Traffic</title>
</svelte:head>

<div
  bind:this={surfaceEl}
  class="traffic-ball"
  class:dark={isDark}
  class:live
  class:flowing={hasTraffic}
  class:compact={isCompact}
  class:mini={isMini}
  class:compact-unit={useCompactUnit}
  data-orb-theme={themeId}
  style={orbCssVars}
  role="button"
  tabindex="0"
  title={`${themeSpec.description} · 拖动移动 · 双击或右键恢复主窗口`}
  onmousedown={handleMouseDown}
  ondblclick={handleDoubleClick}
  oncontextmenu={handleContextMenu}
  onkeydown={handleKeyDown}
  aria-label={`${themeSpec.description}，实时流量下载 ${formatFullRate(downloadBytesPerSecond)}，上传 ${formatFullRate(uploadBytesPerSecond)}。拖动可移动，双击恢复主窗口，悬浮后可调整大小。`}
>
  <!-- Layer 0-1: Static contact shadow, caustic shadow & crystal glass sphere base -->
  <svg class="orb-layer orb-shell-back" viewBox="0 0 100 100" aria-hidden="true">
    <defs>
      <radialGradient id="orb-contact-shadow" cx="50%" cy="50%" r="50%">
        <stop offset="0%" stop-color={palette.dropShadow} />
        <stop offset="42%" stop-color={palette.causticShadow} />
        <stop offset="100%" stop-color="rgba(0,0,0,0)" />
      </radialGradient>

      <radialGradient id="orb-glass-body" cx="38%" cy="28%" r="72%">
        <stop offset="0%" stop-color={palette.shellCenter} stop-opacity="0.96" />
        <stop offset="58%" stop-color={palette.shellMid} stop-opacity="0.93" />
        <stop offset="86%" stop-color={palette.shellEdge} stop-opacity="0.95" />
        <stop offset="100%" stop-color={palette.shellEdge} stop-opacity="0.98" />
      </radialGradient>
    </defs>

    <ellipse cx="50" cy="92.8" rx="33" ry="4.8" fill="url(#orb-contact-shadow)" />
    <circle cx="50" cy="48.5" r="42.5" fill="url(#orb-glass-body)" />
  </svg>

  <!-- Layer 2-6: Dynamic 3D flowing liquid, internal caustics, 3D orbital flowing light & twinkling crystal stars -->
  <canvas bind:this={canvasEl} class="orb-layer orb-canvas" aria-hidden="true"></canvas>

  <!-- Layer 7: Crisp tabular sans-serif readout suspended inside the clear upper crystal chamber -->
  <span class="traffic-readout">
    {#if !live}
      <span class="traffic-offline">
        <svg class="offline-icon" viewBox="0 0 16 16" aria-hidden="true">
          <circle cx="8" cy="8" r="5.2" />
          <path d="M4.3 11.7L11.7 4.3" />
        </svg>
        <span class="offline-label">{isMini ? '离线' : '未连接'}</span>
      </span>
    {:else}
      <span class="traffic-rates" class:idle-zero={!hasTraffic}>
        <span class="rate-row rate-down">
          <svg class="rate-arrow" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M6 2.0v7.6M3.1 6.7L6 9.6l2.9-2.9" />
          </svg>
          <span class="rate-figure">
            <strong>{downRate.value}</strong><small>{useCompactUnit ? downRate.compactUnit : downRate.unit}</small>
          </span>
        </span>

        {#if !isMini}
          <span class="rate-divider" aria-hidden="true"></span>
        {/if}

        <span class="rate-row rate-up">
          <svg class="rate-arrow" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M6 10.0V2.4M3.1 5.3L6 2.4l2.9 2.9" />
          </svg>
          <span class="rate-figure">
            <strong>{upRate.value}</strong><small>{useCompactUnit ? upRate.compactUnit : upRate.unit}</small>
          </span>
        </span>
      </span>
    {/if}
  </span>

  <!-- Layer 8-12: Front optical crystal glass reflections, softbox dome, bounce crescent & thick double rim -->
  <svg class="orb-layer orb-shell-front" viewBox="0 0 100 100" aria-hidden="true">
    <defs>
      <clipPath id="orb-front-clip">
        <circle cx="50" cy="48.5" r="42.2" />
      </clipPath>

      <linearGradient id="orb-dome-glow" x1="35%" y1="0%" x2="55%" y2="100%">
        <stop offset="0%" stop-color="#FFFFFF" stop-opacity={palette.topGlow} />
        <stop offset="52%" stop-color="#FFFFFF" stop-opacity={(palette.topGlow * 0.28).toFixed(2)} />
        <stop offset="100%" stop-color="#FFFFFF" stop-opacity="0" />
      </linearGradient>

      <linearGradient id="orb-thick-rim" x1="18%" y1="5%" x2="82%" y2="95%">
        {#if palette.prism}
          <stop offset="0%" stop-color="rgba(255,255,255,0.95)" />
          <stop offset="30%" stop-color="rgba(94,234,212,0.78)" />
          <stop offset="65%" stop-color="rgba(253,186,116,0.78)" />
          <stop offset="100%" stop-color="rgba(251,113,133,0.74)" />
        {:else}
          <stop offset="0%" stop-color={palette.rimTintTop} />
          <stop offset="48%" stop-color="rgba(255,255,255,0.18)" />
          <stop offset="100%" stop-color={palette.rimTintBot} />
        {/if}
      </linearGradient>

      <linearGradient id="orb-inner-wall" x1="20%" y1="0%" x2="80%" y2="100%">
        <stop offset="0%" stop-color="#FFFFFF" stop-opacity={isDark ? '0.44' : '0.88'} />
        <stop offset="45%" stop-color="#FFFFFF" stop-opacity="0.06" />
        <stop offset="100%" stop-color={palette.rimTintBot} stop-opacity={isDark ? '0.50' : '0.58'} />
      </linearGradient>

      <linearGradient id="orb-bottom-bounce" x1="20%" y1="100%" x2="80%" y2="0%">
        <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0" />
        <stop offset="50%" stop-color={palette.liqCrest} stop-opacity={isDark ? '0.72' : '0.86'} />
        <stop offset="100%" stop-color="#FFFFFF" stop-opacity="0" />
      </linearGradient>
    </defs>

    <g clip-path="url(#orb-front-clip)">
      <!-- Broad feathered studio softbox highlight dome (stops cleanly above readout) -->
      <path
        d="M 15 35 C 18 13, 39 5.5, 62 9.5 C 76 12, 83 20, 84 28 C 72 19, 55 17.5, 41 21 C 28 24.5, 20 31, 15 35 Z"
        fill="url(#orb-dome-glow)"
      />
      <!-- Soft inner specular oval reflection nestled inside upper-left glass shoulder -->
      <ellipse
        cx="34"
        cy="18.5"
        rx="14"
        ry="5.8"
        transform="rotate(-26 34 18.5)"
        fill="url(#orb-dome-glow)"
        fill-opacity={isDark ? '0.68' : '0.88'}
      />
      <!-- Crisp pinpoint specular glint on upper-right curvature (cleanly above readout even on hover) -->
      <ellipse
        cx="72.5"
        cy="18.8"
        rx="3.2"
        ry="1.25"
        transform="rotate(30 72.5 18.8)"
        fill="#FFFFFF"
        fill-opacity={isDark ? '0.52' : '0.84'}
      />
      <!-- Luminous lower-right lens bounce crescent -->
      <path
        d="M 27 83.5 C 42 90, 62 89.5, 76.5 79"
        fill="none"
        stroke="url(#orb-bottom-bounce)"
        stroke-width="2.1"
        stroke-linecap="round"
      />
    </g>

    <!-- Thick double-walled optical crystal glass contour -->
    <circle cx="50" cy="48.5" r="42.4" fill="none" stroke={palette.shellOuterRim} stroke-width="1.15" />
    <circle cx="50" cy="48.5" r="41.2" fill="none" stroke="url(#orb-thick-rim)" stroke-width="1.75" />
    <circle cx="50" cy="48.5" r="39.3" fill="none" stroke="url(#orb-inner-wall)" stroke-width="0.95" />
  </svg>

  <!-- Layer 13: Frosted crystal glass-bead resize controls (non-interactive until hovered/focused) -->
  <span class="traffic-controls-dock">
    {#if isCompact}
      <span class="traffic-size-stack">
        <span class="traffic-size-controls">
          <button data-slot="surface-button"
            type="button"
            class="traffic-size-button"
            data-resize-dir="-1"
            aria-label="缩小流量球"
            aria-busy={changingSize}
            title="缩小 (−)"
            disabled={logicalSize <= TRAFFIC_BALL_MIN_SIZE_LOGICAL}
            onmousedown={(event) => event.stopPropagation()}
            ondblclick={(event) => event.stopPropagation()}
            onclick={(event) => { event.stopPropagation(); void resize(-1); }}
          >
            <svg class="size-glyph" viewBox="0 0 12 12" aria-hidden="true">
              <path d="M2.6 6h6.8" />
            </svg>
          </button>
          <button data-slot="surface-button"
            type="button"
            class="traffic-size-button"
            data-resize-dir="1"
            aria-label="放大流量球"
            aria-busy={changingSize}
            title="放大 (+)"
            disabled={logicalSize >= TRAFFIC_BALL_MAX_SIZE_LOGICAL}
            onmousedown={(event) => event.stopPropagation()}
            ondblclick={(event) => event.stopPropagation()}
            onclick={(event) => { event.stopPropagation(); void resize(1); }}
          >
            <svg class="size-glyph" viewBox="0 0 12 12" aria-hidden="true">
              <path d="M2.6 6h6.8M6 2.6v6.8" />
            </svg>
          </button>
        </span>
        {#if !isMini}
          <span class="traffic-size-caption" aria-live="polite">{themeSpec.modeLabel} · {logicalSize}</span>
        {/if}
      </span>
    {:else}
      <span class="traffic-size-controls pill">
        <button data-slot="surface-button"
          type="button"
          class="traffic-size-button"
          data-resize-dir="-1"
          aria-label="缩小流量球"
          aria-busy={changingSize}
          title="缩小 (−)"
          disabled={logicalSize <= TRAFFIC_BALL_MIN_SIZE_LOGICAL}
          onmousedown={(event) => event.stopPropagation()}
          ondblclick={(event) => event.stopPropagation()}
          onclick={(event) => { event.stopPropagation(); void resize(-1); }}
        >
          <svg class="size-glyph" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M2.6 6h6.8" />
          </svg>
        </button>
        <span class="traffic-size-value" aria-live="polite">{logicalSize}</span>
        <button data-slot="surface-button"
          type="button"
          class="traffic-size-button"
          data-resize-dir="1"
          aria-label="放大流量球"
          aria-busy={changingSize}
          title="放大 (+)"
          disabled={logicalSize >= TRAFFIC_BALL_MAX_SIZE_LOGICAL}
          onmousedown={(event) => event.stopPropagation()}
          ondblclick={(event) => event.stopPropagation()}
          onclick={(event) => { event.stopPropagation(); void resize(1); }}
        >
          <svg class="size-glyph" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M2.6 6h6.8M6 2.6v6.8" />
          </svg>
        </button>
      </span>
    {/if}
  </span>
</div>

<style>
  :global(html),
  :global(body),
  :global(body > div) {
    width: 100vw;
    height: 100vh;
    margin: 0;
    padding: 0;
    overflow: hidden;
    background: transparent !important;
  }

  :global(html),
  :global(body) {
    user-select: none;
  }

  :global(body) {
    display: grid;
    place-items: center;
  }

  .traffic-ball {
    appearance: none;
    position: relative;
    isolation: isolate;
    width: min(100vw, 100vh);
    height: min(100vw, 100vh);
    aspect-ratio: 1 / 1;
    flex: 0 0 auto;
    min-width: 0;
    min-height: 0;
    padding: 0;
    margin: 0;
    border: 0;
    outline: 0;
    overflow: visible;
    cursor: grab;
    color: var(--orb-text-main);
    background: transparent;
    font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Display', 'Segoe UI Variable', var(--font-sans, system-ui, sans-serif);
    -webkit-font-smoothing: antialiased;
    transition: transform 160ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  .orb-layer {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    display: block;
    overflow: visible;
    pointer-events: none;
  }

  .orb-shell-back {
    z-index: 1;
  }

  .orb-canvas {
    z-index: 2;
  }

  .orb-shell-front {
    z-index: 4;
  }

  .traffic-readout {
    position: absolute;
    inset: 12vmin 10vmin 22vmin;
    z-index: 3;
    display: grid;
    place-items: center;
    pointer-events: none;
    transform: translateY(-2.5vmin) scale(1);
    transition: transform 180ms cubic-bezier(0.16, 1, 0.3, 1), opacity 140ms ease;
  }

  .traffic-ball.compact .traffic-readout {
    inset: 11vmin 8vmin 21vmin;
    transform: translateY(-2vmin) scale(1);
  }

  .traffic-ball.mini .traffic-readout {
    inset: 9.5vmin 6vmin 20vmin;
    transform: translateY(-2.2vmin) scale(1);
  }

  .traffic-rates {
    display: grid;
    grid-template-columns: auto auto;
    align-items: center;
    column-gap: 2.8vmin;
    row-gap: 0;
    text-shadow: var(--orb-text-shadow);
    transition: opacity 200ms ease;
  }

  .traffic-ball.mini .traffic-rates {
    column-gap: 1.8vmin;
    row-gap: 3.4vmin;
  }

  .traffic-rates.idle-zero {
    opacity: 0.74;
  }

  .rate-row {
    display: contents;
  }

  .rate-divider {
    grid-column: 1 / -1;
    width: 100%;
    height: 1px;
    margin: 3.4vmin 0;
    border-radius: 1px;
    background: linear-gradient(90deg, transparent 0%, var(--orb-divider) 22%, var(--orb-divider) 78%, transparent 100%);
  }

  .traffic-ball.compact-unit .rate-divider {
    margin: 3.8vmin 0;
  }

  .rate-arrow {
    width: 9.8vmin;
    height: 9.8vmin;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.25;
    stroke-linecap: round;
    stroke-linejoin: round;
    flex-shrink: 0;
  }

  .traffic-ball.compact-unit .rate-arrow {
    width: 11vmin;
    height: 11vmin;
    stroke-width: 2.3;
  }

  .traffic-ball.mini .rate-arrow {
    width: 11.8vmin;
    height: 11.8vmin;
    stroke-width: 2.35;
  }

  .rate-down .rate-arrow {
    color: var(--orb-down);
  }

  .rate-up .rate-arrow {
    color: var(--orb-up);
  }

  .rate-figure {
    display: inline-flex;
    align-items: baseline;
    gap: 1.5vmin;
    font-variant-numeric: tabular-nums;
    line-height: 1;
    white-space: nowrap;
  }

  .traffic-ball.compact-unit .rate-figure {
    gap: 1.1vmin;
  }

  .rate-figure strong {
    font-size: 14.8vmin;
    font-weight: 680;
    letter-spacing: -0.035em;
    line-height: 1;
  }

  .rate-down .rate-figure strong {
    color: var(--orb-text-main);
  }

  .rate-up .rate-figure strong {
    color: var(--orb-text-sub);
  }

  .rate-figure small {
    font-size: 8.6vmin;
    font-weight: 560;
    letter-spacing: -0.01em;
    color: var(--orb-unit);
    line-height: 1;
  }

  .traffic-ball.compact-unit .rate-figure strong {
    font-size: 16.5vmin;
  }

  .traffic-ball.compact-unit .rate-figure small {
    font-size: 10.5vmin;
  }

  .traffic-ball.mini .rate-figure strong {
    font-size: 18.2vmin;
  }

  .traffic-ball.mini .rate-figure small {
    font-size: 12vmin;
  }

  .traffic-offline {
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4.4vmin;
    text-shadow: var(--orb-text-shadow);
  }

  .offline-icon {
    width: 13.5vmin;
    height: 13.5vmin;
    fill: none;
    stroke: var(--orb-unit);
    stroke-width: 1.6;
    stroke-linecap: round;
    opacity: 0.85;
    flex-shrink: 0;
  }

  .traffic-ball.compact-unit .offline-icon {
    width: 15.5vmin;
    height: 15.5vmin;
  }

  .offline-label {
    font-size: 11.4vmin;
    font-weight: 600;
    letter-spacing: 0.02em;
    color: var(--orb-unit);
    line-height: 1;
  }

  .traffic-ball.compact-unit .offline-label {
    font-size: 13.5vmin;
  }

  /* Glass-bead hover controls: strictly non-interactive until visible so drag never misfires */
  .traffic-controls-dock {
    position: absolute;
    left: 50%;
    bottom: 19vmin;
    z-index: 6;
    transform: translate(-50%, 3.2vmin) scale(0.92);
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
    transition:
      opacity 150ms ease,
      transform 190ms cubic-bezier(0.16, 1, 0.3, 1),
      visibility 0s linear 160ms;
  }

  .traffic-ball.compact .traffic-controls-dock {
    top: 47.5%;
    bottom: auto;
    transform: translate(-50%, -50%) scale(0.92);
  }

  .traffic-size-stack {
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }

  .traffic-size-controls {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: clamp(4px, 6.5vmin, 6px);
  }

  .traffic-size-controls.pill {
    gap: clamp(3px, 2.2vmin, 6px);
    padding: clamp(2px, 1.3vmin, 3.5px) clamp(3px, 2.2vmin, 6px);
    border-radius: 999px;
    background: var(--orb-pill-bg);
    border: 1px solid var(--orb-pill-border);
    box-shadow: var(--orb-pill-shadow);
    backdrop-filter: blur(8px);
    -webkit-backdrop-filter: blur(8px);
  }

  .traffic-size-button {
    appearance: none;
    width: clamp(16px, 13.5vmin, 30px);
    height: clamp(16px, 13.5vmin, 30px);
    display: grid;
    place-items: center;
    padding: 0;
    border: 1px solid var(--orb-btn-border);
    border-radius: 50%;
    color: var(--orb-btn-fg);
    background: var(--orb-btn-bg);
    cursor: pointer;
    transition:
      background 120ms ease,
      border-color 120ms ease,
      color 120ms ease,
      transform 110ms ease;
  }

  .traffic-ball.compact .traffic-size-button {
    width: clamp(14px, 25vmin, 24px);
    height: clamp(14px, 25vmin, 24px);
    box-shadow: var(--orb-pill-shadow);
    backdrop-filter: blur(6px);
    -webkit-backdrop-filter: blur(6px);
  }

  .size-glyph {
    width: 58%;
    height: 58%;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.95;
    stroke-linecap: round;
    pointer-events: none;
  }

  .traffic-size-button:hover:not(:disabled),
  .traffic-size-button:focus-visible {
    border-color: var(--orb-btn-hover-border);
    background: var(--orb-btn-hover-bg);
    color: var(--orb-btn-hover-fg);
    outline: none;
  }

  .traffic-size-button:focus-visible {
    box-shadow: 0 0 0 2px var(--orb-focus-ring);
  }

  .traffic-size-button:active:not(:disabled) {
    transform: scale(0.88);
  }

  .traffic-size-button:disabled {
    cursor: default;
    background: var(--orb-btn-disabled-bg);
    border-color: var(--orb-btn-disabled-border);
    color: var(--orb-btn-disabled-fg);
    box-shadow: none;
  }

  .traffic-size-value {
    min-width: clamp(17px, 14.5vmin, 32px);
    font-size: clamp(8.5px, 7vmin, 13.5px);
    font-weight: 600;
    line-height: 1;
    color: var(--orb-unit);
    text-align: center;
    font-variant-numeric: tabular-nums;
  }

  .traffic-size-caption {
    font-size: 8.5px;
    font-weight: 620;
    line-height: 1;
    color: var(--orb-text-sub);
    text-shadow: var(--orb-text-shadow);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  /* Hover & focus interaction */
  .traffic-ball:not(.compact):hover .traffic-readout {
    transform: translateY(-8.2vmin) scale(0.84);
    transition-delay: 100ms;
  }

  .traffic-ball:not(.compact):focus-visible .traffic-readout,
  .traffic-ball:not(.compact):focus-within .traffic-readout {
    transform: translateY(-8.2vmin) scale(0.84);
    transition-delay: 0ms;
  }

  .traffic-ball.compact:hover .traffic-readout {
    opacity: 0;
    transform: translateY(-2vmin) scale(0.92);
    transition-delay: 130ms;
  }

  .traffic-ball.compact:focus-visible .traffic-readout,
  .traffic-ball.compact:focus-within .traffic-readout {
    opacity: 0;
    transform: translateY(-2vmin) scale(0.92);
    transition-delay: 0ms;
  }

  .traffic-ball:hover .traffic-controls-dock {
    opacity: 1;
    visibility: visible;
    pointer-events: auto;
    transform: translate(-50%, 0) scale(1);
    transition:
      opacity 150ms ease 135ms,
      transform 190ms cubic-bezier(0.16, 1, 0.3, 1) 135ms,
      visibility 0s linear 135ms;
  }

  .traffic-ball:focus-visible .traffic-controls-dock,
  .traffic-ball:focus-within .traffic-controls-dock {
    opacity: 1;
    visibility: visible;
    pointer-events: auto;
    transform: translate(-50%, 0) scale(1);
    transition:
      opacity 120ms ease 0ms,
      transform 160ms cubic-bezier(0.16, 1, 0.3, 1) 0ms,
      visibility 0s linear 0ms;
  }

  .traffic-ball.compact:hover .traffic-controls-dock,
  .traffic-ball.compact:focus-visible .traffic-controls-dock,
  .traffic-ball.compact:focus-within .traffic-controls-dock {
    transform: translate(-50%, -50%) scale(1);
  }

  /* Drag press immediately dismisses controls and focuses live speed */
  .traffic-ball:active:not(:has(.traffic-controls-dock:active)) {
    cursor: grabbing;
    transform: scale(0.96);
  }

  .traffic-ball:active:not(:has(.traffic-controls-dock:active)) .traffic-controls-dock {
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
    transition-delay: 0ms;
  }

  .traffic-ball:active:not(:has(.traffic-controls-dock:active)) .traffic-readout {
    opacity: 1;
    transform: translateY(-2vmin) scale(1);
    transition-delay: 0ms;
  }

  .traffic-ball:focus-visible::after {
    content: '';
    position: absolute;
    inset: 6.5vmin;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.6vmin var(--orb-focus-ring);
    pointer-events: none;
    z-index: 7;
  }
</style>
