<script lang="ts">
	import { onMount } from 'svelte';
	import {
		Activity,
		ArrowDown,
		ArrowUp,
		Check,
		ChevronDown,
		ChevronRight,
		LayoutGrid,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Progress } from '$lib/components/ui/progress';
	import { MOBILE_MENU_CHECK_CLASS, MOBILE_MENU_SURFACE_CLASS } from '$lib/components/ui/select/mobile-menu';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { staticExitDraftStore } from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import {
		buildSmoothChartPaths,
		formatMobileBytes,
		formatMobileBytesSplit,
	} from '$lib/features/mobile-v2/helpers';
	import type { StaticExitStageContext } from '$lib/features/mobile-v2/connections-stage';
	import {
		TRAFFIC_PERIOD_OPTIONS,
		buildAppTrafficDistribution,
		buildNodeTrafficDistribution,
		buildRuleTrafficDistribution,
		isTrafficStatsDimension,
		normalizeCustomDateInput,
		resolvePeriodTrafficTotals,
		type TrafficAppDistributionItem,
		type TrafficNodeDistributionItem,
		type TrafficRuleDistributionItem,
		type TrafficStatsPeriod,
	} from '$lib/features/mobile-v2/traffic-stats';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import AppServiceIcon from '../connections/AppServiceIcon.svelte';

	// Same neutral highlight as the shared mobile select rows (see mobile-menu.ts).
	const MOBILE_MENU_HIGHLIGHT_ROW_CLASS =
		'active:bg-[color-mix(in_srgb,var(--m-text)_6%,transparent)] focus-visible:bg-[color-mix(in_srgb,var(--m-text)_6%,transparent)]';

	let periodMenuOpen = $state(false);
	let periodTriggerEl = $state<HTMLButtonElement | null>(null);
	let endDateInputEl = $state<HTMLInputElement | null>(null);

	onMount(() => {
		mobileApp.ensureInstalledAppsLoaded();
	});

	const period = $derived(mobileApp.trafficStatsPeriod);
	const dimension = $derived(mobileApp.trafficStatsDimension);

	$effect(() => {
		if (!periodMenuOpen) return;
		return mobileNav.registerBackGuard(() => {
			if (!periodMenuOpen) return false;
			closePeriodMenu();
			return true;
		});
	});

	const staticExitContext = $derived<StaticExitStageContext>({
		enabled: staticExitDraftStore.draft.enabled,
		mode: staticExitDraftStore.draft.mode,
		proxyNames: staticExitDraftStore.draft.proxies.map((p) => p.name),
	});

	const periodTotals = $derived(
		resolvePeriodTrafficTotals(
			period,
			mobileApp.todayDownloadBytes,
			mobileApp.todayUploadBytes,
		),
	);
	const downSplit = $derived(formatMobileBytesSplit(periodTotals.downloadBytes));
	const upSplit = $derived(formatMobileBytesSplit(periodTotals.uploadBytes));

	const hasActiveSeries = $derived(
		mobileApp.isConnected ||
			mobileApp.downHistory.some((v) => v > 0) ||
			mobileApp.upHistory.some((v) => v > 0),
	);
	const chartPeak = $derived(
		Math.max(...mobileApp.downHistory, ...mobileApp.upHistory, 1),
	);
	const downPath = $derived(
		buildSmoothChartPaths(mobileApp.downHistory, 360, 68, chartPeak, 10, 10),
	);
	const upPath = $derived(
		buildSmoothChartPaths(mobileApp.upHistory, 360, 68, chartPeak, 10, 10),
	);

	const visibleConnections = $derived(mobileApp.isConnected ? mobileApp.connections : []);

	const nodeRankings = $derived(
		dimension === 'node'
			? buildNodeTrafficDistribution(
					mobileApp.nodes,
					period,
					mobileApp.nodeIconStyle,
					staticExitContext,
				)
			: [],
	);
	const appRankings = $derived(
		dimension === 'app'
			? buildAppTrafficDistribution(
					visibleConnections,
					period,
					mobileApp.installedAppsByPackage,
				)
			: [],
	);
	const ruleRankings = $derived(
		dimension === 'rule' ? buildRuleTrafficDistribution(visibleConnections, period) : [],
	);

	const topNodeBytes = $derived(Math.max(1, nodeRankings[0]?.totalBytes ?? 1));
	const topAppBytes = $derived(Math.max(1, appRankings[0]?.totalBytes ?? 1));
	const topRuleBytes = $derived(Math.max(1, ruleRankings[0]?.totalBytes ?? 1));

	function closePeriodMenu() {
		periodMenuOpen = false;
		periodTriggerEl?.focus();
	}

	function selectPeriod(next: TrafficStatsPeriod) {
		mobileApp.trafficStatsPeriod = next;
		closePeriodMenu();
	}

	function handleStartDateInput(event: Event) {
		const target = event.currentTarget as HTMLInputElement;
		const normalized = normalizeCustomDateInput(target.value);
		mobileApp.trafficCustomStartDate = normalized;
		if (target.value !== normalized) target.value = normalized;
	}

	function handleEndDateInput(event: Event) {
		const target = event.currentTarget as HTMLInputElement;
		const normalized = normalizeCustomDateInput(target.value);
		mobileApp.trafficCustomEndDate = normalized;
		if (target.value !== normalized) target.value = normalized;
	}

	function openNodeDetail(item: TrafficNodeDistributionItem) {
		mobileNav.open('traffic-detail', {
			kind: 'node',
			key: item.nodeKey,
			rawTag: item.rawTag,
			label: item.displayName,
			period,
		});
	}

	function openAppDetail(item: TrafficAppDistributionItem) {
		mobileNav.open('traffic-detail', {
			kind: 'app',
			key: item.appKey,
			label: item.label,
			period,
		});
	}

	function openRuleDetail(item: TrafficRuleDistributionItem) {
		mobileNav.open('traffic-detail', {
			kind: 'rule',
			key: item.ruleKey,
			label: item.label,
			period,
		});
	}
</script>

<div class="relative flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="流量统计" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<!-- Period Dropdown -->
		<div class="relative z-20 mx-4 mb-3 flex-none">
			<button
				bind:this={periodTriggerEl}
				data-slot="surface-button"
				data-mobile-compact=""
				data-traffic-period-trigger=""
				type="button"
				aria-haspopup="listbox"
				aria-expanded={periodMenuOpen}
				aria-label="统计周期"
				onclick={() => {
					periodMenuOpen = !periodMenuOpen;
				}}
				onkeydown={(event) => {
					if (event.key === 'Escape' && periodMenuOpen) {
						event.preventDefault();
						periodMenuOpen = false;
					}
				}}
				class="inline-flex h-[36px] items-center gap-1.5 rounded-full bg-m-card pr-3 pl-3.5 text-[15px] leading-[20px] font-medium text-m-blue-text shadow-(--m-chip-shadow) transition-opacity active:opacity-80 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				<span>{periodTotals.label}</span>
				<ChevronDown
					size={15}
					strokeWidth={2}
					class="text-m-muted transition-transform duration-150 {periodMenuOpen ? 'rotate-180' : ''}"
					aria-hidden="true"
				/>
			</button>

			{#if periodMenuOpen}
				<button
					data-slot="surface-button"
					type="button"
					tabindex="-1"
					aria-label="关闭统计周期菜单"
					onclick={() => {
						periodMenuOpen = false;
					}}
					class="fixed inset-0 z-20 bg-transparent"
				></button>

				<div
					data-traffic-period-menu=""
					role="listbox"
					aria-label="统计周期选项"
					tabindex="-1"
					onkeydown={(event) => {
						if (event.key === 'Escape') {
							event.preventDefault();
							closePeriodMenu();
						}
					}}
					class="absolute top-[42px] left-0 z-30 w-[168px] overflow-hidden {MOBILE_MENU_SURFACE_CLASS}"
				>
					{#each TRAFFIC_PERIOD_OPTIONS as opt (opt.id)}
						{@const selected = opt.id === period}
						<button
							data-slot="surface-button"
							data-traffic-period-option={opt.id}
							type="button"
							role="option"
							aria-selected={selected}
							onclick={() => selectPeriod(opt.id)}
							class="flex min-h-[44px] w-full items-center justify-between gap-2 rounded-[10px] pr-3 pl-3 text-left text-[15px] leading-[20px] font-normal text-m-text transition-colors focus-visible:outline-none {selected
								? 'bg-m-blue-soft'
								: MOBILE_MENU_HIGHLIGHT_ROW_CLASS}"
						>
							<span>{opt.label}</span>
							{#if selected}
								<Check size={16} strokeWidth={2} class="flex-none {MOBILE_MENU_CHECK_CLASS}" aria-hidden="true" />
							{/if}
						</button>
					{/each}
				</div>
			{/if}
		</div>

		<!-- Custom Date Inputs (system keyboard directly; no calendar widget or drawn keyboard) -->
		{#if period === 'custom'}
			<Card variant="mobile" data-traffic-custom-range="" class="mx-4 mb-3 flex-none px-3.5 py-3">
				<div class="flex items-center gap-2.5">
					<label
						for="traffic-custom-start"
						class="w-16 flex-none text-[14px] leading-[20px] font-normal text-m-sub"
					>
						开始日期
					</label>
					<Input
						id="traffic-custom-start"
						data-traffic-date-input="start"
						type="text"
						inputmode="numeric"
						autocomplete="off"
						enterkeyhint="next"
						maxlength={10}
						placeholder="年-月-日"
						value={mobileApp.trafficCustomStartDate}
						oninput={handleStartDateInput}
						onkeydown={(e) => {
							if (e.key === 'Enter') {
								e.preventDefault();
								endDateInputEl?.focus();
							}
						}}
						class="font-num tnum h-[40px] min-w-0 flex-1 rounded-[var(--m-r-field)] border-0 bg-m-fill px-3 py-0 text-[16px] leading-[22px] font-normal text-m-text placeholder:text-m-placeholder caret-m-blue shadow-none outline-none focus:shadow-(--m-card-active-ring)"
					/>
				</div>
				<div class="mt-2 flex items-center gap-2.5">
					<label
						for="traffic-custom-end"
						class="w-16 flex-none text-[14px] leading-[20px] font-normal text-m-sub"
					>
						结束日期
					</label>
					<Input
						bind:ref={endDateInputEl}
						id="traffic-custom-end"
						data-traffic-date-input="end"
						type="text"
						inputmode="numeric"
						autocomplete="off"
						enterkeyhint="done"
						maxlength={10}
						placeholder="年-月-日"
						value={mobileApp.trafficCustomEndDate}
						oninput={handleEndDateInput}
						class="font-num tnum h-[40px] min-w-0 flex-1 rounded-[var(--m-r-field)] border-0 bg-m-fill px-3 py-0 text-[16px] leading-[22px] font-normal text-m-text placeholder:text-m-placeholder caret-m-blue shadow-none outline-none focus:shadow-(--m-card-active-ring)"
					/>
				</div>
			</Card>
		{/if}

		<!-- Main Summary Card -->
		<Card variant="mobile" class="mx-4 mb-3 flex-none px-4 pt-3 pb-3">
			<div class="flex items-start justify-between gap-3">
				<div class="min-w-0">
					<span class="inline-flex items-center gap-1 text-[12px] leading-[17px] font-normal text-m-muted">
						<ArrowDown size={14} strokeWidth={2} class="text-m-accent-vivid" aria-hidden="true" />
						下载
					</span>
					<div class="mt-0.5 flex items-baseline gap-1">
						<span
							class="font-num tnum text-[28px] leading-[32px] font-medium tracking-normal {periodTotals.downloadBytes > 0
								? 'text-m-text'
								: 'text-m-muted'}"
						>
							{downSplit.value}
						</span>
						<span class="text-[13px] leading-[18px] font-normal text-m-sub">{downSplit.unit}</span>
					</div>
					<span class="mt-1 block text-[12px] leading-[17px] font-normal text-m-muted">
						{periodTotals.subtitle}
					</span>
				</div>

				<div class="min-w-0 text-right">
					<span class="inline-flex items-center gap-1 text-[12px] leading-[17px] font-normal text-m-muted">
						<ArrowUp size={14} strokeWidth={2} class="text-m-green" aria-hidden="true" />
						上传
					</span>
					<div class="mt-0.5 flex items-baseline justify-end gap-1">
						<span
							class="font-num tnum text-[28px] leading-[32px] font-medium tracking-normal {periodTotals.uploadBytes > 0
								? 'text-m-text'
								: 'text-m-muted'}"
						>
							{upSplit.value}
						</span>
						<span class="text-[13px] leading-[18px] font-normal text-m-sub">{upSplit.unit}</span>
					</div>
					<span class="mt-1 block text-[12px] leading-[17px] font-normal text-m-muted">
						{periodTotals.subtitle}
					</span>
				</div>
			</div>

			<div class="font-num tnum mt-3 mb-1 flex items-center justify-between text-[12px] leading-[17px] font-normal text-m-muted">
				<span>近 60 秒速率</span>
			</div>

			<svg
				class="block h-[68px] w-full overflow-visible"
				viewBox="0 0 360 68"
				aria-hidden="true"
			>
				<defs>
					<linearGradient id="traffic-stats-grad" x1="0" y1="0" x2="0" y2="1">
						<stop
							offset="0"
							stop-color="var(--m-accent-vivid)"
							stop-opacity="0.10"
						/>
						<stop offset="1" stop-color="var(--m-accent-vivid)" stop-opacity="0" />
					</linearGradient>
				</defs>
				<line x1="0" x2="360" y1="17" y2="17" class="stroke-m-fill" stroke-width="1" />
				<line x1="0" x2="360" y1="34" y2="34" class="stroke-m-fill" stroke-width="1" />
				<line x1="0" x2="360" y1="51" y2="51" class="stroke-m-fill" stroke-width="1" />

				{#if hasActiveSeries}
					<path d={downPath.area} fill="url(#traffic-stats-grad)" />
					<path
						d={upPath.line}
						fill="none"
						stroke="var(--m-green)"
						stroke-width="1.5"
						stroke-linecap="round"
						opacity="0.7"
					/>
					<path
						d={downPath.line}
						fill="none"
						stroke="var(--m-accent-vivid)"
						stroke-width="1.75"
						stroke-linecap="round"
					/>
					<circle cx={downPath.lastX} cy={downPath.lastY} r="2.8" fill="var(--m-accent-vivid)" />
				{:else}
					<line
						x1="0"
						x2="360"
						y1="51"
						y2="51"
						stroke="var(--m-line)"
						stroke-width="1.5"
						stroke-linecap="round"
					/>
				{/if}
			</svg>

			<div class="font-num tnum mt-1 flex justify-between text-[12px] leading-[17px] font-normal text-m-muted">
				<span>60 秒前</span>
				<span>30 秒</span>
				<span>现在</span>
			</div>
		</Card>

		<!-- Distribution Header with 3-way Segmented Control: 按节点 / 按应用 / 按规则 -->
		<div class="mx-4 mt-2 mb-2 flex flex-none items-center justify-between gap-2 pl-1">
			<span class="whitespace-nowrap text-[13px] leading-[18px] font-normal text-m-sub">流量分布</span>
			<SegmentedControl.Root
				variant="mobile"
				compact={true}
				value={dimension}
				onValueChange={(v) => {
					if (isTrafficStatsDimension(v)) mobileApp.trafficStatsDimension = v;
				}}
				aria-label="分布维度"
			>
				<SegmentedControl.Item value="node" size="mobile-compact" class="px-2.5">按节点</SegmentedControl.Item>
				<SegmentedControl.Item value="app" size="mobile-compact" class="px-2.5">按应用</SegmentedControl.Item>
				<SegmentedControl.Item value="rule" size="mobile-compact" class="px-2.5">按规则</SegmentedControl.Item>
			</SegmentedControl.Root>
		</div>

		{#if dimension === 'node'}
			{#if nodeRankings.length > 0}
				<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3 flex-none">
					{#each nodeRankings as item (item.nodeKey)}
						<button
							data-slot="surface-button"
							data-traffic-node-row=""
							type="button"
							onclick={() => openNodeDetail(item)}
							class="m-divider-row flex w-full items-center gap-2.5 px-4 py-2.5 text-left transition-colors active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<RegionBadge name={item.rawTag} size="sm" />
							<div class="min-w-0 flex-1">
								<div class="flex items-center justify-between gap-2">
									<span class="min-w-0 flex-1 truncate text-[15px] leading-[20px] font-medium text-m-text">
										{item.displayName}
									</span>
									<span class="font-num tnum mr-1 flex-none text-[13px] leading-[20px] font-normal text-m-muted">
										{item.shareLabel}
									</span>
									<span class="font-num tnum min-w-[62px] flex-none text-right text-[15px] leading-[20px] font-normal text-m-sub">
										{formatMobileBytes(item.totalBytes)}
									</span>
								</div>
								<Progress variant="mobile" value={item.totalBytes} max={topNodeBytes} class="mt-2 h-1.5" />
							</div>
							<ChevronRight
								size={16}
								strokeWidth={2}
								class="flex-none text-[var(--m-path-arrow)]"
								aria-hidden="true"
							/>
						</button>
					{/each}
				</Card>
			{:else}
				<Card variant="mobile" data-traffic-empty="node" class="mx-4 mb-3 flex-none px-5 py-8 text-center">
					<div class="mb-2 flex justify-center text-m-dim" aria-hidden="true">
						<Activity size={28} strokeWidth={1.75} />
					</div>
					<div class="text-[16px] leading-[22px] font-medium text-m-text">暂无节点流量</div>
					<p class="mt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
						{period === 'today'
							? '连接并产生流量后，将在此展示各节点累计流量占比。'
							: '暂无该周期的节点历史流量记录。'}
					</p>
				</Card>
			{/if}
		{:else if dimension === 'app'}
			{#if appRankings.length > 0}
				<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3 flex-none">
					{#each appRankings as item (item.appKey)}
						<button
							data-slot="surface-button"
							data-traffic-app-row=""
							type="button"
							onclick={() => openAppDetail(item)}
							class="m-divider-row flex w-full items-center gap-2.5 px-4 py-2 text-left transition-colors active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<span class="grid size-[34px] flex-none place-items-center">
								<AppServiceIcon
									id={item.iconId}
									nativeIconUrl={item.nativeIconUrl}
									fallbackLabel={item.label}
									fallbackKey={item.appKey}
									size={34}
									tile
								/>
							</span>
							<div class="min-w-0 flex-1">
								<div class="flex items-center justify-between gap-2">
									<span class="min-w-0 flex-1 truncate text-[15px] leading-[20px] font-medium text-m-text">
										{item.label}
									</span>
									<span class="font-num tnum mr-1 flex-none text-[13px] leading-[20px] font-normal text-m-muted">
										{item.shareLabel}
									</span>
									<span class="font-num tnum min-w-[62px] flex-none text-right text-[15px] leading-[20px] font-normal text-m-sub">
										{formatMobileBytes(item.totalBytes)}
									</span>
								</div>
								<Progress variant="mobile" value={item.totalBytes} max={topAppBytes} class="mt-2 h-1.5" />
							</div>
							<ChevronRight
								size={16}
								strokeWidth={2}
								class="flex-none text-[var(--m-path-arrow)]"
								aria-hidden="true"
							/>
						</button>
					{/each}
				</Card>
			{:else}
				<Card variant="mobile" data-traffic-empty="app" class="mx-4 mb-3 flex-none px-5 py-8 text-center">
					<div class="mb-2 flex justify-center text-m-dim" aria-hidden="true">
						<LayoutGrid size={28} strokeWidth={1.75} />
					</div>
					<div class="text-[16px] leading-[22px] font-medium text-m-text">暂无应用流量</div>
					<p class="mt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
						{period === 'today'
							? '连接并产生流量后，将在此展示当前连接的应用流量占比。'
							: '暂无该周期的应用历史流量记录。'}
					</p>
				</Card>
			{/if}
		{:else}
			{#if ruleRankings.length > 0}
				<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3 flex-none">
					{#each ruleRankings as item (item.ruleKey)}
						<button
							data-slot="surface-button"
							data-traffic-rule-row=""
							type="button"
							onclick={() => openRuleDetail(item)}
							class="m-divider-row flex w-full items-center gap-2.5 px-4 py-2.5 text-left transition-colors active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<div class="min-w-0 flex-1">
								<div class="flex items-center justify-between gap-2">
									<span class="min-w-0 flex-1 truncate text-[15px] leading-[20px] font-medium text-m-text">
										{item.label}
									</span>
									<span class="font-num tnum mr-1 flex-none text-[13px] leading-[20px] font-normal text-m-muted">
										{item.shareLabel}
									</span>
									<span class="font-num tnum min-w-[62px] flex-none text-right text-[15px] leading-[20px] font-normal text-m-sub">
										{formatMobileBytes(item.totalBytes)}
									</span>
								</div>
								<Progress variant="mobile" value={item.totalBytes} max={topRuleBytes} class="mt-2 h-1.5" />
							</div>
							<ChevronRight
								size={16}
								strokeWidth={2}
								class="flex-none text-[var(--m-path-arrow)]"
								aria-hidden="true"
							/>
						</button>
					{/each}
				</Card>
			{:else}
				<Card variant="mobile" data-traffic-empty="rule" class="mx-4 mb-3 flex-none px-5 py-8 text-center">
					<div class="mb-2 flex justify-center text-m-dim" aria-hidden="true">
						<Activity size={28} strokeWidth={1.75} />
					</div>
					<div class="text-[16px] leading-[22px] font-medium text-m-text">暂无规则流量</div>
					<p class="mt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
						{period === 'today'
							? '连接并产生流量后，将在此展示当前连接的规则流量占比。'
							: '暂无该周期的规则历史流量记录。'}
					</p>
				</Card>
			{/if}
		{/if}
	</div>
</div>
