import type { DnsLookupResult } from '$lib/types/diagnostics';
import type { DnsMode } from '$lib/features/mobile-v2/state.svelte';
import type { ProxyMode } from '$lib/types/gui-api';

export type LeakCheckTab = 'dns' | 'proxy';
export type AuditTone = 'ok' | 'info' | 'neutral' | 'warn' | 'risk';

export interface AuditRow {
	id: string;
	label: string;
	value: string;
	tone: AuditTone;
	note?: string;
}

export interface DnsLeakAuditInput {
	isConnected: boolean;
	tunEnabled: boolean;
	systemProxyEnabled: boolean;
	dnsMode: DnsMode;
	dnsHijack: boolean | null;
	remoteDns: string;
	directDns: string;
}

export interface DnsLeakAuditResult {
	overallTone: AuditTone;
	headline: string;
	summary: string;
	needsDnsSettings: boolean;
	rows: AuditRow[];
	risks: string[];
}

export interface ProxyLeakAuditInput {
	isConnected: boolean;
	proxyMode: ProxyMode | null;
	tunEnabled: boolean;
	systemProxyEnabled: boolean;
	excludedBypassCount: number;
}

export interface ProxyLeakAuditResult {
	overallTone: AuditTone;
	headline: string;
	summary: string;
	rows: AuditRow[];
	risks: string[];
}

export interface DnsProbeDomainResult {
	domain: string;
	scopeLabel: string;
	status: 'ok' | 'error';
	addresses: string[];
	hasFakeIp: boolean;
	resolverLabel: string | null;
	outboundLabel: string | null;
	elapsedMs: number | null;
	errorMessage?: string;
}

export type IceAddressKind = 'mdns' | 'private' | 'public' | 'unknown';

export interface IceCandidateRecord {
	address: string;
	candidateType: 'host' | 'srflx' | 'prflx' | 'relay' | 'unknown';
	kind: IceAddressKind;
	protocol: string;
}

export interface ProxyProbeRuntimeInput {
	isLiveBackend: boolean;
	isConnected: boolean;
	proxyMode: ProxyMode | null;
	tunActiveConfirmed: boolean;
	tunEnabled: boolean;
	systemProxyEnabled: boolean;
	processPid?: number | null;
	startedAtUnixMs?: number | null;
	networkGeneration?: number | null;
	activeProfileId?: string | null;
	runtimeContextRevision?: number | null;
}

export interface ProxyProbeRuntimeContext {
	startedConnected: boolean;
	startedRuntimeIdentity: string;
	captureVerified: boolean;
	runtimeContextRevision: number | null;
}

export function buildProxyProbeRuntimeContext(
	input: ProxyProbeRuntimeInput,
): ProxyProbeRuntimeContext {
	const startedConnected = Boolean(input.isLiveBackend && input.isConnected);
	const captureVerified = Boolean(
		startedConnected &&
			input.tunActiveConfirmed &&
			input.proxyMode !== null &&
			input.proxyMode !== 'direct',
	);
	const runtimeContextRevision =
		typeof input.runtimeContextRevision === 'number' &&
		Number.isFinite(input.runtimeContextRevision)
			? input.runtimeContextRevision
			: null;
	const startedRuntimeIdentity = [
		input.isLiveBackend ? 'live' : 'demo',
		input.isConnected ? 'connected' : 'disconnected',
		captureVerified ? 'capture-verified' : 'capture-unverified',
		`mode:${input.proxyMode ?? 'unconfirmed'}`,
		`tun:${input.tunActiveConfirmed ? 'active' : input.tunEnabled ? 'desired' : 'off'}`,
		`sysproxy:${input.systemProxyEnabled ? 'on' : 'off'}`,
		`pid:${input.processPid ?? 'none'}`,
		`started:${input.startedAtUnixMs ?? 'none'}`,
		`netgen:${input.networkGeneration ?? 'none'}`,
		`profile:${input.activeProfileId ?? 'none'}`,
		`rev:${runtimeContextRevision ?? 'none'}`,
	].join('|');

	return {
		startedConnected,
		startedRuntimeIdentity,
		captureVerified,
		runtimeContextRevision,
	};
}

export function isProxyProbeRuntimeConsistent(
	started: ProxyProbeRuntimeContext,
	current: ProxyProbeRuntimeContext,
): boolean {
	return (
		started.startedConnected === current.startedConnected &&
		started.captureVerified === current.captureVerified &&
		started.runtimeContextRevision === current.runtimeContextRevision &&
		started.startedRuntimeIdentity === current.startedRuntimeIdentity
	);
}

export interface WebRtcProbeSummary {
	mdnsHosts: string[];
	privateIps: string[];
	publicIps: string[];
	candidates: IceCandidateRecord[];
	sampledWhileConnected: boolean;
	captureVerified: boolean;
	invalidatedByStateChange: boolean;
	tone: AuditTone;
	headline: string;
	detail: string;
}

export interface WebRtcSummaryOptions {
	isProxyConnected?: boolean;
	captureVerified?: boolean;
	invalidatedByStateChange?: boolean;
	timedOut?: boolean;
}

export const BROWSERLEAKS_URLS = {
	dns: 'https://browserleaks.com/dns',
	webrtc: 'https://browserleaks.com/webrtc',
	ip: 'https://browserleaks.com/ip',
} as const;

export const DNS_PROBE_DOMAINS: ReadonlyArray<{ domain: string; scopeLabel: string }> = [
	{ domain: 'example.com', scopeLabel: '海外代表域名' },
	{ domain: 'baidu.com', scopeLabel: '国内代表域名' },
];

export const WEBRTC_STUN_SERVERS: readonly string[] = [
	'stun:stun.l.google.com:19302',
	'stun:stun.cloudflare.com:3478',
];

export function formatDnsModeLabel(mode: DnsMode): string {
	if (mode === 'fake_ip') return 'Fake-IP';
	if (mode === 'real') return '真实 IP';
	return '已关闭';
}

export function formatProxyModeLabel(mode: ProxyMode | null): string {
	if (mode === null) return '未确认';
	if (mode === 'global') return '全局代理';
	if (mode === 'direct') return '直连模式';
	return '规则分流';
}

export function evaluateDnsLeakAudit(input: DnsLeakAuditInput): DnsLeakAuditResult {
	const risks: string[] = [];
	let needsDnsSettings = false;
	const captureDisabled = input.tunEnabled && input.dnsHijack === false;

	const takeoverLabel = input.tunEnabled
		? 'TUN 虚拟网卡接管'
		: input.systemProxyEnabled
			? '系统代理接管'
			: '未开启接管';
	const takeoverTone: AuditTone =
		input.tunEnabled || input.systemProxyEnabled ? 'neutral' : 'warn';

	if (!input.isConnected) {
		risks.push('应用代理未连接；当前域名解析反映当前系统网络路径。');
	}
	if (!input.tunEnabled && !input.systemProxyEnabled) {
		risks.push('未开启 TUN 或系统代理，应用可能绕过代理直连本地 DNS。');
	}
	if (input.dnsMode === 'disabled') {
		needsDnsSettings = true;
		risks.push('内置 DNS 已关闭，域名解析将直接走系统默认 DNS，存在 DNS 泄漏风险。');
	}
	if (captureDisabled && input.dnsMode !== 'disabled') {
		risks.push('TUN 模式下未开启 DNS 劫持（53 端口），直连 UDP/53 的应用可能绕过内核 DNS。');
	}
	if (input.tunEnabled && input.dnsHijack === null && input.dnsMode !== 'disabled') {
		risks.push('无法确认 VPN 内的 DNS 接管状态。');
	}
	const remoteDnsDisplay = input.remoteDns.trim();
	if (input.dnsMode !== 'disabled' && !remoteDnsDisplay) {
		needsDnsSettings = true;
		risks.push('未配置远程 DNS 上游地址，请前往 DNS 设置检查上游服务器。');
	}

	const dnsModeTone: AuditTone = input.dnsMode === 'disabled' ? 'risk' : 'neutral';
	const hijackTone: AuditTone =
		input.dnsMode === 'disabled'
			? 'neutral'
			: input.dnsHijack
				? 'neutral'
				: captureDisabled
					? 'risk'
					: 'warn';

	const rows: AuditRow[] = [
		{
			id: 'connection',
			label: '连接状态',
			value: input.isConnected ? '已连接' : '未连接',
			tone: input.isConnected ? 'neutral' : 'risk',
		},
		{
			id: 'takeover',
			label: '流量接管',
			value: takeoverLabel,
			tone: takeoverTone,
		},
		{
			id: 'dns-mode',
			label: 'DNS 模式',
			value: formatDnsModeLabel(input.dnsMode),
			tone: dnsModeTone,
		},
		{
			id: 'dns-hijack',
			label: 'DNS 劫持（53 端口）',
			value: input.dnsHijack === null ? '未确认' : input.dnsHijack ? '已开启' : '未开启',
			tone: hijackTone,
		},
		{
			id: 'remote-dns',
			label: '远程上游 DNS',
			value: remoteDnsDisplay || '未配置',
			tone: remoteDnsDisplay ? 'neutral' : 'warn',
		},
		{
			id: 'direct-dns',
			label: '直连上游 DNS',
			value: input.directDns.trim() || '跟随默认',
			tone: 'neutral',
		},
	];

	const hasRisk =
		!input.isConnected ||
		input.dnsMode === 'disabled' ||
		captureDisabled;
	const overallTone: AuditTone = hasRisk ? 'risk' : risks.length > 0 ? 'warn' : 'ok';

	const headline = !input.isConnected
		? '配置检查：未连接代理'
		: input.dnsMode === 'disabled'
			? '配置检查：内置 DNS 已关闭'
			: captureDisabled
				? '配置检查：TUN 下未开启 DNS 劫持'
				: risks.length > 0
					? '配置检查：存在潜在绕过项'
					: '配置检查：防泄漏项已就绪';

	const summary =
		risks.length > 0 ? risks[0] : '请结合下方解析结果与第三方复验确认。';

	return {
		overallTone,
		headline,
		summary,
		needsDnsSettings,
		rows,
		risks,
	};
}

export function evaluateProxyLeakAudit(input: ProxyLeakAuditInput): ProxyLeakAuditResult {
	const risks: string[] = [];

	if (!input.isConnected) {
		risks.push('应用代理未连接；结果反映当前系统网络路径，非本应用代理出口。');
	}
	if (input.isConnected && input.proxyMode === null) {
		risks.push('当前代理模式未确认，请先刷新状态或重新确认代理模式。');
	}
	if (input.isConnected && input.proxyMode === 'direct') {
		risks.push('当前处于「直连模式」，代理节点不会接管流量。');
	}
	if (!input.tunEnabled && !input.systemProxyEnabled) {
		risks.push('未开启 TUN 或系统代理，仅显式配置本地混合端口的应用会走代理。');
	}
	if (input.excludedBypassCount > 0) {
		risks.push(
			`已设置 ${input.excludedBypassCount} 个分应用绕过项，这些应用的请求会直接走本机网络。`,
		);
	}

	const takeoverLabel = input.tunEnabled
		? 'TUN 全流量接管'
		: input.systemProxyEnabled
			? '系统代理接管'
			: '未开启接管';
	const takeoverTone: AuditTone =
		input.tunEnabled || input.systemProxyEnabled ? 'neutral' : 'warn';

	const rows: AuditRow[] = [
		{
			id: 'connection',
			label: '连接状态',
			value: input.isConnected ? '已连接' : '未连接',
			tone: input.isConnected ? 'neutral' : 'risk',
		},
		{
			id: 'proxy-mode',
			label: '代理模式',
			value: formatProxyModeLabel(input.proxyMode),
			tone: input.proxyMode === 'direct' || input.proxyMode === null ? 'warn' : 'neutral',
		},
		{
			id: 'takeover',
			label: '接管方式',
			value: takeoverLabel,
			tone: takeoverTone,
		},
		{
			id: 'bypass-count',
			label: '分应用绕过',
			value: input.excludedBypassCount > 0 ? `${input.excludedBypassCount} 个应用直连` : '未排除应用',
			tone: input.excludedBypassCount > 0 ? 'warn' : 'neutral',
		},
	];

	const overallTone: AuditTone = !input.isConnected
		? 'risk'
		: input.proxyMode === null ||
			  input.proxyMode === 'direct' ||
			  (!input.tunEnabled && !input.systemProxyEnabled)
			? 'warn'
			: input.excludedBypassCount > 0
				? 'info'
				: 'ok';

	const headline = !input.isConnected
		? '配置检查：代理未连接'
		: input.proxyMode === null
			? '配置检查：代理模式未确认'
			: input.proxyMode === 'direct'
				? '配置检查：当前为直连模式'
				: !input.tunEnabled && !input.systemProxyEnabled
					? '配置检查：未开启流量接管'
					: '配置检查：代理接管已就绪';

	const summary =
		risks.length > 0
			? risks[0]
			: input.proxyMode === 'global'
				? '全局代理已就绪，请结合下方出口 IP 与 WebRTC 核对。'
				: '规则分流下国内流量仍直连，请核对下方出口 IP 与 WebRTC。';

	return {
		overallTone,
		headline,
		summary,
		rows,
		risks,
	};
}

export function isFakeIpAddress(ip: string): boolean {
	const trimmed = ip.trim().toLowerCase();
	if (!trimmed) return false;
	const v4Match = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(trimmed);
	if (v4Match) {
		const a = Number(v4Match[1]);
		const b = Number(v4Match[2]);
		return a === 198 && (b === 18 || b === 19);
	}
	return trimmed.startsWith('fd00:') || trimmed.startsWith('fc00:');
}

export function extractDnsLookupAddresses(result: DnsLookupResult | null | undefined): string[] {
	if (!result || typeof result !== 'object') return [];
	const out: string[] = [];
	const seen = new Set<string>();
	const push = (raw: unknown) => {
		if (typeof raw !== 'string') return;
		const trimmed = raw.trim();
		if (!trimmed || seen.has(trimmed)) return;
		seen.add(trimmed);
		out.push(trimmed);
	};

	if (Array.isArray(result.resolved_addresses)) {
		for (const addr of result.resolved_addresses) push(addr);
	}
	for (const list of [result.answers, result.records, result.results]) {
		if (!Array.isArray(list)) continue;
		for (const item of list) {
			if (!item || typeof item !== 'object') continue;
			push(item.value ?? item.data);
		}
	}
	return out;
}

export function summarizeDnsLookupResult(
	domain: string,
	scopeLabel: string,
	result: DnsLookupResult,
	fallbackElapsedMs?: number,
): DnsProbeDomainResult {
	if (typeof result.error === 'string' && result.error.trim()) {
		return {
			domain,
			scopeLabel,
			status: 'error',
			addresses: [],
			hasFakeIp: false,
			resolverLabel: null,
			outboundLabel: null,
			elapsedMs: typeof result.elapsedMs === 'number' ? Math.round(result.elapsedMs) : (fallbackElapsedMs ?? null),
			errorMessage: result.error.trim(),
		};
	}

	const addresses = extractDnsLookupAddresses(result);
	const hasFakeIp = addresses.some((addr) => isFakeIpAddress(addr));

	const succeededAttempt = Array.isArray(result.attempts)
		? result.attempts.find((a) => a && a.success) ?? result.attempts[0]
		: undefined;
	const resolverLabel =
		succeededAttempt?.server_tag ||
		result.server ||
		result.resolver ||
		result.query_role ||
		null;
	const outboundLabel = succeededAttempt?.outbound || null;
	const elapsedMs =
		typeof result.elapsedMs === 'number' && Number.isFinite(result.elapsedMs)
			? Math.round(result.elapsedMs)
			: fallbackElapsedMs !== undefined
				? Math.round(fallbackElapsedMs)
				: null;

	return {
		domain,
		scopeLabel,
		status: 'ok',
		addresses,
		hasFakeIp,
		resolverLabel,
		outboundLabel,
		elapsedMs,
	};
}

export function summarizeDiagnosticsPayload(raw: unknown): string | null {
	if (!raw || typeof raw !== 'object') return null;
	const obj = raw as Record<string, unknown>;
	const parts: string[] = [];
	const dns = obj.dns && typeof obj.dns === 'object' ? (obj.dns as Record<string, unknown>) : null;
	if (dns) {
		if (typeof dns.mode === 'string' && dns.mode.trim()) {
			parts.push(`内核 DNS 模式：${dns.mode.trim()}`);
		}
		if (typeof dns.enabled === 'boolean') {
			parts.push(`内核 DNS：${dns.enabled ? '已启用' : '未启用'}`);
		}
	}
	if (typeof obj.status === 'string' && obj.status.trim()) {
		parts.push(`诊断状态：${obj.status.trim()}`);
	}
	if (typeof obj.engine_version === 'string' && obj.engine_version.trim()) {
		parts.push(`内核版本：${obj.engine_version.trim()}`);
	}
	if (parts.length > 0) return parts.join(' · ');
	const keys = Object.keys(obj);
	return keys.length > 0 ? `已获取内核诊断快照（${keys.length} 项字段）` : null;
}

export function classifyIceAddress(address: string): IceAddressKind {
	const clean = address.trim().toLowerCase().replace(/^\[|\]$/g, '');
	if (!clean) return 'unknown';
	if (clean.endsWith('.local')) return 'mdns';

	const v4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(clean);
	if (v4) {
		const a = Number(v4[1]);
		const b = Number(v4[2]);
		const c = Number(v4[3]);
		const d = Number(v4[4]);
		if (a > 255 || b > 255 || c > 255 || d > 255) return 'unknown';
		if (
			a === 0 ||
			a === 10 ||
			a === 127 ||
			(a === 169 && b === 254) ||
			(a === 172 && b >= 16 && b <= 31) ||
			(a === 192 && b === 168) ||
			(a === 100 && b >= 64 && b <= 127)
		) {
			return 'private';
		}
		return 'public';
	}

	if (clean.includes(':')) {
		if (
			clean === '::1' ||
			clean === '::' ||
			clean.startsWith('fe80:') ||
			clean.startsWith('fc') ||
			clean.startsWith('fd')
		) {
			return 'private';
		}
		return 'public';
	}

	return 'unknown';
}

export function parseIceCandidateLine(candidateLine: string): IceCandidateRecord | null {
	const trimmed = candidateLine.trim();
	if (!trimmed) return null;
	// Standard RFC 5245 / 8839 SDP candidate line:
	// candidate:<foundation> <component> <protocol> <priority> <address> <port> typ <type> ...
	const match =
		/candidate:\S+\s+\d+\s+(\S+)\s+\d+\s+(\S+)\s+\d+\s+typ\s+(host|srflx|prflx|relay)/i.exec(
			trimmed,
		);
	if (!match) return null;
	const protocol = match[1].toLowerCase();
	const address = match[2].replace(/^\[|\]$/g, '');
	const candidateType = match[3].toLowerCase() as IceCandidateRecord['candidateType'];
	return {
		address,
		candidateType,
		kind: classifyIceAddress(address),
		protocol,
	};
}

export function summarizeWebRtcCandidates(
	candidates: readonly IceCandidateRecord[],
	probedExitIp?: string | null,
	options?: WebRtcSummaryOptions,
): WebRtcProbeSummary {
	const isProxyConnected = options?.isProxyConnected ?? true;
	const captureVerified = Boolean(isProxyConnected && options?.captureVerified === true);
	const invalidatedByStateChange = options?.invalidatedByStateChange === true;
	const timedOut = options?.timedOut ?? false;
	const mdnsSet = new Set<string>();
	const privateSet = new Set<string>();
	const publicSet = new Set<string>();
	const deduped: IceCandidateRecord[] = [];
	const seenKey = new Set<string>();

	for (const item of candidates) {
		const key = `${item.candidateType}:${item.address}`;
		if (!seenKey.has(key)) {
			seenKey.add(key);
			deduped.push(item);
		}
		if (item.kind === 'mdns') {
			mdnsSet.add(item.address);
		} else if (item.kind === 'private') {
			privateSet.add(item.address);
		} else if (item.kind === 'public') {
			publicSet.add(item.address);
		}
	}

	const mdnsHosts = [...mdnsSet];
	const privateIps = [...privateSet];
	const publicIps = [...publicSet];
	const cleanSystemExitIp = probedExitIp?.trim() || '';
	const cleanVerifiedExitIp = captureVerified ? cleanSystemExitIp : '';

	const hasVerifiedExitMismatch =
		Boolean(cleanVerifiedExitIp) && publicIps.some((ip) => ip !== cleanVerifiedExitIp);

	let tone: AuditTone = 'neutral';
	let headline = timedOut ? '探测超时' : '未获取到 ICE 候选';
	let detail = timedOut
		? '等待 ICE 候选超时，未返回任何候选；可能受网络、代理策略或 WebView 限制，不代表未暴露。'
		: '可能已被系统或代理策略阻止，也可能是当前环境未返回候选。';

	if (invalidatedByStateChange) {
		tone = 'warn';
		headline = '探测期间连接状态已变化，请重新检测';
		detail =
			'本轮探测过程中代理连接或流量接管状态发生切换，已作废本轮对比结果，请重新检测获取一致样本。';
	} else if (!isProxyConnected && deduped.length > 0) {
		tone = 'neutral';
		headline = '应用代理未连接（当前系统网络路径）';
		const parts: string[] = [];
		if (publicIps.length > 0) parts.push(`公网反射 IP（${publicIps.join('、')}）`);
		if (privateIps.length > 0) parts.push(`局域网私网 IP（${privateIps.join('、')}）`);
		if (mdnsHosts.length > 0) parts.push(`${mdnsHosts.length} 条 mDNS 匿名候选`);
		const observed = parts.length > 0 ? `已采集 ${parts.join('、')}` : '已采集非 IP 候选记录';
		detail = `应用代理未连接；结果反映当前系统网络路径（${observed}），不代表本应用代理出口结果${timedOut ? '（探测已超时，结果可能不完整）' : ''}。`;
	} else if (!captureVerified && deduped.length > 0) {
		headline = '系统网络路径出口对比（未确认由应用代理接管）';
		const privateSuffix =
			privateIps.length > 0 ? `；同时采集到局域网私网 IP（${privateIps.join('、')}）` : '';
		const timeoutSuffix = timedOut ? '（探测已超时，结果可能不完整）' : '';
		if (publicIps.length > 0 && cleanSystemExitIp && publicIps.some((ip) => ip !== cleanSystemExitIp)) {
			tone = 'warn';
			detail = `当前未确认 TUN 全流量接管，系统网络出口（${cleanSystemExitIp}）与 WebRTC 公网候选（${publicIps.join('、')}）不一致${privateSuffix}；请开启并确认 TUN 接管后重新检测${timeoutSuffix}。`;
		} else if (publicIps.length > 0 && cleanSystemExitIp) {
			tone = privateIps.length > 0 ? 'warn' : 'neutral';
			detail = `出口 IP 与 WebRTC 公网反射 IP 均为 ${publicIps.join('、')}，但当前未确认应用代理接管系统网络路径，无法据此判定是否绕过${privateSuffix}${timeoutSuffix}。`;
		} else if (publicIps.length > 0) {
			tone = 'warn';
			detail = `已采集公网反射 IP（${publicIps.join('、')}），但当前未确认应用代理接管系统网络路径${privateSuffix}，请确认接管后重新检测${timeoutSuffix}。`;
		} else if (privateIps.length > 0) {
			tone = 'warn';
			detail = `未采集到公网反射 IP，但 host 候选包含局域网私网地址（${privateIps.join('、')}）；当前未确认应用代理接管系统网络路径${timeoutSuffix}。`;
		} else if (mdnsHosts.length > 0) {
			tone = 'neutral';
			detail = `仅采集到 ${mdnsHosts.length} 条 mDNS (.local) 匿名候选，但当前未确认应用代理接管系统网络路径，不作为代理防泄漏通过依据${timeoutSuffix}。`;
		} else {
			tone = 'neutral';
			detail = `已收到非 IP 候选记录，但当前未确认应用代理接管系统网络路径，建议开启并确认 TUN 接管后重测${timeoutSuffix}。`;
		}
	} else if (hasVerifiedExitMismatch) {
		tone = 'risk';
		headline = 'WebRTC 公网 IP 与代理出口不一致';
		detail = `WebRTC 返回 ${publicIps.join('、')}，与探测出口 ${cleanVerifiedExitIp} 不同，可能存在 UDP/STUN 绕过代理泄漏。`;
	} else if (
		publicIps.length > 0 &&
		cleanVerifiedExitIp &&
		publicIps.every((ip) => ip === cleanVerifiedExitIp)
	) {
		tone = privateIps.length > 0 ? 'warn' : timedOut ? 'neutral' : 'ok';
		headline =
			privateIps.length > 0
				? '公网 IP 与出口一致，但暴露了局域网私网 IP'
				: 'WebRTC 公网候选与当前代理出口一致';
		detail =
			privateIps.length > 0
				? `公网反射 IP（${publicIps.join('、')}）与出口一致；同时采集到局域网私网地址（${privateIps.join('、')}）。`
				: `公网反射 IP（${publicIps.join('、')}）与代理出口 IP 匹配，未发现绕过${timedOut ? '（探测已超时，候选可能不完整）' : ''}。`;
	} else if (publicIps.length > 0) {
		tone = 'warn';
		headline = `采集到 ${publicIps.length} 个公网反射 IP 候选`;
		detail = `WebRTC 通过 STUN 返回了公网 IP（${publicIps.join('、')}），请与代理出口 IP 对比确认是否属于节点出口。`;
	} else if (privateIps.length > 0) {
		tone = 'warn';
		headline = `暴露 ${privateIps.length} 个局域网私网 IP`;
		detail = `未采集到公网反射 IP，但 host 候选包含局域网地址（${privateIps.join('、')}）${timedOut ? '（探测已超时，结果可能不完整）' : ''}。`;
	} else if (mdnsHosts.length > 0) {
		tone = timedOut ? 'neutral' : 'ok';
		headline = timedOut ? '仅采集到 mDNS 匿名候选（探测超时）' : '仅采集到 mDNS 匿名候选';
		detail = timedOut
			? `超时前仅收到 ${mdnsHosts.length} 个 mDNS (.local) 匿名候选，未能完成全部 STUN 探测，建议在系统浏览器复验。`
			: `仅返回 ${mdnsHosts.length} 个 mDNS (.local) 匿名候选，未暴露局域网或公网真实 IP。`;
	} else if (deduped.length > 0) {
		tone = 'neutral';
		headline = '未获取到可识别 IP 候选';
		detail = '已收到非 IP 候选记录，建议通过下方 BrowserLeaks 在系统浏览器复验。';
	}

	return {
		mdnsHosts,
		privateIps,
		publicIps,
		candidates: deduped,
		sampledWhileConnected: isProxyConnected,
		captureVerified,
		invalidatedByStateChange,
		tone,
		headline,
		detail,
	};
}
