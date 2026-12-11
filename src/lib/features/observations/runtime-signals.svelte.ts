import type {
  GuiDeviceLoadSnapshot,
  GuiDnsQueryRecord,
  GuiPassiveRelayHealthEvent,
} from '$lib/types/gui-api';

const MAX_RECENT_DNS_QUERIES = 100;
const MAX_DEVICE_LOAD_HISTORY = 60;

export interface DeviceLoadSamplePoint {
  at: number;
  cpuPercent: number | null;
  rssBytes: number | null;
  memoryUsedBytes: number | null;
  memoryTotalBytes: number | null;
  cgroupBytes: number | null;
  cgroupLimitBytes: number | null;
}

function asObject(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown>
    : null;
}

function str(obj: Record<string, unknown>, keys: string[]): string | undefined {
  for (const key of keys) {
    const v = obj[key];
    if (typeof v === 'string' && v.trim()) return v;
  }
  return undefined;
}

function num(obj: Record<string, unknown>, keys: string[]): number | undefined {
  for (const key of keys) {
    const v = obj[key];
    if (typeof v === 'number' && Number.isFinite(v)) return v;
  }
  return undefined;
}

function parseCapacity(value: unknown) {
  const obj = asObject(value);
  if (!obj) return null;
  const usedBytes = num(obj, ['usedBytes', 'used_bytes']);
  const totalBytes = num(obj, ['totalBytes', 'total_bytes']);
  const availableBytes = num(obj, ['availableBytes', 'available_bytes']);
  if (usedBytes == null || totalBytes == null || availableBytes == null) return null;
  return {
    usedBytes,
    totalBytes,
    availableBytes,
    accountingBasis: str(obj, ['accountingBasis', 'accounting_basis']) ?? '',
  };
}

export function normalizeDeviceLoad(raw: unknown): GuiDeviceLoadSnapshot | null {
  const obj = asObject(raw);
  if (!obj) return null;
  const sampledAtUnixMs = num(obj, ['sampledAtUnixMs', 'sampled_at_unix_ms']);
  if (sampledAtUnixMs == null) return null;
  const procObj = asObject(obj['process']);
  const netRaw = Array.isArray(obj['network']) ? obj['network'] : null;
  return {
    coreInstanceId: str(obj, ['coreInstanceId', 'core_instance_id']) ?? '',
    sampledAtUnixMs,
    windowMs: num(obj, ['windowMs', 'window_ms']) ?? null,
    cpuPercent: num(obj, ['cpuPercent', 'cpu_percent']) ?? null,
    cpuAccountingBasis: str(obj, ['cpuAccountingBasis', 'cpu_accounting_basis']) ?? '',
    memory: parseCapacity(obj['memory']),
    filesystem: parseCapacity(obj['filesystem']),
    network: netRaw
      ? netRaw
          .map((item) => {
            const net = asObject(item);
            if (!net) return null;
            const name = str(net, ['name']);
            if (!name) return null;
            return {
              name,
              displayName: str(net, ['displayName', 'display_name']) ?? null,
              accountingBasis: str(net, ['accountingBasis', 'accounting_basis']) ?? '',
              rxBytesPerSecond: num(net, ['rxBytesPerSecond', 'rx_bytes_per_second']) ?? null,
              txBytesPerSecond: num(net, ['txBytesPerSecond', 'tx_bytes_per_second']) ?? null,
            };
          })
          .filter((item): item is NonNullable<typeof item> => item !== null)
      : null,
    process: procObj
      ? {
          rssBytes: num(procObj, ['rssBytes', 'rss_bytes']) ?? null,
          cgroupMemoryBytes: num(procObj, ['cgroupMemoryBytes', 'cgroup_memory_bytes']) ?? null,
          cgroupMemoryLimitBytes: num(procObj, ['cgroupMemoryLimitBytes', 'cgroup_memory_limit_bytes']) ?? null,
          accountingBasis: str(procObj, ['accountingBasis', 'accounting_basis']) ?? '',
        }
      : null,
  };
}

export function normalizeDnsQueryRecord(raw: unknown): GuiDnsQueryRecord | null {
  const obj = asObject(raw);
  if (!obj) return null;
  const qname = str(obj, ['qname']);
  if (!qname) return null;
  const answers = Array.isArray(obj['answers'])
    ? obj['answers'].filter((entry): entry is string => typeof entry === 'string')
    : [];
  return {
    queryId: num(obj, ['queryId', 'query_id']) ?? 0,
    occurredAtUnixMs: num(obj, ['occurredAtUnixMs', 'occurred_at_unix_ms']) ?? Date.now(),
    origin: str(obj, ['origin']) ?? 'wire',
    qname,
    qtype: str(obj, ['qtype']) ?? 'A',
    serverTag: str(obj, ['serverTag', 'server_tag']) ?? null,
    outcome: str(obj, ['outcome']) ?? 'upstream_answer',
    rcode: str(obj, ['rcode']) ?? null,
    answers,
    ttlSecs: num(obj, ['ttlSecs', 'ttl_secs']) ?? null,
    latencyMs: num(obj, ['latencyMs', 'latency_ms']) ?? 0,
    error: str(obj, ['error']) ?? null,
  };
}

export function normalizePassiveRelayHealth(raw: unknown): GuiPassiveRelayHealthEvent | null {
  const obj = asObject(raw);
  if (!obj) return null;
  const policyTag = str(obj, ['policyTag', 'policy_tag']);
  const memberTag = str(obj, ['memberTag', 'member_tag']);
  const state = str(obj, ['state']);
  if (!policyTag || !memberTag || !state) return null;
  return {
    policyTag,
    memberTag,
    target: str(obj, ['target']) ?? '',
    port: num(obj, ['port']) ?? 0,
    state,
    quarantineDurationMs: num(obj, ['quarantineDurationMs', 'quarantine_duration_ms']) ?? null,
  };
}

const DNS_FLUSH_INTERVAL_MS = 400;

class RuntimeSignalsStore {
  deviceLoad = $state.raw<GuiDeviceLoadSnapshot | null>(null);
  deviceLoadUpdatedAt = $state(0);
  deviceLoadHistory = $state.raw<DeviceLoadSamplePoint[]>([]);
  recentDnsQueries = $state.raw<GuiDnsQueryRecord[]>([]);
  recentDnsQueriesUpdatedAt = $state(0);
  passiveRelayHealth = $state.raw<GuiPassiveRelayHealthEvent[]>([]);
  private passiveMap = new Map<string, GuiPassiveRelayHealthEvent>();
  private dnsBuffer: GuiDnsQueryRecord[] = [];
  private dnsFlushTimer: ReturnType<typeof setTimeout> | null = null;
  private lastDnsFlushAt = 0;

  private flushDnsBuffer() {
    if (this.dnsFlushTimer !== null) {
      clearTimeout(this.dnsFlushTimer);
      this.dnsFlushTimer = null;
    }
    if (this.dnsBuffer.length === 0) return;
    const incoming = this.dnsBuffer;
    this.dnsBuffer = [];
    const seenIds = new Set<number>();
    const merged: GuiDnsQueryRecord[] = [];
    for (let i = incoming.length - 1; i >= 0; i -= 1) {
      const rec = incoming[i];
      if (rec.queryId > 0) {
        if (seenIds.has(rec.queryId)) continue;
        seenIds.add(rec.queryId);
      }
      merged.push(rec);
    }
    for (const existing of this.recentDnsQueries) {
      if (merged.length >= MAX_RECENT_DNS_QUERIES) break;
      if (existing.queryId > 0 && seenIds.has(existing.queryId)) continue;
      merged.push(existing);
    }
    this.recentDnsQueries = merged.slice(0, MAX_RECENT_DNS_QUERIES);
    this.lastDnsFlushAt = Date.now();
    this.recentDnsQueriesUpdatedAt = this.lastDnsFlushAt;
  }

  applyDeviceLoad(raw: unknown) {
    const parsed = normalizeDeviceLoad(raw);
    if (!parsed) return;
    this.deviceLoad = parsed;
    this.deviceLoadUpdatedAt = Date.now();
    const point: DeviceLoadSamplePoint = {
      at: parsed.sampledAtUnixMs,
      cpuPercent: parsed.cpuPercent ?? null,
      rssBytes: parsed.process?.rssBytes ?? null,
      memoryUsedBytes: parsed.memory?.usedBytes ?? null,
      memoryTotalBytes: parsed.memory?.totalBytes ?? null,
      cgroupBytes: parsed.process?.cgroupMemoryBytes ?? null,
      cgroupLimitBytes: parsed.process?.cgroupMemoryLimitBytes ?? null,
    };
    const last = this.deviceLoadHistory[this.deviceLoadHistory.length - 1];
    if (!last || last.at !== point.at) {
      this.deviceLoadHistory = [...this.deviceLoadHistory, point].slice(-MAX_DEVICE_LOAD_HISTORY);
    }
  }

  applyDnsQuery(raw: unknown) {
    const parsed = normalizeDnsQueryRecord(raw);
    if (!parsed) return;
    this.dnsBuffer.push(parsed);
    if (this.dnsBuffer.length > MAX_RECENT_DNS_QUERIES * 2) {
      this.dnsBuffer = this.dnsBuffer.slice(-MAX_RECENT_DNS_QUERIES);
    }
    const now = Date.now();
    const hidden = typeof document !== 'undefined' && document.visibilityState === 'hidden';
    if (!hidden && now - this.lastDnsFlushAt >= DNS_FLUSH_INTERVAL_MS) {
      this.flushDnsBuffer();
      return;
    }
    if (this.dnsFlushTimer === null) {
      this.dnsFlushTimer = setTimeout(() => {
        this.dnsFlushTimer = null;
        this.flushDnsBuffer();
      }, hidden ? DNS_FLUSH_INTERVAL_MS * 3 : DNS_FLUSH_INTERVAL_MS);
    }
  }

  seedDnsQueries(records: GuiDnsQueryRecord[]) {
    this.flushDnsBuffer();
    const byKey = new Map<string, GuiDnsQueryRecord>();
    for (const item of [...this.recentDnsQueries, ...records]) {
      const key = item.queryId > 0
        ? `id:${item.queryId}`
        : `${item.occurredAtUnixMs}:${item.qname}:${item.qtype}:${item.outcome}`;
      if (!byKey.has(key)) byKey.set(key, item);
    }
    this.recentDnsQueries = Array.from(byKey.values())
      .sort((a, b) => b.occurredAtUnixMs - a.occurredAtUnixMs || b.queryId - a.queryId)
      .slice(0, MAX_RECENT_DNS_QUERIES);
    this.lastDnsFlushAt = Date.now();
    this.recentDnsQueriesUpdatedAt = this.lastDnsFlushAt;
  }

  applyPassiveRelayHealth(raw: unknown) {
    const parsed = normalizePassiveRelayHealth(raw);
    if (!parsed) return;
    const key = `${parsed.policyTag}::${parsed.memberTag}`;
    if (parsed.state === 'healthy') {
      this.passiveMap.delete(key);
    } else {
      this.passiveMap.set(key, parsed);
    }
    this.passiveRelayHealth = Array.from(this.passiveMap.values());
  }

  clearPassiveRelayHealth() {
    this.passiveMap.clear();
    this.passiveRelayHealth = [];
  }

  resetAll() {
    if (this.dnsFlushTimer !== null) {
      clearTimeout(this.dnsFlushTimer);
      this.dnsFlushTimer = null;
    }
    this.dnsBuffer = [];
    this.lastDnsFlushAt = 0;
    this.deviceLoad = null;
    this.deviceLoadUpdatedAt = 0;
    this.deviceLoadHistory = [];
    this.recentDnsQueries = [];
    this.recentDnsQueriesUpdatedAt = 0;
    this.clearPassiveRelayHealth();
  }
}

export const runtimeSignals = new RuntimeSignalsStore();
