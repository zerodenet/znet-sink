<script lang="ts">
	import { onDestroy, onMount, untrack } from 'svelte';
	import {
		AlertTriangle,
		ArrowUpRight,
		CheckCircle2,
		Globe,
		Info,
		Radio,
		RotateCw,
		ShieldAlert,
		ShieldCheck,
		SlidersHorizontal,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import { guiDnsLookup } from '$lib/features/dns/client';
	import {
		getGuiDiagnostics,
		guiNetworkProbe,
		type NetworkProbeResult,
	} from '$lib/services/core';
	import { guiState } from '$lib/services/gui-state.svelte';
	import { openExternalUrl } from '$lib/services/platform';
	import {
		formatMobileErrorMessage,
		mobileApp,
	} from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		BROWSERLEAKS_URLS,
		DNS_PROBE_DOMAINS,
		WEBRTC_STUN_SERVERS,
		buildProxyProbeRuntimeContext,
		evaluateDnsLeakAudit,
		evaluateProxyLeakAudit,
		isProxyProbeRuntimeConsistent,
		parseIceCandidateLine,
		summarizeDiagnosticsPayload,
		summarizeDnsLookupResult,
		summarizeWebRtcCandidates,
		type AuditRow,
		type AuditTone,
		type DnsProbeDomainResult,
		type IceCandidateRecord,
		type LeakCheckTab,
		type ProxyProbeRuntimeContext,
	} from '$lib/features/mobile-v2/leak-check';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let {
		initialTab = 'dns',
	}: {
		initialTab?: string;
	} = $props();

	function normalizeTab(raw: string | undefined): LeakCheckTab {
		return raw === 'proxy' ? 'proxy' : 'dns';
	}

	let activeTab = $state<LeakCheckTab>('dns');
	let lastInitialTabProp = $state<string | undefined>(undefined);
	let bodyScrolled = $state(false);

	$effect(() => {
		if (initialTab !== lastInitialTabProp) {
			lastInitialTabProp = initialTab;
			activeTab = normalizeTab(initialTab);
		}
	});

	const isDemoPreview = $derived(!mobileApp.isLiveBackend);

	// ── Real-time configuration & takeover audits ───────────────────────
	const dnsAudit = $derived(
		evaluateDnsLeakAudit({
			isConnected: mobileApp.isConnected,
			tunEnabled: mobileApp.tunEnabled,
			systemProxyEnabled: mobileApp.systemProxyEnabled,
			dnsMode: mobileApp.dnsMode,
			dnsHijack: mobileApp.dnsHijack,
			remoteDns: mobileApp.remoteDns,
			directDns: mobileApp.directDns,
		}),
	);

	const proxyAudit = $derived(
		evaluateProxyLeakAudit({
			isConnected: mobileApp.isConnected,
			proxyMode: mobileApp.proxyMode,
			tunEnabled: mobileApp.tunEnabled,
			systemProxyEnabled: mobileApp.systemProxyEnabled,
			excludedBypassCount: mobileApp.excludedBypassCount,
		}),
	);

	const dnsSummaryCard = $derived(
		isDemoPreview
			? {
					tone: 'neutral' as AuditTone,
					headline: '当前为演示预览',
					summary: '当前为演示数据，接入内核并连接后才能执行真实核对。',
				}
			: {
					tone: dnsAudit.overallTone,
					headline: dnsAudit.headline,
					summary: dnsAudit.summary,
				},
	);

	const proxySummaryCard = $derived(
		isDemoPreview
			? {
					tone: 'neutral' as AuditTone,
					headline: '当前为演示预览',
					summary: '当前为演示数据，接入内核并连接后才能执行真实核对。',
				}
			: {
					tone: proxyAudit.overallTone,
					headline: proxyAudit.headline,
					summary: proxyAudit.summary,
				},
	);

	// ── DNS live lookup probe state ─────────────────────────────────────
	type ProbePhase = 'idle' | 'running' | 'done' | 'error' | 'blocked' | 'invalidated';

	let dnsProbePhase = $state<ProbePhase>('idle');
	let dnsProbeResults = $state<DnsProbeDomainResult[]>([]);
	let dnsDiagnosticsNote = $state<string | null>(null);
	let dnsProbeError = $state<string | null>(null);
	let dnsProbeCheckedAt = $state<string | null>(null);

	// ── Proxy exit IP probe state ───────────────────────────────────────
	interface ExitIpProbeSample {
		runSeq: number;
		probe: NetworkProbeResult;
		sampledWhileConnected: boolean;
		captureVerified: boolean;
		startedRuntimeIdentity: string;
		isDemoSample: boolean;
	}

	let ipProbePhase = $state<ProbePhase>('idle');
	let ipProbeResult = $state<ExitIpProbeSample | null>(null);
	let ipProbeElapsedMs = $state<number | null>(null);
	let ipProbeError = $state<string | null>(null);
	let ipProbeCheckedAt = $state<string | null>(null);

	// ── WebRTC ICE leak probe state ─────────────────────────────────────
	type WebRtcPhase =
		| 'idle'
		| 'running'
		| 'demo'
		| 'sampled'
		| 'empty'
		| 'timeout'
		| 'error'
		| 'unsupported'
		| 'invalidated';

	type WebRtcProbeOutcome =
		| { status: 'sampled'; candidates: IceCandidateRecord[]; timedOut: boolean }
		| { status: 'empty' }
		| { status: 'timeout' }
		| { status: 'error'; message: string }
		| { status: 'cancelled' };

	interface WebRtcProbeSample {
		runSeq: number;
		candidates: IceCandidateRecord[];
		timedOut: boolean;
		sampledWhileConnected: boolean;
		captureVerified: boolean;
		startedRuntimeIdentity: string;
	}

	let webrtcPhase = $state<WebRtcPhase>('idle');
	let webrtcSample = $state<WebRtcProbeSample | null>(null);
	let webrtcElapsedMs = $state<number | null>(null);
	let webrtcError = $state<string | null>(null);
	let activeProxyRunSeq = $state(0);
	let activeProxyRunContext = $state.raw<ProxyProbeRuntimeContext | null>(null);
	let invalidatedProxyRunSeq = $state<number | null>(null);

	const exitIpLoading = $derived(ipProbePhase === 'running');
	const webRtcLoading = $derived(webrtcPhase === 'running');

	const ipSampledWhileDisconnected = $derived(
		Boolean(ipProbeResult && !ipProbeResult.isDemoSample && !ipProbeResult.sampledWhileConnected),
	);

	const ipSampledWithoutVerifiedCapture = $derived(
		Boolean(
			ipProbeResult &&
				!ipProbeResult.isDemoSample &&
				ipProbeResult.sampledWhileConnected &&
				!ipProbeResult.captureVerified,
		),
	);

	const proxyRunInvalidated = $derived(
		invalidatedProxyRunSeq !== null && invalidatedProxyRunSeq === activeProxyRunSeq,
	);

	const webrtcSummary = $derived(
		summarizeWebRtcCandidates(
			webrtcSample?.candidates ?? [],
			!proxyRunInvalidated &&
				ipProbePhase === 'done' &&
				ipProbeResult &&
				!ipProbeResult.isDemoSample &&
				ipProbeResult.sampledWhileConnected &&
				webrtcSample?.sampledWhileConnected &&
				ipProbeResult.captureVerified === webrtcSample.captureVerified &&
				ipProbeResult.startedRuntimeIdentity === webrtcSample.startedRuntimeIdentity &&
				ipProbeResult.runSeq === webrtcSample.runSeq
				? ipProbeResult.probe.ip
				: null,
			{
				isProxyConnected: webrtcSample?.sampledWhileConnected ?? false,
				captureVerified: webrtcSample?.captureVerified ?? false,
				invalidatedByStateChange: proxyRunInvalidated || webrtcPhase === 'invalidated',
				timedOut: webrtcSample?.timedOut ?? false,
			},
		),
	);

	const effectiveWebRtcTone = $derived<AuditTone>(
		isDemoPreview && webrtcSummary.tone === 'ok' ? 'neutral' : webrtcSummary.tone,
	);

	const isBusy = $derived(
		dnsProbePhase === 'running' || exitIpLoading || webRtcLoading,
	);

	const currentTabHasRun = $derived(
		activeTab === 'dns'
			? dnsProbePhase !== 'idle'
			: ipProbePhase !== 'idle' || webrtcPhase !== 'idle',
	);

	const currentTabTriggerLabel = $derived(
		isBusy ? '检测中…' : currentTabHasRun ? '重新检测' : '开始检测',
	);

	let mounted = true;
	let dnsRunSeq = 0;
	let proxyRunSeq = 0;
	let activePeerConnection: RTCPeerConnection | null = null;
	let activeWebRtcTimer: ReturnType<typeof setTimeout> | null = null;
	let activeWebRtcSettle: ((outcome: WebRtcProbeOutcome) => void) | null = null;

	function formatCheckTime(): string {
		const now = new Date();
		const hh = String(now.getHours()).padStart(2, '0');
		const mm = String(now.getMinutes()).padStart(2, '0');
		const ss = String(now.getSeconds()).padStart(2, '0');
		return `${hh}:${mm}:${ss}`;
	}

	function cleanupWebRtcResources() {
		if (activeWebRtcTimer !== null) {
			clearTimeout(activeWebRtcTimer);
			activeWebRtcTimer = null;
		}
		if (activePeerConnection) {
			try {
				activePeerConnection.onicecandidate = null;
				activePeerConnection.onicegatheringstatechange = null;
				activePeerConnection.close();
			} catch {
				// Ignore close errors during teardown
			}
			activePeerConnection = null;
		}
	}

	function cancelActiveWebRtcProbe() {
		if (activeWebRtcSettle) {
			const settle = activeWebRtcSettle;
			activeWebRtcSettle = null;
			settle({ status: 'cancelled' });
		} else {
			cleanupWebRtcResources();
		}
	}

	async function runDnsProbe() {
		const seq = ++dnsRunSeq;
		dnsProbeError = null;
		dnsDiagnosticsNote = null;

		if (isDemoPreview) {
			dnsProbePhase = 'running';
			await new Promise((resolve) => setTimeout(resolve, 260));
			if (!mounted || seq !== dnsRunSeq) return;
			const useFake = mobileApp.dnsMode === 'fake_ip';
			dnsProbeResults = [
				{
					domain: 'example.com',
					scopeLabel: '海外代表域名',
					status: 'ok',
					addresses: [useFake ? '198.18.0.12' : '203.0.113.53'],
					hasFakeIp: useFake,
					resolverLabel: mobileApp.remoteDns || 'remote-dns',
					outboundLabel: 'proxy',
					elapsedMs: 24,
				},
				{
					domain: 'baidu.com',
					scopeLabel: '国内代表域名',
					status: 'ok',
					addresses: ['198.51.100.18'],
					hasFakeIp: false,
					resolverLabel: mobileApp.directDns || 'direct-dns',
					outboundLabel: 'direct',
					elapsedMs: 16,
				},
			];
			dnsProbeCheckedAt = null;
			dnsProbePhase = 'done';
			return;
		}

		if (!mobileApp.isConnected) {
			dnsProbeResults = [];
			dnsProbePhase = 'blocked';
			return;
		}

		dnsProbePhase = 'running';
		dnsProbeResults = [];

		try {
			const settled = await Promise.all(
				DNS_PROBE_DOMAINS.map(async ({ domain, scopeLabel }) => {
					const startedAt = performance.now();
					try {
						const raw = await guiDnsLookup(domain);
						const elapsed = Math.max(1, Math.round(performance.now() - startedAt));
						return summarizeDnsLookupResult(domain, scopeLabel, raw, elapsed);
					} catch (err) {
						return {
							domain,
							scopeLabel,
							status: 'error' as const,
							addresses: [],
							hasFakeIp: false,
							resolverLabel: null,
							outboundLabel: null,
							elapsedMs: Math.max(1, Math.round(performance.now() - startedAt)),
							errorMessage: formatMobileErrorMessage(err, '内核域名解析失败'),
						};
					}
				}),
			);

			let diagSummary: string | null = null;
			try {
				const diagPayload = await getGuiDiagnostics();
				diagSummary = summarizeDiagnosticsPayload(diagPayload);
			} catch {
				// Optional diagnostics enrichment; ignore if unavailable on current platform
			}

			if (!mounted || seq !== dnsRunSeq) return;
			dnsProbeResults = settled;
			dnsDiagnosticsNote = diagSummary;
			dnsProbeCheckedAt = formatCheckTime();

			const allFailed = settled.every((item) => item.status === 'error');
			if (allFailed) {
				dnsProbeError = settled[0]?.errorMessage ?? '内核 DNS 解析探测未返回有效结果';
				dnsProbePhase = 'error';
			} else {
				dnsProbePhase = 'done';
			}
		} catch (err) {
			if (!mounted || seq !== dnsRunSeq) return;
			dnsProbeError = formatMobileErrorMessage(err, '执行 DNS 实时解析探测失败');
			dnsProbePhase = 'error';
		}
	}

	function captureProxyRuntimeContext(): ProxyProbeRuntimeContext {
		const isLiveBackend = mobileApp.isLiveBackend;
		const isConnected = mobileApp.isConnected;
		const proxyMode = mobileApp.proxyMode;
		const tunEnabled = mobileApp.tunEnabled;
		const systemProxyEnabled = mobileApp.systemProxyEnabled;
		const connection = guiState.connection;
		const connectionError = guiState.connectionError;
		const tunStatus = guiState.tunStatus;
		const tunStatusError = guiState.tunStatusError;
		const hostDnsState = tunStatus?.hostDns?.state;
		const activeProfileId = mobileApp.activeProfile?.id ?? null;
		const runtimeContextRevision = mobileApp.runtimeContextRevision;
		const tunActiveConfirmed = Boolean(
			isLiveBackend &&
				!connectionError &&
				!tunStatusError &&
				connection?.coreAvailable === true &&
				tunStatus?.enabled === true &&
				tunStatus.healthy === true &&
				tunStatus.autoRoute === true &&
				hostDnsState !== 'error',
		);
		return buildProxyProbeRuntimeContext({
			isLiveBackend,
			isConnected,
			proxyMode,
			tunActiveConfirmed,
			tunEnabled,
			systemProxyEnabled,
			processPid: connection?.processPid ?? null,
			startedAtUnixMs: connection?.startedAtUnixMs ?? null,
			networkGeneration: tunStatus?.networkGeneration ?? null,
			activeProfileId,
			runtimeContextRevision,
		});
	}

	function markProxyRunInvalidated(seq: number) {
		if (seq !== proxyRunSeq) return;
		invalidatedProxyRunSeq = seq;
		if (ipProbePhase === 'done' || ipProbePhase === 'running' || ipProbePhase === 'error') {
			ipProbePhase = 'invalidated';
		}
		if (
			webrtcPhase === 'sampled' ||
			webrtcPhase === 'empty' ||
			webrtcPhase === 'timeout' ||
			webrtcPhase === 'running' ||
			webrtcPhase === 'error'
		) {
			webrtcPhase = 'invalidated';
		}
	}

	$effect(() => {
		const runSeq = activeProxyRunSeq;
		const startedContext = activeProxyRunContext;
		if (runSeq <= 0 || !startedContext || !(exitIpLoading || webRtcLoading)) {
			return;
		}
		const currentContext = captureProxyRuntimeContext();
		if (invalidatedProxyRunSeq === runSeq) {
			return;
		}
		if (!isProxyProbeRuntimeConsistent(startedContext, currentContext)) {
			untrack(() => {
				invalidatedProxyRunSeq = runSeq;
				markProxyRunInvalidated(runSeq);
				cancelActiveWebRtcProbe();
			});
		}
	});

	async function runExitIpProbe(seq: number, startedContext: ProxyProbeRuntimeContext) {
		ipProbeError = null;
		ipProbeResult = null;
		ipProbeElapsedMs = null;

		if (isDemoPreview) {
			ipProbePhase = 'running';
			await new Promise((resolve) => setTimeout(resolve, 240));
			if (!mounted || seq !== proxyRunSeq) return;
			const finishedContext = captureProxyRuntimeContext();
			if (
				invalidatedProxyRunSeq === seq ||
				!isProxyProbeRuntimeConsistent(startedContext, finishedContext)
			) {
				markProxyRunInvalidated(seq);
				cancelActiveWebRtcProbe();
				return;
			}
			ipProbeResult = {
				runSeq: seq,
				probe: {
					ip: '198.51.100.42',
					country: '示例地区',
					city: 'RFC 5737',
					org: 'AS64496 Example Network',
					isp: 'Example Demo ISP',
				},
				sampledWhileConnected: false,
				captureVerified: false,
				startedRuntimeIdentity: startedContext.startedRuntimeIdentity,
				isDemoSample: true,
			};
			ipProbeElapsedMs = 118;
			ipProbeCheckedAt = null;
			ipProbePhase = 'done';
			return;
		}

		ipProbePhase = 'running';
		const startedAt = performance.now();
		try {
			const res = await guiNetworkProbe();
			if (!mounted || seq !== proxyRunSeq) return;
			const finishedContext = captureProxyRuntimeContext();
			if (
				invalidatedProxyRunSeq === seq ||
				!isProxyProbeRuntimeConsistent(startedContext, finishedContext)
			) {
				markProxyRunInvalidated(seq);
				cancelActiveWebRtcProbe();
				return;
			}
			const elapsed = Math.max(1, Math.round(performance.now() - startedAt));
			if (!res || !res.ip?.trim()) {
				ipProbeError = '未获取到有效的出口公网 IP，请检查网络连接后重试。';
				ipProbePhase = 'error';
				return;
			}
			ipProbeResult = {
				runSeq: seq,
				probe: res,
				sampledWhileConnected: startedContext.startedConnected,
				captureVerified: startedContext.captureVerified,
				startedRuntimeIdentity: startedContext.startedRuntimeIdentity,
				isDemoSample: false,
			};
			ipProbeElapsedMs = elapsed;
			ipProbeCheckedAt = formatCheckTime();
			ipProbePhase = 'done';
		} catch (err) {
			if (!mounted || seq !== proxyRunSeq) return;
			const finishedContext = captureProxyRuntimeContext();
			if (
				invalidatedProxyRunSeq === seq ||
				!isProxyProbeRuntimeConsistent(startedContext, finishedContext)
			) {
				markProxyRunInvalidated(seq);
				cancelActiveWebRtcProbe();
				return;
			}
			ipProbeError = formatMobileErrorMessage(err, '出口 IP 探测失败，请稍后重试');
			ipProbePhase = 'error';
		}
	}

	async function runWebRtcProbe(seq: number, startedContext: ProxyProbeRuntimeContext) {
		cancelActiveWebRtcProbe();
		webrtcError = null;
		webrtcSample = null;
		webrtcElapsedMs = null;

		if (isDemoPreview) {
			webrtcPhase = 'running';
			await new Promise((resolve) => setTimeout(resolve, 220));
			if (!mounted || seq !== proxyRunSeq) return;
			const finishedContext = captureProxyRuntimeContext();
			if (
				invalidatedProxyRunSeq === seq ||
				!isProxyProbeRuntimeConsistent(startedContext, finishedContext)
			) {
				markProxyRunInvalidated(seq);
				return;
			}
			webrtcElapsedMs = null;
			webrtcPhase = 'demo';
			return;
		}

		if (typeof window === 'undefined' || typeof window.RTCPeerConnection !== 'function') {
			webrtcPhase = 'unsupported';
			return;
		}

		webrtcPhase = 'running';
		const startedAt = performance.now();
		const collected: IceCandidateRecord[] = [];
		let pc: RTCPeerConnection | null = null;

		try {
			pc = new window.RTCPeerConnection({
				iceServers: WEBRTC_STUN_SERVERS.map((urls) => ({ urls })),
			});
			activePeerConnection = pc;

			const outcome = await new Promise<WebRtcProbeOutcome>((resolve) => {
				let settled = false;
				const settle = (result: WebRtcProbeOutcome) => {
					if (settled) return;
					settled = true;
					if (activeWebRtcSettle === settle) {
						activeWebRtcSettle = null;
					}
					if (activeWebRtcTimer !== null) {
						clearTimeout(activeWebRtcTimer);
						activeWebRtcTimer = null;
					}
					if (pc) {
						try {
							pc.onicecandidate = null;
							pc.onicegatheringstatechange = null;
							pc.close();
						} catch {
							// Ensure RTCPeerConnection handle is closed during settle
						}
						if (activePeerConnection === pc) {
							activePeerConnection = null;
						}
					}
					resolve(result);
				};

				activeWebRtcSettle = settle;

				const completeGathering = () => {
					if (collected.length > 0) {
						settle({ status: 'sampled', candidates: [...collected], timedOut: false });
					} else {
						settle({ status: 'empty' });
					}
				};

				activeWebRtcTimer = setTimeout(() => {
					if (collected.length > 0) {
						settle({ status: 'sampled', candidates: [...collected], timedOut: true });
					} else {
						settle({ status: 'timeout' });
					}
				}, 2500);

				if (!pc) {
					settle({ status: 'error', message: '无法初始化 RTCPeerConnection 实例' });
					return;
				}

				pc.onicecandidate = (event) => {
					if (!event.candidate) {
						completeGathering();
						return;
					}
					const line = event.candidate.candidate;
					if (line) {
						const parsed = parseIceCandidateLine(line);
						if (parsed) {
							collected.push(parsed);
						}
					}
				};

				pc.onicegatheringstatechange = () => {
					if (pc?.iceGatheringState === 'complete') {
						completeGathering();
					}
				};

				try {
					pc.createDataChannel('zero-leak-check');
					void pc
						.createOffer()
						.then((offer) => {
							if (settled || !pc) return;
							return pc.setLocalDescription(offer);
						})
						.catch((err) => {
							settle({
								status: 'error',
								message: formatMobileErrorMessage(err, 'WebRTC 探测建连失败'),
							});
						});
				} catch (err) {
					settle({
						status: 'error',
						message: formatMobileErrorMessage(err, 'WebRTC 探测建连失败'),
					});
				}
			});

			if (!mounted || seq !== proxyRunSeq || outcome.status === 'cancelled') return;
			const finishedContext = captureProxyRuntimeContext();
			if (
				invalidatedProxyRunSeq === seq ||
				!isProxyProbeRuntimeConsistent(startedContext, finishedContext)
			) {
				markProxyRunInvalidated(seq);
				return;
			}
			webrtcElapsedMs = Math.max(1, Math.round(performance.now() - startedAt));
			if (outcome.status === 'sampled') {
				webrtcSample = {
					runSeq: seq,
					candidates: outcome.candidates,
					timedOut: outcome.timedOut,
					sampledWhileConnected: startedContext.startedConnected,
					captureVerified: startedContext.captureVerified,
					startedRuntimeIdentity: startedContext.startedRuntimeIdentity,
				};
				webrtcPhase = 'sampled';
			} else if (outcome.status === 'empty') {
				webrtcSample = {
					runSeq: seq,
					candidates: [],
					timedOut: false,
					sampledWhileConnected: startedContext.startedConnected,
					captureVerified: startedContext.captureVerified,
					startedRuntimeIdentity: startedContext.startedRuntimeIdentity,
				};
				webrtcPhase = 'empty';
			} else if (outcome.status === 'timeout') {
				webrtcSample = {
					runSeq: seq,
					candidates: [],
					timedOut: true,
					sampledWhileConnected: startedContext.startedConnected,
					captureVerified: startedContext.captureVerified,
					startedRuntimeIdentity: startedContext.startedRuntimeIdentity,
				};
				webrtcPhase = 'timeout';
			} else {
				webrtcSample = null;
				webrtcError = outcome.message;
				webrtcPhase = 'error';
			}
		} catch (err) {
			if (!mounted || seq !== proxyRunSeq) return;
			const finishedContext = captureProxyRuntimeContext();
			if (
				invalidatedProxyRunSeq === seq ||
				!isProxyProbeRuntimeConsistent(startedContext, finishedContext)
			) {
				markProxyRunInvalidated(seq);
				return;
			}
			webrtcError = formatMobileErrorMessage(err, 'WebRTC 探测执行失败');
			webrtcPhase = 'error';
		} finally {
			if (activeWebRtcTimer !== null) {
				clearTimeout(activeWebRtcTimer);
				activeWebRtcTimer = null;
			}
			if (pc) {
				try {
					pc.onicecandidate = null;
					pc.onicegatheringstatechange = null;
					pc.close();
				} catch {
					// Ensure RTCPeerConnection handle is always closed
				}
				if (activePeerConnection === pc) {
					activePeerConnection = null;
				}
			}
		}
	}

	async function runProxyProbes() {
		const seq = ++proxyRunSeq;
		const startedContext = captureProxyRuntimeContext();
		activeProxyRunSeq = seq;
		activeProxyRunContext = startedContext;
		invalidatedProxyRunSeq = null;
		await Promise.all([
			runExitIpProbe(seq, startedContext),
			runWebRtcProbe(seq, startedContext),
		]);
	}

	async function runCurrentTabProbe() {
		if (isBusy) return;
		if (activeTab === 'dns') {
			await runDnsProbe();
		} else {
			await runProxyProbes();
		}
	}

	async function handleOpenExternalCheck(url: string, label: string) {
		try {
			await openExternalUrl(url);
		} catch (err) {
			mobileApp.showToast(formatMobileErrorMessage(err, `无法打开${label}`));
		}
	}

	function toneBadgeClass(tone: AuditTone): string {
		if (tone === 'ok') {
			return 'bg-[#E8F8EE] text-m-green-text m-dark:bg-[#143020] m-orange:bg-[#E8F6EE] m-pink:bg-[#E7F6EE] m-lavender:bg-[#E6F4EE]';
		}
		if (tone === 'risk') {
			return 'bg-m-red-soft text-m-red-text';
		}
		if (tone === 'warn') {
			return 'bg-m-note-bg text-m-note-fg';
		}
		if (tone === 'info') {
			return 'bg-m-blue-soft text-m-blue-text';
		}
		return 'bg-m-fill text-m-muted';
	}

	function toneTextClass(tone: AuditTone): string {
		if (tone === 'ok') return 'text-m-green-text';
		if (tone === 'risk') return 'text-m-red-text';
		if (tone === 'warn') return 'text-m-amber-text';
		return 'text-m-sub';
	}

	function isStackedDetailRow(row: AuditRow): boolean {
		return row.value.includes('://') || row.value.length > 22;
	}

	function formatLocationText(res: NetworkProbeResult): string {
		const parts = [res.country, res.region, res.city]
			.map((v) => v?.trim())
			.filter((v): v is string => Boolean(v));
		return parts.length > 0 ? parts.join(' · ') : '未返回地区信息';
	}

	onMount(() => {
		const unsubscribeRuntimeContext = mobileApp.subscribeRuntimeContextChange(() => {
			const runSeq = activeProxyRunSeq;
			const startedContext = activeProxyRunContext;
			if (
				runSeq <= 0 ||
				!startedContext ||
				!(ipProbePhase === 'running' || webrtcPhase === 'running') ||
				invalidatedProxyRunSeq === runSeq
			) {
				return;
			}
			const currentContext = captureProxyRuntimeContext();
			if (!isProxyProbeRuntimeConsistent(startedContext, currentContext)) {
				invalidatedProxyRunSeq = runSeq;
				markProxyRunInvalidated(runSeq);
				cancelActiveWebRtcProbe();
			}
		});
		if (activeTab === 'proxy') {
			void runProxyProbes();
		} else if (isDemoPreview || mobileApp.isConnected) {
			void runDnsProbe();
		} else {
			dnsProbePhase = 'blocked';
		}
		return () => {
			unsubscribeRuntimeContext();
		};
	});

	onDestroy(() => {
		mounted = false;
		cancelActiveWebRtcProbe();
	});
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="泄漏检测" scrolled={bodyScrolled} />

	<!-- Full-width segmented tab bar + single check trigger -->
	<div class="shrink-0 bg-m-bg px-4 pt-1 pb-2.5">
		<SegmentedControl.Root
			variant="mobile"
			value={activeTab}
			onValueChange={(v) => {
				if (v === 'dns' || v === 'proxy') {
					activeTab = v;
					if (v === 'proxy' && ipProbePhase === 'idle' && webrtcPhase === 'idle') {
						void runProxyProbes();
					} else if (v === 'dns' && dnsProbePhase === 'idle') {
						void runDnsProbe();
					}
				}
			}}
			aria-label="泄漏检测类型"
		>
			<SegmentedControl.Item size="mobile" value="dns">DNS 泄漏</SegmentedControl.Item>
			<SegmentedControl.Item size="mobile" value="proxy">代理泄漏</SegmentedControl.Item>
		</SegmentedControl.Root>

		<button
			data-slot="surface-button"
			type="button"
			disabled={isBusy}
			class="mt-2.5 flex min-h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-accent-solid px-4 text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => void runCurrentTabProbe()}
		>
			<RotateCw
				size={18}
				strokeWidth={1.75}
				class={isBusy ? 'animate-spin' : ''}
				aria-hidden="true"
			/>
			<span>{currentTabTriggerLabel}</span>
		</button>
	</div>

	<div
		class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
		onscroll={(e) => {
			bodyScrolled = e.currentTarget.scrollTop > 2;
		}}
	>
		<!-- 1. Single page-top demo notice (only in demo preview) -->
		{#if isDemoPreview}
			<div
				role="status"
				class="mx-4 mt-1 mb-3 flex items-center gap-2 rounded-[14px] bg-m-note-bg px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-note-fg"
			>
				<Info size={16} strokeWidth={1.75} class="flex-none" aria-hidden="true" />
				<span>演示模式 · 当前为 RFC 5737 示例数据，接入内核后可执行真实检测</span>
			</div>
		{/if}

		{#if activeTab === 'dns'}
			<!-- 2. Status Summary Card (DNS) -->
			<div class="shrink-0 px-8 pt-3 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				状态摘要
			</div>
			<Card variant="mobile" class="mx-4 mb-0">
				<div class="flex items-start gap-3 px-4 py-3.5">
					<span
						class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass(dnsSummaryCard.tone)}"
						aria-hidden="true"
					>
						{#if dnsSummaryCard.tone === 'ok'}
							<ShieldCheck size={18} strokeWidth={1.75} />
						{:else if dnsSummaryCard.tone === 'risk'}
							<ShieldAlert size={18} strokeWidth={1.75} />
						{:else if dnsSummaryCard.tone === 'warn'}
							<AlertTriangle size={18} strokeWidth={1.75} />
						{:else}
							<Info size={18} strokeWidth={1.75} />
						{/if}
					</span>
					<div class="min-w-0 flex-1">
						<div class="text-[15px] leading-[21px] font-semibold text-m-text">
							{dnsSummaryCard.headline}
						</div>
						<p class="mt-0.5 text-[13px] leading-[18px] font-normal text-m-sub">
							{dnsSummaryCard.summary}
						</p>
					</div>
				</div>

				{#if !isDemoPreview && (dnsAudit.risks.length > 0 || dnsAudit.needsDnsSettings)}
					<div class="border-t-[0.5px] border-m-line px-4 py-3">
						{#if dnsAudit.risks.length > 1}
							<ul class="mb-2.5 space-y-1.5 text-[12px] leading-[18px] text-m-sub">
								{#each dnsAudit.risks.slice(1) as risk}
									<li class="flex items-start gap-1.5">
										<AlertTriangle size={14} strokeWidth={1.75} class="mt-0.5 flex-none text-m-amber" aria-hidden="true" />
										<span>{risk}</span>
									</li>
								{/each}
							</ul>
						{/if}
						<button
							data-slot="surface-button"
							type="button"
							class="flex min-h-[44px] w-full items-center justify-center gap-1.5 rounded-[12px] bg-m-blue-soft px-3 text-[14px] leading-[20px] font-semibold text-m-blue-text transition-opacity duration-150 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => mobileNav.open('dns')}
						>
							<SlidersHorizontal size={16} strokeWidth={1.75} aria-hidden="true" />
							<span>去 DNS 设置</span>
						</button>
					</div>
				{/if}
			</Card>

			<!-- 3. Measured Evidence Card: Domain Resolution Probe -->
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				域名解析探测
			</div>
			<Card variant="mobile" class="m-divider-list mx-4 mb-0">
				{#if dnsProbePhase === 'blocked'}
					<div class="px-4 py-4">
						<div class="flex items-start gap-2.5">
							<ShieldAlert size={18} strokeWidth={1.75} class="mt-0.5 flex-none text-m-amber" aria-hidden="true" />
							<div class="min-w-0 flex-1">
								<div class="text-[15px] leading-[21px] font-medium text-m-text">
									需连接代理后执行实时解析探测
								</div>
								<p class="mt-1 text-[13px] leading-[19px] font-normal text-m-sub">
									当前未建立代理连接，无法通过内核查询真实 DNS 解析路径。连接代理后点击上方「重新检测」即可开始。
								</p>
							</div>
						</div>
					</div>
				{:else if dnsProbePhase === 'running'}
					<div class="flex items-center gap-2.5 px-4 py-4 text-[14px] text-m-sub" role="status">
						<RotateCw size={16} strokeWidth={1.75} class="flex-none animate-spin text-m-blue" aria-hidden="true" />
						<span>正在通过内核探测代表性域名解析…</span>
					</div>
				{:else if dnsProbePhase === 'error'}
					<div class="px-4 py-4">
						<p role="alert" class="text-[13px] leading-[19px] font-normal text-m-red-text">
							{dnsProbeError || '内核域名解析探测失败，请确认内核已运行后点击上方重新检测。'}
						</p>
					</div>
				{:else if dnsProbePhase === 'done' && dnsProbeResults.length > 0}
					{#each dnsProbeResults as item (item.domain)}
						<div class="m-divider-row m-divider-inset-text px-4 py-3">
							<div class="flex items-center justify-between gap-2">
								<div class="min-w-0">
									<span class="font-num tnum text-[16px] leading-[22px] font-medium text-m-text">
										{item.domain}
									</span>
									<span class="ml-1.5 text-[12px] text-m-muted">{item.scopeLabel}</span>
								</div>
								{#if item.elapsedMs !== null}
									<span class="flex-none font-num tnum text-[12px] font-medium text-m-muted">
										{item.elapsedMs} ms
									</span>
								{/if}
							</div>

							{#if item.status === 'error'}
								<p class="mt-1.5 text-[12px] leading-[18px] text-m-red-text">
									{item.errorMessage || '解析失败'}
								</p>
							{:else}
								<div class="mt-1.5 flex flex-wrap items-center gap-1.5">
									{#if item.addresses.length > 0}
										{#each item.addresses as addr}
											<span class="rounded-[var(--m-r-tag)] bg-m-fill px-2 py-0.5 font-num tnum text-[12px] leading-[18px] text-m-body">
												{addr}
											</span>
										{/each}
									{:else}
										<span class="text-[12px] text-m-muted">未返回解析地址记录</span>
									{/if}
									{#if item.hasFakeIp}
										<span class="rounded-[var(--m-r-tag)] bg-m-blue-soft px-2 py-0.5 text-[11px] font-medium text-m-blue-text">
											Fake-IP 接管
										</span>
									{/if}
								</div>
								{#if item.resolverLabel || item.outboundLabel}
									<div class="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px] leading-[17px] text-m-muted">
										{#if item.resolverLabel}
											<span class="min-w-0 break-all font-num tnum">上游：{item.resolverLabel}</span>
										{/if}
										{#if item.outboundLabel}
											<span class="flex-none whitespace-nowrap font-num tnum">出口：{item.outboundLabel}</span>
										{/if}
									</div>
								{/if}
							{/if}
						</div>
					{/each}

					{#if !isDemoPreview && (dnsDiagnosticsNote || dnsProbeCheckedAt)}
						<div class="bg-m-fill/45 px-4 py-2.5 text-[12px] leading-[17px] text-m-muted">
							{#if dnsDiagnosticsNote}
								<div>{dnsDiagnosticsNote}</div>
							{/if}
							{#if dnsProbeCheckedAt}
								<div class="mt-0.5 font-num tnum">
									最近探测时间：{dnsProbeCheckedAt}（本项仅反映内核解析结果）
								</div>
							{/if}
						</div>
					{/if}
				{:else}
					<div class="px-4 py-3.5 text-[13px] text-m-muted">
						点击上方「开始检测」执行内核域名解析探测。
					</div>
				{/if}
			</Card>

			<!-- 4. Config Details Card (DNS) -->
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				配置明细
			</div>
			<Card variant="mobile" class="m-divider-list mx-4 mb-0">
				{#each dnsAudit.rows as row (row.id)}
					{#if isStackedDetailRow(row)}
						<div class="m-divider-row m-divider-inset-text flex flex-col items-start gap-1 px-4 py-3">
							<span class="text-[15px] leading-[20px] font-normal text-m-text">
								{row.label}
							</span>
							<span class="w-full break-all font-num tnum text-[13px] leading-[18px] font-normal {row.tone === 'neutral' ? 'text-m-sub' : toneTextClass(row.tone)}">
								{row.value}
							</span>
						</div>
					{:else}
						<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-4 px-4 py-2.5">
							<span class="flex-none text-[15px] leading-[20px] font-normal text-m-text">
								{row.label}
							</span>
							<span class="min-w-0 truncate text-right font-num tnum text-[15px] leading-[20px] font-normal {toneTextClass(row.tone)}">
								{row.value}
							</span>
						</div>
					{/if}
				{/each}
			</Card>

			<!-- 5. Third-Party Deep Verification (DNS) -->
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				第三方深度复验
			</div>
			<Card variant="mobile" class="mx-4 mb-0">
				<button
					data-slot="surface-button"
					type="button"
					class="flex min-h-[56px] w-full items-center gap-3 px-4 py-3 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void handleOpenExternalCheck(BROWSERLEAKS_URLS.dns, 'BrowserLeaks DNS 检测')}
				>
					<span class="grid size-8 flex-none place-items-center rounded-[10px] bg-m-blue-soft text-m-blue" aria-hidden="true">
						<Globe size={18} strokeWidth={1.75} />
					</span>
					<span class="min-w-0 flex-1">
						<span class="flex items-baseline justify-between gap-2">
							<span class="truncate text-[15px] leading-[21px] font-medium text-m-text">
								BrowserLeaks DNS 检测
							</span>
							<span class="flex-none font-num tnum text-[12px] leading-[16px] font-normal text-m-muted">
								browserleaks.com/dns
							</span>
						</span>
						<span class="mt-0.5 block truncate text-[12px] leading-[17px] text-m-muted">
							在系统浏览器中打开
						</span>
					</span>
					<ArrowUpRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
				</button>
			</Card>
		{:else}
			<!-- PROXY TAB: unified 1 -> 2 -> 3 -> 4 -> 5 order -->
			<!-- 2. Status Summary Card (Proxy) -->
			<div class="shrink-0 px-8 pt-3 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				状态摘要
			</div>
			<Card variant="mobile" class="mx-4 mb-0">
				<div class="flex items-start gap-3 px-4 py-3.5">
					<span
						class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass(proxySummaryCard.tone)}"
						aria-hidden="true"
					>
						{#if proxySummaryCard.tone === 'ok'}
							<ShieldCheck size={18} strokeWidth={1.75} />
						{:else if proxySummaryCard.tone === 'risk'}
							<ShieldAlert size={18} strokeWidth={1.75} />
						{:else if proxySummaryCard.tone === 'warn'}
							<AlertTriangle size={18} strokeWidth={1.75} />
						{:else}
							<Info size={18} strokeWidth={1.75} />
						{/if}
					</span>
					<div class="min-w-0 flex-1">
						<div class="text-[15px] leading-[21px] font-semibold text-m-text">
							{proxySummaryCard.headline}
						</div>
						<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
							{proxySummaryCard.summary}
						</p>
					</div>
				</div>

				{#if !isDemoPreview && proxyAudit.risks.length > 1}
					<div class="border-t-[0.5px] border-m-line px-4 py-3">
						<ul class="space-y-1.5 text-[12px] leading-[18px] text-m-sub">
							{#each proxyAudit.risks.slice(1) as risk}
								<li class="flex items-start gap-1.5">
									<AlertTriangle size={14} strokeWidth={1.75} class="mt-0.5 flex-none text-m-amber" aria-hidden="true" />
									<span>{risk}</span>
								</li>
							{/each}
						</ul>
					</div>
				{/if}
			</Card>

			<!-- 3A. Measured Evidence Card: Exit IP Probe -->
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				出口 IP 探测
			</div>
			<Card variant="mobile" class="m-divider-list mx-4 mb-0">
				{#if ipProbePhase === 'running'}
					<div class="flex items-center gap-2.5 px-4 py-4 text-[14px] text-m-sub" role="status">
						<RotateCw size={16} strokeWidth={1.75} class="flex-none animate-spin text-m-blue" aria-hidden="true" />
						<span>正在探测当前出口公网 IP 与归属地…</span>
					</div>
				{:else if ipProbePhase === 'error'}
					<div class="px-4 py-4">
						<p role="alert" class="text-[13px] leading-[19px] text-m-red-text">
							{ipProbeError || '出口 IP 探测失败，请检查网络后点击上方重新检测。'}
						</p>
					</div>
				{:else if ipProbePhase === 'invalidated'}
					<div class="flex items-start gap-3 px-4 py-4">
						<span
							class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass('warn')}"
							aria-hidden="true"
						>
							<AlertTriangle size={18} strokeWidth={1.75} />
						</span>
						<div class="min-w-0 flex-1">
							<div class="text-[15px] leading-[21px] font-semibold text-m-text">
								探测期间连接状态已变化，请重新检测
							</div>
							<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
								本轮出口 IP 探测期间代理连接或流量接管状态发生切换，已作废旧样本，避免误贴新状态标签。
							</p>
						</div>
					</div>
				{:else if ipProbePhase === 'done' && ipProbeResult}
					<div class="m-divider-row m-divider-inset-text px-4 py-3.5">
						<div class="flex items-baseline justify-between gap-2">
							<span class="text-[12px] font-medium text-m-muted">
								{ipSampledWhileDisconnected
									? '当前系统网络公网 IP（应用代理未连接）'
									: ipSampledWithoutVerifiedCapture
										? '系统网络路径公网 IP（未确认由应用代理接管）'
										: '当前出口公网 IP'}
							</span>
							{#if ipProbeElapsedMs !== null}
								<span class="font-num tnum text-[12px] text-m-muted">耗时 {ipProbeElapsedMs} ms</span>
							{/if}
						</div>
						<div class="mt-1 font-num tnum text-[22px] leading-[28px] font-semibold tracking-tight text-m-text select-text">
							{ipProbeResult.probe.ip}
						</div>
						{#if ipSampledWhileDisconnected}
							<p class="mt-1 text-[12px] leading-[17px] text-m-amber-text">
								应用代理未连接；结果反映当前系统网络路径，非本应用代理出口结果。
							</p>
						{:else if ipSampledWithoutVerifiedCapture}
							<p class="mt-1 text-[12px] leading-[17px] text-m-amber-text">
								当前未确认 TUN 全流量接管；结果反映系统网络路径出口，不作为应用代理接管证明。
							</p>
						{/if}
					</div>
					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[15px] text-m-text">国家 / 地区</span>
						<span class="min-w-0 truncate text-right text-[15px] leading-[20px] text-m-sub">
							{formatLocationText(ipProbeResult.probe)}
						</span>
					</div>
					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[15px] text-m-text">ISP / ASN 组织</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[15px] leading-[20px] text-m-sub">
							{ipProbeResult.probe.org || ipProbeResult.probe.isp || '未返回运营商信息'}
						</span>
					</div>
					{#if !isDemoPreview && ipProbeCheckedAt}
						<div class="bg-m-fill/45 px-4 py-2 font-num tnum text-[12px] text-m-muted">
							探测时间：{ipProbeCheckedAt}
						</div>
					{/if}
				{:else}
					<div class="px-4 py-3.5 text-[13px] text-m-muted">
						点击上方「开始检测」探测当前出口公网 IP 与归属地。
					</div>
				{/if}
			</Card>

			<!-- 3B. Measured Evidence Card: WebRTC ICE Probe -->
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				WebRTC ICE 探测
			</div>
			<Card variant="mobile" class="m-divider-list mx-4 mb-0">
				{#if webrtcPhase === 'unsupported'}
					<div class="flex items-start gap-2.5 px-4 py-4">
						<Info size={18} strokeWidth={1.75} class="mt-0.5 flex-none text-m-muted" aria-hidden="true" />
						<div class="min-w-0 flex-1">
							<div class="text-[15px] leading-[21px] font-medium text-m-text">
								当前 WebView 不支持 WebRTC 探测
							</div>
							<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
								运行环境未提供 RTCPeerConnection 接口，可使用下方 BrowserLeaks 在系统浏览器中复验。
							</p>
						</div>
					</div>
				{:else if webrtcPhase === 'running'}
					<div class="flex items-center gap-2.5 px-4 py-4 text-[14px] text-m-sub" role="status">
						<Radio size={16} strokeWidth={1.75} class="flex-none animate-pulse text-m-blue" aria-hidden="true" />
						<span>正在采集 WebRTC STUN/ICE 候选地址（最长 2.5 秒）…</span>
					</div>
				{:else if webrtcPhase === 'demo'}
					<div class="m-divider-row m-divider-inset-text flex items-start gap-3 px-4 py-3.5">
						<span
							class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass('neutral')}"
							aria-hidden="true"
						>
							<Info size={18} strokeWidth={1.75} />
						</span>
						<div class="min-w-0 flex-1">
							<div class="text-[15px] leading-[21px] font-semibold text-m-text">
								演示模式未发起真实 STUN 探测
							</div>
							<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
								当前为演示预览，不会创建 RTCPeerConnection 或向第三方 STUN 服务器发送网络请求。
							</p>
						</div>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">mDNS 匿名候选（.local）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">未采样</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">局域网私网 IP</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">—</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">公网反射 IP（srflx）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">—</span>
					</div>
				{:else if webrtcPhase === 'error'}
					<div class="m-divider-row m-divider-inset-text flex items-start gap-3 px-4 py-3.5">
						<span
							class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass('risk')}"
							aria-hidden="true"
						>
							<ShieldAlert size={18} strokeWidth={1.75} />
						</span>
						<div class="min-w-0 flex-1">
							<div class="flex items-baseline justify-between gap-2">
								<span class="text-[15px] leading-[21px] font-semibold text-m-text">
									探测失败
								</span>
								{#if webrtcElapsedMs !== null}
									<span class="flex-none font-num tnum text-[12px] text-m-muted">
										{webrtcElapsedMs} ms
									</span>
								{/if}
							</div>
							<p role="alert" class="mt-0.5 text-[13px] leading-[19px] text-m-red-text">
								{webrtcError || 'WebRTC 探测失败，请点击上方重新检测。'}
							</p>
						</div>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">mDNS 匿名候选（.local）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">未采样</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">局域网私网 IP</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">—</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">公网反射 IP（srflx）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">—</span>
					</div>
				{:else if webrtcPhase === 'timeout'}
					<div class="m-divider-row m-divider-inset-text flex items-start gap-3 px-4 py-3.5">
						<span
							class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass('warn')}"
							aria-hidden="true"
						>
							<AlertTriangle size={18} strokeWidth={1.75} />
						</span>
						<div class="min-w-0 flex-1">
							<div class="flex items-baseline justify-between gap-2">
								<span class="text-[15px] leading-[21px] font-semibold text-m-text">
									探测超时
								</span>
								{#if webrtcElapsedMs !== null}
									<span class="flex-none font-num tnum text-[12px] text-m-muted">
										{webrtcElapsedMs} ms
									</span>
								{/if}
							</div>
							<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
								等待 ICE 候选超时（2.5 秒），未收到候选响应；因无采样证据，无法据此判定是否暴露。
							</p>
						</div>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">mDNS 匿名候选（.local）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">未采样</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">局域网私网 IP</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">未采样</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">公网反射 IP（srflx）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">未采样</span>
					</div>
				{:else if webrtcPhase === 'empty'}
					<div class="m-divider-row m-divider-inset-text flex items-start gap-3 px-4 py-3.5">
						<span
							class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass('neutral')}"
							aria-hidden="true"
						>
							<Info size={18} strokeWidth={1.75} />
						</span>
						<div class="min-w-0 flex-1">
							<div class="flex items-baseline justify-between gap-2">
								<span class="text-[15px] leading-[21px] font-semibold text-m-text">
									未获取到 ICE 候选
								</span>
								{#if webrtcElapsedMs !== null}
									<span class="flex-none font-num tnum text-[12px] text-m-muted">
										{webrtcElapsedMs} ms
									</span>
								{/if}
							</div>
							<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
								已完成探测但未返回任何候选（0 条），可能被系统或代理策略阻止；因无采样依据，不直接判定为未暴露。
							</p>
						</div>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">mDNS 匿名候选（.local）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">未获取到</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">局域网私网 IP</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">未获取到</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">公网反射 IP（srflx）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">未获取到</span>
					</div>
				{:else if webrtcPhase === 'invalidated'}
					<div class="flex items-start gap-3 px-4 py-4">
						<span
							class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass('warn')}"
							aria-hidden="true"
						>
							<AlertTriangle size={18} strokeWidth={1.75} />
						</span>
						<div class="min-w-0 flex-1">
							<div class="text-[15px] leading-[21px] font-semibold text-m-text">
								探测期间连接状态已变化，请重新检测
							</div>
							<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
								本轮探测过程中代理连接或流量接管状态发生切换，已作废本轮对比结果，请重新检测获取一致样本。
							</p>
						</div>
					</div>
				{:else if webrtcPhase === 'sampled'}
					<div class="m-divider-row m-divider-inset-text flex items-start gap-3 px-4 py-3.5">
						<span
							class="mt-0.5 grid size-8 flex-none place-items-center rounded-[10px] {toneBadgeClass(effectiveWebRtcTone)}"
							aria-hidden="true"
						>
							{#if effectiveWebRtcTone === 'ok'}
								<CheckCircle2 size={18} strokeWidth={1.75} />
							{:else if effectiveWebRtcTone === 'risk'}
								<ShieldAlert size={18} strokeWidth={1.75} />
							{:else if effectiveWebRtcTone === 'warn'}
								<AlertTriangle size={18} strokeWidth={1.75} />
							{:else}
								<Info size={18} strokeWidth={1.75} />
							{/if}
						</span>
						<div class="min-w-0 flex-1">
							<div class="flex items-baseline justify-between gap-2">
								<span class="text-[15px] leading-[21px] font-semibold text-m-text">
									{webrtcSummary.headline}
								</span>
								{#if webrtcElapsedMs !== null}
									<span class="flex-none font-num tnum text-[12px] text-m-muted">
										{webrtcElapsedMs} ms
									</span>
								{/if}
							</div>
							<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
								{webrtcSummary.detail}
							</p>
						</div>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">mDNS 匿名候选（.local）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] text-m-sub">
							{webrtcSummary.mdnsHosts.length > 0 ? `${webrtcSummary.mdnsHosts.length} 条（已隐藏内网）` : '0 条'}
						</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">局域网私网 IP</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] {webrtcSummary.privateIps.length > 0 ? 'text-m-amber-text' : 'text-m-sub'}">
							{webrtcSummary.privateIps.length > 0
								? webrtcSummary.privateIps.join(', ')
								: webrtcSample?.timedOut
									? '未采样'
									: '未暴露'}
						</span>
					</div>

					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-3 px-4 py-2.5">
						<span class="flex-none text-[14px] text-m-text">公网反射 IP（srflx）</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[14px] {effectiveWebRtcTone === 'risk' ? 'text-m-red-text' : webrtcSummary.publicIps.length > 0 ? 'text-m-sub' : 'text-m-sub'}">
							{webrtcSummary.publicIps.length > 0
								? webrtcSummary.publicIps.join(', ')
								: webrtcSample?.timedOut
									? '未采样'
									: '未暴露'}
						</span>
					</div>
				{:else}
					<div class="px-4 py-3.5 text-[13px] text-m-muted">
						点击上方「开始检测」采集本机 WebRTC ICE 候选地址。
					</div>
				{/if}
			</Card>

			<!-- 4. Config Details Card (Proxy) -->
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				配置明细
			</div>
			<Card variant="mobile" class="m-divider-list mx-4 mb-0">
				{#each proxyAudit.rows as row (row.id)}
					<div class="m-divider-row m-divider-inset-text flex min-h-[48px] items-center justify-between gap-4 px-4 py-2.5">
						<span class="flex-none text-[15px] text-m-text">{row.label}</span>
						<span class="min-w-0 truncate text-right font-num tnum text-[15px] leading-[20px] font-normal {toneTextClass(row.tone)}">
							{row.value}
						</span>
					</div>
				{/each}
			</Card>

			<!-- 5. Third-Party Deep Verification (Proxy / WebRTC / IP) -->
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-muted">
				第三方深度复验
			</div>
			<Card variant="mobile" class="m-divider-list mx-4 mb-0">
				<button
					data-slot="surface-button"
					type="button"
					class="m-divider-row m-divider-inset-icon flex min-h-[56px] w-full items-center gap-3 px-4 py-3 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void handleOpenExternalCheck(BROWSERLEAKS_URLS.webrtc, 'BrowserLeaks WebRTC 检测')}
				>
					<span class="grid size-8 flex-none place-items-center rounded-[10px] bg-m-blue-soft text-m-blue" aria-hidden="true">
						<Radio size={18} strokeWidth={1.75} />
					</span>
					<span class="min-w-0 flex-1">
						<span class="flex items-baseline justify-between gap-2">
							<span class="truncate text-[15px] leading-[21px] font-medium text-m-text">
								BrowserLeaks WebRTC 检测
							</span>
							<span class="flex-none font-num tnum text-[12px] leading-[16px] font-normal text-m-muted">
								browserleaks.com/webrtc
							</span>
						</span>
						<span class="mt-0.5 block truncate text-[12px] leading-[17px] text-m-muted">
							在系统浏览器中打开
						</span>
					</span>
					<ArrowUpRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
				</button>

				<button
					data-slot="surface-button"
					type="button"
					class="m-divider-row m-divider-inset-icon flex min-h-[56px] w-full items-center gap-3 px-4 py-3 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void handleOpenExternalCheck(BROWSERLEAKS_URLS.ip, 'BrowserLeaks IP 检测')}
				>
					<span class="grid size-8 flex-none place-items-center rounded-[10px] bg-m-blue-soft text-m-blue" aria-hidden="true">
						<Globe size={18} strokeWidth={1.75} />
					</span>
					<span class="min-w-0 flex-1">
						<span class="flex items-baseline justify-between gap-2">
							<span class="truncate text-[15px] leading-[21px] font-medium text-m-text">
								BrowserLeaks IP 检测
							</span>
							<span class="flex-none font-num tnum text-[12px] leading-[16px] font-normal text-m-muted">
								browserleaks.com/ip
							</span>
						</span>
						<span class="mt-0.5 block truncate text-[12px] leading-[17px] text-m-muted">
							在系统浏览器中打开
						</span>
					</span>
					<ArrowUpRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
				</button>
			</Card>
		{/if}
	</div>
</div>
