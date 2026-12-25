import type { NetworkEndpoint } from './types';
import { formatRate, type TrafficGapReason } from '$lib/features/traffic/history';

export interface TrafficPoint { at: number; rx: number | null; tx: number | null; gapReason?: TrafficGapReason }
export interface EndpointTraffic {
  scope: string;
  source: 'inner' | 'outer' | null;
  baseline: { at: number; rx: number | null; tx: number | null } | null;
  points: TrafficPoint[];
}
export const TRAFFIC_WINDOW_MS = 120_000;
const MAX_SAMPLE_GAP_MS = 15_000;
const DEFAULT_HISTORY_ENTRIES = 64;

/** Bounded per-endpoint fallback history shared across page mounts. */
export class EndpointTrafficHistory {
  private entries = new Map<string, EndpointTraffic>();
  private readonly maxEntries: number;
  constructor(maxEntries = DEFAULT_HISTORY_ENTRIES) {
    this.maxEntries = maxEntries;
  }
  get(endpointId: string): EndpointTraffic | undefined {
    const value = this.entries.get(endpointId);
    if (!value) return undefined;
    this.entries.delete(endpointId);
    this.entries.set(endpointId, value);
    return value;
  }
  set(endpointId: string, value: EndpointTraffic) {
    this.entries.delete(endpointId);
    this.entries.set(endpointId, value);
    while (this.entries.size > this.maxEntries) {
      const oldest = this.entries.keys().next().value;
      if (oldest === undefined) break;
      this.entries.delete(oldest);
    }
  }
  clear() {
    this.entries.clear();
  }
}

function counter(value: number | null | undefined): number | null {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null;
}
export function sampleEndpointTraffic(previous: EndpointTraffic | undefined, endpoint: NetworkEndpoint): EndpointTraffic {
  const innerRx = counter(endpoint.counters.inner_rx_bytes);
  const innerTx = counter(endpoint.counters.inner_tx_bytes);
  const outerRx = counter(endpoint.counters.outer_rx_bytes);
  const outerTx = counter(endpoint.counters.outer_tx_bytes);
  const source = innerRx !== null || innerTx !== null ? 'inner' : outerRx !== null || outerTx !== null ? 'outer' : null;
  const scopeFor = (plane: EndpointTraffic['source']) =>
    JSON.stringify([endpoint.core_instance_id, endpoint.endpoint_id, endpoint.generation, plane]);
  // An absent sample breaks the rate baseline, not the identity of the series.
  // Keep the previous plane only within this exact endpoint lifetime.
  const scope = source === null && previous
    && (previous.scope === scopeFor('inner') || previous.scope === scopeFor('outer'))
    ? previous.scope
    : scopeFor(source);
  const history: EndpointTraffic = previous?.scope === scope ? previous : { scope, source, baseline: null, points: [] };
  const at = endpoint.observed_at_unix_ms;
  if (!Number.isSafeInteger(at) || at <= 0 || (history.baseline && at <= history.baseline.at)) return history;
  const rx = source === 'inner' ? innerRx : outerRx;
  const tx = source === 'inner' ? innerTx : outerTx;
  const elapsed = history.baseline ? at - history.baseline.at : 0;
  const rate = (current: number | null, before: number | null | undefined) =>
    elapsed > 0 && elapsed <= MAX_SAMPLE_GAP_MS && current !== null && before != null && current >= before
      ? (current - before) * 1000 / elapsed : null;
  const rxRate = rate(rx, history.baseline?.rx);
  const txRate = rate(tx, history.baseline?.tx);
  const hasRate = rxRate !== null || txRate !== null;
  const gapReason: TrafficGapReason | undefined = hasRate
    ? undefined
    : previous && previous.scope !== scope
      ? 'generation_changed'
      : !history.baseline
        ? 'baseline'
        : elapsed > MAX_SAMPLE_GAP_MS
          ? 'sampling_gap'
          : (rx !== null && history.baseline.rx != null && rx < history.baseline.rx)
            || (tx !== null && history.baseline.tx != null && tx < history.baseline.tx)
            ? 'counter_reset'
            : 'counter_missing';
  const point: TrafficPoint = { at, rx: rxRate, tx: txRate, ...(gapReason ? { gapReason } : {}) };
  return { scope, source, baseline: { at, rx, tx }, points: [...history.points, point].filter(point => at - point.at <= TRAFFIC_WINDOW_MS).slice(-121) };
}

export function trafficPaths(points: TrafficPoint[], key: 'rx' | 'tx', ceiling: number): string {
  const end = points.at(-1)?.at ?? 0;
  let open = false;
  return points.map((point, index) => {
    const rate = point[key];
    if (rate === null) { open = false; return ''; }
    const x = Math.max(0, 300 - (end - point.at) / TRAFFIC_WINDOW_MS * 300);
    const y = 57 - Math.min(1, rate / ceiling) * 48;
    const isolated = !open && (points[index + 1]?.[key] ?? null) === null;
    const command = isolated
      ? `M${Math.max(0, x - 1).toFixed(2)},${y.toFixed(2)} L${Math.min(300, x + 1).toFixed(2)},${y.toFixed(2)}`
      : `${open ? 'L' : 'M'}${x.toFixed(2)},${y.toFixed(2)}`;
    open = !isolated;
    return command;
  }).join(' ');
}
export function formatEndpointRate(value: number | null | undefined): string {
  return formatRate(value);
}
