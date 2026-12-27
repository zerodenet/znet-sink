import { TrafficSession, type TrafficSessionController, type TrafficView } from '$lib/features/traffic/session';
import type { TrafficGateway, TrafficScope } from './types';
import { EndpointTrafficHistory } from '$lib/features/endpoints/traffic';

export interface TrafficWorkspaceController {
  readonly session: TrafficSessionController;
  readonly endpointTraffic: EndpointTrafficHistory;
  tab: 'endpoints' | 'traffic';
  statistics: { kind: TrafficScope['kind']; plane: string; query: string; offset: number };
  ensureStarted?(): void;
  connect(listener: (view: TrafficView) => void): () => void;
  dispose(): void;
}

/** The app owns sampling; mounted pages only observe the shared view. */
export class TrafficWorkspace implements TrafficWorkspaceController {
  readonly session: TrafficSession;
  readonly endpointTraffic = new EndpointTrafficHistory();
  tab: 'endpoints' | 'traffic' = 'endpoints';
  statistics: { kind: TrafficScope['kind']; plane: string; query: string; offset: number } = {
    kind: 'global', plane: 'flow', query: '', offset: 0,
  };
  private listeners = new Set<(view: TrafficView) => void>();
  private started = false;
  private disposed = false;
  constructor(gateway: TrafficGateway) {
    this.session = new TrafficSession(gateway, view => {
      for (const listener of this.listeners) listener(view);
    });
  }
  ensureStarted() {
    if (this.disposed || this.started) return;
    this.started = true;
    void this.session.start();
  }
  connect(listener: (view: TrafficView) => void): () => void {
    if (this.disposed) throw new Error('统计工作区已关闭');
    this.listeners.add(listener);
    listener(this.session.view);
    this.ensureStarted();
    return () => { this.listeners.delete(listener); };
  }
  dispose() {
    if (this.disposed) return;
    this.disposed = true;
    this.listeners.clear();
    this.session.dispose();
  }
}
