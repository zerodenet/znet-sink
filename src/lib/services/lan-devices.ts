import type { DisplayConnection } from './connection-view';

export interface LanDeviceSummary {
  key: string;
  mac?: string;
  ips: string[];
  activeCount: number;
  bytesUp: number;
  bytesDown: number;
  throughputUpBps: number;
  throughputDownBps: number;
  lastActivityAtUnixMs?: number;
}

export function normalizeMacAddress(raw: string | null | undefined): string | undefined {
  if (!raw) return undefined;
  const cleaned = raw.trim().toLowerCase().replace(/-/g, ':');
  return cleaned.length > 0 ? cleaned : undefined;
}

/**
 * Aggregate live connections by client device: `sourceMac` (primary) with
 * `sourceIp` fallback when L2 neighbor lookup was not triggered.
 */
export function aggregateLanDevices(
  connections: readonly DisplayConnection[],
): LanDeviceSummary[] {
  const byKey = new Map<string, LanDeviceSummary & { ipSet: Set<string> }>();

  for (const conn of connections) {
    const mac = normalizeMacAddress(conn.sourceMac);
    const ip = conn.sourceIp?.trim() || undefined;
    if (!mac && !ip) continue;

    const key = mac ? `mac:${mac}` : `ip:${ip}`;
    let entry = byKey.get(key);
    if (!entry) {
      entry = {
        key,
        mac,
        ips: [],
        ipSet: new Set<string>(),
        activeCount: 0,
        bytesUp: 0,
        bytesDown: 0,
        throughputUpBps: 0,
        throughputDownBps: 0,
        lastActivityAtUnixMs: undefined,
      };
      byKey.set(key, entry);
    }

    if (ip && !entry.ipSet.has(ip)) {
      entry.ipSet.add(ip);
      entry.ips.push(ip);
    }
    entry.activeCount += 1;
    entry.bytesUp += conn.bytesUp || 0;
    entry.bytesDown += conn.bytesDown || 0;
    entry.throughputUpBps += conn.throughputUpBps || 0;
    entry.throughputDownBps += conn.throughputDownBps || 0;

    const ts = conn.lastActivityAtUnixMs ?? conn.updatedAtUnixMs ?? conn.startedAtUnixMs;
    if (typeof ts === 'number' && (entry.lastActivityAtUnixMs === undefined || ts > entry.lastActivityAtUnixMs)) {
      entry.lastActivityAtUnixMs = ts;
    }
  }

  return [...byKey.values()]
    .map(({ ipSet: _ipSet, ...device }) => device)
    .sort((a, b) => {
      const rateDiff = (b.throughputUpBps + b.throughputDownBps) - (a.throughputUpBps + a.throughputDownBps);
      if (rateDiff !== 0) return rateDiff;
      const bytesDiff = (b.bytesUp + b.bytesDown) - (a.bytesUp + a.bytesDown);
      if (bytesDiff !== 0) return bytesDiff;
      return b.activeCount - a.activeCount;
    });
}
