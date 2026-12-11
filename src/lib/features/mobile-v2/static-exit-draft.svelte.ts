export const STATIC_EXIT_DRAFT_STORAGE_KEY = 'zero.mobile.staticExitDraft.v1';

export type StaticExitMode = 'proxy' | 'direct-cn' | 'chained';
type SelectableStaticExitProtocol = (typeof STATIC_EXIT_PROTOCOLS)[number]['value'];
export type StaticExitProtocol = SelectableStaticExitProtocol | (typeof LEGACY_STATIC_EXIT_PROTOCOLS)[number]['value'];
export type StaticExitRelayStrategy = 'auto-fastest' | 'follow-current' | 'specific-group';
export type StaticExitScope = 'ai-only' | 'ai-and-custom' | 'all-proxy';

export interface StaticExitProxyEntry {
	id: string;
	protocol: StaticExitProtocol;
	name: string;
	host: string;
	port: string;
	username: string;
	password: string;
}

export interface StaticExitDraft {
	enabled: boolean;
	mode: StaticExitMode;
	proxies: StaticExitProxyEntry[];
	selectedProxyId: string;
	relayStrategy: StaticExitRelayStrategy;
	relayGroup: string;
	scope: StaticExitScope;
	customDomains: string;
	updatedAtMs?: number;
}

export interface StaticExitModeOption {
	value: StaticExitMode;
	label: string;
	description: string;
}

export const STATIC_EXIT_MODES: readonly StaticExitModeOption[] = [
	{
		value: 'proxy',
		label: '代理模式',
		description: '代理模式：匹配流量直接经所选静态代理转发。',
	},
	{
		value: 'direct-cn',
		label: '国内直连',
		description: '国内直连：国内流量直连，其余匹配流量经静态代理转发。',
	},
	{
		value: 'chained',
		label: '链式代理',
		description: '链式代理：先经中转节点，再进入静态代理。',
	},
];

export const STATIC_EXIT_PROTOCOLS = [
	{ value: 'http', label: 'HTTP', defaultPort: '8080' },
	{ value: 'https', label: 'HTTPS', defaultPort: '443' },
	{ value: 'socks5', label: 'SOCKS5', defaultPort: '1080' },
	{ value: 'ssh', label: 'SSH', defaultPort: '22' },
] as const;

// Retain existing local drafts without advertising these in the picker.
const LEGACY_STATIC_EXIT_PROTOCOLS = [
	{ value: 'shadowsocks', label: 'Shadowsocks', defaultPort: '8388' },
	{ value: 'trojan', label: 'Trojan', defaultPort: '443' },
	{ value: 'vmess', label: 'VMess', defaultPort: '443' },
	{ value: 'vless', label: 'VLESS', defaultPort: '443' },
	{ value: 'hysteria2', label: 'Hysteria2', defaultPort: '443' },
	{ value: 'mieru', label: 'mieru', defaultPort: '8080' },
	{ value: 'wireguard', label: 'WireGuard', defaultPort: '51820' },
] as const;
const KNOWN_STATIC_EXIT_PROTOCOLS = [...STATIC_EXIT_PROTOCOLS, ...LEGACY_STATIC_EXIT_PROTOCOLS];

export interface StaticExitRelayOption {
	value: StaticExitRelayStrategy;
	label: string;
	description: string;
}

export const STATIC_EXIT_RELAY_STRATEGIES: readonly StaticExitRelayOption[] = [
	{
		value: 'auto-fastest',
		label: '自动选择最快节点',
		description: '自动挑延迟最低的可用节点做前置中转。',
	},
	{
		value: 'follow-current',
		label: '跟随当前已选节点',
		description: '复用首页当前已选代理节点作为前置中转。',
	},
	{
		value: 'specific-group',
		label: '指定中转分组',
		description: '从订阅分组中指定一条稳定线路做前置中转。',
	},
];

export interface StaticExitScopeOption {
	value: StaticExitScope;
	label: string;
	description: string;
}

export const STATIC_EXIT_SCOPES: readonly StaticExitScopeOption[] = [
	{
		value: 'ai-only',
		label: '仅 AI 服务',
		description: 'OpenAI / Claude / Gemini 等固定出口场景。',
	},
	{
		value: 'ai-and-custom',
		label: 'AI + 流媒体 / 自定义域名',
		description: '在 AI 服务外补充流媒体或自定义域名列表。',
	},
	{
		value: 'all-proxy',
		label: '全部代理流量',
		description: '所有走代理的请求统一经由所选静态代理转发。',
	},
];

export interface StaticExitTopologyNode {
	id: string;
	column: 'scope' | 'middle' | 'proxy';
	label: string;
	sampleCount?: number;
	active: boolean;
}

export interface StaticExitTopologyEdge {
	id: string;
	fromId: string;
	toId: string;
	active: boolean;
}

export interface StaticExitTopology {
	middleLegend: string;
	isSampleData: true;
	proxyCount: number;
	scopeNodes: StaticExitTopologyNode[];
	middleNodes: StaticExitTopologyNode[];
	proxyNodes: StaticExitTopologyNode[];
	edges: StaticExitTopologyEdge[];
}

export function formatStaticExitProxyBadge(index: number): string {
	if (index >= 0 && index < 26) {
		return String.fromCharCode(65 + index);
	}
	return String(index + 1);
}

export function formatStaticExitProxyName(
	entry: Pick<StaticExitProxyEntry, 'name'>,
	index: number,
): string {
	const trimmed = entry.name.trim();
	return trimmed || `静态代理 ${formatStaticExitProxyBadge(index)}`;
}

export function getDefaultPortForProtocol(protocol: StaticExitProtocol): string {
	return KNOWN_STATIC_EXIT_PROTOCOLS.find((item) => item.value === protocol)?.defaultPort ?? '1080';
}

export function createNextStaticExitProxyEntry(
	existing: readonly StaticExitProxyEntry[],
): StaticExitProxyEntry {
	const usedIds = new Set(existing.map((item) => item.id));
	let seq = existing.length + 1;
	while (usedIds.has(`proxy-${seq}`)) {
		seq += 1;
	}
	const badge = formatStaticExitProxyBadge(existing.length);
	return {
		id: `proxy-${seq}`,
		protocol: 'socks5',
		name: `静态代理 ${badge}`,
		host: '',
		port: '1080',
		username: '',
		password: '',
	};
}

export function createDefaultStaticExitDraft(): StaticExitDraft {
	return {
		enabled: false,
		mode: 'chained',
		proxies: [],
		selectedProxyId: '',
		relayStrategy: 'auto-fastest',
		relayGroup: '',
		scope: 'ai-only',
		customDomains: '',
	};
}

export function isStaticExitMode(value: unknown): value is StaticExitMode {
	return value === 'proxy' || value === 'direct-cn' || value === 'chained';
}

export function isSelectableStaticExitProtocol(value: unknown): value is SelectableStaticExitProtocol {
	return STATIC_EXIT_PROTOCOLS.some((item) => item.value === value);
}

function isStaticExitProtocol(value: unknown): value is StaticExitProtocol {
	return KNOWN_STATIC_EXIT_PROTOCOLS.some((item) => item.value === value);
}

export function isStaticExitRelayStrategy(value: unknown): value is StaticExitRelayStrategy {
	return value === 'auto-fastest' || value === 'follow-current' || value === 'specific-group';
}

export function isStaticExitScope(value: unknown): value is StaticExitScope {
	return value === 'ai-only' || value === 'ai-and-custom' || value === 'all-proxy';
}

function normalizeStaticExitMode(value: unknown): StaticExitMode {
	if (isStaticExitMode(value)) return value;
	if (value === 'direct') return 'proxy';
	return 'chained';
}

function sanitizeProxyEntry(
	raw: unknown,
	index: number,
	usedIds: Set<string>,
): StaticExitProxyEntry {
	const obj = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
	const protocol: StaticExitProtocol = isStaticExitProtocol(obj.protocol)
		? obj.protocol
		: 'socks5';
	let id =
		typeof obj.id === 'string' && obj.id.trim().length > 0
			? obj.id.trim()
			: `proxy-${index + 1}`;
	while (usedIds.has(id)) {
		id = `${id}-${index + 1}`;
	}
	usedIds.add(id);
	return {
		id,
		protocol,
		name: typeof obj.name === 'string' ? obj.name : `静态代理 ${formatStaticExitProxyBadge(index)}`,
		host: typeof obj.host === 'string' ? obj.host : '',
		port: typeof obj.port === 'string' ? obj.port : getDefaultPortForProtocol(protocol),
		username: typeof obj.username === 'string' ? obj.username : '',
		password: typeof obj.password === 'string' ? obj.password : '',
	};
}

export function sanitizeStaticExitDraft(raw: unknown): StaticExitDraft {
	const defaults = createDefaultStaticExitDraft();
	if (!raw || typeof raw !== 'object') return defaults;
	const obj = raw as Record<string, unknown>;

	let proxies: StaticExitProxyEntry[];
	if (Array.isArray(obj.proxies) && obj.proxies.length > 0) {
		const usedIds = new Set<string>();
		proxies = obj.proxies.map((entry, idx) => sanitizeProxyEntry(entry, idx, usedIds));
	} else if (
		typeof obj.protocol === 'string' ||
		typeof obj.name === 'string' ||
		typeof obj.host === 'string' ||
		typeof obj.port === 'string' ||
		typeof obj.username === 'string'
	) {
		// Migrate legacy v1 single-proxy draft cleanly into multi-proxy list.
		const usedIds = new Set<string>();
		const migrated = sanitizeProxyEntry(
			{
				id: 'proxy-1',
				protocol: obj.protocol,
				name: typeof obj.name === 'string' && obj.name.trim() ? obj.name : '静态代理 A',
				host: obj.host,
				port: obj.port,
				username: obj.username,
				password: obj.password,
			},
			0,
			usedIds,
		);
		proxies = [migrated];
	} else {
		proxies = defaults.proxies;
	}

	const rawSelectedId = typeof obj.selectedProxyId === 'string' ? obj.selectedProxyId.trim() : '';
	const selectedProxyId = proxies.some((item) => item.id === rawSelectedId)
		? rawSelectedId
		: (proxies[0]?.id ?? '');

	return {
		enabled: proxies.length > 0 && (typeof obj.enabled === 'boolean' ? obj.enabled : defaults.enabled),
		mode: normalizeStaticExitMode(obj.mode),
		proxies,
		selectedProxyId,
		relayStrategy: isStaticExitRelayStrategy(obj.relayStrategy)
			? obj.relayStrategy
			: defaults.relayStrategy,
		relayGroup: typeof obj.relayGroup === 'string' ? obj.relayGroup : defaults.relayGroup,
		scope: isStaticExitScope(obj.scope) ? obj.scope : defaults.scope,
		customDomains: typeof obj.customDomains === 'string' ? obj.customDomains : defaults.customDomains,
		updatedAtMs:
			typeof obj.updatedAtMs === 'number' && Number.isFinite(obj.updatedAtMs)
				? obj.updatedAtMs
				: undefined,
	};
}

export type PersistedStaticExitProxyEntry = Omit<StaticExitProxyEntry, 'password'>;

export type PersistedStaticExitDraft = Omit<StaticExitDraft, 'proxies'> & {
	proxies: PersistedStaticExitProxyEntry[];
};

export function stripStaticExitDraftSecrets(draft: StaticExitDraft): PersistedStaticExitDraft {
	const sanitized = sanitizeStaticExitDraft(draft);
	return {
		...sanitized,
		proxies: sanitized.proxies.map(({ password: _omittedPassword, ...persisted }) => persisted),
	};
}

export function serializeStaticExitDraftForStorage(draft: StaticExitDraft): string {
	return JSON.stringify(stripStaticExitDraftSecrets(draft));
}

export function parseStaticExitDraftJson(raw: string | null | undefined): StaticExitDraft {
	if (!raw) return createDefaultStaticExitDraft();
	try {
		const sanitized = sanitizeStaticExitDraft(JSON.parse(raw));
		return {
			...sanitized,
			proxies: sanitized.proxies.map((entry) => ({
				...entry,
				password: '',
			})),
		};
	} catch {
		return createDefaultStaticExitDraft();
	}
}

export function formatStaticExitModeLabel(mode: StaticExitMode): string {
	return STATIC_EXIT_MODES.find((item) => item.value === mode)?.label ?? '链式代理';
}

export function formatStaticExitProtocolLabel(protocol: StaticExitProtocol): string {
	return KNOWN_STATIC_EXIT_PROTOCOLS.find((item) => item.value === protocol)?.label ?? 'SOCKS5';
}

export function formatStaticExitRelayLabel(strategy: StaticExitRelayStrategy): string {
	return (
		STATIC_EXIT_RELAY_STRATEGIES.find((item) => item.value === strategy)?.label ?? '自动选择最快节点'
	);
}

export function formatStaticExitScopeLabel(scope: StaticExitScope): string {
	return STATIC_EXIT_SCOPES.find((item) => item.value === scope)?.label ?? '仅 AI 服务';
}

export function formatStaticExitSummary(draft: StaticExitDraft): string {
	if (!draft.enabled || draft.proxies.length === 0) return '未启用';
	if (draft.mode === 'chained') return '链式 · 原型';
	if (draft.mode === 'direct-cn') return '直连 · 原型';
	return '代理 · 原型';
}

export function getSelectedStaticExitProxy(draft: StaticExitDraft): StaticExitProxyEntry | undefined {
	return draft.proxies.find((item) => item.id === draft.selectedProxyId) ?? draft.proxies[0];
}

export function validateStaticExitDraft(
	draft: StaticExitDraft,
): { ok: true } | { ok: false; error: string; invalidProxyId?: string } {
	if (!draft.proxies.length) {
		return { ok: false, error: '请至少保留一条静态代理' };
	}
	for (let idx = 0; idx < draft.proxies.length; idx += 1) {
		const entry = draft.proxies[idx];
		const portText = entry.port.trim();
		if (!portText) continue;
		if (!/^\d{1,5}$/.test(portText)) {
			const label = formatStaticExitProxyName(entry, idx);
			return {
				ok: false,
				error: `${label} 的端口必须是 1 到 65535 之间的整数`,
				invalidProxyId: entry.id,
			};
		}
		const portNum = Number(portText);
		if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
			const label = formatStaticExitProxyName(entry, idx);
			return {
				ok: false,
				error: `${label} 的端口必须是 1 到 65535 之间的整数`,
				invalidProxyId: entry.id,
			};
		}
	}
	return { ok: true };
}

export function buildStaticExitTopology(draft: StaticExitDraft): StaticExitTopology {
	const safeDraft = sanitizeStaticExitDraft(draft);
	const selectedId = safeDraft.selectedProxyId;
	if (safeDraft.proxies.length === 0) {
		return {
			middleLegend: '', isSampleData: true, proxyCount: 0,
			scopeNodes: [], middleNodes: [], proxyNodes: [], edges: [],
		};
	}

	const scopeNodes: StaticExitTopologyNode[] = [
		{
			id: 'scope-ai',
			column: 'scope',
			label: '仅 AI 服务',
			sampleCount: 2,
			active: true,
		},
		{
			id: 'scope-media',
			column: 'scope',
			label: safeDraft.scope === 'ai-and-custom' ? '自定义域名' : '流媒体',
			sampleCount: 1,
			active: safeDraft.scope !== 'ai-only',
		},
		{
			id: 'scope-other',
			column: 'scope',
			label: safeDraft.mode === 'direct-cn' ? '海外代理' : '其他代理',
			sampleCount: 1,
			active: safeDraft.scope === 'all-proxy',
		},
	];

	let middleLegend = '中转';
	let middleNodes: StaticExitTopologyNode[];
	if (safeDraft.mode === 'chained') {
		middleLegend = '中转';
		const groupLabel = safeDraft.relayGroup.trim() || '中转分组';
		middleNodes = [
			{
				id: 'mid-auto',
				column: 'middle',
				label: '自动优选',
				active: safeDraft.relayStrategy === 'auto-fastest',
			},
			{
				id: 'mid-current',
				column: 'middle',
				label: '当前节点',
				active: safeDraft.relayStrategy === 'follow-current',
			},
			{
				id: 'mid-group',
				column: 'middle',
				label: groupLabel,
				active: safeDraft.relayStrategy === 'specific-group',
			},
		];
	} else if (safeDraft.mode === 'direct-cn') {
		middleLegend = '分流';
		middleNodes = [
			{
				id: 'mid-direct-cn',
				column: 'middle',
				label: '海外直转',
				active: true,
			},
			{
				id: 'mid-fallback',
				column: 'middle',
				label: '规则分流',
				active: false,
			},
		];
	} else {
		middleLegend = '转发';
		middleNodes = [
			{
				id: 'mid-proxy',
				column: 'middle',
				label: '代理直转',
				active: true,
			},
			{
				id: 'mid-fallback',
				column: 'middle',
				label: '规则分流',
				active: false,
			},
		];
	}

	// Topology only shows proxy names and flow direction — never server host or port.
	const proxyNodes: StaticExitTopologyNode[] = safeDraft.proxies.map((entry, idx) => ({
		id: entry.id,
		column: 'proxy',
		label: formatStaticExitProxyName(entry, idx),
		active: entry.id === selectedId,
	}));

	const activeMiddle = middleNodes.find((n) => n.active) ?? middleNodes[0];
	const edgeMap = new Map<string, StaticExitTopologyEdge>();
	const addEdge = (fromId: string, toId: string, active: boolean) => {
		const id = `${fromId}->${toId}`;
		const prev = edgeMap.get(id);
		if (prev) {
			if (active) prev.active = true;
			return;
		}
		edgeMap.set(id, { id, fromId, toId, active });
	};

	// Scope -> Middle curves
	if (safeDraft.mode === 'chained') {
		addEdge('scope-ai', 'mid-auto', safeDraft.enabled && activeMiddle.id === 'mid-auto');
		addEdge('scope-ai', 'mid-current', safeDraft.enabled && activeMiddle.id === 'mid-current');
		addEdge(
			'scope-media',
			'mid-group',
			safeDraft.enabled && safeDraft.scope !== 'ai-only' && activeMiddle.id === 'mid-group',
		);
		addEdge(
			'scope-other',
			'mid-group',
			safeDraft.enabled && safeDraft.scope === 'all-proxy' && activeMiddle.id === 'mid-group',
		);
		for (const scopeNode of scopeNodes) {
			if (scopeNode.active) {
				addEdge(scopeNode.id, activeMiddle.id, safeDraft.enabled);
			}
		}
	} else {
		const secondaryMiddle = middleNodes[1] ?? middleNodes[0];
		for (const scopeNode of scopeNodes) {
			if (scopeNode.active) {
				addEdge(scopeNode.id, activeMiddle.id, safeDraft.enabled);
			} else {
				addEdge(scopeNode.id, secondaryMiddle.id, false);
			}
		}
	}

	// Middle -> Proxy curves
	addEdge(activeMiddle.id, selectedId, safeDraft.enabled);
	const otherProxies = proxyNodes.filter((n) => n.id !== selectedId);
	const otherMiddles = middleNodes.filter((n) => n.id !== activeMiddle.id);

	if (otherProxies.length === 0) {
		for (const mid of otherMiddles) {
			addEdge(mid.id, selectedId, false);
		}
	} else {
		otherMiddles.forEach((mid, idx) => {
			if (idx === 0 && otherMiddles.length > 1 && otherProxies.length === 1) {
				addEdge(mid.id, selectedId, false);
			} else {
				const target = otherProxies[idx % otherProxies.length];
				addEdge(mid.id, target.id, false);
			}
		});
		// Ensure every added static proxy is visibly connected in the topology.
		const connectedProxyIds = new Set(Array.from(edgeMap.values()).map((e) => e.toId));
		proxyNodes.forEach((proxyNode, idx) => {
			if (!connectedProxyIds.has(proxyNode.id)) {
				const sourceMiddle = middleNodes[idx % middleNodes.length];
				addEdge(sourceMiddle.id, proxyNode.id, false);
			}
		});
	}

	return {
		middleLegend,
		isSampleData: true,
		proxyCount: proxyNodes.length,
		scopeNodes,
		middleNodes,
		proxyNodes,
		edges: Array.from(edgeMap.values()),
	};
}

function hasAnyStoredPassword(parsed: unknown): boolean {
	if (!parsed || typeof parsed !== 'object') return false;
	const obj = parsed as Record<string, unknown>;
	if ('password' in obj) return true;
	if (Array.isArray(obj.proxies)) {
		return obj.proxies.some(
			(item) => Boolean(item && typeof item === 'object' && 'password' in (item as Record<string, unknown>)),
		);
	}
	return false;
}

function readStoredStaticExitDraft(): StaticExitDraft {
	if (typeof localStorage === 'undefined') {
		return createDefaultStaticExitDraft();
	}
	try {
		const raw = localStorage.getItem(STATIC_EXIT_DRAFT_STORAGE_KEY);
		if (!raw) return createDefaultStaticExitDraft();
		const parsed = JSON.parse(raw) as unknown;
		const sanitized = sanitizeStaticExitDraft(parsed);
		const draft: StaticExitDraft = {
			...sanitized,
			proxies: sanitized.proxies.map((entry) => ({
				...entry,
				password: '',
			})),
		};
		// Scrub any legacy persisted password left in localStorage by older builds.
		if (hasAnyStoredPassword(parsed)) {
			try {
				localStorage.setItem(
					STATIC_EXIT_DRAFT_STORAGE_KEY,
					serializeStaticExitDraftForStorage(draft),
				);
			} catch {
				// Ignore storage cleanup errors
			}
		}
		return draft;
	} catch {
		return createDefaultStaticExitDraft();
	}
}

class StaticExitDraftStore {
	draft = $state<StaticExitDraft>(readStoredStaticExitDraft());

	get summary(): string {
		return formatStaticExitSummary(this.draft);
	}

	save(next: StaticExitDraft): boolean {
		const sanitized = sanitizeStaticExitDraft(next);
		const clean: StaticExitDraft = {
			...sanitized,
			proxies: sanitized.proxies.map((entry) => ({
				...entry,
				name: entry.name.trim(),
				host: entry.host.trim(),
				port: entry.port.trim(),
				username: entry.username.trim(),
			})),
			relayGroup: sanitized.relayGroup.trim(),
			customDomains: sanitized.customDomains.trim(),
			updatedAtMs: Date.now(),
		};
		this.draft = clean;
		if (typeof localStorage === 'undefined') {
			return false;
		}
		try {
			localStorage.setItem(
				STATIC_EXIT_DRAFT_STORAGE_KEY,
				serializeStaticExitDraftForStorage(clean),
			);
			return true;
		} catch {
			return false;
		}
	}

	reset(): void {
		const fresh = createDefaultStaticExitDraft();
		this.draft = fresh;
		if (typeof localStorage !== 'undefined') {
			try {
				localStorage.removeItem(STATIC_EXIT_DRAFT_STORAGE_KEY);
			} catch {
				// Ignore storage errors
			}
		}
	}
}

export const staticExitDraftStore = new StaticExitDraftStore();
