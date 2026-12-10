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
  UserRoutePlacement,
  UserRouteRuleStatus,
  UserRouteRulesSnapshot,
  UserRuleSet,
} from '$lib/types/domain';

export type RouteRuleLayer = 'user_before' | 'profile' | 'user_after';

export interface RouteRow {
  id: string;
  enabled: boolean;
  ruleJson: string;
}

export interface UserRouteRow extends RouteRow {
  placement: UserRoutePlacement;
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
  configId: string;
  configName: string;
  revision: number;
  readOnlyReason: string | null;
  rows: RouteRow[];
  finalAction: Record<string, unknown>;
  targets: RouteTarget[];
  targetConflicts: TargetConflict[];
  availableRuleSets: string[];
  ruleSets: ProxyRuleSet[];
  userRuleSets: UserRuleSet[];
  builtinRuleSets: BuiltinRuleSet[];
}

export interface UserRouteSnapshotView {
  revision: string;
  activeConfigId: string | null;
  activeConfigName: string | null;
  rows: UserRouteRow[];
  statuses: Record<string, UserRouteRuleStatus>;
  targets: RouteTarget[];
  targetConflicts: TargetConflict[];
  availableRuleSets: string[];
  userRuleSets: UserRuleSet[];
  configRuleSets: ProxyRuleSet[];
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
  userSnapshot: UserRouteSnapshotView | null;
  rows: RouteRow[];
  originalRows: RouteRow[];
  userRows: UserRouteRow[];
  originalUserRows: UserRouteRow[];
  finalAction: Record<string, unknown>;
  originalFinalAction: Record<string, unknown>;
  profileDirty: boolean;
  userDirty: boolean;
  dirty: boolean;
  conflict: boolean;
  message: string | null;
}
