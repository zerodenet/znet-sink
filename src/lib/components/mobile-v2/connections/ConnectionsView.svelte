<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { ChevronRight } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import * as AppTabs from '$lib/components/AppTabs';
	import type { MobileConnectionItem } from '$lib/features/mobile-v2/demo-data';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { staticExitDraftStore } from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import {
		advanceStageAnimationRuns,
		buildAppConnectionSummaries,
		buildConnectionsByRequest,
		buildConnectionsStageModel,
		buildRuleConnectionSummaries,
		completeStageAnimationRuns,
		createStageAnimationQueue,
		detectNewConnectionFlows,
		enqueueStageAnimationRuns,
		formatConnectionActivityTime,
		formatConnectionRateBps,
		MAX_CONCURRENT_STAGE_ANIMATIONS,
		reconcileStageAnimationRuns,
		resetStageAnimationQueue,
		snapshotStageAnimationRuns,
		summarizeConnectionRates,
		type ConnectionFilterMode,
		type ConnectionSortMode,
		type ConnectionTrafficDirection,
		type StageAnimationRun,
		type StageFocusTarget,
		type StaticExitStageContext,
	} from '$lib/features/mobile-v2/connections-stage';
	import AppServiceIcon from './AppServiceIcon.svelte';
	import ConnectionDogStage from './ConnectionDogStage.svelte';
	import ConnectionRequestCard from './ConnectionRequestCard.svelte';
	import ConnectionSortBar from './ConnectionSortBar.svelte';

	const FILTER_TABS: ReadonlyArray<{ id: ConnectionFilterMode; label: string }> = [
		{ id: 'app', label: '按应用' },
		{ id: 'rule', label: '按规则' },
		{ id: 'request', label: '按请求' },
	];

	let stageWidth = $state(366);
	let stageFocus = $state<StageFocusTarget | null>(null);
	let scrolled = $state(false);
	let pageVisible = $state(
		typeof document === 'undefined' ? true : document.visibilityState !== 'hidden',
	);
	let activeRuns = $state<StageAnimationRun[]>([]);
	const runQueue = createStageAnimationQueue();
	let cachedStageBuild: {
		conns: readonly MobileConnectionItem[];
		stageWidth: number;
		nodeIconStyle: typeof mobileApp.nodeIconStyle;
		focus: StageFocusTarget | null;
		staticExit: StaticExitStageContext;
		installedApps: typeof mobileApp.installedAppsByPackage;
		activeIdsKey: string;
		model: ReturnType<typeof buildConnectionsStageModel>;
	} | null = null;

	onMount(() => {
		mobileApp.ensureInstalledAppsLoaded();
		if (typeof document === 'undefined') return;
		const onVisibility = () => {
			pageVisible = document.visibilityState !== 'hidden';
		};
		document.addEventListener('visibilitychange', onVisibility);
		return () => {
			document.removeEventListener('visibilitychange', onVisibility);
		};
	});

	const visibleConnections = $derived(mobileApp.isConnected ? mobileApp.connections : []);
	const filterMode = $derived(mobileApp.connectionsFilterMode);
	const sortMode = $derived(mobileApp.connectionsSortMode);
	const trafficDirection = $derived(mobileApp.connectionsTrafficSortDir);

	const staticExitContext = $derived<StaticExitStageContext>({
		enabled: staticExitDraftStore.draft.enabled,
		mode: staticExitDraftStore.draft.mode,
		proxyNames: staticExitDraftStore.draft.proxies.map((p) => p.name),
	});

	const rateSummary = $derived(
		summarizeConnectionRates(
			visibleConnections,
			mobileApp.downloadBps,
			mobileApp.uploadBps,
			mobileApp.hasLiveTrafficRate,
		),
	);
	const totalDownLabel = $derived(formatConnectionRateBps(rateSummary.downBps) ?? '—');
	const totalUpLabel = $derived(formatConnectionRateBps(rateSummary.upBps) ?? '—');

	const activeRunFlowIds = $derived(
		[...activeRuns].reverse().map((run) => run.flowId),
	);

	const stageModel = $derived.by(() => {
		const conns = visibleConnections;
		const width = stageWidth;
		const iconStyle = mobileApp.nodeIconStyle;
		const focus = stageFocus;
		const staticExit = staticExitContext;
		const installedApps = mobileApp.installedAppsByPackage;
		const flowIds = activeRunFlowIds;
		const activeIdsKey = flowIds.join('\0');
		if (
			cachedStageBuild &&
			cachedStageBuild.conns === conns &&
			cachedStageBuild.stageWidth === width &&
			cachedStageBuild.nodeIconStyle === iconStyle &&
			cachedStageBuild.focus === focus &&
			cachedStageBuild.staticExit === staticExit &&
			cachedStageBuild.installedApps === installedApps &&
			cachedStageBuild.activeIdsKey === activeIdsKey
		) {
			return cachedStageBuild.model;
		}
		const model = buildConnectionsStageModel(conns, {
			stageWidth: width,
			nodeIconStyle: iconStyle,
			focus,
			staticExit,
			activeRunFlowIds: flowIds,
			installedAppsByPackage: installedApps,
		});
		cachedStageBuild = {
			conns,
			stageWidth: width,
			nodeIconStyle: iconStyle,
			focus,
			staticExit,
			installedApps,
			activeIdsKey,
			model,
		};
		return model;
	});

	function prefersReducedMotion(): boolean {
		return (
			typeof window !== 'undefined' &&
			typeof window.matchMedia === 'function' &&
			window.matchMedia('(prefers-reduced-motion: reduce)').matches
		);
	}

	$effect(() => {
		const conns = visibleConnections;
		const connected = mobileApp.isConnected;
		const ready = mobileApp.initialized;
		const visible = pageVisible;

		untrack(() => {
			if (!connected) {
				resetStageAnimationQueue(runQueue, { keepInitialized: ready });
				if (activeRuns.length > 0) activeRuns = [];
				return;
			}

			if (!visible) {
				detectNewConnectionFlows(runQueue, conns, { ready, visible: false });
				if (runQueue.runs.length > 0 || activeRuns.length > 0) {
					runQueue.runs = [];
					activeRuns = [];
				}
				return;
			}

			const nowMs = typeof performance !== 'undefined' ? performance.now() : Date.now();
			const reducedMotion = prefersReducedMotion();
			const newFlows = detectNewConnectionFlows(runQueue, conns, { ready, visible: true });

			let changed = reconcileStageAnimationRuns(runQueue, conns, nowMs);
			if (advanceStageAnimationRuns(runQueue, nowMs, { reducedMotion })) {
				changed = true;
			}

			if (newFlows.length > 0) {
				const priorityIds = [
					...[...newFlows].reverse().map((item) => item.flowId),
					...[...runQueue.runs].reverse().map((run) => run.flowId),
				];
				const resolvedModel = buildConnectionsStageModel(conns, {
					stageWidth,
					nodeIconStyle: mobileApp.nodeIconStyle,
					focus: stageFocus,
					staticExit: staticExitContext,
					activeRunFlowIds: priorityIds,
					installedAppsByPackage: mobileApp.installedAppsByPackage,
				});
				const added = enqueueStageAnimationRuns(runQueue, newFlows, resolvedModel.flowRoutes, nowMs, {
					maxConcurrent: MAX_CONCURRENT_STAGE_ANIMATIONS,
					reducedMotion,
				});
				if (added.length > 0) {
					changed = true;
					const nextActiveIdsKey = [...runQueue.runs]
						.reverse()
						.map((run) => run.flowId)
						.join('\0');
					if (nextActiveIdsKey === priorityIds.join('\0')) {
						cachedStageBuild = {
							conns,
							stageWidth,
							nodeIconStyle: mobileApp.nodeIconStyle,
							focus: stageFocus,
							staticExit: staticExitContext,
							installedApps: mobileApp.installedAppsByPackage,
							activeIdsKey: nextActiveIdsKey,
							model: resolvedModel,
						};
					}
				}
			}

			if (changed || runQueue.runs.length !== activeRuns.length) {
				activeRuns = snapshotStageAnimationRuns(runQueue);
			}
		});
	});

	const appSummaries = $derived(
		filterMode === 'app'
			? buildAppConnectionSummaries(
					visibleConnections,
					sortMode,
					trafficDirection,
					mobileApp.installedAppsByPackage,
				)
			: [],
	);
	const ruleSummaries = $derived(
		filterMode === 'rule'
			? buildRuleConnectionSummaries(visibleConnections, sortMode, trafficDirection)
			: [],
	);
	const allRequests = $derived(
		filterMode === 'request'
			? buildConnectionsByRequest(visibleConnections, sortMode, trafficDirection)
			: [],
	);

	function handleStageFocus(target: StageFocusTarget) {
		stageFocus =
			stageFocus?.column === target.column && stageFocus?.id === target.id
				? null
				: target;
	}

	function handleStageTransitions(payload: { nowMs: number; droppedRunIds: number[] }) {
		let changed = false;
		if (payload.droppedRunIds.length > 0) {
			if (completeStageAnimationRuns(runQueue, payload.droppedRunIds)) {
				changed = true;
			}
		}
		if (advanceStageAnimationRuns(runQueue, payload.nowMs, { reducedMotion: prefersReducedMotion() })) {
			changed = true;
		}
		if (changed || runQueue.runs.length !== activeRuns.length) {
			activeRuns = snapshotStageAnimationRuns(runQueue);
		}
	}

	function selectFilterMode(mode: ConnectionFilterMode) {
		mobileApp.connectionsFilterMode = mode;
	}

	function handleSortChange(mode: ConnectionSortMode, dir: ConnectionTrafficDirection) {
		mobileApp.connectionsSortMode = mode;
		mobileApp.connectionsTrafficSortDir = dir;
	}

	function openConnectionDetail(conn: MobileConnectionItem) {
		mobileNav.open('connection-detail', { flowId: conn.flowId });
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<header
		class="relative z-10 shrink-0 bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)] transition-shadow duration-150 {scrolled
			? 'shadow-[0_0.5px_0_var(--m-line)]'
			: ''}"
	>
		<div class="relative flex h-[48px] items-center justify-center">
			<h1 class="truncate text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">连接</h1>
		</div>
	</header>

	<div
		onscroll={(e) => {
			scrolled = e.currentTarget.scrollTop > 0;
		}}
		class="min-h-0 flex-1 overflow-y-auto pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
	>
		<div data-tour-target="connections">
		<!-- Live status & throughput strip -->
		<div class="mx-[14px] mb-2 flex items-center gap-[5px] whitespace-nowrap text-[12.5px] leading-[18px] text-m-sub">
			<span
				data-live-dot=""
				class="size-2 flex-none rounded-full {mobileApp.isConnected
					? 'bg-[var(--m-live-dot)] m-live-dot-blink'
					: 'bg-m-dim'}"
				aria-hidden="true"
			></span>
			<span>{mobileApp.isConnected ? '实时' : '未连接'}</span>
			<span aria-hidden="true">·</span>
			<span class="font-num tnum font-semibold text-m-text">{mobileApp.activeConnectionCounts.total}</span>
			<span>个活动连接</span>
			<span class="font-num tnum ml-auto flex items-center gap-2 text-[11.5px] font-medium text-m-text">
				<span class="inline-flex items-center gap-0.5 whitespace-nowrap">
					<span class="font-bold text-[var(--m-rate-down)]" aria-hidden="true">↓</span>
					<span>下载 {totalDownLabel}</span>
				</span>
				<span class="inline-flex items-center gap-0.5 whitespace-nowrap">
					<span class="font-bold text-[var(--m-rate-up)]" aria-hidden="true">↑</span>
					<span>上传 {totalUpLabel}</span>
				</span>
			</span>
		</div>

		{#if visibleConnections.length === 0}
			<Card variant="mobile" class="mx-3 rounded-[22px] px-5 py-12 text-center">
				<p class="text-[16px] leading-[22px] font-medium tracking-normal text-m-text">
					{mobileApp.isConnected ? '当前没有活动连接' : '当前未连接'}
				</p>
				<p class="mt-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{mobileApp.isConnected
						? '发起网络请求后，这里会实时显示活动路径与连接信息。'
						: '连接代理后，这里会实时显示应用、规则与节点的活动路径。'}
				</p>
			</Card>
		{:else}
			<!-- Live per-request connection animation stage -->
			<ConnectionDogStage
				model={stageModel}
				runs={activeRuns}
				dogStyle={mobileApp.connectionDogStyle}
				onResize={(w) => {
					stageWidth = w;
				}}
				onSelectFocus={handleStageFocus}
				onStageTransitions={handleStageTransitions}
			/>
		{/if}
		</div>

		{#if visibleConnections.length > 0}
			<!-- Data Info section header + 按应用 / 按规则 / 按请求 filters -->
			<div class="flex items-baseline justify-between px-5 pt-[15px] pb-2">
				<h2 class="text-[15px] leading-[20px] font-semibold text-m-text">数据信息</h2>
				<AppTabs.Root
					value={filterMode}
					onValueChange={(value) => selectFilterMode(value as ConnectionFilterMode)}
				>
					<AppTabs.List
						surface="transparent"
						aria-label="数据信息筛选"
						class="h-auto gap-[14px] rounded-none border-0 bg-transparent p-0"
					>
						{#each FILTER_TABS as tab (tab.id)}
							{@const active = filterMode === tab.id}
							<AppTabs.Trigger
								value={tab.id}
								data-mobile-compact=""
								class="relative h-auto min-h-0 flex-none rounded-none border-0 bg-transparent px-0 pt-0 pb-1 text-[12.5px] leading-[18px] shadow-none transition-colors after:absolute after:inset-x-[1px] after:bottom-0 after:h-[1.5px] after:rounded-full focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue data-[state=active]:bg-transparent data-[state=active]:shadow-none {active
									? 'font-semibold text-m-text after:bg-m-text'
									: 'font-medium text-m-muted after:bg-transparent'}"
							>
								{tab.label}
							</AppTabs.Trigger>
						{/each}
					</AppTabs.List>
				</AppTabs.Root>
			</div>

			<!-- Sort bar: 最新请求 / 连接数 / 流量 (double-click 流量 toggles ↓/↑) -->
			<ConnectionSortBar
				{sortMode}
				{trafficDirection}
				onChange={handleSortChange}
			/>

			{#if filterMode === 'app'}
				<div class="mx-3 flex flex-col gap-[6px]">
					{#each appSummaries as group (group.groupKey)}
						{@const downLabel = formatConnectionRateBps(group.downBps)}
						{@const upLabel = formatConnectionRateBps(group.upBps)}
						{@const activityTime = formatConnectionActivityTime(group.latestStartedAtUnixMs)}
						<button
							data-slot="surface-button"
							data-app-aggregate-card=""
							type="button"
							onclick={() =>
								mobileNav.open('connection-app-requests', {
									appKey: group.groupKey,
									appLabel: group.label,
								})}
							class="block w-full rounded-[16px] bg-m-card px-3 py-[10px] text-left shadow-[var(--m-conn-card-shadow)] transition-opacity duration-150 active:opacity-80 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<div class="flex items-center gap-2">
								<span class="flex size-[28px] flex-none items-center justify-center">
									<AppServiceIcon
										id={group.iconId}
										nativeIconUrl={group.nativeIconUrl}
										fallbackLabel={group.label}
										fallbackKey={group.groupKey}
										size={28}
										tile
									/>
								</span>
								<div class="min-w-0 flex-1">
									<div class="truncate text-[14px] leading-[18px] font-semibold text-m-text">
										{group.label}
									</div>
									<div class="font-num tnum mt-[1px] truncate text-[11px] leading-[14px] text-m-sub">
										{group.count} 个连接{#if activityTime}<span class="mx-1">·</span><span data-activity-time="">{activityTime}</span>{/if}
									</div>
								</div>
								<div class="font-num tnum flex-none text-right text-[12px] leading-[16px] font-medium text-m-text">
									<div class="flex items-center justify-end gap-[3px]">
										<span class="font-semibold text-[var(--m-rate-down)]" aria-hidden="true">↓</span>
										<span>{downLabel ?? '—'}</span>
									</div>
									<div class="flex items-center justify-end gap-[3px]">
										<span class="font-semibold text-[var(--m-rate-up)]" aria-hidden="true">↑</span>
										<span>{upLabel ?? '—'}</span>
									</div>
								</div>
								<ChevronRight
									size={16}
									strokeWidth={2}
									class="flex-none text-[var(--m-path-arrow)]"
									aria-hidden="true"
								/>
							</div>
						</button>
					{/each}
				</div>
			{:else if filterMode === 'rule'}
				<div class="mx-3 flex flex-col gap-[6px]">
					{#each ruleSummaries as group (group.ruleKey)}
						{@const downLabel = formatConnectionRateBps(group.downBps)}
						{@const upLabel = formatConnectionRateBps(group.upBps)}
						{@const activityTime = formatConnectionActivityTime(group.latestStartedAtUnixMs)}
						<button
							data-slot="surface-button"
							data-rule-aggregate-card=""
							type="button"
							onclick={() =>
								mobileNav.open('connection-rule-requests', {
									ruleKey: group.ruleKey,
									ruleLabel: group.label,
								})}
							class="block w-full rounded-[16px] bg-m-card px-3 py-[10px] text-left shadow-[var(--m-conn-card-shadow)] transition-opacity duration-150 active:opacity-80 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<div class="flex items-center gap-2">
								<div class="min-w-0 flex-1">
									<div class="truncate text-[14px] leading-[18px] font-semibold text-m-text">
										{group.label}
									</div>
									<div class="font-num tnum mt-[1px] truncate text-[11px] leading-[14px] text-m-sub">
										{group.count} 个连接{#if activityTime}<span class="mx-1">·</span><span data-activity-time="">{activityTime}</span>{/if}
									</div>
								</div>
								<div class="font-num tnum flex-none text-right text-[12px] leading-[16px] font-medium text-m-text">
									<div class="flex items-center justify-end gap-[3px]">
										<span class="font-semibold text-[var(--m-rate-down)]" aria-hidden="true">↓</span>
										<span>{downLabel ?? '—'}</span>
									</div>
									<div class="flex items-center justify-end gap-[3px]">
										<span class="font-semibold text-[var(--m-rate-up)]" aria-hidden="true">↑</span>
										<span>{upLabel ?? '—'}</span>
									</div>
								</div>
								<ChevronRight
									size={16}
									strokeWidth={2}
									class="flex-none text-[var(--m-path-arrow)]"
									aria-hidden="true"
								/>
							</div>
						</button>
					{/each}
				</div>
			{:else}
				<div class="mx-3 flex flex-col gap-[6px]">
					{#each allRequests as conn (conn.flowId)}
						<ConnectionRequestCard
							{conn}
							staticExit={staticExitContext}
							onSelect={openConnectionDetail}
						/>
					{/each}
				</div>
			{/if}
		{/if}
	</div>
</div>
