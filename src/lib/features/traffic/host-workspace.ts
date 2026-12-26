import type { TrafficView, TrafficSessionController } from '$lib/features/traffic/session';
import type { ResetInput, TrafficScope } from '$lib/features/traffic/types';
import { resetReason } from '$lib/features/traffic/policy';
import type { TrafficWorkspaceController } from '$lib/features/traffic/workspace';
import { EndpointTrafficHistory } from '$lib/features/endpoints/traffic';

export interface HostTrafficClient {
  subscribeView(active: boolean, watchedKeys: string[]): Promise<TrafficView>;
  refreshView(rediscover: boolean): Promise<TrafficView>;
  resetView(input: ResetInput): Promise<TrafficView>;
  listenView(handler: (view: TrafficView) => void): Promise<() => void>;
}

const EMPTY_VIEW: TrafficView = {
  discovery: null,
  rows: {},
  order: [],
  loading: false,
  stale: true,
  streaming: false,
  resetting: false,
  error: null,
  result: null,
};

/**
 * Thin Tauri host-backed session.
 * All pagination, u64 monotonic rate calculation, 120s history retention,
 * stream gap recovery, and background timers run in Rust (`traffic_aggregator`).
 */
export class HostTrafficSession implements TrafficSessionController {
  view: TrafficView = EMPTY_VIEW;
  private alive = true;
  private visible = true;
  private pendingPublish = false;
  private hasConsumers = false;
  private watchedKeys: string[] = [];
  private lastSyncSig = '';
  private unlisten?: () => void;
  private listening = false;
  private client: HostTrafficClient;
  private publish: (view: TrafficView) => void;

  constructor(client: HostTrafficClient, publish: (view: TrafficView) => void) {
    this.client = client;
    this.publish = publish;
  }

  private applyView(next: TrafficView) {
    if (!this.alive) return;
    this.view = next;
    this.pendingPublish = !this.visible;
    if (this.visible) this.publish(next);
  }

  private syncSubscription(force = false) {
    if (!this.alive) return;
    // Once mounted, host-owned traffic sampling stays active across page
    // switches and visibility changes so bounded history is not discarded.
    const keys = this.watchedKeys;
    const sig = `1|${keys.join('\n')}`;
    if (!force && sig === this.lastSyncSig) return;
    this.lastSyncSig = sig;
    void this.client.subscribeView(true, keys)
      .then(view => this.applyView(view))
      .catch(error => {
        if (!this.alive) return;
        this.applyView({ ...this.view, loading: false, error });
      });
  }

  async start() {
    if (!this.alive || this.listening) return;
    this.listening = true;
    try {
      const stop = await this.client.listenView(view => this.applyView(view));
      if (!this.alive) {
        stop();
        return;
      }
      this.unlisten = stop;
    } catch {
      this.listening = false;
    }
    this.syncSubscription(true);
  }

  setConsumers(hasConsumers: boolean) {
    if (this.hasConsumers === hasConsumers) return;
    this.hasConsumers = hasConsumers;
    this.syncSubscription();
  }

  setVisible(visible: boolean) {
    // Each host view contains the full bounded history. Only coalesce UI
    // publications, never the subscription, samples or reset results.
    if (!this.alive || this.visible === visible) return;
    this.visible = visible;
    if (visible && this.pendingPublish) {
      this.pendingPublish = false;
      this.publish(this.view);
    }
  }

  watch(keys: string[]) {
    const active = keys.slice(0, 64);
    const activeSet = new Set(active);
    const next = [
      ...this.watchedKeys.filter(key => !activeSet.has(key)),
      ...active,
    ].slice(-64);
    if (
      next.length === this.watchedKeys.length &&
      next.every((k, i) => k === this.watchedKeys[i])
    ) {
      return;
    }
    this.watchedKeys = next;
    if (this.hasConsumers) {
      this.syncSubscription();
    }
  }

  async refresh(rediscover = false): Promise<void> {
    if (!this.alive) return;
    try {
      const view = await this.client.refreshView(rediscover);
      this.applyView(view);
    } catch (error) {
      if (!this.alive) return;
      this.applyView({ ...this.view, loading: false, error });
    }
  }

  plan(keys: string[]): ResetInput {
    const firstKey = this.view.order[0];
    const instance = firstKey ? this.view.rows[firstKey]?.snapshot.core_instance_id : undefined;
    if (this.view.stale || this.view.loading || this.view.resetting || !instance) {
      throw new Error('请先完成统计同步');
    }
    const unique = [...new Set(keys)];
    const cap = this.view.discovery?.capabilities.trafficStatistics;
    if (!unique.length || unique.length > Math.min(256, cap?.maximum_reset_targets ?? 0)) {
      throw new Error('请选择适用的统计范围');
    }
    const targets = unique.map(key => {
      const snapshot = this.view.rows[key]?.snapshot;
      if (!snapshot) throw new Error('统计范围已不存在');
      const reason = resetReason(this.view.discovery, snapshot);
      if (reason) throw new Error(reason);
      return {
        scope: snapshot.scope,
        expected_stats_epoch: snapshot.stats_epoch,
        ...(snapshot.generation !== null ? { expected_generation: snapshot.generation } : {}),
      };
    });
    return { expected_core_instance_id: instance, operation_id: crypto.randomUUID(), targets };
  }

  async reset(plan: ResetInput): Promise<void> {
    if (!this.alive || this.view.resetting) return;
    try {
      const view = await this.client.resetView(plan);
      this.applyView(view);
    } catch (error) {
      if (!this.alive) return;
      this.applyView({ ...this.view, resetting: false, error });
    }
  }

  dispose() {
    if (!this.alive) return;
    this.alive = false;
    this.unlisten?.();
    this.unlisten = undefined;
    void this.client.subscribeView(false, []).catch(() => {});
  }
}

export class HostTrafficWorkspace implements TrafficWorkspaceController {
  readonly session: HostTrafficSession;
  readonly endpointTraffic = new EndpointTrafficHistory();
  tab: 'endpoints' | 'traffic' = 'endpoints';
  statistics: { kind: TrafficScope['kind']; plane: string; query: string; offset: number } = {
    kind: 'global',
    plane: 'flow',
    query: '',
    offset: 0,
  };
  private listeners = new Set<(view: TrafficView) => void>();
  private started = false;
  private disposed = false;

  constructor(client: HostTrafficClient) {
    this.session = new HostTrafficSession(client, view => {
      for (const listener of this.listeners) listener(view);
    });
  }

  connect(listener: (view: TrafficView) => void): () => void {
    if (this.disposed) throw new Error('统计工作区已关闭');
    this.listeners.add(listener);
    listener(this.session.view);
    this.session.setConsumers(true);
    if (!this.started) {
      this.started = true;
      void this.session.start();
    }
    return () => {
      this.listeners.delete(listener);
      if (this.listeners.size === 0) {
        this.session.setConsumers(false);
      }
    };
  }

  dispose() {
    if (this.disposed) return;
    this.disposed = true;
    this.listeners.clear();
    this.session.dispose();
  }
}
