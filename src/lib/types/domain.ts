// Mirror of Rust models::proxy_config, subscription, rule_set

export interface ProxyConfigProfile {
  id: string;
  name: string;
  kernel: string;
  format: string;
  path?: string;
  content?: unknown;
  active: boolean;
  policySelections?: Record<string, string>;
  managedSource?: ManagedSubscriptionSource;
  /** Whether to preserve routing rules bundled in this local config (default true). */
  preserveRules?: boolean;
  /** Whether to prefer DNS configuration bundled in this local config (default false). */
  preferProfileDns?: boolean;
  /** Creation/import time; stable across renames and content updates. */
  createdAtUnixMs: number;
  updatedAtUnixMs: number;
  capabilities: ProxyConfigCapabilities;
}

export interface ManagedSubscriptionSource {
  pluginId: string;
  providerId: string;
  remoteSubscriptionId: string;
  revision?: string;
  sourceName?: string;
}

export interface ProxyConfigUpsert {
  id?: string;
  name: string;
  kernel?: string;
  format?: string;
  path?: string;
  content?: unknown;
  active?: boolean;
  preserveRules?: boolean;
  preferProfileDns?: boolean;
  fetchSiteIcon?: boolean;
}

export interface ProxyConfigImport {
  id?: string;
  name: string;
  kernel?: string;
  format?: string;
  path?: string;
  content?: string;
  active?: boolean;
  preserveRules?: boolean;
  preferProfileDns?: boolean;
  fetchSiteIcon?: boolean;
}

export interface ProxyConfigCapabilities {
  hasProxyNodes: boolean;
  hasProxyGroups: boolean;
  hasRouteRules: boolean;
  hasRuleSets: boolean;
  hasSelector: boolean;
  hasUrlTest: boolean;
  featureKeys: string[];
}

export interface SubscriptionProfile {
  id: string;
  name: string;
  url: string;
  enabled: boolean;
  kernel: string;
  format: string;
  targetProxyConfigId?: string;
  managedSource?: ManagedSubscriptionSource;
  /** Persisted selector choices keyed by policy-group tag. */
  policySelections: Record<string, string>;
  /** Auto-sync interval in seconds. When set and enabled, the
   * background scheduler re-syncs this subscription. */
  updateIntervalSecs?: number;
  /** Custom User-Agent used when fetching this subscription. */
  userAgent?: string;
  /** Safe User-Agent actually resolved on the last successful sync. */
  lastResolvedUserAgent?: string;
  /** Whether to fetch this subscription through the local/system proxy. */
  useProxy?: boolean;
  /** Node filter expression (keywords / exclusions / wildcards, e.g. `香港|日本,!过期`). */
  nodeFilter?: string;
  /** Provider website URL (`http://` or `https://`). */
  websiteUrl?: string;
  /** Whether a decrypt password is stored for this subscription (never echoes plaintext). */
  hasDecryptPassword?: boolean;
  /** Whether to reload active configuration after subscription update (default true). */
  reloadAfterUpdate?: boolean;
  /** Whether to probe node latency after subscription update (default false). */
  probeAfterUpdate?: boolean;
  /** Whether to remove nodes that fail post-update latency probe (default false). */
  removeFailedNodesAfterProbe?: boolean;
  /** Whether to send an anonymous device identifier header when fetching (default false). */
  sendDeviceId?: boolean;
  /** Whether to preserve routing rules bundled in this subscription (default true). */
  preserveRules?: boolean;
  /** Whether to prefer DNS configuration bundled in this subscription (default false). */
  preferProfileDns?: boolean;
  /** Whether to fetch and cache the subscription website icon (default false). */
  fetchSiteIcon?: boolean;
  /** Safely cached data URL of the fetched subscription website icon. */
  siteIconDataUrl?: string | null;
  /** Number of proxy nodes detected during the last sync. */
  nodeCount?: number;
  uploadBytes?: number;
  downloadBytes?: number;
  /** Provider-reported aggregate use for a managed subscription. */
  usedBytes?: number;
  totalBytes?: number;
  /** Subscription expiry (ms since epoch). */
  expireAtUnixMs?: number;
  updatedAtUnixMs: number;
  lastSyncAtUnixMs?: number;
  lastError?: string;
}

export interface SubscriptionUpsert {
  id?: string;
  name: string;
  url: string;
  enabled?: boolean;
  kernel?: string;
  format?: string;
  targetProxyConfigId?: string;
  updateIntervalSecs?: number;
  userAgent?: string;
  useProxy?: boolean;
  nodeFilter?: string;
  websiteUrl?: string;
  decryptPassword?: string;
  clearDecryptPassword?: boolean;
  reloadAfterUpdate?: boolean;
  probeAfterUpdate?: boolean;
  removeFailedNodesAfterProbe?: boolean;
  sendDeviceId?: boolean;
  preserveRules?: boolean;
  preferProfileDns?: boolean;
  fetchSiteIcon?: boolean;
}

export interface SubscriptionSyncAllOutcome {
  total: number;
  succeeded: number;
  failed: number;
}

export interface SubscriptionRemovalPreview {
  subscriptionId: string;
  targetProxyConfig?: {
    id: string;
    name: string;
    active: boolean;
    sharedBySubscriptionCount: number;
  };
  managedRuleSetCount: number;
}

export interface SubscriptionRemovalOutcome {
  removedProxyConfig: boolean;
  removedManagedRuleSetCount: number;
}

export interface RuleSetProfile {
  id: string;
  name: string;
  enabled: boolean;
  builtIn: boolean;
  provenance?: RuleSetProvenance;
  managedBySubscriptionId?: string;
  commonBinding?: CommonRuleBinding;
  semanticIr: ZeroRuleIr;
  source?: RuleSetSource;
  sourceState: RuleSetSourceState;
  artifact?: ZrsArtifact;
  updatedAtUnixMs: number;
  lastSyncAtUnixMs?: number;
  lastError?: string;
}

export interface RuleSetSummary {
  id: string;
  name: string;
  enabled: boolean;
  builtIn: boolean;
  provenance?: RuleSetProvenance;
  commonBinding?: CommonRuleBinding;
  editableRuleCount: number;
  source?: RuleSetSource;
  sourceState: RuleSetSourceState;
  artifact?: ZrsArtifact;
  updatedAtUnixMs: number;
  lastSyncAtUnixMs?: number;
  lastError?: string;
}

export interface RuleSetProvenance {
  repository: string;
  revision: string;
  license: string;
  sourceUrl: string;
  sourceSha256: string;
  irSha256: string;
}

export type CommonRuleAction = 'final' | 'proxy' | 'direct' | 'reject';
export interface CommonRuleBinding { enabled: boolean; action: CommonRuleAction; order: number; }
export interface CommonRuleBindingInput { ruleSetId: string; enabled: boolean; action: CommonRuleAction; order: number; }
export interface CommonRuleInjectionStatus {
  enabled: boolean;
  effective: boolean;
  mode?: 'global' | 'rule' | 'direct';
  eligibleCount: number;
  injectedCount: number;
  reason?: string;
}

export type ZeroRuleType = 'domain_exact' | 'domain_suffix' | 'domain_keyword' | 'ipv4_cidr' | 'ipv6_cidr';
export interface ZeroRule { type: ZeroRuleType; value: string; }
export interface ZeroRuleIr { version: 1; name?: string; rules: ZeroRule[]; }
export interface RuleSetKernelPayload { id: string; name: string; zrsPath: string; checksum: number; }
export interface EffectiveRuleSetOption { tag: string; name: string; source: 'builtin' | 'subscription' | 'remote' | 'local' | 'profile'; }

export interface RuleSetSource {
  url: string;
  format: 'auto' | 'zero-rule-ir-v1' | 'clash-classical-yaml';
  updateIntervalSecs?: number;
  userAgent?: string;
  useProxy?: boolean;
}

export interface RuleSetSourceState {
  etag?: string;
  lastModified?: string;
  contentSha256?: string;
  contentBytes?: number;
  lastCheckedAtUnixMs?: number;
}

export interface ZrsArtifact {
  path: string;
  majorVersion: number;
  minorVersion: number;
  checksum: number;
  fileSize: number;
  entryCount: number;
  builtAtUnixMs: number;
}

export interface RuleSetUpsert {
  id?: string;
  name: string;
  enabled?: boolean;
  semanticIr?: ZeroRuleIr;
  source?: RuleSetSource;
}

export interface RuleSetSyncAllOutcome {
  total: number;
  updated: number;
  unchanged: number;
  failed: number;
}
