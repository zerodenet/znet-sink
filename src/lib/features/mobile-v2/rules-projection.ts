import type { BuiltinRuleSet, ProxyConfig, RouteRuleRow, UserRuleSet } from '$lib/types/domain';
import type { MobileNodeItem, MobilePolicyGroup, MobileProfileItem, MobileRuleItem } from '$lib/features/mobile-v2/demo-data';
import type { AppIconId } from '$lib/features/mobile-v2/connections-stage';
import { resolveBrandIconFromName } from '$lib/features/mobile-v2/brand-icons';
import {
  cleanNodeDisplayName,
  extractNodeRegion,
  formatGroupKindLabel,
  formatLatencyText,
  latencyTone,
  type LatencyTone,
} from '$lib/features/mobile-v2/helpers';

export type MobileRulePolicy = 'auto' | 'direct' | 'reject' | 'dns' | 'other';

export interface MobileRuleSetMetadata {
  id: string;
  name: string;
  enabled: boolean;
  builtIn: boolean;
  action: string;
  entryCount?: number;
}

/** Project the canonical libraries and explicit client bindings for display only. */
export function projectRuleSetMetadata(
  user: readonly UserRuleSet[],
  builtins: readonly BuiltinRuleSet[],
  routes: readonly RouteRuleRow[],
): MobileRuleSetMetadata[] {
  const actions = new Map<string, Set<string>>();
  function visit(condition: unknown, action: string) {
    if (!isRecord(condition)) return;
    if (condition.type === 'rule_set' && typeof condition.tag === 'string') {
      const seen = actions.get(condition.tag) ?? new Set<string>();
      seen.add(action);
      actions.set(condition.tag, seen);
    }
    if ((condition.type === 'and' || condition.type === 'or') && Array.isArray(condition.items)) {
      for (const child of condition.items) visit(child, action);
    }
    if (condition.type === 'not') visit(condition.item, action);
  }
  for (const row of routes) {
    if (!row.enabled) continue;
    const action = isRecord(row.rule.action) && typeof row.rule.action.type === 'string'
      ? row.rule.action.type : 'unconfigured';
    visit(row.rule.condition, action);
  }
  function metadata(id: string, name: string, builtIn: boolean, entryCount?: number | null): MobileRuleSetMetadata {
    const bound = actions.get(id);
    const raw = bound?.size === 1 ? [...bound][0] : 'unconfigured';
    const action = ['route', 'outbound', 'proxy'].includes(raw) ? 'proxy' : raw;
    return { id, name, builtIn, enabled: Boolean(bound?.size), action,
      ...(typeof entryCount === 'number' ? { entryCount } : {}) };
  }
  return [
    ...builtins.map(rule => metadata(rule.id, rule.name, true, rule.entryCount)),
    ...user.map(rule => metadata(rule.tag, rule.name, false, rule.entryCount)),
  ];
}


export type MobileRuleType =
  | 'DOMAIN'
  | 'DOMAIN-SUFFIX'
  | 'DOMAIN-KEYWORD'
  | 'DOMAIN-REGEX'
  | 'IP-CIDR'
  | 'SRC-IP-CIDR'
  | 'DST-PORT'
  | 'SRC-PORT'
  | 'NETWORK'
  | 'PROCESS-NAME'
  | 'PROCESS-PATH'
  | 'RULE-SET'
  | 'GEOIP'
  | 'GEOSITE'
  | 'AND'
  | 'OR'
  | 'NOT'
  | 'MATCH'
  | 'UNKNOWN'
  | string;

export interface ProjectedRuleSetRef {
  tag: string;
  name: string;
  entryCount?: number;
  known: boolean;
}

export interface ProjectedConditionNode {
  type: MobileRuleType;
  conditionKind: string;
  values: string[];
  rawExpressions?: string[];
  ruleSetRefs?: ProjectedRuleSetRef[];
  children?: ProjectedConditionNode[];
  diagnostic?: string;
}

export interface ProjectedRouteRule {
  id: string;
  ruleKey: string;
  order: number;
  type: MobileRuleType;
  match: string;
  primaryMatch: string;
  extraValueCount: number;
  values: string[];
  searchableValues: string[];
  valueCount: number;
  rawExpressions?: string[];
  conditionTree: ProjectedConditionNode;
  ruleSetRefs?: ProjectedRuleSetRef[];
  ruleSetTag?: string;
  ruleSetName?: string;
  ruleSetEntryCount?: number;
  diagnostic?: string;
  actionType: string;
  rawOutbound: string;
  outbound: string;
  policy: MobileRulePolicy;
  isFinal: boolean;
  isCatchAll: boolean;
  conditionKind: string;
}

export type ActiveRulesSourceKind =
  | 'no-active-profile'
  | 'profile-unreadable'
  | 'preserve-rules-disabled'
  | 'profile-rules'
  | 'profile-empty-rules'
  | 'demo';

export interface BuiltinRuleSetSummaryItem {
  id: string;
  name: string;
  enabled: boolean;
  builtIn: boolean;
  action: string;
  policy: MobileRulePolicy;
  outbound: string;
  entryCount?: number;
}

export interface ActiveProfileRulesProjection {
  sourceKind: ActiveRulesSourceKind;
  snapshotRevision: string;
  profileId: string | null;
  profileName: string | null;
  hasAnyProfile: boolean;
  preserveRules: boolean;
  explicitRules: ProjectedRouteRule[];
  finalRule: ProjectedRouteRule | null;
  rules: ProjectedRouteRule[];
  explicitRuleCount: number;
  profileRuleSetCount: number;
  finalOutbound: string | null;
  finalRawOutbound: string | null;
  clientDefaultRuleSets: BuiltinRuleSetSummaryItem[];
}

export interface GroupImpactScope {
  groupName: string;
  isFinalFallback: boolean;
  isPrimaryExit: boolean;
  directRuleCount: number;
  sampleRuleMatches: string[];
  dependentGroups: string[];
  referencedByGroups: string[];
  cardHint: string | null;
  summaryText: string;
}

export type PolicyGroupScene =
  | 'ai'
  | 'streaming'
  | 'gaming'
  | 'social'
  | 'dev'
  | 'shopping'
  | 'news'
  | 'direct'
  | 'reject'
  | 'auto'
  | 'proxy'
  | 'generic';

export type PolicyGroupSceneGlyph =
  | 'sparkles'
  | 'bot'
  | 'brain'
  | 'cpu'
  | 'tv'
  | 'film'
  | 'music'
  | 'radio'
  | 'gamepad'
  | 'message-circle'
  | 'users'
  | 'send'
  | 'code'
  | 'terminal'
  | 'server'
  | 'cloud'
  | 'shopping-bag'
  | 'credit-card'
  | 'wallet'
  | 'book-open'
  | 'newspaper'
  | 'search'
  | 'graduation-cap'
  | 'compass'
  | 'house'
  | 'wifi'
  | 'shield-ban'
  | 'shield-alert'
  | 'zap'
  | 'gauge'
  | 'activity'
  | 'globe'
  | 'rocket'
  | 'route'
  | 'waypoints'
  | 'layers'
  | 'box'
  | 'radar';

export type PolicyGroupIconKind =
  | { kind: 'app'; appId: AppIconId }
  | { kind: 'region'; code: string; badgeClass: string }
  | {
      kind: 'scene';
      scene: PolicyGroupScene;
      glyph: PolicyGroupSceneGlyph;
      toneIndex: number;
    };

export type PolicyGroupSelectedKind = 'node' | 'group' | 'direct' | 'reject' | 'unset';

export interface PolicyGroupCardProjection {
  name: string;
  displayName: string;
  kind: MobilePolicyGroup['kind'];
  kindLabel: string;
  totalMembers: number;
  probedMembers: number;
  availableMembers: number;
  memberSummary: string;
  selectedRaw: string;
  selectedLabel: string;
  selectedKind: PolicyGroupSelectedKind;
  selectedNodeTag: string | null;
  delayMs: number | null;
  alive: boolean | undefined;
  probeErrorKind: MobileNodeItem['probeErrorKind'];
  latencyText: string;
  latencyTone: LatencyTone | 'none';
  probing: boolean;
  isPrimaryExit: boolean;
  impact: GroupImpactScope;
  icon: PolicyGroupIconKind;
}

export interface ResolvedRulePolicy {
  effectivePolicy: MobileRulePolicy;
  source: 'static' | 'group' | 'group-name-fallback';
  outboundDisplayName: string;
  listOutboundLabel: string;
  targetGroup: MobilePolicyGroup | null;
  selectedOutboundLabel: string | null;
  leafOutboundLabel: string | null;
}

export interface PolicyRuleCounts {
  total: number;
  auto: number;
  direct: number;
  reject: number;
  dns: number;
  other: number;
}

export type RuleDetailBindingResult =
  | { status: 'matched'; rule: ProjectedRouteRule }
  | { status: 'stale' }
  | { status: 'not-found' };

const MAX_CONDITION_DEPTH = 32;

const KNOWN_BUILTIN_RULE_SET_TAGS: Record<string, { builtinId: string; name: string }> = {
  'znet-builtin-private-ip': { builtinId: 'builtin-private-ip', name: '私有网络地址' },
  'builtin-private-ip': { builtinId: 'builtin-private-ip', name: '私有网络地址' },
  'znet-builtin-cn-domain': { builtinId: 'builtin-cn-domain', name: '中国大陆域名' },
  'builtin-cn-domain': { builtinId: 'builtin-cn-domain', name: '中国大陆域名' },
  'znet-builtin-cn-ip': { builtinId: 'builtin-cn-ip', name: '中国大陆 IP' },
  'builtin-cn-ip': { builtinId: 'builtin-cn-ip', name: '中国大陆 IP' },
  'znet-builtin-gfw-domain': { builtinId: 'builtin-gfw-domain', name: 'GFW 域名' },
  'builtin-gfw-domain': { builtinId: 'builtin-gfw-domain', name: 'GFW 域名' },
};

const REGEX_META_CHARS = new Set([
  '.',
  '+',
  '*',
  '?',
  '(',
  ')',
  '|',
  '[',
  ']',
  '{',
  '}',
  '^',
  '$',
  '\\',
]);

function fnv1a32(input: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < input.length; i += 1) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  // Murmur3 fmix32 finalizer for even distribution across short Chinese/ASCII names
  hash ^= hash >>> 16;
  hash = Math.imul(hash, 0x85ebca6b);
  hash ^= hash >>> 13;
  hash = Math.imul(hash, 0xc2b2ae35);
  hash ^= hash >>> 16;
  return hash >>> 0;
}

function fnv1aHex(input: string): string {
  return fnv1a32(input).toString(16).padStart(8, '0');
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value);
}

function asNonEmptyString(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

function formatPortItem(item: unknown): string | null {
  if (typeof item === 'number' && Number.isFinite(item)) {
    return String(item);
  }
  if (typeof item === 'string') {
    const trimmed = item.trim();
    return trimmed || null;
  }
  if (isRecord(item)) {
    const start = item.start ?? item.from ?? item.min;
    const end = item.end ?? item.to ?? item.max;
    if (
      (typeof start === 'number' || typeof start === 'string') &&
      (typeof end === 'number' || typeof end === 'string')
    ) {
      return `${start}-${end}`;
    }
  }
  return null;
}

function extractStringValues(condition: Record<string, unknown>): string[] {
  const out: string[] = [];
  if (Array.isArray(condition.values)) {
    for (const item of condition.values) {
      const formatted = formatPortItem(item);
      if (formatted) out.push(formatted);
    }
  }
  const single =
    asNonEmptyString(condition.value) ??
    asNonEmptyString(condition.tag) ??
    asNonEmptyString(condition.pattern);
  if (single && out.length === 0) {
    out.push(single);
  }
  if (Array.isArray(condition.tags) && out.length === 0) {
    for (const item of condition.tags) {
      const s = asNonEmptyString(item);
      if (s) out.push(s);
    }
  }
  return out;
}

function decodeStrictEscapedDomainLiteral(literal: string): string | null {
  if (!literal) return null;
  let out = '';
  for (let i = 0; i < literal.length; i += 1) {
    const ch = literal[i];
    if (ch === '\\') {
      if (i + 1 >= literal.length) return null;
      const next = literal[i + 1];
      // Subscription converter only escapes regex metacharacters; for exact hostnames only `\.` is valid.
      if (next !== '.') return null;
      out += '.';
      i += 1;
      continue;
    }
    // Any unescaped regex metacharacter (including bare `.`) means this is NOT a provable exact domain literal.
    if (REGEX_META_CHARS.has(ch)) {
      return null;
    }
    if (!/[a-zA-Z0-9_-]/.test(ch)) {
      return null;
    }
    out += ch;
  }
  if (
    !out.includes('.') ||
    out.startsWith('.') ||
    out.endsWith('.') ||
    out.includes('..')
  ) {
    return null;
  }
  return out;
}

/**
 * Provably decodes converter-generated exact-domain regex chunks matching
 * `subscription.rs` (`exact_domain_regex` / `build_exact_domain_regex_chunks`):
 * - `(?i)^api\.github\.com$`
 * - `(?i)^(?:api\.github\.com|raw\.githubusercontent\.com)$`
 * - `^api\.github\.com$`
 * - `^(?:api\.github\.com|raw\.githubusercontent\.com)$`
 *
 * Strictly rejects any pattern containing unescaped dots (e.g. `^api.example.org$`)
 * or other regex operators, preserving genuine regexes verbatim.
 */
export function tryExtractExactDomainsFromRegex(pattern: string): string[] | null {
  const trimmed = pattern.trim();
  const body = trimmed.startsWith('(?i)') ? trimmed.slice(4) : trimmed;
  if (!body.startsWith('^') || !body.endsWith('$') || body.length < 3) {
    return null;
  }

  const inner = body.slice(1, -1);
  let candidates: string[];
  if (inner.startsWith('(?:') && inner.endsWith(')')) {
    const groupBody = inner.slice(3, -1);
    if (!groupBody) return null;
    candidates = groupBody.split('|');
    if (candidates.some((part) => part.length === 0)) return null;
  } else {
    candidates = [inner];
  }

  const domains: string[] = [];
  for (const candidate of candidates) {
    const decoded = decodeStrictEscapedDomainLiteral(candidate);
    if (!decoded) return null;
    domains.push(decoded);
  }
  return domains.length > 0 ? domains : null;
}

interface RuleSetMeta {
  name: string;
  entryCount?: number;
  known: boolean;
}

function buildRuleSetMetaMap(
  routeRuleSets: unknown,
  ruleSets: readonly MobileRuleSetMetadata[],
): Map<string, RuleSetMeta> {
  const map = new Map<string, RuleSetMeta>();
  const byId = new Map<string, MobileRuleSetMetadata>();
  for (const rs of ruleSets) {
    const entryCount =
      typeof rs.entryCount === 'number' ? rs.entryCount : undefined;
    byId.set(rs.id, rs);
    map.set(rs.id, { name: rs.name, entryCount, known: true });
    if (rs.name && !map.has(rs.name)) {
      map.set(rs.name, { name: rs.name, entryCount, known: true });
    }
  }
  for (const [tag, known] of Object.entries(KNOWN_BUILTIN_RULE_SET_TAGS)) {
    const matched = byId.get(known.builtinId);
    const entryCount = matched
      ? typeof matched.entryCount === 'number' ? matched.entryCount : undefined
      : undefined;
    map.set(tag, {
      name: matched?.name || known.name,
      entryCount,
      known: true,
    });
  }
  if (Array.isArray(routeRuleSets)) {
    for (const item of routeRuleSets) {
      if (!isRecord(item)) continue;
      const tag = asNonEmptyString(item.tag) ?? asNonEmptyString(item.id);
      if (!tag) continue;
      if (!map.has(tag)) {
        const display = asNonEmptyString(item.name) ?? tag;
        map.set(tag, { name: display, known: true });
      }
    }
  }
  return map;
}

function summarizeValues(values: readonly string[]): string {
  if (values.length === 0) return '—';
  if (values.length === 1) return values[0];
  return `${values[0]} (+${values.length - 1} 项)`;
}

function collectSearchableTokens(node: ProjectedConditionNode, out: Set<string>): void {
  out.add(node.type);
  out.add(node.conditionKind);
  for (const value of node.values) {
    if (value) out.add(value);
  }
  if (node.rawExpressions) {
    for (const expr of node.rawExpressions) {
      if (expr) out.add(expr);
    }
  }
  if (node.ruleSetRefs) {
    for (const ref of node.ruleSetRefs) {
      if (ref.tag) out.add(ref.tag);
      if (ref.name) out.add(ref.name);
    }
  }
  if (node.children) {
    for (const child of node.children) {
      collectSearchableTokens(child, out);
    }
  }
}

function collectLeafDisplayValues(node: ProjectedConditionNode, out: string[]): void {
  if (node.children && node.children.length > 0) {
    for (const child of node.children) {
      collectLeafDisplayValues(child, out);
    }
    return;
  }
  for (const value of node.values) {
    if (value) out.push(value);
  }
}

function formatConditionNodeInline(node: ProjectedConditionNode, depth = 0): string {
  if (node.children && node.children.length > 0) {
    if (node.type === 'NOT') {
      const inner = formatConditionNodeInline(node.children[0], depth + 1);
      return `!${inner}`;
    }
    const joiner = node.type === 'AND' ? ' & ' : ' | ';
    const parts = node.children.map((child) => formatConditionNodeInline(child, depth + 1));
    const joined = parts.join(joiner);
    return depth > 0 ? `(${joined})` : joined;
  }
  if (node.values.length === 0) {
    return node.diagnostic ?? node.type;
  }
  return `${node.type}(${summarizeValues(node.values)})`;
}

function parseConditionTree(
  condition: unknown,
  ruleSetMeta: ReadonlyMap<string, RuleSetMeta>,
  depth = 0,
): ProjectedConditionNode {
  if (depth > MAX_CONDITION_DEPTH) {
    return {
      type: 'UNKNOWN',
      conditionKind: 'max_depth',
      values: [],
      diagnostic: '条件嵌套层级过深，已停止继续展开',
    };
  }
  if (!isRecord(condition)) {
    return {
      type: 'UNKNOWN',
      conditionKind: 'invalid',
      values: [],
      diagnostic: '该规则缺少有效的匹配条件定义',
    };
  }
  const rawKind = (asNonEmptyString(condition.type) ?? '').toLowerCase();
  if (!rawKind) {
    return {
      type: 'UNKNOWN',
      conditionKind: 'missing_type',
      values: [],
      diagnostic: '该规则条件缺少 type 字段，无法识别',
    };
  }

  switch (rawKind) {
    case 'domain':
    case 'domain_suffix': {
      return {
        type: 'DOMAIN-SUFFIX',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'domain_exact':
    case 'domain_full': {
      return {
        type: 'DOMAIN',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'domain_keyword': {
      return {
        type: 'DOMAIN-KEYWORD',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'domain_regex': {
      const rawValues = extractStringValues(condition);
      if (rawValues.length > 0) {
        const extracted: string[] = [];
        let allExact = true;
        for (const pattern of rawValues) {
          const domains = tryExtractExactDomainsFromRegex(pattern);
          if (!domains) {
            allExact = false;
            break;
          }
          extracted.push(...domains);
        }
        if (allExact && extracted.length > 0) {
          return {
            type: 'DOMAIN',
            conditionKind: rawKind,
            values: extracted,
            rawExpressions: rawValues,
          };
        }
      }
      return {
        type: 'DOMAIN-REGEX',
        conditionKind: rawKind,
        values: rawValues,
        rawExpressions: rawValues,
      };
    }
    case 'ip':
    case 'ip_cidr':
    case 'ipv4_cidr':
    case 'ipv6_cidr': {
      return {
        type: 'IP-CIDR',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'source_ip':
    case 'src_ip':
    case 'src_ip_cidr': {
      return {
        type: 'SRC-IP-CIDR',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'port':
    case 'dst_port': {
      return {
        type: 'DST-PORT',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'source_port':
    case 'src_port': {
      return {
        type: 'SRC-PORT',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'network': {
      return {
        type: 'NETWORK',
        conditionKind: rawKind,
        values: extractStringValues(condition).map((v) => v.toUpperCase()),
      };
    }
    case 'clash_process_name':
    case 'process_name': {
      return {
        type: 'PROCESS-NAME',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'process_path': {
      return {
        type: 'PROCESS-PATH',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'ip_is_private':
    case 'source_ip_is_private': {
      const value = condition.value === undefined ? true : condition.value;
      return {
        type: rawKind === 'ip_is_private' ? 'IP-IS-PRIVATE' : 'SOURCE-IP-IS-PRIVATE',
        conditionKind: rawKind,
        values: typeof value === 'boolean' ? [value ? '是' : '否'] : [],
        ...(typeof value !== 'boolean' ? { diagnostic: '无效布尔值' } : {}),
      };
    }
    case 'geoip': {
      return {
        type: 'GEOIP',
        conditionKind: rawKind,
        values: extractStringValues(condition).map((v) => v.toUpperCase()),
      };
    }
    case 'geosite': {
      return {
        type: 'GEOSITE',
        conditionKind: rawKind,
        values: extractStringValues(condition),
      };
    }
    case 'rule_set': {
      const rawTags = extractStringValues(condition);
      const refs: ProjectedRuleSetRef[] = rawTags.map((tag) => {
        const meta = ruleSetMeta.get(tag);
        return {
          tag,
          name: meta?.name ?? tag,
          ...(meta?.entryCount !== undefined ? { entryCount: meta.entryCount } : {}),
          known: Boolean(meta?.known),
        };
      });
      return {
        type: 'RULE-SET',
        conditionKind: rawKind,
        values: refs.map((ref) => ref.name),
        ruleSetRefs: refs,
      };
    }
    case 'and':
    case 'or': {
      const rawItems = Array.isArray(condition.items) ? condition.items : [];
      const children = rawItems.map((item) => parseConditionTree(item, ruleSetMeta, depth + 1));
      const leafValues: string[] = [];
      for (const child of children) {
        collectLeafDisplayValues(child, leafValues);
      }
      return {
        type: rawKind === 'and' ? 'AND' : 'OR',
        conditionKind: rawKind,
        values: leafValues,
        children,
        ...(children.length === 0 ? { diagnostic: '复合条件未包含子项' } : {}),
      };
    }
    case 'not': {
      const hasChild = condition.item !== undefined && condition.item !== null;
      const children = hasChild
        ? [parseConditionTree(condition.item, ruleSetMeta, depth + 1)]
        : [];
      const leafValues: string[] = [];
      for (const child of children) {
        collectLeafDisplayValues(child, leafValues);
      }
      return {
        type: 'NOT',
        conditionKind: rawKind,
        values: leafValues,
        children,
        ...(children.length === 0 ? { diagnostic: 'NOT 条件缺少子项' } : {}),
      };
    }
    case 'any':
    case 'match':
    case 'all': {
      return {
        type: 'MATCH',
        conditionKind: rawKind,
        values: ['匹配所有到达此处的流量'],
      };
    }
    default: {
      const values = extractStringValues(condition);
      return {
        type: rawKind.replace(/_/g, '-').toUpperCase(),
        conditionKind: rawKind,
        values,
        ...(values.length === 0 ? { diagnostic: `未识别的条件类型：${rawKind}` } : {}),
      };
    }
  }
}

export function parseRouteAction(action: unknown): {
  actionType: string;
  rawOutbound: string;
  outbound: string;
  policy: MobileRulePolicy;
} {
  if (typeof action === 'string') {
    const trimmed = action.trim();
    const lower = trimmed.toLowerCase();
    if (lower === 'direct' || trimmed === '直连') {
      return { actionType: 'direct', rawOutbound: trimmed, outbound: '直连', policy: 'direct' };
    }
    if (lower === 'reject' || lower === 'block' || trimmed === '拒绝') {
      return { actionType: 'reject', rawOutbound: trimmed, outbound: '拒绝', policy: 'reject' };
    }
    if (lower === 'dns' || lower === 'hijack-dns') {
      return { actionType: 'dns', rawOutbound: trimmed, outbound: 'DNS', policy: 'dns' };
    }
    if (!trimmed) {
      return { actionType: 'unknown', rawOutbound: '', outbound: '未知动作', policy: 'other' };
    }
    return {
      actionType: 'route',
      rawOutbound: trimmed,
      outbound: trimmed,
      policy: 'auto',
    };
  }

  if (!isRecord(action)) {
    return {
      actionType: 'unknown',
      rawOutbound: '',
      outbound: '未知动作',
      policy: 'other',
    };
  }

  const actionType = (asNonEmptyString(action.type) ?? '').toLowerCase();
  const rawOutbound = asNonEmptyString(action.outbound) ?? '';
  const lowerOut = rawOutbound.toLowerCase();

  if (actionType === 'direct' || lowerOut === 'direct' || rawOutbound === '直连') {
    return {
      actionType: actionType || 'direct',
      rawOutbound: rawOutbound || 'direct',
      outbound: '直连',
      policy: 'direct',
    };
  }
  if (
    actionType === 'reject' ||
    actionType === 'block' ||
    lowerOut === 'reject' ||
    lowerOut === 'block' ||
    rawOutbound === '拒绝'
  ) {
    return {
      actionType: actionType || 'reject',
      rawOutbound: rawOutbound || 'reject',
      outbound: '拒绝',
      policy: 'reject',
    };
  }
  if (actionType === 'dns' || actionType === 'hijack-dns' || lowerOut === 'dns') {
    return {
      actionType: actionType || 'dns',
      rawOutbound: rawOutbound || 'dns',
      outbound: 'DNS',
      policy: 'dns',
    };
  }
  if (actionType === 'route' || (!actionType && rawOutbound)) {
    return {
      actionType: 'route',
      rawOutbound,
      outbound: rawOutbound || '未指定出站',
      policy: rawOutbound ? 'auto' : 'other',
    };
  }

  return {
    actionType: actionType || 'unknown',
    rawOutbound,
    outbound: rawOutbound || (actionType ? formatRuleActionLabel(actionType) : '未知动作'),
    policy: 'other',
  };
}

export function formatRuleActionLabel(actionType: string): string {
  const lower = (actionType || '').trim().toLowerCase();
  if (lower === 'route') return '策略转发';
  if (lower === 'direct') return '直连放行';
  if (lower === 'reject' || lower === 'block') return '拦截拒绝';
  if (lower === 'dns' || lower === 'hijack-dns') return 'DNS 处理';
  if (lower === 'sniff') return '协议嗅探';
  if (lower === 'resolve') return '域名解析';
  if (lower === 'unknown' || !lower) return '未识别动作';
  return actionType;
}

export function formatRulePolicyLabel(policy: MobileRulePolicy): string {
  if (policy === 'direct') return '直连';
  if (policy === 'reject') return '拒绝';
  if (policy === 'dns') return 'DNS';
  if (policy === 'other') return '其他';
  return '代理';
}

export function formatRuleTypeLabel(type: MobileRuleType): string {
  const normalized = (type || '').trim().toUpperCase();
  switch (normalized) {
    case 'DOMAIN':
      return '精确域名';
    case 'DOMAIN-SUFFIX':
      return '域名后缀';
    case 'DOMAIN-KEYWORD':
      return '域名关键词';
    case 'DOMAIN-REGEX':
      return '域名正则';
    case 'RULE-SET':
      return '规则集';
    case 'IP-CIDR':
      return '目标 IP';
    case 'SRC-IP-CIDR':
      return '来源 IP';
    case 'DST-PORT':
      return '目标端口';
    case 'SRC-PORT':
      return '来源端口';
    case 'NETWORK':
      return '传输协议';
    case 'PROCESS-NAME':
      return '应用进程';
    case 'PROCESS-PATH':
      return '进程路径';
    case 'GEOIP':
      return 'IP 归属地';
    case 'GEOSITE':
      return '站点集合';
    case 'AND':
      return '复合条件';
    case 'OR':
      return '任一条件';
    case 'NOT':
      return '排除条件';
    case 'MATCH':
      return '默认匹配';
    case 'UNKNOWN':
      return '未知条件';
    default:
      return type || '未知条件';
  }
}

export function mapClientDefaultRuleSets(
  ruleSets: readonly MobileRuleSetMetadata[],
): BuiltinRuleSetSummaryItem[] {
  return ruleSets.map((rs) => {
    const action = rs.action;
    const policy: MobileRulePolicy =
      action === 'direct'
        ? 'direct'
        : action === 'reject'
          ? 'reject'
          : action === 'proxy'
            ? 'auto'
            : 'other';
    const outbound =
      policy === 'direct'
        ? '直连'
        : policy === 'reject'
          ? '拒绝'
          : policy === 'auto'
            ? '代理出站'
            : '未绑定';
    const entryCount =
      typeof rs.entryCount === 'number' ? rs.entryCount : undefined;
    return {
      id: rs.id,
      name: rs.name,
      enabled: rs.enabled,
      builtIn: rs.builtIn,
      action,
      policy,
      outbound,
      ...(entryCount !== undefined ? { entryCount } : {}),
    };
  });
}

function buildRuleKey(
  prefix: 'rule' | 'final',
  canonicalPayload: string,
  occurrenceMap: Map<string, number>,
): string {
  const digest = fnv1aHex(canonicalPayload);
  const base = `${prefix}:${digest}`;
  const count = occurrenceMap.get(base) ?? 0;
  occurrenceMap.set(base, count + 1);
  return count === 0 ? base : `${base}:${count}`;
}

function buildSnapshotRevision(parts: readonly string[]): string {
  return `rev-${fnv1aHex(parts.join('\u001f'))}`;
}

export function createEmptyRulesProjection(): ActiveProfileRulesProjection {
  return {
    sourceKind: 'no-active-profile',
    snapshotRevision: 'rev-empty',
    profileId: null,
    profileName: null,
    hasAnyProfile: false,
    preserveRules: true,
    explicitRules: [],
    finalRule: null,
    rules: [],
    explicitRuleCount: 0,
    profileRuleSetCount: 0,
    finalOutbound: null,
    finalRawOutbound: null,
    clientDefaultRuleSets: [],
  };
}

export function projectDemoRules(
  demoRules: readonly MobileRuleItem[],
  profileName = 'get-gate-pro',
): ActiveProfileRulesProjection {
  const occurrences = new Map<string, number>();
  const explicitRules: ProjectedRouteRule[] = [];
  let finalRule: ProjectedRouteRule | null = null;

  for (let idx = 0; idx < demoRules.length; idx += 1) {
    const item = demoRules[idx];
    const isFinal = item.type === 'MATCH';
    const conditionKind = isFinal ? 'final' : item.type.toLowerCase().replace(/-/g, '_');
    const actionType =
      item.policy === 'direct' ? 'direct' : item.policy === 'reject' ? 'reject' : 'route';
    const values = [item.match];
    const conditionTree: ProjectedConditionNode = {
      type: item.type,
      conditionKind,
      values,
    };
    const ruleKey = buildRuleKey(
      isFinal ? 'final' : 'rule',
      `${item.id}|${item.type}|${item.match}|${item.outbound}`,
      occurrences,
    );
    const projected: ProjectedRouteRule = {
      id: ruleKey,
      ruleKey,
      order: isFinal ? explicitRules.length + 1 : explicitRules.length + 1,
      type: item.type,
      match: item.match,
      primaryMatch: item.match,
      extraValueCount: 0,
      values,
      searchableValues: [item.type, item.match, item.outbound],
      valueCount: 1,
      conditionTree,
      actionType,
      rawOutbound: item.outbound,
      outbound: item.outbound,
      policy: item.policy,
      isFinal,
      isCatchAll: isFinal,
      conditionKind,
    };
    if (isFinal && !finalRule) {
      finalRule = projected;
    } else {
      explicitRules.push(projected);
    }
  }

  if (finalRule) {
    finalRule = { ...finalRule, order: explicitRules.length + 1 };
  }
  const rules = finalRule ? [...explicitRules, finalRule] : [...explicitRules];
  const snapshotRevision = buildSnapshotRevision([
    'demo',
    profileName,
    ...rules.map((r) => `${r.order}:${r.ruleKey}`),
  ]);

  return {
    sourceKind: 'demo',
    snapshotRevision,
    profileId: 'demo-get-gate-pro',
    profileName,
    hasAnyProfile: true,
    preserveRules: true,
    explicitRules,
    finalRule,
    rules,
    explicitRuleCount: explicitRules.length,
    profileRuleSetCount: 0,
    finalOutbound: finalRule?.outbound ?? null,
    finalRawOutbound: finalRule?.rawOutbound ?? null,
    clientDefaultRuleSets: [],
  };
}

/**
 * Pure projection of the explicitly active ProxyConfig's real `route.rules`,
 * `route.rule_sets`, and `route.final` into Mobile V2 rule rows.
 *
 * Strict guarantees:
 * - Only accepts the explicit application-owned activeConfigId. Never falls back to `configs[0]`.
 * - Reports `profile-unreadable` when an active config lacks valid `content`, never fabricating 0 rules.
 * - Preserves full condition trees & raw expressions (never silently drops nested `and`/`or`/`not` leaves).
 * - Separates explicit rules (`explicitRules`) from `route.final` (`finalRule`).
 * - Generates stable content-derived `ruleKey`s and `snapshotRevision` to prevent silent detail drift.
 */
export function projectActiveProfileRules(input: {
  configs: readonly ProxyConfig[];
  activeConfigId: string | null | undefined;
  activeProfile?: (Pick<MobileProfileItem, 'id' | 'name' | 'preserveRules'> & { active?: boolean }) | null;
  ruleSets?: readonly MobileRuleSetMetadata[];
}): ActiveProfileRulesProjection {
  const ruleSets = input.ruleSets ?? [];
  const clientDefaultRuleSets = mapClientDefaultRuleSets(ruleSets);
  const hasAnyProfile = input.configs.length > 0;

  // The application owns the active ID; profile data never selects itself.
  const activeConfig = typeof input.activeConfigId === 'string'
    ? input.configs.find(cfg => cfg.id === input.activeConfigId)
    : undefined;
  if (!activeConfig) {
    return {
      sourceKind: 'no-active-profile',
      snapshotRevision: buildSnapshotRevision(['no-active', String(input.configs.length)]),
      profileId: null,
      profileName: null,
      hasAnyProfile,
      preserveRules: true,
      explicitRules: [],
      finalRule: null,
      rules: [],
      explicitRuleCount: 0,
      profileRuleSetCount: 0,
      finalOutbound: null,
      finalRawOutbound: null,
      clientDefaultRuleSets,
    };
  }

  const profileId = activeConfig.id;
  const profileName =
    input.activeProfile && input.activeProfile.id === activeConfig.id
      ? input.activeProfile.name || activeConfig.name
      : activeConfig.name;
  const preserveRules =
    input.activeProfile && input.activeProfile.id === activeConfig.id &&
    typeof input.activeProfile.preserveRules === 'boolean'
      ? input.activeProfile.preserveRules
      : (activeConfig.preserveRules ?? true);

  if (!isRecord(activeConfig.content)) {
    return {
      sourceKind: 'profile-unreadable',
      snapshotRevision: buildSnapshotRevision([
        'unreadable',
        profileId,
        String(activeConfig.updatedAtUnixMs ?? 0),
      ]),
      profileId,
      profileName,
      hasAnyProfile,
      preserveRules,
      explicitRules: [],
      finalRule: null,
      rules: [],
      explicitRuleCount: 0,
      profileRuleSetCount: 0,
      finalOutbound: null,
      finalRawOutbound: null,
      clientDefaultRuleSets,
    };
  }

  const content = activeConfig.content;
  const route = isRecord(content.route) ? content.route : null;
  const rawRuleSets = route && Array.isArray(route.rule_sets) ? route.rule_sets : [];
  const rawRules = route && Array.isArray(route.rules) ? route.rules : [];
  const rawFinal = route ? route.final : undefined;
  const parsedFinal =
    rawFinal !== undefined && rawFinal !== null ? parseRouteAction(rawFinal) : null;

  if (!preserveRules) {
    return {
      sourceKind: 'preserve-rules-disabled',
      snapshotRevision: buildSnapshotRevision([
        'no-preserve',
        profileId,
        String(activeConfig.updatedAtUnixMs ?? 0),
        parsedFinal?.rawOutbound ?? '',
      ]),
      profileId,
      profileName,
      hasAnyProfile,
      preserveRules: false,
      explicitRules: [],
      finalRule: null,
      rules: [],
      explicitRuleCount: 0,
      profileRuleSetCount: rawRuleSets.length,
      finalOutbound: parsedFinal?.outbound ?? null,
      finalRawOutbound: parsedFinal?.rawOutbound ?? null,
      clientDefaultRuleSets,
    };
  }

  const ruleSetMeta = buildRuleSetMetaMap(rawRuleSets, ruleSets);
  const explicitRules: ProjectedRouteRule[] = [];
  const occurrences = new Map<string, number>();

  for (let i = 0; i < rawRules.length; i += 1) {
    const entry = rawRules[i];
    if (!isRecord(entry)) continue;
    if (entry.enabled === false) continue;

    const tree = parseConditionTree(entry.condition, ruleSetMeta, 0);
    const act = parseRouteAction(entry.action);
    const isCompound = Boolean(tree.children && tree.children.length > 0);
    const isCatchAll = tree.type === 'MATCH';

    let primaryMatch: string;
    let extraValueCount = 0;
    let match: string;

    if (tree.diagnostic && tree.values.length === 0 && !isCompound) {
      primaryMatch = tree.diagnostic;
      match = tree.diagnostic;
    } else if (isCompound) {
      const inline = formatConditionNodeInline(tree, 0);
      primaryMatch = inline;
      match = inline;
    } else if (isCatchAll) {
      primaryMatch = '全部流量（显式通配）';
      match = primaryMatch;
    } else if (tree.values.length > 0) {
      primaryMatch = tree.values[0];
      extraValueCount = Math.max(0, tree.values.length - 1);
      match = summarizeValues(tree.values);
    } else {
      primaryMatch = '—';
      match = '—';
    }

    const searchSet = new Set<string>();
    collectSearchableTokens(tree, searchSet);
    searchSet.add(primaryMatch);
    searchSet.add(match);
    searchSet.add(act.outbound);
    if (act.rawOutbound) searchSet.add(act.rawOutbound);

    const primaryRef = tree.ruleSetRefs?.[0];
    const canonical = JSON.stringify({
      t: tree.type,
      k: tree.conditionKind,
      v: tree.values,
      r: tree.rawExpressions,
      rs: tree.ruleSetRefs?.map((ref) => ref.tag),
      c: tree.children,
      a: act.actionType,
      o: act.rawOutbound,
    });
    const ruleKey = buildRuleKey('rule', canonical, occurrences);
    const order = explicitRules.length + 1;

    explicitRules.push({
      id: ruleKey,
      ruleKey,
      order,
      type: tree.type,
      match,
      primaryMatch,
      extraValueCount,
      values: tree.values,
      searchableValues: Array.from(searchSet),
      valueCount: tree.values.length,
      ...(tree.rawExpressions ? { rawExpressions: tree.rawExpressions } : {}),
      conditionTree: tree,
      ...(tree.ruleSetRefs && tree.ruleSetRefs.length > 0 ? { ruleSetRefs: tree.ruleSetRefs } : {}),
      ...(primaryRef ? { ruleSetTag: primaryRef.tag, ruleSetName: primaryRef.name } : {}),
      ...(primaryRef?.entryCount !== undefined ? { ruleSetEntryCount: primaryRef.entryCount } : {}),
      ...(tree.diagnostic ? { diagnostic: tree.diagnostic } : {}),
      actionType: act.actionType,
      rawOutbound: act.rawOutbound,
      outbound: act.outbound,
      policy: act.policy,
      isFinal: false,
      isCatchAll,
      conditionKind: tree.conditionKind,
    });
  }

  let finalRule: ProjectedRouteRule | null = null;
  if (parsedFinal) {
    const finalKey = buildRuleKey(
      'final',
      `${parsedFinal.actionType}|${parsedFinal.rawOutbound}`,
      occurrences,
    );
    const finalTree: ProjectedConditionNode = {
      type: 'MATCH',
      conditionKind: 'final',
      values: ['未命中上方显式规则的流量'],
    };
    finalRule = {
      id: finalKey,
      ruleKey: finalKey,
      order: explicitRules.length + 1,
      type: 'MATCH',
      match: '其余流量（默认兜底）',
      primaryMatch: '其余流量（默认兜底）',
      extraValueCount: 0,
      values: finalTree.values,
      searchableValues: ['MATCH', 'final', '兜底', '其余流量', parsedFinal.outbound, parsedFinal.rawOutbound].filter(Boolean),
      valueCount: 1,
      conditionTree: finalTree,
      actionType: parsedFinal.actionType,
      rawOutbound: parsedFinal.rawOutbound,
      outbound: parsedFinal.outbound,
      policy: parsedFinal.policy,
      isFinal: true,
      isCatchAll: true,
      conditionKind: 'final',
    };
  }

  const rules = finalRule ? [...explicitRules, finalRule] : [...explicitRules];
  const snapshotRevision = buildSnapshotRevision([
    profileId,
    String(activeConfig.updatedAtUnixMs ?? 0),
    String(explicitRules.length),
    ...rules.map((r) => `${r.order}:${r.ruleKey}`),
  ]);

  return {
    sourceKind: explicitRules.length > 0 ? 'profile-rules' : 'profile-empty-rules',
    snapshotRevision,
    profileId,
    profileName,
    hasAnyProfile,
    preserveRules: true,
    explicitRules,
    finalRule,
    rules,
    explicitRuleCount: explicitRules.length,
    profileRuleSetCount: rawRuleSets.length,
    finalOutbound: parsedFinal?.outbound ?? null,
    finalRawOutbound: parsedFinal?.rawOutbound ?? null,
    clientDefaultRuleSets,
  };
}

/**
 * Resolves a route rule detail binding against the active snapshot without ever
 * silently swapping to another rule when the profile or rule ordering changes.
 */
export function resolveRuleDetailBinding(
  projection: ActiveProfileRulesProjection,
  params: {
    ruleKey?: string;
    ruleId?: string;
    profileId?: string;
    snapshotRevision?: string;
  },
): RuleDetailBindingResult {
  const key = params.ruleKey || params.ruleId;
  if (!key) return { status: 'not-found' };

  if (params.profileId && projection.profileId !== params.profileId) {
    return { status: 'stale' };
  }
  if (params.snapshotRevision && projection.snapshotRevision !== params.snapshotRevision) {
    return { status: 'stale' };
  }

  const matched = projection.rules.find((r) => r.ruleKey === key || r.id === key);
  if (!matched) {
    return params.snapshotRevision || params.profileId
      ? { status: 'stale' }
      : { status: 'not-found' };
  }
  return { status: 'matched', rule: matched };
}

/**
 * Strictly links a rule's target to a policy group using the raw outbound tag,
 * never guessing by localized display strings like "直连" or "拒绝".
 */
export function resolveTargetPolicyGroup(
  rule: ProjectedRouteRule | undefined,
  groups: readonly MobilePolicyGroup[],
): MobilePolicyGroup | null {
  if (!rule || rule.policy !== 'auto' || !rule.rawOutbound) return null;
  return groups.find((g) => g.name === rule.rawOutbound) ?? null;
}

/**
 * Computes the exact traffic impact scope of a policy group from real groups and rules:
 * 1. Explicit route rules targeting this group (+ representative match examples),
 * 2. Whether it handles `route.final` fallback traffic (primary exit),
 * 3. Other policy groups currently pointing to it (linked dependent groups).
 */
export function computeGroupImpactScope(
  groupName: string,
  groups: readonly MobilePolicyGroup[],
  projection: Pick<
    ActiveProfileRulesProjection,
    'explicitRules' | 'finalRule' | 'finalRawOutbound'
  >,
): GroupImpactScope {
  const isFinalFallback = Boolean(
    groupName &&
      (projection.finalRule?.rawOutbound === groupName ||
        projection.finalRawOutbound === groupName),
  );

  const directRules = projection.explicitRules.filter(
    (rule) => rule.policy === 'auto' && rule.rawOutbound === groupName,
  );
  const directRuleCount = directRules.length;

  const sampleSet = new Set<string>();
  let totalDistinctSamples = 0;
  for (const rule of directRules) {
    const candidates =
      rule.conditionTree.children && rule.conditionTree.children.length > 0
        ? [rule.primaryMatch]
        : rule.values.length > 0
          ? rule.values
          : [rule.primaryMatch];
    for (const candidate of candidates) {
      if (!candidate || candidate === '—') continue;
      totalDistinctSamples += 1;
      if (sampleSet.size < 2) {
        sampleSet.add(candidate);
      }
    }
  }
  const sampleRuleMatches = Array.from(sampleSet);

  const dependentGroups = groups
    .filter((g) => g.name !== groupName && g.selected === groupName)
    .map((g) => g.name);

  const referencedByGroups = groups
    .filter((g) => g.name !== groupName && g.members.includes(groupName))
    .map((g) => g.name);

  const isPrimaryExit = isFinalFallback;

  const depPreview =
    dependentGroups.length > 0
      ? `${dependentGroups.slice(0, 2).join('、')}${dependentGroups.length > 2 ? ' 等' : ''}`
      : '';
  const samplePreview =
    sampleRuleMatches.length > 0
      ? `${sampleRuleMatches.join('、')}${totalDistinctSamples > sampleRuleMatches.length ? ' 等' : ''}`
      : '';

  let cardHint: string | null = null;
  let summaryText: string;

  if (isPrimaryExit) {
    if (dependentGroups.length > 0) {
      cardHint = `联动 ${dependentGroups.length} 组`;
      summaryText =
        directRuleCount > 0
          ? `主出口：同步影响兜底流量、${directRuleCount} 条直指规则，以及当前指向 ${groupName} 的 ${dependentGroups.length} 个联动分组（${depPreview}）`
          : `主出口：同步影响兜底流量，以及当前指向 ${groupName} 的 ${dependentGroups.length} 个联动分组（${depPreview}）`;
    } else if (directRuleCount > 0) {
      cardHint = `兜底 + ${directRuleCount} 规则`;
      summaryText = `主出口：承接未命中规则的兜底流量，以及 ${directRuleCount} 条直指规则${samplePreview ? `（${samplePreview}）` : ''}`;
    } else {
      cardHint = '兜底主出口';
      summaryText = '主出口：承接所有未命中上方显式规则的默认兜底流量';
    }
  } else if (dependentGroups.length > 0 && directRuleCount > 0) {
    cardHint = `${directRuleCount} 规则 · 联动 ${dependentGroups.length} 组`;
    summaryText = `联动分组：同步影响命中 ${groupName} 的 ${directRuleCount} 条规则${samplePreview ? `（${samplePreview}）` : ''}，以及当前指向它的 ${dependentGroups.length} 个分组（${depPreview}）`;
  } else if (dependentGroups.length > 0) {
    cardHint = `联动 ${dependentGroups.length} 组`;
    summaryText = `联动分组：当前被 ${dependentGroups.length} 个策略组选中（${depPreview}），切换出口将同步影响这些分组`;
  } else if (directRuleCount > 0) {
    cardHint = `${directRuleCount} 条规则`;
    summaryText = `仅影响命中 ${groupName} 的 ${directRuleCount} 条规则${samplePreview ? `（${samplePreview}）` : ''}，不影响其他网站`;
  } else if (referencedByGroups.length > 0) {
    summaryText = `供其他策略组按需选用（当前未有分组选中它，也无直指规则）`;
  } else {
    summaryText = '当前配置中暂无路由规则直接指向此策略组';
  }

  return {
    groupName,
    isFinalFallback,
    isPrimaryExit,
    directRuleCount,
    sampleRuleMatches,
    dependentGroups,
    referencedByGroups,
    cardHint,
    summaryText,
  };
}

const SCENE_GLYPH_POOLS: Record<PolicyGroupScene, readonly PolicyGroupSceneGlyph[]> = {
  ai: ['sparkles', 'bot', 'brain', 'cpu'],
  streaming: ['tv', 'film', 'music', 'radio'],
  gaming: ['gamepad', 'zap', 'activity'],
  social: ['message-circle', 'users', 'send'],
  dev: ['code', 'terminal', 'server', 'cloud'],
  shopping: ['shopping-bag', 'credit-card', 'wallet'],
  news: ['book-open', 'newspaper', 'search', 'graduation-cap'],
  direct: ['compass', 'house', 'wifi'],
  reject: ['shield-ban', 'shield-alert'],
  auto: ['zap', 'gauge', 'activity'],
  proxy: ['globe', 'rocket', 'route', 'waypoints'],
  generic: ['globe', 'compass', 'layers', 'box', 'waypoints', 'radio', 'radar', 'sparkles'],
};

function pickSceneFallbackIcon(seedText: string, scene: PolicyGroupScene): PolicyGroupIconKind {
  const pool = SCENE_GLYPH_POOLS[scene];
  const hash = fnv1a32(`${scene}:${seedText}`);
  const glyph = pool[hash % pool.length] ?? pool[0];
  const toneIndex = (hash >>> 8) % 6;
  return { kind: 'scene', scene, glyph, toneIndex };
}

export function resolvePolicyGroupIcon(groupName: string): PolicyGroupIconKind {
  const raw = (groupName || '').trim();
  const lower = raw.toLowerCase();

  // 1. Dynamic offline brand engine (500+ mainstream global + domestic brands, shared with Connections & Traffic)
  const brandId = resolveBrandIconFromName(raw);
  if (brandId) {
    return { kind: 'app', appId: brandId };
  }

  // 2. Unmatched APP / brand -> deterministic hash-seeded scene-appropriate fallback icon
  if (/(?:^|[\s\-_/&|·])ai(?:$|[\s\-_/&|·])|gemini|copilot|perplexity|grok|人工智能|大模型/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'ai');
  }
  if (/拒绝|拦截|广告|隐私|屏蔽|reject|block|\bads?\b/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'reject');
  }
  if (/直连|国内|中国|大陆|本地|direct|\blan\b|china/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'direct');
  }
  if (/流媒体|媒体|media|disney|tiktok|bilibili|b站|emby|hbo|twitch|bahamut|巴哈|动画|视频|影视|音乐|播客|music|video/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'streaming');
  }
  if (/游戏|game|steam|epic|playstation|xbox|nintendo|\bea\b|blizzard|主机/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'gaming');
  }
  if (/社交|聊天|社区|通讯|论坛|reddit|line|wechat|微信|social|chat/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'social');
  }
  if (/开发|代码|工具|云盘|服务器|运维|docker|npm|dev|code|cloud|ssh|api/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'dev');
  }
  if (/购物|支付|电商|金融|银行|海淘|paypal|stripe|shop|pay|bank|finance/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'shopping');
  }
  if (/新闻|资讯|阅读|学术|搜索|百科|wiki|scholar|news|read|study|学习/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'news');
  }
  if (/自动|测速|最快|优选|延迟|故障|均衡|auto|urltest|fallback|loadbalance/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'auto');
  }

  // 3. Region-specific policy groups (e.g. "香港节点", "日本线路")
  const region = extractNodeRegion(raw);
  if (region.code) {
    return { kind: 'region', code: region.code, badgeClass: region.badgeClass };
  }

  if (/代理|proxy|节点|手动|全局|漏网|兜底|其余|国外|海外|final|select|中转|落地/.test(lower)) {
    return pickSceneFallbackIcon(lower, 'proxy');
  }

  // 4. Generic custom group name -> deterministic varied network/app scene glyph + soft palette
  return pickSceneFallbackIcon(lower || 'group', 'generic');
}

function isNodeProbed(node: MobileNodeItem): boolean {
  if (node.alive === false) return true;
  if (node.probeErrorKind) return true;
  return typeof node.delayMs === 'number' && Number.isFinite(node.delayMs) && node.delayMs !== 0;
}

function isNodeAvailable(node: MobileNodeItem): boolean {
  return (
    node.alive !== false &&
    typeof node.delayMs === 'number' &&
    Number.isFinite(node.delayMs) &&
    node.delayMs > 0
  );
}

function classifySelectedOutbound(
  rawSelected: string,
  groupsByName: ReadonlyMap<string, MobilePolicyGroup>,
): { kind: PolicyGroupSelectedKind; label: string } {
  const trimmed = (rawSelected || '').trim();
  if (!trimmed) return { kind: 'unset', label: '未确认出站' };
  const lower = trimmed.toLowerCase();
  if (lower === 'direct' || trimmed === '直连') return { kind: 'direct', label: '直连' };
  if (lower === 'reject' || lower === 'block' || trimmed === '拒绝') {
    return { kind: 'reject', label: '拒绝' };
  }
  if (groupsByName.has(trimmed)) {
    return { kind: 'group', label: cleanNodeDisplayName(trimmed) };
  }
  return { kind: 'node', label: cleanNodeDisplayName(trimmed) };
}

function resolveGroupLeafNode(
  group: MobilePolicyGroup,
  nodesByTag: ReadonlyMap<string, MobileNodeItem>,
  groupsByName: ReadonlyMap<string, MobilePolicyGroup>,
  visited = new Set<string>(),
): MobileNodeItem | undefined {
  if (visited.has(group.name)) return undefined;
  visited.add(group.name);
  if (!group.selected) return undefined;
  const direct = nodesByTag.get(group.selected);
  if (direct) return direct;
  const nested = groupsByName.get(group.selected);
  if (nested) return resolveGroupLeafNode(nested, nodesByTag, groupsByName, visited);
  return undefined;
}

const policyGroupDisplayNameCache = new Map<string, string>();

export function cleanPolicyGroupDisplayName(rawName: string): string {
  const trimmed = (rawName || '').trim();
  if (!trimmed) return '';
  const cached = policyGroupDisplayNameCache.get(trimmed);
  if (cached !== undefined) return cached;
  // Strip leading decorative emoji / pictograph prefixes (e.g. "🍎 Apple 服务", "🐟 漏网之鱼", "🤖 AI 干净美区")
  // so policy cards never show redundant double-icons next to the right-aligned icon tile.
  const stripped = trimmed
    .replace(/^(?:[\p{Extended_Pictographic}\p{Regional_Indicator}\u2600-\u27BF\uFE0E\uFE0F\u200D]+\s*)+/gu, '')
    .trim();
  const result = stripped || trimmed;
  if (policyGroupDisplayNameCache.size >= 512) {
    const oldest = policyGroupDisplayNameCache.keys().next().value;
    if (oldest !== undefined) policyGroupDisplayNameCache.delete(oldest);
  }
  policyGroupDisplayNameCache.set(trimmed, result);
  return result;
}

export function projectPolicyGroupCards(input: {
  groups: readonly MobilePolicyGroup[];
  nodes: readonly MobileNodeItem[];
  rulesProjection?: Pick<
    ActiveProfileRulesProjection,
    'explicitRules' | 'finalRule' | 'finalRawOutbound'
  >;
  visibleMemberTagsForGroup?: (group: MobilePolicyGroup) => readonly string[];
  isGroupProbing?: (groupName: string) => boolean;
  isNodeProbing?: (nodeTag: string) => boolean;
}): PolicyGroupCardProjection[] {
  const nodesByTag = new Map(input.nodes.map((n) => [n.tag, n]));
  const groupsByName = new Map(input.groups.map((g) => [g.name, g]));
  const rulesProj = input.rulesProjection ?? {
    explicitRules: [],
    finalRule: null,
    finalRawOutbound: null,
  };

  const cards = input.groups.map((group): PolicyGroupCardProjection => {
    const memberTags = input.visibleMemberTagsForGroup
      ? input.visibleMemberTagsForGroup(group)
      : group.members;

    const seen = new Set<string>();
    let totalMembers = 0;
    let probedMembers = 0;
    let availableMembers = 0;

    for (const tag of memberTags) {
      if (!tag || seen.has(tag)) continue;
      seen.add(tag);
      totalMembers += 1;

      const leaf = nodesByTag.get(tag);
      if (leaf) {
        if (isNodeProbed(leaf)) {
          probedMembers += 1;
          if (isNodeAvailable(leaf)) availableMembers += 1;
        }
        continue;
      }

      const subGroup = groupsByName.get(tag);
      if (subGroup) {
        const resolved = resolveGroupLeafNode(subGroup, nodesByTag, groupsByName, new Set([group.name]));
        if (resolved && isNodeProbed(resolved)) {
          probedMembers += 1;
          if (isNodeAvailable(resolved)) availableMembers += 1;
        }
      }
    }

    const memberSummary =
      probedMembers > 0 ? `${availableMembers}/${totalMembers}` : `${totalMembers} 个节点`;

    const selectedInfo = classifySelectedOutbound(group.selected, groupsByName);
    const isBuiltInStatic = selectedInfo.kind === 'direct' || selectedInfo.kind === 'reject';

    const selectedNode = isBuiltInStatic
      ? undefined
      : resolveGroupLeafNode(group, nodesByTag, groupsByName);
    const probing =
      Boolean(input.isGroupProbing?.(group.name)) ||
      Boolean(selectedNode && input.isNodeProbing?.(selectedNode.tag));

    const delayMs = selectedNode?.delayMs ?? null;
    const alive = selectedNode?.alive;
    const probeErrorKind = selectedNode?.probeErrorKind;
    const hasLatency = Boolean(selectedNode && isNodeProbed(selectedNode));

    // Only show latency badge when real probe results exist (ms or 超时).
    // Never render a meaningless "—" placeholder pill for unprobed groups or built-in direct/reject.
    const latencyText =
      !isBuiltInStatic && hasLatency
        ? formatLatencyText(delayMs, alive, probeErrorKind)
        : '';
    const resolvedTone: LatencyTone | 'none' =
      !isBuiltInStatic && hasLatency ? latencyTone(delayMs, alive) : 'none';

    const impact = computeGroupImpactScope(group.name, input.groups, rulesProj);

    return {
      name: group.name,
      displayName: cleanPolicyGroupDisplayName(group.name),
      kind: group.kind,
      kindLabel: formatGroupKindLabel(group.kind),
      totalMembers,
      probedMembers,
      availableMembers,
      memberSummary,
      selectedRaw: group.selected,
      selectedLabel: selectedInfo.label,
      selectedKind: selectedInfo.kind,
      selectedNodeTag: selectedNode?.tag ?? null,
      delayMs,
      alive,
      probeErrorKind,
      latencyText,
      latencyTone: resolvedTone,
      probing,
      isPrimaryExit: impact.isPrimaryExit,
      impact,
      icon: resolvePolicyGroupIcon(group.name),
    };
  });

  // Pin the route.final primary exit group to the top while preserving relative order of all others.
  const primaryCards = cards.filter((c) => c.isPrimaryExit);
  const regularCards = cards.filter((c) => !c.isPrimaryExit);
  return [...primaryCards, ...regularCards];
}

export function filterPolicyGroupCards(
  cards: readonly PolicyGroupCardProjection[],
  rawQuery: string,
): PolicyGroupCardProjection[] {
  const keyword = rawQuery.trim().toLowerCase();
  if (!keyword) return [...cards];
  return cards.filter(
    (card) =>
      card.name.toLowerCase().includes(keyword) ||
      card.displayName.toLowerCase().includes(keyword) ||
      card.selectedLabel.toLowerCase().includes(keyword) ||
      card.selectedRaw.toLowerCase().includes(keyword) ||
      card.kindLabel.toLowerCase().includes(keyword) ||
      card.kind.toLowerCase().includes(keyword) ||
      (card.isPrimaryExit && '主出口'.includes(keyword)),
  );
}

function isDirectOutboundTag(raw: string): boolean {
  const trimmed = (raw || '').trim();
  const lower = trimmed.toLowerCase();
  return lower === 'direct' || trimmed === '直连';
}

function isRejectOutboundTag(raw: string): boolean {
  const trimmed = (raw || '').trim();
  const lower = trimmed.toLowerCase();
  return lower === 'reject' || lower === 'block' || trimmed === '拒绝';
}

function isDirectNamedGroup(displayName: string): boolean {
  return (
    /(直连|\bdirect\b)/i.test(displayName) &&
    !/(代理|proxy|拒绝|拦截|屏蔽|reject|block)/i.test(displayName)
  );
}

function isRejectNamedGroup(displayName: string): boolean {
  return (
    /(拒绝|拦截|屏蔽|\breject\b|\bblock\b)/i.test(displayName) &&
    !/(直连|direct|代理|proxy)/i.test(displayName)
  );
}

interface GroupEffectiveTerminal {
  policy: 'auto' | 'direct' | 'reject';
  selectedLabel: string | null;
  leafLabel: string | null;
  fromSelection: boolean;
}

interface RulePolicyResolutionContext {
  groupsByName: Map<string, MobilePolicyGroup>;
  terminalByGroupName: Map<string, GroupEffectiveTerminal>;
  autoResolvedByOutboundKey: Map<string, ResolvedRulePolicy>;
}

function createRulePolicyContext(groups: readonly MobilePolicyGroup[]): RulePolicyResolutionContext {
  const groupsByName = new Map<string, MobilePolicyGroup>();
  for (const g of groups) groupsByName.set(g.name, g);
  return {
    groupsByName,
    terminalByGroupName: new Map(),
    autoResolvedByOutboundKey: new Map(),
  };
}

function resolveGroupEffectiveTerminal(
  group: MobilePolicyGroup,
  groupsByName: ReadonlyMap<string, MobilePolicyGroup>,
  terminalCache?: Map<string, GroupEffectiveTerminal>,
  visited = new Set<string>(),
): GroupEffectiveTerminal {
  if (visited.size === 0 && terminalCache) {
    const cached = terminalCache.get(group.name);
    if (cached) return cached;
  }
  if (visited.has(group.name)) {
    return { policy: 'auto', selectedLabel: null, leafLabel: null, fromSelection: false };
  }
  visited.add(group.name);

  let result: GroupEffectiveTerminal;
  const rawSelected = (group.selected || '').trim();
  if (!rawSelected) {
    if (group.members.length > 0 && group.members.every((m) => isDirectOutboundTag(m))) {
      result = { policy: 'direct', selectedLabel: null, leafLabel: null, fromSelection: false };
    } else if (group.members.length > 0 && group.members.every((m) => isRejectOutboundTag(m))) {
      result = { policy: 'reject', selectedLabel: null, leafLabel: null, fromSelection: false };
    } else {
      result = { policy: 'auto', selectedLabel: null, leafLabel: null, fromSelection: false };
    }
  } else if (isDirectOutboundTag(rawSelected)) {
    result = { policy: 'direct', selectedLabel: '直连', leafLabel: '直连', fromSelection: true };
  } else if (isRejectOutboundTag(rawSelected)) {
    result = { policy: 'reject', selectedLabel: '拒绝', leafLabel: '拒绝', fromSelection: true };
  } else {
    const nested = groupsByName.get(rawSelected);
    if (nested) {
      const directLabel = cleanPolicyGroupDisplayName(rawSelected);
      const nestedRes = resolveGroupEffectiveTerminal(nested, groupsByName, terminalCache, visited);
      result = {
        policy: nestedRes.policy,
        selectedLabel: directLabel,
        leafLabel: nestedRes.leafLabel ?? directLabel,
        fromSelection: nestedRes.fromSelection,
      };
    } else {
      const leafLabel = cleanNodeDisplayName(rawSelected);
      result = { policy: 'auto', selectedLabel: leafLabel, leafLabel, fromSelection: true };
    }
  }

  if (visited.size === 1 && terminalCache) {
    terminalCache.set(group.name, result);
  }
  return result;
}

function resolveRuleEffectivePolicyWithContext(
  rule: ProjectedRouteRule,
  ctx: RulePolicyResolutionContext,
): ResolvedRulePolicy {
  if (rule.policy !== 'auto') {
    const outboundDisplayName = cleanPolicyGroupDisplayName(rule.outbound) || rule.outbound;
    return {
      effectivePolicy: rule.policy,
      source: 'static',
      outboundDisplayName,
      listOutboundLabel: outboundDisplayName,
      targetGroup: null,
      selectedOutboundLabel: null,
      leafOutboundLabel: null,
    };
  }

  const outboundKey = `${rule.outbound}\0${rule.rawOutbound ?? ''}`;
  const cached = ctx.autoResolvedByOutboundKey.get(outboundKey);
  if (cached) return cached;

  const outboundDisplayName = cleanPolicyGroupDisplayName(rule.outbound) || rule.outbound;
  const targetGroup = rule.rawOutbound ? (ctx.groupsByName.get(rule.rawOutbound) ?? null) : null;
  let effectivePolicy: MobileRulePolicy = 'auto';
  let source: ResolvedRulePolicy['source'] = 'static';
  let selectedOutboundLabel: string | null = null;
  let leafOutboundLabel: string | null = null;

  if (targetGroup) {
    const terminal = resolveGroupEffectiveTerminal(
      targetGroup,
      ctx.groupsByName,
      ctx.terminalByGroupName,
    );
    selectedOutboundLabel = terminal.selectedLabel;
    leafOutboundLabel = terminal.leafLabel;
    if (terminal.fromSelection) {
      effectivePolicy = terminal.policy;
      source = 'group';
    } else if (terminal.policy !== 'auto') {
      effectivePolicy = terminal.policy;
      source = 'group';
    } else if (isRejectNamedGroup(outboundDisplayName)) {
      effectivePolicy = 'reject';
      source = 'group-name-fallback';
    } else if (isDirectNamedGroup(outboundDisplayName)) {
      effectivePolicy = 'direct';
      source = 'group-name-fallback';
    } else {
      effectivePolicy = 'auto';
      source = 'group';
    }
  } else if (isRejectNamedGroup(outboundDisplayName)) {
    effectivePolicy = 'reject';
    source = 'group-name-fallback';
  } else if (isDirectNamedGroup(outboundDisplayName)) {
    effectivePolicy = 'direct';
    source = 'group-name-fallback';
  }

  let listOutboundLabel = outboundDisplayName;
  if (effectivePolicy === 'direct' && !/(直连|\bdirect\b)/i.test(outboundDisplayName)) {
    listOutboundLabel = `${outboundDisplayName} · 直连`;
  } else if (
    effectivePolicy === 'reject' &&
    !/(拒绝|拦截|屏蔽|\breject\b|\bblock\b)/i.test(outboundDisplayName)
  ) {
    listOutboundLabel = `${outboundDisplayName} · 拒绝`;
  }

  const resolved: ResolvedRulePolicy = {
    effectivePolicy,
    source,
    outboundDisplayName,
    listOutboundLabel,
    targetGroup,
    selectedOutboundLabel,
    leafOutboundLabel,
  };
  ctx.autoResolvedByOutboundKey.set(outboundKey, resolved);
  return resolved;
}

/**
 * Create a batch-scoped effective-policy resolver sharing a single group index
 * and memoized outbound resolution table across many visible route rows.
 */
export function createRulePolicyResolver(
  groups: readonly MobilePolicyGroup[] = [],
): (rule: ProjectedRouteRule) => ResolvedRulePolicy {
  const ctx = createRulePolicyContext(groups);
  return (rule: ProjectedRouteRule) => resolveRuleEffectivePolicyWithContext(rule, ctx);
}

/**
 * Resolves a route rule's effective traffic action by following its target policy group's
 * currently selected outbound (including nested groups), falling back to conservative
 * group-name recognition only when no active selection contradicts it.
 */
export function resolveRuleEffectivePolicy(
  rule: ProjectedRouteRule,
  groups: readonly MobilePolicyGroup[] = [],
): ResolvedRulePolicy {
  const ctx = createRulePolicyContext(groups);
  return resolveRuleEffectivePolicyWithContext(rule, ctx);
}

export function countProjectedRulesByPolicy(
  rules: readonly ProjectedRouteRule[],
  groups: readonly MobilePolicyGroup[] = [],
): PolicyRuleCounts {
  const ctx = createRulePolicyContext(groups);
  let auto = 0;
  let direct = 0;
  let reject = 0;
  let dns = 0;
  let other = 0;
  for (const rule of rules) {
    const policy = resolveRuleEffectivePolicyWithContext(rule, ctx).effectivePolicy;
    if (policy === 'direct') direct += 1;
    else if (policy === 'reject') reject += 1;
    else if (policy === 'dns') dns += 1;
    else if (policy === 'other') other += 1;
    else auto += 1;
  }
  return { total: rules.length, auto, direct, reject, dns, other };
}

export function filterProjectedRules(
  rules: readonly ProjectedRouteRule[],
  policyFilter: 'all' | MobileRulePolicy,
  rawQuery: string,
  groups: readonly MobilePolicyGroup[] = [],
): ProjectedRouteRule[] {
  const keyword = rawQuery.trim().toLowerCase();
  if (policyFilter === 'all' && !keyword) {
    return [...rules];
  }
  const ctx = createRulePolicyContext(groups);
  return rules.filter((rule) => {
    const resolved = resolveRuleEffectivePolicyWithContext(rule, ctx);
    if (policyFilter !== 'all' && resolved.effectivePolicy !== policyFilter) {
      return false;
    }
    if (!keyword) return true;
    return (
      rule.type.toLowerCase().includes(keyword) ||
      formatRuleTypeLabel(rule.type).toLowerCase().includes(keyword) ||
      rule.match.toLowerCase().includes(keyword) ||
      rule.primaryMatch.toLowerCase().includes(keyword) ||
      rule.outbound.toLowerCase().includes(keyword) ||
      rule.rawOutbound.toLowerCase().includes(keyword) ||
      resolved.outboundDisplayName.toLowerCase().includes(keyword) ||
      resolved.listOutboundLabel.toLowerCase().includes(keyword) ||
      (resolved.selectedOutboundLabel?.toLowerCase().includes(keyword) ?? false) ||
      (resolved.leafOutboundLabel?.toLowerCase().includes(keyword) ?? false) ||
      formatRulePolicyLabel(resolved.effectivePolicy).toLowerCase().includes(keyword) ||
      (rule.ruleSetTag?.toLowerCase().includes(keyword) ?? false) ||
      (rule.ruleSetName?.toLowerCase().includes(keyword) ?? false) ||
      rule.searchableValues.some((v) => v.toLowerCase().includes(keyword))
    );
  });
}
