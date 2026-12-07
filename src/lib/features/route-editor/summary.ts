/**
 * Read-only display summary and explicit template builder for Zero native route rules.
 *
 * This module scans raw text lexically without built-in JS JSON serialization and never
 * round-trips numbers or untouched native text. Raw ruleJson remains the single source of truth.
 */

export type SimpleConditionKind =
  | 'domain'
  | 'domain_keyword'
  | 'domain_regex'
  | 'ip'
  | 'rule_set'
  | 'geoip'
  | 'sni'
  | 'inbound';

export type ConditionKind = SimpleConditionKind | 'and' | 'or' | 'unknown';
export type ActionKind = 'direct' | 'reject' | 'route' | 'unknown';
export type RouteModeKind = 'auto' | 'flow' | 'packet' | 'translate';

export interface SimpleRuleDraft {
  conditionKind: SimpleConditionKind;
  valuesText: string;
  ruleSetTag: string;
  actionKind: 'direct' | 'reject' | 'route';
  outbound: string;
  mode: RouteModeKind;
}

export interface RuleSummary {
  valid: boolean;
  conditionKind: ConditionKind;
  conditionLabel: string;
  conditionPreview: string;
  actionKind: ActionKind;
  actionLabel: string;
  mode: RouteModeKind | null;
  searchText: string;
  simple: SimpleRuleDraft | null;
}

export const CONDITION_OPTIONS: { value: SimpleConditionKind; label: string; placeholder: string }[] = [
  { value: 'domain', label: '域名后缀', placeholder: 'example.com, google.com' },
  { value: 'domain_keyword', label: '域名关键词', placeholder: 'google, openai' },
  { value: 'domain_regex', label: '域名正则', placeholder: '^api\\.example\\.com$' },
  { value: 'ip', label: 'IP CIDR', placeholder: '192.168.0.0/16, 10.0.0.0/8' },
  { value: 'rule_set', label: '规则集', placeholder: '选择或输入规则集标签' },
  { value: 'geoip', label: 'GeoIP', placeholder: 'CN, PRIVATE' },
  { value: 'sni', label: 'SNI 域名', placeholder: 'tls.example.com' },
  { value: 'inbound', label: '入站标签', placeholder: 'mixed' },
];

export const MODE_OPTIONS: { value: RouteModeKind; label: string }[] = [
  { value: 'auto', label: '自动' },
  { value: 'flow', label: 'Flow' },
  { value: 'packet', label: 'Packet' },
  { value: 'translate', label: 'Translate' },
];

const CONDITION_LABELS: Record<ConditionKind, string> = {
  domain: '域名',
  domain_keyword: '关键词',
  domain_regex: '正则',
  ip: 'IP',
  rule_set: '规则集',
  geoip: 'GeoIP',
  sni: 'SNI',
  inbound: '入站',
  and: '且',
  or: '或',
  unknown: '原生',
};

type JsonNode =
  | { kind: 'string'; value: string }
  | { kind: 'primitive'; raw: string }
  | { kind: 'array'; items: JsonNode[] }
  | { kind: 'object'; entries: [string, JsonNode][] };

class Scanner {
  private index = 0;
  private readonly text: string;

  constructor(text: string) {
    this.text = text.startsWith('\uFEFF') ? text.slice(1) : text;
  }

  readRoot(): JsonNode | null {
    this.skipWhitespace();
    const node = this.readValue(0);
    if (!node) return null;
    this.skipWhitespace();
    return this.index === this.text.length ? node : null;
  }

  private skipWhitespace() {
    while (this.index < this.text.length) {
      const ch = this.text.charCodeAt(this.index);
      if (ch === 32 || ch === 9 || ch === 10 || ch === 13) this.index++;
      else break;
    }
  }

  private readValue(depth: number): JsonNode | null {
    if (depth > 32) return null;
    this.skipWhitespace();
    if (this.index >= this.text.length) return null;
    const ch = this.text[this.index];
    if (ch === '"') {
      const value = this.readString();
      return value === null ? null : { kind: 'string', value };
    }
    if (ch === '{') return this.readObject(depth + 1);
    if (ch === '[') return this.readArray(depth + 1);
    return this.readPrimitive();
  }

  private readString(): string | null {
    if (this.text[this.index] !== '"') return null;
    this.index++;
    let out = '';
    while (this.index < this.text.length) {
      const ch = this.text[this.index++];
      if (ch === '"') return out;
      if (ch === '\\') {
        if (this.index >= this.text.length) return null;
        const esc = this.text[this.index++];
        switch (esc) {
          case '"': out += '"'; break;
          case '\\': out += '\\'; break;
          case '/': out += '/'; break;
          case 'b': out += '\b'; break;
          case 'f': out += '\f'; break;
          case 'n': out += '\n'; break;
          case 'r': out += '\r'; break;
          case 't': out += '\t'; break;
          case 'u': {
            const hex = this.text.slice(this.index, this.index + 4);
            if (!/^[0-9a-fA-F]{4}$/.test(hex)) return null;
            out += String.fromCharCode(parseInt(hex, 16));
            this.index += 4;
            break;
          }
          default:
            return null;
        }
      } else if (ch.charCodeAt(0) < 0x20) {
        return null;
      } else {
        out += ch;
      }
    }
    return null;
  }

  private readArray(depth: number): JsonNode | null {
    this.index++;
    const items: JsonNode[] = [];
    this.skipWhitespace();
    if (this.text[this.index] === ']') {
      this.index++;
      return { kind: 'array', items };
    }
    while (this.index < this.text.length) {
      const item = this.readValue(depth);
      if (!item) return null;
      items.push(item);
      this.skipWhitespace();
      const ch = this.text[this.index];
      if (ch === ',') {
        this.index++;
      } else if (ch === ']') {
        this.index++;
        return { kind: 'array', items };
      } else {
        return null;
      }
    }
    return null;
  }

  private readObject(depth: number): JsonNode | null {
    this.index++;
    const entries: [string, JsonNode][] = [];
    this.skipWhitespace();
    if (this.text[this.index] === '}') {
      this.index++;
      return { kind: 'object', entries };
    }
    while (this.index < this.text.length) {
      this.skipWhitespace();
      const key = this.readString();
      if (key === null) return null;
      this.skipWhitespace();
      if (this.text[this.index] !== ':') return null;
      this.index++;
      const value = this.readValue(depth);
      if (!value) return null;
      entries.push([key, value]);
      this.skipWhitespace();
      const ch = this.text[this.index];
      if (ch === ',') {
        this.index++;
      } else if (ch === '}') {
        this.index++;
        return { kind: 'object', entries };
      } else {
        return null;
      }
    }
    return null;
  }

  private readPrimitive(): JsonNode | null {
    const start = this.index;
    while (this.index < this.text.length && !/[\s,\]}]/.test(this.text[this.index])) {
      this.index++;
    }
    const raw = this.text.slice(start, this.index);
    if (!raw) return null;
    if (raw === 'true' || raw === 'false' || raw === 'null') {
      return { kind: 'primitive', raw };
    }
    if (/^-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?$/.test(raw)) {
      return { kind: 'primitive', raw };
    }
    return null;
  }
}

function getField(node: JsonNode | undefined, key: string): JsonNode | undefined {
  if (!node || node.kind !== 'object') return undefined;
  return node.entries.find(([entryKey]) => entryKey === key)?.[1];
}

function getString(node: JsonNode | undefined): string | null {
  return node?.kind === 'string' ? node.value : null;
}

function getStringArray(node: JsonNode | undefined): string[] | null {
  if (!node || node.kind !== 'array') return null;
  const values: string[] = [];
  for (const item of node.items) {
    if (item.kind !== 'string') return null;
    values.push(item.value);
  }
  return values;
}

function formatPreviewList(values: string[]): string {
  if (values.length === 0) return '（空）';
  if (values.length === 1) return values[0];
  if (values.length === 2) return `${values[0]}, ${values[1]}`;
  return `${values[0]}, ${values[1]} +${values.length - 2}`;
}

function summarizeCondition(node: JsonNode | undefined): {
  kind: ConditionKind;
  preview: string;
  values: string[];
  tag: string;
  simpleKind: SimpleConditionKind | null;
} {
  if (!node || node.kind !== 'object') {
    return { kind: 'unknown', preview: '未解析条件', values: [], tag: '', simpleKind: null };
  }
  const type = getString(getField(node, 'type'));
  if (!type) {
    return { kind: 'unknown', preview: '缺少条件类型', values: [], tag: '', simpleKind: null };
  }
  if (type === 'rule_set') {
    const tag = getString(getField(node, 'tag')) ?? '';
    const onlyKnownKeys = node.entries.every(([k]) => k === 'type' || k === 'tag');
    return {
      kind: 'rule_set',
      preview: tag || '（未指定规则集）',
      values: [],
      tag,
      simpleKind: onlyKnownKeys ? 'rule_set' : null,
    };
  }
  if (
    type === 'domain' ||
    type === 'domain_keyword' ||
    type === 'domain_regex' ||
    type === 'ip' ||
    type === 'geoip' ||
    type === 'sni' ||
    type === 'inbound'
  ) {
    const values = getStringArray(getField(node, 'values')) ?? [];
    const onlyKnownKeys = node.entries.every(([k]) => k === 'type' || k === 'values');
    return {
      kind: type,
      preview: formatPreviewList(values),
      values,
      tag: '',
      simpleKind: onlyKnownKeys ? type : null,
    };
  }
  if (type === 'and' || type === 'or') {
    const itemsNode = getField(node, 'items');
    if (itemsNode?.kind === 'array' && itemsNode.items.length > 0) {
      const joiner = type === 'and' ? ' 且 ' : ' 或 ';
      const parts = itemsNode.items.slice(0, 2).map((child) => {
        const sub = summarizeCondition(child);
        return `${CONDITION_LABELS[sub.kind]}(${sub.preview})`;
      });
      const suffix = itemsNode.items.length > 2 ? ` +${itemsNode.items.length - 2}` : '';
      return {
        kind: type,
        preview: `${parts.join(joiner)}${suffix}`,
        values: [],
        tag: '',
        simpleKind: null,
      };
    }
    return { kind: type, preview: '空组合条件', values: [], tag: '', simpleKind: null };
  }
  return { kind: 'unknown', preview: type, values: [], tag: '', simpleKind: null };
}

export function summarizeRuleJson(raw: string): RuleSummary {
  const root = new Scanner(raw).readRoot();
  if (!root || root.kind !== 'object') {
    const snippet = raw.trim().replace(/\s+/g, ' ').slice(0, 64) || '（空白规则）';
    return {
      valid: false,
      conditionKind: 'unknown',
      conditionLabel: '格式异常',
      conditionPreview: snippet,
      actionKind: 'unknown',
      actionLabel: '待修正',
      mode: null,
      searchText: raw.toLowerCase(),
      simple: null,
    };
  }

  const cond = summarizeCondition(getField(root, 'condition'));
  const actionNode = getField(root, 'action');
  const actionType = getString(getField(actionNode, 'type'));
  let actionKind: ActionKind = 'unknown';
  let actionLabel = '未指定';
  let outbound = '';
  let simpleAction = false;

  if (actionType === 'direct') {
    actionKind = 'direct';
    actionLabel = '直连';
    simpleAction = actionNode?.kind === 'object' && actionNode.entries.every(([k]) => k === 'type');
  } else if (actionType === 'reject') {
    actionKind = 'reject';
    actionLabel = '拒绝';
    simpleAction = actionNode?.kind === 'object' && actionNode.entries.every(([k]) => k === 'type');
  } else if (actionType === 'route') {
    actionKind = 'route';
    outbound = getString(getField(actionNode, 'outbound')) ?? '';
    actionLabel = outbound || '未指定目标';
    simpleAction =
      actionNode?.kind === 'object' &&
      actionNode.entries.every(([k]) => k === 'type' || k === 'outbound');
  }

  const modeRaw = getString(getField(root, 'mode'));
  const mode: RouteModeKind | null =
    modeRaw === 'auto' || modeRaw === 'flow' || modeRaw === 'packet' || modeRaw === 'translate'
      ? modeRaw
      : null;

  const onlyStandardRootKeys = root.entries.every(
    ([key]) => key === 'condition' || key === 'action' || key === 'mode',
  );
  const modeValid = getField(root, 'mode') === undefined || mode !== null;

  const simple: SimpleRuleDraft | null =
    onlyStandardRootKeys && modeValid && cond.simpleKind && simpleAction && actionKind !== 'unknown'
      ? {
          conditionKind: cond.simpleKind,
          valuesText: cond.values.join(', '),
          ruleSetTag: cond.tag,
          actionKind,
          outbound,
          mode: mode ?? 'auto',
        }
      : null;

  const conditionLabel = CONDITION_LABELS[cond.kind];
  return {
    valid: true,
    conditionKind: cond.kind,
    conditionLabel,
    conditionPreview: cond.preview,
    actionKind,
    actionLabel,
    mode: mode && mode !== 'auto' ? mode : null,
    searchText: `${conditionLabel} ${cond.preview} ${actionLabel} ${mode ?? ''} ${raw}`.toLowerCase(),
    simple,
  };
}

function escapeJsonString(value: string): string {
  let out = '"';
  for (let i = 0; i < value.length; i++) {
    const ch = value[i];
    const code = value.charCodeAt(i);
    if (ch === '"') out += '\\"';
    else if (ch === '\\') out += '\\\\';
    else if (ch === '\b') out += '\\b';
    else if (ch === '\f') out += '\\f';
    else if (ch === '\n') out += '\\n';
    else if (ch === '\r') out += '\\r';
    else if (ch === '\t') out += '\\t';
    else if (code < 0x20) out += `\\u${code.toString(16).padStart(4, '0')}`;
    else out += ch;
  }
  return `${out}"`;
}

export function formatSimpleRuleJson(draft: SimpleRuleDraft): string {
  const conditionBody =
    draft.conditionKind === 'rule_set'
      ? `{ "type": "rule_set", "tag": ${escapeJsonString(draft.ruleSetTag.trim())} }`
      : (() => {
          const items = draft.valuesText
            .split(/[,\n]/)
            .map((v) => v.trim())
            .filter((v) => v.length > 0);
          const encoded = items.map(escapeJsonString).join(', ');
          return `{ "type": ${escapeJsonString(draft.conditionKind)}, "values": [${encoded}] }`;
        })();

  const actionBody =
    draft.actionKind === 'route'
      ? `{ "type": "route", "outbound": ${escapeJsonString(draft.outbound.trim())} }`
      : `{ "type": ${escapeJsonString(draft.actionKind)} }`;

  const lines = [
    '{',
    `  "condition": ${conditionBody},`,
    `  "action": ${actionBody}${draft.mode !== 'auto' ? ',' : ''}`,
  ];
  if (draft.mode !== 'auto') {
    lines.push(`  "mode": ${escapeJsonString(draft.mode)}`);
  }
  lines.push('}');
  return lines.join('\n');
}
