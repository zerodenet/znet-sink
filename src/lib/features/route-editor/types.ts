import type { BuiltinRuleSet, ProxyRuleSet, RouteEditorSnapshot, SaveRoutesInput, SaveRoutesOutcome } from '$lib/types/domain';

export interface RouteRow {
  id: string;
  enabled: boolean;
  ruleJson: string;
}

export interface RouteTarget {
  kind: 'direct' | 'reject' | 'route';
  tag: string | null;
  label: string;
}

export interface RouteSnapshotView {
  configId: string;
  configName: string;
  revision: number;
  readOnlyReason: string | null;
  rows: RouteRow[];
  finalAction: Record<string, unknown>;
  targets: RouteTarget[];
  availableRuleSets: string[];
  ruleSets: ProxyRuleSet[];
  builtinRuleSets: BuiltinRuleSet[];
}

export interface RoutePorts {
  snapshot(configId: string): Promise<RouteEditorSnapshot>;
  save(input: SaveRoutesInput): Promise<SaveRoutesOutcome>;
}

export interface RouteView {
  phase: 'idle' | 'loading' | 'editing' | 'saving' | 'saved' | 'error';
  snapshot: RouteSnapshotView | null;
  rows: RouteRow[];
  originalRows: RouteRow[];
  dirty: boolean;
  conflict: boolean;
  message: string | null;
}
