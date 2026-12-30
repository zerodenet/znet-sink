import { invoke } from '@tauri-apps/api/core';
import type { GuiDnsQueryRecord } from '$lib/types/gui-api';
import type { DistributionSlice, TrafficRankItem } from '$lib/features/overview-widgets/metrics';

export const OVERVIEW_DIGEST_EVENT = 'gui:overview-digest';

export interface DigestBucket {
  key: string;
  label: string;
  count: number;
  percent: number;
}

export interface DigestDistribution {
  total: number;
  buckets: DigestBucket[];
}

export interface DigestTrafficRank {
  totalBytes: number;
  items: TrafficRankItem[];
}

export interface DigestDnsSummary {
  total: number;
  buckets: DigestBucket[];
  recent: GuiDnsQueryRecord[];
}

export interface OverviewObservabilityDigest {
  generation: number;
  sampledAtUnixMs: number;
  activeConnections: number;
  outboundDistribution: DigestDistribution;
  topHosts: DigestTrafficRank;
  topProcesses: DigestTrafficRank;
  dnsSummary: DigestDnsSummary;
}

const OUTBOUND_PALETTE = [
  'var(--traffic-down, #087E8B)',
  '#4F65E5',
  'var(--traffic-up, #6553B8)',
  '#2E7D6B',
  '#7A869F',
];

const DNS_BUCKET_COLORS: Record<string, string> = {
  cache_hit: 'var(--traffic-down, #087E8B)',
  fake_ip: '#4F65E5',
  upstream_answer: 'var(--traffic-up, #6553B8)',
  nx_domain: 'var(--warning, #8A5300)',
  error: 'var(--destructive, #B4233B)',
};

export function digestOutboundToSlices(dist: DigestDistribution): { total: number; slices: DistributionSlice[] } {
  return {
    total: dist.total,
    slices: dist.buckets.map((bucket, idx) => ({
      ...bucket,
      color: OUTBOUND_PALETTE[idx % OUTBOUND_PALETTE.length],
    })),
  };
}

export function digestDnsToSlices(summary: DigestDnsSummary): { total: number; slices: DistributionSlice[] } {
  return {
    total: summary.total,
    slices: summary.buckets.map((bucket) => ({
      ...bucket,
      color: DNS_BUCKET_COLORS[bucket.key] ?? '#7A869F',
    })),
  };
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export async function fetchOverviewDigest(): Promise<OverviewObservabilityDigest | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<OverviewObservabilityDigest>('gui_overview_digest');
  } catch {
    return null;
  }
}

export async function setDetailStreams(opts: { connections?: boolean; dns?: boolean }): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke<void>('gui_set_detail_streams', {
      connections: opts.connections ?? null,
      dns: opts.dns ?? null,
    });
  } catch {
    // Non-fatal in mock/browser environments.
  }
}

class OverviewDigestStore {
  digest = $state.raw<OverviewObservabilityDigest | null>(null);
  private _visible = true;
  private _latest: OverviewObservabilityDigest | null = null;
  private _pendingPublish = false;

  setVisible(visible: boolean) {
    if (this._visible === visible) return;
    this._visible = visible;
    if (visible && this._pendingPublish) {
      this._pendingPublish = false;
      this.digest = this._latest;
    }
  }

  apply(
    next: OverviewObservabilityDigest | null,
    options: { source?: 'push' | 'pull' } = {},
  ): boolean {
    if (!next) {
      this._latest = null;
      if (this._visible) {
        this._pendingPublish = false;
        this.digest = null;
      } else {
        this._pendingPublish = true;
      }
      return true;
    }
    const source = options.source ?? 'push';
    const current = this._latest ?? this.digest;
    if (
      source === 'pull'
      && current
      && current.generation === next.generation
      && next.sampledAtUnixMs < current.sampledAtUnixMs
    ) {
      return false;
    }
    this._latest = next;
    if (this._visible) {
      this._pendingPublish = false;
      this.digest = next;
    } else {
      this._pendingPublish = true;
    }
    return true;
  }

  reset() {
    this._latest = null;
    if (this._visible) {
      this._pendingPublish = false;
      this.digest = null;
    } else {
      this._pendingPublish = true;
    }
  }
}

export const overviewDigest = new OverviewDigestStore();
