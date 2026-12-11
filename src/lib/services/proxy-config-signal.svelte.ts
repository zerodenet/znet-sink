export interface ActiveConfigChange {
  /** In-process mutation owner; never sent to the host or persisted. */
  origin?: object;
}

type ActiveConfigListener = (change: ActiveConfigChange) => void;

class ProxyConfigSignal {
  /**
   * Reactive revision for the persisted proxy-config collection.
   *
   * `listProxyConfigs()` reads this synchronously so existing Svelte effects
   * that load profiles automatically re-run after a successful mutation,
   * regardless of whether the mutation originated from Lite or Pro.
   */
  revision = $state(0);

  private activeListeners = new Set<ActiveConfigListener>();

  markChanged(activeSourceMayHaveChanged = false, origin?: object): void {
    this.revision += 1;
    if (!activeSourceMayHaveChanged) return;

    for (const listener of this.activeListeners) {
      listener({ origin });
    }
  }

  onActiveChanged(listener: ActiveConfigListener): () => void {
    this.activeListeners.add(listener);
    return () => this.activeListeners.delete(listener);
  }
}

export const proxyConfigSignal = new ProxyConfigSignal();
