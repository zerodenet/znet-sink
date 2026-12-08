<script lang="ts">
	import { ChevronRight, Globe } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Progress } from '$lib/components/ui/progress';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { staticExitDraftStore } from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import { formatMobileBytes } from '$lib/features/mobile-v2/helpers';
	import {
		formatConnectionActivityTime,
		type StaticExitStageContext,
	} from '$lib/features/mobile-v2/connections-stage';
	import {
		buildAppNodeBreakdown,
		buildAppTrafficDistribution,
		buildNodeAppBreakdown,
		buildNodeTrafficDistribution,
		buildRuleNodeBreakdown,
		buildRuleTrafficDistribution,
		getTrafficPeriodOption,
		isTrafficStatsPeriod,
		normalizeTrafficNodeKey,
		type TrafficAppDistributionItem,
		type TrafficDetailKind,
		type TrafficNodeBreakdownItem,
		type TrafficStatsPeriod,
	} from '$lib/features/mobile-v2/traffic-stats';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import AppServiceIcon from '../connections/AppServiceIcon.svelte';

	let {
		kind = 'node',
		itemKey = '',
		rawTag = '',
		itemLabel = '',
		period: rawPeriod = 'today',
	}: {
		kind?: string;
		itemKey?: string;
		rawTag?: string;
		itemLabel?: string;
		period?: string;
	} = $props();

	const detailKind = $derived<TrafficDetailKind>(
		kind === 'app' || kind === 'rule' ? kind : 'node',
	);
	const period = $derived<TrafficStatsPeriod>(
		isTrafficStatsPeriod(rawPeriod) ? rawPeriod : 'today',
	);
	const periodOption = $derived(getTrafficPeriodOption(period));

	const staticExitContext = $derived<StaticExitStageContext>({
		enabled: staticExitDraftStore.draft.enabled,
		mode: staticExitDraftStore.draft.mode,
		proxyNames: staticExitDraftStore.draft.proxies.map((p) => p.name),
	});

	const visibleConnections = $derived(mobileApp.isConnected ? mobileApp.connections : []);

	const nodeDist = $derived(
		detailKind === 'node'
			? buildNodeTrafficDistribution(
					mobileApp.nodes,
					period,
					mobileApp.nodeIconStyle,
					staticExitContext,
				)
			: [],
	);
	const appDist = $derived(
		detailKind === 'app' ? buildAppTrafficDistribution(visibleConnections, period) : [],
	);
	const ruleDist = $derived(
		detailKind === 'rule' ? buildRuleTrafficDistribution(visibleConnections, period) : [],
	);

	const normalizedNodeKey = $derived(
		detailKind === 'node' ? normalizeTrafficNodeKey(itemKey || rawTag) : '',
	);

	const nodeItem = $derived(
		detailKind === 'node'
			? nodeDist.find((entry) => entry.nodeKey === normalizedNodeKey) ?? null
			: null,
	);
	const appItem = $derived(
		detailKind === 'app'
			? appDist.find((entry) => entry.appKey === itemKey) ?? null
			: null,
	);
	const ruleItem = $derived(
		detailKind === 'rule'
			? ruleDist.find((entry) => entry.ruleKey === itemKey) ?? null
			: null,
	);

	const headerTitle = $derived.by(() => {
		if (detailKind === 'node') {
			return nodeItem?.displayName || itemLabel.trim() || '节点';
		}
		if (detailKind === 'app') {
			return appItem?.label || itemLabel.trim() || '应用';
		}
		return ruleItem?.label || itemLabel.trim() || '规则';
	});

	const headerSubtitle = $derived(
		detailKind === 'node' ? periodOption.subtitle : '当前连接累计',
	);

	const nodeBadgeTag = $derived(nodeItem?.rawTag || rawTag || headerTitle);

	const metrics = $derived.by(() => {
		if (detailKind === 'node' && nodeItem) {
			return {
				found: true,
				downloadBytes: nodeItem.downloadBytes,
				uploadBytes: nodeItem.uploadBytes,
				totalBytes: nodeItem.totalBytes,
				shareLabel: nodeItem.shareLabel,
				scopeKeyLabel: '统计周期',
				scopeValueLabel: periodOption.label,
			};
		}
		if (detailKind === 'app' && appItem) {
			return {
				found: true,
				downloadBytes: appItem.downloadBytes,
				uploadBytes: appItem.uploadBytes,
				totalBytes: appItem.totalBytes,
				shareLabel: appItem.shareLabel,
				scopeKeyLabel: '统计范围',
				scopeValueLabel: '当前连接',
			};
		}
		if (detailKind === 'rule' && ruleItem) {
			return {
				found: true,
				downloadBytes: ruleItem.downloadBytes,
				uploadBytes: ruleItem.uploadBytes,
				totalBytes: ruleItem.totalBytes,
				shareLabel: ruleItem.shareLabel,
				scopeKeyLabel: '统计范围',
				scopeValueLabel: '当前连接',
			};
		}
		return {
			found: false,
			downloadBytes: 0,
			uploadBytes: 0,
			totalBytes: 0,
			shareLabel: '0.0%',
			scopeKeyLabel: detailKind === 'node' ? '统计周期' : '统计范围',
			scopeValueLabel: detailKind === 'node' ? periodOption.label : '当前连接',
		};
	});

	const nodeAppBreakdown = $derived(
		detailKind === 'node' && normalizedNodeKey
			? buildNodeAppBreakdown(visibleConnections, normalizedNodeKey)
			: [],
	);

	const nodeBreakdownList = $derived(
		detailKind === 'app'
			? buildAppNodeBreakdown(
					visibleConnections,
					itemKey,
					mobileApp.nodeIconStyle,
					staticExitContext,
				)
			: detailKind === 'rule'
				? buildRuleNodeBreakdown(
						visibleConnections,
						itemKey,
						mobileApp.nodeIconStyle,
						staticExitContext,
					)
				: [],
	);

	const topNodeAppBytes = $derived(Math.max(1, nodeAppBreakdown[0]?.totalBytes ?? 1));
	const topNodeBreakdownBytes = $derived(Math.max(1, nodeBreakdownList[0]?.totalBytes ?? 1));

	function openNodeAppRequests(app: TrafficAppDistributionItem) {
		mobileNav.open('traffic-requests', {
			mode: 'node-app',
			nodeKey: normalizedNodeKey,
			nodeLabel: headerTitle,
			appKey: app.appKey,
			appLabel: app.label,
		});
	}

	function openAppOrRuleNodeRequests(node: TrafficNodeBreakdownItem) {
		if (detailKind === 'app') {
			mobileNav.open('traffic-requests', {
				mode: 'app-node',
				appKey: itemKey,
				appLabel: headerTitle,
				nodeKey: node.nodeKey,
				nodeLabel: node.displayName,
			});
			return;
		}
		mobileNav.open('traffic-requests', {
			mode: 'rule-node',
			ruleKey: itemKey,
			ruleLabel: headerTitle,
			nodeKey: node.nodeKey,
			nodeLabel: node.displayName,
		});
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="流量详情" />

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<!-- Identity Header Card -->
		<Card
			variant="mobile"
			data-traffic-detail-header={detailKind}
			class="mx-4 mb-3 flex flex-row items-center gap-3 px-4 py-3.5"
		>
			{#if detailKind === 'node'}
				<RegionBadge name={nodeBadgeTag} size="sm" />
			{:else if detailKind === 'app'}
				{#if appItem?.iconId}
					<span class="grid size-[34px] flex-none place-items-center">
						<AppServiceIcon id={appItem.iconId} size={28} />
					</span>
				{:else}
					<span
						class="grid size-[34px] flex-none place-items-center rounded-[10px] bg-m-fill text-m-muted"
						aria-hidden="true"
					>
						<Globe size={20} strokeWidth={1.75} />
					</span>
				{/if}
			{/if}

			<div class="min-w-0 flex-1">
				<div class="truncate text-[17px] leading-[22px] font-semibold text-m-text">
					{headerTitle}
				</div>
				<div class="mt-0.5 text-[13px] leading-[18px] font-normal text-m-muted">
					{headerSubtitle}
				</div>
			</div>
		</Card>

		{#if !metrics.found}
			<Card variant="mobile" class="mx-4 mb-3 px-4 py-8 text-center">
				<p class="text-[16px] leading-[22px] font-medium text-m-text">暂无该项流量记录</p>
				<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">
					对应连接已结束或当前周期内没有流量数据。
				</p>
			</Card>
		{:else}
			<!-- Metrics Card -->
			<Card
				variant="mobile"
				data-traffic-detail-metrics=""
				class="m-divider-list m-divider-inset-text mx-4"
			>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">下载</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal text-m-sub">
						{formatMobileBytes(metrics.downloadBytes)}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">上传</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal text-m-sub">
						{formatMobileBytes(metrics.uploadBytes)}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">合计</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal text-m-sub">
						{formatMobileBytes(metrics.totalBytes)}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">占比</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal text-m-sub">
						{metrics.shareLabel}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">
						{metrics.scopeKeyLabel}
					</span>
					<span class="text-right text-[15px] leading-[20px] font-normal text-m-sub">
						{metrics.scopeValueLabel}
					</span>
				</div>
			</Card>

			<!-- Breakdown Section -->
			<div class="mx-5 mt-[18px] mb-2 flex items-baseline justify-between gap-2">
				<span class="text-[15px] leading-[20px] font-semibold text-m-text">
					{detailKind === 'node' ? '按应用' : '按节点'}
				</span>
				<span class="text-[13px] leading-[18px] font-normal text-m-muted">当前连接</span>
			</div>

			{#if detailKind === 'node'}
				{#if nodeAppBreakdown.length === 0}
					<Card variant="mobile" class="mx-4 mb-3 px-4 py-6 text-center">
						<p class="text-[15px] leading-[20px] font-medium text-m-text">暂无活动连接</p>
						<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">
							当前没有经过该节点的活动请求。
						</p>
					</Card>
				{:else}
					<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
						{#each nodeAppBreakdown as app (app.appKey)}
							{@const activityTime = formatConnectionActivityTime(app.latestStartedAtUnixMs)}
							<button
								data-slot="surface-button"
								data-traffic-breakdown-row="app"
								type="button"
								onclick={() => openNodeAppRequests(app)}
								class="m-divider-row flex w-full items-center gap-2.5 px-4 py-2.5 text-left transition-colors active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
							>
								{#if app.iconId}
									<span class="grid size-[34px] flex-none place-items-center">
										<AppServiceIcon id={app.iconId} size={28} />
									</span>
								{:else}
									<span
										class="grid size-[34px] flex-none place-items-center rounded-[10px] bg-m-fill text-m-muted"
										aria-hidden="true"
									>
										<Globe size={20} strokeWidth={1.75} />
									</span>
								{/if}
								<div class="min-w-0 flex-1">
									<div class="flex items-center justify-between gap-2">
										<span class="min-w-0 flex-1 truncate text-[15px] leading-[20px] font-medium text-m-text">
											{app.label}
										</span>
										<span class="font-num tnum mr-1 flex-none text-[13px] leading-[20px] font-normal text-m-muted">
											{app.shareLabel}
										</span>
										<span class="font-num tnum min-w-[58px] flex-none text-right text-[15px] leading-[20px] font-normal text-m-sub">
											{formatMobileBytes(app.totalBytes)}
										</span>
									</div>
									<div class="font-num tnum mt-[1px] truncate text-[12px] leading-[16px] font-normal text-m-muted">
										{app.count} 个连接{#if activityTime}<span class="mx-1">·</span><span data-activity-time="">{activityTime}</span>{/if}
									</div>
									<Progress
										variant="mobile"
										value={app.totalBytes}
										max={topNodeAppBytes}
										class="mt-2 h-1.5"
									/>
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
				{/if}
			{:else if nodeBreakdownList.length === 0}
				<Card variant="mobile" class="mx-4 mb-3 px-4 py-6 text-center">
					<p class="text-[15px] leading-[20px] font-medium text-m-text">暂无活动连接</p>
					<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">
						当前没有相关的活动请求。
					</p>
				</Card>
			{:else}
				<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
					{#each nodeBreakdownList as node (node.nodeKey)}
						{@const activityTime = formatConnectionActivityTime(node.latestStartedAtUnixMs)}
						<button
							data-slot="surface-button"
							data-traffic-breakdown-row="node"
							type="button"
							onclick={() => openAppOrRuleNodeRequests(node)}
							class="m-divider-row flex w-full items-center gap-2.5 px-4 py-2.5 text-left transition-colors active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<RegionBadge name={node.isDirect ? '直连' : node.rawTag} size="sm" />
							<div class="min-w-0 flex-1">
								<div class="flex items-center justify-between gap-2">
									<span class="min-w-0 flex-1 truncate text-[15px] leading-[20px] font-medium text-m-text">
										{node.displayName}
									</span>
									<span class="font-num tnum mr-1 flex-none text-[13px] leading-[20px] font-normal text-m-muted">
										{node.shareLabel}
									</span>
									<span class="font-num tnum min-w-[58px] flex-none text-right text-[15px] leading-[20px] font-normal text-m-sub">
										{formatMobileBytes(node.totalBytes)}
									</span>
								</div>
								<div class="font-num tnum mt-[1px] truncate text-[12px] leading-[16px] font-normal text-m-muted">
									{node.count} 个连接{#if activityTime}<span class="mx-1">·</span><span data-activity-time="">{activityTime}</span>{/if}
								</div>
								<Progress
									variant="mobile"
									value={node.totalBytes}
									max={topNodeBreakdownBytes}
									class="mt-2 h-1.5"
								/>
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
			{/if}
		{/if}
	</div>
</div>
