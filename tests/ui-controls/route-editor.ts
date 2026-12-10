import { proxyConfigSignal } from '../../src/lib/services/proxy-config-signal.svelte';
import type { RoutePorts } from '../../src/lib/features/route-editor/types';
import type {
  RouteEditorSnapshot,
  RouteRuleRow,
  SaveRoutesInput,
  SaveRoutesOutcome,
  SaveUserRoutesInput,
  SaveUserRoutesOutcome,
  UserRouteRulesSnapshot,
} from '../../src/lib/types/domain';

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

export const simpleRule = {
  condition: { type: 'ip', values: ['192.168.0.0/16'] },
  action: { type: 'direct' },
};

let revision = 1;
let userRevision = 1;
let currentRows: RouteRuleRow[] = [
  { id: 'rule-1', enabled: true, rule: structuredClone(originalRule) },
  { id: 'rule-2', enabled: true, rule: structuredClone(simpleRule) },
];
let currentUserRows: RouteRuleRow[] = [
  {
    id: 'user-rule-1',
    enabled: true,
    rule: {
      condition: { type: 'domain', values: ['starmerx.com'] },
      action: { type: 'route', outbound: 'Starters' },
    },
  },
];
const control = {
  calls: [] as { kind: string; input: unknown }[],
  readonly: false,
  externalChange() { proxyConfigSignal.markChanged(true); },
  get readOnly() {
    return this.readonly;
  },
  set readOnly(value: boolean) {
    this.readonly = value;
  },
};

export const routeEditorPorts: RoutePorts = {
  snapshot: async (configId: string): Promise<RouteEditorSnapshot> => {
    control.calls.push({ kind: 'snapshot', input: { configId } });
    return {
      configId,
      configName: '测试代理配置',
      revision,
      readOnlyReason: control.readonly ? '此来源由插件托管或含未授权规则依赖，不可编辑。' : null,
      rules: structuredClone(currentRows),
      finalAction: { type: 'route', outbound: 'proxy' },
      targets: [
        { kind: 'direct', tag: 'direct', label: '直连 (direct)', targetType: 'builtin', source: 'builtin', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'reject', tag: 'reject', label: '拒绝 (reject)', targetType: 'builtin', source: 'builtin', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'route', tag: 'Starters', label: '端点 · Starters（本地）', targetType: 'endpoint', source: 'local_endpoint', protocol: 'wireguard', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'route', tag: 'Listen-only', label: '端点 · Listen-only（本地 · 仅入站）', targetType: 'endpoint', source: 'local_endpoint', protocol: 'wireguard', enabled: true, directions: { inbound: true, outbound: false }, outboundUsable: false, inboundUsable: true, availability: 'inbound_only', reason: '仅入站端点不可作为路由出口目标' },
        { kind: 'route', tag: 'Cfg-disabled', label: '端点 · Cfg-disabled（配置 · 已停用）', targetType: 'endpoint', source: 'proxy_config', protocol: 'wireguard', enabled: false, directions: { inbound: false, outbound: true }, outboundUsable: false, inboundUsable: false, availability: 'disabled', reason: '端点已停用；已有引用会保留并标注' },
        { kind: 'route', tag: 'proxy', label: '策略组 · proxy', targetType: 'group', source: 'proxy_config', protocol: 'selector', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
      ],
      targetConflicts: [],
      ruleSets: [],
      builtinRuleSets: [],
    };
  },
  save: async (input: SaveRoutesInput, origin?: object): Promise<SaveRoutesOutcome> => {
    control.calls.push({ kind: 'save', input: structuredClone(input) });
    if (input.expectedRevision !== revision) {
      throw { code: 'route_editor_conflict', message: 'revision conflict' };
    }
    currentRows = structuredClone(input.rules);
    revision += 1;
    proxyConfigSignal.markChanged(true, origin);
    return {
      configId: input.configId,
      revision,
      applied: true,
      applyOutcome: null,
    };
  },
  snapshotUser: async (): Promise<UserRouteRulesSnapshot> => {
    control.calls.push({ kind: 'snapshotUser', input: {} });
    return {
      revision: String(userRevision),
      activeConfigId: 'main',
      activeConfigName: '测试代理配置',
      rules: structuredClone(currentUserRows),
      statuses: currentUserRows.map((row) => ({
        id: row.id,
        active: row.enabled,
        inactiveReason: row.enabled ? null : '规则已停用',
      })),
      targets: [
        { kind: 'direct', tag: 'direct', label: '直连 (direct)', targetType: 'builtin', source: 'builtin', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'reject', tag: 'reject', label: '拒绝 (reject)', targetType: 'builtin', source: 'builtin', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'route', tag: 'Starters', label: '端点 · Starters（本地）', targetType: 'endpoint', source: 'local_endpoint', protocol: 'wireguard', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
        { kind: 'route', tag: 'proxy', label: '策略组 · proxy', targetType: 'group', source: 'proxy_config', protocol: 'selector', enabled: true, directions: { inbound: false, outbound: true }, outboundUsable: true, inboundUsable: false, availability: 'available', reason: null },
      ],
      targetConflicts: [],
      userRuleSets: [],
      configRuleSets: [],
      builtinRuleSets: [],
    };
  },
  saveUser: async (input: SaveUserRoutesInput, origin?: object): Promise<SaveUserRoutesOutcome> => {
    control.calls.push({ kind: 'saveUser', input: structuredClone(input) });
    if (input.expectedRevision && input.expectedRevision !== String(userRevision)) {
      throw { code: 'conflict', message: 'revision conflict' };
    }
    currentUserRows = structuredClone(input.rules);
    userRevision += 1;
    proxyConfigSignal.markChanged(true, origin);
    return {
      revision: String(userRevision),
      applied: true,
      applyOutcome: null,
    };
  },
};

Object.assign(window, { routeEditorFixture: control });
