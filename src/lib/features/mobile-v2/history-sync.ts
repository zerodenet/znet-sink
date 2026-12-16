import type {
	MobileV2Page,
	MobileV2Route,
	MobileV2Sheet,
	MobileV2Tab,
	NodeDisplaySection,
} from './navigation.svelte';

export type { MobileV2Page, MobileV2Route, MobileV2Sheet, MobileV2Tab };

export type MobileHistoryEntryKind = 'root' | 'page' | 'sheet';

export interface MobileHistoryRouteSnapshot {
	page: MobileV2Page;
	params?: Record<string, string>;
	groupRef?: string;
}

export type MobileHistorySheetSnapshot =
	| { kind: 'profile-switch' }
	| { kind: 'profile-add'; initialTab?: 'remote' | 'local' }
	| { kind: 'profile-more'; profileId: string }
	| {
			kind: 'error';
			title: string;
			message: string;
			detail?: string;
			retryLabel?: string;
	  }
	| { kind: 'node-display'; section: NodeDisplaySection }
	| { kind: 'connection-filter' }
	| { kind: 'profile-delete'; profileId: string };

export interface MobileHistorySnapshot {
	mobileNavSeq: number;
	kind: MobileHistoryEntryKind;
	depth: number;
	tab: MobileV2Tab;
	stack: MobileHistoryRouteSnapshot[];
	sheet: MobileHistorySheetSnapshot | null;
}

export interface MobileHistoryEntryMeta extends MobileHistorySnapshot {
	page?: MobileV2Page;
	sheetKind?: MobileV2Sheet['kind'];
}

export interface MobileHistoryStateRecord {
	zeroMobileV2: true;
	mobileNavSeq: number;
	mobileNavKind: MobileHistoryEntryKind;
	mobileNavDepth: number;
	mobileNavTab: MobileV2Tab;
	mobileNavPage: MobileV2Page | null;
	mobileNavSheet: MobileV2Sheet['kind'] | null;
	tab: MobileV2Tab;
	stack: MobileHistoryRouteSnapshot[];
	sheet: MobileHistorySheetSnapshot | null;
}

export interface MobileHistoryNavTarget {
	readonly historyGroups?: HistoryGroups;
	readonly activeTab: MobileV2Tab;
	readonly currentStack: readonly MobileV2Route[];
	readonly sheet: MobileV2Sheet | null;
	readonly isAtRoot: boolean;
	readonly currentDepth: number;
	buildHistoryMeta(advanceSeq?: boolean): MobileHistoryEntryMeta;
	restoreFromHistorySnapshot(snapshot: MobileHistorySnapshot): void;
	back(options?: { fromPopState?: boolean }): boolean;
}

export interface MobileHistoryHost {
	getState(): unknown;
	pushState(state: MobileHistoryStateRecord): void;
	replaceState(state: MobileHistoryStateRecord): void;
	back(): void;
	go(delta: number): void;
}

const VALID_TABS = new Set<MobileV2Tab>(['home', 'nodes', 'connections', 'settings']);
const VALID_PAGES = new Set<MobileV2Page>([
	'tun-detail',
	'traffic-stats',
	'traffic-detail',
	'traffic-requests',
	'group-detail',
	'node-search',
	'rules',
	'rule-detail',
	'connection-app-requests',
	'connection-rule-requests',
	'connection-detail',
	'profile-detail',
	'import',
	'import-link',
	'import-qr',
	'import-file',
	'import-clipboard',
	'mixed-port',
	'url-test',
	'dns',
	'app-bypass',
	'settings-advanced',
	'leak-check',
	'static-exit-proxy',
	'battery',
	'theme-settings',
	'connection-animation-settings',
	'client-update',
	'about',
	'logs',
]);

export function isValidMobileTab(value: unknown): value is MobileV2Tab {
	return typeof value === 'string' && VALID_TABS.has(value as MobileV2Tab);
}

export function isValidMobilePage(value: unknown): value is MobileV2Page {
	return typeof value === 'string' && VALID_PAGES.has(value as MobileV2Page);
}

const STRIPPED_HISTORY_PARAM_KEYS = new Set<string>(['source', 'profileName', 'group', 'groupRef']);

// Owned by one navigation session. Keep forward entries after back, but bound retention.
export class HistoryGroups {
	private readonly names = new Map<string, string>();
	private readonly refs = new WeakMap<MobileV2Route, string>();

	encode(route: MobileV2Route): MobileHistoryRouteSnapshot {
		const name = route.params?.group;
		if (route.page !== 'group-detail' || !name) return cloneRouteSnapshot(route);
		const existing = this.refs.get(route);
		if (existing && this.names.get(existing) === name) {
			return { page: route.page, groupRef: existing };
		}
		const bytes = globalThis.crypto?.getRandomValues(new Uint8Array(16));
		if (!bytes) return { page: route.page };
		const groupRef = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
		this.refs.set(route, groupRef);
		this.names.set(groupRef, name);
		if (this.names.size > 256) this.names.delete(this.names.keys().next().value!);
		return { page: route.page, groupRef };
	}

	resolve(route: MobileHistoryRouteSnapshot) {
		return route.groupRef ? this.names.get(route.groupRef) : undefined;
	}

	clear() {
		this.names.clear();
	}
}

function cloneParams(params?: Record<string, string>): Record<string, string> | undefined {
	if (!params || typeof params !== 'object') return undefined;
	const entries = Object.entries(params).filter(
		(pair): pair is [string, string] =>
			typeof pair[0] === 'string' &&
			typeof pair[1] === 'string' &&
			!STRIPPED_HISTORY_PARAM_KEYS.has(pair[0]),
	);
	if (entries.length === 0) return undefined;
	return Object.fromEntries(entries);
}

export function cloneRouteSnapshot(route: MobileHistoryRouteSnapshot): MobileHistoryRouteSnapshot {
	if (route.page === 'group-detail') return { page: route.page };
	const params = cloneParams(route.params);
	return params ? { page: route.page, params } : { page: route.page };
}

export function cloneSheetSnapshot(
	sheet: MobileV2Sheet | MobileHistorySheetSnapshot | null | undefined,
): MobileV2Sheet | null {
	// Navigation needs a loading label. Only the fresh preview supplies the actual name.
	const snapshot = projectHistorySheet(sheet);
	return snapshot?.kind === 'profile-delete' ? { ...snapshot, profileName: '此配置' } : snapshot;
}

function projectHistorySheet(
	sheet: MobileV2Sheet | MobileHistorySheetSnapshot | null | undefined,
): MobileHistorySheetSnapshot | null {
	if (!sheet || typeof sheet !== 'object') return null;
	switch (sheet.kind) {
		case 'profile-switch':
		case 'connection-filter':
			return { kind: sheet.kind };
		case 'node-display':
			return ['sort', 'layout', 'size', 'icon'].includes(sheet.section)
				? { kind: sheet.kind, section: sheet.section }
				: null;
		case 'profile-add':
			return sheet.initialTab === 'local' || sheet.initialTab === 'remote'
				? { kind: 'profile-add', initialTab: sheet.initialTab }
				: { kind: 'profile-add' };
		case 'profile-more':
		case 'profile-delete':
			return typeof sheet.profileId === 'string'
				? { kind: sheet.kind, profileId: sheet.profileId }
				: null;
		case 'error':
			return typeof sheet.title === 'string' && typeof sheet.message === 'string'
				? {
						kind: 'error',
						title: sheet.title,
						message: sheet.message,
						...(typeof sheet.detail === 'string' ? { detail: sheet.detail } : {}),
						...(typeof sheet.retryLabel === 'string' ? { retryLabel: sheet.retryLabel } : {}),
					}
				: null;
		default:
			return null;
	}
}

export function buildHistoryStatePayload(
	existingState: unknown,
	meta: MobileHistoryEntryMeta,
	groups?: HistoryGroups,
): MobileHistoryStateRecord {
	const stack = meta.stack.map((route) =>
		route.page === 'group-detail' && groups?.resolve(route)
			? { page: route.page, groupRef: route.groupRef }
			: cloneRouteSnapshot(route),
	);
	const sheet = projectHistorySheet(meta.sheet);
	const preservedExisting =
		existingState && typeof existingState === 'object'
			? Object.fromEntries(
					Object.entries(existingState as Record<string, unknown>).filter(
						([key]) => !STRIPPED_HISTORY_PARAM_KEYS.has(key),
					),
				)
			: {};
	return {
		...preservedExisting,
		zeroMobileV2: true,
		mobileNavSeq: meta.mobileNavSeq,
		mobileNavKind: meta.kind,
		mobileNavDepth: meta.depth,
		mobileNavTab: meta.tab,
		mobileNavPage: stack.at(-1)?.page ?? null,
		mobileNavSheet: sheet?.kind ?? null,
		tab: meta.tab,
		stack,
		sheet,
	};
}

export function readMobileHistoryState(raw: unknown): MobileHistoryStateRecord | null {
	if (!raw || typeof raw !== 'object') return null;
	const obj = raw as Record<string, unknown>;
	if (obj.zeroMobileV2 !== true) return null;
	return obj as unknown as MobileHistoryStateRecord;
}

export function extractHistorySnapshot(
	state: MobileHistoryStateRecord | null,
	groups?: HistoryGroups,
): MobileHistorySnapshot | null {
	if (!state) return null;
	const rawTab = state.tab ?? state.mobileNavTab;
	if (!isValidMobileTab(rawTab)) return null;

	const stack: MobileHistoryRouteSnapshot[] = [];
	let expired = false;
	if (Array.isArray(state.stack)) {
		for (const item of state.stack) {
			if (!item || typeof item !== 'object') continue;
			if (item.page === 'group-detail') {
				// Never trust inline names or reopen children of an expired group.
				if (!groups?.resolve(item)) {
					expired = true;
					break;
				}
				stack.push({ page: item.page, groupRef: item.groupRef });
			} else if (isValidMobilePage(item.page)) {
				stack.push(cloneRouteSnapshot(item));
			}
		}
	} else if (isValidMobilePage(state.mobileNavPage)) {
		if (state.mobileNavPage === 'group-detail') expired = true;
		else stack.push({ page: state.mobileNavPage });
	}

	const sheet = expired ? null : projectHistorySheet(state.sheet);
	const depth = stack.length + (sheet !== null ? 1 : 0);
	const kind: MobileHistoryEntryKind =
		sheet !== null ? 'sheet' : stack.length > 0 ? 'page' : 'root';
	const seq =
		typeof state.mobileNavSeq === 'number' && Number.isFinite(state.mobileNavSeq)
			? state.mobileNavSeq
			: 0;

	return {
		mobileNavSeq: seq,
		kind,
		depth,
		tab: rawTab,
		stack,
		sheet,
	};
}

function snapshotsMatchCurrentNav(
	nav: MobileHistoryNavTarget,
	snapshot: MobileHistorySnapshot,
): boolean {
	if (nav.activeTab !== snapshot.tab) return false;
	if (nav.currentStack.length !== snapshot.stack.length) return false;
	for (let i = 0; i < snapshot.stack.length; i += 1) {
		const cur = nav.currentStack[i];
		const target = snapshot.stack[i];
		if (!cur || cur.page !== target.page) return false;
		if (target.page === 'group-detail' && cur.params?.group !== nav.historyGroups?.resolve(target)) {
			return false;
		}
		const curParams = cloneParams(cur.params) ?? {};
		const targetParams = cloneParams(target.params) ?? {};
		const curKeys = Object.keys(curParams);
		const targetKeys = Object.keys(targetParams);
		if (curKeys.length !== targetKeys.length) return false;
		for (const key of curKeys) {
			if (curParams[key] !== targetParams[key]) return false;
		}
	}
	const curSheet = projectHistorySheet(nav.sheet);
	return JSON.stringify(curSheet) === JSON.stringify(snapshot.sheet);
}

interface PendingProgrammaticPop {
	expectedSeq: number | null;
	originSeq: number | null;
	originIndex: number;
	targetDepth: number;
	targetIndex: number;
	replaceMeta?: MobileHistoryEntryMeta;
}

interface TimedOutProgrammaticPop {
	expectedSeq: number | null;
	originSeq: number | null;
	replaceSeq: number | null;
	targetDepth: number;
	targetIndex: number;
	hostTraversalPending: boolean;
	hadQueuedCommitAfterTimeout: boolean;
}

type QueuedHistoryOp =
	| { type: 'push'; meta: MobileHistoryEntryMeta }
	| { type: 'replace'; meta: MobileHistoryEntryMeta }
	| { type: 'pop'; count: number; nextMeta?: MobileHistoryEntryMeta };

export interface MobileHistorySyncOptions {
	programmaticPopTimeoutMs?: number;
}

export interface MobileHistorySyncController {
	init(): void;
	handlePush(meta: MobileHistoryEntryMeta): void;
	handleReplace(meta: MobileHistoryEntryMeta): void;
	handlePop(count?: number, nextMeta?: MobileHistoryEntryMeta): void;
	handlePopState(
		rawState: unknown,
	): 'programmatic' | 'restored' | 'noop' | 'ignored' | 'fallback-back';
	dispose(): void;
	getCursor(): number;
	getEntries(): readonly number[];
	getPendingPopCount(): number;
	getQueuedOpCount(): number;
	getTimedOutPopCount(): number;
}

const DEFAULT_PROGRAMMATIC_POP_TIMEOUT_MS = 350;
const MAX_TIMED_OUT_PROGRAMMATIC_POPS = 16;

export function createMobileHistorySync(
	nav: MobileHistoryNavTarget,
	host: MobileHistoryHost,
	options?: MobileHistorySyncOptions,
): MobileHistorySyncController {
	const programmaticPopTimeoutMs =
		options?.programmaticPopTimeoutMs ?? DEFAULT_PROGRAMMATIC_POP_TIMEOUT_MS;
	let historyDepth = nav.currentDepth;
	let lastKnownSeq = 0;
	let cursor = 0;
	let entries: number[] = [];
	let pendingPopTimer: ReturnType<typeof setTimeout> | null = null;
	let drainingQueue = false;
	let disposed = false;
	const pendingProgrammaticPops: PendingProgrammaticPop[] = [];
	const timedOutProgrammaticPops: TimedOutProgrammaticPop[] = [];
	const queuedOps: QueuedHistoryOp[] = [];

	const clearPendingPopTimer = () => {
		if (pendingPopTimer !== null) {
			clearTimeout(pendingPopTimer);
			pendingPopTimer = null;
		}
	};

	const safeReplaceState = (meta: MobileHistoryEntryMeta) => {
		try {
			historyDepth = meta.depth;
			lastKnownSeq = meta.mobileNavSeq;
			if (entries.length === 0) {
				entries = [meta.mobileNavSeq];
				cursor = 0;
			} else {
				entries[cursor] = meta.mobileNavSeq;
			}
			host.replaceState(buildHistoryStatePayload(host.getState(), meta, nav.historyGroups));
		} catch {
			// Ignore replaceState failures in restricted WebViews
		}
	};

	const applyPush = (meta: MobileHistoryEntryMeta) => {
		const prevDepth = historyDepth;
		const prevCursor = cursor;
		const prevEntries = [...entries];
		const prevSeq = lastKnownSeq;
		try {
			historyDepth = meta.depth;
			lastKnownSeq = meta.mobileNavSeq;
			entries = [...entries.slice(0, cursor + 1), meta.mobileNavSeq];
			cursor = entries.length - 1;
			host.pushState(buildHistoryStatePayload(host.getState(), meta, nav.historyGroups));
		} catch {
			historyDepth = prevDepth;
			cursor = prevCursor;
			entries = prevEntries;
			lastKnownSeq = prevSeq;
		}
	};

	const applyReplace = (meta: MobileHistoryEntryMeta) => {
		safeReplaceState(meta);
	};

	const recordTimedOutProgrammaticPop = (record: TimedOutProgrammaticPop) => {
		timedOutProgrammaticPops.push(record);
		if (timedOutProgrammaticPops.length > MAX_TIMED_OUT_PROGRAMMATIC_POPS) {
			timedOutProgrammaticPops.splice(
				0,
				timedOutProgrammaticPops.length - MAX_TIMED_OUT_PROGRAMMATIC_POPS,
			);
		}
	};

	const findTimedOutPopIndex = (
		state: MobileHistoryStateRecord | null,
		stateSeq: number | null,
		stateDepth: number | null,
	): number => {
		if (!state || timedOutProgrammaticPops.length === 0) return -1;
		return timedOutProgrammaticPops.findIndex((timedOut) => {
			if (timedOut.expectedSeq !== null && stateSeq !== null) {
				if (stateSeq === timedOut.expectedSeq) return true;
				if (
					timedOut.hostTraversalPending &&
					((timedOut.replaceSeq !== null && stateSeq === timedOut.replaceSeq) ||
						(timedOut.originSeq !== null && stateSeq === timedOut.originSeq))
				) {
					return true;
				}
				return false;
			}
			if (timedOut.expectedSeq === null && stateDepth !== null) {
				return stateDepth === timedOut.targetDepth;
			}
			return false;
		});
	};

	const reconcileWithHostState = (
		hostSeq: number | null,
		hostDepth: number | null,
		reconcileOptions?: { fallbackIndex?: number; truncateForward?: boolean },
	) => {
		if (hostSeq !== null) {
			const hostIdx = entries.indexOf(hostSeq);
			if (hostIdx >= 0) {
				cursor = hostIdx;
				if (reconcileOptions?.truncateForward) {
					entries.length = hostIdx + 1;
				}
			} else {
				const fallback =
					reconcileOptions?.fallbackIndex !== undefined
						? reconcileOptions.fallbackIndex
						: hostDepth !== null
							? hostDepth
							: cursor;
				cursor = Math.max(0, Math.min(entries.length, fallback));
				entries[cursor] = hostSeq;
				if (reconcileOptions?.truncateForward) {
					entries.length = cursor + 1;
				}
			}
			lastKnownSeq = hostSeq;
		}
		if (hostDepth !== null) {
			historyDepth = Math.max(0, hostDepth);
		}
	};

	const flushTimedOutProgrammaticPops = () => {
		if (disposed || pendingProgrammaticPops.length === 0) return;
		const hostStateAtTimeout = readMobileHistoryState(host.getState());
		const hostSeqAtTimeout =
			typeof hostStateAtTimeout?.mobileNavSeq === 'number' &&
			Number.isFinite(hostStateAtTimeout.mobileNavSeq)
				? hostStateAtTimeout.mobileNavSeq
				: null;
		const hostDepthAtTimeout =
			typeof hostStateAtTimeout?.mobileNavDepth === 'number' &&
			Number.isFinite(hostStateAtTimeout.mobileNavDepth)
				? hostStateAtTimeout.mobileNavDepth
				: null;
		const timedOut = pendingProgrammaticPops.splice(0, pendingProgrammaticPops.length);
		const firstPending = timedOut[0];
		const lastPending = timedOut[timedOut.length - 1];
		const hostTraversalPending =
			lastPending.expectedSeq !== null
				? hostSeqAtTimeout !== lastPending.expectedSeq
				: hostDepthAtTimeout !== lastPending.targetDepth;
		const hadQueuedOps = queuedOps.length > 0;
		const mergedQueuedPush =
			hostTraversalPending && queuedOps[0]?.type === 'push'
				? (queuedOps.shift() as { type: 'push'; meta: MobileHistoryEntryMeta })
				: null;
		const replaceSeq = mergedQueuedPush
			? mergedQueuedPush.meta.mobileNavSeq
			: queuedOps[0]?.type === 'replace'
				? queuedOps[0].meta.mobileNavSeq
				: lastPending.replaceMeta
					? lastPending.replaceMeta.mobileNavSeq
					: null;
		const recordedEntries: TimedOutProgrammaticPop[] = [];
		for (const pending of timedOut) {
			const record: TimedOutProgrammaticPop = {
				expectedSeq: pending.expectedSeq,
				originSeq: pending.originSeq,
				replaceSeq: pending === lastPending ? replaceSeq : null,
				targetDepth: pending.targetDepth,
				targetIndex: pending.targetIndex,
				hostTraversalPending,
				hadQueuedCommitAfterTimeout: false,
			};
			recordTimedOutProgrammaticPop(record);
			recordedEntries.push(record);
		}
		if (hostTraversalPending) {
			const hostIdxAtTimeout =
				hostSeqAtTimeout !== null ? entries.indexOf(hostSeqAtTimeout) : -1;
			cursor =
				hostIdxAtTimeout >= 0
					? hostIdxAtTimeout
					: Math.max(0, Math.min(Math.max(0, entries.length - 1), firstPending.originIndex));
			if (mergedQueuedPush) {
				safeReplaceState(mergedQueuedPush.meta);
			} else if (lastPending.replaceMeta && queuedOps[0]?.type !== 'replace') {
				safeReplaceState(lastPending.replaceMeta);
			} else {
				historyDepth = Math.max(0, lastPending.targetDepth);
				if (hostSeqAtTimeout !== null) {
					lastKnownSeq = hostSeqAtTimeout;
				}
			}
		} else {
			cursor = Math.max(0, Math.min(Math.max(0, entries.length - 1), lastPending.targetIndex));
			historyDepth = Math.max(0, lastPending.targetDepth);
			if (lastPending.replaceMeta && queuedOps[0]?.type !== 'replace') {
				safeReplaceState(lastPending.replaceMeta);
			} else if (lastPending.expectedSeq !== null) {
				lastKnownSeq = lastPending.expectedSeq;
			}
		}
		const seqBeforeDrain = lastKnownSeq;
		drainQueuedOps();
		if (hadQueuedOps || lastKnownSeq !== seqBeforeDrain) {
			for (const record of recordedEntries) {
				record.hadQueuedCommitAfterTimeout = true;
			}
		}
	};

	const schedulePendingPopFallback = () => {
		clearPendingPopTimer();
		if (disposed || pendingProgrammaticPops.length === 0 || programmaticPopTimeoutMs <= 0) {
			return;
		}
		pendingPopTimer = setTimeout(() => {
			pendingPopTimer = null;
			flushTimedOutProgrammaticPops();
		}, programmaticPopTimeoutMs);
		(pendingPopTimer as { unref?: () => void } | null)?.unref?.();
	};

	const applyPop = (count = 1, nextMeta?: MobileHistoryEntryMeta) => {
		const maxPoppable = Math.min(cursor, historyDepth);
		const steps = Math.min(maxPoppable, Math.max(0, count));
		if (steps <= 0) {
			if (nextMeta) {
				safeReplaceState(nextMeta);
			}
			return;
		}
		const prevCursor = cursor;
		const prevDepth = historyDepth;
		const hostStateBeforePop = readMobileHistoryState(host.getState());
		const originSeq =
			typeof hostStateBeforePop?.mobileNavSeq === 'number' &&
			Number.isFinite(hostStateBeforePop.mobileNavSeq)
				? hostStateBeforePop.mobileNavSeq
				: lastKnownSeq > 0
					? lastKnownSeq
					: null;
		const targetIndex = cursor - steps;
		const expectedSeq = targetIndex >= 0 && targetIndex < entries.length ? entries[targetIndex] : null;
		cursor = targetIndex;
		historyDepth = Math.max(0, historyDepth - steps);
		pendingProgrammaticPops.push({
			expectedSeq,
			originSeq,
			originIndex: prevCursor,
			targetDepth: nextMeta ? nextMeta.depth : historyDepth,
			targetIndex,
			replaceMeta: nextMeta,
		});
		try {
			if (steps === 1) {
				host.back();
			} else {
				host.go(-steps);
			}
		} catch {
			pendingProgrammaticPops.pop();
			cursor = prevCursor;
			historyDepth = prevDepth;
			if (pendingProgrammaticPops.length === 0) {
				clearPendingPopTimer();
			}
			return;
		}
		if (pendingProgrammaticPops.length > 0) {
			schedulePendingPopFallback();
		}
	};

	const drainQueuedOps = () => {
		if (drainingQueue || disposed) return;
		drainingQueue = true;
		try {
			while (!disposed && pendingProgrammaticPops.length === 0 && queuedOps.length > 0) {
				const nextOp = queuedOps.shift();
				if (!nextOp) break;
				if (nextOp.type === 'push') {
					applyPush(nextOp.meta);
				} else if (nextOp.type === 'replace') {
					applyReplace(nextOp.meta);
				} else {
					applyPop(nextOp.count, nextOp.nextMeta);
				}
			}
		} finally {
			drainingQueue = false;
		}
	};

	return {
		init() {
			disposed = false;
			clearPendingPopTimer();
			pendingProgrammaticPops.length = 0;
			timedOutProgrammaticPops.length = 0;
			queuedOps.length = 0;
			const initialMeta = nav.buildHistoryMeta(true);
			entries = [initialMeta.mobileNavSeq];
			cursor = 0;
			safeReplaceState(initialMeta);
		},

		handlePush(meta: MobileHistoryEntryMeta) {
			if (disposed) return;
			if (pendingProgrammaticPops.length > 0) {
				queuedOps.push({ type: 'push', meta });
				return;
			}
			applyPush(meta);
		},

		handleReplace(meta: MobileHistoryEntryMeta) {
			if (disposed) return;
			if (pendingProgrammaticPops.length > 0) {
				queuedOps.push({ type: 'replace', meta });
				return;
			}
			applyReplace(meta);
		},

		handlePop(count = 1, nextMeta?: MobileHistoryEntryMeta) {
			if (disposed) return;
			if (pendingProgrammaticPops.length > 0) {
				queuedOps.push({ type: 'pop', count, nextMeta });
				return;
			}
			applyPop(count, nextMeta);
		},

		handlePopState(
			rawState: unknown,
		): 'programmatic' | 'restored' | 'noop' | 'ignored' | 'fallback-back' {
			const state = readMobileHistoryState(rawState);
			const stateSeq =
				typeof state?.mobileNavSeq === 'number' && Number.isFinite(state.mobileNavSeq)
					? state.mobileNavSeq
					: null;
			const stateDepth =
				typeof state?.mobileNavDepth === 'number' && Number.isFinite(state.mobileNavDepth)
					? state.mobileNavDepth
					: null;
			const hostState = readMobileHistoryState(host.getState());
			const hostSeq =
				typeof hostState?.mobileNavSeq === 'number' && Number.isFinite(hostState.mobileNavSeq)
					? hostState.mobileNavSeq
					: null;
			const hostDepth =
				typeof hostState?.mobileNavDepth === 'number' && Number.isFinite(hostState.mobileNavDepth)
					? hostState.mobileNavDepth
					: null;
			const hostMovedOn = hostSeq !== null && stateSeq !== null && hostSeq !== stateSeq;

			if (pendingProgrammaticPops.length > 0) {
				const matchIdx = pendingProgrammaticPops.findIndex((pending) => {
					if (pending.expectedSeq !== null && stateSeq !== null) {
						return stateSeq === pending.expectedSeq;
					}
					if (stateDepth !== null) {
						return stateDepth === pending.targetDepth;
					}
					return true;
				});

				if (matchIdx >= 0) {
					const matched = pendingProgrammaticPops[matchIdx];
					pendingProgrammaticPops.splice(0, matchIdx + 1);
					cursor = Math.max(0, Math.min(entries.length - 1, matched.targetIndex));
					if (stateSeq !== null) {
						lastKnownSeq = stateSeq;
					}
					if (stateDepth !== null) {
						historyDepth = Math.max(0, stateDepth);
					}
					if (pendingProgrammaticPops.length === 0) {
						clearPendingPopTimer();
						if (matched.replaceMeta && queuedOps[0]?.type !== 'replace') {
							safeReplaceState(matched.replaceMeta);
						}
						drainQueuedOps();
					}
					return 'programmatic';
				}

				const timedOutDuringPendingIdx = findTimedOutPopIndex(state, stateSeq, stateDepth);
				if (
					timedOutDuringPendingIdx >= 0 &&
					(hostMovedOn || timedOutProgrammaticPops[timedOutDuringPendingIdx].hostTraversalPending)
				) {
					timedOutProgrammaticPops.splice(0, timedOutDuringPendingIdx + 1);
					return 'ignored';
				}

				// Out-of-band user navigation arrived instead of expected programmatic target;
				// drop stale pending entries and queued writes, then restore from event.state snapshot.
				pendingProgrammaticPops.length = 0;
				timedOutProgrammaticPops.length = 0;
				queuedOps.length = 0;
				clearPendingPopTimer();
			}

			const snapshot = extractHistorySnapshot(state, nav.historyGroups);
			if (timedOutProgrammaticPops.length > 0) {
				const timedOutMatchIdx = findTimedOutPopIndex(state, stateSeq, stateDepth);
				const matchedTimedOut =
					timedOutMatchIdx >= 0 ? timedOutProgrammaticPops[timedOutMatchIdx] : null;
				const navAlreadyAtTarget =
					snapshot !== null && snapshotsMatchCurrentNav(nav, snapshot);
				const hostAdvancedAtCurrent = hostMovedOn && hostSeq === lastKnownSeq;
				const delayedHostBackAfterCommit =
					matchedTimedOut !== null &&
					matchedTimedOut.hostTraversalPending &&
					!navAlreadyAtTarget &&
					(matchedTimedOut.hadQueuedCommitAfterTimeout ||
						(stateSeq !== null && lastKnownSeq > stateSeq));

				if (
					(timedOutMatchIdx >= 0 && (hostMovedOn || navAlreadyAtTarget)) ||
					hostAdvancedAtCurrent ||
					delayedHostBackAfterCommit
				) {
					if (timedOutMatchIdx >= 0) {
						timedOutProgrammaticPops.splice(0, timedOutMatchIdx + 1);
					} else {
						timedOutProgrammaticPops.shift();
					}
					if (delayedHostBackAfterCommit) {
						reconcileWithHostState(hostSeq, hostDepth, {
							fallbackIndex: matchedTimedOut?.targetIndex,
							truncateForward: true,
						});
						const currentMeta = nav.buildHistoryMeta(false);
						const reconcileMeta =
							stateSeq !== null && currentMeta.mobileNavSeq <= stateSeq
								? nav.buildHistoryMeta(true)
								: currentMeta;
						applyPush(reconcileMeta);
					} else {
						reconcileWithHostState(hostSeq, hostDepth, {
							fallbackIndex: matchedTimedOut?.targetIndex,
							truncateForward: !hostMovedOn && Boolean(matchedTimedOut?.hostTraversalPending),
						});
					}
					return 'ignored';
				}

				// Real user traversal aligned browser history.state with the destination entry;
				// clear abandoned timeout records before restoring the requested route.
				timedOutProgrammaticPops.length = 0;
			}

			if (snapshot) {
				const knownIdx = entries.indexOf(snapshot.mobileNavSeq);
				if (knownIdx >= 0) {
					cursor = knownIdx;
				} else {
					cursor = Math.max(0, Math.min(entries.length, snapshot.depth));
					entries[cursor] = snapshot.mobileNavSeq;
				}

				const alreadyMatched =
					snapshot.mobileNavSeq === lastKnownSeq &&
					snapshot.depth === nav.currentDepth &&
					snapshotsMatchCurrentNav(nav, snapshot);
				historyDepth = snapshot.depth;
				lastKnownSeq = snapshot.mobileNavSeq;
				if (alreadyMatched) {
					return 'noop';
				}

				nav.restoreFromHistorySnapshot(snapshot);
				return 'restored';
			}

			historyDepth = Math.max(0, historyDepth - 1);
			cursor = Math.max(0, cursor - 1);
			if (!nav.isAtRoot || nav.sheet) {
				nav.back({ fromPopState: true });
			}
			return 'fallback-back';
		},

		dispose() {
			disposed = true;
			nav.historyGroups?.clear();
			clearPendingPopTimer();
			pendingProgrammaticPops.length = 0;
			timedOutProgrammaticPops.length = 0;
			queuedOps.length = 0;
		},

		getCursor() {
			return cursor;
		},

		getEntries() {
			return entries;
		},

		getPendingPopCount() {
			return pendingProgrammaticPops.length;
		},

		getQueuedOpCount() {
			return queuedOps.length;
		},

		getTimedOutPopCount() {
			return timedOutProgrammaticPops.length;
		},
	};
}
