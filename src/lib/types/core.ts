// Mirror of Rust models::core, models::core_process, models::core_config, events::emitter

export type CoreProcessState = 'notStarted' | 'starting' | 'running' | 'exited' | 'failed';

export type CoreProcessExitReason = 'stopped' | 'exited' | 'crashed';

export interface RuntimeHostSnapshot {
  desiredRunning: boolean;
  operation: string | null;
  generation: number;
  lastError: string | null;
}

export interface CoreProcessStatus {
  /** Local owner diagnostics; this is separate from observed kernel health. */
  host?: RuntimeHostSnapshot;
  state: CoreProcessState;
  pid?: number;
  kernel: string;
  executablePath?: string;
  workingDir?: string;
  configPath?: string;
  endpointPath: string;
  startedAtUnixMs?: number;
  exitedAtUnixMs?: number;
  exitCode?: number;
  exitReason?: CoreProcessExitReason;
  lastError?: string;
}

export interface CoreProcessTransitionResult extends CoreProcessStatus {
  tunRestoreError?: AppError | null;
}

export interface CoreEndpoint {
  transport: string;   // "unix-socket" | "named-pipe"
  path: string;
}

export interface CoreIpcOptions {
  socket?: string;
  timeoutMs?: number;
}

export interface CoreCallResult {
  available: boolean;
  endpoint: CoreEndpoint;
  requestId?: unknown;
  responseId?: unknown;
  response?: unknown;
  error?: AppError;
}

export interface CoreEventSubscription {
  generation: number;
  eventName: string;
  statusEventName: string;
}

export interface CoreEventPayload {
  generation: number;
  event: unknown;
}

export type GuiEventType =
  | 'core.statusChanged'
  | 'core.warning'
  | 'core.configChanged'
  | 'connection.started'
  | 'connection.updated'
  | 'connection.closed'
  | 'connection.snapshot'
  | 'policy.selected'
  | 'policy.probeCompleted'
  | 'traffic.sampled'
  | 'traffic.scopesSampled'
  | 'traffic.hostInterfacesSampled'
  | 'traffic.reset'
  // v0.0.5+: TUN virtual network interface
  | 'tun.statusChanged'
  | 'tun.error'
  // v0.0.5+: Network stack (SystemStack / proxy)
  | 'stack.statusChanged'
  // v0.0.11+: IPC client connection lifecycle
  | 'core.ipcStatus'
  // Zero v2 runtime observations
  | 'endpoint.stateChanged'
  | 'endpoint.statsSampled'
  | 'dns.queryCompleted'
  | 'policy.passiveRelayHealthChanged'
  | 'deviceLoad.sampled'
  | 'packetRoute.closed'
  | 'core.unknownEvent';

export interface GuiEventEnvelope {
  eventType: GuiEventType;
  sourceEventType: string;
  eventId?: string;
  sequence?: number;
  sequenceExact?: string;
  coreInstanceId?: string;
  occurredAtUnixMs?: number;
  payload?: {
    kind: string;
    data?: unknown;
  };
}

export interface GuiEventPayload {
  generation: number;
  event: GuiEventEnvelope;
}

export type CoreEventStatusKind = 'subscribed' | 'reconnecting' | 'disconnected' | 'stopped' | 'offline' | 'error';

export interface CoreEventStatus {
  generation: number;
  status: CoreEventStatusKind;
  error?: AppError;
  response?: unknown;
}

export interface CoreConfigSnapshot {
  kernel: string;
  autoConnect: boolean;
  autoStart: boolean;
  executablePath?: string;
  executableExists: boolean;
  configPath?: string;
  configExists?: boolean;
  workingDir?: string;
  workingDirExists?: boolean;
  socket?: string;
  endpoint: CoreEndpoint;
  launchArgs: string[];
  warnings: string[];
}

export interface CoreKernelInfo {
  kernel: string;
  executablePath?: string;
  executableExists: boolean;
  fileName?: string;
  sizeBytes?: number;
  modifiedAtUnixMs?: number;
  recommendedInstallDir?: string;
  hasActiveConfig: boolean;
  warnings: string[];
}

export interface CoreConfigExportResult {
  proxyConfigId: string;
  path: string;
  appConfig: CoreConfigSnapshot;
}

// v0.0.5+: TUN virtual network interface status
export interface TunStatusEvent {
  state: 'started' | 'stopped' | 'error';
  interfaceName?: string;
  address?: string;
  message?: string;
}

// v0.0.5+: Network stack status (SystemStack / proxy)
export interface StackStatusEvent {
  state: 'started' | 'stopped' | 'degraded';
  mode?: string;
  message?: string;
}

// v0.0.11+: IPC client connection lifecycle
export interface IpcStatusEvent {
  /** Number of active IPC connections after this event. */
  active: number;
  /** Named pipe path (Windows) or peer address (Unix). */
  pipe?: string;
  /** Error details on abnormal disconnection. */
  error?: string;
}

export interface AppError {
  code: string;
  message: string;
  details?: unknown;
}
