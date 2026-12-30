import { getCorePolicies } from '$lib/services/core';
import type { ProxyNode } from '$lib/types/protocol';
import type { TrafficRateSample, TrafficStats } from '$lib/types/gui-api';

const MAX_HISTORY = 300; // 5 minutes at 1-second sampling
const MIN_RATE_INTERVAL_MS = 500; // minimum interval for stable speed calculation

// ── Runtime / policy node extraction (varied data shapes from core IPC) ──

function extractNodes(data: unknown): ProxyNode[] {
  if (!data || typeof data !== 'object') return [];

  const obj = data as Record<string, unknown>;
  const candidates: unknown[] = [];

  for (const key of ['proxies', 'outbounds', 'nodes', 'proxyNodes', 'servers']) {
    const arr = obj[key];
    if (Array.isArray(arr)) candidates.push(...arr);
  }

  for (const key of ['proxy', 'inbounds', 'config']) {
    const sub = obj[key];
    if (sub && typeof sub === 'object' && !Array.isArray(sub)) {
      for (const subKey of ['proxies', 'outbounds', 'nodes']) {
        const arr = (sub as Record<string, unknown>)[subKey];
        if (Array.isArray(arr)) candidates.push(...arr);
      }
    }
  }

  return candidates.map((item, idx) => parseNode(item, idx)).filter(Boolean) as ProxyNode[];
}

function parseNode(item: unknown, index: number): ProxyNode | null {
  if (!item || typeof item !== 'object') return null;
  const obj = item as Record<string, unknown>;

  const name = obj['name'] || obj['tag'] || obj['id'];
  if (!name || typeof name !== 'string') return null;

  const protocol = (typeof obj['protocol'] === 'string' ? obj['protocol'] : '')
    || (typeof obj['type'] === 'string' ? obj['type'] : '')
    || 'ZNet';

  const host = obj['server'] || obj['address'] || obj['host'] || obj['domain'] || '';
  const port = obj['port'];
  const domain = typeof host === 'string'
    ? host + (typeof port === 'number' ? `:${port}` : '')
    : '';

  const delay = typeof obj['delay'] === 'number'
    ? obj['delay']
    : typeof obj['latency'] === 'number'
      ? obj['latency']
      : 0;

  return {
    id: typeof obj['id'] === 'string' ? obj['id'] : `${name}-${index}`,
    tag: name,
    name: name,
    protocol: protocol,
    delay: delay,
    domain: domain || 'zerodenet.org',
  };
}

function extractPolicyNodes(data: unknown): ProxyNode[] {
  const groups = valuesFromContainer(data, ['policies', 'outbound_groups', 'outboundGroups', 'policy_groups', 'policyGroups', 'groups', 'items']);
  const nodes = groups.flatMap((group) => {
    if (!group || typeof group !== 'object') return [];
    const obj = group as Record<string, unknown>;
    const selected = stringFrom(obj, ['selected', 'current', 'now', 'target']);
    return valuesFromContainer(obj, ['members', 'targets', 'children', 'outbounds', 'proxies', 'items'])
      .map((member, idx) => parsePolicyMember(member, selected, idx))
      .filter(Boolean) as ProxyNode[];
  });

  return dedupeNodes(nodes);
}

function parsePolicyMember(item: unknown, selected: string | null, index: number): ProxyNode | null {
  if (typeof item === 'string') {
    return { id: item, tag: item, name: item, protocol: 'Zero', delay: 0, domain: selected === item ? 'selected' : 'policy' };
  }
  if (!item || typeof item !== 'object') return null;

  const obj = item as Record<string, unknown>;
  const name = stringFrom(obj, ['tag', 'targetTag', 'target_tag', 'name', 'id', 'target']);
  if (!name) return null;

  const protocol = stringFrom(obj, ['kind', 'type', 'protocol']) ?? 'Zero';
  const delay = numberFrom(obj, ['delayMs', 'delay_ms', 'latencyMs', 'latency_ms', 'latency']) ?? 0;
  const alive = boolFrom(obj, ['alive', 'healthy', 'available']);
  const domain = stringFrom(obj, ['server', 'address', 'host', 'domain'])
    ?? (selected === name ? 'selected' : alive === false ? 'unavailable' : 'policy');

  return {
    id: stringFrom(obj, ['id']) ?? `${name}-${index}`,
    tag: name,
    name,
    protocol,
    delay,
    domain,
  };
}

function valuesFromContainer(data: unknown, keys: string[]): unknown[] {
  if (Array.isArray(data)) return data;
  if (!data || typeof data !== 'object') return [];

  const obj = data as Record<string, unknown>;
  for (const key of keys) {
    const value = obj[key];
    if (Array.isArray(value)) return value;
    if (value && typeof value === 'object') return Object.values(value);
  }

  return [];
}

function stringFrom(obj: Record<string, unknown>, keys: string[]): string | null {
  for (const key of keys) {
    const value = obj[key];
    if (typeof value === 'string' && value.trim()) return value.trim();
    if (typeof value === 'number' || typeof value === 'boolean') return String(value);
  }
  return null;
}

function numberFrom(obj: Record<string, unknown>, keys: string[]): number | null {
  for (const key of keys) {
    const value = obj[key];
    if (typeof value === 'number' && isFinite(value)) return value;
    if (typeof value === 'string') {
      const parsed = Number(value);
      if (isFinite(parsed)) return parsed;
    }
  }
  return null;
}

function boolFrom(obj: Record<string, unknown>, keys: string[]): boolean | null {
  for (const key of keys) {
    const value = obj[key];
    if (typeof value === 'boolean') return value;
    if (typeof value === 'string') {
      const normalized = value.toLowerCase();
      if (['true', 'yes', '1'].includes(normalized)) return true;
      if (['false', 'no', '0'].includes(normalized)) return false;
    }
  }
  return null;
}

function dedupeNodes(nodes: ProxyNode[]): ProxyNode[] {
  const seen = new Set<string>();
  return nodes.filter((node) => {
    const key = node.name.toLowerCase();
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

// ── Compact fallback: extract a number from raw data using known key variations ──

function pickNumber(data: Record<string, unknown>, keys: string[]): number {
  for (const key of keys) {
    const val = data[key];
    if (typeof val === 'number' && isFinite(val)) return val;
  }
  return 0;
}

function pickNumberRecursive(data: Record<string, unknown>, keys: string[]): number {
  for (const key of keys) {
    const val = data[key];
    if (typeof val === 'number' && isFinite(val)) return val;
  }

  // Try one level of nesting (raw IPC often wraps in `{ stats: {...} }` or `{ data: {...} }`)
  for (const wrapper of ['stats', 'data', 'traffic', 'result']) {
    const nested = data[wrapper];
    if (nested && typeof nested === 'object' && !Array.isArray(nested)) {
      for (const key of keys) {
        const val = (nested as Record<string, unknown>)[key];
        if (typeof val === 'number' && isFinite(val)) return val;
      }
    }
  }

  return 0;
}

// ── Store ──

class OverviewDataStore {
  speedHistory = $state.raw<{ up: number; down: number }[]>(
    Array.from({ length: MAX_HISTORY }, () => ({ up: 0, down: 0 })),
  );
  connectionHistory = $state.raw<number[]>([]);
  proxyNodes = $state.raw<ProxyNode[]>([]);
  activeConnections = $state(0);
  isLive = $state(false);
  isRecovering = $state(false);
  recoveryError = $state<string | null>(null);
  lastSampleAtUnixMs = $state(0);
  totalUpBytes = $state(0);
  totalDownBytes = $state(0);

  // Client capture-session deltas are separate from the kernel cumulative
  // counters shown by both overview modes. The session starts when
  // either system proxy or TUN becomes active and ends only after both stop.
  // Its values are deltas of the authoritative Zero cumulative counters.
  captureSessionActive = $state(false);
  captureSessionStartedAtUnixMs = $state<number | null>(null);
  captureSessionUpBytes = $state(0);
  captureSessionDownBytes = $state(0);
  private _sessionLastTotalUp = 0;
  private _sessionLastTotalDown = 0;
  private _sessionHasBaseline = false;

  // Coalesce high-frequency 1Hz reactive writes while the main window is hidden
  // so hidden WebViews avoid SVG/DOM repaints without losing traffic history or
  // capture-session byte totals.
  private _visible = true;
  private _pendingPublish = false;
  private _bufferedSpeedHistory: { up: number; down: number }[] = Array.from(
    { length: MAX_HISTORY },
    () => ({ up: 0, down: 0 }),
  );
  private _bufferedConnectionHistory: number[] = [];
  private _bufferedActiveConnections = 0;
  private _bufferedIsLive = false;
  private _bufferedLastSampleAtUnixMs = 0;
  private _bufferedTotalUpBytes = 0;
  private _bufferedTotalDownBytes = 0;
  private _bufferedSessionUpBytes = 0;
  private _bufferedSessionDownBytes = 0;

  // Speed calculation baseline (delta-based, matching Rust build_traffic_snapshot)
  private _lastBytesUp = 0;
  private _lastBytesDown = 0;
  private _lastSampleAt = 0;

  get totalUpMB() { return this.totalUpBytes / 1_000_000; }
  get totalDownMB() { return this.totalDownBytes / 1_000_000; }
  get captureSessionTotalBytes() { return this.captureSessionUpBytes + this.captureSessionDownBytes; }
  get latestSampleAtUnixMs() { return this._visible ? this.lastSampleAtUnixMs : this._bufferedLastSampleAtUnixMs; }
  get latestIsLive() { return this._visible ? this.isLive : this._bufferedIsLive; }

  setVisible(visible: boolean) {
    if (this._visible === visible) return;
    if (!visible) {
      // Snapshot current reactive fields into the hidden buffer before muting
      // publications so external writes (e.g. `overviewData.isLive = false`)
      // remain consistent.
      this._bufferedSpeedHistory = this.speedHistory.slice();
      this._bufferedConnectionHistory = this.connectionHistory.slice();
      this._bufferedActiveConnections = this.activeConnections;
      this._bufferedIsLive = this.isLive;
      this._bufferedLastSampleAtUnixMs = this.lastSampleAtUnixMs;
      this._bufferedTotalUpBytes = this.totalUpBytes;
      this._bufferedTotalDownBytes = this.totalDownBytes;
      this._bufferedSessionUpBytes = this.captureSessionUpBytes;
      this._bufferedSessionDownBytes = this.captureSessionDownBytes;
      this._visible = false;
      return;
    }

    this._visible = true;
    if (!this._pendingPublish) return;
    this._pendingPublish = false;
    this.speedHistory = this._bufferedSpeedHistory.slice();
    this.connectionHistory = this._bufferedConnectionHistory.slice();
    this.activeConnections = this._bufferedActiveConnections;
    this.isLive = this._bufferedIsLive;
    this.lastSampleAtUnixMs = this._bufferedLastSampleAtUnixMs;
    this.totalUpBytes = this._bufferedTotalUpBytes;
    this.totalDownBytes = this._bufferedTotalDownBytes;
    this.captureSessionUpBytes = this._bufferedSessionUpBytes;
    this.captureSessionDownBytes = this._bufferedSessionDownBytes;
  }

  setLive(live: boolean) {
    this._bufferedIsLive = live;
    if (this._visible) {
      this.isLive = live;
    } else {
      this._pendingPublish = true;
    }
  }

  beginCaptureSession() {
    if (this.captureSessionActive) return;
    this.captureSessionActive = true;
    this.captureSessionStartedAtUnixMs = Date.now();
    this.captureSessionUpBytes = 0;
    this.captureSessionDownBytes = 0;
    this._bufferedSessionUpBytes = 0;
    this._bufferedSessionDownBytes = 0;
    this._sessionLastTotalUp = this.totalUpBytes;
    this._sessionLastTotalDown = this.totalDownBytes;
    // If no real traffic sample has arrived yet, the default zero counters are
    // not a valid baseline. Let the first real sample establish it without
    // counting the kernel's pre-existing lifetime total into this GUI session.
    this._sessionHasBaseline = this.isLive;
    if (!this._visible && this._pendingPublish) {
      this._sessionLastTotalUp = this._bufferedTotalUpBytes;
      this._sessionLastTotalDown = this._bufferedTotalDownBytes;
      this._sessionHasBaseline = this._bufferedIsLive;
    }
  }

  endCaptureSession() {
    this.captureSessionActive = false;
    this.captureSessionStartedAtUnixMs = null;
    this._sessionHasBaseline = false;
  }

  cancelCaptureSession() {
    this.captureSessionActive = false;
    this.captureSessionStartedAtUnixMs = null;
    this.captureSessionUpBytes = 0;
    this.captureSessionDownBytes = 0;
    this._bufferedSessionUpBytes = 0;
    this._bufferedSessionDownBytes = 0;
    this._sessionLastTotalUp = this.totalUpBytes;
    this._sessionLastTotalDown = this.totalDownBytes;
    this._sessionHasBaseline = false;
  }

  private applyCaptureSessionCounters(totalUp: number, totalDown: number) {
    if (!this.captureSessionActive) return;

    if (!this._sessionHasBaseline) {
      this._sessionLastTotalUp = totalUp;
      this._sessionLastTotalDown = totalDown;
      this._sessionHasBaseline = true;
      return;
    }

    // Core cumulative counters can reset if Zero restarts during one GUI proxy
    // session. Treat a lower value as a new counter epoch and add the new value
    // instead of losing traffic accumulated before the restart.
    const upDelta = totalUp >= this._sessionLastTotalUp
      ? totalUp - this._sessionLastTotalUp
      : totalUp;
    const downDelta = totalDown >= this._sessionLastTotalDown
      ? totalDown - this._sessionLastTotalDown
      : totalDown;

    this._bufferedSessionUpBytes += Math.max(0, upDelta);
    this._bufferedSessionDownBytes += Math.max(0, downDelta);
    if (this._visible) {
      this.captureSessionUpBytes = this._bufferedSessionUpBytes;
      this.captureSessionDownBytes = this._bufferedSessionDownBytes;
    } else {
      this._pendingPublish = true;
    }
    this._sessionLastTotalUp = totalUp;
    this._sessionLastTotalDown = totalDown;
  }

  private commitSampleState(
    nextSpeedPoint: { up: number; down: number },
    connections: number,
    totalUp: number,
    totalDown: number,
    sampledAt: number,
    live: boolean,
  ) {
    this._bufferedIsLive = live;
    this._bufferedLastSampleAtUnixMs = sampledAt;
    this._bufferedActiveConnections = Math.max(0, connections);
    this._bufferedTotalUpBytes = Math.max(0, totalUp);
    this._bufferedTotalDownBytes = Math.max(0, totalDown);

    if (this._bufferedSpeedHistory.length >= MAX_HISTORY) {
      this._bufferedSpeedHistory.splice(0, this._bufferedSpeedHistory.length - MAX_HISTORY + 1);
    }
    this._bufferedSpeedHistory.push(nextSpeedPoint);

    if (this._bufferedConnectionHistory.length >= 60) {
      this._bufferedConnectionHistory.splice(0, this._bufferedConnectionHistory.length - 59);
    }
    this._bufferedConnectionHistory.push(this._bufferedActiveConnections);

    if (this._visible) {
      this.isLive = this._bufferedIsLive;
      this.lastSampleAtUnixMs = this._bufferedLastSampleAtUnixMs;
      this.speedHistory = this._bufferedSpeedHistory.slice();
      this.activeConnections = this._bufferedActiveConnections;
      this.connectionHistory = this._bufferedConnectionHistory.slice();
      this.totalUpBytes = this._bufferedTotalUpBytes;
      this.totalDownBytes = this._bufferedTotalDownBytes;
    } else {
      this._pendingPublish = true;
    }
  }

  /**
   * Apply a stats event.
   *
   * Two data paths:
   * 1. Typed (traffic.sampled event → GuiTrafficStats): { bytesUp, bytesDown, activeSessions, ... }
   * 2. Raw (getCoreStats IPC or legacy events): unknown shape, fallback key matching
   */
  applyStatsEvent(data: Record<string, unknown>) {
    // Primary keys (GuiTrafficStats from event stream)
    const bytesUp = pickNumber(data, ['bytesUp', 'bytes_up', 'upload', 'tx']);
    const bytesDown = pickNumber(data, ['bytesDown', 'bytes_down', 'download', 'rx']);
    const sessions = pickNumber(data, ['activeSessions', 'active_sessions', 'activeConnections', 'connectionCount']);

    // Fallback keys (raw IPC often nests inside { stats: {...} })
    const totalUp = bytesUp || pickNumberRecursive(data, [
      'totalUploadBytes', 'uploadTotal', 'totalUp', 'totalUpload',
      'uploadBytes', 'txBytes', 'totalTx', 'bytes_up', 'bytesUp',
    ]);
    const totalDown = bytesDown || pickNumberRecursive(data, [
      'totalDownloadBytes', 'downloadTotal', 'totalDown', 'totalDownload',
      'downloadBytes', 'rxBytes', 'totalRx', 'bytes_down', 'bytesDown',
    ]);
    const connections = sessions || pickNumberRecursive(data, [
      'activeSessions', 'active_sessions', 'activeConnections', 'connections',
      'sessionCount', 'connectionCount', 'sessions', 'activeFlows',
    ]);

    // Delta-based speed (MB/s)
    const now = Date.now();
    let upRate = 0;
    let downRate = 0;

    if (this._lastSampleAt > 0) {
      const intervalMs = now - this._lastSampleAt;
      if (intervalMs >= MIN_RATE_INTERVAL_MS) {
        upRate = ((bytesUp - this._lastBytesUp) / intervalMs * 1000) / 1_000_000;
        downRate = ((bytesDown - this._lastBytesDown) / intervalMs * 1000) / 1_000_000;
      }
    }

    this._lastBytesUp = bytesUp;
    this._lastBytesDown = bytesDown;
    this._lastSampleAt = now;

    const nextSpeedPoint = { up: Math.max(0, upRate), down: Math.max(0, downRate) };
    this.commitSampleState(nextSpeedPoint, connections, totalUp, totalDown, now, true);
    this.applyCaptureSessionCounters(totalUp, totalDown);
  }

  beginRecovery() {
    this.isRecovering = true;
    this.recoveryError = null;
  }

  finishRecovery(error?: string | null) {
    this.isRecovering = false;
    if (error !== undefined) {
      this.recoveryError = error;
    }
  }

  /** Apply the rate sample calculated once by the Rust traffic bridge. */
  applyTrafficRateSample(
    sample: TrafficRateSample,
    options: { source?: 'push' | 'pull' } = {},
  ): boolean {
    const source = options.source ?? 'push';
    const sampledAt = Number.isFinite(sample.sampledAtUnixMs) && sample.sampledAtUnixMs > 0
      ? sample.sampledAtUnixMs
      : 0;
    if (sampledAt <= 0) return false;

    const currentSampleAt = this.latestSampleAtUnixMs;
    const currentIsLive = this.latestIsLive;

    // A late foreground recovery pull must never overwrite a newer push sample
    // or downgrade an already-live stream back to an unstable baseline.
    if (source === 'pull' && currentSampleAt > 0) {
      if (sampledAt < currentSampleAt) return false;
      if (sampledAt === currentSampleAt && currentIsLive) {
        this.isRecovering = false;
        this.recoveryError = null;
        return false;
      }
      if (!sample.stable && currentIsLive && sampledAt - currentSampleAt < 5_000) {
        this.isRecovering = false;
        this.recoveryError = null;
        return false;
      }
    }

    if (this.isRecovering) this.isRecovering = false;
    if (this.recoveryError !== null) this.recoveryError = null;
    const nextSpeedPoint = {
      up: Math.max(0, sample.uploadBytesPerSec) / 1_000_000,
      down: Math.max(0, sample.downloadBytesPerSec) / 1_000_000,
    };
    const totalUp = Math.max(0, sample.totalUploadBytes);
    const totalDown = Math.max(0, sample.totalDownloadBytes);
    this.commitSampleState(
      nextSpeedPoint,
      sample.connectionCount,
      totalUp,
      totalDown,
      sampledAt,
      sample.stable,
    );
    this.applyCaptureSessionCounters(totalUp, totalDown);
    return true;
  }

  /** Apply a pulled `gui_traffic_snapshot` while preserving its real timestamp. */
  applyTrafficSnapshot(snapshot: TrafficStats): boolean {
    const sampledAtUnixMs = typeof snapshot.sampledAtUnixMs === 'number'
      && Number.isFinite(snapshot.sampledAtUnixMs)
      && snapshot.sampledAtUnixMs > 0
      ? snapshot.sampledAtUnixMs
      : Date.now();
    return this.applyTrafficRateSample(
      {
        uploadBytesPerSec: snapshot.uploadBytesPerSec,
        downloadBytesPerSec: snapshot.downloadBytesPerSec,
        totalUploadBytes: snapshot.totalUploadBytes,
        totalDownloadBytes: snapshot.totalDownloadBytes,
        connectionCount: snapshot.connectionCount,
        sampledAtUnixMs,
        stable: snapshot.stable !== false,
      },
      { source: 'pull' },
    );
  }

  applyRuntimeEvent(data: Record<string, unknown>) {
    const nodes = extractNodes(data);
    if (nodes.length > 0) {
      this.proxyNodes = nodes;
    }
  }

  applyPolicyEvent(data: unknown) {
    const nodes = extractPolicyNodes(data);
    if (nodes.length > 0) {
      this.proxyNodes = nodes;
    }
  }

  async refreshPolicyNodes() {
    this.applyPolicyEvent(await getCorePolicies());
  }
}

export const overviewData = new OverviewDataStore();
