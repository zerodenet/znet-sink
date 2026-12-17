// Mirror of Rust v2 unified models::proxy_config, rule_set, route_editor, runtime_apply

export type SubscriptionFormat = 'auto' | 'zero-base64-json' | 'clash-yaml' | 'uri';

export type ProxyDnsPreference = 'auto' | 'use-client' | 'use-profile';

type RuleProviderDeclaration = { stage: 'declaration' } & (
  | { format_class: 'declared_mrs' | 'unknown_token' | 'non_string';
      behavior_class: 'omitted_or_empty' | 'domain' | 'ipcidr' | 'classical' }
  | { format_class: 'declared_domain_set'; behavior_class: 'ipcidr' | 'classical' }
);

type GroupDiagnostic =
  | { cause: 'list' | 'graph_group' | 'graph_outbound' | 'graph_conflict' | 'graph_target' | 'graph_schema' | 'graph_other' }
  | { cause: 'name' | 'outbound_conflict' | 'group_conflict' | 'group_type' | 'member_list'; group_index: number }
  | { cause: 'member_type' | 'member_empty' | 'member_reference'; group_index: number; member_index: number }
  | { cause: 'count'; declared_groups: number; converted_groups: number }
  | { cause: 'alignment'; group_index: number; declared_groups: number; converted_groups: number;
      binding: 'explicit' | 'providers' | 'include' | 'mixed' | 'unspecified' };

type NodeIssues = {
  disposition: 'blocking' | 'advisory';
  dynamic: boolean; relay: boolean; provider: boolean; ambiguous: boolean; duplicates: boolean;
  other: number;
  rows: Array<{
    source: 'main' | 'provider' | 'provider_uri';
    protocol: 'shadowsocks' | 'ssr' | 'vmess' | 'vless' | 'trojan' | 'socks5' | 'http' | 'hysteria2' | 'hysteria' | 'mieru' | 'other';
    reason: 'shape' | 'identity' | 'dialer' | 'unsupported' | 'endpoint' | 'authentication' | 'plugin' | 'transport'
      | 'web_socket' | 'grpc' | 'reality' | 'obfuscation' | 'tls' | 'option' | 'uri' | 'prefix_limit' | 'special'
      | 'kernel_schema' | 'kernel_protocol' | 'kernel_other';
    count: number;
  }>;
};

export interface SubscriptionOptions {
  url: string;
  enabled: boolean;
  pendingApply?: { candidateRevision: number; startedAtUnixMs: number } | null;
  updateIntervalSecs: number;
  format: SubscriptionFormat;
  userAgent?: string | null;
  useProxy?: boolean | null;
  websiteUrl?: string | null;
  probeAfterUpdate?: boolean | null;
  sendDeviceId?: boolean | null;
  fetchSiteIcon?: boolean | null;
  siteIconDataUrl?: string | null;
  lastResolvedUserAgent?: string | null;
  lastParsedSource?: {
    parsedFormat: 'zero_base64_json' | 'clash_yaml' | 'uri' | 'sing_box' | 'surge';
    base64Wrapped: boolean;
  };
  lastMainDownload?: {
    builtinAgent?: 'clash_meta' | 'mihomo' | 'clash_verge' | 'sing_box' | 'v2ray' | 'shadowrocket' | 'surge' | 'zero' | 'zero_combo';
    attempts?: number;
    source?: SubscriptionOptions['lastParsedSource'];
  };
  hasDecryptPassword?: boolean;

  etag?: string | null;
  lastModified?: string | null;
  contentSha256?: string | null;
  clashRulesVerified?: boolean;

  lastUpdatedAtUnixMs?: number | null;
  lastCheckedAtUnixMs?: number | null;
  lastError?: string | null;
  lastErrorReason?: string | null;
  routingState?: 'pending' | 'blocked' | null;
  nodeWarning?: SubscriptionOptions['lastErrorDetail'];
  lastErrorDetail?:
    | { source: 'main'; kind: 'group_pruned'; group?: GroupDiagnostic; index?: never; node_issues?: NodeIssues }
    | { source: 'main'; kind: 'transport_connect'; connect_stage?: 'refused' | 'unreachable' | 'tls' | 'unexpected_eof'; index?: never; declaration?: never }
    | { source: 'main'; kind: 'rule_provider_format'; index: number; declaration: RuleProviderDeclaration; node_issues?: NodeIssues }
    | { source: 'main'; kind: string | { http: { status: number } } | {
        nodes: { unsupported: number; invalid: number; duplicate: number };
      }; index?: number; declaration?: never; connect_stage?: never; node_issues?: NodeIssues }
    | { source: 'rule'; kind: string; index: number; category: string; fields: number; node_issues?: NodeIssues }
    | { source: 'rules'; index: number; total: number; failure: string | {
        classical: { kind: string; rule: string; index: number; arguments: number };
      } }
    | null;

  nodeCount?: number | null;
  uploadBytes?: number | null;
  downloadBytes?: number | null;
  usedBytes?: number | null;
  totalBytes?: number | null;
  expireAtUnixMs?: number | null;
}

export interface ManagedSource {
  pluginId: string;
  providerId: string;
  remoteSubscriptionId: string;
  revision?: string | null;
  sourceName?: string | null;
  sealed: boolean;
}

export type ProxyRuleSetSource =
  | {
      kind: 'remote';
      url: string;
      format: string;
      updateIntervalSecs?: number | null;
      userAgent?: string | null;
    }
  | {
      kind: 'builtin';
      id: string;
    }
  | {
      kind: 'local';
    };

export interface ProxyRuleSet {
  tag: string;
  name: string;
  source: ProxyRuleSetSource;
  readOnly: boolean;
  etag?: string | null;
  lastModified?: string | null;
  rawSha256?: string | null;
  clashConversionVerified?: boolean;
  artifactSha256?: string | null;
  entryCount?: number | null;
  lastCheckedAtUnixMs?: number | null;
  lastUpdatedAtUnixMs?: number | null;
  lastError?: string | null;
}

export interface EndpointDirections {
  inbound?: boolean;
  outbound?: boolean;
}

export interface EndpointPreference {
  protocol: string;
  enabled?: boolean;
  directions?: EndpointDirections;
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

/** Minimum independent proxy configuration unit. Subscriptions are an optional attribute. */
export interface ProxyConfig {
  id: string;
  name: string;
  position: number;
  preserveRules?: boolean | null;

  content?: unknown;
  subscription?: SubscriptionOptions | null;
  selections: Record<string, string>;
  ruleSets: ProxyRuleSet[];
  endpointPreferences?: Record<string, EndpointPreference>;
  dnsPreference?: ProxyDnsPreference;
  managedSource?: ManagedSource | null;
  revision: number;
  createdAtUnixMs: number;
  updatedAtUnixMs: number;
  capabilities: ProxyConfigCapabilities;
}

export interface CreateProxyConfigInput {
  name: string;
  content: unknown;
  preserveRules?: boolean | null;
  dnsPreference?: ProxyDnsPreference;
  activate?: boolean;
}

export interface ImportProxyConfigInput {
  name: string;
  content?: string | null;
  path?: string | null;
  preserveRules?: boolean;
  dnsPreference?: ProxyDnsPreference;
  activate?: boolean;
}

export interface SubscriptionOptionsPatch {
  url?: string;
  enabled?: boolean;
  updateIntervalSecs?: number;
  format?: string;
  userAgent?: string | null;
  useProxy?: boolean | null;
  websiteUrl?: string | null;
  probeAfterUpdate?: boolean | null;
  sendDeviceId?: boolean | null;
  fetchSiteIcon?: boolean | null;
  decryptPassword?: string;
  clearDecryptPassword?: boolean;
}

export interface UpdateProxyConfigInput {
  id: string;
  expectedRevision?: number;
  name?: string;
  content?: unknown;
  preserveRules?: boolean | null;
  dnsPreference?: ProxyDnsPreference;
  subscription?: SubscriptionOptionsPatch;
}

export interface AddSubscriptionInput {
  name: string;
  url: string;
  preserveRules?: boolean | null;
  dnsPreference?: ProxyDnsPreference;
  enabled?: boolean;
  updateIntervalSecs?: number;
  format?: string;
  userAgent?: string | null;
  useProxy?: boolean | null;
  websiteUrl?: string | null;
  probeAfterUpdate?: boolean | null;
  sendDeviceId?: boolean | null;
  fetchSiteIcon?: boolean | null;
  decryptPassword?: string;
  activate?: boolean;
}

export interface RemoveProxyConfigInput {
  id: string;
  expectedSelectionGeneration: number;
  expectedReplacementRevision?: number;
  replacementId?: string | null;
  expectedRevision: number;
  expectedActive: boolean;
}

export interface RemoveProxyConfigOutcome {
  removedId: string;
  wasActive: boolean;
  nextActiveId?: string | null;
  stoppedRuntime: boolean;
}

export type ApplyStatus =
  | 'not-submitted'
  | 'in-progress'
  | 'succeeded'
  | 'failed'
  | 'unknown';

export type ApplyTrigger =
  | 'switch-config'
  | 'config-edited'
  | 'subscription-updated'
  | 'rule-set-updated'
  | 'app-settings-changed'
  | 'plugin-protected-load'
  | 'route-edited'
  | 'startup';

export interface ApplyOutcome {
  status: ApplyStatus;
  trigger: ApplyTrigger;
  profileId?: string | null;
  coreInstanceId?: string | null;
  configRevision?: string | null;
  message?: string | null;
}

export interface SyncProxyConfigOutcome {
  config: ProxyConfig;
  contentUpdated: boolean;
  ruleSetsUpdated: number;
  applyOutcome?: ApplyOutcome | null;
}

export interface SyncFailureItem {
  id: string;
  name: string;
  message: string;
}

export interface SyncAllOutcome {
  total: number;
  succeeded: number;
  failed: number;
  errors: (SyncFailureItem & { status: 'failed' | 'unknown' })[];
}

// ── Built-in read-only rule-set library ──

export interface RuleSetProvenance {
  repository: string;
  revision: string;
  license: string;
  sourceUrl: string;
  sourceSha256: string;
  irSha256: string;
}

export interface BuiltinRuleSet {
  /** Catalog identity; used as the default tag when attached to a ProxyConfig. */
  id: string;
  name: string;
  artifactSha256: string;
  entryCount: number;
  provenance: RuleSetProvenance;
  updatedAtUnixMs: number;
}

export type UserRuleSetSource =
  | {
      kind: 'local';
      rulesText: string;
    }
  | {
      kind: 'remote';
      url: string;
      format: string;
    };

export interface UserRuleSet {
  tag: string;
  name: string;
  source: UserRuleSetSource;
  etag?: string | null;
  lastModified?: string | null;
  rawSha256?: string | null;
  clashConversionVerified?: boolean;
  artifactSha256?: string | null;
  entryCount?: number | null;
  lastCheckedAtUnixMs?: number | null;
  lastUpdatedAtUnixMs?: number | null;
  lastError?: string | null;
}

export interface UserRuleSetLibrary {
  revision: string;
  ruleSets: UserRuleSet[];
}

export interface SaveUserRuleSetInput {
  expectedRevision?: string | null;
  originalTag?: string | null;
  tag: string;
  name: string;
  source: UserRuleSetSource;
}

export interface RuleSetUpdateSummary {
  total: number;
  updated: number;
  unchanged: number;
  failed: number;
  errors: SyncFailureItem[];
}

// ── Direct Route Editor ──

export type UserRoutePlacement = 'before_profile' | 'after_profile';

export interface RouteRuleRow {
  id: string;
  enabled: boolean;
  rule: Record<string, unknown>;
  placement?: UserRoutePlacement;
}

export interface TargetDirections {
  inbound: boolean;
  outbound: boolean;
}

export interface RouteTargetOption {
  kind: string;
  tag: string;
  label: string;
  targetType?: 'builtin' | 'endpoint' | 'group' | 'outbound' | 'inbound' | string;
  source?: 'builtin' | 'local_endpoint' | 'proxy_config' | string;
  protocol?: string | null;
  enabled?: boolean;
  directions?: TargetDirections;
  outboundUsable?: boolean;
  inboundUsable?: boolean;
  availability?: 'available' | 'disabled' | 'inbound_only' | 'conflict' | string;
  reason?: string | null;
}

export interface TargetConflict {
  tag: string;
  sources: string[];
  message: string;
}

export interface ConfigTargetCatalog {
  configId?: string | null;
  configName?: string | null;
  targets: RouteTargetOption[];
  conflicts: TargetConflict[];
}

export interface EndpointReferenceImpact {
  scope: 'app_config' | 'proxy_config' | string;
  configId?: string | null;
  configName: string;
  location: string;
  summary: string;
}

export interface EndpointImpactReport {
  tag: string;
  references: EndpointReferenceImpact[];
}

export interface RouteEditorSnapshot {
  configId: string;
  configName: string;
  revision: number;
  readOnlyReason?: string | null;
  rules: RouteRuleRow[];
  finalAction: Record<string, unknown>;
  targets: RouteTargetOption[];
  targetConflicts?: TargetConflict[];
  ruleSets: ProxyRuleSet[];
  userRuleSets?: UserRuleSet[];
  builtinRuleSets: BuiltinRuleSet[];
}

export interface UserRouteRuleStatus {
  id: string;
  active: boolean;
  inactiveReason?: string | null;
}

export interface UserRouteRulesSnapshot {
  revision: string;
  activeConfigId?: string | null;
  activeConfigName?: string | null;
  rules: RouteRuleRow[];
  statuses: UserRouteRuleStatus[];
  targets: RouteTargetOption[];
  targetConflicts?: TargetConflict[];
  userRuleSets: UserRuleSet[];
  configRuleSets: ProxyRuleSet[];
  builtinRuleSets: BuiltinRuleSet[];
}

export interface SaveUserRoutesInput {
  expectedRevision: string;
  rules: RouteRuleRow[];
}

export interface SaveUserRoutesOutcome {
  revision: string;
  applied: boolean;
  applyOutcome?: ApplyOutcome | null;
}

export interface SaveRoutesInput {
  configId: string;
  expectedRevision: number;
  rules: RouteRuleRow[];
  finalAction: Record<string, unknown>;
  attachBuiltinRuleSetIds?: string[];
}

export interface SaveRoutesOutcome {
  configId: string;
  revision: number;
  applied: boolean;
  applyOutcome?: ApplyOutcome | null;
}
