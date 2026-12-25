// GUI 层业务接口类型定义
// 对应 Rust 后端的 gui_* 命令 DTO

export type SelfTestCheckStatus = 'pass' | 'warn' | 'fail';

export interface SelfTestCheckItem {
  key: string;
  status: SelfTestCheckStatus;
  message: string;
  details?: unknown;
}

export interface SelfTestSnapshot {
  ready: boolean;
  blockingIssues: string[];
  warningCount: number;
  activeProxyConfigId?: string;
  activeProxyConfigName?: string;
  checks: SelfTestCheckItem[];
  suggestedFlow: 'setup' | 'ready' | 'troubleshoot';
}

export type ConnectionState = 'disconnected' | 'connecting' | 'connected' | 'error';
export type ProxyMode = 'global' | 'rule' | 'direct';

export type ClientSourceStatus = 'initializing' | 'ready' | 'degraded' | 'offline';

export interface ClientScope {
  profileId?: string;
  /** Native content digest is a lossless decimal string; numeric fixtures remain compatible. */
  configRevision: string | number;
  coreInstanceId: number;
}

/** Revisioned recovery point owned by the Rust Client Core. */
export interface ClientCoreSnapshot {
  revision: number;
  /** Client lifecycle/configuration generation; absent on older hosts. */
  scopeGeneration?: number;
  scope: ClientScope;
  sourceStatus: ClientSourceStatus;
  activeProbeJobs: ProbeJobSnapshot[];
}

export type ProbeJobKind = 'outbound' | 'manual_policy' | 'scheduled_policy_observation';
export type ProbeJobState =
  | 'running'
  | 'completed'
  | 'partially_failed'
  | 'failed'
  | 'timed_out'
  | 'cancelled'
  | 'invalidated_by_config_change'
  | 'invalidated_by_core_restart';
export type ProbeObservationSource = 'manual_outbound' | 'manual_policy' | 'scheduled_policy';

export interface ProbeTargetResult {
  targetTag: string;
  reachable: boolean;
  latencyMs?: number;
  message?: string;
  source: ProbeObservationSource;
  observedAtUnixMs: number;
}

export interface ProbeObservation extends ProbeTargetResult {
  scope: ClientScope;
  jobKind: ProbeJobKind;
  policyTag?: string;
  selectedTag?: string;
}

export interface ProbeJobSnapshot {
  sharedProgress?: { operationId: string; completed: number; total: number };
  id: number;
  scope: ClientScope;
  kind: ProbeJobKind;
  state: ProbeJobState;
  targetTags: string[];
  results: ProbeTargetResult[];
  completed: number;
  succeeded: number;
  failed: number;
  startedAtUnixMs: number;
  updatedAtUnixMs: number;
  deadlineAtUnixMs: number;
}

export interface StartProbeRequest {
  expectedScope?: ClientScope;
  kind: ProbeJobKind;
  targetTags: string[];
  timeoutMs?: number;
}

export type ToolJobKind =
  | 'dns_lookup'
  | 'dns_cache'
  | 'fake_ip_lookup'
  | 'fake_ip_clear'
  | 'route_trace';
export type ToolJobState =
  | 'queued'
  | 'running'
  | 'cancelling'
  | 'completed'
  | 'failed'
  | 'timed_out'
  | 'cancelled'
  | 'invalidated_by_config_change'
  | 'invalidated_by_core_restart';
export interface ToolJobError {
  code: string;
  message: string;
  details?: unknown;
}
export interface ToolJobSnapshot<TResult = unknown> {
  id: number;
  scope: ClientScope;
  kind: ToolJobKind;
  state: ToolJobState;
  subject: string;
  params: Record<string, unknown>;
  result?: TResult;
  error?: ToolJobError;
  createdAtUnixMs: number;
  startedAtUnixMs?: number;
  updatedAtUnixMs: number;
  deadlineAtUnixMs: number;
}
export interface StartToolJobRequest {
  expectedScope?: ClientScope;
  expectedClientRevision?: number;
  kind: ToolJobKind;
  params?: Record<string, unknown>;
  timeoutMs?: number;
}
export interface ToolKindRuntimeSnapshot {
  kind: ToolJobKind;
  queued: number;
  running: number;
  cancelling: number;
  retained: number;
}
export interface ToolRuntimeSnapshot {
  maxPendingJobs: number;
  dnsMaxConcurrency: number;
  routeMaxConcurrency: number;
  mutationMaxConcurrency: number;
  queued: number;
  running: number;
  cancelling: number;
  retained: number;
  active: number;
  kernelCancellation: string;
  kinds: ToolKindRuntimeSnapshot[];
}

export interface StableNodeId {
  profileId: string;
  configRevision: string | number;
  tag: string;
}

export interface StablePolicyId {
  profileId: string;
  configRevision: string | number;
  tag: string;
}

export type NodeObservationSource =
  | 'runtime_snapshot'
  | 'manual_outbound'
  | 'manual_policy'
  | 'scheduled_policy';

export type ProbeFailureKind =
  | 'remote_unreachable'
  | 'local_recovering'
  | 'cancelled'
  | 'not_submitted'
  | 'unknown';

export interface NodeSnapshot {
  id: StableNodeId;
  tag: string;
  protocol: string;
  server?: string;
  port?: number;
  localAddresses?: string[];
  udp?: boolean;
  network?: string;
  tls?: boolean;
  sni?: string;
  cipher?: string;
  groupTags: string[];
  selectedIn: string[];
  runtimeAvailable: boolean;
  alive?: boolean;
  latencyMs?: number;
  lastObservedAtUnixMs?: number;
  lastObservationSource?: NodeObservationSource;
  lastFailureKind?: ProbeFailureKind;
  activeProbeJobIds: number[];
  history: ProbeObservation[];
  actionValid: boolean;
}

export interface NodeGroupSnapshot {
  id: StablePolicyId;
  tag: string;
  kind: string;
  selected?: string;
  memberTags: string[];
  runtimeAvailable: boolean;
  available: boolean;
  reason?: string;
}

export interface ProbeDecision {
  policyTag: string;
  selected: string;
  previousSelected: string;
  bestCandidate?: string;
  currentLatencyMs?: number;
  bestLatencyMs?: number;
  toleranceMs: number;
  reason: string;
  evaluatedAtUnixMs: number;
  excluded: { member: string; reason: string }[];
}

export interface SharedProbeView {
  coreInstanceId: string;
  configGeneration: string;
  networkGeneration: string;
  version: string;
  actualTargets: Record<string, string>;
  decisions: ProbeDecision[];
}

export interface NodeScreenSnapshot {
  sharedProbes?: SharedProbeView;
  probeMode?: 'diagnostic' | 'shared' | 'offline';
  revision: number;
  scope: ClientScope;
  sourceStatus: ClientSourceStatus;
  groups: NodeGroupSnapshot[];
  nodes: NodeSnapshot[];
  activeProbeJobs: ProbeJobSnapshot[];
}

export interface ConnectionStatus {
  state: ConnectionState;
  message?: string;
  uptimeMs?: number;
  startedAtUnixMs?: number;
  activeConnections?: number;
  /** Control-plane (IPC) reachability; independent of runtime forwarding health. */
  coreAvailable?: boolean;
  /** Last control-plane health probe error when IPC failed. */
  healthProbeError?: string;
  /** Machine-readable probe failure code (`timeout`, `connection_closed`, `permission_denied`, etc.). */
  healthProbeErrorCode?: string;
  /** Kernel-reported process liveness when present on `query.health`. */
  processAlive?: boolean;
  /** Kernel-reported overall health (`query.health`). */
  healthy?: boolean;
  /** Distinguished health state (`healthy` | `degraded` | `unknown`). */
  healthStatus?: CoreHealthStatus;
  /** Kernel-reported forwarding readiness (`query.health`). */
  forwardingReady?: boolean;
  /** Active kernel instance identity reported by `query.health`. */
  coreInstanceId?: string;
  /** Active kernel configuration generation reported by `query.health`. */
  configGeneration?: number;
  systemProxyEnabled?: boolean;
  /** OS state is separate from the client's guarded proxy ownership. */
  systemProxyActualEnabled?: boolean;
  systemProxyHost?: string;
  systemProxyPort?: number;
  /** Process details from backend CoreProcessStatus */
  processState?: string;
  processPid?: number | null;
  processExitCode?: number | null;
  processExitReason?: string;
  processEndpointPath?: string;
  localProxyHost?: string;
  localProxyPort?: number;
}

export interface ProxyModeStatus {
  currentMode: ProxyMode;
  availableModes: ProxyMode[];
  globalOutbound?: string;
  message?: string;
}

export interface CoreOverview {
  coreState: 'stopped' | 'starting' | 'running' | 'stopping' | 'error';
  version?: string;
  uptimeMs?: number;
  memoryUsageBytes?: number;
  cpuUsagePercent?: number;
  /** Kernel-reported process liveness when present. */
  processAlive?: boolean;
  /** Kernel-reported overall health when present. */
  healthy?: boolean;
  /** Distinguished health state (`healthy` | `degraded` | `unknown`). */
  healthStatus?: CoreHealthStatus;
  /** Source of the health snapshot (`health_query` | `ping_fallback`). */
  probeSource?: 'health_query' | 'ping_fallback' | string;
  /** Active kernel instance identity when reported. */
  coreInstanceId?: string;
  /** Active kernel configuration generation when reported. */
  configGeneration?: number;
  /** Outbound device health snapshots when reported by Zero `query.health`. */
  outboundDevices?: GuiOutboundDeviceHealth[];
  /** Control link status when reported by Zero `query.health`. */
  controlLink?: GuiControlLinkHealth;
  /** Whether forwarding is free of kernel-reported degraded reasons. */
  forwardingReady?: boolean;
  /** Machine-readable degraded reasons from Zero `query.health`. */
  degradedReasons?: string[];
  /** Number of catalog components currently isolated by supervision faults. */
  isolatedComponents?: number;
  /** Number of inbound sources currently isolated by supervision faults. */
  isolatedInbounds?: number;
  /** True when old component or inbound cleanup is still pending confirmation. */
  pendingCleanup?: boolean;
  /** Concise status of the most recent configuration apply/reload attempt. */
  lastConfigApply?: GuiConfigApplyHealth;
}

/**
 * Single-owner runtime/control-plane projection published by the Rust host
 * (`runtime:state` event and `gui_runtime_state` command).
 */
export interface GuiRuntimeStateSnapshot {
  seq: number;
  sampledAtUnixMs: number;
  eventStreamStatus: string;
  connection: ConnectionStatus | null;
  connectionError: string | null;
  coreOverview: CoreOverview | null;
  tun: import('./tun').GuiManagedTunStatus | null;
  tunError: string | null;
  savedTunEnabled?: boolean;
  proxyMode: ProxyModeStatus | null;
  proxyModeError: string | null;
  capabilities: GuiZeroCapabilities | null;
  policyGroups?: PolicyGroup[];
  policyGroupsUpdatedAtUnixMs: number;
  policyGroupsError: string | null;
  configNodes?: ConfigProxyNode[];
  configPolicyGroups?: PolicyGroup[];
}

export interface TrafficStats {
  uploadBytesPerSec: number;
  downloadBytesPerSec: number;
  totalUploadBytes: number;
  totalDownloadBytes: number;
  connectionCount: number;
  sampledAtUnixMs?: number;
  stable?: boolean;
}

export interface TrafficRateSample extends TrafficStats {
  sampledAtUnixMs: number;
  stable: boolean;
}

export interface ConfigProxyNode {
  tag: string;
  protocol: string;
  isSelector: boolean;
  /** Server hostname / IP (from `protocol.server`). */
  server?: string;
  /** Remote port (from `protocol.port`). */
  port?: number;
  /** Configured local tunnel IPs/CIDRs. */
  localAddresses?: string[];
  /** Whether the outbound supports UDP relay. */
  udp?: boolean;
  /** Transport network type: tcp / ws / grpc / h2. */
  network?: string;
  /** Whether TLS is enabled. */
  tls?: boolean;
  /** Server Name Indication. */
  sni?: string;
  /** Cipher / encryption algorithm. */
  cipher?: string;
}

export interface PolicyOutbound {
  tag: string;
  type: string;
  delayMs?: number;
  alive?: boolean;
  lastCheckedUnixMs?: number;
  lastError?: string;
  failureKind?: ProbeFailureKind;
}

export interface PolicyProbeCompletedEvent {
  policyTag: string;
  trigger?: 'startup' | 'scheduled' | 'manual' | string;
  url?: string;
  startedAtUnixMs?: number;
  completedAtUnixMs?: number;
  durationMs?: number;
  selected?: string;
  members: PolicyOutbound[];
}

export interface PolicyProbeAccepted {
  accepted: boolean;
  result?: {
    policyTag?: string;
    probeTriggered?: boolean;
  };
}

export interface PolicyGroup {
  available?: boolean;
  reason?: string;
  name: string;
  kind?: string;
  selected?: string;
  outbounds: PolicyOutbound[];
}

export type ControlLinkPhase = 'disabled' | 'connecting' | 'connected' | 'backoff' | 'stopped' | string;

export interface GuiControlLinkHealth {
  phase: ControlLinkPhase;
  connectedUrl?: string;
  activeSubscription?: string;
  consecutiveFailures: number;
  nextBackoffMs?: number;
  lastError?: string;
}

export type CoreHealthStatus = 'healthy' | 'degraded' | 'unknown';
export type ConfigApplyRollbackStatus = 'not_needed' | 'restored' | 'failed' | 'unconfirmed' | string;

export interface GuiConfigApplyHealth {
  succeeded: boolean;
  stage?: string;
  retryable: boolean;
  /** Rollback confirmation state; omitted on older kernels (treat as unknown). */
  rollbackStatus?: ConfigApplyRollbackStatus;
  error?: string;
  recordedAtUnixMs: number;
}

export interface GuiCoreHealth {
  processAlive?: boolean;
  healthy: boolean;
  healthStatus?: CoreHealthStatus;
  probeSource?: 'health_query' | 'ping_fallback' | string;
  engineVersion?: string;
  startedAtUnixMs?: number;
  coreInstanceId?: string;
  configGeneration?: number;
  forwardingReady?: boolean;
  degradedReasons?: string[];
  isolatedComponents?: number;
  isolatedInbounds?: number;
  pendingCleanup?: boolean;
  lastConfigApply?: GuiConfigApplyHealth;
  /** Absent on older kernels; an empty list is not peer reachability proof. */
  outboundDevices?: GuiOutboundDeviceHealth[];
  /** Absent on older kernels or when control link is not configured. */
  controlLink?: GuiControlLinkHealth;
}

export interface GuiOutboundDeviceHealth {
  tag: string;
  peerIndex: number;
  state: string;
  lastHandshakeAgeMs?: number;
  lastAuthenticatedPacketAgeMs?: number;
  endpointResolutionFailed: boolean;
}

export interface GuiDeviceCapacity {
  usedBytes: number;
  totalBytes: number;
  availableBytes: number;
  accountingBasis: string;
}

export interface GuiProcessLoad {
  rssBytes?: number | null;
  cgroupMemoryBytes?: number | null;
  cgroupMemoryLimitBytes?: number | null;
  accountingBasis: string;
}

export interface GuiDeviceInterfaceLoad {
  name: string;
  displayName?: string | null;
  accountingBasis: string;
  rxBytesPerSecond?: number | null;
  txBytesPerSecond?: number | null;
}

export interface GuiDeviceLoadSnapshot {
  coreInstanceId: string;
  sampledAtUnixMs: number;
  windowMs?: number | null;
  cpuPercent?: number | null;
  cpuAccountingBasis: string;
  memory?: GuiDeviceCapacity | null;
  filesystem?: GuiDeviceCapacity | null;
  network?: GuiDeviceInterfaceLoad[] | null;
  process?: GuiProcessLoad | null;
}

export type GuiDnsQueryOrigin = 'wire' | 'internal' | 'node_bootstrap' | string;
export type GuiDnsQueryOutcome = 'cache_hit' | 'fake_ip' | 'upstream_answer' | 'nx_domain' | 'error' | string;

export interface GuiDnsQueryFilter {
  qname?: string;
  outcome?: GuiDnsQueryOutcome;
  limit?: number;
}

export interface GuiDnsQueryRecord {
  queryId: number;
  occurredAtUnixMs: number;
  origin: GuiDnsQueryOrigin;
  qname: string;
  qtype: string;
  serverTag?: string | null;
  outcome: GuiDnsQueryOutcome;
  rcode?: string | null;
  answers: string[];
  ttlSecs?: number | null;
  latencyMs: number;
  error?: string | null;
}

export type GuiPassiveRelayHealthState = 'quarantined' | 'half_open' | 'healthy' | string;

export interface GuiPassiveRelayHealthEvent {
  policyTag: string;
  memberTag: string;
  target: string;
  port: number;
  state: GuiPassiveRelayHealthState;
  quarantineDurationMs?: number | null;
}

export interface GuiZeroCapabilities {
  available: boolean;
  apiVersion?: string;
  schemaVersion?: string;
  contracts?: GuiApiContractVersions;
  errorCodes: string[];
  globalLimitations: string[];
  features: string[];
  permissions: string[];
  trafficStatistics?: import('$lib/features/traffic/types').TrafficCapability;
  adapters: GuiCapabilityEndpoint[];
  sinks: GuiCapabilityEndpoint[];
  protocols: GuiProtocolCapability[];
  buildFeatures: string[];
  error?: string;
}

export interface GuiCapabilityEndpoint {
  kind: string;
  enabled: boolean;
}

export interface GuiContractVersionRange {
  current: number;
  minimumSupported: number;
}

export interface GuiApiContractVersions {
  capabilities: GuiContractVersionRange;
  controlApi: GuiContractVersionRange;
  configSchema: GuiContractVersionRange;
  errorCodes: GuiContractVersionRange;
}

export interface GuiCapabilityState {
  supported: boolean;
  level: string;
  notes: string[];
}

export interface GuiProtocolCapability {
  name: string;
  status: 'supported' | 'partial' | 'experimental' | 'unsupported';
  compiled?: boolean;
  feature?: string;
  compatibilityBaseline?: string;
  transports?: string[];
  inboundTcp: boolean;
  inboundUdp: boolean;
  outboundTcp: boolean;
  outboundUdp: boolean;
  mux: boolean;
  inboundTcpState: GuiCapabilityState;
  inboundUdpState: GuiCapabilityState;
  outboundTcpState: GuiCapabilityState;
  outboundUdpState: GuiCapabilityState;
  muxState: GuiCapabilityState;
  limitations: string[];
}

export interface GuiFeatureStatus {
  key: string;
  supported: boolean;
  enabled: boolean;
  state: string;
  reason?: string;
}

export interface GuiFakeIpClearInput {
  domain?: string;
  ip?: string;
}

export interface GuiFakeIpClearResult {
  coreInstanceId?: string;
  configRevision?: number;
  enabled: boolean;
  scope: 'all' | 'domain' | 'ip';
  domain?: string;
  ip?: string;
  removedMappings: number;
  removedAddresses: number;
  liveMappings: number;
  retiredAddresses: number;
}

export type TunFamilyEgressAvailability = 'unknown' | 'available' | 'unavailable';

export interface GuiTunFamilyEgress {
  availability: TunFamilyEgressAvailability;
  interface?: string;
  reason?: string;
}

export interface GuiTunStatus extends GuiFeatureStatus {
  hostDns?: { state: 'inactive' | 'pending' | 'configured' | 'error'; server?: string | null; error?: string | null } | null;
  lifecyclePhase?: 'stopped' | 'starting' | 'running' | 'stopping' | string | null;
  name?: string;
  addr?: string;
  addresses: string[];
  mtu?: number;
  tag?: string;
  healthy: boolean;
  autoRoute: boolean;
  includeCidrs?: string[] | null;
  excludeCidrs?: string[] | null;
  dualStack: boolean;
  strictRoute: boolean;
  dnsHijack: boolean;
  fakeIpEnabled: boolean;
  dnsHijackedQueries: number;
  egressInterface?: string;
  egressInterfaceV4?: string;
  egressInterfaceV6?: string;
  ipv4Egress: GuiTunFamilyEgress;
  ipv6Egress: GuiTunFamilyEgress;
  networkGeneration: number;
  reconciledNetworkGeneration?: number | null;
  addressFamilyPolicy?: string;
  ipv6ToIpv4Fallbacks: number;
  lastError?: string;
  managedByConfig: boolean;
}

export interface GuiPolicySelectionResult {
  policyTag: string;
  targetTag: string;
  selected?: string;
  accepted: boolean;
  message?: string;
}

export interface GuiTargetProbeResult {
  targetTag: string;
  reachable: boolean;
  latencyMs?: number;
  server?: string;
  port?: number;
  message?: string;
}

export interface GuiConnectionNetworkInterface {
  name: string;
  index?: number;
}

export interface GuiConnectionEgressContext {
  generation?: number;
  addressFamily?: string;
  tunActive?: boolean;
  configuredInterface?: GuiConnectionNetworkInterface;
  unavailableReason?: string;
}

export interface GuiConnectionRouteLookup {
  status?: string;
  sourceAddress?: string;
  error?: string;
}

export interface GuiConnectionSocketBinding {
  mode?: string;
  reason?: string;
  interfaceBound?: boolean;
}

export interface GuiConnectionAddressFamilyFallback {
  from?: string;
  to?: string;
  reason?: string;
  triggerEgressGeneration?: number;
  unavailableReason?: string;
}

export interface GuiConnectionAttempt {
  remoteAddress: string;
  localAddress?: string;
  stage: string;
  outcome: string;
  interfaceBound: boolean;
  errorKind?: string;
  osError?: number;
  error?: string;
}

export interface GuiConnectionNetworkContext {
  localAddress?: string;
  remoteAddress?: string;
  resolvedCandidates: string[];
  connectionAttempts: GuiConnectionAttempt[];
  addressFamilyPolicy?: string;
  addressFamilyFallback?: GuiConnectionAddressFamilyFallback;
  selectedInterface?: GuiConnectionNetworkInterface;
  egress?: GuiConnectionEgressContext;
  routeLookup?: GuiConnectionRouteLookup;
  socketBinding?: GuiConnectionSocketBinding;
  connectStage?: string;
}

export interface GuiConnectionItem {
  flowId: string;
  /** Reported by the subscription baseline or the original journal event. */
  coreInstanceId?: string;
  revision?: number;
  state?: 'opening' | 'active' | 'completed' | string;
  network: string;
  source?: string;
  sourceIp?: string;
  sourcePort?: number;
  sourceMac?: string;
  processId?: number;
  processUid?: number;
  processName?: string;
  processPath?: string;
  destination: string;
  targetHost?: string;
  targetIp?: string;
  targetPort?: number;
  originalIp?: string;
  hostSource?: string;
  fakeIpReverseStatus?: string;
  sniffedHost?: string;
  inboundTag?: string;
  inboundProtocol?: string;
  outboundTag?: string;
  outboundProtocol?: string;
  remoteDestination?: string;
  networkContext?: GuiConnectionNetworkContext;
  policyTag?: string;
  routeMode?: string;
  routeAction?: string;
  matchedRuleIndex?: number;
  matchedRule?: string;
  selectionChain: string[];
  relayChain: string[];
  outcome?: string;
  closeReason?: string;
  failureStage?: string;
  failureCode?: string;
  failureMessage?: string;
  bytesUp: number;
  bytesDown: number;
  inboundRxBytes?: number;
  inboundTxBytes?: number;
  outboundRxBytes?: number;
  outboundTxBytes?: number;
  throughputUpBps?: number;
  throughputDownBps?: number;
  startedAtUnixMs?: number;
  lastActivityAtUnixMs?: number;
  endedAtUnixMs?: number;
  updatedAtUnixMs?: number;
  durationMs?: number;
}

export interface GuiConnectionList {
  items: GuiConnectionItem[];
  total?: number;
  limit: number;
}

export interface GuiConnectionCloseResult {
  flowId: string;
  closed: boolean;
  message?: string;
}

// ── Config plan-apply impact analysis ──

export interface ConfigImpactItem {
  /** Top-level config section (e.g. "outbounds", "listeners", "rules", "tun"). */
  section: string;
  /** Specific tags/identifiers within the section that changed. */
  tags: string[];
  /** Human-readable description of the change. */
  detail: string;
}

export interface ConfigPlanApplyResult {
  /** Whether the proposed config is syntactically and semantically valid. */
  valid: boolean;
  /** Sections that can be hot-reloaded without restarting the kernel. */
  hotReload: ConfigImpactItem[];
  /** Sections that require a kernel restart to take effect. */
  requiresRestart: ConfigImpactItem[];
  /** Non-blocking warnings about side effects. */
  warnings: string[];
  /** Validation errors (present when `valid` is false). */
  errors: string[];
}

export type ConfigApplyStrategy = 'hot_reload' | 'restart';

export interface ConfigRuntimeIdentityView { coreInstanceId: string; configRevision: string; }
export interface ConfigTransactionReceipt {
  transactionId: string; profileId: string; strategy: ConfigApplyStrategy; state: 'confirmed' | 'runtime_confirmed';
  effectiveDigest: string; startedAtUnixMs: number; completedAtUnixMs: number;
  runtimeIdentity: ConfigRuntimeIdentityView;
}
export interface ConfigWorkspaceDraftInput { binding: string; sourceJson: string; }
export interface ConfigWorkspaceApplyInput { planId: string; strategy: ConfigApplyStrategy; }
export interface ConfigWorkspaceRuntimeView {
  running?: boolean | null; identity?: ConfigRuntimeIdentityView | null; effectiveDigest: string;
  confirmed: boolean; reason: string;
}
export interface ConfigWorkspaceSnapshot {
  profileId: string; profileName: string; binding?: string | null; readOnlyReason?: string | null;
  sourceUpdatedAtUnixMs: string; sourceJson?: string | null; localEditsJson?: string | null;
  effectiveJson?: string | null; pendingApply: boolean; pendingOperation?: ConfigWorkspaceOperation | null;
  composition?: { sourceProfileId?: string; layers: ConfigCompositionLayer[] } | null;
  runtime: ConfigWorkspaceRuntimeView; lastTransaction?: ConfigTransactionReceipt | null;
}
export interface ConfigWorkspacePlan extends ConfigPlanApplyResult {
  planId: string; binding: string; sourceJson: string; effectiveJson: string; effectiveDigest: string;
  expiresAtUnixMs: string; runtimeValidated: boolean; applyUnavailableReason?: string | null;
}
export interface ConfigWorkspaceSaveResult { state: 'saved_pending_apply'; snapshot: ConfigWorkspaceSnapshot; }
export interface ConfigWorkspaceOperation {
  planId: string; state: 'prepared' | 'rejected' | 'submitted_unknown' | 'runtime_confirmed_pending_local' | 'confirmed';
  receipt?: ConfigTransactionReceipt | null; reason?: string | null;
}
export interface ConfigWorkspaceRecoveryReview {
  planId: string; reviewId: string | null; state: ConfigWorkspaceOperation['state'];
  canCompleteLocal: boolean; reason: string; receipt: ConfigTransactionReceipt | null;
  expiresAtUnixMs: string | null;
}

export interface ConfigCompositionLayer {
  source: string;
  changedPaths: string[];
}
