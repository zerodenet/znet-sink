import {
	HistoryGroups,
	cloneSheetSnapshot,
	isValidMobileTab,
	type MobileHistoryEntryKind,
	type MobileHistoryEntryMeta,
	type MobileHistoryRouteSnapshot,
	type MobileHistorySheetSnapshot,
	type MobileHistorySnapshot,
} from './history-sync';

export type NodeDisplaySection = 'sort' | 'layout' | 'size' | 'icon';

export type MobileV2Tab = 'home' | 'nodes' | 'connections' | 'settings';

export type MobileV2Page =
	| 'tun-detail'
	| 'traffic-stats'
	| 'traffic-detail'
	| 'traffic-requests'
	| 'group-detail'
	| 'node-search'
	| 'rules'
	| 'rule-detail'
	| 'connection-app-requests'
	| 'connection-rule-requests'
	| 'connection-detail'
	| 'profile-detail'
	| 'import'
	| 'import-link'
	| 'import-qr'
	| 'import-file'
	| 'import-clipboard'
	| 'mixed-port'
	| 'url-test'
	| 'dns'
	| 'app-bypass'
	| 'settings-advanced'
	| 'leak-check'
	| 'static-exit-proxy'
	| 'battery'
	| 'theme-settings'
	| 'connection-animation-settings'
	| 'client-update'
	| 'about'
	| 'logs';

export interface MobileV2Route {
	key: number;
	page: MobileV2Page;
	params?: Record<string, string>;
}

export type MobileV2Sheet =
	| { kind: 'profile-switch' }
	| { kind: 'profile-add'; initialTab?: 'remote' | 'local' }
	| { kind: 'profile-more'; profileId: string }
	| {
			kind: 'error';
			title: string;
			message: string;
			detail?: string;
			retryLabel?: string;
			onRetry?: () => void | Promise<unknown>;
	  }
	| { kind: 'node-display'; section: NodeDisplaySection }
	| { kind: 'connection-filter' }
	| { kind: 'profile-delete'; profileId: string; profileName: string };

export type {
	MobileHistoryEntryKind,
	MobileHistoryEntryMeta,
	MobileHistoryRouteSnapshot,
	MobileHistorySheetSnapshot,
	MobileHistorySnapshot,
};

function paramsEqual(
	a?: Record<string, string>,
	b?: Record<string, string>,
): boolean {
	if (!a && !b) return true;
	if (!a || !b) return false;
	const aKeys = Object.keys(a);
	const bKeys = Object.keys(b);
	if (aKeys.length !== bKeys.length) return false;
	for (const key of aKeys) {
		if (a[key] !== b[key]) return false;
	}
	return true;
}

class MobileV2NavigationStore {
	readonly historyGroups = new HistoryGroups();
	activeTab = $state<MobileV2Tab>('home');
	stacks = $state<Record<MobileV2Tab, MobileV2Route[]>>({
		home: [],
		nodes: [],
		connections: [],
		settings: [],
	});
	sheet = $state<MobileV2Sheet | null>(null);
	onPushHistory: ((meta: MobileHistoryEntryMeta) => void) | null = null;
	onReplaceHistory: ((meta: MobileHistoryEntryMeta) => void) | null = null;
	onPopHistory: ((count?: number, nextMeta?: MobileHistoryEntryMeta) => void) | null = null;
	private seq = 0;
	private historySeq = 0;
	private lastSheetClosedAt = 0;
	private nodeTarget: { profileId: string; tag: string } | null = null;
	private backGuard: (() => boolean) | null = null;

	registerBackGuard(guard: () => boolean): () => void {
		this.backGuard = guard;
		return () => {
			if (this.backGuard === guard) {
				this.backGuard = null;
			}
		};
	}

	runBackGuard(): boolean {
		if (!this.backGuard) return false;
		try {
			return Boolean(this.backGuard());
		} catch {
			return false;
		}
	}

	get currentStack(): MobileV2Route[] {
		return this.stacks[this.activeTab];
	}

	get currentRoute(): MobileV2Route | undefined {
		return this.stacks[this.activeTab].at(-1);
	}

	get isAtRoot(): boolean {
		return this.stacks[this.activeTab].length === 0;
	}

	get currentDepth(): number {
		return this.stacks[this.activeTab].length + (this.sheet !== null ? 1 : 0);
	}

	buildHistoryMeta(advanceSeq = true): MobileHistoryEntryMeta {
		return this.buildHistoryMetaAtDepth(this.currentDepth, advanceSeq);
	}

	private buildHistoryMetaAtDepth(depth: number, advanceSeq = true): MobileHistoryEntryMeta {
		const activeStack = this.stacks[this.activeTab];
		const clampedDepth = Math.max(0, Math.min(depth, activeStack.length + (this.sheet !== null ? 1 : 0)));
		const includeSheet = this.sheet !== null && clampedDepth > activeStack.length;
		const slicedStack = activeStack
			.slice(0, includeSheet ? activeStack.length : clampedDepth)
			.map((route) => this.historyGroups.encode(route));
		const sheetSnap = includeSheet ? cloneSheetSnapshot(this.sheet) : null;
		const kind: MobileHistoryEntryKind =
			sheetSnap !== null ? 'sheet' : slicedStack.length > 0 ? 'page' : 'root';
		return {
			mobileNavSeq: advanceSeq ? ++this.historySeq : this.historySeq,
			kind,
			depth: slicedStack.length + (sheetSnap !== null ? 1 : 0),
			tab: this.activeTab,
			stack: slicedStack,
			sheet: sheetSnap,
			page: slicedStack.at(-1)?.page,
			sheetKind: sheetSnap?.kind,
		};
	}

	restoreFromHistorySnapshot(snapshot: MobileHistorySnapshot) {
		const nextTab: MobileV2Tab = isValidMobileTab(snapshot.tab) ? snapshot.tab : 'home';
		const prevStack = this.stacks[nextTab];
		const nextStack: MobileV2Route[] = Array.isArray(snapshot.stack)
			? snapshot.stack.map((item, idx) => {
					const group = this.historyGroups.resolve(item);
					const params = item.page === 'group-detail' ? (group ? { group } : undefined) : item.params;
					const existing = prevStack[idx];
					if (existing && existing.page === item.page && paramsEqual(existing.params, params)) {
						return existing;
					}
					return {
						key: ++this.seq,
						page: item.page,
						...(params ? { params: { ...params } } : {}),
					};
				})
			: [];

		const prevSheet = this.sheet;
		const nextSheet = cloneSheetSnapshot(snapshot.sheet);
		this.activeTab = nextTab;
		this.stacks[nextTab] = nextStack;
		this.sheet = nextSheet;
		if (prevSheet !== null && nextSheet === null) {
			this.markSheetClosed();
		}
		if (
			typeof snapshot.mobileNavSeq === 'number' &&
			Number.isFinite(snapshot.mobileNavSeq) &&
			snapshot.mobileNavSeq > this.historySeq
		) {
			this.historySeq = snapshot.mobileNavSeq;
		}
	}

	wasSheetClosedRecently(windowMs = 80): boolean {
		if (typeof performance === 'undefined') return false;
		return performance.now() - this.lastSheetClosedAt < windowMs;
	}

	selectTab(tab: MobileV2Tab, options?: { resetStack?: boolean }) {
		const prevDepth = this.currentDepth;
		if (this.sheet !== null) {
			this.sheet = null;
			this.markSheetClosed();
		}
		if (options?.resetStack) {
			if (this.stacks[this.activeTab].length > 0) {
				this.stacks[this.activeTab] = [];
			}
			if (this.stacks[tab].length > 0) {
				this.stacks[tab] = [];
			}
			this.activeTab = tab;
		} else if (this.activeTab === tab) {
			// Tapping the active tab pops back to that tab's root view.
			if (this.stacks[tab].length > 0) {
				this.stacks[tab] = [];
			}
		} else {
			this.activeTab = tab;
		}
		this.syncHistory(prevDepth);
	}

	open(page: MobileV2Page, params?: Record<string, string>) {
		const prevDepth = this.currentDepth;
		if (this.sheet !== null) {
			this.sheet = null;
			this.markSheetClosed();
		}
		const currentTop = this.stacks[this.activeTab].at(-1);
		if (currentTop && currentTop.page === page && paramsEqual(currentTop.params, params)) {
			if (this.currentDepth !== prevDepth) {
				this.syncHistory(prevDepth);
			}
			return;
		}
		this.stacks[this.activeTab] = [
			...this.stacks[this.activeTab],
			{ key: ++this.seq, page, params },
		];
		this.syncHistory(prevDepth);
	}

	openCurrentNode(profileId: string, tag?: string) {
		this.nodeTarget = tag ? { profileId, tag } : null;
		this.openProfiles();
	}

	takeNodeTarget() {
		const target = this.nodeTarget;
		this.nodeTarget = null;
		return target;
	}

	openProfiles(options?: { openAdd?: boolean; tab?: 'remote' | 'local' }) {
		const prevDepth = this.currentDepth;
		if (this.sheet !== null) {
			this.sheet = null;
			this.markSheetClosed();
		}
		if (this.stacks[this.activeTab].length > 0) {
			this.stacks[this.activeTab] = [];
		}
		if (this.stacks.nodes.length > 0) {
			this.stacks.nodes = [];
		}
		this.activeTab = 'nodes';
		if (options?.openAdd) {
			this.sheet = { kind: 'profile-add', initialTab: options.tab ?? 'remote' };
		}
		this.syncHistory(prevDepth);
	}

	openProfileAddSheet(initialTab: 'remote' | 'local' = 'remote') {
		this.openSheet({ kind: 'profile-add', initialTab });
	}

	openProfileMoreSheet(profileId: string) {
		this.openSheet({ kind: 'profile-more', profileId });
	}

	replace(page: MobileV2Page, params?: Record<string, string>) {
		const prevDepth = this.currentDepth;
		if (this.sheet !== null) {
			this.sheet = null;
			this.markSheetClosed();
		}
		const list = this.stacks[this.activeTab];
		const next: MobileV2Route = { key: ++this.seq, page, params };
		this.stacks[this.activeTab] = list.length > 0 ? [...list.slice(0, -1), next] : [next];
		this.syncHistory(prevDepth);
	}

	openInTab(tab: MobileV2Tab, page?: MobileV2Page, params?: Record<string, string>) {
		const prevDepth = this.currentDepth;
		if (this.sheet !== null) {
			this.sheet = null;
			this.markSheetClosed();
		}
		this.activeTab = tab;
		if (page) {
			this.stacks[tab] = [
				...this.stacks[tab],
				{ key: ++this.seq, page, params },
			];
		}
		this.syncHistory(prevDepth);
	}

	openSheet(sheet: MobileV2Sheet) {
		const prevDepth = this.currentDepth;
		this.sheet = sheet;
		this.syncHistory(prevDepth);
	}

	closeSheet(options?: { fromPopState?: boolean }) {
		if (this.sheet === null) return;
		const prevDepth = this.currentDepth;
		this.sheet = null;
		this.markSheetClosed();
		if (!options?.fromPopState) {
			this.syncHistory(prevDepth);
		}
	}

	dismissSheetAndBack(ifPage?: MobileV2Page) {
		const prevDepth = this.currentDepth;
		if (this.sheet !== null) {
			this.sheet = null;
			this.markSheetClosed();
		}
		const list = this.stacks[this.activeTab];
		if (list.length > 0 && (!ifPage || list.at(-1)?.page === ifPage)) {
			this.stacks[this.activeTab] = list.slice(0, -1);
		}
		if (this.currentDepth !== prevDepth) {
			this.syncHistory(prevDepth);
		}
	}

	finishImport() {
		if (this.sheet) return;
		const stack = this.stacks[this.activeTab];
		const page = stack.at(-1)?.page;
		if (!page || !['import', 'import-link', 'import-file', 'import-clipboard', 'import-qr'].includes(page)) return;
		const depth = this.currentDepth;
		const count = page !== 'import' && stack.at(-2)?.page === 'import' ? 2 : 1;
		this.stacks[this.activeTab] = stack.slice(0, -count);
		this.syncHistory(depth);
	}

	back(options?: { fromPopState?: boolean }): boolean {
		const prevDepth = this.currentDepth;
		if (this.sheet) {
			this.sheet = null;
			this.markSheetClosed();
			if (!options?.fromPopState) {
				this.syncHistory(prevDepth);
			}
			return true;
		}
		const list = this.stacks[this.activeTab];
		if (list.length === 0) return false;
		this.stacks[this.activeTab] = list.slice(0, -1);
		if (!options?.fromPopState) {
			this.syncHistory(prevDepth);
		}
		return true;
	}

	popToRoot(tab: MobileV2Tab = this.activeTab) {
		const prevDepth = this.currentDepth;
		if (this.sheet !== null) {
			this.sheet = null;
			this.markSheetClosed();
		}
		if (this.stacks[tab].length > 0) {
			this.stacks[tab] = [];
		}
		if (this.currentDepth !== prevDepth) {
			this.syncHistory(prevDepth);
		}
	}

	private syncHistory(prevDepth: number) {
		const nextDepth = this.currentDepth;
		if (nextDepth > prevDepth) {
			for (let d = prevDepth + 1; d <= nextDepth; d += 1) {
				this.onPushHistory?.(this.buildHistoryMetaAtDepth(d, true));
			}
			return;
		}
		const meta = this.buildHistoryMeta(true);
		if (nextDepth < prevDepth) {
			this.onPopHistory?.(prevDepth - nextDepth, meta);
			return;
		}
		this.onReplaceHistory?.(meta);
	}

	private markSheetClosed() {
		if (typeof performance !== 'undefined') {
			this.lastSheetClosedAt = performance.now();
		}
	}
}

export const mobileNav = new MobileV2NavigationStore();
