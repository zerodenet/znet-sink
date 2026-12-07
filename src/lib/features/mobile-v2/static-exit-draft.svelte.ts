export const STATIC_EXIT_DRAFT_STORAGE_KEY = 'zero.mobile.staticExitDraft.v1';

export type StaticExitMode = 'chained' | 'direct';
export type StaticExitProtocol = 'socks5' | 'http' | 'shadowsocks' | 'trojan';
export type StaticExitRelayStrategy = 'follow-current' | 'auto-fastest' | 'specific-group';
export type StaticExitScope = 'ai-only' | 'ai-and-custom' | 'all-proxy';

export interface StaticExitDraft {
	enabled: boolean;
	mode: StaticExitMode;
	protocol: StaticExitProtocol;
	name: string;
	host: string;
	port: string;
	username: string;
	password: string;
	relayStrategy: StaticExitRelayStrategy;
	relayGroup: string;
	scope: StaticExitScope;
	customDomains: string;
	updatedAtMs?: number;
}

export interface StaticExitProtocolOption {
	value: StaticExitProtocol;
	label: string;
}

export const STATIC_EXIT_PROTOCOLS: readonly StaticExitProtocolOption[] = [
	{ value: 'socks5', label: 'SOCKS5' },
	{ value: 'http', label: 'HTTP(S)' },
	{ value: 'shadowsocks', label: 'Shadowsocks' },
	{ value: 'trojan', label: 'Trojan' },
];

export interface StaticExitSamplePreset {
	id: 'us-residential-socks5' | 'jp-residential-http';
	buttonLabel: string;
	patch: Pick<StaticExitDraft, 'protocol' | 'name' | 'host' | 'port' | 'username' | 'password'>;
}

export const STATIC_EXIT_SAMPLES: readonly StaticExitSamplePreset[] = [
	{
		id: 'us-residential-socks5',
		buttonLabel: '美国住宅',
		patch: {
			protocol: 'socks5',
			name: '🇺🇸 美国住宅 SOCKS5',
			host: '198.51.100.24',
			port: '1080',
			username: 'res_us_demo',
			password: 'demo-pass-2026',
		},
	},
	{
		id: 'jp-residential-http',
		buttonLabel: '日本家宽',
		patch: {
			protocol: 'http',
			name: '🇯🇵 日本家宽 HTTP',
			host: '203.0.113.88',
			port: '8080',
			username: 'res_jp_demo',
			password: 'demo-pass-2026',
		},
	},
];

export function createDefaultStaticExitDraft(): StaticExitDraft {
	return {
		enabled: false,
		mode: 'chained',
		protocol: 'socks5',
		name: '',
		host: '',
		port: '1080',
		username: '',
		password: '',
		relayStrategy: 'auto-fastest',
		relayGroup: '',
		scope: 'ai-only',
		customDomains: '',
	};
}

function isStaticExitMode(value: unknown): value is StaticExitMode {
	return value === 'chained' || value === 'direct';
}

function isStaticExitProtocol(value: unknown): value is StaticExitProtocol {
	return value === 'socks5' || value === 'http' || value === 'shadowsocks' || value === 'trojan';
}

function isStaticExitRelayStrategy(value: unknown): value is StaticExitRelayStrategy {
	return value === 'follow-current' || value === 'auto-fastest' || value === 'specific-group';
}

function isStaticExitScope(value: unknown): value is StaticExitScope {
	return value === 'ai-only' || value === 'ai-and-custom' || value === 'all-proxy';
}

export function sanitizeStaticExitDraft(raw: unknown): StaticExitDraft {
	const defaults = createDefaultStaticExitDraft();
	if (!raw || typeof raw !== 'object') return defaults;
	const obj = raw as Record<string, unknown>;
	return {
		enabled: typeof obj.enabled === 'boolean' ? obj.enabled : defaults.enabled,
		mode: isStaticExitMode(obj.mode) ? obj.mode : defaults.mode,
		protocol: isStaticExitProtocol(obj.protocol) ? obj.protocol : defaults.protocol,
		name: typeof obj.name === 'string' ? obj.name : defaults.name,
		host: typeof obj.host === 'string' ? obj.host : defaults.host,
		port: typeof obj.port === 'string' ? obj.port : defaults.port,
		username: typeof obj.username === 'string' ? obj.username : defaults.username,
		password: typeof obj.password === 'string' ? obj.password : defaults.password,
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

export type PersistedStaticExitDraft = Omit<StaticExitDraft, 'password'>;

export function stripStaticExitDraftSecrets(draft: StaticExitDraft): PersistedStaticExitDraft {
	const { password: _omittedPassword, ...persisted } = sanitizeStaticExitDraft(draft);
	return persisted;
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
			password: '',
		};
	} catch {
		return createDefaultStaticExitDraft();
	}
}

export function formatStaticExitProtocolLabel(protocol: StaticExitProtocol): string {
	return STATIC_EXIT_PROTOCOLS.find((item) => item.value === protocol)?.label ?? 'SOCKS5';
}

export function formatStaticExitSummary(draft: StaticExitDraft): string {
	if (!draft.enabled) return '未启用';
	return draft.mode === 'chained' ? '链式 · 原型' : '直连 · 原型';
}

export function buildStaticExitChainPreview(
	draft: StaticExitDraft,
	currentNodeLabel?: string | null,
): string[] {
	const trimmedName = draft.name.trim();
	const trimmedHost = draft.host.trim();
	const protoLabel = formatStaticExitProtocolLabel(draft.protocol);
	const landingLabel =
		trimmedName || (trimmedHost ? `${protoLabel} · ${trimmedHost}` : `静态家宽（${protoLabel}）`);

	if (draft.mode === 'direct') {
		return ['本机', landingLabel];
	}

	let relayLabel = '中转节点（自动优选）';
	if (draft.relayStrategy === 'follow-current') {
		const cleanNode = currentNodeLabel?.trim();
		relayLabel = cleanNode ? `当前节点（${cleanNode}）` : '当前已选节点';
	} else if (draft.relayStrategy === 'specific-group') {
		const cleanGroup = draft.relayGroup.trim();
		relayLabel = cleanGroup ? `中转分组（${cleanGroup}）` : '指定中转分组';
	}

	return ['本机', relayLabel, landingLabel];
}

export function validateStaticExitDraft(
	draft: StaticExitDraft,
): { ok: true } | { ok: false; error: string } {
	const portText = draft.port.trim();
	if (portText) {
		if (!/^\d{1,5}$/.test(portText)) {
			return { ok: false, error: '端口必须是 1 到 65535 之间的整数' };
		}
		const portNum = Number(portText);
		if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
			return { ok: false, error: '端口必须是 1 到 65535 之间的整数' };
		}
	}
	return { ok: true };
}

function readStoredStaticExitDraft(): StaticExitDraft {
	if (typeof localStorage === 'undefined') {
		return createDefaultStaticExitDraft();
	}
	try {
		const raw = localStorage.getItem(STATIC_EXIT_DRAFT_STORAGE_KEY);
		if (!raw) return createDefaultStaticExitDraft();
		const parsed = JSON.parse(raw) as unknown;
		const draft: StaticExitDraft = {
			...sanitizeStaticExitDraft(parsed),
			password: '',
		};
		// Scrub any legacy persisted password left in localStorage by older builds.
		if (parsed && typeof parsed === 'object' && 'password' in (parsed as Record<string, unknown>)) {
			try {
				localStorage.setItem(STATIC_EXIT_DRAFT_STORAGE_KEY, serializeStaticExitDraftForStorage(draft));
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
		const clean: StaticExitDraft = {
			...sanitizeStaticExitDraft(next),
			name: next.name.trim(),
			host: next.host.trim(),
			port: next.port.trim(),
			username: next.username.trim(),
			relayGroup: next.relayGroup.trim(),
			customDomains: next.customDomains.trim(),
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
