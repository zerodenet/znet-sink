import type {
  BuiltinRuleSet,
  ProxyRuleSet,
  RouteEditorSnapshot,
  SaveRoutesInput,
  SaveRoutesOutcome,
  TargetConflict,
  TargetDirections,
} from '$lib/types/domain';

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
  builtinRuleSets: BuiltinRuleSet[];
}

export interface RoutePorts {
  snapshot(configId: string): Promise<RouteEditorSnapshot>;
  save(input: SaveRoutesInput, origin?: object): Promise<SaveRoutesOutcome>;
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
