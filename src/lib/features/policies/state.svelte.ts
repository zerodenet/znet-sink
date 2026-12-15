import { createLatestRequestGate } from '$lib/services/latest-request-gate.js';
import { retainConfiguredPolicyGroups, shouldApplyPolicyProbeEvent } from '$lib/services/node-state-reconcile';
import type { ClientScope, ConfigProxyNode, PolicyGroup, ProxyModeStatus } from '$lib/types/gui-api';

export function samePolicyScope(a?: ClientScope | null, b?: ClientScope | null): boolean {
  return !!a?.profileId && a.profileId === b?.profileId && a.coreInstanceId === b.coreInstanceId
    && String(a.configRevision) === String(b.configRevision);
}

/** Only a guarded batch can supply a missing row scope. Never overwrite a conflicting one. */
export function scopedPolicyGroups(groups: PolicyGroup[], scope: ClientScope): PolicyGroup[] {
  const consistent = groups.every(group => !group.scope || samePolicyScope(group.scope, scope));
  return groups.map(group => ({ ...group, scope: consistent ? scope : undefined }));
}

interface Ports {
 getGuiProxyModeStatus(): Promise<ProxyModeStatus>;
 getConfigProxyNodes(): Promise<ConfigProxyNode[]>;
 getConfigPolicyGroups(): Promise<PolicyGroup[]>;
 getGuiPolicyGroups(): Promise<PolicyGroup[]>;
 errorMessage(error: unknown): string;
 onProxyModeChange?: () => void;
}
export class PolicyState {
  private _proxyMode = $state<ProxyModeStatus | null>(null);
  get proxyMode(): ProxyModeStatus | null { return this._proxyMode; }
  set proxyMode(value: ProxyModeStatus | null) {
    this._proxyMode = value;
    this.ports.onProxyModeChange?.();
  }
  policyGroups = $state.raw<PolicyGroup[]>([]);
  policyGroupsUpdatedAt = $state(0);
  policyGroupsError = $state<string | null>(null);
  configNodes = $state.raw<ConfigProxyNode[]>([]);
  configPolicyGroups = $state.raw<PolicyGroup[]>([]);
  readonly configNodesRefreshGate = createLatestRequestGate();
  readonly configPolicyGroupsRefreshGate = createLatestRequestGate();
  readonly policyGroupsRefreshGate = createLatestRequestGate();
  readonly proxyModeRefreshGate = createLatestRequestGate();
  modeError = $state<string | null>(null);
  configNodesError = $state<string | null>(null);
  configGroupsError = $state<string | null>(null);
  get lastError() { return this.policyGroupsError || this.modeError || this.configNodesError || this.configGroupsError; }
  private lifecycle = 0;
  private ports: Ports;
  constructor(ports: Ports) { this.ports = ports; }
  invalidate() {
    this.lifecycle += 1;
    this.configNodesRefreshGate.reset(); this.configPolicyGroupsRefreshGate.reset();
    this.policyGroupsRefreshGate.reset(); this.proxyModeRefreshGate.reset();
  }
  async refreshProxyMode() {
    const request = this.proxyModeRefreshGate.begin();
    try {
      const mode = await this.ports.getGuiProxyModeStatus();
      if (this.proxyModeRefreshGate.canApply(request)) { this.proxyMode = mode; this.modeError = null; }
    } catch (error) {
      if (this.proxyModeRefreshGate.canApply(request)) { this.proxyMode = null; this.modeError = this.ports.errorMessage(error); }
    }
  }

  async refreshConfigNodes() {
    const request = this.configNodesRefreshGate.begin();
    try {
      const nodes = await this.ports.getConfigProxyNodes();
      if (this.configNodesRefreshGate.canApply(request)) {
        this.configNodes = nodes; this.configNodesError = null;
      }
    } catch (error) {
      if (this.configNodesRefreshGate.canApply(request)) this.configNodesError = this.ports.errorMessage(error);
      // Keep the last known-good config snapshot during a config reload.
    }
  }

  async refreshConfigPolicyGroups() {
    const request = this.configPolicyGroupsRefreshGate.begin();
    try {
      const groups = await this.ports.getConfigPolicyGroups();
      if (this.configPolicyGroupsRefreshGate.canApply(request)) {
        this.configPolicyGroups = groups; this.configGroupsError = null;
        return groups;
      }
    } catch (error) {
      if (this.configPolicyGroupsRefreshGate.canApply(request)) this.configGroupsError = this.ports.errorMessage(error);
      // Preserve the previous snapshot until a newer request succeeds.
    }
  }

  async refreshPolicyGroups() {
    const request = this.policyGroupsRefreshGate.begin();
    try {
      const groups = await this.ports.getGuiPolicyGroups();
      if (this.policyGroupsRefreshGate.canApply(request)) {
        this.policyGroups = groups;
        this.policyGroupsUpdatedAt = Date.now();
        this.policyGroupsError = null;
        return true;
      }
    } catch (e: any) {
      if (this.policyGroupsRefreshGate.canApply(request)) this.policyGroupsError = this.ports.errorMessage(e);
      console.warn('[gui-state] policy groups failed');
    }
    return false;
  }

  async refreshNodeStateAfterConfigChange() {
    const lifecycle = ++this.lifecycle;
    this.policyGroupsUpdatedAt = 0;
    this.configNodesRefreshGate.reset();
    this.configPolicyGroupsRefreshGate.reset();
    this.policyGroupsRefreshGate.reset();

    await Promise.allSettled([
      this.refreshConfigNodes(),
      this.refreshConfigPolicyGroups(),
    ]);

    if (lifecycle !== this.lifecycle) return;
    this.policyGroups = retainConfiguredPolicyGroups(this.policyGroups, this.configPolicyGroups);
    await this.refreshPolicyGroups();
  }

  applyPolicyProbeCompleted(event: import('$lib/types/gui-api').PolicyProbeCompletedEvent) {
    // A tag is only a refresh hint. The event has no configuration identity,
    // so even a newer timestamp cannot authorize members or selection.
    if (!shouldApplyPolicyProbeEvent(this.configPolicyGroups, this.policyGroups, event.policyTag)) return;
    return this.refreshPolicyGroups();
  }

}
