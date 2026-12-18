import { NetworkProbeState } from '$lib/features/probes/network.svelte';
import { PolicyState } from '$lib/features/policies/state.svelte';
import { RuntimeObservation } from '$lib/features/runtime/observation.svelte';
import { runtimeSignals } from '$lib/features/observations/runtime-signals.svelte';
import {
  getGuiSelfTestSnapshot,
  getGuiConnectionStatus,
  guiConnect,
  guiDisconnect,
  startCoreProcess,
  restartCoreProcess,
  enableSystemProxy as enableSystemProxyCommand,
  disableSystemProxy as disableSystemProxyCommand,
  resetSystemProxy as resetSystemProxyCommand,
  getGuiProxyModeStatus,
  guiSetProxyMode,
  guiSelectPolicy,
  getGuiCoreOverview,
  getGuiRuntimeState,
  getGuiPolicyGroups,
  getConfigProxyNodes,
  getConfigPolicyGroups,
  getGuiZeroCapabilities,
  getGuiDeviceLoad,
  getGuiRecentDnsQueries,
  guiNetworkProbe,
  type NetworkProbeResult,
  trayUpdateStatus,
} from './core';
import { getAppConfig } from './core';
import { getGuiTunStatus, enableGuiTun, disableGuiTun, recoverGuiTun } from './tun';
import { effectiveForwardingReady, resolveHealthStatus } from './kernel-health';
import { store } from './store.svelte';
import { error as toastError, success as toastSuccess, warning as toastWarning } from './toast.svelte';
import { tracedOperation } from './telemetry';
import type {
  ConfigProxyNode,
  ClientScope,
  SelfTestSnapshot,
  ConnectionStatus,
  ProxyModeStatus,
  CoreOverview,
  GuiRuntimeStateSnapshot,
  GuiZeroCapabilities,
  PolicyGroup,
  ProxyMode,
} from '$lib/types/gui-api';
import type { GuiManagedTunStatus } from '$lib/types/tun';
import type { CommandResult, CommandOptions } from './command-result';
import { RuntimeStatusObserver } from './runtime-status-observer';


class GuiStateStore {
  private networkState = new NetworkProbeState({query: guiNetworkProbe, changed: () => { void this.refreshSelfTest(); }, error: (error) => this.errorMessage(error)});
  private policyState = new PolicyState({getGuiProxyModeStatus, getConfigProxyNodes, getConfigPolicyGroups, getGuiPolicyGroups, errorMessage: (error) => this.errorMessage(error)});
  private runtimeObservation = new RuntimeObservation();
  get selfTest() { return this.runtimeObservation.selfTest; }
  set selfTest(value: SelfTestSnapshot | null) { this.runtimeObservation.selfTest = value; }
  get connection() { return this.runtimeObservation.connection; }
  set connection(value: ConnectionStatus | null) { this.runtimeObservation.connection = value; }
  get connectionUpdatedAt() { return this.runtimeObservation.connectionUpdatedAt; }
  set connectionUpdatedAt(value: number) { this.runtimeObservation.connectionUpdatedAt = value; }
  get connectionError() { return this.runtimeObservation.connectionError; }
  set connectionError(value: string | null) { this.runtimeObservation.connectionError = value; }
  get selfTestUpdatedAt() { return this.runtimeObservation.selfTestUpdatedAt; }
  set selfTestUpdatedAt(value: number) { this.runtimeObservation.selfTestUpdatedAt = value; }
  get proxyMode() { return this.policyState.proxyMode; }
  set proxyMode(value: ProxyModeStatus | null) { this.policyState.proxyMode = value; }
  get coreOverview() { return this.runtimeObservation.coreOverview; }
  set coreOverview(value: CoreOverview | null) { this.runtimeObservation.coreOverview = value; }
  get policyGroups() { return this.policyState.policyGroups; }
  set policyGroups(value: PolicyGroup[]) { this.policyState.policyGroups = value; }
  get policyGroupsUpdatedAt() { return this.policyState.policyGroupsUpdatedAt; }
  set policyGroupsUpdatedAt(value: number) { this.policyState.policyGroupsUpdatedAt = value; }
  get policyGroupsError() { return this.policyState.policyGroupsError; }
  set policyGroupsError(value: string | null) { this.policyState.policyGroupsError = value; }
  get tunStatus() { return this.runtimeObservation.tunStatus; }
  set tunStatus(value: GuiManagedTunStatus | null) { this.runtimeObservation.tunStatus = value; }
  get tunStatusError() { return this.runtimeObservation.tunStatusError; }
  set tunStatusError(value: string | null) { this.runtimeObservation.tunStatusError = value; }
  get savedTunEnabled() { return this.runtimeObservation.savedTunEnabled; }
  set savedTunEnabled(value: boolean | undefined) { this.runtimeObservation.savedTunEnabled = value; }
  private tunStatusRefreshGate = this.runtimeObservation.tunGate;
  get configNodes() { return this.policyState.configNodes; }
  set configNodes(value: ConfigProxyNode[]) { this.policyState.configNodes = value; }
  get configPolicyGroups() { return this.policyState.configPolicyGroups; }
  set configPolicyGroups(value: PolicyGroup[]) { this.policyState.configPolicyGroups = value; }
  get networkProbe() { return this.networkState.result; }
  set networkProbe(value: NetworkProbeResult | null) { this.networkState.result = value; }
  get networkProbeLoading() { return this.networkState.loading; }
  set networkProbeLoading(value: boolean) { this.networkState.loading = value; }
  get networkProbeError() { return this.networkState.error; }
  set networkProbeError(value: string | null) { this.networkState.error = value; }

  get supportsTrafficStats() { return this.runtimeObservation.supportsTrafficStats; }
  set supportsTrafficStats(value: boolean) { this.runtimeObservation.supportsTrafficStats = value; }
  get supportsDeviceLoad() { return this.runtimeObservation.supportsDeviceLoad; }
  set supportsDeviceLoad(value: boolean) { this.runtimeObservation.supportsDeviceLoad = value; }
  get supportsRecentDnsQueries() { return this.runtimeObservation.supportsRecentDnsQueries; }
  set supportsRecentDnsQueries(value: boolean) { this.runtimeObservation.supportsRecentDnsQueries = value; }
  get supportsOutboundDeviceDiagnostics() { return this.runtimeObservation.supportsOutboundDeviceDiagnostics; }
  set supportsOutboundDeviceDiagnostics(value: boolean) { this.runtimeObservation.supportsOutboundDeviceDiagnostics = value; }
  get supportsSystemStack() { return this.runtimeObservation.supportsSystemStack; }
  set supportsSystemStack(value: boolean | null) { this.runtimeObservation.supportsSystemStack = value; }

  systemProxyRecoveryOpen = $state(false);
  isInitializing = $state(true);
  isLoading = $state(false);
  isConnecting = $state(false);
  liteConnectError = $state<string | null>(null);
  isDisconnecting = $state(false);
  isStartingCore = $state(false);
  isStoppingCore = $state(false);
  isSwitchingSystemProxy = $state(false);
  isSwitchingTun = $state(false);
  isSwitchingMode = $state(false);
  isSelectingPolicy = $state(false);
  /** True once the Rust host `runtime:state` projection is driving this store. */
  hostRuntimeStateActive = $state(false);

  private isInitialized = false;
  private lastStatusTick = -1;
  private lastRuntimeStateSeq = 0;
  private internetSharingWarningShown = false;
  private eventStreamLive = false;
  private lastEventHeartbeatAt = 0;
  private lastConnectionPollAt = 0;
  private lastSlowReconcileAt = 0;
  private connectionRefreshGate = this.runtimeObservation.connectionGate;
  private proxyModeRefreshGate = this.policyState.proxyModeRefreshGate;
  private runtimeStatusObserver = new RuntimeStatusObserver(async () => {
    // Commands own their readback. Background observation resumes afterwards;
    // do not gate on an observed process state, which may itself be stale.
    if (this.isStartingCore || this.isStoppingCore || this.isConnecting || this.isDisconnecting
      || this.isSwitchingSystemProxy || this.isSwitchingTun || this.isSwitchingMode || this.isSelectingPolicy) return;
    const now = Date.now();
    const streamHealthy = this.eventStreamLive
      && this.lastEventHeartbeatAt > 0
      && now - this.lastEventHeartbeatAt <= 10_000
      && !this.connectionError
      && !this.tunStatusError
      && !this.policyGroupsError;
    if (streamHealthy) {
      // Live IPC pushes drive policy/TUN/config transitions. Keep a ~10s OS
      // proxy ownership check and a ~30s low-frequency safety reconcile instead
      // of firing 4 IPC queries every 5 seconds. Use 8.5s / 28.5s thresholds
      // inside the 5s observer so 1-1500ms timer jitter or phase offset never
      // skips a 10s tick to 15s and collides with the 15s freshness boundary.
      const tasks: Promise<unknown>[] = [];
      if (now - this.lastConnectionPollAt >= 8_500) {
        this.lastConnectionPollAt = now;
        tasks.push(this.refreshConnectionStatus());
      }
      if (now - this.lastSlowReconcileAt >= 28_500) {
        this.lastSlowReconcileAt = now;
        tasks.push(this.refreshProxyMode(), this.refreshPolicyGroups(), this.refreshTunStatus());
      }
      if (tasks.length > 0) await Promise.allSettled(tasks);
      return;
    }
    this.lastConnectionPollAt = now;
    this.lastSlowReconcileAt = now;
    await Promise.allSettled([
      this.refreshConnectionStatus(), this.refreshProxyMode(),
      this.refreshPolicyGroups(), this.refreshTunStatus(),
    ]);
  });

  setEventStreamLive(live: boolean) {
    this.eventStreamLive = live;
    if (live) {
      const now = Date.now();
      this.lastEventHeartbeatAt = now;
      this.lastConnectionPollAt = now;
      this.lastSlowReconcileAt = now;
    } else {
      this.lastEventHeartbeatAt = 0;
    }
  }

  noteEventStreamHeartbeat(now = Date.now()) {
    if (!this.eventStreamLive) return;
    this.lastEventHeartbeatAt = now;
    // Live kernel pushes confirm the subscribed stream is active; keep the
    // already-confirmed connection & policy snapshots fresh between periodic
    // reconciles WITHOUT mutating reactive state on every event (otherwise
    // high-frequency flow/DNS/traffic pushes would invalidate Overview derived
    // state dozens of times per second). Refreshing once every 8s stays well
    // within the 15s freshness window while real disconnects/errors still
    // surface immediately via setEventStreamLive(false) or connectionError.
    if (
      this.connectionUpdatedAt > 0
      && now - this.connectionUpdatedAt >= 8_000
      && !this.connectionError
      && this.connection?.coreAvailable
    ) {
      this.connectionUpdatedAt = now;
    }
    if (
      this.policyGroupsUpdatedAt > 0
      && now - this.policyGroupsUpdatedAt >= 8_000
      && !this.policyGroupsError
      && !this.connectionError
      && this.connection?.coreAvailable
    ) {
      this.policyGroupsUpdatedAt = now;
    }
  }

  async initialize({ deferAutoConnect = false } = {}) {
    if (this.isInitialized) return;
    this.isInitialized = true;
    this.isInitializing = true;

    this.startPeriodicNetworkProbe();
    void this.probeNetwork();
    const initialRefresh = this.refreshAll();
    this.runtimeStatusObserver.start();

    // Tauri commands are asynchronous, so the shell can remain interactive
    // while the first runtime snapshot is collected. Runtime-changing actions
    // below still require their own authoritative observations before they can
    // be used.
    this.isInitializing = false;

    await initialRefresh;
    if (!this.isInitialized || deferAutoConnect) return;

    try {
      const appConfig = await getAppConfig();
      if (appConfig.startup.autoConnect) {
        await this.autoConnectForMode(
          appConfig.ui.uiMode === 'lite' ? 'lite' : 'pro',
          appConfig.systemProxy.tun.enabled,
        );
      }
    } catch {
      // Configuration errors must not prevent the rest of the UI from loading.
    }
  }

  private async autoConnectForMode(mode: 'lite' | 'pro', desiredTunEnabled?: boolean) {
    if (!this.connection?.coreAvailable) {
      // Kernel startup is asynchronous in Tauri. Give it one short retry, but
      // never make autoConnect itself responsible for starting/stopping Zero.
      await new Promise((resolve) => setTimeout(resolve, 1200));
      await Promise.allSettled([this.refreshConnectionStatus(), this.refreshTunStatus()]);
    }
    if (!this.connection?.coreAvailable) return;

    if (mode === 'lite') {
      // A profile-owned runtime.tun remains authoritative, but Lite still owns
      // the system-proxy side of its combined capture session. Explicit local
      // OFF must survive restarts when the profile itself does not own TUN.
      const profileOwnsTun = this.tunStatus?.configSource === 'profile';
      if (!profileOwnsTun && desiredTunEnabled === false) return;
      if (!this.isConnected) await this.connect();
      return;
    }

    if (this.connection.systemProxyEnabled === true) return;
    this.isConnecting = true;
    try {
      this.acceptConnectionCommand(await tracedOperation('proxy', 'connection.auto_connect', () => guiConnect()));
      await this.refreshPolicyPanels();
      await this.refreshSelfTest();
    } catch {
      await this.refreshConnectionStatus();
    } finally {
      this.isConnecting = false;
    }
  }

  private applyCapabilitiesSnapshot(caps: GuiZeroCapabilities) {
    const features = caps?.features ?? [];
    const surfaceTrafficOperable = store.interactionSurface.features.get('traffic')?.operable === true;
    this.supportsTrafficStats =
      caps.available
      && (features.includes('query') || features.includes('runtime_snapshot') || surfaceTrafficOperable);
    this.supportsDeviceLoad = caps.available && features.includes('device_load_v1');
    this.supportsRecentDnsQueries = caps.available && features.includes('dns_query_events_v1');
    this.supportsOutboundDeviceDiagnostics =
      caps.available && features.includes('outbound_device_diagnostics_v1');
    this.supportsSystemStack = caps.available
      ? features.some((f) => ['system-stack', 'stack', 'stack-status'].includes(f.toLowerCase()))
      : null;
    if (this.supportsDeviceLoad && !runtimeSignals.deviceLoad) {
      void this.refreshDeviceLoad();
    } else if (!this.supportsDeviceLoad) {
      runtimeSignals.deviceLoad = null;
      runtimeSignals.deviceLoadUpdatedAt = 0;
      runtimeSignals.deviceLoadHistory = [];
    }
    if (this.supportsRecentDnsQueries && !runtimeSignals.recentDnsQueriesUpdatedAt) {
      void this.refreshRecentDnsQueries(100);
    }
  }

  /**
   * Apply the single-owner runtime projection published by the Rust host.
   *
   * Guarded by the host's strictly monotonic `seq` so an older async pull can
   * never overwrite a fresher host push. Once host push delivery is active,
   * the legacy frontend 5s polling loop and WebView -> Rust tray bounce-back
   * stop automatically.
   */
  applyRuntimeStateSnapshot(
    snapshot: GuiRuntimeStateSnapshot,
    source: 'push' | 'pull' = 'push',
  ): boolean {
    if (!snapshot || snapshot.seq < this.lastRuntimeStateSeq) return false;
    if (snapshot.seq === this.lastRuntimeStateSeq) {
      if (source !== 'pull') return false;
      // A forced pull can return the full snapshot for the exact same `seq`
      // whose broadcast push omitted unchanged collections. Hydrate any
      // omitted collections without rolling back newer state.
      let hydrated = false;
      if (snapshot.policyGroups !== undefined) {
        this.policyGroups = snapshot.policyGroups;
        if (snapshot.policyGroupsUpdatedAtUnixMs > 0) {
          this.policyGroupsUpdatedAt = Date.now();
        }
        hydrated = true;
      }
      if (snapshot.configNodes !== undefined) {
        this.configNodes = snapshot.configNodes;
        hydrated = true;
      }
      if (snapshot.configPolicyGroups !== undefined) {
        this.configPolicyGroups = snapshot.configPolicyGroups;
        hydrated = true;
      }
      return hydrated;
    }
    this.lastRuntimeStateSeq = snapshot.seq;
    if (source === 'push' && !this.hostRuntimeStateActive) {
      this.hostRuntimeStateActive = true;
      this.runtimeStatusObserver.stop();
    }

    // Supersede any in-flight per-endpoint reads started before this snapshot.
    this.connectionRefreshGate.reset();
    this.tunStatusRefreshGate.reset();
    this.proxyModeRefreshGate.reset();
    this.runtimeObservation.overviewGate.reset();
    this.runtimeObservation.capabilitiesGate.reset();
    this.policyState.policyGroupsRefreshGate.reset();
    this.policyState.configNodesRefreshGate.reset();
    this.policyState.configPolicyGroupsRefreshGate.reset();

    const now = Date.now();
    this.eventStreamLive = snapshot.eventStreamStatus === 'subscribed';
    if (this.eventStreamLive) {
      this.lastEventHeartbeatAt = now;
    }

    this.connection = snapshot.connection;
    this.connectionError = snapshot.connectionError;
    if (snapshot.connection && !snapshot.connectionError) {
      this.connectionUpdatedAt = now;
    }
    this.coreOverview = snapshot.coreOverview;
    this.tunStatus = snapshot.tun;
    this.tunStatusError = snapshot.tunError;
    if (snapshot.savedTunEnabled !== undefined) {
      this.savedTunEnabled = snapshot.savedTunEnabled;
    } else if (snapshot.tun) {
      this.savedTunEnabled = snapshot.tun.desiredEnabled;
    }

    this.proxyMode = snapshot.proxyMode;
    this.policyState.modeError = snapshot.proxyModeError;
    if (snapshot.configNodes !== undefined) {
      this.configNodes = snapshot.configNodes;
    }
    if (snapshot.configPolicyGroups !== undefined) {
      this.configPolicyGroups = snapshot.configPolicyGroups;
    }
    if (snapshot.policyGroups !== undefined) {
      this.policyGroups = snapshot.policyGroups;
    }
    this.policyGroupsError = snapshot.policyGroupsError;
    if (snapshot.policyGroupsUpdatedAtUnixMs > 0) {
      this.policyGroupsUpdatedAt = now;
    } else if (!snapshot.connection?.coreAvailable) {
      this.policyGroupsUpdatedAt = 0;
    }

    if (snapshot.capabilities) {
      this.applyCapabilitiesSnapshot(snapshot.capabilities);
    }

    // Host already synced the desktop tray directly when emitting `runtime:state`.
    return true;
  }

  private async refreshViaHostState(force = true): Promise<boolean> {
    if (typeof getGuiRuntimeState !== 'function') return false;
    try {
      const snapshot = await getGuiRuntimeState(force);
      if (!snapshot || typeof snapshot.seq !== 'number') return false;
      this.applyRuntimeStateSnapshot(snapshot, 'pull');
      return true;
    } catch {
      return false;
    }
  }

  async refreshAll() {
    if (await this.refreshViaHostState(true)) {
      await Promise.allSettled([this.refreshSelfTest()]);
      return;
    }
    await Promise.allSettled([
      this.refreshSelfTest(),
      this.refreshConnectionStatus(),
      this.refreshProxyMode(),
      this.refreshCoreOverview(),
      this.refreshConfigNodes(),
      this.refreshConfigPolicyGroups(),
      this.refreshPolicyGroups(),
      this.refreshTunStatus(),
      this.refreshCapabilities(),
    ]);
  }

  /**
   * Coalesced runtime readback used when returning from background, Stage
   * Manager, minimize, or sleep/wake. Refreshes connection, TUN, proxy mode,
   * and policy latencies together so overview cards stay consistent.
   */
  async refreshForForegroundResume() {
    if (await this.refreshViaHostState(true)) {
      if (
        this.supportsDeviceLoad
        && (runtimeSignals.deviceLoadUpdatedAt === 0 || Date.now() - runtimeSignals.deviceLoadUpdatedAt > 12_000)
      ) {
        await this.refreshDeviceLoad();
      }
      return;
    }
    const tasks: Promise<unknown>[] = [
      this.refreshConnectionStatus(),
      this.refreshProxyMode(),
      this.refreshPolicyGroups(),
      this.refreshTunStatus(),
    ];
    if (this.supportsDeviceLoad) {
      tasks.push(this.refreshDeviceLoad());
    }
    await Promise.allSettled(tasks);
  }

  refreshOnTick(tick: number) {
    if (tick > 0 && tick !== this.lastStatusTick) {
      this.lastStatusTick = tick;
      if (this.hostRuntimeStateActive) {
        if (this.selfTest === null) void this.refreshSelfTest();
        return;
      }
      void this.refreshRuntimeState();
    }
  }

  async refreshSelfTest() {
    const gate = this.runtimeObservation.selfTestGate;
    const request = gate.begin();
    try {
      const snapshot = await getGuiSelfTestSnapshot();
      if (!gate.canApply(request)) return;
      this.selfTest = snapshot;
      this.selfTestUpdatedAt = Date.now();
      const internetSharingWarning = snapshot.checks.some((check) => {
        if (check.key !== 'internetSharing' || check.status !== 'warn') {
          return false;
        }
        const details = check.details as { active?: unknown } | null | undefined;
        return details?.active === true;
      });
      if (internetSharingWarning && !this.internetSharingWarningShown) {
        toastWarning('检测到 Windows 热点或网络共享；其他设备不会自动使用本机系统代理。');
      }
      this.internetSharingWarningShown = internetSharingWarning;
    } catch {
      if (!gate.canApply(request)) return;
      // Preserve the last trusted self-test snapshot through transient IPC
      // errors so primary connect/core/TUN controls do not permanently lock out.
    }
  }

  async refreshConnectionStatus() {
    const request = this.connectionRefreshGate.begin();
    try {
      const connection = await getGuiConnectionStatus();
      if (!this.connectionRefreshGate.canApply(request)) return;
      this.connection = connection;
      this.connectionUpdatedAt = Date.now();
      this.connectionError = null;
      this.syncTrayStatus();
    } catch (error) {
      if (!this.connectionRefreshGate.canApply(request)) return;
      this.connectionError = this.errorMessage(error);
      this.syncTrayStatus();
      // Preserve the last trusted ownership snapshot through a transient IPC
      // failure instead of making PID/proxy state flicker.
    }
  }

  private acceptConnectionCommand(connection: ConnectionStatus) {
    // A command acknowledgement supersedes reads started before that command.
    this.connectionRefreshGate.reset();
    this.connection = connection;
    this.connectionUpdatedAt = Date.now();
    this.connectionError = null;
    this.syncTrayStatus();
    return connection;
  }

  private confirmTunCommand(status: GuiManagedTunStatus) {
    this.tunStatusRefreshGate.reset();
    this.savedTunEnabled = status.desiredEnabled;
    this.tunStatusError = null;
    return status;
  }

  async refreshCoreOverview() {
    const gate = this.runtimeObservation.overviewGate;
    const request = gate.begin();
    try {
      const overview = await getGuiCoreOverview();
      if (gate.canApply(request)) this.coreOverview = overview;
    } catch {
      if (!gate.canApply(request)) return;
      this.coreOverview = null;
    }
  }

  async refreshProxyMode() {
    await this.policyState.refreshProxyMode();
    this.syncTrayStatus();
  }
  refreshConfigNodes() { return this.policyState.refreshConfigNodes(); }
  refreshConfigPolicyGroups() { return this.policyState.refreshConfigPolicyGroups(); }
  refreshPolicyGroups() { return this.policyState.refreshPolicyGroups(); }
  refreshNodeStateAfterConfigChange() { return this.policyState.refreshNodeStateAfterConfigChange(); }
  applyPolicyProbeCompleted(event: import('$lib/types/gui-api').PolicyProbeCompletedEvent) { this.policyState.applyPolicyProbeCompleted(event); }

  async refreshTunStatus() {
    const request = this.tunStatusRefreshGate.begin();
    try {
      const status = await getGuiTunStatus();
      if (!this.tunStatusRefreshGate.canApply(request)) return;
      this.tunStatus = status;
      this.savedTunEnabled = status.desiredEnabled;
      this.tunStatusError = null;
      this.syncTrayStatus();
    } catch (error) {
      if (!this.tunStatusRefreshGate.canApply(request)) return;
      this.tunStatusError = this.errorMessage(error);
      // Preserve observations but expose their uncertainty. Read the saved
      // intent separately so users can cancel ON while status is unavailable.
      const config = await getAppConfig().catch(() => null);
      if (this.tunStatusRefreshGate.canApply(request) && config) {
        this.savedTunEnabled = config.systemProxy.tun.enabled;
      }
    }
  }

  async refreshCapabilities() {
    const gate = this.runtimeObservation.capabilitiesGate;
    const request = gate.begin();
    try {
      const caps = await getGuiZeroCapabilities();
      if (!gate.canApply(request)) return;
      this.applyCapabilitiesSnapshot(caps);
    } catch {
      if (!gate.canApply(request)) return;
      // Kernel not connected yet; keep the optimistic default.
    }
  }

  async refreshDeviceLoad() {
    if (!this.supportsDeviceLoad) return;
    try {
      const snapshot = await getGuiDeviceLoad();
      if (snapshot) runtimeSignals.applyDeviceLoad(snapshot);
    } catch {
      // Older or temporarily busy kernels remain non-fatal.
    }
  }

  async refreshRecentDnsQueries(limit = 50) {
    if (!this.supportsRecentDnsQueries) return;
    try {
      const records = await getGuiRecentDnsQueries({ limit });
      runtimeSignals.seedDnsQueries(records);
    } catch {
      // Optional observation surface must not disrupt DNS inspection.
    }
  }

  private async refreshRuntimeState() {
    if (await this.refreshViaHostState(true)) {
      if (this.selfTest === null) await this.refreshSelfTest();
      return;
    }
    await Promise.allSettled([
      this.refreshConnectionStatus(),
      this.refreshCoreOverview(),
      this.refreshConfigNodes(),
      this.refreshPolicyGroups(),
      this.refreshTunStatus(),
      this.refreshCapabilities(),
      ...(this.selfTest === null ? [this.refreshSelfTest()] : []),
    ]);
  }

  private async refreshPolicyPanels() {
    if (await this.refreshViaHostState(true)) return;
    await Promise.allSettled([
      this.refreshProxyMode(),
      this.refreshCoreOverview(),
      this.refreshPolicyGroups(),
    ]);
  }

  private async refreshModeState() {
    if (await this.refreshViaHostState(true)) return;
    await Promise.allSettled([
      this.refreshConnectionStatus(),
      this.refreshProxyMode(),
      this.refreshCoreOverview(),
      this.refreshPolicyGroups(),
      this.refreshTunStatus(),
      this.refreshCapabilities(),
    ]);
  }

  private errorMessage(e: any): string {
    return typeof e?.message === 'string' ? e.message : typeof e === 'string' ? e : '未知错误';
  }

  syncTrayStatus(force = false) {
    if (this.hostRuntimeStateActive && !force) return;
    const kernelHealth = !this.connection?.coreAvailable
      ? 'unknown'
      : (() => {
          const forwarding = effectiveForwardingReady(this.coreOverview, this.connection);
          if (forwarding === false) return 'forwarding_blocked';
          const status = resolveHealthStatus(this.coreOverview, this.connection);
          if (status === 'unknown' || forwarding === undefined) return 'unknown';
          if (status === 'degraded') return 'degraded';
          return 'healthy';
        })();
    void trayUpdateStatus(
      this.isProcessRunning,
      this.isSystemProxyEnabled,
      this.isTunEnabled,
      this.connection?.systemProxyEnabled === true,
      this.connection !== null && !this.connectionError,
      this.proxyMode?.currentMode ?? null,
      kernelHealth,
    ).catch(() => {});
  }

  openSystemProxyRecovery() {
    this.systemProxyRecoveryOpen = true;
    // macOS toggles a check menu item before dispatch. Reapply observed state.
    this.syncTrayStatus(true);
  }

  probeNetwork() { return this.networkState.run(); }

  /** Compact-mode power lifecycle: system proxy + Zero TUN; Zero process stays alive. */
  async connect() {
    if (!this.canConnect) return;
    this.liteConnectError = null;
    this.isConnecting = true;
    this.isSwitchingTun = true;
    let systemProxyStarted = false;
    let tunStarted = false;
    try {
      if (this.connection?.systemProxyEnabled !== true) {
        const connection = this.acceptConnectionCommand(await tracedOperation('proxy', 'lite.system_proxy.enable', () => guiConnect()));
        systemProxyStarted = connection.systemProxyEnabled === true;
        if (!systemProxyStarted) throw new Error('系统代理未进入已开启状态');
      }

      const requireTun = this.supportsTunManagement;
      if (requireTun && !this.isTunEnabled) {
        this.tunStatus = this.confirmTunCommand(await tracedOperation('proxy', 'tun.enable', () => enableGuiTun()));
        tunStarted = this.tunStatus.enabled;
        if (!tunStarted) throw new Error('内核未确认 TUN 已启动');
      }

      await this.refreshRuntimeState();
      if (this.connection?.systemProxyEnabled !== true || (requireTun && !this.isTunEnabled)) {
        throw new Error(requireTun ? '简约模式要求系统代理与 TUN 同时开启' : '系统代理未进入已开启状态');
      }
      this.syncTrayStatus();
      toastSuccess('代理已开启');
      await this.refreshSelfTest();
    } catch (e: any) {
      if (tunStarted) {
        try {
          this.tunStatus = this.confirmTunCommand(await disableGuiTun());
        } catch {
          // Preserve the primary connection failure; refresh below exposes the
          // remaining runtime state if rollback itself fails.
        }
      }
      if (systemProxyStarted) {
        try {
          this.acceptConnectionCommand(await guiDisconnect());
        } catch {
          // Preserve the primary connection failure.
        }
      }
      this.liteConnectError = this.errorMessage(e);
      toastError(`连接失败: ${this.liteConnectError}`);
      await Promise.allSettled([this.refreshTunStatus(), this.refreshConnectionStatus()]);
    } finally {
      this.isSwitchingTun = false;
      this.isConnecting = false;
    }
  }

  async disconnect() {
    if (!this.canDisconnect) return;
    this.isDisconnecting = true;
    this.isSwitchingTun = true;
    try {
      if (this.isTunSwitchOn) {
        this.tunStatus = this.confirmTunCommand(await tracedOperation('proxy', 'tun.disable', () => disableGuiTun()));
        if (this.tunStatus.enabled) throw new Error('Zero 未确认 TUN 已关闭');
      }
      if (this.connection?.systemProxyEnabled === true) {
        this.acceptConnectionCommand(await tracedOperation('proxy', 'lite.system_proxy.disable', () => guiDisconnect()));
      }
      this.syncTrayStatus();
      toastSuccess('代理已关闭，内核保持运行');
      await this.refreshPolicyPanels();
    } catch (e: any) {
      toastError(`断开失败: ${this.errorMessage(e)}`);
      await Promise.allSettled([this.refreshTunStatus(), this.refreshConnectionStatus()]);
    } finally {
      this.isSwitchingTun = false;
      this.isDisconnecting = false;
    }
  }

  async startCore() {
    if (!this.canStartCore) return;
    this.isStartingCore = true;
    this.tunStatusRefreshGate.reset();
    try {
      const result = await tracedOperation('kernel', 'kernel.start', () => startCoreProcess());
      this.tunStatusRefreshGate.reset();
      if (result.tunRestoreError) toastWarning(`内核已启动，但 TUN 恢复失败：${result.tunRestoreError.message}`);
      else toastSuccess('内核监听已启动');
      await this.refreshRuntimeState();
      await this.refreshSelfTest();
    } catch (e: any) {
      toastError(`启动内核失败: ${this.errorMessage(e)}`);
      this.tunStatusRefreshGate.reset();
      await this.refreshRuntimeState();
    } finally {
      this.isStartingCore = false;
    }
  }

  invalidateTunObservation() {
    this.connectionRefreshGate.reset();
    this.proxyModeRefreshGate.reset();
    this.tunStatusRefreshGate.reset();
    this.policyState.policyGroupsRefreshGate.reset();
    this.policyState.policyGroupsUpdatedAt = 0;
    this.tunStatus = null;
    this.tunStatusError = '正在重启内核，等待确认 TUN 状态';
  }

  async restartCore() {
    if (!this.canRestartCore) return;
    this.isStoppingCore = true;
    // Runtime observations belong to the old Core instance. Drop the TUN
    // projection before the process generation changes, then rebuild it from
    // the new Core after restart.
    this.invalidateTunObservation();
    try {
      const result = await tracedOperation('kernel', 'kernel.restart', () => restartCoreProcess());
      this.tunStatusRefreshGate.reset();
      if (result.tunRestoreError) toastWarning(`内核已重启，但 TUN 恢复失败：${result.tunRestoreError.message}`);
      else toastSuccess('内核已重启');
      await this.refreshRuntimeState();
      await this.refreshSelfTest();
    } catch (e: any) {
      toastError(`重启内核失败: ${this.errorMessage(e)}`);
      this.tunStatusRefreshGate.reset();
      await this.refreshRuntimeState();
    } finally {
      this.isStoppingCore = false;
    }
  }

  private reportCommandConfirmation(confirmed: boolean, success: string, unconfirmed: string, notify = true): CommandResult {
    if (confirmed) { if (notify) toastSuccess(success); return { ok: true }; }
    if (notify) toastWarning(unconfirmed);
    return { ok: false, message: unconfirmed };
  }

  async enableSystemProxy({ notify = true }: CommandOptions = {}): Promise<CommandResult> {
    if (!this.canEnableSystemProxy) return { ok: false, message: '当前无法开启系统代理，请检查内核与配置状态' };
    this.isSwitchingSystemProxy = true;
    try {
      await tracedOperation('proxy', 'system_proxy.enable', () => enableSystemProxyCommand());
      await this.refreshRuntimeState();
      await this.refreshSelfTest();
      return this.reportCommandConfirmation(!this.connectionError && this.isSystemProxyEnabled && this.connection?.systemProxyEnabled === true, '系统代理已接管', '开启请求已完成，但尚未确认系统代理接管状态，请重新检查', notify);
    } catch (e: any) {
      if (notify) toastError(`开启系统代理失败: ${this.errorMessage(e)}`);
      await this.refreshRuntimeState();
      return { ok: false, message: this.errorMessage(e) };
    } finally {
      this.isSwitchingSystemProxy = false;
    }
  }

  async disableSystemProxy({ notify = true }: CommandOptions = {}): Promise<CommandResult> {
    if (!this.canDisableSystemProxy) return { ok: false, message: '系统代理正在切换，请稍后重试' };
    this.isSwitchingSystemProxy = true;
    try {
      await tracedOperation('proxy', 'system_proxy.disable', () => disableSystemProxyCommand());
      await this.refreshConnectionStatus();
      return this.reportCommandConfirmation(!this.connectionError && !this.isSystemProxyEnabled, '系统代理已关闭', '关闭请求已完成，但尚未确认系统代理状态，请重新检查', notify);
    } catch (e: any) {
      if (notify) toastError(`关闭系统代理失败: ${this.errorMessage(e)}`);
      await this.refreshConnectionStatus();
      return { ok: false, message: this.errorMessage(e) };
    } finally {
      this.isSwitchingSystemProxy = false;
    }
  }

  async toggleSystemProxy({ notify = true }: CommandOptions = {}) {
    if (this.isSystemProxyEnabled && this.connection?.systemProxyEnabled !== true) {
      const message = '系统代理已开启，但未由本应用接管。请点击“处理系统代理”选择接管或清除。';
      if (notify) toastWarning(message);
      return { ok: false, message };
    }
    if (this.connection?.systemProxyEnabled === true) {
      return this.disableSystemProxy({ notify });
    } else {
      return this.enableSystemProxy({ notify });
    }
  }

  async resetSystemProxy({ notify = true }: CommandOptions = {}): Promise<CommandResult> {
    if (!this.canResetSystemProxy) return { ok: false, message: '请等待正在进行的网络操作完成' };
    this.isSwitchingSystemProxy = true;
    try {
      await tracedOperation('proxy', 'system_proxy.reset', () => resetSystemProxyCommand());
      await this.refreshConnectionStatus();
      await this.refreshSelfTest();
      return this.reportCommandConfirmation(!this.connectionError && !this.isSystemProxyEnabled,
        '系统代理已清除', '清除请求已完成，但尚未确认系统代理关闭，请重新检查', notify);
    } catch (e: any) {
      if (notify) toastError(`清除系统代理失败: ${this.errorMessage(e)}`);
      await this.refreshConnectionStatus();
      return { ok: false, message: this.errorMessage(e) };
    } finally {
      this.isSwitchingSystemProxy = false;
    }
  }

  async enableTun({ notify = true }: CommandOptions = {}): Promise<CommandResult> {
    if (!this.canEnableTun) return { ok: false, message: '当前无法开启 TUN，请检查内核、配置与权限' };
    this.isSwitchingTun = true;
    this.tunStatusRefreshGate.reset();
    try {
      const status = await enableGuiTun();
      this.tunStatusRefreshGate.reset();
      this.tunStatus = status;
      await this.refreshRuntimeState();
      return this.reportCommandConfirmation(!this.tunStatusError && this.isTunEnabled && this.tunStatus?.healthy === true, 'TUN 已开启', this.tunStatus?.lastError || '开启请求已完成，但尚未确认 TUN 健康接管，请重新检查', notify);
    } catch (e: any) {
      if (notify) toastError(`开启 TUN 失败: ${this.errorMessage(e)}`);
      this.tunStatusRefreshGate.reset();
      await this.refreshTunStatus();
      await this.refreshConnectionStatus();
      return { ok: false, message: this.errorMessage(e) };
    } finally {
      this.isSwitchingTun = false;
    }
  }

  async recoverTun({ notify = true }: CommandOptions = {}): Promise<CommandResult> {
    if (this.isSwitchingTun || this.isCoreBusy || !this.isTunEnabled) return { ok: false, message: '请在 TUN 运行时重试网络恢复' };
    this.isSwitchingTun = true;
    this.tunStatusRefreshGate.reset();
    try {
      const status = await recoverGuiTun();
      this.tunStatusRefreshGate.reset();
      this.tunStatus = status;
      await this.refreshRuntimeState();
      return this.reportCommandConfirmation(!this.tunStatusError && this.isTunEnabled && this.tunStatus?.healthy === true && !this.tunStatus.lastError, 'TUN 路由检查通过', this.tunStatus?.lastError || '尚未确认 TUN 路由就绪', notify);
    } catch (e: any) {
      if (notify) toastError(`TUN 路由恢复失败: ${this.errorMessage(e)}`);
      this.tunStatusRefreshGate.reset();
      await this.refreshTunStatus();
      return { ok: false, message: this.errorMessage(e) };
    } finally {
      this.isSwitchingTun = false;
    }
  }

  async disableTun({ notify = true }: CommandOptions = {}): Promise<CommandResult> {
    if (!this.canDisableTun) return { ok: false, message: '当前无法关闭 TUN，请等待正在进行的操作完成' };
    this.isSwitchingTun = true;
    this.tunStatusRefreshGate.reset();
    try {
      const status = await disableGuiTun();
      this.tunStatusRefreshGate.reset();
      this.tunStatus = status;
      await this.refreshTunStatus();
      return this.reportCommandConfirmation(!this.tunStatusError && !this.isTunSwitchOn && !this.tunStatus?.lastError, 'TUN 已关闭', '关闭请求已完成，但尚未确认 TUN 与自动恢复设置，请重新检查', notify);
    } catch (e: any) {
      if (notify) toastError(`关闭 TUN 失败: ${this.errorMessage(e)}`);
      this.tunStatusRefreshGate.reset();
      await this.refreshTunStatus();
      return { ok: false, message: this.errorMessage(e) };
    } finally {
      this.isSwitchingTun = false;
    }
  }

  async toggleTun({ notify = true }: CommandOptions = {}) {
    if (this.isTunEnabled || (this.tunStatusError !== null && this.isTunDesiredEnabled)) {
      return this.disableTun({ notify });
    }
    if (!this.canEnableTun) {
      const message = this.tunStatusError
        ? 'TUN 状态尚未确认，请先重新检查'
        : '当前无法开启 TUN，请检查内核、配置与权限';
      if (notify) toastWarning(message);
      return { ok: false, message };
    }
    return this.enableTun({ notify });
  }

  async setProxyMode(mode: ProxyMode, { notify = true, globalOutbound, expectedScope }: CommandOptions & { globalOutbound?: string; expectedScope?: ClientScope } = {}): Promise<CommandResult> {
    if (this.isSwitchingMode || this.isCoreBusy || !this.connection?.coreAvailable || !this.proxyMode?.availableModes.includes(mode)) {
      return { ok: false, message: '当前无法切换代理模式，请检查内核状态与支持的模式' };
    }
    this.isSwitchingMode = true;
    try {
      const confirmed = await guiSetProxyMode(mode, false, globalOutbound, expectedScope);
      this.proxyModeRefreshGate.reset();
      this.proxyMode = confirmed;
      this.syncTrayStatus();
      await this.refreshModeState();
      return this.proxyMode?.currentMode === mode && (!globalOutbound || this.proxyMode.globalOutbound === globalOutbound)
        ? { ok: true }
        : { ok: false, message: globalOutbound ? '全局出口请求已提交，但尚未确认目标生效，请重新检查' : '模式请求已提交，但尚未确认生效，请重新检查' };
    } catch (e: any) {
      if (notify) toastError(`切换代理模式失败: ${this.errorMessage(e)}`);
      await this.refreshModeState();
      return { ok: false, message: this.errorMessage(e) };
    } finally {
      this.isSwitchingMode = false;
    }
  }

  async selectPolicy(policyTag: string, targetTag: string): Promise<CommandResult> {
    const group = this.policyGroups.find((item) => item.name === policyTag);
    if (this.isSelectingPolicy || this.isCoreBusy || !this.connection?.coreAvailable) return { ok: false, message: '内核未就绪或正在切换策略' };
    if (group?.kind?.toLowerCase() !== 'selector' || !group.outbounds.some((item) => item.tag === targetTag)) {
      return { ok: false, message: '只能选择手动策略组中的直接成员' };
    }
    this.isSelectingPolicy = true;
    try {
      const result = await guiSelectPolicy(policyTag, targetTag);
      if (!result.accepted) return { ok: false, message: result.message || '内核未接受此选择' };
      const refreshed = await this.refreshPolicyGroups();
      return refreshed && this.policyGroups.find((item) => item.name === policyTag)?.selected === targetTag
        ? { ok: true }
        : { ok: false, message: '选择已提交，但尚未确认实际出口，请重新检查' };
    } catch (error) {
      await this.refreshPolicyGroups();
      return { ok: false, message: this.errorMessage(error) };
    } finally { this.isSelectingPolicy = false; }
  }

  destroy() {
    this.isInitialized = false;
    this.hostRuntimeStateActive = false;
    this.lastRuntimeStateSeq = 0;
    this.runtimeStatusObserver.stop();
    this.runtimeObservation.invalidate();
    this.policyState.invalidate();
    this.connectionRefreshGate.reset();
    this.proxyModeRefreshGate.reset();
    this.stopPeriodicNetworkProbe();
  }

  private startPeriodicNetworkProbe() { this.networkState.start(); }
  private stopPeriodicNetworkProbe() { this.networkState.stop(); }

  moduleDiagnostics() {
    const coreAvailable = this.connection?.coreAvailable === true;
    const healthStatus = coreAvailable ? resolveHealthStatus(this.coreOverview, this.connection) : 'unknown';
    const forwardingReady = coreAvailable ? effectiveForwardingReady(this.coreOverview, this.connection) : undefined;
    const summary = !coreAvailable
      ? (this.connection?.processState === 'running' ? '进程存活，控制接口未就绪' : '尚未确认内核控制接口')
      : forwardingReady === false
        ? '控制接口可用 · 转发受限'
        : healthStatus === 'degraded'
          ? '控制接口可用 · 运行降级'
          : healthStatus === 'unknown' || forwardingReady === undefined
            ? '控制接口可用 · 健康待确认'
            : '控制接口可用';
    return [
      {id: 'observation', title: '连接与接管观测', state: this.connectionError || this.tunStatusError ? 'error' : this.connectionUpdatedAt ? 'ready' : 'idle',
        summary,
        error: this.connectionError || this.tunStatusError || (!coreAvailable ? (this.connection?.healthProbeError ?? null) : null),
        updatedAt: this.connectionUpdatedAt,
        facts: [
          {label: '控制接口', value: coreAvailable ? '可通信' : '未就绪'},
          {label: '转发状态', value: !coreAvailable ? '—' : forwardingReady === true ? '就绪' : forwardingReady === false ? '受限' : '待确认'},
          {label: '系统代理', value: this.isSystemProxyEnabled ? '开启' : '关闭'},
          {label: 'TUN 保存意图', value: this.savedTunEnabled === undefined ? '未设置' : this.savedTunEnabled ? '开启' : '关闭'},
        ]},
      {id: 'policies', title: '策略与配置节点', state: this.isSelectingPolicy || this.isSwitchingMode ? 'busy' : this.policyState.lastError ? 'error' : this.policyGroupsUpdatedAt ? 'ready' : 'idle',
        summary: `${this.policyGroups.length} 个运行策略组 · ${this.configNodes.length} 个配置节点`, error: this.policyState.lastError, updatedAt: this.policyGroupsUpdatedAt, facts: []},
      {id: 'network-probe', title: '网络探测', state: this.networkProbeLoading ? 'busy' : this.networkProbeError ? 'error' : this.networkState.updatedAt ? 'ready' : 'idle',
        summary: this.networkProbeLoading ? '探测进行中' : '由探测模块管理刷新与合并请求', error: this.networkProbeError, updatedAt: this.networkState.updatedAt, facts: []},
    ] as import('$lib/features/diagnostics/model').ModuleStatus[];
  }

  get isCaptureEnabled(): boolean {
    return this.isTunEnabled || this.isSystemProxyEnabled;
  }

  /** Whether the active kernel statically supports native TUN management. */
  get supportsTunManagement(): boolean {
    const tunFeature = store.interactionSurface.features.get('tun');
    if (tunFeature && !tunFeature.operable && tunFeature.reason?.includes('does not support')) {
      return false;
    }
    return true;
  }

  /** Lite power is fully on when required capture layers are active. */
  get isConnected(): boolean {
    if (!this.supportsTunManagement) {
      return this.connection?.systemProxyEnabled === true;
    }
    return this.isTunEnabled && this.connection?.systemProxyEnabled === true;
  }

  /** Actual OS proxy state; ownership controls mutation, not presentation. */
  get isSystemProxyEnabled(): boolean {
    return (this.connection?.systemProxyActualEnabled ?? this.connection?.systemProxyEnabled) === true;
  }

  get isTunEnabled(): boolean {
    return this.tunStatus?.enabled === true;
  }

  get isTunDesiredEnabled(): boolean {
    return (this.savedTunEnabled ?? this.tunStatus?.desiredEnabled) === true;
  }

  get isTunSwitchOn(): boolean {
    return this.isTunEnabled || this.isTunDesiredEnabled;
  }

  get isProcessRunning(): boolean {
    return this.connection?.coreAvailable === true || this.connection?.processState === 'running';
  }

  get isManagedProcessRunning(): boolean {
    return this.connection?.processState === 'running';
  }

  get isCoreBusy(): boolean {
    return this.isStartingCore
      || this.isStoppingCore
      || this.connection?.processState === 'starting'
      || this.connection?.processState === 'stopping';
  }

  get canConnect(): boolean {
    if (!this.connection || !this.selfTest || this.connectionError) return false;
    if (this.supportsTunManagement && this.isProcessRunning && (!this.tunStatus || this.tunStatusError)) return false;
    const selfTestBlocking = this.selfTest !== null && !this.selfTest.ready;
    const missingProxyConfig = this.selfTest !== null && !this.selfTest.activeProxyConfigId;
    return (!selfTestBlocking || this.isProcessRunning)
      && !missingProxyConfig
      && !this.isConnecting
      && !this.isDisconnecting
      && !this.isSwitchingTun
      && !this.isConnected;
  }

  get canDisconnect(): boolean {
    if (!this.connection) return false;
    return !this.isConnecting
      && !this.isDisconnecting
      && !this.isSwitchingTun
      && (this.isTunSwitchOn || this.connection?.systemProxyEnabled === true);
  }

  get canStartCore(): boolean {
    if (!this.connection || !this.selfTest) return false;
    // A missing proxy profile must not prevent the user from starting the
    // management-only kernel. System proxy/TUN actions keep their stricter
    // profile guards; only launch-critical self-test failures block startup.
    const launchBlocking = this.selfTest?.checks.some((check) =>
      check.status === 'fail'
      && check.key !== 'activeProxyConfig'
      && check.key !== 'activeProxyContent'
    ) ?? false;
    return !launchBlocking
      && !this.isCoreBusy
      && !this.isConnecting
      && !this.isDisconnecting
      && !this.isProcessRunning;
  }

  get canRestartCore(): boolean {
    return !this.isCoreBusy && !this.isSwitchingTun && !this.isConnecting && !this.isDisconnecting && this.isManagedProcessRunning;
  }

  get canEnableSystemProxy(): boolean {
    if (!this.connection || !this.selfTest) return false;
    const selfTestBlocking = this.selfTest !== null && !this.selfTest.ready;
    return (!selfTestBlocking || this.isProcessRunning)
      && !this.isSwitchingSystemProxy
      && !this.isCoreBusy
      && !this.isSwitchingTun
      && !this.isConnecting
      && !this.isDisconnecting
      && this.connection?.systemProxyEnabled !== true;
  }

  get canDisableSystemProxy(): boolean {
    return !this.isSwitchingSystemProxy
      && !this.isConnecting
      && !this.isDisconnecting
      && this.connection?.systemProxyEnabled === true;
  }

  get hasUnmanagedSystemProxy(): boolean {
    return this.isSystemProxyEnabled && this.connection?.systemProxyEnabled !== true;
  }

  get canResetSystemProxy(): boolean {
    // Rescue depends on in-flight client operations, not a stale process phase.
    return !this.isSwitchingSystemProxy && !this.isStartingCore && !this.isStoppingCore && !this.isSwitchingTun
      && !this.isConnecting && !this.isDisconnecting && !this.isInitializing;
  }

  get canEnableTun(): boolean {
    if (!this.connection || !this.tunStatus || this.connectionError || this.tunStatusError) return false;
    if (!this.supportsTunManagement || this.tunStatus.supported === false) return false;
    if (!this.selfTest && !this.isProcessRunning) return false;
    const selfTestBlocking = this.selfTest !== null && !this.selfTest.ready;
    return (!selfTestBlocking || this.isProcessRunning)
      && !this.isCoreBusy
      && !this.isSwitchingTun
      && !this.isConnecting
      && !this.isDisconnecting
      && !this.isTunEnabled;
  }

  get canRecoverTun(): boolean {
    return this.isProcessRunning
      && !!this.tunStatus
      && !this.connectionError
      && !this.tunStatusError
      && this.supportsTunManagement
      && this.isTunEnabled
      && !this.isCoreBusy
      && !this.isSwitchingTun
      && !this.isConnecting
      && !this.isDisconnecting;
  }

  get canDisableTun(): boolean {
    return !this.isCoreBusy && !this.isSwitchingTun && !this.isConnecting && !this.isDisconnecting && this.isTunSwitchOn;
  }

  get blockingIssues(): string[] {
    return this.selfTest?.blockingIssues ?? [];
  }
}

export const guiState = new GuiStateStore();
