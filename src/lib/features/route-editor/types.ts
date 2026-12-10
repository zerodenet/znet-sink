import type {
  BuiltinRuleSet,
  ProxyRuleSet,
  RouteEditorSnapshot,
  SaveRoutesInput,
  SaveRoutesOutcome,
  SaveUserRoutesInput,
  SaveUserRoutesOutcome,
  TargetConflict,
  TargetDirections,
  UserRouteRuleStatus,
  UserRouteRulesSnapshot,
  UserRuleSet,
} from '$lib/types/domain';

export type RouteEditorScope = 'profile' | 'user';

export interface RouteRow {
  id: string;
  enabled: boolean;
  ruleJson: string;
}

export interface RouteTarget {
  kind: 'direct' | 'reject' | 'route';
  tag: string | null;
  label: string;
  targetType: 'builtin' | 'endpoint' | 'group' | 'outbound' | 'inbound' | string;
  source: 'builtin' | 'local_endpoint' | 'proxy_config' | string;
  protocol: string | null;
  enabled: boolean;
  directions: TargetDirections;
  outboundUsable: boolean;
  inboundUsable: boolean;
  availability: 'available' | 'disabled' | 'inbound_only' | 'conflict' | string;
  reason: string | null;
}

export interface RouteSnapshotView {
  scope: RouteEditorScope;
  configId: string;
  configName: string;
  activeConfigName: string | null;
  revision: number;
  userRevision: string | null;
  readOnlyReason: string | null;
  rows: RouteRow[];
  statuses: Record<string, UserRouteRuleStatus>;
  finalAction: Record<string, unknown>;
  targets: RouteTarget[];
  targetConflicts: TargetConflict[];
  availableRuleSets: string[];
  ruleSets: ProxyRuleSet[];
  userRuleSets: UserRuleSet[];
  builtinRuleSets: BuiltinRuleSet[];
}

export interface RoutePorts {
  snapshot(configId: string): Promise<RouteEditorSnapshot>;
  save(input: SaveRoutesInput, origin?: object): Promise<SaveRoutesOutcome>;
  snapshotUser?(): Promise<UserRouteRulesSnapshot>;
  saveUser?(input: SaveUserRoutesInput, origin?: object): Promise<SaveUserRoutesOutcome>;
}

export interface RouteView {
  phase: 'idle' | 'loading' | 'editing' | 'saving' | 'saved' | 'error';
  snapshot: RouteSnapshotView | null;
  rows: RouteRow[];
  originalRows: RouteRow[];
  finalAction: Record<string, unknown>;
  originalFinalAction: Record<string, unknown>;
  dirty: boolean;
  conflict: boolean;
  message: string | null;
}
