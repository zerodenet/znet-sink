import type {
  RouteEditorSnapshot,
  RouteRuleRow,
  UserRoutePlacement,
  UserRouteRuleStatus,
  UserRouteRulesSnapshot,
} from '$lib/types/domain';
import type {
  RoutePorts,
  RouteRow,
  RouteSnapshotView,
  RouteTarget,
  RouteView,
  UserRouteRow,
  UserRouteSnapshotView,
} from './types';

const initial = (): RouteView => ({
  phase: 'idle',
  snapshot: null,
  userSnapshot: null,
  rows: [],
  originalRows: [],
  userRows: [],
  originalUserRows: [],
  finalAction: { type: 'direct' },
  originalFinalAction: { type: 'direct' },
  profileDirty: false,
  userDirty: false,
  dirty: false,
  conflict: false,
  message: null,
});

const clone = (rows: RouteRow[]) => rows.map((row) => ({ ...row }));
const cloneUserRows = (rows: UserRouteRow[]) => rows.map((row) => ({ ...row }));
const cloneAction = (action: Record<string, unknown>) =>
  JSON.parse(JSON.stringify(action)) as Record<string, unknown>;

export const equalRows = (a: RouteRow[], b: RouteRow[]) =>
  a.length === b.length &&
  a.every((r, i) => r.id === b[i].id && r.enabled === b[i].enabled && r.ruleJson === b[i].ruleJson);

export const equalUserRows = (a: UserRouteRow[], b: UserRouteRow[]) =>
  a.length === b.length &&
  a.every(
    (r, i) =>
      r.id === b[i].id &&
      r.enabled === b[i].enabled &&
      r.placement === b[i].placement &&
      r.ruleJson === b[i].ruleJson,
  );

function normalizePlacement(value?: UserRoutePlacement | string | null): UserRoutePlacement {
  return value === 'after_profile' ? 'after_profile' : 'before_profile';
}

function normalizeRouteTarget(target: RouteEditorSnapshot['targets'][number]): RouteTarget {
  const isDirect = target.kind === 'direct' || (target.kind === 'builtin' && target.tag === 'direct');
  const isReject =
    target.kind === 'reject' ||
    (target.kind === 'builtin' && (target.tag === 'reject' || target.tag === 'block'));
  const kind: RouteTarget['kind'] = isDirect ? 'direct' : isReject ? 'reject' : 'route';
  const targetType =
    target.targetType ??
    (isDirect || isReject ? 'builtin' : target.kind === 'route' ? 'outbound' : target.kind);
  const source = target.source ?? (isDirect || isReject ? 'builtin' : 'proxy_config');
  const enabled = target.enabled ?? true;
  const directions = target.directions ?? { inbound: false, outbound: true };
  const availability =
    target.availability ?? (enabled ? (directions.outbound ? 'available' : 'inbound_only') : 'disabled');
  const outboundUsable =
    target.outboundUsable ?? (availability === 'available' && enabled && directions.outbound);
  const inboundUsable =
    target.inboundUsable ?? (availability !== 'conflict' && enabled && directions.inbound);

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
    configId: raw.configId,
    configName: raw.configName,
    revision: raw.revision,
    readOnlyReason: raw.readOnlyReason ?? null,
    rows,
    finalAction: raw.finalAction ?? { type: 'direct' },
    targets,
    targetConflicts: raw.targetConflicts ?? [],
    availableRuleSets,
    ruleSets: raw.ruleSets ?? [],
    userRuleSets: raw.userRuleSets ?? [],
    builtinRuleSets: raw.builtinRuleSets ?? [],
  };
}

function toUserSnapshotView(raw: UserRouteRulesSnapshot): UserRouteSnapshotView {
  const rows: UserRouteRow[] = (raw.rules ?? []).map((row) => ({
    id: row.id,
    enabled: row.enabled,
    ruleJson: JSON.stringify(row.rule, null, 2),
    placement: normalizePlacement(row.placement),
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
    revision: raw.revision,
    activeConfigId: raw.activeConfigId ?? null,
    activeConfigName: raw.activeConfigName ?? null,
    rows,
    statuses,
    targets,
    targetConflicts: raw.targetConflicts ?? [],
    availableRuleSets,
    userRuleSets: raw.userRuleSets ?? [],
    configRuleSets: raw.configRuleSets ?? [],
    builtinRuleSets: raw.builtinRuleSets ?? [],
  };
}

export function failure(error: unknown): string {
  const code = (error as { code?: string })?.code;
  const message = (error as { message?: string })?.message;
  if (code === 'route_editor_conflict' || code === 'conflict') {
    return '代理配置或客户端规则已被其他操作更新；当前草稿保留，请刷新后重新编辑。';
  }
  if (code === 'route_editor_read_only') {
    return '当前配置为只读，无法修改路由规则。';
  }
  if (message && typeof message === 'string') return message;
  return '路由规则读取或保存失败，请检查规则 JSON 后重试。';
}

/**
 * Unified layered route editor managing both:
 * - Client-owned rules (`AppConfig.user_route_rules`, before/after profile tiers)
 * - Active proxy configuration rules (`ProxyConfig.content.route`)
 *
 * Writes stay strictly separated by owner without any `profileEdits` overlay.
 */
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

  get userWritable() {
    return !!this.view.userSnapshot && !this.view.conflict && !this.busy;
  }

  async load(configId: string, includeUserRules = true): Promise<boolean> {
    if (this.busy) return false;
    const epoch = ++this.epoch;
    this.view.phase = 'loading';
    this.view.message = null;
    this.emit();
    try {
      const [rawProfile, rawUser] = await Promise.all([
        this.ports.snapshot(configId),
        includeUserRules && this.ports.snapshotUser
          ? this.ports.snapshotUser().catch(() => null)
          : Promise.resolve(null),
      ]);
      if (epoch !== this.epoch) return false;
      const snapshot = toSnapshotView(rawProfile);
      const userSnapshot = rawUser ? toUserSnapshotView(rawUser) : null;
      this.view = {
        ...initial(),
        phase: 'editing',
        snapshot,
        userSnapshot,
        rows: clone(snapshot.rows),
        originalRows: clone(snapshot.rows),
        userRows: userSnapshot ? cloneUserRows(userSnapshot.rows) : [],
        originalUserRows: userSnapshot ? cloneUserRows(userSnapshot.rows) : [],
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

  async loadUserOnly(): Promise<boolean> {
    if (this.busy || !this.ports.snapshotUser) return false;
    const epoch = ++this.epoch;
    this.view.phase = 'loading';
    this.view.message = null;
    this.emit();
    try {
      const rawUser = await this.ports.snapshotUser();
      if (epoch !== this.epoch) return false;
      const userSnapshot = toUserSnapshotView(rawUser);
      this.view = {
        ...initial(),
        phase: 'editing',
        snapshot: null,
        userSnapshot,
        userRows: cloneUserRows(userSnapshot.rows),
        originalUserRows: cloneUserRows(userSnapshot.rows),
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
    this.view.profileDirty =
      !equalRows(this.view.rows, this.view.originalRows) ||
      JSON.stringify(this.view.finalAction) !== JSON.stringify(this.view.originalFinalAction);
    this.view.userDirty = !equalUserRows(this.view.userRows, this.view.originalUserRows);
    this.view.dirty = this.view.profileDirty || this.view.userDirty;
    this.view.message = null;
    this.emit();
  }

  // ── Profile-layer operations ──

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
    } while (
      this.view.rows.some((r) => r.id === id) ||
      this.view.userRows.some((r) => r.id === id)
    );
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

  // ── Client-layer operations (before_profile / after_profile) ──

  addUserRule(
    ruleJson = '{\n  "condition": { "type": "domain", "values": ["example.com"] },\n  "action": { "type": "direct" }\n}',
    placement: UserRoutePlacement = 'before_profile',
    position: 'top' | 'bottom' = 'top',
  ) {
    if (!this.userWritable || this.view.userRows.length >= 1000) return null;
    let id: string;
    do {
      id = `user-new-${++this.sequence}`;
    } while (
      this.view.userRows.some((r) => r.id === id) ||
      this.view.rows.some((r) => r.id === id)
    );
    const entry: UserRouteRow = { id, enabled: true, ruleJson, placement };
    const next = cloneUserRows(this.view.userRows);
    if (position === 'top') {
      const firstInTier = next.findIndex((r) => r.placement === placement);
      if (firstInTier >= 0) next.splice(firstInTier, 0, entry);
      else if (placement === 'before_profile') next.unshift(entry);
      else next.push(entry);
    } else {
      let lastInTier = -1;
      for (let i = 0; i < next.length; i++) {
        if (next[i].placement === placement) lastInTier = i;
      }
      if (lastInTier >= 0) next.splice(lastInTier + 1, 0, entry);
      else next.push(entry);
    }
    this.view.userRows = next;
    this.changed();
    return id;
  }

  updateUserRule(id: string, ruleJson: string) {
    if (!this.userWritable) return;
    this.view.userRows = this.view.userRows.map((r) => (r.id === id ? { ...r, ruleJson } : r));
    this.changed();
  }

  removeUserRule(id: string) {
    if (!this.userWritable) return;
    this.view.userRows = this.view.userRows.filter((r) => r.id !== id);
    this.changed();
  }

  toggleUserRule(id: string) {
    if (!this.userWritable) return;
    this.view.userRows = this.view.userRows.map((r) =>
      r.id === id ? { ...r, enabled: !r.enabled } : r,
    );
    this.changed();
  }

  moveUserRule(id: string, offset: -1 | 1) {
    if (!this.userWritable) return;
    const current = this.view.userRows.find((r) => r.id === id);
    if (!current) return;
    const sameTierIndices = this.view.userRows
      .map((r, idx) => (r.placement === current.placement ? idx : -1))
      .filter((idx) => idx >= 0);
    const posInTier = sameTierIndices.findIndex((idx) => this.view.userRows[idx].id === id);
    const targetPosInTier = posInTier + offset;
    if (posInTier < 0 || targetPosInTier < 0 || targetPosInTier >= sameTierIndices.length) return;
    const next = cloneUserRows(this.view.userRows);
    const fromIdx = sameTierIndices[posInTier];
    const toIdx = sameTierIndices[targetPosInTier];
    [next[fromIdx], next[toIdx]] = [next[toIdx], next[fromIdx]];
    this.view.userRows = next;
    this.changed();
  }

  setUserRulePlacement(id: string, placement: UserRoutePlacement) {
    if (!this.userWritable) return;
    const existing = this.view.userRows.find((r) => r.id === id);
    if (!existing || existing.placement === placement) return;
    const rest = this.view.userRows.filter((r) => r.id !== id);
    const moved: UserRouteRow = { ...existing, placement };
    if (placement === 'before_profile') {
      // Place at bottom of before_profile tier
      let insertAt = 0;
      for (let i = 0; i < rest.length; i++) {
        if (rest[i].placement === 'before_profile') insertAt = i + 1;
      }
      rest.splice(insertAt, 0, moved);
    } else {
      // Place at top of after_profile tier
      const firstAfter = rest.findIndex((r) => r.placement === 'after_profile');
      if (firstAfter >= 0) rest.splice(firstAfter, 0, moved);
      else rest.push(moved);
    }
    this.view.userRows = rest;
    this.changed();
  }

  resetDraft() {
    if (this.busy) return;
    this.view.rows = clone(this.view.originalRows);
    this.view.userRows = cloneUserRows(this.view.originalUserRows);
    this.view.finalAction = cloneAction(this.view.originalFinalAction);
    this.view.profileDirty = false;
    this.view.userDirty = false;
    this.view.dirty = false;
    this.view.phase = 'editing';
    this.view.message = null;
    this.emit();
  }

  private parseRows(
    rows: RouteRow[],
    labelPrefix: string,
  ): { parsed: RouteRuleRow[]; referencedRuleSetTags: Set<string> } | { error: string } {
    const parsedRules: RouteRuleRow[] = [];
    const referencedRuleSetTags = new Set<string>();
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      try {
        const parsed = JSON.parse(row.ruleJson);
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          throw new Error('规则必须是 JSON 对象');
        }
        const cond = (parsed as Record<string, unknown>).condition as
          | Record<string, unknown>
          | undefined;
        if (cond?.type === 'rule_set' && typeof cond.tag === 'string' && cond.tag.trim()) {
          referencedRuleSetTags.add(cond.tag.trim());
        }
        const placement = (row as Partial<UserRouteRow>).placement;
        parsedRules.push({
          id: row.id,
          enabled: row.enabled,
          rule: parsed as Record<string, unknown>,
          ...(placement ? { placement } : {}),
        });
      } catch (error) {
        return { error: `${labelPrefix} #${i + 1} JSON 无效：${failure(error)}` };
      }
    }
    return { parsed: parsedRules, referencedRuleSetTags };
  }

  async save(): Promise<boolean> {
    if (this.busy || this.view.conflict || !this.view.dirty) return false;
    const saveProfile = this.view.profileDirty && this.writable && !!this.view.snapshot;
    const saveUser = this.view.userDirty && this.userWritable && !!this.view.userSnapshot;
    if (!saveProfile && !saveUser) return false;

    let parsedUserRules: RouteRuleRow[] | null = null;
    if (saveUser) {
      const res = this.parseRows(this.view.userRows, '客户端规则');
      if ('error' in res) {
        this.view.message = res.error;
        this.emit();
        return false;
      }
      parsedUserRules = res.parsed;
    }

    let parsedProfileRules: RouteRuleRow[] | null = null;
    let attachBuiltinRuleSetIds: string[] = [];
    if (saveProfile && this.view.snapshot) {
      const res = this.parseRows(this.view.rows, '配置规则');
      if ('error' in res) {
        this.view.message = res.error;
        this.emit();
        return false;
      }
      parsedProfileRules = res.parsed;
      const existingTags = new Set([
        ...this.view.snapshot.ruleSets.map((rs) => rs.tag),
        ...this.view.snapshot.userRuleSets.map((rs) => rs.tag),
      ]);
      attachBuiltinRuleSetIds = this.view.snapshot.builtinRuleSets
        .filter((b) => res.referencedRuleSetTags.has(b.tag) && !existingTags.has(b.tag))
        .map((b) => b.id);
    }

    const epoch = this.epoch;
    const snapshot = this.view.snapshot;
    const userSnapshot = this.view.userSnapshot;
    this.view.phase = 'saving';
    this.view.message = null;
    this.emit();

    try {
      let applied = false;
      if (saveUser && parsedUserRules && userSnapshot) {
        if (!this.ports.saveUser) {
          throw new Error('客户端路由规则保存端口不可用');
        }
        const out = await this.ports.saveUser(
          {
            expectedRevision: userSnapshot.revision,
            rules: parsedUserRules,
          },
          this,
        );
        applied = applied || out.applied;
        if (epoch !== this.epoch) return false;
      }

      if (saveProfile && parsedProfileRules && snapshot) {
        const out = await this.ports.save(
          {
            configId: snapshot.configId,
            expectedRevision: snapshot.revision,
            rules: parsedProfileRules,
            finalAction: cloneAction(this.view.finalAction),
            attachBuiltinRuleSetIds,
          },
          this,
        );
        applied = applied || out.applied;
        if (epoch !== this.epoch) return false;
      }

      const [freshProfile, freshUser] = await Promise.all([
        snapshot ? this.ports.snapshot(snapshot.configId) : Promise.resolve(null),
        this.ports.snapshotUser ? this.ports.snapshotUser().catch(() => null) : Promise.resolve(null),
      ]);
      if (epoch !== this.epoch) return false;

      const nextSnap = freshProfile ? toSnapshotView(freshProfile) : null;
      const nextUserSnap = freshUser ? toUserSnapshotView(freshUser) : null;
      const message =
        saveUser && saveProfile
          ? applied
            ? '客户端规则与配置规则已保存并应用到运行内核。'
            : '客户端规则与配置规则已保存。'
          : saveUser
            ? applied
              ? '客户端规则已保存并应用到运行内核（跨配置保留）。'
              : '客户端规则已保存（跨配置保留）。'
            : applied
              ? '路由规则已直接保存到代理配置并应用到运行内核。'
              : '路由规则已直接保存到代理配置。';

      this.view = {
        ...initial(),
        phase: 'saved',
        snapshot: nextSnap,
        userSnapshot: nextUserSnap,
        rows: nextSnap ? clone(nextSnap.rows) : [],
        originalRows: nextSnap ? clone(nextSnap.rows) : [],
        userRows: nextUserSnap ? cloneUserRows(nextUserSnap.rows) : [],
        originalUserRows: nextUserSnap ? cloneUserRows(nextUserSnap.rows) : [],
        finalAction: nextSnap ? cloneAction(nextSnap.finalAction) : { type: 'direct' },
        originalFinalAction: nextSnap ? cloneAction(nextSnap.finalAction) : { type: 'direct' },
        message,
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
