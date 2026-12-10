import type {
  RouteEditorSnapshot,
  RouteRuleRow,
  UserRouteRuleStatus,
  UserRouteRulesSnapshot,
} from '$lib/types/domain';
import type { RoutePorts, RouteRow, RouteSnapshotView, RouteTarget, RouteView } from './types';

const initial = (): RouteView => ({
  phase: 'idle',
  snapshot: null,
  rows: [],
  originalRows: [],
  finalAction: { type: 'direct' },
  originalFinalAction: { type: 'direct' },
  dirty: false,
  conflict: false,
  message: null,
});

const clone = (rows: RouteRow[]) => rows.map((row) => ({ ...row }));
const cloneAction = (action: Record<string, unknown>) => JSON.parse(JSON.stringify(action)) as Record<string, unknown>;

export const equalRows = (a: RouteRow[], b: RouteRow[]) =>
  a.length === b.length &&
  a.every((r, i) => r.id === b[i].id && r.enabled === b[i].enabled && r.ruleJson === b[i].ruleJson);

function normalizeRouteTarget(target: RouteEditorSnapshot['targets'][number]): RouteTarget {
  const isDirect = target.kind === 'direct' || (target.kind === 'builtin' && target.tag === 'direct');
  const isReject =
    target.kind === 'reject' ||
    (target.kind === 'builtin' && (target.tag === 'reject' || target.tag === 'block'));
  const kind: RouteTarget['kind'] = isDirect ? 'direct' : isReject ? 'reject' : 'route';
  const targetType = target.targetType ?? (isDirect || isReject ? 'builtin' : target.kind === 'route' ? 'outbound' : target.kind);
  const source = target.source ?? (isDirect || isReject ? 'builtin' : 'proxy_config');
  const enabled = target.enabled ?? true;
  const directions = target.directions ?? { inbound: false, outbound: true };
  const availability = target.availability ?? (enabled ? (directions.outbound ? 'available' : 'inbound_only') : 'disabled');
  const outboundUsable = target.outboundUsable ?? (availability === 'available' && enabled && directions.outbound);
  const inboundUsable = target.inboundUsable ?? (availability !== 'conflict' && enabled && directions.inbound);

  return {
    kind,
    tag: kind === 'route' ? target.tag : null,
    label: target.label,
    targetType,
    source,
    protocol: target.protocol ?? null,
    enabled,
    directions,
    outboundUsable,
    inboundUsable,
    availability,
    reason: target.reason ?? null,
  };
}

function toSnapshotView(raw: RouteEditorSnapshot): RouteSnapshotView {
  const rows: RouteRow[] = (raw.rules ?? []).map((row) => ({
    id: row.id,
    enabled: row.enabled,
    ruleJson: JSON.stringify(row.rule, null, 2),
  }));
  const targets: RouteTarget[] = (raw.targets ?? []).map(normalizeRouteTarget);
  const availableRuleSets = Array.from(
    new Set([
      ...(raw.userRuleSets ?? []).map((rs) => rs.tag),
      ...(raw.ruleSets ?? []).map((rs) => rs.tag),
      ...(raw.builtinRuleSets ?? []).map((rs) => rs.tag),
    ]),
  );
  return {
    scope: 'profile',
    configId: raw.configId,
    configName: raw.configName,
    activeConfigName: raw.configName,
    revision: raw.revision,
    userRevision: null,
    readOnlyReason: raw.readOnlyReason ?? null,
    rows,
    statuses: {},
    finalAction: raw.finalAction ?? { type: 'direct' },
    targets,
    targetConflicts: raw.targetConflicts ?? [],
    availableRuleSets,
    ruleSets: raw.ruleSets ?? [],
    userRuleSets: raw.userRuleSets ?? [],
    builtinRuleSets: raw.builtinRuleSets ?? [],
  };
}

function toUserSnapshotView(raw: UserRouteRulesSnapshot): RouteSnapshotView {
  const rows: RouteRow[] = (raw.rules ?? []).map((row) => ({
    id: row.id,
    enabled: row.enabled,
    ruleJson: JSON.stringify(row.rule, null, 2),
  }));
  const statuses: Record<string, UserRouteRuleStatus> = {};
  for (const st of raw.statuses ?? []) {
    statuses[st.id] = st;
  }
  const targets: RouteTarget[] = (raw.targets ?? []).map(normalizeRouteTarget);
  const availableRuleSets = Array.from(
    new Set([
      ...(raw.userRuleSets ?? []).map((rs) => rs.tag),
      ...(raw.builtinRuleSets ?? []).map((rs) => rs.tag),
      ...(raw.configRuleSets ?? []).map((rs) => rs.tag),
    ]),
  );
  return {
    scope: 'user',
    configId: '__user__',
    configName: '客户端规则',
    activeConfigName: raw.activeConfigName ?? null,
    revision: 0,
    userRevision: raw.revision,
    readOnlyReason: null,
    rows,
    statuses,
    finalAction: { type: 'direct' },
    targets,
    targetConflicts: raw.targetConflicts ?? [],
    availableRuleSets,
    ruleSets: raw.configRuleSets ?? [],
    userRuleSets: raw.userRuleSets ?? [],
    builtinRuleSets: raw.builtinRuleSets ?? [],
  };
}

export function failure(error: unknown): string {
  const code = (error as { code?: string })?.code;
  const message = (error as { message?: string })?.message;
  if (code === 'route_editor_conflict' || code === 'conflict') {
    return '代理配置已被其他操作更新；当前草稿保留，请刷新后重新编辑。';
  }
  if (code === 'route_editor_read_only') {
    return '当前配置为只读，无法修改路由规则。';
  }
  if (message && typeof message === 'string') return message;
  return '路由规则读取或保存失败，请检查规则 JSON 后重试。';
}

/** Direct route editor backed directly by `ProxyConfig.content.route` (no overlay layer). */
export class RouteEditor {
  view = initial();
  private epoch = 0;
  private sequence = 0;
  private listeners = new Set<(view: RouteView) => void>();
  private ports: RoutePorts;

  constructor(ports: RoutePorts) {
    this.ports = ports;
  }

  subscribe(listener: (view: RouteView) => void) {
    this.listeners.add(listener);
    listener(this.view);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private emit() {
    this.view = { ...this.view };
    for (const listener of this.listeners) listener(this.view);
  }

  get busy() {
    return this.view.phase === 'loading' || this.view.phase === 'saving';
  }

  get writable() {
    return (
      !!this.view.snapshot &&
      !this.view.snapshot.readOnlyReason &&
      !this.view.conflict &&
      !this.busy
    );
  }

  async load(configId: string): Promise<boolean> {
    if (this.busy) return false;
    const epoch = ++this.epoch;
    this.view.phase = 'loading';
    this.view.message = null;
    this.emit();
    try {
      const raw = await this.ports.snapshot(configId);
      if (epoch !== this.epoch) return false;
      const snapshot = toSnapshotView(raw);
      this.view = {
        ...initial(),
        phase: 'editing',
        snapshot,
        rows: clone(snapshot.rows),
        originalRows: clone(snapshot.rows),
        finalAction: cloneAction(snapshot.finalAction),
        originalFinalAction: cloneAction(snapshot.finalAction),
      };
      this.emit();
      return true;
    } catch (error) {
      if (epoch !== this.epoch) return false;
      this.view.phase = 'error';
      this.view.message = failure(error);
      this.emit();
      return false;
    }
  }

  async loadUserRules(): Promise<boolean> {
    if (this.busy || !this.ports.snapshotUser) return false;
    const epoch = ++this.epoch;
    this.view.phase = 'loading';
    this.view.message = null;
    this.emit();
    try {
      const raw = await this.ports.snapshotUser();
      if (epoch !== this.epoch) return false;
      const snapshot = toUserSnapshotView(raw);
      this.view = {
        ...initial(),
        phase: 'editing',
        snapshot,
        rows: clone(snapshot.rows),
        originalRows: clone(snapshot.rows),
        finalAction: cloneAction(snapshot.finalAction),
        originalFinalAction: cloneAction(snapshot.finalAction),
      };
      this.emit();
      return true;
    } catch (error) {
      if (epoch !== this.epoch) return false;
      this.view.phase = 'error';
      this.view.message = failure(error);
      this.emit();
      return false;
    }
  }

  sourceChanged() {
    ++this.epoch;
    this.view.conflict = true;
    this.view.phase = 'editing';
    this.view.message = '活动配置已切换或更新；当前草稿保留，刷新可载入最新路由规则。';
    this.emit();
  }

  private changed() {
    this.view.phase = 'editing';
    this.view.dirty =
      !equalRows(this.view.rows, this.view.originalRows) ||
      JSON.stringify(this.view.finalAction) !== JSON.stringify(this.view.originalFinalAction);
    this.view.message = null;
    this.emit();
  }

  setFinalAction(action: Record<string, unknown>) {
    if (!this.writable) return;
    this.view.finalAction = cloneAction(action);
    this.changed();
  }

  update(id: string, ruleJson: string) {
    if (!this.writable) return;
    this.view.rows = this.view.rows.map((r) => (r.id === id ? { ...r, ruleJson } : r));
    this.changed();
  }

  add(
    ruleJson = '{\n  "condition": { "type": "domain", "values": ["example.com"] },\n  "action": { "type": "direct" }\n}',
    insertAt?: number,
  ) {
    if (!this.writable || this.view.rows.length >= 1000) return null;
    let id: string;
    do {
      id = `new-${++this.sequence}`;
    } while (this.view.rows.some((r) => r.id === id));
    const entry: RouteRow = { id, enabled: true, ruleJson };
    if (typeof insertAt === 'number' && Number.isInteger(insertAt)) {
      const index = Math.max(0, Math.min(insertAt, this.view.rows.length));
      const next = [...this.view.rows];
      next.splice(index, 0, entry);
      this.view.rows = next;
    } else {
      this.view.rows = [...this.view.rows, entry];
    }
    this.changed();
    return id;
  }

  remove(id: string) {
    if (!this.writable) return;
    this.view.rows = this.view.rows.filter((r) => r.id !== id);
    this.changed();
  }

  toggle(id: string) {
    if (!this.writable) return;
    this.view.rows = this.view.rows.map((r) => (r.id === id ? { ...r, enabled: !r.enabled } : r));
    this.changed();
  }

  move(id: string, offset: -1 | 1) {
    if (!this.writable) return;
    const next = clone(this.view.rows);
    const index = next.findIndex((r) => r.id === id);
    const target = index + offset;
    if (index < 0 || target < 0 || target >= next.length) return;
    [next[index], next[target]] = [next[target], next[index]];
    this.view.rows = next;
    this.changed();
  }

  resetDraft() {
    if (this.busy) return;
    this.view.rows = clone(this.view.originalRows);
    this.view.finalAction = cloneAction(this.view.originalFinalAction);
    this.view.dirty = false;
    this.view.phase = 'editing';
    this.view.message = null;
    this.emit();
  }

  async save(): Promise<boolean> {
    const snapshot = this.view.snapshot;
    if (!this.writable || !snapshot) return false;

    const parsedRules: RouteRuleRow[] = [];
    const referencedRuleSetTags = new Set<string>();
    for (let i = 0; i < this.view.rows.length; i++) {
      const row = this.view.rows[i];
      try {
        const parsed = JSON.parse(row.ruleJson);
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          throw new Error('规则必须是 JSON 对象');
        }
        const cond = (parsed as Record<string, unknown>).condition as Record<string, unknown> | undefined;
        if (cond?.type === 'rule_set' && typeof cond.tag === 'string' && cond.tag.trim()) {
          referencedRuleSetTags.add(cond.tag.trim());
        }
        parsedRules.push({
          id: row.id,
          enabled: row.enabled,
          rule: parsed as Record<string, unknown>,
        });
      } catch (error) {
        this.view.message = `规则 #${i + 1} JSON 无效：${failure(error)}`;
        this.emit();
        return false;
      }
    }

    const epoch = this.epoch;
    this.view.phase = 'saving';
    this.view.message = null;
    this.emit();
    try {
      if (snapshot.scope === 'user') {
        if (!this.ports.saveUser || !this.ports.snapshotUser) {
          throw new Error('客户端路由规则保存端口不可用');
        }
        const outcome = await this.ports.saveUser(
          {
            expectedRevision: snapshot.userRevision ?? '',
            rules: parsedRules,
          },
          this,
        );
        if (epoch !== this.epoch) return false;
        const fresh = toUserSnapshotView(await this.ports.snapshotUser());
        if (epoch !== this.epoch) return false;
        this.view = {
          ...initial(),
          phase: 'saved',
          snapshot: fresh,
          rows: clone(fresh.rows),
          originalRows: clone(fresh.rows),
          finalAction: cloneAction(fresh.finalAction),
          originalFinalAction: cloneAction(fresh.finalAction),
          message: outcome.applied
            ? '客户端规则已保存并应用到运行内核（跨配置保留）。'
            : '客户端规则已保存（跨配置保留）。',
        };
        this.emit();
        return true;
      }

      // Automatically attach referenced built-in rule sets not yet declared on this config.
      const existingTags = new Set([
        ...snapshot.ruleSets.map((rs) => rs.tag),
        ...snapshot.userRuleSets.map((rs) => rs.tag),
      ]);
      const attachBuiltinRuleSetIds = snapshot.builtinRuleSets
        .filter((b) => referencedRuleSetTags.has(b.tag) && !existingTags.has(b.tag))
        .map((b) => b.id);

      const outcome = await this.ports.save({
        configId: snapshot.configId,
        expectedRevision: snapshot.revision,
        rules: parsedRules,
        finalAction: cloneAction(this.view.finalAction),
        attachBuiltinRuleSetIds,
      }, this);
      if (epoch !== this.epoch) return false;
      const fresh = toSnapshotView(await this.ports.snapshot(snapshot.configId));
      if (epoch !== this.epoch) return false;
      this.view = {
        ...initial(),
        phase: 'saved',
        snapshot: fresh,
        rows: clone(fresh.rows),
        originalRows: clone(fresh.rows),
        finalAction: cloneAction(fresh.finalAction),
        originalFinalAction: cloneAction(fresh.finalAction),
        message: outcome.applied
          ? '路由规则已直接保存到代理配置并应用到运行内核。'
          : '路由规则已直接保存到代理配置。',
      };
      this.emit();
      return true;
    } catch (error) {
      if (epoch !== this.epoch) return false;
      this.view.phase = 'editing';
      this.view.message = failure(error);
      this.emit();
      return false;
    }
  }
}
