import type { TrafficView, TrafficSessionController } from '$lib/features/traffic/session';
import type { ResetInput, TrafficScope } from '$lib/features/traffic/types';
import { resetReason } from '$lib/features/traffic/policy';
import type { TrafficWorkspaceController } from '$lib/features/traffic/workspace';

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
  private hasConsumers = false;
  private watchedKeys: string[] = [];
  private lastSyncSig = '';
  private unlisten?: () => void;
  private listening = false;
  private receivedView = 0;
  private requestGeneration = 0;
  private client: HostTrafficClient;
  private publish: (view: TrafficView) => void;

  constructor(client: HostTrafficClient, publish: (view: TrafficView) => void) {
    this.client = client;
    this.publish = publish;
  }

  private applyView(next: TrafficView) {
    if (!this.alive) return;
    this.view = next;
    this.publish(this.view);
  }

  private requestView(request: () => Promise<TrafficView>, errorPatch: Partial<TrafficView> = {}) {
    const generation = ++this.requestGeneration;
    const initialView = this.receivedView;
    const current = () => this.alive && generation === this.requestGeneration && initialView === this.receivedView;
    return request().then(view => {
      if (current()) this.applyView(view);
    }).catch(error => {
      if (current()) this.applyView({ ...this.view, ...errorPatch, error });
    });
  }

  private syncSubscription(force = false) {
    if (!this.alive) return;
    const active = this.visible && this.hasConsumers;
    const keys = active ? this.watchedKeys : [];
    const sig = `${active ? '1' : '0'}|${keys.join('\n')}`;
    if (!force && sig === this.lastSyncSig) return;
    this.lastSyncSig = sig;
    void this.requestView(() => this.client.subscribeView(active, keys), { loading: false });
  }

  async start() {
    if (!this.alive || this.listening) return;
    this.listening = true;
    try {
      const stop = await this.client.listenView(view => {
        if (!this.alive || !this.hasConsumers || !this.visible) return;
        this.receivedView += 1;
        this.applyView(view);
      });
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
    if (!this.alive || this.visible === visible) return;
    this.visible = visible;
    this.syncSubscription();
  }

  watch(keys: string[]) {
    const next = keys.slice(0, 64);
    if (
      next.length === this.watchedKeys.length &&
      next.every((k, i) => k === this.watchedKeys[i])
    ) {
      return;
    }
    this.watchedKeys = next;
    if (this.visible && this.hasConsumers) {
      this.syncSubscription();
    }
  }

  async refresh(rediscover = false): Promise<void> {
    if (!this.alive) return;
    await this.requestView(() => this.client.refreshView(rediscover), { loading: false });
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
    // A reset receipt carries the original operation result, not just a
    // sample. Do not discard it because a sample arrived during the command.
    try {
      this.applyView(await this.client.resetView(plan));
    } catch (error) {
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
