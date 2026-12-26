import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { startGuiEvents, stopGuiEvents, appendLog, getGuiObservationSnapshot, mapRuntimeStateSnapshot } from '$lib/services/core';
import { overviewData } from '$lib/services/overview-data.svelte';
import { guiState } from '$lib/services/gui-state.svelte';
import { EventLifecycleQueue } from '$lib/services/event-lifecycle';
import { parseConnectionNetworkContext } from '$lib/services/connection-network';
import { warning as showWarningToast, success as showSuccessToast } from '$lib/services/toast.svelte';
import type { AppError, CoreEventStatus, GuiEventPayload, TunStatusEvent, StackStatusEvent } from '$lib/types/core';
import type { GuiConnectionItem, PolicyProbeCompletedEvent, TrafficRateSample } from '$lib/types/gui-api';

import { connectionObservations, type ConnectionDelta } from '$lib/features/observations/connections.svelte';
import {
  OVERVIEW_DIGEST_EVENT,
  overviewDigest,
  type OverviewObservabilityDigest,
} from '$lib/features/observations/overview-digest.svelte';
import { runtimeSignals } from '$lib/features/observations/runtime-signals.svelte';

type Incoming =
  | { kind: 'event'; payload: GuiEventPayload }
  | { kind: 'status'; payload: CoreEventStatus }
  | { kind: 'traffic'; payload: TrafficRateSample & { generation: number } };
type ProcessHealth = {
  generation: number;
  phase: 'unconfirmed' | 'responsive' | 'reconnecting' | 'recovered';
};
type ProcessRestarted = {
  generation?: number;
  capture?: {
    dnsCleanupFailed?: boolean;
    tunRestoreError?: AppError | null;
    systemProxyRestoreError?: AppError | null;
  };
};

const EVENT_NAME = 'gui:event';
const STATUS_NAME = 'gui:event-status';
const HOST_NETWORK_CHANGED_EVENT = 'host-network:changed';
const TRAFFIC_RATE_SAMPLE_EVENT = 'traffic:rate-sampled';
const RUNTIME_STATE_EVENT = 'runtime:state';

// ── Exported types ──

export type { ConnectionDelta } from '$lib/features/observations/connections.svelte';

export interface CoreWarning {
  code?: string;
  message: string;
  timestamp: number;
}

class CoreEventsService {
  // Host lifecycle and event subscription generations are unrelated.
  processPhase = $state<ProcessHealth['phase'] | 'unknown' | 'exited' | 'verifying' | 'capture_failed'>('unknown');
  private _processGeneration = 0;
  private _unlistenHealth: UnlistenFn | null = null;
  isSubscribed = $state(false);
  status = $state<'idle' | 'subscribed' | 'reconnecting' | 'offline' | 'error' | 'disconnected'>('idle');
  lastError = $state<string | null>(null);
  connectionTick = $state(0);
  get activeConnections() { return connectionObservations.activeConnections; }
  get connectionHistory() { return connectionObservations.connectionHistory; }

  // 日志刷新计数器（LogPanel 响应）
  logTick = $state(0);

  // 核心状态刷新计数器（CoreStatusCard 响应）
  statusTick = $state(0);

  // 端点状态推送计数器（NetworkEndpointsPanel 响应）
  endpointTick = $state(0);

  // 内核警告
  lastWarning = $state<CoreWarning | null>(null);
  warnings = $state<CoreWarning[]>([]);

  // v0.0.5+: TUN 虚拟网卡状态
  tunState = $state<'idle' | 'started' | 'stopped' | 'error'>('idle');
  tunStateMessage = $state<string | null>(null);

  // v0.0.5+: 内核网络栈状态（不是 GUI 系统代理开关）
  stackState = $state<'idle' | 'started' | 'stopped' | 'degraded'>('idle');
  stackMode = $state<string | null>(null);

  // 连接增量事件
  get deltaSeq() { return connectionObservations.deltaSeq; }
  private _scope = 0;
  private _starting: Incoming[] | null = null;
  private _startOverflow = false;

  private _unlistenEvent: UnlistenFn | null = null;
  private _unlistenStatus: UnlistenFn | null = null;
  private _unlistenProcess: UnlistenFn | null = null;
  private _unlistenRestart: UnlistenFn | null = null;
  private _unlistenHostNetwork: UnlistenFn | null = null;
  private _unlistenTrafficRate: UnlistenFn | null = null;
  private _unlistenOverviewDigest: UnlistenFn | null = null;
  private _unlistenRuntimeState: UnlistenFn | null = null;
  private _activeGeneration: number | null = null;
  private _lifecycle = new EventLifecycleQueue();
  private _retryTimer: ReturnType<typeof setTimeout> | null = null;
  private _retryAttempts = 0;

  private _stopped = true;
  private _clearRetryTimer() {
    if (this._retryTimer !== null) {
      clearTimeout(this._retryTimer);
      this._retryTimer = null;
    }
  }
  start(events?: string[]): Promise<void> {
    this._clearRetryTimer();
    return this._lifecycle.enqueue(() => this._start(events));
  }

  private async _start(events?: string[]) {
    this._clearRetryTimer();
    // The app lifecycle owns this stream. Repeated calls must not rotate the
    // backend generation because an older async start can otherwise overwrite
    // the active generation selected by a newer call.
    if (
      !this._stopped
      && this._activeGeneration !== null
      && this._unlistenEvent
      && this._unlistenStatus
      && this._unlistenProcess
      && this._unlistenHealth
      && this._unlistenRestart
      && this._unlistenHostNetwork
      && this._unlistenTrafficRate
      && this._unlistenOverviewDigest
      && this._unlistenRuntimeState
    ) {
      return;
    }
    this._stopped = false;
    this._scope++;
    this._activeGeneration = null;
    this._starting = [];
    this._startOverflow = false;

    try {
      // Listen before starting subscription so we don't miss status events.
      // Listener registration is part of the recoverable kernel boundary too:
      // a closed Tauri channel must become UI error state, not an unhandled
      // rejection that can tear down the page lifecycle.
      if (!this._unlistenEvent) {
        this._unlistenEvent = await listen<GuiEventPayload>(EVENT_NAME, (event) => {
          this._receive({ kind: 'event', payload: event.payload });
        });
      }
      if (!this._unlistenStatus) {
        this._unlistenStatus = await listen<CoreEventStatus>(STATUS_NAME, (event) => {
          this._receive({ kind: 'status', payload: event.payload });
        });
      }
      if (!this._unlistenHealth) {
        this._unlistenHealth = await listen<ProcessHealth>('core:process-health', ({ payload }) => {
          if (!this._acceptProcessEvent(payload.generation)) return;
          this.processPhase = payload.phase;
          this.statusTick++;
          if (payload.phase === 'recovered') showSuccessToast('内核已恢复，新连接已确认双向传输');
        });
      }
      if (!this._unlistenProcess) {
        this._unlistenProcess = await listen<{ generation?: number; reason: string; code: number | null; message: string }>('core:process-exited', (event) => {
          this._handleProcessExited(event.payload);
        });
      }
      if (!this._unlistenRestart) {
        this._unlistenRestart = await listen<ProcessRestarted>('core:process-restarted', (event) => {
          if (!this._acceptProcessEvent(event.payload.generation)) return;
          this.statusTick++;
          const capture = event.payload.capture;
          this.processPhase = capture?.dnsCleanupFailed || capture?.tunRestoreError || capture?.systemProxyRestoreError ? 'capture_failed' : 'verifying';
          if (capture?.dnsCleanupFailed) showWarningToast('内核重启前系统 DNS 清理失败，请检查接管状态', 8000);
          if (capture?.tunRestoreError) {
            showWarningToast(`内核重启后 TUN 恢复失败：${capture.tunRestoreError.message}`, 8000);
          }
          if (capture?.systemProxyRestoreError) {
            showWarningToast(`内核重启后系统代理恢复失败：${capture.systemProxyRestoreError.message}`, 8000);
          }
        });
      }
      if (!this._unlistenHostNetwork) {
        this._unlistenHostNetwork = await listen<{ reason: string; occurredAtUnixMs: number }>(
          HOST_NETWORK_CHANGED_EVENT,
          (event) => {
            if (event.payload.reason === 'core.version_restarted'
              || event.payload.reason === 'core.version_rollback'
              || event.payload.reason === 'core.endpoint_changed') {
              // The managed socket can move when an installation replaces a
              // manually selected executable. Retrying the old pinned address
              // cannot recover it: select a new generation from current settings.
              void this._restartForRuntimeChange().catch((error) => {
                console.warn('[ZNet] runtime event stream rebind failed', error);
              });
            }
            void guiState.probeNetwork();
            void guiState.refreshTunStatus?.();
          },
        );
      }
      if (!this._unlistenTrafficRate) {
        this._unlistenTrafficRate = await listen<TrafficRateSample & { generation: number }>(
          TRAFFIC_RATE_SAMPLE_EVENT,
          (event) => {
            this._receive({ kind: 'traffic', payload: event.payload });
          },
        );
      }
      if (!this._unlistenOverviewDigest) {
        this._unlistenOverviewDigest = await listen<OverviewObservabilityDigest>(
          OVERVIEW_DIGEST_EVENT,
          (event) => {
            if (this._stopped) return;
            if (event.payload.generation && this._activeGeneration && event.payload.generation !== this._activeGeneration) return;
            guiState.noteEventStreamHeartbeat();
            overviewDigest.apply(event.payload);
          },
        );
      }
      if (!this._unlistenRuntimeState) {
        this._unlistenRuntimeState = await listen<Record<string, unknown>>(
          RUNTIME_STATE_EVENT,
          (event) => {
            if (this._stopped || !event.payload || typeof event.payload !== 'object') return;
            guiState.noteEventStreamHeartbeat();
            const mapped = typeof mapRuntimeStateSnapshot === 'function'
              ? mapRuntimeStateSnapshot(event.payload)
              : event.payload as unknown as import('$lib/types/gui-api').GuiRuntimeStateSnapshot;
            guiState.applyRuntimeStateSnapshot?.(mapped, 'push');
          },
        );
      }

      const sub = await startGuiEvents(events);
      if (this._startOverflow) throw new Error('Observation startup event buffer overflow; retry subscription');
      this._activeGeneration = sub.generation;
      this._retryAttempts = 0;
      const pending = this._starting;
      this._starting = null;
      for (const incoming of pending ?? []) this._receive(incoming);
    } catch (e) {
      if (isUnsupportedStreamError(e)) {
        // Active kernel statically does not support Zero's live event stream.
        // Keep host runtime:state / process / network push listeners intact
        // and stop retrying instead of entering an error loop.
        this._starting = null;
        this._activeGeneration = null;
        this.isSubscribed = false;
        this._retryAttempts = 0;
        this.status = 'idle';
        this.lastError = null;
        guiState.setEventStreamLive(false);
        this._unlistenEvent?.();
        this._unlistenStatus?.();
        this._unlistenEvent = null;
        this._unlistenStatus = null;
        return;
      }
      const overflow = this._startOverflow;
      await this._stop();
      this.status = 'error';
      this.lastError = String(e);
      if (!overflow && this._retryAttempts < 5) {
        const delayMs = Math.min(15_000, 2_000 * (this._retryAttempts + 1));
        this._retryAttempts += 1;
        this._retryTimer = setTimeout(() => {
          this._retryTimer = null;
          void this.start(events);
        }, delayMs);
        if (typeof this._retryTimer === 'object' && this._retryTimer && 'unref' in this._retryTimer) {
          (this._retryTimer as { unref?: () => void }).unref?.();
        }
      }
    }
  }

  stop(): Promise<void> {
    this._clearRetryTimer();
    this._retryAttempts = 0;
    return this._lifecycle.enqueue(() => this._stop());
  }

  private _restartForRuntimeChange(): Promise<void> {
    return this._lifecycle.enqueue(async () => {
      // A pending runtime notification must not revive a disposed app stream.
      if (this._stopped) return;
      await this._stop();
      await this._start();
    });
  }

  private async _stop() {
    this._stopped = true;
    this._scope++;
    this._starting = null;
    connectionObservations.reset();
    runtimeSignals.resetAll();
    overviewDigest.reset();
    guiState.setEventStreamLive(false);
    try {
      await stopGuiEvents();
    } catch {
      // Listener teardown is still required when the backend is unavailable.
    }
    this._activeGeneration = null;
    this.isSubscribed = false;
    this.status = 'idle';
    this.stackState = 'idle';
    this.stackMode = null;
    this.tunState = 'idle';
    this.tunStateMessage = null;
    this._unlistenEvent?.();
    this._unlistenStatus?.();
    this.processPhase = 'unknown';
    this._unlistenHealth?.();
    this._unlistenHealth = null;
    this._unlistenProcess?.();
    this._unlistenRestart?.();
    this._unlistenHostNetwork?.();
    this._unlistenTrafficRate?.();
    this._unlistenOverviewDigest?.();
    this._unlistenRuntimeState?.();
    this._unlistenEvent = null;
    this._unlistenStatus = null;
    this._unlistenProcess = null;
    this._unlistenRestart = null;
    this._unlistenHostNetwork = null;
    this._unlistenTrafficRate = null;
    this._unlistenOverviewDigest = null;
    this._unlistenRuntimeState = null;
  }

  /** 获取并清空待处理的连接增量事件 */
  drainDeltas(): ConnectionDelta[] {
    return connectionObservations.drainDeltas();
  }

  /** 清除所有警告（用户确认后调用） */
  clearWarnings() {
    this.warnings = [];
  }

  private _receive(incoming: Incoming) {
    if (this._stopped) return;
    if (this._starting) {
      if (this._starting.length < 2_000) this._starting.push(incoming);
      else this._startOverflow = true;
      return;
    }
    if (incoming.payload.generation !== this._activeGeneration) return;
    if (incoming.kind === 'event') this._routeEvent(incoming.payload);
    else if (incoming.kind === 'traffic') {
      guiState.noteEventStreamHeartbeat();
      overviewData.applyTrafficRateSample(incoming.payload);
    } else this._handleStatus(incoming.payload);
  }

  private _handleStatus(status: CoreEventStatus) {
    if (this._stopped || status.generation !== this._activeGeneration) return;
    this._scope++;
    if (status.status !== 'subscribed') {
      connectionObservations.reset();
      runtimeSignals.resetAll();
      overviewDigest.reset();
      guiState.setEventStreamLive(false);
      this.stackState = 'idle';
      this.stackMode = null;
      this.tunState = 'idle';
      this.tunStateMessage = null;
    }

    switch (status.status) {
      case 'subscribed':
        this.isSubscribed = true;
        this.status = 'subscribed';
        this.lastError = null;
        guiState.setEventStreamLive(true);
        awaitIgnore(this._applyResyncSnapshot(status.response));
        this.statusTick++;
        break;
      case 'reconnecting':
        this.isSubscribed = false;
        this.status = 'reconnecting';
        overviewData.isLive = false;
        overviewData.finishRecovery?.(null);
        this.statusTick++;
        break;
      case 'offline':
        this.isSubscribed = false;
        this.status = 'offline';
        this.lastError = status.error?.message ?? 'core is not available';
        overviewData.isLive = false;
        overviewData.finishRecovery?.(null);
        this.statusTick++;
        break;
      case 'disconnected':
        this.isSubscribed = false;
        this.status = 'disconnected';
        overviewData.isLive = false;
        overviewData.finishRecovery?.(null);
        this.statusTick++;
        break;
      case 'stopped':
        this.isSubscribed = false;
        this.status = 'idle';
        overviewData.finishRecovery?.(null);
        this.statusTick++;
        break;
      case 'error':
        this.isSubscribed = false;
        this.status = 'error';
        this.lastError = status.error?.message ?? 'unknown error';
        overviewData.isLive = false;
        overviewData.finishRecovery?.(null);
        this.statusTick++;
        break;
    }
  }

  private _routeEvent(payload: GuiEventPayload) {
    const { generation: _gen, event } = payload;
    if (this._stopped) return;
    if (!event || typeof event !== 'object') return;
    if (_gen !== this._activeGeneration) return;

    const eventType = event.eventType;
    guiState.noteEventStreamHeartbeat();
    if (eventType.startsWith('connection.')) {
      if (!this.isSubscribed) return;
      // Periodic host snapshots and older envelopes may omit the instance.
      // Only a subscription baseline can change the bound kernel.
      if (event.coreInstanceId != null && event.coreInstanceId !== connectionObservations.runtimeId) return;
    }
    const eventPayload = event.payload;
    const data = this._eventData(eventPayload);
    const obj = data && typeof data === 'object'
      ? data as Record<string, unknown>
      : { eventType, sourceEventType: event.sourceEventType };
    const type = typeof obj['type'] === 'string' ? obj['type'] : '';
    const subtype = typeof obj['subtype'] === 'string' ? obj['subtype'] : '';

    if (eventType === 'traffic.sampled') {
      // The Rust traffic bridge emits one authoritative rate sample to both
      // the overview and floating ball. Keep this normalized event available
      // to other consumers without independently calculating another rate.
      return;
    }

    if (eventType === 'deviceLoad.sampled') {
      runtimeSignals.applyDeviceLoad(data);
      return;
    }

    if (eventType === 'dns.queryCompleted') {
      runtimeSignals.applyDnsQuery(data);
      return;
    }

    if (eventType === 'policy.passiveRelayHealthChanged') {
      runtimeSignals.applyPassiveRelayHealth(data);
      return;
    }

    if (eventType === 'endpoint.stateChanged') {
      this.endpointTick++;
      return;
    }

    if (eventType === 'policy.probeCompleted') {
      const probe = data as PolicyProbeCompletedEvent;
      if (probe?.policyTag && Array.isArray(probe.members)) {
        guiState.applyPolicyProbeCompleted(probe);
      }
      // When the Rust host projection is active, it already coalesces a
      // `runtime:state` refresh on `policy.probeCompleted`.
      if (!guiState.hostRuntimeStateActive) {
        awaitIgnore(guiState.refreshPolicyGroups());
      }
      return;
    }

    if (eventType === 'policy.selected') {
      if (!guiState.hostRuntimeStateActive) {
        awaitIgnore(guiState.refreshPolicyGroups());
      }
      return;
    }

    if (eventType === 'core.configChanged') {
      this._scope++;
      runtimeSignals.clearPassiveRelayHealth();
      awaitIgnore(this._refreshAfterConfigChanged());
      this.statusTick++;
      return;
    }

    // ── 内核状态变化（引擎启动/停止/降级）──
    if (eventType === 'core.statusChanged') {
      this._handleCoreStatus(data, event.sourceEventType);
      return;
    }

    // ── 内核警告通知 ──
    if (eventType === 'core.warning') {
      this._handleCoreWarning(data);
      return;
    }

    // ── v0.0.5+: TUN 虚拟网卡状态变化 ──
    if (eventType === 'tun.statusChanged') {
      this._handleTunStatus(data);
      return;
    }

    if (eventType === 'tun.error') {
      this._handleTunError(data);
      return;
    }

    // ── v0.0.5+: 内核网络栈状态变化（不是 GUI 系统代理开关）──
    if (eventType === 'stack.statusChanged') {
      this._handleStackStatus(data);
      return;
    }

    // ── 连接实时事件（增量更新）──
    if (eventType === 'connection.snapshot') {
      const connections = Array.isArray(data)
        ? data.map((item) => this._parseConnectionEvent(item)).filter((item): item is GuiConnectionItem => item !== null)
        : [];
      this._pushDelta({ type: 'snapshot', connections });
      this.connectionTick++;
      return;
    }

    if (eventType === 'connection.started' || eventType === 'connection.updated') {
      const conn = this._parseConnectionEvent(data);
      if (conn) {
        this._pushDelta({
          type: eventType === 'connection.started' ? 'started' : 'updated',
          connection: conn,
        });
      }
      this.connectionTick++;
      return;
    }

    if (eventType === 'connection.closed') {
      const conn = this._parseConnectionEvent(data);
      if (conn) {
        this._pushDelta({ type: 'completed', connection: conn });
      }
      this.connectionTick++;
      return;
    }

    // ── IPC 客户端连接/断开（诊断用，不驱动 UI）──
    if (eventType === 'core.ipcStatus') {
      this._handleIpcStatus(data);
      return;
    }

    // ── 未知事件 → 记录日志用于调试（但不要污染 UI）──
    if (eventType === 'core.unknownEvent') {
      this._logUnknownEvent(data, event.sourceEventType);
      return;
    }

    // ══ 以下为兜底路由：靠字段特征匹配原始内核事件（旧兼容路径）══
    // 新事件类型应在上方添加显式 handler，不应依赖此段匹配

    // Stats events
    if (
      type === 'stats' ||
      subtype === 'stats' ||
      this._hasAnyKey(obj, ['uploadSpeed', 'downloadSpeed', 'upload_speed', 'download_speed', 'txSpeed', 'rxSpeed', 'connections', 'connectionCount'])
    ) {
      overviewData.applyStatsEvent(obj);
      return;
    }

    // Runtime / node events
    if (
      type === 'runtime' ||
      type === 'config' ||
      this._hasAnyKey(obj, ['proxies', 'outbounds', 'nodes'])
    ) {
      overviewData.applyRuntimeEvent(obj);
      return;
    }

    // Log events
    if (
      type === 'log' ||
      subtype === 'log' ||
      (typeof obj['level'] === 'string' && typeof obj['message'] === 'string')
    ) {
      const level = (typeof obj['level'] === 'string' ? obj['level'] : 'info') as 'trace' | 'debug' | 'info' | 'warn' | 'error';
      const message = typeof obj['message'] === 'string' ? obj['message'] : JSON.stringify(obj);
      appendLog({ source: 'core', level, message, fields: obj }).catch(() => {});
      this.logTick++;
      return;
    }

    // Connection / flow events — signal live change so listeners can refresh
    if (
      type === 'flow' ||
      type === 'connection' ||
      typeof obj['flow_id'] === 'string' ||
      typeof obj['flowId'] === 'string'
    ) {
      this.connectionTick++;
      return;
    }
  }

  // ── 内核警告 ──

  private _handleCoreWarning(data: unknown) {
    const obj = data && typeof data === 'object' ? data as Record<string, unknown> : {};
    const code = typeof obj['code'] === 'string' ? obj['code'] : undefined;
    const message = typeof obj['message'] === 'string' ? obj['message'] : '内核引擎产生警告';

    const w: CoreWarning = { code, message, timestamp: Date.now() };
    this.lastWarning = w;
    this.warnings = [w, ...this.warnings].slice(0, 50);
    // engine.warning includes every tracing WARN/ERROR emitted by Zero. Those
    // high-volume operational records already enter the persistent CORE log
    // through the stderr pump; treating each one as a user notification makes
    // transient relay failures obscure the controls without offering an
    // actionable response.
  }

  private _handleCoreStatus(data: unknown, sourceEventType?: string) {
    const obj = data && typeof data === 'object' ? data as Record<string, unknown> : null;
    if (!obj) return;

    const healthy = typeof obj['healthy'] === 'boolean' ? obj['healthy'] : false;
    const processStopped = sourceEventType === 'engine.stopped'
      || obj['processAlive'] === false
      || obj['process_alive'] === false
      || (!healthy && sourceEventType === undefined && obj['healthStatus'] !== 'degraded' && obj['health_status'] !== 'degraded');

    if (healthy) {
      overviewData.isLive = true;
      awaitIgnore(this._fetchInitialState());
    } else if (processStopped) {
      overviewData.isLive = false;
      runtimeSignals.resetAll();
    } else {
      // Degraded-but-alive kernel keeps IPC and telemetry alive; only trigger
      // downstream status reconciliation without wiping live observations.
      overviewData.isLive = true;
    }
    this.statusTick++;
  }

  // ── v0.0.5+: TUN 虚拟网卡事件 ──

  private _handleTunStatus(data: unknown) {
    const obj = data && typeof data === 'object' ? data as Record<string, unknown> : {};
    const state = (typeof obj['state'] === 'string' ? obj['state'] : 'idle') as TunStatusEvent['state'];
    this.tunState = state;
    this.tunStateMessage = typeof obj['message'] === 'string' ? obj['message'] : null;

    if (state === 'error') {
      const msg = this.tunStateMessage ?? 'TUN interface error';
      showWarningToast(`TUN: ${msg}`, 5000);
    }
    if (!guiState.hostRuntimeStateActive) {
      void guiState.refreshTunStatus?.();
    }
  }

  private _handleTunError(data: unknown) {
    const obj = data && typeof data === 'object' ? data as Record<string, unknown> : {};
    this.tunState = 'error';
    this.tunStateMessage = typeof obj['message'] === 'string' ? obj['message'] : 'TUN interface error';
    showWarningToast(`TUN 错误: ${this.tunStateMessage}`, 6000);
    if (!guiState.hostRuntimeStateActive) {
      void guiState.refreshTunStatus?.();
    }
  }

  // ── 内核进程退出（崩溃监控线程通知）──
  private _acceptProcessEvent(generation?: number): boolean {
    if (this._stopped) return false;
    if (generation === undefined) return this._processGeneration === 0;
    if (!Number.isSafeInteger(generation) || generation < this._processGeneration) return false;
    this._processGeneration = generation;
    return true;
  }

  private _handleProcessExited(payload: { generation?: number; reason: string; code: number | null; message: string }) {
    if (!this._acceptProcessEvent(payload.generation)) return;
    this.processPhase = 'exited';
    this.statusTick++;
    if (payload.reason === 'gave_up') {
      showWarningToast('内核自动恢复已停止，请检查日志', 8000);
    } else if (payload.reason === 'watchdog') {
      showWarningToast('内核持续无响应，已结束原进程，正在重新连接', 8000);
    } else {
      const code = payload.code == null ? '' : `（退出码 ${payload.code}）`;
      showWarningToast(`内核已退出${code}，正在重新连接`, 8000);
    }
  }

  // ── v0.0.5+: 内核网络栈状态事件（不是 GUI 系统代理开关）──

  private _handleStackStatus(data: unknown) {
    const obj = data && typeof data === 'object' ? data as Record<string, unknown> : {};
    const state = (typeof obj['state'] === 'string' ? obj['state'] : 'idle') as StackStatusEvent['state'];
    this.stackState = state;
    this.stackMode = typeof obj['mode'] === 'string' ? obj['mode'] : null;

    if (state === 'degraded') {
      const msg = typeof obj['message'] === 'string' ? obj['message'] : 'stack degraded';
      showWarningToast(`网络栈降级: ${msg}`, 5000);
    }
  }

  // ── 连接增量 ──

  private _pushDelta(delta: ConnectionDelta) {
    connectionObservations.apply(delta);
  }

  private _parseConnectionEvent(data: unknown): GuiConnectionItem | null {
    if (!data || typeof data !== 'object') return null;
    const o = data as Record<string, unknown>;
    const flowId = typeof o['flowId'] === 'string' ? o['flowId'] : null;
    if (!flowId) return null;

    return {
      flowId,
      coreInstanceId: connectionObservations.runtimeId ?? undefined,
      revision: typeof o['revision'] === 'number' ? o['revision'] : undefined,
      state: typeof o['state'] === 'string' ? o['state'] : undefined,
      network: typeof o['network'] === 'string' ? o['network'] : 'tcp',
      source: typeof o['source'] === 'string' ? o['source'] : undefined,
      sourceIp: typeof o['sourceIp'] === 'string' ? o['sourceIp'] : undefined,
      sourcePort: typeof o['sourcePort'] === 'number' ? o['sourcePort'] : undefined,
      sourceMac: typeof o['sourceMac'] === 'string' ? o['sourceMac'] : undefined,
      processId: typeof o['processId'] === 'number' ? o['processId'] : undefined,
      processUid: typeof o['processUid'] === 'number' ? o['processUid'] : undefined,
      processName: typeof o['processName'] === 'string' ? o['processName'] : undefined,
      processPath: typeof o['processPath'] === 'string' ? o['processPath'] : undefined,
      destination: typeof o['destination'] === 'string' ? o['destination'] : '-',
      targetHost: typeof o['targetHost'] === 'string' ? o['targetHost'] : undefined,
      targetIp: typeof o['targetIp'] === 'string' ? o['targetIp'] : undefined,
      targetPort: typeof o['targetPort'] === 'number' ? o['targetPort'] : undefined,
      originalIp: typeof o['originalIp'] === 'string' ? o['originalIp'] : undefined,
      hostSource: typeof o['hostSource'] === 'string' ? o['hostSource'] : undefined,
      fakeIpReverseStatus: typeof o['fakeIpReverseStatus'] === 'string' ? o['fakeIpReverseStatus'] : undefined,
      sniffedHost: typeof o['sniffedHost'] === 'string' ? o['sniffedHost'] : undefined,
      inboundTag: typeof o['inboundTag'] === 'string' ? o['inboundTag'] : undefined,
      inboundProtocol: typeof o['inboundProtocol'] === 'string' ? o['inboundProtocol'] : undefined,
      outboundTag: typeof o['outboundTag'] === 'string' ? o['outboundTag'] : undefined,
      outboundProtocol: typeof o['outboundProtocol'] === 'string' ? o['outboundProtocol'] : undefined,
      remoteDestination: typeof o['remoteDestination'] === 'string' ? o['remoteDestination'] : undefined,
      networkContext: parseConnectionNetworkContext(o['networkContext']),
      policyTag: typeof o['policyTag'] === 'string' ? o['policyTag'] : undefined,
      routeMode: typeof o['routeMode'] === 'string' ? o['routeMode'] : undefined,
      routeAction: typeof o['routeAction'] === 'string' ? o['routeAction'] : undefined,
      matchedRuleIndex: typeof o['matchedRuleIndex'] === 'number' ? o['matchedRuleIndex'] : undefined,
      matchedRule: typeof o['matchedRule'] === 'string' ? o['matchedRule'] : undefined,
      selectionChain: Array.isArray(o['selectionChain'])
        ? o['selectionChain'].filter((item): item is string => typeof item === 'string')
        : [],
      relayChain: Array.isArray(o['relayChain'])
        ? o['relayChain'].filter((item): item is string => typeof item === 'string')
        : [],
      outcome: typeof o['outcome'] === 'string' ? o['outcome'] : undefined,
      closeReason: typeof o['closeReason'] === 'string' ? o['closeReason'] : undefined,
      failureStage: typeof o['failureStage'] === 'string' ? o['failureStage'] : undefined,
      failureCode: typeof o['failureCode'] === 'string' ? o['failureCode'] : undefined,
      failureMessage: typeof o['failureMessage'] === 'string' ? o['failureMessage'] : undefined,
      bytesUp: typeof o['bytesUp'] === 'number' ? o['bytesUp'] : 0,
      bytesDown: typeof o['bytesDown'] === 'number' ? o['bytesDown'] : 0,
      inboundRxBytes: typeof o['inboundRxBytes'] === 'number' ? o['inboundRxBytes'] : undefined,
      inboundTxBytes: typeof o['inboundTxBytes'] === 'number' ? o['inboundTxBytes'] : undefined,
      outboundRxBytes: typeof o['outboundRxBytes'] === 'number' ? o['outboundRxBytes'] : undefined,
      outboundTxBytes: typeof o['outboundTxBytes'] === 'number' ? o['outboundTxBytes'] : undefined,
      throughputUpBps: typeof o['throughputUpBps'] === 'number' ? o['throughputUpBps'] : undefined,
      throughputDownBps: typeof o['throughputDownBps'] === 'number' ? o['throughputDownBps'] : undefined,
      startedAtUnixMs: typeof o['startedAtUnixMs'] === 'number' ? o['startedAtUnixMs'] : undefined,
      lastActivityAtUnixMs: typeof o['lastActivityAtUnixMs'] === 'number' ? o['lastActivityAtUnixMs'] : undefined,
      endedAtUnixMs: typeof o['endedAtUnixMs'] === 'number' ? o['endedAtUnixMs'] : undefined,
      updatedAtUnixMs: typeof o['updatedAtUnixMs'] === 'number' ? o['updatedAtUnixMs'] : undefined,
      durationMs: typeof o['durationMs'] === 'number' ? o['durationMs'] : undefined,
    };
  }

  private _handleIpcStatus(data: unknown) {
    const obj = data && typeof data === 'object' ? data as Record<string, unknown> : {};
    console.debug('[ZNet] ipc status', {
      active: obj['active'],
      pipe: obj['pipe'],
      error: obj['error'],
    });
    // Diagnostic only — not surfaced to user UI
  }

  private _logUnknownEvent(data: unknown, sourceType: string) {
    const summary = data && typeof data === 'object'
      ? JSON.stringify(data).slice(0, 200)
      : String(data ?? 'null').slice(0, 200);
    console.debug('[ZNet] unknown core event', { sourceType, summary });
    // 不写入用户日志面板——这不是用户可操作的信息
  }

  private _hasAnyKey(obj: Record<string, unknown>, keys: string[]): boolean {
    return keys.some((k) => k in obj);
  }

  private _eventData(payload: unknown): unknown {
    if (!payload || typeof payload !== 'object') return payload;
    const obj = payload as Record<string, unknown>;
    return 'data' in obj ? obj['data'] : payload;
  }

  // ── Auto-reconnect with exponential backoff ──

  private async _applyResyncSnapshot(snapshot: unknown, includeConnections = true) {
    if (!snapshot || typeof snapshot !== 'object') {
      if (includeConnections) await this._fetchInitialState();
      return;
    }

    const data = snapshot as Record<string, unknown>;
    const stats = data['stats'];
    const runtime = data['runtime'];
    const policies = data['policies'];
    const connectionSnapshot = data['connections'];

    if (stats && typeof stats === 'object') {
      overviewData.applyStatsEvent(stats as Record<string, unknown>);
    }
    if (runtime && typeof runtime === 'object') {
      overviewData.applyRuntimeEvent(runtime as Record<string, unknown>);
    }
    if (policies) overviewData.applyPolicyEvent(policies);
    // Apply the baseline synchronously. Awaiting another feature here lets
    // its delayed response overwrite connection deltas that arrived meanwhile.
    if (includeConnections) {
      const identity = runtime && typeof runtime === 'object' ? runtime as Record<string, unknown> : null;
      const runtimeId = identity?.['core_instance_id'] ?? identity?.['coreInstanceId'];
      connectionObservations.bindRuntime(typeof runtimeId === 'string' ? runtimeId : null);
    }
    if (includeConnections && connectionSnapshot && typeof connectionSnapshot === 'object') {
      const items = (connectionSnapshot as Record<string, unknown>)['items'];
      if (Array.isArray(items)) {
        const connections = items
          .map((item) => this._parseConnectionEvent(item))
          .filter((item): item is GuiConnectionItem => item !== null);
        this._pushDelta({ type: 'snapshot', connections });
        this.connectionTick++;
      }
    }

    if (policies && !guiState.hostRuntimeStateActive) await guiState.refreshPolicyGroups();
  }

  private async _fetchInitialState() {
    const scope = this._scope;
    try {
      const snapshot = await getGuiObservationSnapshot();
      if (this._stopped || scope !== this._scope) return;
      // Connection baselines are owned by the ordered subscription stream.
      // A concurrent read must never replace newer connection events.
      await this._applyResyncSnapshot(snapshot, false);
    } catch {
      // The subscription owner retries the authoritative baseline on failure.
    }
  }

  private async _refreshAfterConfigChanged() {
    // Config-derived nodes/groups establish the identity boundary first;
    // runtime snapshots fetched afterwards can no longer overwrite the new
    // profile with responses that began before configChanged.
    const scope = this._scope;
    await guiState.refreshNodeStateAfterConfigChange();
    if (!this._stopped && scope === this._scope) await this._fetchInitialState();
  }
}

function isUnsupportedStreamError(error: unknown): boolean {
  if (error && typeof error === 'object' && 'code' in error) {
    if ((error as { code?: unknown }).code === 'unsupported') return true;
  }
  const text = String(error ?? '');
  return text.includes('"code":"unsupported"') || text.includes('code: "unsupported"');
}

function awaitIgnore(promise: Promise<unknown>) {
  promise.catch(() => {});
}

export const coreEvents = new CoreEventsService();
