import type { RoutePorts } from '../../src/lib/features/route-editor/types';
import type { RouteEditorSnapshot, RouteRuleRow, SaveRoutesInput, SaveRoutesOutcome } from '../../src/lib/types/domain';

export const originalRule = {
  condition: {
    type: 'and',
    items: [
      { type: 'domain', values: ['example.com'] },
      { type: 'inbound', values: ['mixed'] },
    ],
  },
  action: { type: 'route', outbound: 'proxy' },
  mode: 'packet',
};

let revision = 1;
let currentRows: RouteRuleRow[] = [{ id: 'rule-1', enabled: true, rule: structuredClone(originalRule) }];
const control = {
  calls: [] as { kind: string; input: unknown }[],
  readonly: false,
};

export const routeEditorPorts: RoutePorts = {
  snapshot: async (configId: string): Promise<RouteEditorSnapshot> => {
    control.calls.push({ kind: 'snapshot', input: { configId } });
    return {
      configId,
      configName: '测试代理配置',
      revision,
      readOnlyReason: control.readonly ? '密封托管配置不可编辑' : null,
      rules: structuredClone(currentRows),
      finalAction: { type: 'route', outbound: 'proxy' },
      targets: [
        { kind: 'direct', tag: 'direct', label: '直连' },
        { kind: 'reject', tag: 'reject', label: '拒绝' },
        { kind: 'route', tag: 'proxy', label: 'proxy' },
      ],
      ruleSets: [],
      builtinRuleSets: [],
    };
  },
  save: async (input: SaveRoutesInput): Promise<SaveRoutesOutcome> => {
    control.calls.push({ kind: 'save', input: structuredClone(input) });
    if (input.expectedRevision !== revision) {
      throw { code: 'route_editor_conflict', message: 'revision conflict' };
    }
    currentRows = structuredClone(input.rules);
    revision += 1;
    return {
      configId: input.configId,
      revision,
      applied: true,
      applyOutcome: null,
    };
  },
};

Object.assign(window, { routeEditorFixture: control });
