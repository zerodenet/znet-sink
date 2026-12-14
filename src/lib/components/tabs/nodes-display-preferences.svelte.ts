import type { PolicyGroup } from '$lib/types/gui-api';
import type { ProxyNode } from '$lib/types/protocol';

const HIDE_TIMEOUT_KEY = 'znet-nodes-hide-timeout';
const SORT_DELAY_KEY = 'znet-nodes-sort-delay';

function readStoredFlag(key: string): boolean {
  try {
    return typeof localStorage !== 'undefined' && localStorage.getItem(key) === '1';
  } catch {
    return false;
  }
}

class NodesDisplayPreferences {
  hideTimeout = $state(readStoredFlag(HIDE_TIMEOUT_KEY));
  sortByDelay = $state(readStoredFlag(SORT_DELAY_KEY));
  private initialized = typeof localStorage !== 'undefined';

  load() {
    if (this.initialized) return;
    this.initialized = true;
    this.hideTimeout = readStoredFlag(HIDE_TIMEOUT_KEY);
    this.sortByDelay = readStoredFlag(SORT_DELAY_KEY);
  }

  ensureLoaded() {
    this.load();
  }

  setHideTimeout(value: boolean) {
    this.initialized = true;
    this.hideTimeout = value;
    try {
      localStorage.setItem(HIDE_TIMEOUT_KEY, value ? '1' : '0');
    } catch {
      // View preference persistence is best effort.
    }
  }

  setSortByDelay(value: boolean) {
    this.initialized = true;
    this.sortByDelay = value;
    try {
      localStorage.setItem(SORT_DELAY_KEY, value ? '1' : '0');
    } catch {
      // View preference persistence is best effort.
    }
  }
}

export const nodesDisplayPreferences = new NodesDisplayPreferences();

export function isUrlTestGroup(group?: Pick<PolicyGroup, 'kind'>): boolean {
  return group?.kind?.toLowerCase().replace(/[-_]/g, '') === 'urltest';
}

export function isDelaySortEnabled(): boolean {
  return nodesDisplayPreferences.sortByDelay;
}

function isNonRemoteFailure(kind?: ProxyNode['failureKind']): boolean {
  return kind === 'local_recovering' || kind === 'cancelled' || kind === 'not_submitted';
}

export function isHideableTimeoutNode(
  node: Pick<ProxyNode, 'delay' | 'alive' | 'lastProbeAt' | 'selected' | 'failureKind'>,
): boolean {
  if (node.selected) return false;
  if (isNonRemoteFailure(node.failureKind)) return false;
  if (node.delay < 0) return true;
  return node.alive === false && Boolean(node.lastProbeAt);
}

export function matchesNodeHealthFilter(node: ProxyNode): boolean {
  return !nodesDisplayPreferences.hideTimeout || !isHideableTimeoutNode(node);
}

export function compareNodeDelay(a: ProxyNode, b: ProxyNode): number {
  const delayRank = (node: ProxyNode) => {
    if (isNonRemoteFailure(node.failureKind)) return 1;
    const failed = node.delay < 0 || (node.alive === false && node.lastProbeAt !== undefined);
    if (failed) return 2;
    if (node.delay > 0) return 0;
    return 1;
  };

  const rankDiff = delayRank(a) - delayRank(b);
  if (rankDiff !== 0) return rankDiff;

  if (delayRank(a) === 0) {
    return a.delay - b.delay;
  }

  return 0;
}
